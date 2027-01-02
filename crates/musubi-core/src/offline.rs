//! Watching downloaded files, with or without the server.
//!
//! Where the user stopped in a downloaded file is stored first and sent to Jellyfin by a
//! worker whenever the server answers, so nothing watched on a train is lost. When the
//! server cannot be reached, the episodes of a series come from its downloads.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use musubi_domain::{Download, DownloadState, Episode, ItemKind, LibraryItem};
use tokio::time::timeout;

use crate::inner::Inner;
use crate::library::CACHE_LIBRARY;
use crate::{Core, CoreError, Result};

const POLL_INTERVAL: Duration = Duration::from_secs(60);

/// Whether an error means the server could not be reached, as opposed to it refusing.
pub(crate) fn unreachable(error: &CoreError) -> bool {
    matches!(
        error,
        CoreError::Jellyfin(
            musubi_jellyfin::Error::Transport(_)
                | musubi_jellyfin::Error::Http { status: 500.., .. }
        )
    )
}

pub(crate) fn spawn_worker(inner: Arc<Inner>) {
    let weak = Arc::downgrade(&inner);
    drop(inner);
    tokio::spawn(async move {
        loop {
            let Some(inner) = weak.upgrade() else { return };
            if let Err(error) = send_watch_states(&inner).await {
                tracing::debug!(%error, "watch state not sent yet");
            }
            let wake = async { inner.watch_wake.notified().await };
            let _ = timeout(POLL_INTERVAL, wake).await;
        }
    });
}

/// Sends every stored watch state. Stops at the first failure; the rest waits for the
/// next round. Returns how many went out.
async fn send_watch_states(inner: &Inner) -> Result<usize> {
    let Some(session) = inner.jellyfin() else {
        return Ok(0);
    };
    let mut sent = 0;
    for state in inner.db.watch_states().await? {
        session
            .client
            .set_user_data(
                &session.user_id,
                &state.item_id,
                state.position_secs,
                state.played,
            )
            .await?;
        inner
            .db
            .watch_state_sent(&state.item_id, state.revision)
            .await?;
        sent += 1;
    }
    if sent > 0 {
        inner.emit(crate::CoreEvent::LibraryChanged);
    }
    Ok(sent)
}

impl Core {
    /// Notes where the user stopped in a downloaded file; Jellyfin hears about it as soon
    /// as it answers.
    pub(crate) async fn record_watch_state(
        &self,
        item_id: &str,
        position_secs: u64,
        played: bool,
    ) -> Result<()> {
        // A watched item starts from the beginning next time, as Jellyfin does it.
        let position = if played { 0 } else { position_secs };
        self.inner
            .db
            .watch_state_put(item_id, position, played)
            .await?;
        self.inner.watch_wake.notify_one();
        Ok(())
    }

    /// Sends what was watched offline to Jellyfin now. Returns how many items went out;
    /// fails if the server still cannot be reached.
    pub async fn send_offline_progress(&self) -> Result<usize> {
        send_watch_states(&self.inner).await
    }

    /// Finished downloads whose file is still there, by item ID.
    pub(crate) async fn local_files(&self) -> Result<HashMap<String, Download>> {
        Ok(self
            .inner
            .db
            .downloads()
            .await?
            .into_iter()
            .filter(|d| d.state == DownloadState::Done && d.path.exists())
            .map(|d| (d.item_id.clone(), d))
            .collect())
    }

    /// The downloaded episodes of a series, in order, for when the server cannot be
    /// reached. Played state and position come from what was watched offline.
    pub(crate) async fn offline_episodes(&self, series_id: &str) -> Result<Vec<Episode>> {
        let states: HashMap<String, (u64, bool)> = self
            .inner
            .db
            .watch_states()
            .await?
            .into_iter()
            .map(|s| (s.item_id, (s.position_secs, s.played)))
            .collect();
        let mut episodes: Vec<Episode> = self
            .local_files()
            .await?
            .into_values()
            .filter(|d| d.title_id == series_id && d.season.is_some())
            .map(|d| {
                let (position_secs, played) = states.get(&d.item_id).copied().unwrap_or((0, false));
                Episode {
                    id: d.item_id,
                    series_id: d.title_id,
                    series_name: d.title,
                    season_number: d.season.unwrap_or(1),
                    number: d.episode.unwrap_or(0),
                    name: d.name,
                    overview: None,
                    runtime_secs: None,
                    played,
                    position_secs,
                    has_image: false,
                    german: None,
                }
            })
            .collect();
        episodes.sort_by_key(|e| (e.season_number == 0, e.season_number, e.number));
        Ok(episodes)
    }

    /// Where the user stopped in an item offline, if Jellyfin has not heard about it yet.
    pub(crate) async fn offline_state(&self, item_id: &str) -> Result<Option<(u64, bool)>> {
        Ok(self
            .inner
            .db
            .watch_states()
            .await?
            .into_iter()
            .find(|s| s.item_id == item_id)
            .map(|s| (s.position_secs, s.played)))
    }

    /// Plays a downloaded movie or episode, from the Downloads page. Works without the
    /// server: the title comes from the cached library, or from the download itself.
    pub async fn play_download(&self, item_id: &str) -> Result<()> {
        let download = self
            .local_files()
            .await?
            .remove(item_id)
            .ok_or_else(|| CoreError::Invalid("This file is not downloaded".to_owned()))?;
        let cached: Vec<LibraryItem> = self
            .inner
            .db
            .cache_get(CACHE_LIBRARY)
            .await?
            .unwrap_or_default();
        let series = download.season.is_some();
        let item = cached
            .into_iter()
            .find(|i| i.id == download.title_id)
            .unwrap_or_else(|| LibraryItem {
                id: download.title_id.clone(),
                kind: if series {
                    ItemKind::Series
                } else {
                    ItemKind::Movie
                },
                name: download.title.clone(),
                overview: None,
                year: None,
                status: None,
                genres: vec![],
                community_rating: None,
                runtime_secs: None,
                provider_ids: Default::default(),
                has_poster: false,
                has_backdrop: false,
                played: false,
                unplayed_count: None,
                position_secs: 0,
                favorite: false,
                german: None,
            });
        self.play(&item, series.then_some(item_id)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unreachable_server_counts_as_offline() {
        let http = |status| {
            CoreError::Jellyfin(musubi_jellyfin::Error::Http {
                status,
                message: String::new(),
            })
        };
        assert!(unreachable(&http(503)));
        assert!(!unreachable(&http(404)));
        assert!(!unreachable(&CoreError::Jellyfin(
            musubi_jellyfin::Error::Unauthorized
        )));
    }
}
