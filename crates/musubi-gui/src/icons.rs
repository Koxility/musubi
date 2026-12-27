//! The icons, on a 24 grid. They are white and get their colour when drawn.
//!
//! All of them are from [Lucide](https://lucide.dev) (ISC licence, see `icons/Lucide-LICENSE.txt`), as
//! files in `icons/`, except the knot, which is the mark of the app, and the two jumps of the
//! player.

use std::sync::LazyLock;

use iced::widget::svg::Handle;

/// Declares the icons with their files. `filled` closes the outline.
macro_rules! icons {
    ($($name:ident $file:literal $($filled:ident)?,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Icon {
            $($name,)*
            Replay10,
            Forward10,
            /// Two cords that interlock: the mark of the app and of a title matched on AniList.
            Knot,
        }

        const ALL: &[Icon] = &[$(Icon::$name,)* Icon::Replay10, Icon::Forward10, Icon::Knot];

        impl Icon {
            fn svg(self) -> String {
                match self {
                    $(Self::$name => lucide(
                        include_str!(concat!("../icons/", $file, ".svg")),
                        &[$(stringify!($filled))?],
                    ),)*
                    Self::Replay10 => own(&jump("M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8", "M3 3v5h5")),
                    Self::Forward10 => own(&jump("M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8", "M21 3v5h-5")),
                    Self::Knot => own(
                        r##"<g fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="9.5" cy="11" r="5"/><circle cx="14.5" cy="13" r="5"/><path d="M4.5 11v9.5M19.5 13V3.5"/></g>"##,
                    ),
                }
            }
        }
    };
}

icons! {
    Play "play" filled,
    Pause "pause" filled,
    SkipPrevious "skip-back" filled,
    SkipNext "skip-forward" filled,
    Subtitles "captions",
    Audio "audio-lines",
    Volume "volume-2",
    VolumeLow "volume-1",
    VolumeOff "volume-x",
    Fullscreen "maximize",
    FullscreenExit "minimize",
    ArrowBack "arrow-left",
    Stop "square" filled,
    Check "check",
    CheckCircle "circle-check",
    Circle "circle",
    Shuffle "shuffle",
    Star "star",
    Heart "heart",
    HeartFilled "heart" filled,
    Download "download",
    Downloaded "arrow-down-to-line",
    Folder "folder",
    Home "house",
    Library "library",
    List "list-video",
    Profile "user-round",
    Link "link-2",
    Sync "refresh-cw",
    Settings "settings",
    Search "search",
    Plus "plus",
    Edit "pencil",
    Calendar "calendar",
    Clock "clock",
    ChevronLeft "chevron-left",
    ChevronRight "chevron-right",
    ChevronDown "chevron-down",
    Close "x",
    External "external-link",
    Trash "trash-2",
    Question "circle-question-mark",
    Grid "layout-grid",
    More "ellipsis",
    Menu "menu",
    Inbox "inbox",
    Kura "archive",
    Trailer "film",
    Movies "clapperboard",
    Series "monitor-play",
    Folders "folder-open",
    Filter "sliders-horizontal",
    Ascending "arrow-up-narrow-wide",
    Descending "arrow-down-wide-narrow",
    SortName "case-sensitive",
    SortAdded "calendar-plus",
    Sparkles "sparkles",
    Disk "hard-drive",
    Dashboard "layout-dashboard",
    Tv "tv",
    Book "book-open",
    Playback "circle-play",
    Activity "activity",
    Server "server",
    Trend "trending-up",
}

/// A Lucide file in white.
fn lucide(file: &str, filled: &[&str]) -> String {
    let white = file.replace("currentColor", "#fff");
    if filled.is_empty() {
        white
    } else {
        white.replacen("fill=\"none\"", "fill=\"#fff\"", 1)
    }
}

fn own(body: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#)
}

/// A circular arrow with a "10" inside, as lines instead of text, so no font is needed.
fn jump(circle: &str, head: &str) -> String {
    format!(
        r##"<g fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round"><path stroke-width="1.8" d="{circle}"/><path stroke-width="1.8" d="{head}"/><path stroke-width="1.4" d="M9.3 10.6l1.3-.8v4.8"/><rect stroke-width="1.4" x="12.7" y="9.8" width="2.8" height="4.8" rx="1.4"/></g>"##
    )
}

impl Icon {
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
    }
}
