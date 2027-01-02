//! Plain domain types of Musubi. This crate does no I/O and knows neither HTTP nor the UI.

pub mod anilist;
pub mod download;
pub mod genre;
pub mod jellyfin;
pub mod kura;
pub mod language;
pub mod mapping;
pub mod preview;
pub mod segment;

pub use anilist::*;
pub use download::*;
pub use genre::*;
pub use jellyfin::*;
pub use kura::*;
pub use language::*;
pub use mapping::*;
pub use preview::*;
pub use segment::*;
