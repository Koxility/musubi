use std::time::Duration;

use musubi_domain::MediaKind;

use crate::Service;

#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackState {
    pub item_id: String,
    pub title: String,
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
}

/// Benachrichtigungen an die GUI.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreEvent {
    Playback(PlaybackState),
    PlaybackEnded,
    LibraryChanged,
    /// A download was added, changed state or was removed.
    DownloadsChanged,
    /// Bytes arrived for the running download. Sent a few times a second at most.
    DownloadProgress {
        item_id: String,
        received: u64,
        total: Option<u64>,
    },
    ListChanged(MediaKind),
    MappingsChanged,
    /// Fortschritt der automatischen Zuordnung.
    MatchProgress {
        done: usize,
        total: usize,
    },
    /// Ergebnis eines Sync-Schritts für Statuszeile und Protokoll.
    Notice {
        ok: bool,
        message: String,
    },
    /// Das Rate-Limit greift, `None` hebt die Meldung auf.
    RateLimited(Option<Duration>),
    AuthRequired(Service),
    TokenExpiring {
        days: i64,
    },
}
