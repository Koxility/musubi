use std::time::Duration;

use musubi_domain::{ListEntry, MediaKind};

use crate::Service;

/// What plays right now.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackState {
    pub item_id: String,
    /// The series of an episode, else the movie itself.
    pub library_id: String,
    /// Name of the series or movie.
    pub name: String,
    /// For episodes such as `S1:E3 · Name`.
    pub episode: Option<String>,
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
    pub has_next: bool,
    pub has_previous: bool,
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
    /// Watching the last episode completed this entry, and it has no score yet.
    Finished(Box<ListEntry>),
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
    /// The user wants to see the window, from the tray, the media controls or a second start.
    ShowWindow,
    /// The user wants Musubi to end, window or not.
    Quit,
    TokenExpiring {
        days: i64,
    },
}
