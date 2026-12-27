//! The design system: colours, measures, fonts and widget styles.
//!
//! The look follows Pelagica, a web client for Jellyfin: near-black neutral surfaces, white
//! hairlines, Noto Sans, and no brand colour. Three colours carry meaning on top of that. Red
//! stands for watching (Jellyfin), teal for tracking (AniList), violet for Kura; they mark,
//! they do not decorate. Blue is kept for updates.

mod fonts;
mod styles;
mod tokens;

pub use fonts::*;
pub use styles::*;
pub use tokens::*;
