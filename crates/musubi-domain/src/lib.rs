//! Reine Fachtypen von Musubi. Diese Crate macht kein IO und kennt weder HTTP noch UI.

pub mod anilist;
pub mod download;
pub mod jellyfin;
pub mod mapping;

pub use anilist::*;
pub use download::*;
pub use jellyfin::*;
pub use mapping::*;
