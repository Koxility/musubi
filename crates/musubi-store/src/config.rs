//! Nicht geheime Einstellungen aus `config.toml`.

use std::path::{Path, PathBuf};

use musubi_domain::SegmentKind;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::atomic_write;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not access config file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid config file: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("could not serialize config: {0}")]
    Serialize(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub jellyfin: JellyfinConfig,
    pub anilist: AniListConfig,
    pub kura: KuraConfig,
    pub sync: SyncConfig,
    pub player: PlayerConfig,
    pub secrets: SecretsConfig,
    pub ui: UiConfig,
    pub downloads: DownloadsConfig,
    pub notifications: NotificationsConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsConfig {
    /// A desktop notification when an episode of a title the user watches has aired.
    pub new_episodes: bool,
    /// Another one when such an episode is on the Jellyfin server.
    pub on_server: bool,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            new_episodes: true,
            on_server: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadsConfig {
    /// Folder for new downloads. Without a value, `Musubi` in the user's videos folder.
    /// Downloads made before a change stay where they are.
    pub folder: Option<PathBuf>,
    /// Most bytes all downloads together may take. Without a value only free space limits.
    pub limit_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JellyfinConfig {
    /// Basis-URL des Servers, z. B. `https://jellyfin.example.org`.
    pub url: Option<String>,
    /// Bibliotheken, die Musubi anzeigt. Leer bedeutet alle.
    pub library_ids: Vec<String>,
    /// Maximale Bitrate in bit/s. Ohne Wert entscheidet der Server.
    pub max_bitrate: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KuraConfig {
    /// Address of the Kura server, e.g. `https://kura.example.org`.
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AniListLoginFlow {
    #[default]
    Loopback,
    Pin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AniListConfig {
    /// Client ID of the user's own AniList app. Without it, Musubi uses its built-in app.
    pub client_id: Option<String>,
    pub login_flow: AniListLoginFlow,
    pub loopback_port: u16,
}

impl Default for AniListConfig {
    fn default() -> Self {
        Self {
            client_id: None,
            login_flow: AniListLoginFlow::default(),
            loopback_port: 47823,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    /// Fortschritt beim Abspielen automatisch an AniList melden.
    pub auto_sync: bool,
    /// Anteil der Laufzeit, ab dem eine Episode als gesehen gilt (0.0..=1.0).
    pub watched_threshold: f64,
    /// Ask for a score when the last episode completes a title that has none.
    pub ask_for_score: bool,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            auto_sync: true,
            watched_threshold: 0.85,
            ask_for_score: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerConfig {
    /// Queue the following episodes automatically.
    pub autoplay_next: bool,
    pub skip_intro: SkipMode,
    pub skip_recap: SkipMode,
    pub skip_credits: SkipMode,
    /// Ask TheIntroDB for the times when the Jellyfin server has none.
    pub skip_times_online: bool,
    /// How plain text subtitles are drawn; styled ones bring their own look.
    pub subtitle_size: SubtitleSize,
    pub subtitle_style: SubtitleStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleSize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleStyle {
    #[default]
    Shadow,
    /// On a dark box.
    Box,
}

/// What the player does when a part comes up that can be skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkipMode {
    Off,
    #[default]
    Button,
    Auto,
}

impl PlayerConfig {
    /// What to do with segments of this kind.
    pub fn skip_mode(&self, kind: SegmentKind) -> SkipMode {
        match kind {
            SegmentKind::Intro => self.skip_intro,
            SegmentKind::Recap => self.skip_recap,
            SegmentKind::Outro => self.skip_credits,
        }
    }

    pub fn skip_mode_mut(&mut self, kind: SegmentKind) -> &mut SkipMode {
        match kind {
            SegmentKind::Intro => &mut self.skip_intro,
            SegmentKind::Recap => &mut self.skip_recap,
            SegmentKind::Outro => &mut self.skip_credits,
        }
    }

    /// Whether any segment is of interest, so looking them up is worth a request.
    pub fn skips_anything(&self) -> bool {
        [self.skip_intro, self.skip_recap, self.skip_credits]
            .iter()
            .any(|mode| *mode != SkipMode::Off)
    }
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            autoplay_next: true,
            skip_intro: SkipMode::default(),
            skip_recap: SkipMode::default(),
            skip_credits: SkipMode::default(),
            skip_times_online: true,
            subtitle_size: SubtitleSize::default(),
            subtitle_style: SubtitleStyle::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SecretBackend {
    /// `credentials.toml` mit Dateirechten 0600.
    #[default]
    File,
    /// Secret-Service-API (KWallet, GNOME Keyring).
    SecretService,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsConfig {
    pub backend: SecretBackend,
}

/// How a page lays out its titles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    #[default]
    Grid,
    List,
}

/// Size preset for covers, cards and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl ViewSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// The size `by` steps further, or the last one there is.
    pub fn step(self, by: i32) -> Self {
        let at = Self::ALL.iter().position(|size| *size == self).unwrap_or(1) as i32;
        Self::ALL[(at + by).clamp(0, 2) as usize]
    }
}

/// The view a user picked for one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewConfig {
    pub mode: ViewMode,
    pub size: ViewSize,
}

/// Which titles the banner on Home picks from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BannerSource {
    /// The library with "anime" in its name, else every library.
    #[default]
    Auto,
    All,
    /// The library with this ID.
    Library(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// The guided setup was completed or dismissed on purpose.
    pub setup_completed: bool,
    pub library: ViewConfig,
    /// The library went back to medium covers once, after their sizes had changed with
    /// 0.10.3. Files from before do not have this.
    #[serde(default)]
    pub library_size_reset: bool,
    /// The AniList lists. They start as a list, because that view shows score and notes.
    pub anilist: ViewConfig,
    /// Closing the window leaves Musubi running in the tray.
    pub keep_running: bool,
    /// The user was told about that once.
    pub background_explained: bool,
    /// The version whose news the user has seen, such as `0.8.0`.
    pub last_seen_version: Option<String>,
    /// Changes show at once instead of moving into place.
    pub reduce_motion: bool,
    pub banner: BannerSource,
    /// Trailer files on the server play silently in the banner.
    pub banner_trailers: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            setup_completed: false,
            library: ViewConfig::default(),
            library_size_reset: true,
            anilist: ViewConfig {
                mode: ViewMode::List,
                size: ViewSize::Medium,
            },
            keep_running: true,
            background_explained: false,
            last_seen_version: None,
            reduce_motion: false,
            banner: BannerSource::Auto,
            banner_trailers: true,
        }
    }
}

impl Config {
    /// Lädt die Konfiguration. Eine fehlende Datei ergibt die Standardwerte.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(toml::from_str(&text)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Brings a file from an older version up to date; true when something changed.
    pub fn upgrade(&mut self) -> bool {
        if self.ui.library_size_reset {
            return false;
        }
        self.ui.library.size = ViewSize::Medium;
        self.ui.library_size_reset = true;
        true
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text = toml::to_string_pretty(self)?;
        atomic_write(path, text.as_bytes(), 0o600)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_goes_back_to_medium_once() {
        let old = "[ui.library]\nmode = \"list\"\nsize = \"large\"\n";
        let mut config: Config = toml::from_str(old).unwrap();
        assert!(config.upgrade());
        assert_eq!(config.ui.library.size, ViewSize::Medium);
        assert_eq!(config.ui.library.mode, ViewMode::List, "only the size");

        // What is picked afterwards stays, also after a restart.
        config.ui.library.size = ViewSize::Large;
        let mut config: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert!(!config.upgrade());
        assert_eq!(config.ui.library.size, ViewSize::Large);
        assert!(!Config::default().upgrade(), "nothing to do for a new user");
    }

    #[test]
    fn missing_file_gives_defaults_and_partial_files_merge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(Config::load(&path).unwrap(), Config::default());

        std::fs::write(&path, "[sync]\nauto_sync = false\n").unwrap();
        let config = Config::load(&path).unwrap();
        assert!(!config.sync.auto_sync);
        assert_eq!(config.sync.watched_threshold, 0.85);
        assert!(config.player.autoplay_next);
        assert_eq!(config.player.skip_intro, SkipMode::Button);
        assert!(config.player.skip_times_online);

        std::fs::write(&path, "[player]\nskip_credits = \"auto\"\n").unwrap();
        let player = Config::load(&path).unwrap().player;
        assert_eq!(player.skip_mode(SegmentKind::Outro), SkipMode::Auto);
        assert_eq!(player.skip_mode(SegmentKind::Recap), SkipMode::Button);
    }

    #[test]
    fn a_banner_library_survives_saving_and_older_files_get_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[ui]\nsetup_completed = true\n").unwrap();
        let mut config = Config::load(&path).unwrap();
        assert_eq!(config.ui.banner, BannerSource::Auto);
        assert!(config.ui.banner_trailers && !config.ui.reduce_motion);

        for banner in [BannerSource::Library("abc".into()), BannerSource::All] {
            config.ui.banner = banner;
            config.save(&path).unwrap();
            assert_eq!(Config::load(&path).unwrap(), config);
        }
    }

    #[test]
    fn settings_of_the_removed_mpv_player_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[player]\nbackend = \"mpv\"\nmpv_path = \"mpv\"\nhwdec = \"auto-safe\"\nextra_args = []\nautoplay_next = false\n",
        )
        .unwrap();
        assert!(!Config::load(&path).unwrap().player.autoplay_next);
    }

    #[test]
    fn settings_of_the_removed_tui_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[ui]\ndefault = \"tui\"\nsetup_completed = true\n\n[tui]\nposters = true\n\n[tui.keys]\nplay = \"p\"\n",
        )
        .unwrap();
        assert!(Config::load(&path).unwrap().ui.setup_completed);
    }

    #[test]
    fn config_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = Config::default();
        config.jellyfin.url = Some("https://example.org".into());
        config.secrets.backend = SecretBackend::SecretService;
        config.ui.library = ViewConfig {
            mode: ViewMode::List,
            size: ViewSize::Large,
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
    }
}
