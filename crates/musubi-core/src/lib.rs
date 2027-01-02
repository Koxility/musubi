//! Fachlogik von Musubi und die Schnittstelle für die GUI.

mod airing;
mod anilist_ops;
mod arrivals;
mod auth;
mod desktop;
mod downloads;
mod error;
mod events;
mod images;
mod inner;
mod kura;
mod library;
mod mapping_ops;
pub mod matching;
mod offline;
mod outbox;
mod playback;
mod skip_times;
pub mod sync;
mod sync_ops;
mod updates;

pub use arrivals::Arrival;
pub use auth::QuickConnect;
pub use desktop::{Instance, TrayIcon};
pub use downloads::{DownloadStorage, RESERVE_BYTES};
pub use error::{CoreError, Result, Service};
pub use events::{CoreEvent, PlaybackState};
pub use inner::{AuthStatus, Core, CoreOptions};
pub use kura::KuraFront;
pub use library::{EpisodeRow, HomeShelves, LibraryRow, Showcase};
pub use mapping_ops::{MatchOutcome, Sequel};
pub use sync::{SyncDecision, SyncDirection, SyncRow};
pub use sync_ops::SyncReport;
pub use updates::{InstallKind, ReleaseNotes, Update, UpdateOutcome, Version};

pub use musubi_anilist::oauth;
pub use musubi_domain as domain;
pub use musubi_player::{
    EndReason, OpenRequest, PlayItem, PlayerBackend, PlayerCommand, PlayerError, PlayerEvent,
    PlayerSession, SessionHandle,
};
pub use musubi_store::{
    AniListLoginFlow, BannerSource, Config, OutboxItem, OutboxOp, Paths, PlayerConfig,
    ReviewCandidate, ReviewItem, SkipMode, SubtitleSize, SubtitleStyle, SyncLogEntry, ViewConfig,
    ViewMode, ViewSize,
};
