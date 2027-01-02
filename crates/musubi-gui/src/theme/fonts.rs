//! Embedded fonts: Noto Sans for the interface, Geist Mono for versions and other fixed text.
//!
//! The static cuts are embedded rather than the variable font, because the text stack picks
//! a weight by choosing a file, not by setting a variation axis.

use iced::{Font, font};

/// The font files, as they are loaded at startup.
pub const FONT_FILES: [&[u8]; 6] = [
    include_bytes!("../../fonts/NotoSans-Regular.ttf"),
    include_bytes!("../../fonts/NotoSans-Medium.ttf"),
    include_bytes!("../../fonts/NotoSans-SemiBold.ttf"),
    include_bytes!("../../fonts/NotoSans-Bold.ttf"),
    include_bytes!("../../fonts/NotoSans-Italic.ttf"),
    include_bytes!("../../fonts/GeistMono-Regular.ttf"),
];

pub const BODY: Font = Font::with_name("Noto Sans");
pub const MEDIUM: Font = Font {
    weight: font::Weight::Medium,
    ..BODY
};
pub const SEMIBOLD: Font = Font {
    weight: font::Weight::Semibold,
    ..BODY
};
/// Italic words in subtitles.
pub const ITALIC: Font = Font {
    style: font::Style::Italic,
    ..BODY
};
/// Titles and headings. The same family as the text, set apart by weight and size alone.
pub const DISPLAY: Font = Font {
    weight: font::Weight::Bold,
    ..BODY
};
/// Versions, commits and other text that should not shift as its digits change.
pub const MONO: Font = Font::with_name("Geist Mono");
