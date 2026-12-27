//! Offline downloads: what is on this computer, what is on its way, and where it goes.

use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::widget::{column, pick_list, row, text};
use iced::{Center, Element, Fill, Task};
use musubi_core::DownloadStorage;
use musubi_core::domain::{Download, DownloadState, format_size};

use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{library, settings, theme, ui};

const POSTER: (f32, f32) = (46.0, 69.0);
/// Nobody picks a folder this fast; an answer within it means the dialog never opened.
const DIALOG_FAILED_WITHIN: Duration = Duration::from_millis(500);
/// Steps for the download limit; `None` is no limit.
const LIMITS: [Option<u64>; 8] = [
    None,
    Some(10_000_000_000),
    Some(25_000_000_000),
    Some(50_000_000_000),
    Some(100_000_000_000),
    Some(250_000_000_000),
    Some(500_000_000_000),
    Some(1_000_000_000_000),
];

/// A choice in the limit pick list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitOption(Option<u64>);

impl fmt::Display for LimitOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            None => f.write_str("No limit"),
            Some(bytes) => f.write_str(&format_size(bytes)),
        }
    }
}

#[derive(Default)]
pub struct State {
    /// Every download, oldest first. The title page reads it too.
    pub downloads: Vec<Download>,
    storage: Option<DownloadStorage>,
    /// The folder dialog is open.
    choosing: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    WantImage(ImageKey),
    /// The page moved.
    Loaded(Result<Vec<Download>, String>),
    Storage(Result<DownloadStorage, String>),
    OpenTitle(String),
    /// Plays a downloaded file, also without the server.
    Play(String),
    Pause(String),
    Resume(String),
    Remove(String),
    RemoveTitle(String),
    PauseAll,
    ResumeAll,
    Verify(String),
    Verified(Result<bool, String>),
    ChooseFolder,
    /// The folder picked, and whether the dialog answered too fast for a person to have
    /// used it.
    FolderChosen(Option<PathBuf>, bool),
    DefaultFolder,
    Limit(LimitOption),
    RemoveWatched,
    RemovedWatched(Result<usize, String>),
}

pub fn load(app: &App) -> Task<Message> {
    let core = app.core.clone();
    let list = ui::perform(async move { core.downloads().await }, |r| {
        Message::Downloads(Msg::Loaded(r))
    });
    Task::batch([list, load_storage(app)])
}

fn load_storage(app: &App) -> Task<Message> {
    let core = app.core.clone();
    ui::perform(async move { core.download_storage().await }, |r| {
        Message::Downloads(Msg::Storage(r))
    })
}

/// Moves the bar of the running download without asking the core for the whole list.
pub fn progress(app: &mut App, item_id: &str, received: u64, total: Option<u64>) {
    if let Some(download) = app
        .downloads
        .downloads
        .iter_mut()
        .find(|d| d.item_id == item_id)
    {
        download.received = received;
        download.size = total.or(download.size);
    }
}

/// The download of this movie or episode, if there is one.
pub fn find<'a>(app: &'a App, item_id: &str) -> Option<&'a Download> {
    app.downloads
        .downloads
        .iter()
        .find(|d| d.item_id == item_id)
}

fn perform(
    future: impl Future<Output = musubi_core::Result<()>> + Send + 'static,
) -> Task<Message> {
    ui::perform(future, Message::Notify)
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let core = app.core.clone();
    match msg {
        Msg::WantImage(key) => return app.want_image(key),
        Msg::Loaded(Ok(downloads)) => app.downloads.downloads = downloads,
        Msg::Storage(Ok(storage)) => app.downloads.storage = Some(storage),
        Msg::Loaded(Err(error)) | Msg::Storage(Err(error)) => app.toast(error, false),
        Msg::OpenTitle(title_id) => {
            return ui::perform(
                async move { core.library_item(&title_id).await },
                |result| match result {
                    Ok(item) => Message::Library(library::Msg::Open(item)),
                    Err(error) => Message::Notify(Err(error)),
                },
            );
        }
        Msg::Play(id) => return perform(async move { core.play_download(&id).await }),
        Msg::Pause(id) => return perform(async move { core.pause_download(&id).await }),
        Msg::Resume(id) => return perform(async move { core.resume_download(&id).await }),
        Msg::Remove(id) => return perform(async move { core.remove_download(&id).await }),
        Msg::RemoveTitle(id) => {
            return perform(async move { core.remove_title_downloads(&id).await });
        }
        Msg::PauseAll => return perform(async move { core.pause_all_downloads().await }),
        Msg::ResumeAll => return perform(async move { core.resume_all_downloads().await }),
        Msg::Verify(id) => {
            return ui::perform(async move { core.verify_download(&id).await }, |r| {
                Message::Downloads(Msg::Verified(r))
            });
        }
        Msg::Verified(Ok(true)) => app.toast("The file is intact", true),
        Msg::Verified(Ok(false)) => app.toast(
            "The file was damaged and needs downloading again; it is in the queue as failed",
            false,
        ),
        Msg::Verified(Err(error)) => app.toast(error, false),
        Msg::ChooseFolder => {
            app.downloads.choosing = true;
            let start = core.download_folder();
            return Task::perform(
                async move {
                    let opened = Instant::now();
                    let folder = rfd::AsyncFileDialog::new()
                        .set_title("Folder for downloads")
                        .set_directory(start)
                        .pick_folder()
                        .await
                        .map(|handle| handle.path().to_path_buf());
                    (folder, opened.elapsed() < DIALOG_FAILED_WITHIN)
                },
                |(folder, instant)| Message::Downloads(Msg::FolderChosen(folder, instant)),
            );
        }
        Msg::FolderChosen(Some(folder), _) => {
            app.downloads.choosing = false;
            return perform(async move { core.set_download_folder(&folder).await });
        }
        // The dialog never showed: without a desktop portal there is none to show.
        Msg::FolderChosen(None, true) => {
            app.downloads.choosing = false;
            app.toast(
                "The folder dialog could not open; it needs xdg-desktop-portal. Set folder \
                 under [downloads] in config.toml instead.",
                false,
            );
        }
        Msg::FolderChosen(None, false) => app.downloads.choosing = false,
        Msg::DefaultFolder => app.report(core.reset_download_folder().map_err(|e| e.to_string())),
        Msg::Limit(LimitOption(limit)) => {
            app.report(core.set_download_limit(limit).map_err(|e| e.to_string()));
        }
        Msg::RemoveWatched => {
            return ui::perform(async move { core.remove_watched_downloads().await }, |r| {
                Message::Downloads(Msg::RemovedWatched(r))
            });
        }
        Msg::RemovedWatched(Ok(0)) => app.toast("No downloaded file is watched yet", true),
        Msg::RemovedWatched(Ok(1)) => app.toast("Removed 1 watched file", true),
        Msg::RemovedWatched(Ok(n)) => app.toast(format!("Removed {n} watched files"), true),
        Msg::RemovedWatched(Err(error)) => app.toast(error, false),
    }
    Task::none()
}

fn want(key: ImageKey) -> Msg {
    Msg::WantImage(key)
}

/// `S01E03 · Name` for an episode, the name alone for a movie.
fn file_label(download: &Download) -> String {
    match (download.season, download.episode) {
        (Some(season), Some(episode)) => {
            format!("S{season:02}E{episode:02} · {}", download.name)
        }
        _ => download.name.clone(),
    }
}

/// Finished files, one block per series or movie.
fn downloaded_view(app: &App) -> Element<'_, Msg> {
    let done: Vec<&Download> = app
        .downloads
        .downloads
        .iter()
        .filter(|d| d.state == DownloadState::Done)
        .collect();
    if done.is_empty() {
        return ui::muted(
            "Nothing yet. The download button on a title page keeps a movie or a season here.",
        );
    }
    let mut titles: Vec<&str> = Vec::new();
    for download in &done {
        if !titles.contains(&download.title_id.as_str()) {
            titles.push(&download.title_id);
        }
    }
    let blocks = titles.into_iter().map(|title_id| {
        let mut files: Vec<&Download> = done
            .iter()
            .copied()
            .filter(|d| d.title_id == title_id)
            .collect();
        files.sort_by_key(|d| (d.season, d.episode));
        let first = files[0];
        let bytes: u64 = files.iter().filter_map(|d| d.size).sum();
        let summary = match (first.season.is_some(), files.len()) {
            (false, _) => format_size(bytes),
            (true, 1) => format!("1 episode · {}", format_size(bytes)),
            (true, n) => format!("{n} episodes · {}", format_size(bytes)),
        };
        let head = row![
            ui::picture(
                &app.images,
                Some(ImageKey::Poster(title_id.to_owned())),
                POSTER.0,
                POSTER.1,
                want
            ),
            column![
                text(ui::ellipsize(&first.title, 60))
                    .size(theme::T_CARD)
                    .font(theme::SEMIBOLD),
                ui::muted(summary),
            ]
            .spacing(3)
            .width(Fill),
        ]
        .spacing(theme::S3)
        .width(Fill)
        .align_y(Center);
        // A movie is one file: it plays right from its head.
        let head = if first.season.is_none() {
            head.push(play_button(first))
        } else {
            head
        };
        let head = row![
            head,
            ui::secondary("Open title", Msg::OpenTitle(title_id.to_owned())),
            ui::icon_button(
                Icon::Trash,
                16.0,
                theme::TEXT_2,
                Some(Msg::RemoveTitle(title_id.to_owned())),
                if first.season.is_some() {
                    "Delete all episodes"
                } else {
                    "Delete"
                },
                theme::ghost_button,
            ),
        ]
        .spacing(theme::S3)
        .padding([theme::S3, 0.0])
        .align_y(Center);
        let mut rows: Vec<Element<'_, Msg>> = vec![head.into()];
        // A movie is its own single file; the head says everything.
        if first.season.is_some() {
            rows.extend(files.into_iter().map(file_row));
        }
        ui::divided(rows).into()
    });
    ui::divided(blocks.collect()).into()
}

fn play_button(download: &Download) -> Element<'_, Msg> {
    ui::icon_button(
        Icon::Play,
        16.0,
        theme::TEXT,
        Some(Msg::Play(download.item_id.clone())),
        "Play",
        theme::ghost_button,
    )
}

fn file_row(download: &Download) -> Element<'_, Msg> {
    row![
        text(ui::ellipsize(&file_label(download), 80))
            .size(theme::T_SMALL)
            .width(Fill),
        ui::muted(download.size.map(format_size).unwrap_or_default()),
        play_button(download),
        ui::icon_button(
            Icon::CheckCircle,
            16.0,
            theme::TEXT_2,
            Some(Msg::Verify(download.item_id.clone())),
            "Check the file",
            theme::quiet,
        ),
        ui::icon_button(
            Icon::Trash,
            16.0,
            theme::TEXT_2,
            Some(Msg::Remove(download.item_id.clone())),
            "Delete",
            theme::quiet,
        ),
    ]
    .spacing(theme::S3)
    .padding([6.0, 0.0])
    .align_y(Center)
    .into()
}

/// What a download in the queue is doing, and in which colour to say it.
fn status(download: &Download, now: i64) -> (String, iced::Color) {
    let bytes = match download.size {
        Some(size) => format!(
            "{} of {}",
            format_size(download.received),
            format_size(size)
        ),
        None => format_size(download.received),
    };
    match &download.state {
        DownloadState::Active => (format!("Downloading · {bytes}"), theme::TEXT_2),
        DownloadState::Queued => ("Waiting".to_owned(), theme::TEXT_2),
        DownloadState::Paused => (format!("Paused · {bytes}"), theme::TEXT_2),
        DownloadState::Retrying { at, error } => (
            format!(
                "Trying again in {} · {}",
                ui::countdown((at - now).max(1)),
                ui::ellipsize(error, 80)
            ),
            theme::WARN,
        ),
        DownloadState::Failed(error) => (error.clone(), theme::BAD),
        DownloadState::Done => (bytes, theme::TEXT_2),
    }
}

fn queue_row(download: &Download, now: i64) -> Element<'_, Msg> {
    let id = &download.item_id;
    let (line, color) = status(download, now);
    let title = match download.season {
        Some(_) => format!("{} · {}", download.title, file_label(download)),
        None => download.title.clone(),
    };
    let mut info = column![
        text(ui::ellipsize(&title, 90))
            .size(theme::T_BODY)
            .font(theme::MEDIUM),
    ]
    .spacing(6)
    .width(Fill);
    if matches!(
        download.state,
        DownloadState::Active | DownloadState::Paused
    ) {
        // Neutral: red and teal mean Jellyfin and AniList, a download is neither.
        info = info.push(ui::bar(
            download.fraction().unwrap_or(0.0),
            theme::TEXT,
            3.0,
        ));
    }
    info = info.push(text(line).size(theme::T_SMALL).color(color));
    let toggle = match download.state {
        DownloadState::Active | DownloadState::Queued | DownloadState::Retrying { .. } => {
            ui::icon_button(
                Icon::Pause,
                16.0,
                theme::TEXT,
                Some(Msg::Pause(id.clone())),
                "Pause",
                theme::ghost_button,
            )
        }
        DownloadState::Paused => ui::icon_button(
            Icon::Play,
            16.0,
            theme::TEXT,
            Some(Msg::Resume(id.clone())),
            "Continue",
            theme::ghost_button,
        ),
        DownloadState::Failed(_) | DownloadState::Done => ui::icon_button(
            Icon::Sync,
            16.0,
            theme::TEXT,
            Some(Msg::Resume(id.clone())),
            "Try again",
            theme::ghost_button,
        ),
    };
    row![
        info,
        toggle,
        ui::icon_button(
            Icon::Close,
            16.0,
            theme::TEXT_2,
            Some(Msg::Remove(id.clone())),
            "Cancel and delete",
            theme::ghost_button,
        ),
    ]
    .spacing(theme::S3)
    .padding([theme::S3, 0.0])
    .align_y(Center)
    .into()
}

fn queue_view(app: &App) -> Element<'_, Msg> {
    let rows: Vec<Element<'_, Msg>> = app
        .downloads
        .downloads
        .iter()
        .filter(|d| d.state != DownloadState::Done)
        .map(|d| queue_row(d, app.now))
        .collect();
    ui::divided(rows).into()
}

/// How much room there is.
fn numbers(storage: &DownloadStorage) -> Element<'_, Msg> {
    let free = storage
        .free
        .map_or_else(|| "Unknown".to_owned(), format_size);
    let limit = storage.limit.map_or_else(|| "None".to_owned(), format_size);
    row![
        ui::stat(
            Icon::Download,
            "Used by downloads",
            format_size(storage.used),
            theme::TEXT
        ),
        ui::stat(Icon::Disk, "Free on the drive", free, theme::TEXT),
        ui::stat(Icon::Folder, "Limit", limit, theme::TEXT),
    ]
    .spacing(theme::S4)
    .into()
}

fn storage(app: &App) -> Element<'_, Msg> {
    let state = &app.downloads;
    let Some(storage) = &state.storage else {
        return ui::muted("Reading the folder…");
    };
    let custom = app.config.downloads.folder.is_some();
    let mut folder_actions = row![ui::tool(
        Icon::Folder,
        if state.choosing {
            "Choosing…"
        } else {
            "Choose folder…"
        },
        (!state.choosing).then_some(Msg::ChooseFolder),
        theme::secondary,
        theme::TEXT,
    )]
    .spacing(theme::S2)
    .align_y(Center);
    if custom {
        folder_actions = folder_actions.push(ui::quiet("Use default", Msg::DefaultFolder));
    }
    let folder = row![
        text(storage.folder.display().to_string())
            .size(theme::T_SMALL)
            .font(theme::MONO)
            .color(theme::TEXT_2)
            .width(Fill),
        folder_actions,
    ]
    .spacing(theme::S3)
    .align_y(Center);

    let mut options: Vec<LimitOption> = LIMITS.into_iter().map(LimitOption).collect();
    // A limit set by hand in the config stays selectable.
    if !LIMITS.contains(&storage.limit) {
        options.push(LimitOption(storage.limit));
    }
    let mut space = column![].spacing(theme::S3);
    if let Some(limit) = storage.limit.filter(|l| *l > 0) {
        space = space.push(ui::bar(
            storage.used as f32 / limit as f32,
            theme::TEXT,
            4.0,
        ));
    }
    space = space.push(
        row![
            pick_list(options, Some(LimitOption(storage.limit)), Msg::Limit)
                .text_size(theme::T_SMALL)
                .padding([7, 12])
                .style(theme::pick)
                .menu_style(theme::pick_menu),
            ui::muted(format!(
                "Musubi always keeps {} free on the drive.",
                format_size(musubi_core::RESERVE_BYTES)
            )),
        ]
        .spacing(theme::S3)
        .align_y(Center),
    );

    column![
        ui::setting_group(
            "Folder",
            Some("New downloads go here. Files you already downloaded stay where they are."),
            folder,
        ),
        ui::setting_group(
            "Limit",
            Some("Downloads stop before they take more room than this."),
            space
        ),
        ui::action_panel(
            "Clean up",
            "Deletes the downloaded files Jellyfin has marked as watched.",
            ui::secondary("Remove watched", Msg::RemoveWatched),
        ),
    ]
    .spacing(theme::S4)
    .into()
}

/// Everything about downloads, for the settings: the queue while there is one, the files on
/// this computer, and where they go.
pub fn view(app: &App) -> Element<'_, Message> {
    let downloads = &app.downloads.downloads;
    let is_waiting = |d: &&Download| d.state != DownloadState::Done;
    let queue = downloads.iter().any(|d| is_waiting(&d)).then(|| {
        let all = if downloads.iter().any(|d| d.state.is_pending()) {
            Some((Icon::Pause, "Pause all", Msg::PauseAll))
        } else if downloads.iter().any(|d| d.state == DownloadState::Paused) {
            Some((Icon::Play, "Continue all", Msg::ResumeAll))
        } else {
            None
        };
        let all = all.map(|(glyph, label, message)| {
            ui::tool(glyph, label, Some(message), theme::secondary, theme::TEXT)
        });
        ui::panel("Queue", None, all, queue_view(app))
    });
    Element::from(
        column![]
            .push(app.downloads.storage.as_ref().map(numbers))
            .push(queue)
            .push(ui::setting_group(
                "On this computer",
                None,
                downloaded_view(app),
            ))
            .push(storage(app))
            .spacing(theme::S4),
    )
    .map(Message::Downloads)
}

/// The titles with a finished download.
pub fn titles(app: &App) -> std::collections::HashSet<&str> {
    app.downloads
        .downloads
        .iter()
        .filter(|d| d.state == DownloadState::Done)
        .map(|d| d.title_id.as_str())
        .collect()
}

/// The downloads on their way, for the overview of the settings.
pub fn running(app: &App) -> Option<Element<'_, Message>> {
    let rows: Vec<Element<'_, Msg>> = app
        .downloads
        .downloads
        .iter()
        .filter(|d| d.state != DownloadState::Done)
        .take(3)
        .map(|d| queue_row(d, app.now))
        .collect();
    (!rows.is_empty()).then(|| {
        ui::panel(
            "Downloads",
            None,
            Some(ui::view_all(Message::Settings(settings::Msg::Tab(
                settings::Tab::Downloads,
            )))),
            Element::from(ui::divided(rows)).map(Message::Downloads),
        )
    })
}

/// Where the downloads go and how full it is.
pub fn storage_card(app: &App) -> Element<'_, Message> {
    let content: Element<'_, Message> = match &app.downloads.storage {
        None => ui::muted("Reading the folder…"),
        Some(storage) => {
            let free = storage
                .free
                .map(|free| ui::muted(format!("{} free", format_size(free))));
            let share = storage.free.map(|free| {
                let used = storage.used as f64;
                ui::bar(
                    (used / (used + free as f64).max(1.0)) as f32,
                    theme::PRIMARY,
                    6.0,
                )
            });
            column![
                ui::field_name("Downloads"),
                row![
                    text(storage.folder.display().to_string())
                        .size(theme::T_LABEL)
                        .font(theme::MONO)
                        .color(theme::TEXT_2)
                        .width(Fill),
                ]
                .push(free)
                .spacing(theme::S3),
            ]
            .push(share)
            .spacing(6)
            .into()
        }
    };
    ui::panel("Storage", None, None, content)
}

/// Bytes on this computer.
pub fn used(app: &App) -> Option<u64> {
    app.downloads.storage.as_ref().map(|storage| storage.used)
}

/// How many downloads are still to come.
pub fn pending(app: &App) -> usize {
    let waiting = app.downloads.downloads.iter();
    waiting.filter(|d| d.state.is_pending()).count()
}

/// Opens the downloads from somewhere else, e.g. a title page.
pub fn show(app: &mut App) -> Task<Message> {
    app.settings.show(settings::Tab::Downloads);
    Task::done(Message::Navigate(Page::Settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn download(state: DownloadState) -> Download {
        Download {
            item_id: "e1".into(),
            title_id: "s1".into(),
            title: "Show".into(),
            season: Some(1),
            episode: Some(3),
            name: "Name".into(),
            path: PathBuf::from("/v/a.mkv"),
            size: Some(2_000_000_000),
            received: 500_000_000,
            etag: None,
            sha256: None,
            subtitles: vec![],
            state,
            attempts: 0,
            added_at: 0,
        }
    }

    #[test]
    fn episodes_read_with_their_number_and_movies_by_name() {
        assert_eq!(file_label(&download(DownloadState::Done)), "S01E03 · Name");
        let mut movie = download(DownloadState::Done);
        movie.season = None;
        movie.episode = None;
        assert_eq!(file_label(&movie), "Name");
    }

    #[test]
    fn the_queue_says_what_each_download_does() {
        let (line, _) = status(&download(DownloadState::Active), 0);
        assert_eq!(line, "Downloading · 500 MB of 2.0 GB");
        let retrying = DownloadState::Retrying {
            at: 120,
            error: "lost connection".into(),
        };
        let (line, color) = status(&download(retrying), 0);
        assert!(line.starts_with("Trying again in"), "{line}");
        assert!(line.ends_with("lost connection"), "{line}");
        assert_eq!(color, theme::WARN);
        let (line, color) = status(&download(DownloadState::Failed("Disk full".into())), 0);
        assert_eq!((line.as_str(), color), ("Disk full", theme::BAD));
    }

    #[test]
    fn the_limit_reads_as_a_size_or_no_limit() {
        assert_eq!(LimitOption(None).to_string(), "No limit");
        assert_eq!(LimitOption(Some(50_000_000_000)).to_string(), "50 GB");
    }
}
