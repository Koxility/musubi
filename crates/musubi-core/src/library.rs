//! Bibliotheksansichten: Jellyfin-Daten, verknüpft mit Zuordnung und AniList-Status.

use std::collections::{HashMap, HashSet};

use musubi_domain::{
    Episode, Featured, Library, LibraryItem, LibraryQuery, LibrarySort, ListEntry, Mapping, Season,
    ShelfItem, is_unsure, resolve_episode,
};
use musubi_store::BannerSource;

use crate::inner::now;
use crate::{Core, CoreError, Result};

pub(crate) const CACHE_LIBRARY: &str = "library.default";
const SHELF_LIMIT: u32 = 24;

/// Titles that take turns in the banner.
const BANNER: usize = 10;
/// Genre shelves on Home, and how many titles make one worth showing.
const GENRES: usize = 2;
const GENRE_MIN: usize = 4;
/// Genres that say nothing in an anime library.
const PLAIN_GENRES: [&str; 2] = ["animation", "anime"];

/// The shelves of Home that follow what the user watches.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HomeShelves {
    /// Started titles first, then the next episode of the other running series.
    pub continue_watching: Vec<ShelfItem>,
    pub latest: Vec<ShelfItem>,
    pub favorites: Vec<ShelfItem>,
}

/// The part of Home that is drawn by chance and stays until it is asked for again.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Showcase {
    pub banner: Vec<Featured>,
    /// Genres with some of their titles, best rated first.
    pub genres: Vec<(String, Vec<ShelfItem>)>,
}

/// One shelf from what was started and what comes next, each series or movie once.
fn merge_continue(started: Vec<ShelfItem>, next_up: Vec<ShelfItem>) -> Vec<ShelfItem> {
    let mut seen = HashSet::new();
    started
        .into_iter()
        .chain(next_up)
        .filter(|item| seen.insert(item.library_id.clone()))
        .collect()
}

/// The libraries the banner picks from; empty means all of them.
fn banner_libraries(
    source: &BannerSource,
    libraries: &[Library],
    configured: &[String],
) -> Vec<String> {
    let all = || configured.to_vec();
    match source {
        BannerSource::All => all(),
        BannerSource::Auto => libraries
            .iter()
            .filter(|l| configured.is_empty() || configured.contains(&l.id))
            .find(|l| l.name.to_lowercase().contains("anime"))
            .map_or_else(all, |l| vec![l.id.clone()]),
        // A library that is gone from the server must not leave Home without a banner.
        BannerSource::Library(id) if libraries.iter().any(|l| l.id == *id) => vec![id.clone()],
        BannerSource::Library(_) => all(),
    }
}

/// Takes turns between the lists, so every library gets its share.
fn interleave<T>(lists: Vec<Vec<T>>, limit: usize) -> Vec<T> {
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut out = Vec::new();
    while out.len() < limit {
        let before = out.len();
        out.extend(lists.iter_mut().filter_map(Iterator::next));
        if out.len() == before {
            break;
        }
    }
    out.truncate(limit);
    out
}

/// Eine Zeile der Bibliothek, wie die GUI sie anzeigt.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryRow {
    pub item: LibraryItem,
    pub mappings: Vec<Mapping>,
    /// AniList-Eintrag des ersten zugeordneten Werks.
    pub entry: Option<ListEntry>,
    /// Die Zuordnung ist ein unsicherer Treffer.
    pub unsure: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeRow {
    pub episode: Episode,
    pub anilist: Option<(i64, u32)>,
    /// Die Episode ist auf AniList bereits als gesehen gezählt.
    pub counted_on_anilist: bool,
}

impl Core {
    /// Loads the shelves of Home. Without the favorites the others still show.
    pub async fn home(&self) -> Result<HomeShelves> {
        let session = self.require_jellyfin()?;
        let favorites = async {
            let query = LibraryQuery {
                favorites_only: true,
                sort: LibrarySort::DateAdded,
                limit: Some(SHELF_LIMIT),
                ..LibraryQuery::default()
            };
            let found = session.client.items(&session.user_id, &query).await;
            Ok(found.map_or_else(
                |error| {
                    tracing::warn!(%error, "could not load the favorites for Home");
                    vec![]
                },
                |(items, _)| items.into_iter().map(ShelfItem::from).collect(),
            ))
        };
        let (started, next_up, latest, favorites) = tokio::try_join!(
            session.client.resume(&session.user_id, SHELF_LIMIT),
            session.client.next_up(&session.user_id, SHELF_LIMIT),
            session.client.latest(&session.user_id, SHELF_LIMIT),
            favorites,
        )?;
        Ok(HomeShelves {
            continue_watching: merge_continue(started, next_up),
            latest,
            favorites,
        })
    }

    /// Draws titles for the banner of Home and genres for its last shelves.
    pub async fn showcase(&self) -> Result<Showcase> {
        let session = self.require_jellyfin()?;
        let config = self.inner.config();
        let libraries = session.client.libraries(&session.user_id).await?;
        let picked = banner_libraries(&config.ui.banner, &libraries, &config.jellyfin.library_ids);
        let sources: Vec<Option<&str>> = if picked.is_empty() {
            vec![None]
        } else {
            picked.iter().map(|id| Some(id.as_str())).collect()
        };
        let mut lists = Vec::new();
        for source in sources {
            lists.push(
                session
                    .client
                    .featured(&session.user_id, source, BANNER as u32)
                    .await?,
            );
        }
        let banner = interleave(lists, BANNER);
        let mut genres = Vec::new();
        // The titles come in random order, and so do their genres.
        let mut seen: HashSet<&str> = HashSet::new();
        for genre in banner.iter().flat_map(|featured| &featured.item.genres) {
            if genres.len() == GENRES {
                break;
            }
            if PLAIN_GENRES.contains(&genre.to_lowercase().as_str()) || !seen.insert(genre) {
                continue;
            }
            let query = LibraryQuery {
                genres: vec![genre.clone()],
                sort: LibrarySort::Rating,
                limit: Some(SHELF_LIMIT),
                ..LibraryQuery::default()
            };
            match session.client.items(&session.user_id, &query).await {
                Ok((items, _)) if items.len() >= GENRE_MIN => {
                    let items = items.into_iter().map(ShelfItem::from).collect();
                    genres.push((genre.clone(), items));
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(%error, "could not load a genre for Home");
                    break;
                }
            }
        }
        Ok(Showcase { banner, genres })
    }

    /// The series or movie with this ID. When the server cannot be reached, the last known
    /// state from the cached library.
    pub async fn library_item(&self, item_id: &str) -> Result<LibraryItem> {
        let session = self.require_jellyfin()?;
        match session.client.item(&session.user_id, item_id).await {
            Ok(item) => item
                .ok_or_else(|| CoreError::Invalid(format!("{item_id} is not a series or movie"))),
            Err(error) => {
                let error = CoreError::from(error);
                if !crate::offline::unreachable(&error) {
                    return Err(error);
                }
                let cached: Vec<LibraryItem> = self
                    .inner
                    .db
                    .cache_get(CACHE_LIBRARY)
                    .await?
                    .unwrap_or_default();
                cached.into_iter().find(|i| i.id == item_id).ok_or(error)
            }
        }
    }

    pub async fn libraries(&self) -> Result<Vec<Library>> {
        let session = self.require_jellyfin()?;
        Ok(session.client.libraries(&session.user_id).await?)
    }

    async fn rows(&self, items: Vec<LibraryItem>) -> Result<Vec<LibraryRow>> {
        let mut mappings: HashMap<String, Vec<Mapping>> = HashMap::new();
        for mapping in self.inner.db.all_mappings().await? {
            mappings
                .entry(mapping.jellyfin_id.clone())
                .or_default()
                .push(mapping);
        }
        Ok(items
            .into_iter()
            .map(|item| {
                let mappings = mappings.remove(&item.id).unwrap_or_default();
                let entry = mappings
                    .first()
                    .and_then(|m| self.inner.entry_for(m.media_id));
                let unsure = is_unsure(&mappings);
                LibraryRow {
                    item,
                    mappings,
                    entry,
                    unsure,
                }
            })
            .collect())
    }

    /// Loads the library from the server. A query without filters is cached, in its order.
    pub async fn library(&self, query: &LibraryQuery) -> Result<Vec<LibraryRow>> {
        let session = self.require_jellyfin()?;
        let configured = self.inner.config().jellyfin.library_ids;
        let mut items = Vec::new();
        if query.library_id.is_none() && !configured.is_empty() {
            for id in configured {
                let mut scoped = query.clone();
                scoped.library_id = Some(id);
                items.extend(session.client.all_items(&session.user_id, &scoped).await?);
            }
        } else {
            items = session.client.all_items(&session.user_id, query).await?;
        }
        let unsorted = LibraryQuery {
            sort: LibrarySort::default(),
            reversed: false,
            ..query.clone()
        };
        if unsorted == LibraryQuery::default() {
            self.inner
                .db
                .cache_put(CACHE_LIBRARY, &items, now())
                .await?;
        }
        self.rows(items).await
    }

    /// Letzter bekannter Stand für sofortige Anzeige beim Start und im Offline-Fall.
    pub async fn cached_library(&self) -> Result<Vec<LibraryRow>> {
        let items: Vec<LibraryItem> = self
            .inner
            .db
            .cache_get(CACHE_LIBRARY)
            .await?
            .unwrap_or_default();
        self.rows(items).await
    }

    pub async fn seasons(&self, series_id: &str) -> Result<Vec<Season>> {
        let session = self.require_jellyfin()?;
        Ok(session.client.seasons(&session.user_id, series_id).await?)
    }

    /// The episodes of a series. When the server cannot be reached, the downloaded ones.
    pub async fn episodes(&self, series_id: &str) -> Result<Vec<EpisodeRow>> {
        let session = self.require_jellyfin()?;
        let episodes = match session.client.episodes(&session.user_id, series_id).await {
            Ok(episodes) => episodes,
            Err(error) => {
                let error = CoreError::from(error);
                let downloaded = if crate::offline::unreachable(&error) {
                    self.offline_episodes(series_id).await?
                } else {
                    vec![]
                };
                if downloaded.is_empty() {
                    return Err(error);
                }
                downloaded
            }
        };
        let mappings = self.inner.db.mappings_for(series_id).await?;
        Ok(episodes
            .into_iter()
            .map(|episode| {
                let anilist = resolve_episode(&mappings, episode.season_number, episode.number);
                let counted_on_anilist = anilist.is_some_and(|(media, ep)| {
                    self.inner
                        .entry_for(media)
                        .is_some_and(|entry| entry.progress >= ep)
                });
                EpisodeRow {
                    episode,
                    anilist,
                    counted_on_anilist,
                }
            })
            .collect())
    }

    pub async fn set_played(&self, item_id: &str, played: bool) -> Result<()> {
        let session = self.require_jellyfin()?;
        session
            .client
            .set_played(&session.user_id, item_id, played)
            .await?;
        self.inner.emit(crate::CoreEvent::LibraryChanged);
        Ok(())
    }

    /// Adds a series or movie to the Jellyfin favorites or removes it.
    pub async fn set_favorite(&self, item_id: &str, favorite: bool) -> Result<()> {
        let session = self.require_jellyfin()?;
        session
            .client
            .set_favorite(&session.user_id, item_id, favorite)
            .await?;
        self.inner.emit(crate::CoreEvent::LibraryChanged);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, library_id: &str) -> ShelfItem {
        ShelfItem {
            id: id.into(),
            library_id: library_id.into(),
            is_episode: id != library_id,
            title: String::new(),
            subtitle: None,
            overview: None,
            year: None,
            runtime_secs: None,
            position_secs: 0,
            has_image: false,
        }
    }

    fn library(id: &str, name: &str) -> Library {
        Library {
            id: id.into(),
            name: name.into(),
            collection_type: None,
        }
    }

    #[test]
    fn continue_watching_starts_with_started_titles_and_names_each_once() {
        let started = vec![item("a3", "a"), item("film", "film"), item("a4", "a")];
        let next_up = vec![item("b1", "b"), item("a5", "a"), item("c2", "c")];
        let ids: Vec<String> = merge_continue(started, next_up)
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(ids, ["a3", "film", "b1", "c2"]);
    }

    #[test]
    fn the_banner_prefers_the_anime_library_and_survives_a_missing_one() {
        let libraries = [library("1", "Filme"), library("2", "Anime Serien")];
        let pick =
            |source, configured: &[String]| banner_libraries(&source, &libraries, configured);
        assert_eq!(pick(BannerSource::Auto, &[]), ["2"]);
        assert_eq!(pick(BannerSource::Auto, &["1".into()]), ["1"]);
        assert!(pick(BannerSource::All, &[]).is_empty());
        assert_eq!(pick(BannerSource::Library("1".into()), &[]), ["1"]);
        assert!(pick(BannerSource::Library("gone".into()), &[]).is_empty());
    }

    #[test]
    fn libraries_take_turns_in_the_banner() {
        assert_eq!(interleave(vec![vec![1, 2, 3], vec![9]], 3), [1, 9, 2]);
        assert_eq!(interleave(vec![vec![1], vec![]], 5), [1]);
        assert!(interleave::<u8>(vec![], 5).is_empty());
    }
}
