//! Small pictures of a video for the seek bar. Jellyfin calls them trickplay images.

/// How the preview pictures of a video are laid out. They come on sheets of
/// `columns` × `rows` pictures, one picture for every `interval` seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Previews {
    /// The episode or movie, and the version of it, that the sheets belong to.
    pub item_id: String,
    pub source_id: String,
    /// Size of a single picture in pixels.
    pub width: u32,
    pub height: u32,
    pub columns: u32,
    pub rows: u32,
    pub count: u32,
    pub interval: f64,
}

/// One picture: the sheet it is on, and its top left corner there in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewTile {
    pub sheet: u32,
    pub x: u32,
    pub y: u32,
}

impl Previews {
    /// The picture for `position` in seconds. After the last picture, it stays with that one.
    pub fn tile_at(&self, position: f64) -> Option<PreviewTile> {
        let per_sheet = self.columns.checked_mul(self.rows).filter(|n| *n > 0)?;
        let last = self.count.checked_sub(1)?;
        if self.interval <= 0.0 {
            return None;
        }
        let index = ((position.max(0.0) / self.interval) as u32).min(last);
        let on_sheet = index % per_sheet;
        Some(PreviewTile {
            sheet: index / per_sheet,
            x: on_sheet % self.columns * self.width,
            y: on_sheet / self.columns * self.height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn previews() -> Previews {
        Previews {
            item_id: "e1".into(),
            source_id: "e1".into(),
            width: 320,
            height: 180,
            columns: 10,
            rows: 10,
            count: 142,
            interval: 10.0,
        }
    }

    fn at(position: f64) -> Option<(u32, u32, u32)> {
        previews().tile_at(position).map(|t| (t.sheet, t.x, t.y))
    }

    #[test]
    fn a_position_leads_to_its_picture() {
        assert_eq!(at(0.0), Some((0, 0, 0)));
        assert_eq!(at(9.9), Some((0, 0, 0)));
        assert_eq!(at(10.0), Some((0, 320, 0)));
        assert_eq!(at(125.0), Some((0, 640, 180)));
        assert_eq!(at(1000.0), Some((1, 0, 0)));
    }

    #[test]
    fn past_the_end_the_last_picture_stays() {
        assert_eq!(at(1419.0), at(1410.0));
        assert_eq!(at(99_999.0), at(1410.0));
        assert_eq!(at(-5.0), at(0.0));
    }

    #[test]
    fn a_broken_layout_gives_no_picture() {
        for broken in [
            Previews {
                columns: 0,
                ..previews()
            },
            Previews {
                count: 0,
                ..previews()
            },
            Previews {
                interval: 0.0,
                ..previews()
            },
        ] {
            assert_eq!(broken.tile_at(10.0), None);
        }
    }
}
