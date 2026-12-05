//! Offline downloads: movies and episodes of the user's own Jellyfin library kept on disk.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where a download stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadState {
    /// Waiting for its turn.
    Queued,
    /// Bytes are arriving.
    Active,
    /// Stopped by the user; the partial file is kept.
    Paused,
    /// A temporary error such as a lost connection. It tries again on its own at `at`
    /// (Unix seconds).
    Retrying { at: i64, error: String },
    /// An error that needs the user, such as downloads being disabled for the account or
    /// a full disk. Only a retry by hand starts it again.
    Failed(String),
    /// Complete and checked against the size the server announced.
    Done,
}

impl DownloadState {
    /// Still has bytes to fetch without the user doing anything.
    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Queued | Self::Active | Self::Retrying { .. })
    }
}

/// An external subtitle file saved next to the video.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalSubtitle {
    pub path: PathBuf,
    pub title: Option<String>,
    pub language: Option<String>,
}

/// A movie or an episode kept on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    /// Jellyfin ID of the movie or episode.
    pub item_id: String,
    /// The series or movie it belongs to. Episodes of one series are grouped by it.
    pub title_id: String,
    /// Name of that series or movie.
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// Name of the episode, or of the movie again.
    pub name: String,
    /// The finished file. While downloading, the bytes go to [`Download::part_path`].
    pub path: PathBuf,
    /// Size the server announced, once known.
    pub size: Option<u64>,
    /// Bytes on disk so far.
    pub received: u64,
    /// Version of the server's file. A resume only continues the same version.
    pub etag: Option<String>,
    /// SHA-256 of the finished file, in lowercase hex, for a later check.
    pub sha256: Option<String>,
    #[serde(default)]
    pub subtitles: Vec<LocalSubtitle>,
    pub state: DownloadState,
    /// Failed tries in a row; the wait before the next one grows with it.
    #[serde(default)]
    pub attempts: u32,
    /// Unix seconds; the queue runs oldest first.
    pub added_at: i64,
}

impl Download {
    /// The file the bytes go to until the download is complete.
    pub fn part_path(&self) -> PathBuf {
        part_path(&self.path)
    }

    /// Share of the file that has arrived, once the size is known.
    pub fn fraction(&self) -> Option<f32> {
        self.size
            .filter(|s| *s > 0)
            .map(|s| (self.received as f32 / s as f32).min(1.0))
    }
}

/// A size for people, e.g. `820 MB` or `1.4 GB`, in decimal units like file managers use.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if value < 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

/// `<file>.part` next to the finished file.
pub fn part_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

/// Where a download is saved, relative to the downloads folder: a folder per title, one per
/// season, and a file name that sorts episodes in order, e.g.
/// `Frieren/Season 01/Frieren - S01E03 - The Name.mkv`. A movie sits in its own folder.
pub fn download_file(
    title: &str,
    season: Option<u32>,
    episode: Option<u32>,
    name: &str,
    container: &str,
) -> PathBuf {
    let title = safe_name(title, "Untitled");
    let extension = match safe_name(container, "").to_lowercase() {
        ext if ext.is_empty() || ext.contains('.') => "mkv".to_owned(),
        ext => ext,
    };
    match (season, episode) {
        (Some(season), Some(episode)) => {
            let mut file = format!("{title} - S{season:02}E{episode:02}");
            let name = safe_name(name, "");
            if !name.is_empty() {
                file = format!("{file} - {name}");
            }
            PathBuf::from(&title)
                .join(format!("Season {season:02}"))
                .join(format!("{}.{extension}", cut(&file, 180)))
        }
        _ => PathBuf::from(&title).join(format!("{}.{extension}", cut(&title, 180))),
    }
}

/// A name safe to use as one path component on Linux and on the usual removable drives.
fn safe_name(value: &str, fallback: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    // A leading dot would hide the folder; trailing dots trip up FAT and exFAT drives.
    let trimmed = collapsed.trim_matches('.').trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        cut(trimmed, 120)
    }
}

/// At most `max` bytes, cut at a character boundary, so a name stays within the 255 bytes
/// a file name may have even with Japanese titles.
fn cut(value: &str, max: usize) -> String {
    let mut end = value.len().min(max);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episodes_get_a_folder_per_title_and_season() {
        assert_eq!(
            download_file("Frieren", Some(1), Some(3), "The Name", "mkv"),
            PathBuf::from("Frieren/Season 01/Frieren - S01E03 - The Name.mkv")
        );
        assert_eq!(
            download_file("Your Name.", None, None, "Your Name.", "MP4"),
            PathBuf::from("Your Name/Your Name.mp4")
        );
    }

    #[test]
    fn names_cannot_leave_the_downloads_folder_or_hide() {
        let path = download_file("../..", Some(1), Some(1), "a/b: c?", "../mkv");
        assert_eq!(
            path,
            PathBuf::from("Untitled/Season 01/Untitled - S01E01 - a b c.mkv")
        );
        assert!(path.components().all(|c| c.as_os_str() != ".."));
        let hidden = download_file(".hidden", None, None, "", "");
        assert_eq!(hidden, PathBuf::from("hidden/hidden.mkv"));
    }

    #[test]
    fn long_names_stay_within_the_file_name_limit() {
        for long in ["x".repeat(400), "葬送のフリーレン".repeat(40)] {
            let path = download_file(&long, Some(1), Some(1), &long, "mkv");
            for part in path.components() {
                let part = part.as_os_str().to_string_lossy();
                assert!(part.len() <= 255, "{}", part.len());
                assert!(!part.contains('\u{fffd}'), "cut inside a character");
            }
        }
    }

    #[test]
    fn sizes_read_like_in_a_file_manager() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1_400_000_000), "1.4 GB");
        assert_eq!(format_size(820_000_000), "820 MB");
        assert_eq!(format_size(2_000_000_000_000), "2.0 TB");
    }

    #[test]
    fn the_part_file_sits_next_to_the_final_file() {
        assert_eq!(
            part_path(Path::new("/v/Frieren/a.mkv")),
            PathBuf::from("/v/Frieren/a.mkv.part")
        );
    }

    #[test]
    fn only_queued_active_and_retrying_downloads_run_by_themselves() {
        let pending = [
            DownloadState::Queued,
            DownloadState::Active,
            DownloadState::Retrying {
                at: 0,
                error: String::new(),
            },
        ];
        assert!(pending.iter().all(DownloadState::is_pending));
        let resting = [
            DownloadState::Paused,
            DownloadState::Failed(String::new()),
            DownloadState::Done,
        ];
        assert!(!resting.iter().any(DownloadState::is_pending));
    }
}
