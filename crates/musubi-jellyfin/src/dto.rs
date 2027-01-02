//! Antwort-Strukturen der Jellyfin-API und ihre Umwandlung in Fachtypen.

use std::collections::BTreeMap;

use musubi_domain::{
    Episode, Featured, ItemKind, LibraryItem, Previews, Segment, SegmentKind, ShelfItem, Trailer,
    german_track,
};
use serde::Deserialize;

use crate::{TICKS_PER_SECOND, provider_map, ticks_to_secs};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PublicInfoDto {
    pub server_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthDto {
    pub access_token: String,
    pub user: UserDto,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct QuickConnectDto {
    pub secret: String,
    pub code: String,
    pub authenticated: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct UserDto {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PagedDto<T> {
    pub items: Vec<T>,
    pub total_record_count: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaSegmentDto {
    #[serde(rename = "Type")]
    pub kind: String,
    pub start_ticks: u64,
    pub end_ticks: u64,
}

impl MediaSegmentDto {
    /// `None` for kinds Musubi does not skip, such as commercials, and for empty ranges.
    pub fn into_segment(self) -> Option<Segment> {
        let kind = match self.kind.as_str() {
            "Intro" => SegmentKind::Intro,
            "Recap" => SegmentKind::Recap,
            "Outro" => SegmentKind::Outro,
            _ => return None,
        };
        let secs = |ticks: u64| ticks as f64 / TICKS_PER_SECOND as f64;
        (self.end_ticks > self.start_ticks).then(|| Segment {
            kind,
            start: secs(self.start_ticks),
            end: secs(self.end_ticks),
        })
    }
}

/// The preview pictures of an item, by media source and picture width.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TrickplayDto {
    trickplay: Option<BTreeMap<String, BTreeMap<String, TrickplayInfoDto>>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct TrickplayInfoDto {
    width: u32,
    height: u32,
    tile_width: u32,
    tile_height: u32,
    thumbnail_count: u32,
    /// Milliseconds between two pictures.
    interval: u32,
}

/// Wider pictures than this only cost memory; the seek bar shows them small.
const PREVIEW_WIDTH: u32 = 320;

impl TrickplayDto {
    pub fn into_previews(self, item_id: &str) -> Option<Previews> {
        let mut sources = self.trickplay?;
        // Of several versions, the one that plays by default carries the item's own ID.
        let source_id = sources
            .contains_key(item_id)
            .then(|| item_id.to_owned())
            .or_else(|| sources.keys().next().cloned())?;
        let info = sources
            .remove(&source_id)?
            .into_values()
            .min_by_key(|info| info.width.abs_diff(PREVIEW_WIDTH))?;
        Some(Previews {
            item_id: item_id.to_owned(),
            source_id,
            width: info.width,
            height: info.height,
            columns: info.tile_width,
            rows: info.tile_height,
            count: info.thumbnail_count,
            interval: f64::from(info.interval) / 1000.0,
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserDataDto {
    pub played: bool,
    pub unplayed_item_count: Option<u32>,
    pub playback_position_ticks: u64,
    pub is_favorite: bool,
    pub last_played_date: Option<String>,
}

impl UserDataDto {
    /// When the item was played last, cut to seconds. The server always answers in UTC, so
    /// the text sorts by time.
    fn last_played(&self) -> Option<String> {
        let date = self.last_played_date.as_deref()?;
        date.get(..19).map(str::to_owned)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ItemDto {
    pub id: String,
    pub name: String,
    #[serde(rename = "Type")]
    pub item_type: Option<String>,
    pub collection_type: Option<String>,
    pub overview: Option<String>,
    pub production_year: Option<i32>,
    pub status: Option<String>,
    pub genres: Option<Vec<String>>,
    pub community_rating: Option<f32>,
    pub run_time_ticks: Option<u64>,
    pub provider_ids: Option<BTreeMap<String, Option<String>>>,
    pub image_tags: Option<BTreeMap<String, Option<String>>>,
    pub backdrop_image_tags: Option<Vec<String>>,
    pub user_data: Option<UserDataDto>,
    pub series_id: Option<String>,
    pub series_name: Option<String>,
    pub index_number: Option<u32>,
    pub parent_index_number: Option<u32>,
    pub path: Option<String>,
    pub child_count: Option<u32>,
    pub recursive_item_count: Option<u32>,
    pub local_trailer_count: Option<u32>,
    pub remote_trailers: Option<Vec<MediaUrlDto>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaUrlDto {
    pub url: Option<String>,
}

impl ItemDto {
    fn has_primary(&self) -> bool {
        self.image_tags
            .as_ref()
            .is_some_and(|tags| tags.contains_key("Primary"))
    }

    pub fn into_library_item(self) -> Option<LibraryItem> {
        let kind = match self.item_type.as_deref() {
            Some("Series") => ItemKind::Series,
            Some("Movie") => ItemKind::Movie,
            _ => return None,
        };
        let has_poster = self.has_primary();
        let has_backdrop = self
            .backdrop_image_tags
            .as_ref()
            .is_some_and(|tags| !tags.is_empty());
        let user = self.user_data.unwrap_or_default();
        Some(LibraryItem {
            id: self.id,
            kind,
            name: self.name,
            overview: self.overview,
            year: self.production_year,
            status: self.status,
            genres: musubi_domain::shared_genres(self.genres.unwrap_or_default()),
            community_rating: self.community_rating,
            runtime_secs: self.run_time_ticks.map(ticks_to_secs),
            provider_ids: provider_map(self.provider_ids),
            has_poster,
            has_backdrop,
            played: user.played,
            unplayed_count: user.unplayed_item_count,
            position_secs: ticks_to_secs(user.playback_position_ticks),
            favorite: user.is_favorite,
            // A series' path is its folder, which says nothing about the files in it.
            german: self
                .path
                .as_deref()
                .filter(|_| kind == ItemKind::Movie)
                .and_then(german_track),
        })
    }

    /// A file on the server wins over a link, because it plays inside Musubi.
    fn trailer(&self) -> Option<Trailer> {
        if self.local_trailer_count.is_some_and(|count| count > 0) {
            return Some(Trailer::File);
        }
        // The address comes from metadata providers and goes to the desktop's URL opener.
        self.remote_trailers
            .iter()
            .flatten()
            .filter_map(|trailer| trailer.url.as_deref())
            .find(|url| url.starts_with("https://") || url.starts_with("http://"))
            .map(|url| Trailer::Web(url.to_owned()))
    }

    pub fn into_featured(self) -> Option<Featured> {
        let trailer = self.trailer();
        let (seasons, episodes) = (self.child_count, self.recursive_item_count);
        let item = self.into_library_item()?;
        let series = item.kind == ItemKind::Series;
        Some(Featured {
            seasons: seasons.filter(|n| series && *n > 0),
            episodes: episodes.filter(|n| series && *n > 0),
            trailer,
            item,
        })
    }

    pub fn into_episode(self, series_id: &str) -> Episode {
        let has_image = self.has_primary();
        let user = self.user_data.unwrap_or_default();
        Episode {
            id: self.id,
            series_id: series_id.to_owned(),
            series_name: self.series_name.unwrap_or_default(),
            season_number: self.parent_index_number.unwrap_or(1),
            number: self.index_number.unwrap_or(0),
            name: self.name,
            overview: self.overview,
            runtime_secs: self.run_time_ticks.map(ticks_to_secs),
            played: user.played,
            position_secs: ticks_to_secs(user.playback_position_ticks),
            has_image,
            german: self.path.as_deref().and_then(german_track),
        }
    }

    /// The series of an episode and when that episode was played.
    pub fn into_played(self) -> Option<(String, String)> {
        let played = self.user_data?.last_played()?;
        Some((self.series_id?, played))
    }

    /// Episoden, Filme und Serien können auf der Startseite stehen, alles andere nicht.
    pub fn into_shelf_item(self) -> Option<ShelfItem> {
        let is_episode = match self.item_type.as_deref() {
            Some("Episode") => true,
            Some("Movie" | "Series") => false,
            _ => return None,
        };
        let library_id = if is_episode {
            self.series_id.clone()?
        } else {
            self.id.clone()
        };
        let has_image = self.has_primary();
        let user = self.user_data.unwrap_or_default();
        let (title, subtitle) = if is_episode {
            let subtitle = format!(
                "S{}:E{} · {}",
                self.parent_index_number.unwrap_or(1),
                self.index_number.unwrap_or(0),
                self.name
            );
            (self.series_name.unwrap_or(self.name), Some(subtitle))
        } else {
            (self.name, None)
        };
        Some(ShelfItem {
            id: self.id,
            library_id,
            is_episode,
            title,
            subtitle,
            overview: self.overview,
            year: self.production_year,
            runtime_secs: self.run_time_ticks.map(ticks_to_secs),
            last_played: user.last_played(),
            position_secs: ticks_to_secs(user.playback_position_ticks),
            has_image,
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackInfoDto {
    pub media_sources: Vec<MediaSourceDto>,
    pub play_session_id: Option<String>,
    pub error_code: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaSourceDto {
    pub id: String,
    #[serde(rename = "ETag")]
    pub e_tag: Option<String>,
    pub size: Option<u64>,
    pub container: Option<String>,
    pub supports_direct_play: bool,
    pub supports_direct_stream: bool,
    pub transcoding_url: Option<String>,
    pub media_streams: Vec<MediaStreamDto>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaStreamDto {
    #[serde(rename = "Type")]
    pub stream_type: Option<String>,
    pub index: u32,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub display_title: Option<String>,
    pub is_external: bool,
    pub delivery_method: Option<String>,
    pub delivery_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use musubi_domain::GermanTrack;

    #[test]
    fn the_german_track_comes_from_files_never_from_a_series_folder() {
        let dto = |kind: &str| -> ItemDto {
            serde_json::from_value(serde_json::json!({
                "Id": "1", "Name": "Show", "Type": kind, "Path": "/anime/Show German Sub.mkv",
            }))
            .expect("valid item")
        };
        let german = |kind| dto(kind).into_library_item().and_then(|item| item.german);
        assert_eq!(german("Movie"), Some(GermanTrack::Sub));
        assert_eq!(german("Series"), None);
        assert_eq!(
            dto("Episode").into_episode("s").german,
            Some(GermanTrack::Sub)
        );
    }
}
