//! Offline downloads of the user's own Jellyfin titles.
//!
//! A worker fetches one file at a time, oldest first. Bytes go to `<file>.part`; only a file
//! of the announced size is renamed to its final name, so a finished name always means a
//! complete file. An interrupted download continues from its partial file when the server
//! still has the same version, and starts over when it changed. The SHA-256 of every
//! finished file is stored, so a later check can tell whether it was damaged on disk.
//!
//! Pausing or removing the running download goes to the worker as a signal; it cleans up
//! itself, so nobody deletes a file the worker is still writing.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use musubi_domain::{
    Download, DownloadState, Episode, ItemKind, LibraryItem, LocalSubtitle, download_file,
    format_size,
};
use musubi_jellyfin::Error as JellyfinError;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Notify, watch};
use tokio::time::timeout;

use crate::inner::{Inner, JellyfinSession, now};
use crate::{Core, CoreError, CoreEvent, Result};

/// Space every download leaves free on its drive, so the system keeps working.
pub const RESERVE_BYTES: u64 = 2_000_000_000;
/// How long the worker sleeps when nothing is due, unless woken earlier.
const IDLE: Duration = Duration::from_secs(60);
const MAX_BACKOFF_SECS: i64 = 3600;
/// How often the running download reports its progress.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

fn backoff_secs(attempts: u32) -> i64 {
    (30i64 << attempts.min(10)).min(MAX_BACKOFF_SECS)
}

/// What the user asked the running download to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Pause,
    Remove,
}

struct Active {
    item_id: String,
    stop: watch::Sender<Option<Stop>>,
    received: Arc<AtomicU64>,
}

/// The worker's shared state, kept in [`Inner`].
#[derive(Default)]
pub(crate) struct Transfers {
    wake: Notify,
    /// Held while a state changes, so a pause and the worker starting the same download
    /// cannot overwrite each other.
    lock: tokio::sync::Mutex<()>,
    active: Mutex<Option<Active>>,
}

impl Transfers {
    /// Bytes of the running download so far, if it is this one.
    fn live_received(&self, item_id: &str) -> Option<u64> {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|a| a.item_id == item_id)
            .map(|a| a.received.load(Ordering::Relaxed))
    }

    /// Asks the running download to stop. False if it is not running.
    fn stop(&self, item_id: &str, how: Stop) -> bool {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        match active.as_ref().filter(|a| a.item_id == item_id) {
            Some(active) => {
                let _ = active.stop.send(Some(how));
                true
            }
            None => false,
        }
    }
}

/// The downloads folder, the space taken and left, and the user's limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadStorage {
    /// Where new downloads go.
    pub folder: PathBuf,
    /// Bytes all downloads take on disk, partial files included.
    pub used: u64,
    /// Free bytes on the folder's drive, if they could be read.
    pub free: Option<u64>,
    pub limit: Option<u64>,
}

/// Whether `needed` more bytes may be written, or why not.
fn check_room(
    needed: u64,
    free: u64,
    used: u64,
    limit: Option<u64>,
) -> std::result::Result<(), String> {
    if needed.saturating_add(RESERVE_BYTES) > free {
        return Err(format!(
            "Not enough space: this needs {} and {} are free. Musubi keeps {} free on the drive.",
            format_size(needed),
            format_size(free),
            format_size(RESERVE_BYTES),
        ));
    }
    if let Some(limit) = limit
        && used.saturating_add(needed) > limit
    {
        return Err(format!(
            "This would go over your download limit of {}. Remove downloads or raise the \
             limit in Storage.",
            format_size(limit)
        ));
    }
    Ok(())
}

/// Free bytes on the drive of `folder`, or of its nearest existing parent.
fn free_space(folder: &Path) -> Option<u64> {
    folder
        .ancestors()
        .find(|p| p.exists())
        .and_then(|p| fs4::available_space(p).ok())
}

/// How a download attempt ended.
enum Outcome {
    Done,
    Paused,
    Removed,
    /// A temporary problem; try again later.
    Retry(String),
    /// Needs the user.
    Fail(String),
}

/// Sorts a Jellyfin error into retry-later or ask-the-user.
fn judge(error: &JellyfinError) -> Outcome {
    match error {
        JellyfinError::DownloadNotAllowed => Outcome::Fail(error.to_string()),
        JellyfinError::Unauthorized => Outcome::Fail(
            "Jellyfin no longer accepts your login. Log in again in Settings.".to_owned(),
        ),
        JellyfinError::Http { status: 404, .. } => {
            Outcome::Fail("This file is no longer on the Jellyfin server.".to_owned())
        }
        // A resume the server could not serve; the partial file is gone and it starts over.
        JellyfinError::Http { status: 416, .. } => Outcome::Retry(error.to_string()),
        JellyfinError::Http { status, .. } if *status >= 500 || matches!(status, 408 | 429) => {
            Outcome::Retry(error.to_string())
        }
        JellyfinError::Transport(_) => Outcome::Retry(error.to_string()),
        JellyfinError::Other(_) => Outcome::Retry(error.to_string()),
        _ => Outcome::Fail(error.to_string()),
    }
}

/// Sorts a disk error into a message the user can act on.
fn judge_io(error: &std::io::Error, folder: &Path) -> Outcome {
    match error.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => Outcome::Fail(
            "The drive is full. Free some space or choose another folder in Storage.".to_owned(),
        ),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
            Outcome::Fail(format!("Musubi may not write to {}.", folder.display()))
        }
        _ => Outcome::Fail(format!("Could not write the file: {error}")),
    }
}

pub(crate) fn spawn_worker(inner: Arc<Inner>) {
    let weak = Arc::downgrade(&inner);
    drop(inner);
    tokio::spawn(async move {
        if let Some(inner) = weak.upgrade()
            && let Err(error) = requeue_interrupted(&inner).await
        {
            tracing::error!(%error, "could not resume downloads");
        }
        loop {
            // A strong reference only lives for one round, so the task ends with the last
            // `Core`.
            let Some(inner) = weak.upgrade() else { return };
            let wait = match next(&inner).await {
                Ok(Next::Run(download, stop, received)) => {
                    run(&inner, *download, stop, received).await;
                    continue;
                }
                Ok(Next::Wait(wait)) => wait,
                Err(error) => {
                    tracing::error!(%error, "download queue failed");
                    IDLE
                }
            };
            let wake = async { inner.downloads.wake.notified().await };
            let _ = timeout(wait, wake).await;
        }
    });
}

/// A download that was running when Musubi quit waits for its turn again.
async fn requeue_interrupted(inner: &Inner) -> Result<()> {
    let _guard = inner.downloads.lock.lock().await;
    for mut download in inner.db.downloads().await? {
        if download.state == DownloadState::Active {
            download.state = DownloadState::Queued;
            inner.db.download_put(&download).await?;
        }
    }
    Ok(())
}

enum Next {
    Run(Box<Download>, watch::Receiver<Option<Stop>>, Arc<AtomicU64>),
    Wait(Duration),
}

/// Picks the oldest download that is due and marks it running.
async fn next(inner: &Inner) -> Result<Next> {
    if inner.jellyfin().is_none() {
        return Ok(Next::Wait(IDLE));
    }
    let _guard = inner.downloads.lock.lock().await;
    let now = now();
    let downloads = inner.db.downloads().await?;
    let due = downloads.into_iter().find(|d| match &d.state {
        DownloadState::Queued => true,
        DownloadState::Retrying { at, .. } => *at <= now,
        _ => false,
    });
    let Some(mut download) = due else {
        let soonest = inner
            .db
            .downloads()
            .await?
            .iter()
            .filter_map(|d| match d.state {
                DownloadState::Retrying { at, .. } => Some(at),
                _ => None,
            })
            .min();
        let wait = soonest.map_or(IDLE, |at| {
            Duration::from_secs(u64::try_from(at - now).unwrap_or(0).max(1)).min(IDLE)
        });
        return Ok(Next::Wait(wait));
    };
    download.state = DownloadState::Active;
    inner.db.download_put(&download).await?;
    let (stop, stop_rx) = watch::channel(None);
    let received = Arc::new(AtomicU64::new(0));
    *inner
        .downloads
        .active
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(Active {
        item_id: download.item_id.clone(),
        stop,
        received: Arc::clone(&received),
    });
    inner.emit(CoreEvent::DownloadsChanged);
    Ok(Next::Run(Box::new(download), stop_rx, received))
}

/// Runs one attempt and stores how it ended.
async fn run(
    inner: &Inner,
    mut download: Download,
    mut stop: watch::Receiver<Option<Stop>>,
    received: Arc<AtomicU64>,
) {
    let outcome = match inner.jellyfin() {
        // The user's word wins in every phase: while asking the server, while checking the
        // bytes already here, and while bytes arrive. A write still under way finishes on
        // its own; the partial file only grows by it.
        Some(session) => tokio::select! {
            outcome = transfer(inner, &session, &mut download, &received) => outcome,
            how = stopped(&mut stop) => match how {
                Stop::Remove => Outcome::Removed,
                Stop::Pause => Outcome::Paused,
            },
        },
        None => Outcome::Retry("Not logged in to Jellyfin".to_owned()),
    };
    let _guard = inner.downloads.lock.lock().await;
    *inner
        .downloads
        .active
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    let stored = match outcome {
        Outcome::Done => {
            download.state = DownloadState::Done;
            download.attempts = 0;
            inner.db.download_put(&download).await
        }
        Outcome::Paused => {
            download.state = DownloadState::Paused;
            inner.db.download_put(&download).await
        }
        Outcome::Removed => {
            remove_files(&download).await;
            inner.db.download_delete(&download.item_id).await
        }
        Outcome::Retry(error) => {
            tracing::warn!(item = %download.item_id, %error, "download will be retried");
            download.attempts += 1;
            download.state = DownloadState::Retrying {
                at: now() + backoff_secs(download.attempts - 1),
                error,
            };
            inner.db.download_put(&download).await
        }
        Outcome::Fail(error) => {
            tracing::warn!(item = %download.item_id, %error, "download failed");
            download.state = DownloadState::Failed(error);
            inner.db.download_put(&download).await
        }
    };
    if let Err(error) = stored {
        tracing::error!(%error, "could not store the download state");
    }
    inner.emit(CoreEvent::DownloadsChanged);
}

/// Waits until the user pauses or removes the running download.
async fn stopped(stop: &mut watch::Receiver<Option<Stop>>) -> Stop {
    loop {
        if let Some(how) = *stop.borrow_and_update() {
            return how;
        }
        if stop.changed().await.is_err() {
            // The sender lives in `Transfers` until this attempt ends; never stop on our own.
            std::future::pending::<()>().await;
        }
    }
}

/// SHA-256 of the first `len` bytes of a file, off the async threads.
async fn hash_file(path: PathBuf, len: Option<u64>) -> std::io::Result<Sha256> {
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        let mut reader: Box<dyn Read> = match len {
            Some(len) => Box::new(file.take(len)),
            None => Box::new(file),
        };
        let mut hasher = Sha256::new();
        let mut buffer = vec![0; 1 << 20];
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                return Ok(hasher);
            }
            hasher.update(&buffer[..read]);
        }
    })
    .await
    .map_err(std::io::Error::other)?
}

fn hex(hasher: Sha256) -> String {
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

async fn file_len(path: &Path) -> Option<u64> {
    tokio::fs::metadata(path).await.ok().map(|m| m.len())
}

/// One attempt at fetching the file, from where the partial file ends.
async fn transfer(
    inner: &Inner,
    session: &JellyfinSession,
    download: &mut Download,
    received: &AtomicU64,
) -> Outcome {
    let client = &session.client;
    let media = match client.media_file(&session.user_id, &download.item_id).await {
        Ok(media) => media,
        Err(error) => return judge(&error),
    };
    let part = download.part_path();
    let mut from = file_len(&part).await.unwrap_or(0);
    // The container is only known now; a file that has not started yet takes its name.
    if from == 0
        && let Some(container) = media.container.as_deref().and_then(|c| c.split(',').next())
    {
        download.path.set_extension(container.to_lowercase());
    }
    let part = download.part_path();
    if media.size.is_some() {
        download.size = media.size;
    }
    received.store(from, Ordering::Relaxed);
    // The size and the file name are known now. Stored first, so a list the GUI reloads
    // meanwhile has them too; then the queue shows them before the first byte arrives.
    if let Err(error) = inner.db.download_put(download).await {
        return Outcome::Fail(error.to_string());
    }
    inner.emit(CoreEvent::DownloadProgress {
        item_id: download.item_id.clone(),
        received: from,
        total: download.size,
    });
    if download.size.is_some_and(|size| from > size) {
        let _ = tokio::fs::remove_file(&part).await;
        from = 0;
    }
    let Some(folder) = download.path.parent().map(Path::to_path_buf) else {
        return Outcome::Fail("The download has no folder".to_owned());
    };

    // Room for the rest of the file, below the reserve and the user's limit.
    let needed = download.size.map_or(0, |size| size.saturating_sub(from));
    let used = match used_bytes(inner).await {
        Ok(used) => used,
        Err(error) => return Outcome::Fail(error.to_string()),
    };
    if let Some(free) = free_space(&folder)
        && let Err(message) = check_room(needed, free, used, inner.config().downloads.limit_bytes)
    {
        return Outcome::Fail(message);
    }
    if let Err(error) = tokio::fs::create_dir_all(&folder).await {
        return judge_io(&error, &folder);
    }

    let mut hasher = Sha256::new();
    if from > 0 {
        // The checksum covers the whole file, so the bytes already here go in first.
        match hash_file(part.clone(), Some(from)).await {
            Ok(existing) => hasher = existing,
            Err(error) => return judge_io(&error, &folder),
        }
    }
    let mut body = match client
        .download(&download.item_id, from, download.etag.as_deref())
        .await
    {
        Ok(body) => body,
        Err(error) => {
            // A resume the server cannot serve starts over next time.
            if from > 0
                && matches!(
                    error,
                    JellyfinError::Other(_) | JellyfinError::Http { status: 416, .. }
                )
            {
                let _ = tokio::fs::remove_file(&part).await;
            }
            return judge(&error);
        }
    };
    if body.start == 0 && from > 0 {
        // The file changed on the server; the partial one belongs to the old version.
        from = 0;
        hasher = Sha256::new();
    }
    download.etag = body.validator.clone().or(download.etag.take());
    // What Jellyfin says about the file counts first: the length of a response that breaks
    // off says nothing about the file.
    download.size = download.size.or(body.total);
    // The validator and size are known now; store them so a later resume can use them.
    if let Err(error) = inner.db.download_put(download).await {
        return Outcome::Fail(error.to_string());
    }

    let mut options = tokio::fs::OpenOptions::new();
    options.create(true);
    if from == 0 {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    let mut file = match options.open(&part).await {
        Ok(file) => file,
        Err(error) => return judge_io(&error, &folder),
    };
    let mut written = from;
    received.store(written, Ordering::Relaxed);
    let mut reported = Instant::now();
    loop {
        match body.chunk().await {
            Ok(Some(bytes)) => {
                let bytes = bytes.as_ref();
                if let Err(error) = file.write_all(bytes).await {
                    return judge_io(&error, &folder);
                }
                hasher.update(bytes);
                written += bytes.len() as u64;
                received.store(written, Ordering::Relaxed);
                if reported.elapsed() >= PROGRESS_EVERY {
                    reported = Instant::now();
                    inner.emit(CoreEvent::DownloadProgress {
                        item_id: download.item_id.clone(),
                        received: written,
                        total: download.size,
                    });
                }
            }
            Ok(None) => break,
            Err(error) => {
                let _ = file.flush().await;
                download.received = written;
                return judge(&error);
            }
        }
    }
    if let Err(error) = file.sync_all().await {
        return judge_io(&error, &folder);
    }
    drop(file);
    download.received = written;
    match download.size {
        Some(size) if written < size => {
            return Outcome::Retry(format!(
                "The connection ended after {} of {}",
                format_size(written),
                format_size(size)
            ));
        }
        Some(size) if written > size => {
            let _ = tokio::fs::remove_file(&part).await;
            return Outcome::Retry("The server sent more than the file holds".to_owned());
        }
        _ => {}
    }
    if let Err(error) = tokio::fs::rename(&part, &download.path).await {
        return judge_io(&error, &folder);
    }
    download.size = Some(written);
    download.sha256 = Some(hex(hasher));
    download.subtitles = save_subtitles(session, &download.path, &media.subtitles).await;
    Outcome::Done
}

/// Saves external subtitles next to the video as `<video>.<language>.<format>`. A subtitle
/// that fails to load is skipped; the video plays without it.
async fn save_subtitles(
    session: &JellyfinSession,
    video: &Path,
    subtitles: &[musubi_jellyfin::ExternalSubtitle],
) -> Vec<LocalSubtitle> {
    let stem = video
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut saved = Vec::new();
    for (index, subtitle) in subtitles.iter().enumerate() {
        let language = subtitle
            .language
            .as_deref()
            .filter(|l| l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or("und");
        let format: String = subtitle
            .format
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        // Two subtitles in one language keep apart by their position.
        let name = if index == 0 {
            format!("{stem}.{language}.{format}")
        } else {
            format!("{stem}.{language}.{index}.{format}")
        };
        let path = video.with_file_name(name);
        let result = match session.client.subtitle_file(subtitle).await {
            Ok(bytes) => tokio::fs::write(&path, bytes)
                .await
                .map_err(CoreError::from),
            Err(error) => Err(error.into()),
        };
        match result {
            Ok(()) => saved.push(LocalSubtitle {
                path,
                title: subtitle.title.clone(),
                language: subtitle.language.clone(),
            }),
            Err(error) => tracing::warn!(%error, "subtitle not saved"),
        }
    }
    saved
}

/// Deletes the video, its partial file, its subtitles, and the folders they leave empty.
async fn remove_files(download: &Download) {
    for path in [download.path.clone(), download.part_path()]
        .into_iter()
        .chain(download.subtitles.iter().map(|s| s.path.clone()))
    {
        if let Err(error) = tokio::fs::remove_file(&path).await
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, path = %path.display(), "could not delete a download");
        }
    }
    // The season folder, then the title folder; `remove_dir` keeps any that are not empty.
    let levels = if download.season.is_some() { 2 } else { 1 };
    for folder in download.path.ancestors().skip(1).take(levels) {
        if tokio::fs::remove_dir(folder).await.is_err() {
            break;
        }
    }
}

/// Bytes every download takes on disk now.
async fn used_bytes(inner: &Inner) -> Result<u64> {
    let mut used = 0;
    for download in inner.db.downloads().await? {
        used += match download.state {
            DownloadState::Done => download.size.unwrap_or(0),
            _ => file_len(&download.part_path()).await.unwrap_or(0),
        };
    }
    Ok(used)
}

impl Core {
    /// Every download, oldest first, with the bytes on disk filled in.
    pub async fn downloads(&self) -> Result<Vec<Download>> {
        let transfers = &self.inner.downloads;
        let mut downloads = self.inner.db.downloads().await?;
        for download in &mut downloads {
            download.received = match &download.state {
                DownloadState::Done => download.size.unwrap_or(download.received),
                _ => match transfers.live_received(&download.item_id) {
                    Some(live) => live,
                    None => file_len(&download.part_path()).await.unwrap_or(0),
                },
            };
        }
        Ok(downloads)
    }

    /// Queues a movie. Returns how many files were added or started again.
    pub async fn download_movie(&self, movie: &LibraryItem) -> Result<usize> {
        if movie.kind != ItemKind::Movie {
            return Err(CoreError::Invalid(format!("{} is not a movie", movie.name)));
        }
        let folder = self.download_folder();
        let path = folder.join(download_file(&movie.name, None, None, &movie.name, "mkv"));
        let fresh = Download {
            item_id: movie.id.clone(),
            title_id: movie.id.clone(),
            title: movie.name.clone(),
            season: None,
            episode: None,
            name: movie.name.clone(),
            path,
            size: None,
            received: 0,
            etag: None,
            sha256: None,
            subtitles: vec![],
            state: DownloadState::Queued,
            attempts: 0,
            added_at: now(),
        };
        self.enqueue(vec![fresh]).await
    }

    /// Queues episodes of a series, e.g. the season on screen. Returns how many files were
    /// added or started again.
    pub async fn download_episodes(
        &self,
        series: &LibraryItem,
        episodes: &[Episode],
    ) -> Result<usize> {
        let folder = self.download_folder();
        let added_at = now();
        let fresh = episodes
            .iter()
            .map(|episode| Download {
                item_id: episode.id.clone(),
                title_id: series.id.clone(),
                title: series.name.clone(),
                season: Some(episode.season_number),
                episode: Some(episode.number),
                name: episode.name.clone(),
                path: folder.join(download_file(
                    &series.name,
                    Some(episode.season_number),
                    Some(episode.number),
                    &episode.name,
                    "mkv",
                )),
                size: None,
                received: 0,
                etag: None,
                sha256: None,
                subtitles: vec![],
                state: DownloadState::Queued,
                attempts: 0,
                added_at,
            })
            .collect();
        self.enqueue(fresh).await
    }

    /// Adds new downloads and starts paused or failed ones of the same files again. A file
    /// that is done or already on its way is left alone.
    async fn enqueue(&self, fresh: Vec<Download>) -> Result<usize> {
        let inner = &self.inner;
        let _guard = inner.downloads.lock.lock().await;
        let known = inner.db.downloads().await?;
        let mut changed = 0;
        for download in fresh {
            match known.iter().find(|d| d.item_id == download.item_id) {
                None => {
                    inner.db.download_put(&download).await?;
                    changed += 1;
                }
                Some(existing)
                    if matches!(
                        existing.state,
                        DownloadState::Paused | DownloadState::Failed(_)
                    ) =>
                {
                    let mut again = existing.clone();
                    again.state = DownloadState::Queued;
                    again.attempts = 0;
                    inner.db.download_put(&again).await?;
                    changed += 1;
                }
                Some(_) => {}
            }
        }
        if changed > 0 {
            inner.emit(CoreEvent::DownloadsChanged);
            inner.downloads.wake.notify_one();
        }
        Ok(changed)
    }

    /// Pauses a download; the partial file is kept.
    pub async fn pause_download(&self, item_id: &str) -> Result<()> {
        let inner = &self.inner;
        let _guard = inner.downloads.lock.lock().await;
        if inner.downloads.stop(item_id, Stop::Pause) {
            return Ok(());
        }
        self.set_state(item_id, |state| {
            state.is_pending().then_some(DownloadState::Paused)
        })
        .await
    }

    /// Continues a paused download, or tries a failed or waiting one right away.
    pub async fn resume_download(&self, item_id: &str) -> Result<()> {
        let _guard = self.inner.downloads.lock.lock().await;
        self.set_state(item_id, |state| {
            matches!(
                state,
                DownloadState::Paused | DownloadState::Failed(_) | DownloadState::Retrying { .. }
            )
            .then_some(DownloadState::Queued)
        })
        .await?;
        self.inner.downloads.wake.notify_one();
        Ok(())
    }

    /// Pauses every download that is waiting or running.
    pub async fn pause_all_downloads(&self) -> Result<()> {
        for download in self.inner.db.downloads().await? {
            if download.state.is_pending() {
                self.pause_download(&download.item_id).await?;
            }
        }
        Ok(())
    }

    /// Continues every paused download.
    pub async fn resume_all_downloads(&self) -> Result<()> {
        for download in self.inner.db.downloads().await? {
            if download.state == DownloadState::Paused {
                self.resume_download(&download.item_id).await?;
            }
        }
        Ok(())
    }

    /// Cancels a download or deletes a finished one, with its files.
    pub async fn remove_download(&self, item_id: &str) -> Result<()> {
        let inner = &self.inner;
        let _guard = inner.downloads.lock.lock().await;
        if inner.downloads.stop(item_id, Stop::Remove) {
            return Ok(());
        }
        let Some(download) = inner
            .db
            .downloads()
            .await?
            .into_iter()
            .find(|d| d.item_id == item_id)
        else {
            return Ok(());
        };
        remove_files(&download).await;
        inner.db.download_delete(item_id).await?;
        inner.emit(CoreEvent::DownloadsChanged);
        Ok(())
    }

    /// Removes every download of a series or movie.
    pub async fn remove_title_downloads(&self, title_id: &str) -> Result<()> {
        for download in self.inner.db.downloads().await? {
            if download.title_id == title_id {
                self.remove_download(&download.item_id).await?;
            }
        }
        Ok(())
    }

    /// Reads a finished file again and compares it with the checksum taken when it was
    /// downloaded. A damaged or missing file is marked failed, so it can be downloaded
    /// again. Returns whether the file is intact.
    pub async fn verify_download(&self, item_id: &str) -> Result<bool> {
        let inner = &self.inner;
        let download = inner
            .db
            .downloads()
            .await?
            .into_iter()
            .find(|d| d.item_id == item_id)
            .ok_or_else(|| CoreError::Invalid(format!("no download {item_id}")))?;
        if download.state != DownloadState::Done {
            return Err(CoreError::Invalid(
                "only finished downloads can be checked".to_owned(),
            ));
        }
        let problem = match hash_file(download.path.clone(), None).await.map(hex) {
            Ok(sum) if Some(&sum) == download.sha256.as_ref() => None,
            Ok(_) => Some("The file was damaged on disk. Download it again."),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Some("The file is missing from the downloads folder. Download it again.")
            }
            Err(error) => return Err(error.into()),
        };
        let Some(problem) = problem else {
            return Ok(true);
        };
        let _guard = inner.downloads.lock.lock().await;
        let mut damaged = download;
        // A new attempt fetches the whole file again.
        let _ = tokio::fs::remove_file(&damaged.path).await;
        damaged.state = DownloadState::Failed(problem.to_owned());
        damaged.sha256 = None;
        damaged.etag = None;
        inner.db.download_put(&damaged).await?;
        inner.emit(CoreEvent::DownloadsChanged);
        Ok(false)
    }

    /// The folder new downloads go to: the configured one, else `Musubi` in the videos
    /// folder.
    pub fn download_folder(&self) -> PathBuf {
        self.config()
            .downloads
            .folder
            .unwrap_or_else(|| self.inner.paths.downloads_dir.clone())
    }

    /// Makes `folder` the place for new downloads, after making sure Musubi can write
    /// there. Existing downloads stay where they are.
    pub async fn set_download_folder(&self, folder: &Path) -> Result<()> {
        if !folder.is_absolute() {
            return Err(CoreError::Invalid(
                "Choose a full path, starting with /".to_owned(),
            ));
        }
        tokio::fs::create_dir_all(folder).await?;
        let probe = folder.join(".musubi-write-test");
        tokio::fs::write(&probe, b"").await?;
        tokio::fs::remove_file(&probe).await?;
        let folder = folder.to_path_buf();
        self.update_config(|config| config.downloads.folder = Some(folder))?;
        self.inner.emit(CoreEvent::DownloadsChanged);
        Ok(())
    }

    /// Sends new downloads to the default folder again, `Musubi` in the videos folder.
    pub fn reset_download_folder(&self) -> Result<()> {
        self.update_config(|config| config.downloads.folder = None)?;
        self.inner.emit(CoreEvent::DownloadsChanged);
        Ok(())
    }

    /// Deletes the finished downloads that Jellyfin has marked as watched. Returns how many
    /// files went.
    pub async fn remove_watched_downloads(&self) -> Result<usize> {
        let session = self.require_jellyfin()?;
        let done: Vec<Download> = self
            .inner
            .db
            .downloads()
            .await?
            .into_iter()
            .filter(|d| d.state == DownloadState::Done)
            .collect();
        let mut titles: Vec<(&str, bool)> = done
            .iter()
            .map(|d| (d.title_id.as_str(), d.season.is_some()))
            .collect();
        titles.sort_unstable();
        titles.dedup();
        let mut watched = std::collections::HashSet::new();
        for (title_id, series) in titles {
            if series {
                let episodes = session.client.episodes(&session.user_id, title_id).await?;
                watched.extend(episodes.into_iter().filter(|e| e.played).map(|e| e.id));
            } else if session
                .client
                .item(&session.user_id, title_id)
                .await?
                .is_some_and(|movie| movie.played)
            {
                watched.insert(title_id.to_owned());
            }
        }
        let mut removed = 0;
        for download in done.iter().filter(|d| watched.contains(&d.item_id)) {
            self.remove_download(&download.item_id).await?;
            removed += 1;
        }
        Ok(removed)
    }

    /// Sets or clears the most bytes all downloads may take.
    pub fn set_download_limit(&self, limit: Option<u64>) -> Result<()> {
        self.update_config(|config| config.downloads.limit_bytes = limit)?;
        self.inner.emit(CoreEvent::DownloadsChanged);
        Ok(())
    }

    /// Folder, space and limit for the Storage section.
    pub async fn download_storage(&self) -> Result<DownloadStorage> {
        let folder = self.download_folder();
        Ok(DownloadStorage {
            free: free_space(&folder),
            used: used_bytes(&self.inner).await?,
            limit: self.config().downloads.limit_bytes,
            folder,
        })
    }

    async fn set_state(
        &self,
        item_id: &str,
        change: impl FnOnce(&DownloadState) -> Option<DownloadState>,
    ) -> Result<()> {
        let inner = &self.inner;
        let Some(mut download) = inner
            .db
            .downloads()
            .await?
            .into_iter()
            .find(|d| d.item_id == item_id)
        else {
            return Ok(());
        };
        if let Some(state) = change(&download.state) {
            download.state = state;
            download.attempts = 0;
            inner.db.download_put(&download).await?;
            inner.emit(CoreEvent::DownloadsChanged);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_keeps_the_reserve_and_the_limit() {
        let gb = 1_000_000_000;
        assert!(check_room(gb, 10 * gb, 0, None).is_ok());
        let full = check_room(9 * gb, 10 * gb, 0, None).unwrap_err();
        assert!(full.contains("9.0 GB") && full.contains("2.0 GB"), "{full}");
        assert!(check_room(gb, 100 * gb, 4 * gb, Some(5 * gb)).is_ok());
        let over = check_room(2 * gb, 100 * gb, 4 * gb, Some(5 * gb)).unwrap_err();
        assert!(over.contains("limit of 5.0 GB"), "{over}");
    }

    #[test]
    fn retries_wait_longer_each_time_up_to_an_hour() {
        assert_eq!(backoff_secs(0), 30);
        assert_eq!(backoff_secs(1), 60);
        assert_eq!(backoff_secs(20), MAX_BACKOFF_SECS);
    }

    #[test]
    fn errors_split_into_retry_and_ask_the_user() {
        let retry = |e: JellyfinError| matches!(judge(&e), Outcome::Retry(_));
        assert!(retry(JellyfinError::Http {
            status: 503,
            message: String::new()
        }));
        assert!(!retry(JellyfinError::DownloadNotAllowed));
        assert!(!retry(JellyfinError::Unauthorized));
        assert!(!retry(JellyfinError::Http {
            status: 404,
            message: String::new()
        }));
    }
}
