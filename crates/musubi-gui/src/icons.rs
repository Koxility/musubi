//! Our own SVG icons on a 24 grid. They are white and get their colour when drawn.

use std::sync::LazyLock;

use iced::widget::svg::Handle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    SkipPrevious,
    SkipNext,
    Replay10,
    Forward10,
    Subtitles,
    Audio,
    Volume,
    VolumeLow,
    VolumeOff,
    Fullscreen,
    FullscreenExit,
    ArrowBack,
    Stop,
    Check,
    CheckCircle,
    Star,
    /// Outline: not a favorite.
    Heart,
    /// Filled: a favorite.
    HeartFilled,
    /// Fetch for offline viewing.
    Download,
    /// Kept on this computer.
    Downloaded,
    Folder,
    Home,
    Library,
    List,
    Profile,
    Knot,
    Link,
    Sync,
    Settings,
    Search,
    Plus,
    Edit,
    Calendar,
    Clock,
    ChevronLeft,
    ChevronRight,
    Close,
    External,
    Trash,
    Question,
    Grid,
    More,
    Menu,
    /// What was asked for.
    Inbox,
    /// A storehouse: Kura.
    Storehouse,
    /// A trailer.
    Clapper,
    Film,
    Television,
    Filter,
    ArrowUp,
    ArrowDown,
    ChevronDown,
}

const ALL: [Icon; 54] = [
    Icon::Play,
    Icon::Pause,
    Icon::SkipPrevious,
    Icon::SkipNext,
    Icon::Replay10,
    Icon::Forward10,
    Icon::Subtitles,
    Icon::Audio,
    Icon::Volume,
    Icon::VolumeLow,
    Icon::VolumeOff,
    Icon::Fullscreen,
    Icon::FullscreenExit,
    Icon::ArrowBack,
    Icon::Stop,
    Icon::Check,
    Icon::CheckCircle,
    Icon::Star,
    Icon::Heart,
    Icon::HeartFilled,
    Icon::Download,
    Icon::Downloaded,
    Icon::Folder,
    Icon::Home,
    Icon::Library,
    Icon::List,
    Icon::Profile,
    Icon::Knot,
    Icon::Link,
    Icon::Sync,
    Icon::Settings,
    Icon::Search,
    Icon::Plus,
    Icon::Edit,
    Icon::Calendar,
    Icon::Clock,
    Icon::ChevronLeft,
    Icon::ChevronRight,
    Icon::Close,
    Icon::External,
    Icon::Trash,
    Icon::Question,
    Icon::Grid,
    Icon::More,
    Icon::Menu,
    Icon::Inbox,
    Icon::Storehouse,
    Icon::Clapper,
    Icon::Film,
    Icon::Television,
    Icon::Filter,
    Icon::ArrowUp,
    Icon::ArrowDown,
    Icon::ChevronDown,
];

/// Heart for Jellyfin favorites, drawn as an outline or filled.
const HEART: &str =
    "M12 19.6s-7.6-4.5-7.6-10a4.3 4.3 0 0 1 7.6-2.8 4.3 4.3 0 0 1 7.6 2.8c0 5.5-7.6 10-7.6 10z";

/// Filled shapes.
const FILL: &str = r##"fill="#fff""##;
/// Lines with round ends, light enough to sit next to Geist at text sizes.
const STROKE: &str = r##"fill="none" stroke="#fff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round""##;
/// Thinner lines for digits. An attribute may appear only once, or resvg drops the whole
/// icon.
const STROKE_THIN: &str = r##"fill="none" stroke="#fff" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round""##;

impl Icon {
    fn body(self) -> String {
        let fill = |d: &str| format!(r#"<path {FILL} d="{d}"/>"#);
        let stroke = |d: &str| format!(r#"<path {STROKE} d="{d}"/>"#);
        // "10" inside the circular arrows, as lines instead of text, so no font is needed.
        let ten = format!(
            r#"<path {STROKE_THIN} d="M9.5 10.8l1.2-.8v4.4"/><rect {STROKE_THIN} x="12.8" y="10" width="2.6" height="4.4" rx="1.3"/>"#
        );
        match self {
            Self::Play => fill(
                "M8 5.6v12.8a1.1 1.1 0 0 0 1.7.93l10-6.4a1.1 1.1 0 0 0 0-1.86l-10-6.4A1.1 1.1 0 0 0 8 5.6z",
            ),
            Self::Pause => format!(
                r#"<rect {FILL} x="6" y="4.5" width="4.2" height="15" rx="1.3"/><rect {FILL} x="13.8" y="4.5" width="4.2" height="15" rx="1.3"/>"#
            ),
            Self::SkipNext => format!(
                r#"{}<rect {FILL} x="16.4" y="5" width="2.6" height="14" rx="1.1"/>"#,
                fill(
                    "M5 6.4v11.2a1.1 1.1 0 0 0 1.73.9l8-5.6a1.1 1.1 0 0 0 0-1.8l-8-5.6A1.1 1.1 0 0 0 5 6.4z"
                )
            ),
            Self::SkipPrevious => format!(
                r#"{}<rect {FILL} x="5" y="5" width="2.6" height="14" rx="1.1"/>"#,
                fill(
                    "M19 6.4v11.2a1.1 1.1 0 0 1-1.73.9l-8-5.6a1.1 1.1 0 0 1 0-1.8l8-5.6A1.1 1.1 0 0 1 19 6.4z"
                )
            ),
            Self::Replay10 => format!(
                "{}{}{ten}",
                stroke("M3.8 12a8.2 8.2 0 1 0 2.4-5.8"),
                stroke("M3.6 3.8v4.6h4.6")
            ),
            Self::Forward10 => format!(
                "{}{}{ten}",
                stroke("M20.2 12a8.2 8.2 0 1 1-2.4-5.8"),
                stroke("M20.4 3.8v4.6h-4.6")
            ),
            Self::Subtitles => format!(
                r#"<rect {STROKE} x="2.8" y="5" width="18.4" height="14" rx="2.6"/>{}"#,
                stroke("M6.8 11.2h2.4M11.4 11.2h5.8M6.8 15h6M15.2 15h2")
            ),
            Self::Audio => stroke("M4 10v4M8 7v10M12 4v16M16 8v8M20 10.5v3"),
            Self::Volume => format!(
                "{}{}",
                speaker(),
                stroke("M15.5 9a4.2 4.2 0 0 1 0 6M18.4 6.2a8.2 8.2 0 0 1 0 11.6")
            ),
            Self::VolumeLow => format!("{}{}", speaker(), stroke("M15.5 9a4.2 4.2 0 0 1 0 6")),
            Self::VolumeOff => format!("{}{}", speaker(), stroke("M16 9.5l5 5M21 9.5l-5 5")),
            Self::Fullscreen => stroke(
                "M4 9V5.2C4 4.5 4.5 4 5.2 4H9M15 4h3.8c.7 0 1.2.5 1.2 1.2V9M20 15v3.8c0 .7-.5 1.2-1.2 1.2H15M9 20H5.2c-.7 0-1.2-.5-1.2-1.2V15",
            ),
            Self::FullscreenExit => stroke(
                "M9 4v3.8C9 8.5 8.5 9 7.8 9H4M20 9h-3.8C15.5 9 15 8.5 15 7.8V4M15 20v-3.8c0-.7.5-1.2 1.2-1.2H20M4 15h3.8c.7 0 1.2.5 1.2 1.2V20",
            ),
            Self::ArrowBack => stroke("M19 12H5.5M11.5 18l-6-6 6-6"),
            Self::Stop => format!(r#"<rect {FILL} x="6" y="6" width="12" height="12" rx="2.2"/>"#),
            Self::Check => stroke("M5 12.5l4.5 4.5L19 7.5"),
            Self::CheckCircle => format!(
                r#"<circle {STROKE} cx="12" cy="12" r="9"/>{}"#,
                stroke("M8 12.3l2.8 2.8L16.2 9.6")
            ),
            Self::Star => fill(
                "M12 3.3l2.7 5.5 6 .9-4.35 4.25 1.03 6L12 17.1l-5.38 2.85 1.03-6L3.3 9.7l6-.9z",
            ),
            Self::Heart => stroke(HEART),
            Self::HeartFilled => fill(HEART),
            Self::Download => stroke("M12 4.5v10M7.5 10.5 12 15l4.5-4.5M5 19.5h14"),
            Self::Downloaded => stroke("M7.5 10.8l3.2 3.2 6-6.5M5 19.5h14"),
            Self::Folder => stroke(
                "M3.5 7.2c0-.9.8-1.7 1.7-1.7h4l2 2.2h7.6c.9 0 1.7.8 1.7 1.7v8.4c0 .9-.8 1.7-1.7 1.7H5.2c-.9 0-1.7-.8-1.7-1.7z",
            ),
            Self::Home => {
                stroke("M4 11l8-7 8 7M6 9.5V19a1 1 0 0 0 1 1h3.5v-5.5h3V20H17a1 1 0 0 0 1-1V9.5")
            }
            Self::Library => format!(
                r#"<rect {STROKE} x="3.5" y="4" width="7" height="9.5" rx="1.5"/><rect {STROKE} x="13.5" y="4" width="7" height="5.5" rx="1.5"/><rect {STROKE} x="13.5" y="12.5" width="7" height="7.5" rx="1.5"/><rect {STROKE} x="3.5" y="16.5" width="7" height="3.5" rx="1.5"/>"#
            ),
            Self::List => {
                stroke("M8.5 6.5h11M8.5 12h11M8.5 17.5h11M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01")
            }
            Self::Profile => format!(
                r#"<circle {STROKE} cx="12" cy="8.5" r="3.7"/>{}"#,
                stroke("M4.8 19.6a7.3 7.3 0 0 1 14.4 0")
            ),
            // Two cords that interlock: the mark of the app.
            Self::Knot => format!(
                r#"<circle {STROKE} cx="9.5" cy="11" r="5"/><circle {STROKE} cx="14.5" cy="13" r="5"/>{}"#,
                stroke("M4.5 11v9.5M19.5 13V3.5")
            ),
            Self::Link => stroke(
                "M10 14a4.2 4.2 0 0 0 6 0l3-3a4.2 4.2 0 0 0-6-6l-1.2 1.2M14 10a4.2 4.2 0 0 0-6 0l-3 3a4.2 4.2 0 0 0 6 6l1.2-1.2",
            ),
            Self::Sync => stroke(
                "M4.5 12a7.5 7.5 0 0 1 12.9-5.2L19.5 9M19.5 4.5V9H15M19.5 12a7.5 7.5 0 0 1-12.9 5.2L4.5 15M4.5 19.5V15H9",
            ),
            Self::Settings => format!(
                r#"<circle {STROKE} cx="15" cy="7" r="2"/><circle {STROKE} cx="9" cy="17" r="2"/>{}"#,
                stroke("M4 7h9M17 7h3M4 17h3M11 17h9")
            ),
            Self::Search => format!(
                r#"<circle {STROKE} cx="11" cy="11" r="6.2"/>{}"#,
                stroke("M20 20l-4.4-4.4")
            ),
            Self::Plus => stroke("M12 5v14M5 12h14"),
            Self::Edit => stroke(
                "M4.5 19.5l.9-4.1L16.2 4.6a1.6 1.6 0 0 1 2.3 0l.9.9a1.6 1.6 0 0 1 0 2.3L8.6 18.6zM14.5 6.3l3.2 3.2",
            ),
            Self::Calendar => format!(
                r#"<rect {STROKE} x="4" y="5.5" width="16" height="14.5" rx="2.2"/>{}"#,
                stroke("M4 10h16M8.5 3.5v4M15.5 3.5v4")
            ),
            Self::Clock => format!(
                r#"<circle {STROKE} cx="12" cy="12" r="8.5"/>{}"#,
                stroke("M12 7.5V12l3 2")
            ),
            Self::ChevronLeft => stroke("M14.5 5.5L8 12l6.5 6.5"),
            Self::ChevronRight => stroke("M9.5 5.5L16 12l-6.5 6.5"),
            Self::Close => stroke("M6 6l12 12M18 6L6 18"),
            Self::Grid => [(4.5, 4.5), (13.5, 4.5), (4.5, 13.5), (13.5, 13.5)]
                .iter()
                .map(|(x, y)| {
                    format!(r#"<rect {STROKE} x="{x}" y="{y}" width="6" height="6" rx="1.4"/>"#)
                })
                .collect(),
            Self::External => stroke(
                "M13.5 4.5h6v6M19.5 4.5L11 13M17.5 14v4a1.5 1.5 0 0 1-1.5 1.5H6A1.5 1.5 0 0 1 4.5 18V8A1.5 1.5 0 0 1 6 6.5h4",
            ),
            Self::Trash => stroke(
                "M5 7h14M9.5 7V5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2M7 7l.8 11.6a1.5 1.5 0 0 0 1.5 1.4h5.4a1.5 1.5 0 0 0 1.5-1.4L17 7",
            ),
            Self::More => format!(
                r#"<circle {FILL} cx="5.5" cy="12" r="1.7"/><circle {FILL} cx="12" cy="12" r="1.7"/><circle {FILL} cx="18.5" cy="12" r="1.7"/>"#
            ),
            Self::Clapper => stroke(
                "M4 11h16v7a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18zM4 11L3.4 7.6 18.8 4.5l.7 3.4zM8.4 6.6l2.3 3.1M13.3 5.6l2.3 3.1",
            ),
            Self::Film => stroke(
                "M5.5 4.5h13A1.5 1.5 0 0 1 20 6v12a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18V6a1.5 1.5 0 0 1 1.5-1.5zM8 4.5v15M16 4.5v15M4 9.5h4M4 14.5h4M16 9.5h4M16 14.5h4",
            ),
            Self::Television => stroke(
                "M4.5 5h15A1.5 1.5 0 0 1 21 6.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 15.5v-9A1.5 1.5 0 0 1 4.5 5zM8.5 20.5h7M10.5 8.5v5l4-2.5z",
            ),
            Self::Filter => stroke(
                "M4 7h10M18 7h2M4 17h2M10 17h10M14 7a2 2 0 1 0 4 0a2 2 0 1 0-4 0M6 17a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
            ),
            Self::ArrowUp => stroke("M12 19V5.5M6 11.5l6-6 6 6"),
            Self::ArrowDown => stroke("M12 5v13.5M6 12.5l6 6 6-6"),
            Self::ChevronDown => stroke("M6 9.5l6 6 6-6"),
            Self::Storehouse => stroke(
                "M3 9.5L12 4l9 5.5M4.5 9.5h15M6 9.5v10M18 9.5v10M4.5 19.5h15M9.5 19.5V13h5v6.5M12 13v6.5",
            ),
            Self::Inbox => stroke(
                "M4 13.5h4.5l1.3 2.5h4.4l1.3-2.5H20M4 13.5L6.6 6a1.5 1.5 0 0 1 1.4-1h8a1.5 1.5 0 0 1 1.4 1L20 13.5V18a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18z",
            ),
            Self::Menu => stroke("M4.5 7h15M4.5 12h15M4.5 17h15"),
            Self::Question => format!(
                r#"<circle {STROKE} cx="12" cy="12" r="9"/>{}"#,
                stroke("M9.6 9.4a2.5 2.5 0 1 1 3.6 2.3c-.8.5-1.2 1-1.2 1.9M12 16.6h.01")
            ),
        }
    }

    fn svg(self) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{}</svg>"#,
            self.body()
        )
    }

    /// Handles made once, so Iced can cache the rasterised icons.
    pub fn handle(self) -> Handle {
        static HANDLES: LazyLock<Vec<Handle>> = LazyLock::new(|| {
            ALL.iter()
                .map(|icon| Handle::from_memory(icon.svg().into_bytes()))
                .collect()
        });
        let index = ALL.iter().position(|i| *i == self).unwrap_or(0);
        HANDLES[index].clone()
    }
}

fn speaker() -> String {
    format!(
        r#"<path {FILL} d="M11 5.2 6.6 9H4.2C3.5 9 3 9.5 3 10.2v3.6c0 .7.5 1.2 1.2 1.2h2.4l4.4 3.8c.4.3 1 .1 1-.4V5.6c0-.5-.6-.8-1-.4z"/>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_parses_and_draws_something() {
        for icon in ALL {
            // The same parser as when drawing: a broken icon would otherwise just stay invisible.
            let tree = usvg::Tree::from_str(&icon.svg(), &usvg::Options::default())
                .unwrap_or_else(|e| panic!("{icon:?}: {e}"));
            assert!(tree.root().has_children(), "{icon:?} draws nothing");
        }
        let mut unique = ALL.to_vec();
        unique.dedup();
        assert_eq!(unique.len(), ALL.len());
    }
}
