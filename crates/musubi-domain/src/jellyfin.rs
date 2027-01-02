//! Jellyfin-Fachtypen: Bibliotheken, Serien, Filme, Staffeln, Episoden.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::GermanTrack;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    pub id: String,
    pub name: String,
    pub collection_type: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemKind {
    Series,
    Movie,
}

/// Serie oder Film aus der Bibliothek.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryItem {
    pub id: String,
    pub kind: ItemKind,
    pub name: String,
    pub overview: Option<String>,
    pub year: Option<i32>,
    /// z. B. `Continuing` oder `Ended`.
    pub status: Option<String>,
    pub genres: Vec<String>,
    pub community_rating: Option<f32>,
    pub runtime_secs: Option<u64>,
    pub provider_ids: BTreeMap<String, String>,
    pub has_poster: bool,
    /// Fehlt in Zwischenspeichern aus älteren Versionen.
    #[serde(default)]
    pub has_backdrop: bool,
    pub played: bool,
    pub unplayed_count: Option<u32>,
    pub position_secs: u64,
    /// Marked as a favorite in Jellyfin. Missing in caches from older versions.
    #[serde(default)]
    pub favorite: bool,
    /// German audio or subtitles named by a movie's file. Series carry it per episode.
    #[serde(default)]
    pub german: Option<GermanTrack>,
}

/// Eintrag eines Regals auf der Startseite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub id: String,
    /// Serie einer Episode, sonst das Item selbst.
    pub library_id: String,
    pub is_episode: bool,
    /// Serientitel bei Episoden, sonst der Name des Films oder der Serie.
    pub title: String,
    /// Bei Episoden z. B. `S1:E3 · Name`.
    pub subtitle: Option<String>,
    pub overview: Option<String>,
    pub year: Option<i32>,
    pub runtime_secs: Option<u64>,
    pub position_secs: u64,
    pub has_image: bool,
    /// When it was played last, as `2026-12-26T20:15:00` in UTC. For the next episode of a
    /// series, when the series was.
    pub last_played: Option<String>,
}

impl ShelfItem {
    /// Gesehener Anteil von 0 bis 1, falls die Laufzeit bekannt ist.
    pub fn progress(&self) -> Option<f32> {
        let runtime = self.runtime_secs.filter(|r| *r > 0)?;
        (self.position_secs > 0).then(|| (self.position_secs as f32 / runtime as f32).min(1.0))
    }
}

/// A trailer Jellyfin knows for a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trailer {
    /// A file on the server.
    File,
    /// The address of a web page, usually on YouTube.
    Web(String),
}

/// A title for the banner on Home, with what the banner shows beyond the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Featured {
    pub item: LibraryItem,
    /// Missing for movies.
    pub seasons: Option<u32>,
    pub episodes: Option<u32>,
    pub trailer: Option<Trailer>,
}

impl From<LibraryItem> for ShelfItem {
    fn from(item: LibraryItem) -> Self {
        Self {
            library_id: item.id.clone(),
            id: item.id,
            is_episode: false,
            title: item.name,
            subtitle: None,
            overview: item.overview,
            year: item.year,
            runtime_secs: item.runtime_secs,
            position_secs: item.position_secs,
            has_image: item.has_poster,
            last_played: None,
        }
    }
}

impl LibraryItem {
    /// Sucht eine Provider-ID ohne Rücksicht auf Groß-/Kleinschreibung.
    pub fn provider_id(&self, names: &[&str]) -> Option<&str> {
        find_provider_id(&self.provider_ids, names)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Season {
    pub id: String,
    pub name: String,
    pub number: u32,
    /// Manche Metadaten-Plugins setzen AniList- oder MAL-IDs pro Staffel.
    #[serde(default)]
    pub provider_ids: BTreeMap<String, String>,
    #[serde(default)]
    pub year: Option<i32>,
}

impl Season {
    /// Sucht eine Provider-ID ohne Rücksicht auf Groß-/Kleinschreibung.
    pub fn provider_id(&self, names: &[&str]) -> Option<&str> {
        find_provider_id(&self.provider_ids, names)
    }
}

fn find_provider_id<'a>(ids: &'a BTreeMap<String, String>, names: &[&str]) -> Option<&'a str> {
    ids.iter()
        .find(|(key, _)| names.iter().any(|n| key.eq_ignore_ascii_case(n)))
        .map(|(_, value)| value.as_str())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    pub id: String,
    pub series_id: String,
    pub series_name: String,
    pub season_number: u32,
    pub number: u32,
    pub name: String,
    pub overview: Option<String>,
    pub runtime_secs: Option<u64>,
    pub played: bool,
    pub position_secs: u64,
    pub has_image: bool,
    /// German audio or subtitles named by the episode's file.
    #[serde(default)]
    pub german: Option<GermanTrack>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LibrarySort {
    #[default]
    Name,
    Year,
    DateAdded,
    Rating,
}

/// Such- und Filterkriterien für die Bibliothek.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryQuery {
    pub library_id: Option<String>,
    pub search: Option<String>,
    pub genres: Vec<String>,
    pub years: Vec<i32>,
    /// `Continuing` oder `Ended`.
    pub status: Option<String>,
    pub kind: Option<ItemKind>,
    pub unplayed_only: bool,
    /// Only titles the user marked as a favorite in Jellyfin.
    pub favorites_only: bool,
    pub sort: LibrarySort,
    /// Turns the usual order of `sort` around. Names usually run from A to Z, everything else
    /// from the newest or best down.
    pub reversed: bool,
    pub start: u32,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LibraryFilters {
    pub genres: Vec<String>,
    pub years: Vec<i32>,
}

impl LibraryFilters {
    /// The genres and years that occur in `items`: genres by name, years newest first.
    pub fn of<'a>(items: impl IntoIterator<Item = &'a LibraryItem>) -> Self {
        let (mut genres, mut years) = (BTreeSet::new(), BTreeSet::new());
        for item in items {
            genres.extend(item.genres.iter().cloned());
            years.extend(item.year);
        }
        Self {
            genres: genres.into_iter().collect(),
            years: years.into_iter().rev().collect(),
        }
    }
}
