//! Desktop notifications when an episode of a title the user watches has aired.
//!
//! The times come from the AniList list Musubi already has, so waiting costs no requests.
//! "Aired" says nothing about the user's own server; the episode may arrive there later.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use musubi_domain::{ListEntry, MediaKind, airing_entries};

use crate::inner::{Inner, now};
use crate::{Core, CoreEvent, Result};

const POLL_INTERVAL: Duration = Duration::from_secs(60);
/// Episodes that aired while Musubi was closed are still announced for a day.
const CATCH_UP_SECS: i64 = 24 * 60 * 60;
/// The last announced episode per work. Cleared with the other AniList data on logout.
const CACHE_ANNOUNCED: &str = "anilist.announced";

type Announced = HashMap<i64, u32>;

/// An episode that has just aired.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Aired {
    media_id: i64,
    episode: u32,
    title: String,
}

/// Episodes in `entries` whose time has come and that were not announced or watched yet.
fn due(entries: &[ListEntry], announced: &Announced, now: i64) -> Vec<Aired> {
    airing_entries(entries)
        .into_iter()
        .filter_map(|entry| {
            let next = entry.media.next_airing?;
            let recent = (now - CATCH_UP_SECS..=now).contains(&next.airing_at);
            let known = announced
                .get(&entry.media.id)
                .is_some_and(|episode| *episode >= next.episode);
            (recent && !known && entry.progress < next.episode).then(|| Aired {
                media_id: entry.media.id,
                episode: next.episode,
                title: entry.media.title.preferred().to_owned(),
            })
        })
        .collect()
}

/// Returns what has aired and remembers it as announced, also across restarts.
async fn take_due(inner: &Inner, entries: &[ListEntry]) -> Result<Vec<Aired>> {
    if !inner.config().notifications.new_episodes {
        return Ok(vec![]);
    }
    let mut announced: Announced = inner
        .db
        .cache_get(CACHE_ANNOUNCED)
        .await?
        .unwrap_or_default();
    let aired = due(entries, &announced, now());
    if !aired.is_empty() {
        announced.extend(aired.iter().map(|a| (a.media_id, a.episode)));
        inner
            .db
            .cache_put(CACHE_ANNOUNCED, &announced, now())
            .await?;
    }
    Ok(aired)
}

async fn send(bus: &zbus::Connection, title: &str, body: &str) -> zbus::Result<()> {
    let actions: [&str; 0] = [];
    let hints = HashMap::from([("desktop-entry", zbus::zvariant::Value::from("musubi"))]);
    bus.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        // Replaces no earlier notification (0) and stays as long as the desktop likes (-1).
        &(
            "Musubi",
            0u32,
            "musubi",
            title,
            body,
            &actions[..],
            hints,
            -1i32,
        ),
    )
    .await?;
    Ok(())
}

async fn announce(inner: &Inner, aired: &[Aired]) {
    let bus = zbus::Connection::session().await;
    for Aired { episode, title, .. } in aired {
        let sent = match &bus {
            Ok(bus) => send(bus, title, &format!("Episode {episode} has aired.")).await,
            Err(error) => Err(error.clone()),
        };
        if let Err(error) = sent {
            tracing::warn!(%error, "the desktop shows no notifications");
            inner.emit(CoreEvent::Notice {
                ok: true,
                message: format!("Episode {episode} of {title} has aired"),
            });
        }
    }
}

impl Core {
    /// Announces new episodes for as long as the core lives. Only for a running window: a
    /// command such as `musubi sync` must not notify anyone.
    pub fn watch_airings(&self) {
        // Taken before anything reloads the list, which would move it on to the episodes
        // after the ones that aired while Musubi was closed.
        let mut last = self.inner.list(MediaKind::Anime);
        let weak = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            loop {
                let Some(inner) = weak.upgrade() else { return };
                // The list from the last round too, in case a reload replaced it since.
                let current = inner.list(MediaKind::Anime);
                for entries in [std::mem::replace(&mut last, current.clone()), current] {
                    match take_due(&inner, &entries).await {
                        Ok(aired) if aired.is_empty() => {}
                        Ok(aired) => {
                            announce(&inner, &aired).await;
                            let core = Core {
                                inner: Arc::clone(&inner),
                            };
                            // Brings the time of the episode after it.
                            if let Err(error) = core.refresh_list(MediaKind::Anime).await {
                                tracing::debug!(%error, "list not reloaded after an airing");
                            }
                        }
                        Err(error) => tracing::warn!(%error, "could not check for new episodes"),
                    }
                }
                drop(inner);
                tokio::time::sleep(POLL_INTERVAL).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use musubi_domain::{ListStatus, Media, NextAiring};

    use super::*;
    use crate::anilist_ops::placeholder_entry;
    use crate::{CoreOptions, Paths};

    fn entry(media_id: i64, airing_at: i64, episode: u32) -> ListEntry {
        let media = Media {
            id: media_id,
            next_airing: Some(NextAiring { airing_at, episode }),
            ..Media::default()
        };
        placeholder_entry(media, ListStatus::Current)
    }

    #[test]
    fn only_fresh_unwatched_episodes_are_due() {
        let now = 1_000_000;
        let mut watched = entry(4, now - 10, 5);
        watched.progress = 5;
        let mut planned = entry(5, now - 10, 5);
        planned.status = ListStatus::Planning;
        let entries = [
            entry(1, now, 5),
            entry(2, now + 1, 5),
            entry(3, now - CATCH_UP_SECS - 1, 5),
            watched,
            planned,
        ];
        let ids = |announced: &Announced| -> Vec<i64> {
            due(&entries, announced, now)
                .iter()
                .map(|a| a.media_id)
                .collect()
        };
        assert_eq!(ids(&Announced::new()), vec![1]);
        assert_eq!(ids(&Announced::from([(1, 4)])), vec![1]);
        assert!(ids(&Announced::from([(1, 5)])).is_empty());
    }

    #[tokio::test]
    async fn an_episode_is_announced_once_even_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Core::open(Paths::under(dir.path()).unwrap(), CoreOptions::default());
        let entries = [entry(1, now() - 5, 3)];

        let core = open().await.unwrap();
        core.update_config(|c| c.notifications.new_episodes = false)
            .unwrap();
        assert!(take_due(&core.inner, &entries).await.unwrap().is_empty());
        core.update_config(|c| c.notifications.new_episodes = true)
            .unwrap();
        assert_eq!(take_due(&core.inner, &entries).await.unwrap().len(), 1);
        drop(core);

        let core = open().await.unwrap();
        assert!(take_due(&core.inner, &entries).await.unwrap().is_empty());
        let next = [entry(1, now() - 5, 4)];
        assert_eq!(take_due(&core.inner, &next).await.unwrap()[0].episode, 4);
    }
}
