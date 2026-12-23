//! Parts of an episode that a viewer may want to skip.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SegmentKind {
    Intro,
    Recap,
    Outro,
}

/// A marked part of an episode or movie, in seconds from its start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub kind: SegmentKind,
    pub start: f64,
    pub end: f64,
}

/// Where skipping a segment leads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkipTarget {
    Position(f64),
    NextEpisode,
}

/// Skipping in the last moment of a segment is no longer worth offering.
const TAIL: f64 = 1.0;
/// Credits this close to the end lead to the next episode. A longer rest is a scene after
/// the credits or a preview, which must stay reachable.
const REST_AFTER_CREDITS: f64 = 30.0;

impl Segment {
    fn contains(&self, position: f64) -> bool {
        (self.start..self.end - TAIL).contains(&position)
    }

    /// Where skipping this segment leads in a video of `duration` seconds.
    pub fn skip_target(&self, duration: f64, has_next: bool) -> SkipTarget {
        let last = self.kind == SegmentKind::Outro && duration - self.end < REST_AFTER_CREDITS;
        if last && has_next {
            SkipTarget::NextEpisode
        } else {
            SkipTarget::Position(self.end)
        }
    }
}

/// The segment that plays at `position`, with its index.
pub fn segment_at(segments: &[Segment], position: f64) -> Option<(usize, Segment)> {
    segments
        .iter()
        .copied()
        .enumerate()
        .find(|(_, s)| s.contains(position))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(kind: SegmentKind, start: f64, end: f64) -> Segment {
        Segment { kind, start, end }
    }

    #[test]
    fn a_segment_is_offered_only_while_it_plays() {
        let segments = [
            segment(SegmentKind::Recap, 0.0, 60.0),
            segment(SegmentKind::Intro, 60.0, 150.0),
        ];
        let kind = |at| segment_at(&segments, at).map(|(i, s)| (i, s.kind));
        assert_eq!(kind(0.0), Some((0, SegmentKind::Recap)));
        assert_eq!(kind(59.5), None, "too late to be worth it");
        assert_eq!(kind(60.0), Some((1, SegmentKind::Intro)));
        assert_eq!(kind(150.0), None);
    }

    #[test]
    fn credits_lead_on_only_when_nothing_follows_them() {
        let credits = segment(SegmentKind::Outro, 1300.0, 1390.0);
        assert_eq!(credits.skip_target(1400.0, true), SkipTarget::NextEpisode);
        assert_eq!(
            credits.skip_target(1400.0, false),
            SkipTarget::Position(1390.0)
        );
        // A scene after the credits.
        assert_eq!(
            credits.skip_target(1440.0, true),
            SkipTarget::Position(1390.0)
        );
        let intro = segment(SegmentKind::Intro, 0.0, 90.0);
        assert_eq!(intro.skip_target(100.0, true), SkipTarget::Position(90.0));
    }
}
