//! Notifications when an episode the user waits for has arrived on their Jellyfin server.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use musubi_domain::{Episode, resolve_episode};

use crate::desktop::notify;
use crate::inner::now;
use crate::{Core, CoreEvent, Result};

const POLL_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// The start of the app has enough to load already.
const FIRST_CHECK: Duration = Duration::from_secs(60);
/// Of the newest `FETCHED` episodes only the first `CONSIDERED` can be new. The rest is
/// remembered so that an old episode moving up, after others were deleted, is not mistaken
/// for a new one.
const FETCHED: u32 = 100;
const CONSIDERED: usize = 50;
/// Episodes seen before, newest last. Cleared with the library on logout.
const CACHE_SEEN: &str = "library.arrivals";
const REMEMBERED: usize = 2000;

/// New episodes of one series that the user has not watched yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    pub series: String,
    /// The first of them, such as `S2:E5`.
    pub first: String,
    pub count: usize,
}

impl Arrival {
    fn text(&self) -> String {
        match self.count {
            1 => format!("{} is on your server.", self.first),
            n => format!("{} and {} more are on your server.", self.first, n - 1),
        }
    }
}

/// Names an episode by its place, not by its ID: a better file for an old episode gets a new
/// ID, but is nothing new to watch.
fn key(episode: &Episode) -> String {
    format!(
        "{}:{}:{}",
        episode.series_id, episode.season_number, episode.number
    )
}

impl Core {
    /// Episodes that arrived since the last call and that the user waits for: their title is
    /// on the watching list and they are not watched. The first call only takes stock.
    pub async fn new_arrivals(&self) -> Result<Vec<Arrival>> {
        let db = &self.inner.db;
        if !self.config().notifications.on_server {
            // Switched on again, it starts afresh instead of announcing the time between.
            db.clear_prefix(CACHE_SEEN).await?;
            return Ok(vec![]);
        }
        let Some(jellyfin) = self.inner.jellyfin() else {
            return Ok(vec![]);
        };
        let newest = jellyfin
            .client
            .recent_episodes(&jellyfin.user_id, FETCHED)
            .await?;
        let seen: Option<Vec<String>> = db.cache_get(CACHE_SEEN).await?;
        let first_time = seen.is_none();
        let mut seen = seen.unwrap_or_default();

        let mut waiting: BTreeMap<String, Vec<Episode>> = BTreeMap::new();
        let mut any_new = false;
        for (place, episode) in newest.into_iter().enumerate() {
            let key = key(&episode);
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            if first_time || place >= CONSIDERED {
                continue;
            }
            any_new = true;
            if !episode.played && self.waits_for(&episode).await? {
                waiting
                    .entry(episode.series_id.clone())
                    .or_default()
                    .push(episode);
            }
        }
        seen.drain(..seen.len().saturating_sub(REMEMBERED));
        db.cache_put(CACHE_SEEN, &seen, now()).await?;
        if any_new {
            self.inner.emit(CoreEvent::LibraryChanged);
        }
        Ok(waiting
            .into_values()
            .filter_map(|episodes| {
                let first = episodes
                    .iter()
                    .min_by_key(|e| (e.season_number, e.number))?;
                Some(Arrival {
                    series: first.series_name.clone(),
                    first: format!("S{}:E{}", first.season_number, first.number),
                    count: episodes.len(),
                })
            })
            .collect())
    }

    async fn waits_for(&self, episode: &Episode) -> Result<bool> {
        let mappings = self.inner.db.mappings_for(&episode.series_id).await?;
        let Some((media_id, number)) =
            resolve_episode(&mappings, episode.season_number, episode.number)
        else {
            return Ok(false);
        };
        Ok(self
            .entry_for(media_id)
            .is_some_and(|entry| entry.is_watching() && entry.progress < number))
    }

    /// Announces new episodes on the server for as long as the core lives. Like
    /// [`Core::watch_airings`] only for the running app.
    pub fn watch_arrivals(&self) {
        let weak = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            tokio::time::sleep(FIRST_CHECK).await;
            loop {
                let Some(inner) = weak.upgrade() else { return };
                let core = Core { inner };
                match core.new_arrivals().await {
                    Ok(arrivals) => {
                        for arrival in arrivals {
                            notify::announce(&core.inner, &arrival.series, &arrival.text()).await;
                        }
                    }
                    // The server may just be off; the next round asks again.
                    Err(error) => tracing::debug!(%error, "could not look for new episodes"),
                }
                drop(core);
                tokio::time::sleep(POLL_INTERVAL).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_episodes_share_one_line() {
        let mut arrival = Arrival {
            series: "Frieren".into(),
            first: "S1:E5".into(),
            count: 1,
        };
        assert_eq!(arrival.text(), "S1:E5 is on your server.");
        arrival.count = 3;
        assert_eq!(arrival.text(), "S1:E5 and 2 more are on your server.");
    }
}
