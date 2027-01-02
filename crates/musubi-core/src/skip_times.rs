//! Asks TheIntroDB for the parts to skip when the Jellyfin server knows none.
//!
//! Its terms allow requests from the viewer's own device and keeping an answer for the
//! length of a session. So answers stay in memory and are never written to disk.

use musubi_domain::{ItemKind, LibraryItem, Segment, SegmentKind};
use reqwest::StatusCode;
use serde::Deserialize;

use crate::Result;
use crate::inner::Inner;

const ENDPOINT: &str = "https://api.theintrodb.org/v4";

/// Names one episode or movie to TheIntroDB. Nothing in it tells who is watching.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct SkipQuery {
    id: (&'static str, String),
    /// Season and episode; missing for a movie.
    episode: Option<(u32, u32)>,
    runtime_secs: Option<u64>,
}

impl SkipQuery {
    /// `None` when Jellyfin has no ID for the title that TheIntroDB understands.
    pub fn new(
        item: &LibraryItem,
        season: u32,
        number: u32,
        runtime_secs: Option<u64>,
    ) -> Option<Self> {
        let numeric = |id: &&str| id.parse::<u32>().is_ok_and(|n| n > 0);
        let id = if let Some(id) = item.provider_id(&["Tvdb"]).filter(numeric) {
            ("tvdb_id", id)
        } else if let Some(id) = item.provider_id(&["Tmdb"]).filter(numeric) {
            ("tmdb_id", id)
        } else {
            let id = item.provider_id(&["Imdb"])?;
            ("imdb_id", id.starts_with("tt").then_some(id)?)
        };
        Some(Self {
            id: (id.0, id.1.to_owned()),
            episode: (item.kind == ItemKind::Series).then_some((season, number)),
            runtime_secs: runtime_secs.filter(|secs| *secs > 0),
        })
    }

    fn parameters(&self) -> Vec<(&'static str, String)> {
        let mut parameters = vec![self.id.clone()];
        if let Some((season, number)) = self.episode {
            parameters.push(("season", season.to_string()));
            parameters.push(("episode", number.to_string()));
        }
        if let Some(secs) = self.runtime_secs {
            parameters.push(("duration_ms", (secs * 1000).to_string()));
        }
        parameters
    }
}

/// A missing start means the beginning of the video, a missing end its end.
#[derive(Debug, Deserialize)]
struct Span {
    start_ms: Option<u64>,
    end_ms: Option<u64>,
}

/// The answer without its previews: those are worth watching or come after the credits.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Answer {
    intro: Vec<Span>,
    recap: Vec<Span>,
    credits: Vec<Span>,
}

impl Answer {
    fn into_segments(self, runtime_secs: Option<u64>) -> Vec<Segment> {
        let runtime = runtime_secs.map(|secs| secs as f64);
        let mut segments: Vec<Segment> = [
            (SegmentKind::Intro, self.intro),
            (SegmentKind::Recap, self.recap),
            (SegmentKind::Outro, self.credits),
        ]
        .into_iter()
        .flat_map(|(kind, spans)| spans.into_iter().map(move |span| (kind, span)))
        .filter_map(|(kind, span)| {
            let start = span.start_ms.unwrap_or(0) as f64 / 1000.0;
            let end = span.end_ms.map(|ms| ms as f64 / 1000.0).or(runtime)?;
            // Times of a longer cut must not lead past the end of this one.
            let end = runtime.map_or(end, |runtime| end.min(runtime));
            (start < end).then_some(Segment { kind, start, end })
        })
        .collect();
        segments.sort_by(|a, b| a.start.total_cmp(&b.start));
        segments
    }
}

impl Inner {
    /// The skippable parts TheIntroDB knows for this episode or movie, or none.
    pub(crate) async fn skip_times(&self, query: SkipQuery) -> Result<Vec<Segment>> {
        if let Some(known) = self
            .skip_times
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&query)
        {
            return Ok(known.clone());
        }
        let endpoint = self.skip_times_endpoint.as_deref().unwrap_or(ENDPOINT);
        let response = self
            .http
            .get(format!("{endpoint}/media"))
            .query(&query.parameters())
            .send()
            .await?;
        let segments = if response.status() == StatusCode::NOT_FOUND {
            vec![]
        } else {
            let answer: Answer = response.error_for_status()?.json().await?;
            answer.into_segments(query.runtime_secs)
        };
        self.skip_times
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(query, segments.clone());
        Ok(segments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: ItemKind, ids: &[(&str, &str)]) -> LibraryItem {
        LibraryItem {
            id: "s1".into(),
            kind,
            name: "Show".into(),
            overview: None,
            year: None,
            status: None,
            genres: vec![],
            community_rating: None,
            runtime_secs: None,
            provider_ids: ids
                .iter()
                .map(|(name, id)| ((*name).to_owned(), (*id).to_owned()))
                .collect(),
            has_poster: false,
            has_backdrop: false,
            played: false,
            unplayed_count: None,
            position_secs: 0,
            favorite: false,
            german: None,
        }
    }

    fn asked_id(ids: &[(&str, &str)]) -> Option<(&'static str, String)> {
        SkipQuery::new(&item(ItemKind::Series, ids), 1, 2, None).map(|q| q.id)
    }

    #[test]
    fn the_id_the_service_knows_best_is_used() {
        let all = [("Imdb", "tt2560140"), ("Tmdb", "1429"), ("Tvdb", "267440")];
        assert_eq!(asked_id(&all), Some(("tvdb_id", "267440".into())));
        assert_eq!(asked_id(&all[..2]), Some(("tmdb_id", "1429".into())));
        assert_eq!(asked_id(&all[..1]), Some(("imdb_id", "tt2560140".into())));
        assert_eq!(
            asked_id(&[("Tvdb", "attack-on-titan"), ("Tmdb", "1429")]),
            Some(("tmdb_id", "1429".into())),
            "a malformed ID is passed over"
        );
        assert_eq!(asked_id(&[("AniList", "16498")]), None);
    }

    #[test]
    fn a_movie_is_asked_for_without_an_episode() {
        let ids = [("Tmdb", "129")];
        let movie = SkipQuery::new(&item(ItemKind::Movie, &ids), 1, 1, Some(7200)).unwrap();
        assert_eq!(
            movie.parameters(),
            [
                ("tmdb_id", "129".to_owned()),
                ("duration_ms", "7200000".to_owned())
            ]
        );
    }

    #[test]
    fn open_ends_reach_to_the_edges_of_the_video() {
        let answer = r#"{"tvdb_id": 1, "type": "tv",
            "credits": [{"start_ms": 1300000, "end_ms": null}],
            "intro": [{"start_ms": null, "end_ms": 92462}],
            "preview": [{"start_ms": 1390000, "end_ms": null}]}"#;
        let parse = || serde_json::from_str::<Answer>(answer).unwrap();
        let segment = |kind, start, end| Segment { kind, start, end };
        let intro = segment(SegmentKind::Intro, 0.0, 92.462);
        assert_eq!(
            parse().into_segments(Some(1420)),
            [intro, segment(SegmentKind::Outro, 1300.0, 1420.0)]
        );
        assert_eq!(
            parse().into_segments(None),
            [intro],
            "without a runtime the end of the credits is unknown"
        );
        assert_eq!(
            parse().into_segments(Some(1000)),
            [intro],
            "credits of a longer cut do not fit this video"
        );
    }
}
