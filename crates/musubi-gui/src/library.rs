//! Library as a grid or a list, and the detail page of a title.

use iced::widget::{
    Space, button, center, column, container, hover, pick_list, responsive, row, stack, text,
    text_input,
};
use iced::{Bottom, Center, Color, Element, Fill, Task};
use musubi_core::domain::{DownloadState, Episode, ListEntry, ListStatus, MediaKind};
use musubi_core::domain::{
    GermanTrack, ItemKind, Library, LibraryFilters, LibraryItem, LibraryQuery, LibrarySort,
    Mapping, MappingSource, is_unsure, season_mappings,
};
use musubi_core::{EpisodeRow, LibraryRow, ViewConfig, ViewMode, ViewSize};

use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{anilist, downloads, hero, mapping, motion, search, theme, topbar, ui};

/// Poster at the start of a list row for each size preset.
fn thumb_size(size: ViewSize) -> (f32, f32) {
    match size {
        ViewSize::Small => (40.0, 60.0),
        ViewSize::Medium => (60.0, 90.0),
        ViewSize::Large => (92.0, 138.0),
    }
}
pub const BACKDROP_HEIGHT: f32 = 620.0;
const POSTER: (f32, f32) = (240.0, 360.0);
const ALL_LIBRARIES: &str = "All libraries";
const ALL_GENRES: &str = "All genres";
const ALL_YEARS: &str = "All years";
const ALL_STATUSES: &str = "All statuses";
const ALL_TYPES: &str = "All types";
const FAVORITES: &str = "Favorites";
const SORTS: [&str; 4] = ["Name", "Year", "Date added", "Rating"];
const TYPES: [&str; 3] = [ALL_TYPES, "Series", "Movies"];
const STATUSES: [&str; 3] = [ALL_STATUSES, "Continuing", "Ended"];

pub struct Detail {
    pub item: LibraryItem,
    /// Die Seite, auf der die Detailansicht geöffnet wurde. Nur dort wird sie gezeigt.
    pub origin: Page,
    /// Navigations-Generation beim Öffnen. Nach jedem Klick in der Navigation ist sie veraltet,
    /// und die Detailseite bleibt unsichtbar, egal wie ihr Zustand dorthin gekommen ist.
    pub opened_at: u64,
    episodes: Vec<EpisodeRow>,
    loading: bool,
    season: Option<u32>,
    /// The list a match that is not tracked yet would be added to.
    add_status: ListStatus,
    adding: bool,
}

pub struct State {
    /// The titles on the page, as the library and the filters narrow them.
    pub rows: Vec<LibraryRow>,
    /// Every title of every library, for the pages that need them all.
    pub everything: Vec<LibraryRow>,
    /// The titles with a finished download, while only those show.
    downloaded: Option<Vec<LibraryRow>>,
    filters: LibraryFilters,
    libraries: Vec<Library>,
    search: String,
    library: String,
    genre: String,
    year: String,
    status: String,
    kind: String,
    sort: String,
    /// The sort order is turned around.
    reversed: bool,
    /// The line with the search and the filters is open.
    filters_open: bool,
    unplayed: bool,
    /// Only Jellyfin favorites show.
    favorites: bool,
    generation: u64,
    applied: u64,
    pub detail: Option<Detail>,
    /// Grid or list and the size preset, remembered in the config.
    pub view: ViewConfig,
}

impl Default for State {
    fn default() -> Self {
        Self {
            rows: vec![],
            everything: vec![],
            downloaded: None,
            filters: LibraryFilters::default(),
            libraries: vec![],
            search: String::new(),
            library: ALL_LIBRARIES.to_owned(),
            genre: ALL_GENRES.to_owned(),
            year: ALL_YEARS.to_owned(),
            status: ALL_STATUSES.to_owned(),
            kind: ALL_TYPES.to_owned(),
            // What is new comes first.
            sort: SORTS[2].to_owned(),
            reversed: false,
            filters_open: false,
            unplayed: false,
            favorites: false,
            generation: 0,
            applied: 0,
            detail: None,
            view: ViewConfig::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Filter {
    Library(String),
    Genre(String),
    Year(String),
    Status(String),
    Kind(String),
    Sort(String),
    /// Turns the order around.
    Reverse,
    Unplayed(bool),
    Favorites(bool),
}

#[derive(Debug, Clone)]
pub enum Msg {
    WantImage(ImageKey),
    Loaded(u64, Result<Vec<LibraryRow>, String>),
    /// The last known titles, for the time until the server answers.
    Cached(Result<Vec<LibraryRow>, String>),
    Libraries(Result<Vec<Library>, String>),
    SearchChanged(String),
    Search,
    Filter(Filter),
    /// Shows this library.
    Tab(String),
    /// Every title of every library.
    Everything(Result<Vec<LibraryRow>, String>),
    /// Shows only what is on this computer.
    ShowDownloaded,
    Downloaded(Result<Vec<LibraryRow>, String>),
    ToggleFilters,
    View(ViewConfig),
    Open(LibraryItem),
    CloseDetail,
    /// The list or the detail page moved.
    Scrolled(ui::Scrolled),
    Episodes(String, Result<Vec<EpisodeRow>, String>),
    Season(u32),
    Play(LibraryItem, Option<String>),
    SetPlayed(String, bool),
    /// Jellyfin's answer; on an error the marks go back to `before`.
    PlayedSaved(Before, Result<(), String>),
    /// Adds the title to the Jellyfin favorites or removes it.
    SetFavorite(String, bool),
    /// Jellyfin's answer; on an error the heart goes back to what it showed.
    Favorited(String, bool, Result<(), String>),
    /// Downloads the movie, or the season on screen.
    DownloadShown,
    DownloadEpisode(String),
    /// Continues a paused or failed download.
    RetryDownload(String),
    Queued(Result<usize, String>),
    ShowDownloads,
    EditEntry(LibraryItem),
    /// Which list "Add to AniList" puts the title on.
    AddStatus(ListStatus),
    /// Adds the AniList work with this ID to the chosen list.
    AddToList(i64),
    Added(Result<String, String>),
    Map(LibraryItem),
    ConfirmMapping(String),
}

impl State {
    pub fn libraries(&self) -> &[Library] {
        &self.libraries
    }

    #[cfg(test)]
    pub fn open_library(&self) -> &str {
        &self.library
    }

    fn open_first(&mut self) {
        let first = self.libraries.first();
        let name = first.map_or(ALL_LIBRARIES.to_owned(), |l| l.name.clone());
        self.apply(Filter::Library(name));
    }

    /// Back to the first library with nothing narrowed, for a visit from another page. The
    /// order and the view are preferences and stay.
    pub fn start_over(&mut self) {
        self.open_first();
        self.search.clear();
        self.genre = ALL_GENRES.to_owned();
        self.year = ALL_YEARS.to_owned();
        self.status = ALL_STATUSES.to_owned();
        self.kind = ALL_TYPES.to_owned();
        self.unplayed = false;
        self.favorites = false;
        self.filters_open = false;
    }

    fn apply(&mut self, filter: Filter) {
        match filter {
            Filter::Library(v) => {
                self.library = v;
                self.downloaded = None;
            }
            Filter::Favorites(v) => self.favorites = v,
            Filter::Genre(v) => self.genre = v,
            Filter::Year(v) => self.year = v,
            Filter::Status(v) => self.status = v,
            Filter::Kind(v) => self.kind = v,
            Filter::Sort(v) => {
                self.sort = v;
                self.reversed = false;
            }
            Filter::Reverse => self.reversed = !self.reversed,
            Filter::Unplayed(v) => self.unplayed = v,
        }
    }

    /// Whether a search or filter hides titles of the library.
    fn narrowed(&self) -> bool {
        let query = LibraryQuery {
            library_id: None,
            sort: LibrarySort::default(),
            reversed: false,
            ..self.query()
        };
        query != LibraryQuery::default()
    }

    /// How many choices narrow the list.
    fn active_filters(&self) -> usize {
        [
            !self.search.trim().is_empty(),
            self.genre != ALL_GENRES,
            self.year != ALL_YEARS,
            self.status != ALL_STATUSES,
            self.kind != ALL_TYPES,
            self.unplayed,
            self.favorites,
        ]
        .into_iter()
        .filter(|on| *on)
        .count()
    }

    /// Whether the usual order of the chosen sort runs upwards, and it is not turned around.
    fn ascending(&self) -> bool {
        (self.sort == SORTS[0]) != self.reversed
    }

    fn query(&self) -> LibraryQuery {
        LibraryQuery {
            library_id: self
                .libraries
                .iter()
                .find(|l| l.name == self.library)
                .map(|l| l.id.clone()),
            search: Some(self.search.trim().to_owned()).filter(|s| !s.is_empty()),
            genres: (self.genre != ALL_GENRES)
                .then(|| self.genre.clone())
                .into_iter()
                .collect(),
            years: self.year.parse().ok().into_iter().collect(),
            status: (self.status != ALL_STATUSES).then(|| self.status.clone()),
            kind: match self.kind.as_str() {
                "Series" => Some(ItemKind::Series),
                "Movies" => Some(ItemKind::Movie),
                _ => None,
            },
            unplayed_only: self.unplayed,
            favorites_only: self.favorites,
            sort: match self.sort.as_str() {
                "Year" => LibrarySort::Year,
                "Date added" => LibrarySort::DateAdded,
                "Rating" => LibrarySort::Rating,
                _ => LibrarySort::Name,
            },
            reversed: self.reversed,
            start: 0,
            limit: None,
        }
    }
}

pub fn load(app: &mut App) -> Task<Message> {
    if app.auth.jellyfin_user.is_none() {
        return Task::none();
    }
    app.library.generation += 1;
    let generation = app.library.generation;
    let (core, query) = (app.core.clone(), app.library.query());
    ui::perform(async move { core.library(&query).await }, move |r| {
        Message::Library(Msg::Loaded(generation, r))
    })
}

/// Loads every title of every library, for Mapping, the search and the offline copy.
pub fn load_everything(app: &App) -> Task<Message> {
    if app.auth.jellyfin_user.is_none() {
        return Task::none();
    }
    let core = app.core.clone();
    ui::perform(
        async move { core.library(&LibraryQuery::default()).await },
        |r| Message::Library(Msg::Everything(r)),
    )
}

/// Reads the downloaded titles again while the page shows them.
pub fn load_downloaded(app: &App) -> Task<Message> {
    if app.library.downloaded.is_none() {
        return Task::none();
    }
    let core = app.core.clone();
    ui::perform(async move { core.downloaded_titles().await }, |r| {
        Message::Library(Msg::Downloaded(r))
    })
}

pub fn load_cached(app: &App) -> Task<Message> {
    let core = app.core.clone();
    ui::perform(async move { core.cached_library().await }, |r| {
        Message::Library(Msg::Cached(r))
    })
}

pub fn load_libraries(app: &App) -> Task<Message> {
    if app.auth.jellyfin_user.is_none() {
        return Task::none();
    }
    let core = app.core.clone();
    ui::perform(async move { core.libraries().await }, |r| {
        Message::Library(Msg::Libraries(r))
    })
}

fn load_episodes(app: &App, id: String) -> Task<Message> {
    let core = app.core.clone();
    let key = id.clone();
    ui::perform(async move { core.episodes(&id).await }, move |r| {
        Message::Library(Msg::Episodes(key.clone(), r))
    })
}

/// Lädt Raster und offene Detailseite nach einer Änderung neu.
pub fn reload_view(app: &mut App) -> Task<Message> {
    let detail = app
        .library
        .detail
        .as_ref()
        .filter(|d| d.item.kind == ItemKind::Series)
        .map(|d| d.item.id.clone());
    let episodes = detail.map_or(Task::none(), |id| load_episodes(app, id));
    Task::batch([load(app), episodes])
}

pub fn open_detail(app: &mut App, item: LibraryItem) -> Task<Message> {
    let id = item.id.clone();
    let series = item.kind == ItemKind::Series;
    app.detail_opened();
    app.library.detail = Some(Detail {
        item,
        origin: app.page,
        opened_at: app.nav_generation,
        episodes: vec![],
        loading: series,
        season: None,
        add_status: ListStatus::Planning,
        adding: false,
    });
    if series {
        load_episodes(app, id)
    } else {
        Task::none()
    }
}

/// Opens the detail page with `season` selected, for callers that know which one they mean.
pub fn open_detail_at(app: &mut App, item: LibraryItem, season: Option<u32>) -> Task<Message> {
    let task = open_detail(app, item);
    if let Some(detail) = &mut app.library.detail {
        detail.season = season;
    }
    task
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::WantImage(key) => return app.want_image(key),
        Msg::Loaded(generation, _) if generation < app.library.applied => {}
        Msg::Loaded(generation, Ok(rows)) => {
            // The choices come from the titles themselves. A narrowed list lacks some, so it
            // keeps those of the whole library.
            if !app.library.narrowed() {
                app.library.filters = LibraryFilters::of(rows.iter().map(|r| &r.item));
            }
            app.library.applied = generation;
            app.library.rows = rows;
        }
        Msg::Loaded(_, Err(error)) => app.toast(error, false),
        Msg::Cached(Ok(rows)) => {
            if app.library.applied == 0 {
                app.library.rows.clone_from(&rows);
            }
            if app.library.everything.is_empty() {
                app.library.everything = rows;
            }
        }
        Msg::Cached(Err(error)) => tracing::warn!(%error, "could not read the cached library"),
        Msg::Libraries(Ok(libraries)) => {
            let state = &mut app.library;
            let known = libraries.iter().any(|l| l.name == state.library);
            state.libraries = libraries;
            if !known {
                state.open_first();
            }
            return load(app);
        }
        Msg::Libraries(Err(error)) => {
            app.toast(error, false);
            return load(app);
        }
        Msg::SearchChanged(value) => app.library.search = value,
        Msg::Search => return load(app),
        Msg::Filter(filter) => {
            app.library.apply(filter);
            return load(app);
        }
        Msg::Tab(name) => {
            app.library.apply(Filter::Library(name));
            app.view_changed();
            return load(app);
        }
        Msg::Everything(Ok(rows)) => {
            app.library.everything = rows;
            search::draw_if_empty(app);
        }
        // The page itself reports trouble with the server.
        Msg::Everything(Err(error)) => tracing::warn!(%error, "could not load all titles"),
        Msg::ShowDownloaded => {
            if app.library.downloaded.is_none() {
                app.view_changed();
                app.library.downloaded = Some(vec![]);
                return load_downloaded(app);
            }
        }
        // The switch may be off again by now.
        Msg::Downloaded(Ok(rows)) => {
            if let Some(shown) = &mut app.library.downloaded {
                *shown = rows;
            }
        }
        Msg::Downloaded(Err(error)) => app.toast(error, false),
        Msg::ToggleFilters => app.library.filters_open = !app.library.filters_open,
        Msg::View(view) => {
            app.library.view = view;
            app.remember(|config| config.ui.library = view);
        }
        Msg::Open(item) => return open_detail(app, item),
        Msg::CloseDetail => return app.close_detail(),
        Msg::Scrolled(to) => app.scrolled(to),
        Msg::Episodes(id, result) => match (&mut app.library.detail, result) {
            (Some(detail), Ok(episodes)) if detail.item.id == id => {
                detail.loading = false;
                detail.season = detail.season.or_else(|| first_open_season(&episodes));
                detail.episodes = episodes;
            }
            (Some(detail), Err(error)) if detail.item.id == id => {
                detail.loading = false;
                app.toast(error, false);
            }
            _ => {}
        },
        Msg::Season(season) => {
            if let Some(detail) = &mut app.library.detail {
                detail.season = Some(season);
            }
        }
        Msg::Play(item, episode) => {
            let core = app.core.clone();
            return ui::perform(
                async move { core.play(&item, episode.as_deref()).await },
                Message::Notify,
            );
        }
        Msg::SetPlayed(id, played) => {
            // The check shows at once; Jellyfin's answer only matters if it refuses.
            let before = Before::of(app);
            set_played_shown(app, &id, played);
            let core = app.core.clone();
            return ui::perform(
                async move { core.set_played(&id, played).await },
                move |r| Message::Library(Msg::PlayedSaved(before.clone(), r)),
            );
        }
        Msg::PlayedSaved(_, Ok(())) => {}
        Msg::PlayedSaved(before, Err(error)) => {
            before.restore(app);
            app.toast(error, false);
        }
        Msg::SetFavorite(id, favorite) => {
            // The heart flips at once; Jellyfin's answer only matters if it refuses.
            set_favorite_shown(app, &id, favorite);
            let core = app.core.clone();
            let key = id.clone();
            return ui::perform(
                async move { core.set_favorite(&key, favorite).await },
                move |r| Message::Library(Msg::Favorited(id.clone(), favorite, r)),
            );
        }
        Msg::Favorited(_, _, Ok(())) => {}
        Msg::Favorited(id, favorite, Err(error)) => {
            set_favorite_shown(app, &id, !favorite);
            app.toast(error, false);
        }
        Msg::DownloadShown => {
            let Some(detail) = &app.library.detail else {
                return Task::none();
            };
            let item = detail.item.clone();
            let core = app.core.clone();
            if item.kind == ItemKind::Movie {
                return ui::perform(async move { core.download_movie(&item).await }, |r| {
                    Message::Library(Msg::Queued(r))
                });
            }
            let episodes = shown_episodes(detail);
            return ui::perform(
                async move { core.download_episodes(&item, &episodes).await },
                |r| Message::Library(Msg::Queued(r)),
            );
        }
        Msg::DownloadEpisode(id) => {
            let Some(detail) = &app.library.detail else {
                return Task::none();
            };
            let item = detail.item.clone();
            let episodes: Vec<Episode> = detail
                .episodes
                .iter()
                .filter(|e| e.episode.id == id)
                .map(|e| e.episode.clone())
                .collect();
            let core = app.core.clone();
            return ui::perform(
                async move { core.download_episodes(&item, &episodes).await },
                |r| Message::Library(Msg::Queued(r)),
            );
        }
        Msg::RetryDownload(id) => {
            let core = app.core.clone();
            return ui::perform(
                async move { core.resume_download(&id).await },
                Message::Notify,
            );
        }
        Msg::Queued(Ok(0)) => {}
        Msg::Queued(Ok(1)) => app.toast("Downloading 1 file", true),
        Msg::Queued(Ok(n)) => app.toast(format!("Downloading {n} files"), true),
        Msg::Queued(Err(error)) => app.toast(error, false),
        Msg::ShowDownloads => return downloads::show(app),
        Msg::EditEntry(item) => {
            let season = selected_season(app, &item.id);
            anilist::open_editor_for(app, &item, season);
        }
        Msg::AddStatus(status) => {
            if let Some(detail) = &mut app.library.detail {
                detail.add_status = status;
            }
        }
        Msg::AddToList(media_id) => {
            let Some(detail) = &mut app.library.detail else {
                return Task::none();
            };
            detail.adding = true;
            let status = detail.add_status;
            let core = app.core.clone();
            return ui::perform(
                async move {
                    let title = core.add_media_to_list(media_id, status).await?;
                    Ok(format!(
                        "Added {title} to {}",
                        status.label(MediaKind::Anime)
                    ))
                },
                |r| Message::Library(Msg::Added(r)),
            );
        }
        Msg::Added(result) => {
            if let Some(detail) = &mut app.library.detail {
                detail.adding = false;
            }
            match result {
                Ok(message) => {
                    // The grid shows the entry too, so it has to learn about the new one.
                    sync_mappings(app);
                    app.toast(message, true);
                }
                Err(error) => app.toast(error, false),
            }
        }
        Msg::Map(item) => {
            let season = selected_season(app, &item.id);
            mapping::open_change_dialog(app, item, season);
        }
        Msg::ConfirmMapping(id) => {
            let season = selected_season(app, &id);
            return mapping::confirm(app, id, season);
        }
    }
    Task::none()
}

/// What the open detail page knew about watching before the user changed it.
#[derive(Debug, Clone, Default)]
pub struct Before {
    title: String,
    played: bool,
    unplayed: Option<u32>,
    /// Each episode with whether it was watched and where it stood.
    episodes: Vec<(String, bool, u64)>,
}

impl Before {
    fn of(app: &App) -> Self {
        let Some(detail) = &app.library.detail else {
            return Self::default();
        };
        let episodes = detail.episodes.iter().map(|row| {
            let episode = &row.episode;
            (episode.id.clone(), episode.played, episode.position_secs)
        });
        Self {
            title: detail.item.id.clone(),
            played: detail.item.played,
            unplayed: detail.item.unplayed_count,
            episodes: episodes.collect(),
        }
    }

    fn restore(self, app: &mut App) {
        let detail = app.library.detail.as_mut();
        let Some(detail) = detail.filter(|d| d.item.id == self.title) else {
            return;
        };
        detail.item.played = self.played;
        detail.item.unplayed_count = self.unplayed;
        for (id, played, position) in self.episodes {
            let mut rows = detail.episodes.iter_mut();
            if let Some(row) = rows.find(|row| row.episode.id == id) {
                row.episode.played = played;
                row.episode.position_secs = position;
            }
        }
    }
}

/// Shows on the open detail page that an episode or the whole title was watched or not.
fn set_played_shown(app: &mut App, id: &str, played: bool) {
    let Some(detail) = &mut app.library.detail else {
        return;
    };
    let all = detail.item.id == id;
    for row in &mut detail.episodes {
        if all || row.episode.id == id {
            row.episode.played = played;
            row.episode.position_secs = 0;
        }
    }
    // A series is watched once all its episodes are; a movie has none.
    detail.item.played = if detail.episodes.is_empty() {
        played
    } else {
        detail.episodes.iter().all(|row| row.episode.played)
    };
}

/// Shows `favorite` for this title on the open detail page and in the loaded rows.
fn set_favorite_shown(app: &mut App, id: &str, favorite: bool) {
    if let Some(detail) = app.library.detail.as_mut().filter(|d| d.item.id == id) {
        detail.item.favorite = favorite;
    }
    hero::set_favorite_shown(app, id, favorite);
    let state = &mut app.library;
    let all = state.rows.iter_mut().chain(&mut state.everything);
    for row in all.filter(|r| r.item.id == id) {
        row.item.favorite = favorite;
    }
}

/// Überträgt geänderte Zuordnungen auf die geladenen Zeilen, ohne die Bibliothek neu zu laden.
pub fn sync_mappings(app: &mut App) {
    let core = &app.core;
    let mappings = &app.mapping.mappings;
    let state = &mut app.library;
    for row in state.rows.iter_mut().chain(&mut state.everything) {
        row.mappings = mappings
            .iter()
            .filter(|m| m.jellyfin_id == row.item.id)
            .cloned()
            .collect();
        row.unsure = is_unsure(&row.mappings);
        row.entry = row
            .mappings
            .first()
            .and_then(|m| core.entry_for(m.media_id));
    }
}

/// Die auf der offenen Detailseite gewählte Staffel dieses Titels.
pub fn selected_season(app: &App, id: &str) -> Option<u32> {
    app.library
        .detail
        .as_ref()
        .filter(|d| d.item.id == id && d.item.kind == ItemKind::Series)
        .and_then(|d| d.season)
}

/// Staffeln, die die offene Detailseite dieses Titels kennt.
pub fn detail_seasons(app: &App, id: &str) -> Vec<u32> {
    app.library
        .detail
        .as_ref()
        .filter(|d| d.item.id == id)
        .map(seasons)
        .unwrap_or_default()
}

/// Staffel der ersten ungesehenen Episode, sonst die erste vorhandene.
fn first_open_season(episodes: &[EpisodeRow]) -> Option<u32> {
    episodes
        .iter()
        .find(|e| !e.episode.played && e.episode.season_number > 0)
        .or(episodes.first())
        .map(|e| e.episode.season_number)
}

fn want(key: ImageKey) -> Msg {
    Msg::WantImage(key)
}

fn choice<'a>(
    options: Vec<String>,
    selected: &'a str,
    wrap: fn(String) -> Filter,
) -> Element<'a, Msg> {
    ui::pick(options, Some(selected.to_owned()), move |v| {
        Msg::Filter(wrap(v))
    })
    .into()
}

fn with_all(label: &str, values: impl IntoIterator<Item = String>) -> Vec<String> {
    std::iter::once(label.to_owned()).chain(values).collect()
}

fn fixed(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

/// Tabs for the libraries and for what is on this computer. Many libraries only fit a pick
/// list.
fn tabs(app: &App) -> Element<'_, Msg> {
    let state = &app.library;
    let local = state.downloaded.is_some();
    let shown = |name: &str| !local && state.library == name;
    let downloaded = (
        Icon::Downloaded,
        "Downloaded".to_owned(),
        local,
        Msg::ShowDownloaded,
    );
    let tabs = if state.libraries.len() > TABS {
        let names = state.libraries.iter().map(|l| l.name.clone()).collect();
        let current = Some(state.library.clone()).filter(|name| shown(name));
        row![
            ui::pick(names, current, Msg::Tab).placeholder("Library"),
            ui::page_tabs([downloaded], None),
        ]
    } else {
        let items = state.libraries.iter().map(|library| {
            (
                library_icon(library),
                library.name.clone(),
                shown(&library.name),
                Msg::Tab(library.name.clone()),
            )
        });
        row![ui::page_tabs(
            items.chain(std::iter::once(downloaded)),
            None
        )]
    };
    // While something is on its way, a button leads to the queue.
    let waiting = Some(downloads::pending(app)).filter(|n| *n > 0).map(|n| {
        tool(Icon::Download, format!("{n} left"), Msg::ShowDownloads).style(theme::option(false))
    });
    tabs.push(waiting).spacing(theme::S2).align_y(Center).into()
}

/// Button of the toolbar.
fn tool<'a>(glyph: Icon, label: String, message: Msg) -> button::Button<'a, Msg> {
    button(
        row![
            ui::icon(glyph, 16.0, theme::TEXT_2),
            text(label).size(theme::T_BODY),
        ]
        .spacing(theme::S2)
        .align_y(Center),
    )
    .padding([6, 12])
    .on_press(message)
}

/// As many libraries still fit as tabs.
const TABS: usize = 6;

fn library_icon(library: &Library) -> Icon {
    match library.collection_type.as_deref() {
        Some("movies") => Icon::Movies,
        _ => Icon::Series,
    }
}

/// The filters, and how the list is sorted.
fn tools(app: &App) -> Element<'_, Msg> {
    let state = &app.library;
    let (glyph, order) = if state.ascending() {
        (Icon::Ascending, "Ascending")
    } else {
        (Icon::Descending, "Descending")
    };
    let filters = match state.active_filters() {
        0 => "Filters".to_owned(),
        count => format!("Filters · {count}"),
    };
    let sorting = row![
        ui::pick(fixed(&SORTS), Some(state.sort.clone()), |v| Msg::Filter(
            Filter::Sort(v)
        ))
        .text_size(theme::T_BODY)
        .padding([6, 12])
        .style(theme::pick_left),
        tool(glyph, order.to_owned(), Msg::Filter(Filter::Reverse)).style(theme::option_right),
    ];
    row![]
        .push(
            tool(Icon::Filter, filters, Msg::ToggleFilters).style(theme::option(
                state.filters_open || state.active_filters() > 0,
            )),
        )
        .push(sorting)
        .spacing(theme::S2)
        .align_y(Center)
        .into()
}

/// The search, the filters and the view.
fn filters(state: &State, shown: usize) -> Element<'_, Msg> {
    let genres = with_all(ALL_GENRES, state.filters.genres.iter().cloned());
    let years = with_all(ALL_YEARS, state.filters.years.iter().map(i32::to_string));
    let search = text_input("Search your library", &state.search)
        .on_input(Msg::SearchChanged)
        .on_submit(Msg::Search)
        .size(theme::T_SMALL)
        .padding([8, 12])
        .width(230)
        .style(theme::input);
    let count = match shown {
        1 => "1 title".to_owned(),
        n => format!("{n} titles"),
    };
    let choices = row![
        search,
        choice(genres, &state.genre, Filter::Genre),
        choice(years, &state.year, Filter::Year),
        choice(fixed(&STATUSES), &state.status, Filter::Status),
        choice(fixed(&TYPES), &state.kind, Filter::Kind),
        ui::chip(
            "Unwatched",
            state.unplayed,
            Msg::Filter(Filter::Unplayed(!state.unplayed)),
            theme::WATCH,
        ),
        ui::chip(
            FAVORITES,
            state.favorites,
            Msg::Filter(Filter::Favorites(!state.favorites)),
            theme::WATCH,
        ),
    ]
    .spacing(theme::S2)
    .align_y(Center)
    .wrap()
    .vertical_spacing(theme::S2);
    let view = row![
        ui::muted(count),
        ui::view_controls(state.view, true, Msg::View)
    ]
    .spacing(theme::S3)
    .align_y(Center);
    row![container(choices).width(Fill), view]
        .spacing(theme::S4)
        .align_y(Center)
        .into()
}

/// Round mark on a poster.
fn poster_mark<'a>(glyph: Icon, color: Color, background: Color) -> Element<'a, Msg> {
    container(center(ui::icon(glyph, 14.0, color)).width(26).height(26))
        .style(theme::solid(background, theme::PILL))
        .into()
}

/// Short form of the AniList entry, e.g. `Watching 2/28`.
fn entry_summary(entry: &ListEntry) -> String {
    format!(
        "{} {}/{}",
        entry.status.label(entry.media.kind),
        entry.progress,
        entry
            .media
            .total_units()
            .map_or("?".to_owned(), |t| t.to_string())
    )
}

/// What Jellyfin knows about watching a title: episodes left, or a check once it is done.
fn watch_mark<'a>(item: &LibraryItem) -> Element<'a, Msg> {
    match item.unplayed_count.filter(|c| *c > 0) {
        Some(count) => {
            // Three digits would grow into the picture.
            let count = if count > 99 {
                "99+".to_owned()
            } else {
                count.to_string()
            };
            container(text(count).size(theme::T_SMALL).font(theme::SEMIBOLD))
                .padding([4, 9])
                .style(theme::count)
                .into()
        }
        None if item.played => poster_mark(Icon::Check, theme::BG, theme::OK),
        None => Space::new().into(),
    }
}

/// The connection to AniList: the knot for a match, a question mark for an unsure one.
fn track_mark<'a>(row_data: &LibraryRow, background: Color) -> Element<'a, Msg> {
    if row_data.unsure {
        poster_mark(Icon::Question, theme::WARN, background)
    } else if !row_data.mappings.is_empty() {
        poster_mark(Icon::Knot, theme::TRACK, background)
    } else {
        Space::new().into()
    }
}

/// Share of a started movie or episode that has been watched.
fn watched_share(item: &LibraryItem) -> Option<f32> {
    item.runtime_secs
        .filter(|r| *r > 0 && item.position_secs > 0)
        .map(|r| item.position_secs as f32 / r as f32)
}

/// Status dot and short form of the AniList entry.
fn entry_line<'a>(entry: &ListEntry, max: usize) -> Element<'a, Msg> {
    row![
        container(Space::new())
            .width(6)
            .height(6)
            .style(theme::solid(theme::status_color(entry.status), 3.0)),
        ui::muted(ui::ellipsize(&entry_summary(entry), max)),
    ]
    .spacing(6)
    .align_y(Center)
    .into()
}

fn title_size(size: ViewSize) -> f32 {
    match size {
        ViewSize::Small => theme::T_SMALL,
        ViewSize::Medium => theme::T_BODY,
        ViewSize::Large => theme::T_CARD,
    }
}

fn poster_card<'a>(
    app: &'a App,
    row_data: &'a LibraryRow,
    size: ViewSize,
    (width, height): (f32, f32),
    local: bool,
) -> Element<'a, Msg> {
    let item = &row_data.item;
    let key = item.has_poster.then(|| ImageKey::Poster(item.id.clone()));
    let image = ui::picture(&app.images, key, width, height, want);
    let image = ui::with_progress(image, watched_share(item), (width, height), theme::WATCH);
    let title_size = title_size(size);
    // Roughly what fits on one line of the card at this font size.
    let fits = (width / (title_size * 0.56)) as usize;
    let subtitle: Element<'a, Msg> = match (&row_data.entry, item.year) {
        (Some(entry), _) => entry_line(entry, (width / 7.0) as usize),
        (None, Some(year)) => ui::muted(year.to_string()),
        (None, None) => ui::muted(""),
    };
    let open = |content| {
        button(content)
            .padding(0)
            .style(theme::bare)
            .on_press(Msg::Open(item.clone()))
    };
    // Top right the state in Jellyfin, bottom left a match that waits for the user, bottom
    // right whether it is on this computer.
    let picture =
        open(Element::from(stack![
            image,
            container(watch_mark(item))
                .width(width)
                .padding(theme::S2)
                .align_right(width),
            container(row_data.unsure.then(|| {
                poster_mark(Icon::Question, theme::WARN, theme::alpha(theme::BG, 0.82))
            }))
            .width(width)
            .height(height)
            .padding(theme::S2)
            .align_y(Bottom),
            container(local.then(|| {
                poster_mark(Icon::Downloaded, theme::TEXT, theme::alpha(theme::BG, 0.82))
            }))
            .width(width)
            .height(height)
            .padding(theme::S2)
            .align_x(iced::Right)
            .align_y(Bottom),
        ]));
    let words = column![
        text(ui::ellipsize(&item.name, fits))
            .size(title_size)
            .font(theme::MEDIUM)
            .wrapping(text::Wrapping::None),
        subtitle,
    ]
    .spacing(3);
    column![motion::lift(picture), open(words.into()).width(width)]
        .spacing(theme::S2 + 2.0)
        .into()
}

/// One title as a row: poster, name and facts, then the state on AniList and in Jellyfin.
fn list_row<'a>(app: &'a App, row_data: &'a LibraryRow, size: ViewSize) -> Element<'a, Msg> {
    let item = &row_data.item;
    let thumb = thumb_size(size);
    let key = item.has_poster.then(|| ImageKey::Poster(item.id.clone()));
    let image = ui::picture(&app.images, key, thumb.0, thumb.1, want);
    let image = ui::with_progress(image, watched_share(item), thumb, theme::WATCH);
    let title_size = match size {
        ViewSize::Small => theme::T_BODY,
        ViewSize::Medium => theme::T_CARD,
        ViewSize::Large => theme::T_TITLE,
    };
    let mut facts: Vec<String> = item.year.iter().map(i32::to_string).collect();
    facts.push(
        match item.kind {
            ItemKind::Movie => "Movie",
            _ => "Series",
        }
        .to_owned(),
    );
    if let Some(rating) = item.community_rating {
        facts.push(format!("★ {rating:.1}"));
    }
    if size != ViewSize::Small {
        facts.extend(item.genres.iter().take(3).cloned());
    }
    let mut about = column![
        text(ui::ellipsize(&item.name, 80))
            .size(title_size)
            .font(theme::MEDIUM),
        ui::muted(facts.join(" · ")),
    ]
    .spacing(4);
    if size == ViewSize::Large
        && let Some(overview) = item.overview.as_deref().filter(|o| !o.is_empty())
    {
        about = about.push(
            container(
                text(ui::ellipsize(overview, 220))
                    .size(theme::T_SMALL)
                    .line_height(1.45)
                    .color(theme::alpha(theme::TEXT, 0.72)),
            )
            .max_width(720),
        );
    }
    let tracking: Element<'a, Msg> = match &row_data.entry {
        Some(entry) => entry_line(entry, 28),
        None if row_data.mappings.is_empty() => ui::muted("Not on AniList"),
        None => ui::muted("Matched"),
    };
    button(
        row![
            image,
            container(about).width(Fill),
            row![track_mark(row_data, theme::HOVER), tracking]
                .spacing(theme::S2)
                .align_y(Center)
                .width(LIST_TRACK_WIDTH),
            container(watch_mark(item))
                .width(LIST_WATCH_WIDTH)
                .align_right(LIST_WATCH_WIDTH),
        ]
        .spacing(theme::S4)
        .align_y(Center),
    )
    .width(Fill)
    .padding([theme::S2, theme::S3])
    .style(theme::row_button)
    .on_press(Msg::Open(item.clone()))
    .into()
}

/// Column widths of the list view.
const LIST_TRACK_WIDTH: f32 = 230.0;
const LIST_WATCH_WIDTH: f32 = 44.0;

/// The rows that match the search.
fn visible(app: &App) -> Vec<&LibraryRow> {
    let needle = app.library.search.trim().to_lowercase();
    app.library
        .downloaded
        .as_ref()
        .unwrap_or(&app.library.rows)
        .iter()
        .filter(|r| needle.is_empty() || r.item.name.to_lowercase().contains(&needle))
        .collect()
}

fn grid<'a>(app: &'a App, rows: Vec<&'a LibraryRow>) -> Element<'a, Msg> {
    if rows.is_empty() {
        return if app.auth.jellyfin_user.is_none() {
            ui::empty_state(
                Icon::Library,
                "No Jellyfin server yet",
                "Log in to Jellyfin in Settings to browse your library.",
            )
        } else if app.library.downloaded.is_some() {
            ui::empty_state(
                Icon::Downloaded,
                "Nothing on this computer yet",
                "The download button on a title page keeps a movie or a season here for \
                 watching offline.",
            )
        } else {
            ui::empty_state(
                Icon::Search,
                "No titles match",
                "Change the search or clear a filter to see more of your library.",
            )
        };
    }
    let view = app.library.view;
    if view.mode == ViewMode::List {
        let lines: Vec<Element<'a, Msg>> =
            rows.iter().map(|r| list_row(app, r, view.size)).collect();
        return container(ui::divided(lines))
            .padding(theme::S2)
            .width(Fill)
            .style(theme::surface)
            .into();
    }
    cards(app, rows, view.size)
}

/// Height of the page per title.
pub fn room_per_title(app: &App, view: ViewConfig) -> f32 {
    match view.mode {
        ViewMode::Grid => {
            let line = app.size.width - 2.0 * ui::PAGE_PADDING;
            let (columns, width) = ui::fit(line, ui::cover(view.size), ui::GAP);
            (card_height((width * 1.5).floor(), view.size) + LINE_GAP) / columns as f32
        }
        ViewMode::List => thumb_size(view.size).1 + 2.0 * theme::S2 + 1.0,
    }
}

/// How many cards of the usual size share a line of the page.
pub fn per_line(app: &App) -> usize {
    let line = app.size.width - 2.0 * ui::PAGE_PADDING;
    ui::fit(line, ui::COVER, ui::GAP).0
}

/// Titles as cards that share the whole width of the page.
pub fn cards<'a>(app: &'a App, rows: Vec<&'a LibraryRow>, size: ViewSize) -> Element<'a, Msg> {
    let local = downloads::titles(app);
    // The covers grow into what is left of the line, so the grid reaches both edges.
    let line = app.size.width - 2.0 * ui::PAGE_PADDING;
    let (columns, width) = ui::fit(line, ui::cover(size), ui::GAP);
    let cover = (width, (width * 1.5).floor());
    let height = card_height(cover.1, size);
    // A large library has far more cards than fit the window, and every movement of the page
    // builds the view anew. So only the lines near the window get their cards.
    let shown = lines_shown(app.scroll_of(ui::PAGE_SCROLL), app.size.height, height);
    let settled = app.settled();
    let lines = rows.chunks(columns).enumerate().map(|(line, chunk)| {
        if !shown.contains(&line) {
            return Space::new().height(height).into();
        }
        let cards = chunk.iter().enumerate().map(|(place, r)| {
            let card = container(poster_card(
                app,
                r,
                size,
                cover,
                local.contains(r.item.id.as_str()),
            ))
            .height(height);
            // The first cards come in as a wave from the top left. Those that scroll into
            // view later are just there.
            motion::rise_unless(settled, card, line * 3 + place)
        });
        row(cards).spacing(ui::GAP).into()
    });
    column(lines).spacing(LINE_GAP).width(Fill).into()
}

/// Gap between two lines of the grid.
const LINE_GAP: f32 = theme::S5;

/// Height of a card: the cover and two lines of text. It is fixed, so the lines that are not
/// built take the same room.
fn card_height(cover: f32, size: ViewSize) -> f32 {
    const LINE: f32 = 1.3;
    (cover + theme::S2 + 2.0 + (title_size(size) + theme::T_SMALL) * LINE + 5.0).ceil()
}

/// The lines of the grid that are in the window or close to it. The toolbar above the grid
/// only makes the margin a little larger.
fn lines_shown(scrolled: f32, window: f32, height: f32) -> std::ops::Range<usize> {
    const MARGIN: usize = 2;
    let pitch = height + LINE_GAP;
    // The toolbar and the bar push the grid down, by less than one line.
    let first = (scrolled / pitch) as usize;
    let last = ((scrolled + window) / pitch) as usize;
    first.saturating_sub(MARGIN + 1)..last + MARGIN + 1
}

pub fn view(app: &App) -> Element<'_, Message> {
    let rows = visible(app);
    let state = &app.library;
    let head = row![tabs(app), ui::spacer(), tools(app)]
        .spacing(theme::S4)
        .align_y(Center);
    let filters = state
        .filters_open
        .then(|| motion::rise(filters(state, rows.len()), 0));
    // Always a column, so opening the filters leaves the grid its widget state.
    let page: Element<'_, Msg> = column![
        column![head].push(filters).spacing(theme::S3),
        grid(app, rows),
    ]
    .spacing(theme::S4)
    .padding(iced::Padding {
        top: 0.0,
        right: ui::PAGE_PADDING,
        bottom: theme::S6,
        left: ui::PAGE_PADDING,
    })
    .into();
    page.map(Message::Library)
}

/// Each German track among `tracks` once, dub before subtitles.
fn german_tags(tracks: impl IntoIterator<Item = Option<GermanTrack>>) -> Vec<GermanTrack> {
    let found: Vec<GermanTrack> = tracks.into_iter().flatten().collect();
    [GermanTrack::Dub, GermanTrack::Sub]
        .into_iter()
        .filter(|tag| found.contains(tag))
        .collect()
}

/// Whether not all of `tracks` are the same, so each episode has to say what it has.
fn mixed(tracks: impl IntoIterator<Item = Option<GermanTrack>>) -> bool {
    let mut tracks = tracks.into_iter();
    let first = tracks.next();
    tracks.any(|track| Some(track) != first)
}

fn german_label(track: GermanTrack) -> &'static str {
    match track {
        GermanTrack::Dub => "German",
        GermanTrack::Sub => "German Sub",
    }
}

fn episode_card<'a>(
    app: &'a App,
    item: &'a LibraryItem,
    row_data: &'a EpisodeRow,
    width: f32,
    show_german: bool,
) -> Element<'a, Msg> {
    let episode = &row_data.episode;
    let size = (width, (width * 9.0 / 16.0).floor());
    let key = if episode.has_image {
        ImageKey::Poster(episode.id.clone())
    } else {
        ImageKey::Backdrop(item.id.clone())
    };
    let image = ui::picture(&app.images, Some(key), size.0, size.1, want);
    let progress = episode
        .runtime_secs
        .filter(|r| *r > 0 && episode.position_secs > 0)
        .map(|r| episode.position_secs as f32 / r as f32);
    let picture = ui::with_progress(image, progress, size, theme::WATCH);
    let runtime = episode.runtime_secs.map(|runtime| {
        container(
            container(text(format!("{} min", runtime / 60)).size(theme::T_CAPTION))
                .padding([3, 8])
                .style(theme::on_picture),
        )
        .width(size.0)
        .align_x(iced::Right)
        .padding(theme::S2)
    });
    let play = Msg::Play(item.clone(), Some(episode.id.clone()));
    let thumb = hover(
        button(stack![picture].push(runtime))
            .padding(0)
            .style(theme::card_button)
            .on_press(play.clone()),
        center(
            button(
                center(ui::icon(Icon::Play, 22.0, theme::BG))
                    .width(50)
                    .height(50),
            )
            .padding(0)
            .style(theme::play_overlay)
            .on_press(play),
        )
        .width(size.0)
        .height(size.1),
    );
    let mut marks = row![].spacing(theme::S1).align_y(Center);
    if show_german && let Some(track) = episode.german {
        marks = marks.push(ui::tag(german_label(track), theme::TEXT));
    }
    if episode.played {
        marks = marks.push(ui::tag("Watched", theme::OK));
    }
    if row_data.counted_on_anilist {
        marks = marks.push(ui::tag("On AniList", theme::TRACK));
    }
    if let Some((_, number)) = row_data.anilist
        && number != episode.number
    {
        marks = marks.push(ui::muted(format!("AniList {number}")));
    }
    column![
        thumb,
        row![
            text(format!(
                "{}. {}",
                episode.number,
                ui::ellipsize(&episode.name, (width / 9.5) as usize)
            ))
            .size(theme::T_BODY)
            .font(theme::SEMIBOLD)
            .width(Fill),
            episode_download(app, &episode.id),
            ui::watched_button(
                episode.played,
                16.0,
                theme::TEXT_3,
                Msg::SetPlayed(episode.id.clone(), !episode.played),
                theme::quiet,
            ),
        ]
        .align_y(Center),
        text(ui::ellipsize(
            episode.overview.as_deref().unwrap_or(""),
            (width / 3.6) as usize
        ))
        .size(theme::T_SMALL)
        .line_height(1.45)
        .color(theme::TEXT_2),
        marks,
    ]
    .spacing(6)
    .width(width)
    .into()
}

/// The episodes side by side, as many as fit.
fn episode_grid<'a>(
    app: &'a App,
    item: &'a LibraryItem,
    rows: Vec<&'a EpisodeRow>,
    show_german: bool,
) -> Element<'a, Msg> {
    responsive(move |size| {
        let (columns, width) = ui::fit(size.width, ui::WIDE, ui::GAP);
        let lines = rows.chunks(columns).map(|chunk| {
            row(chunk
                .iter()
                .map(|e| episode_card(app, item, e, width, show_german)))
            .spacing(ui::GAP)
            .into()
        });
        column(lines).spacing(theme::S5).into()
    })
    .height(iced::Shrink)
    .into()
}

fn seasons(detail: &Detail) -> Vec<u32> {
    let mut numbers: Vec<u32> = detail
        .episodes
        .iter()
        .map(|e| e.episode.season_number)
        .collect();
    numbers.sort_by_key(|n| (*n == 0, *n));
    numbers.dedup();
    numbers
}

fn season_tabs(detail: &Detail) -> Element<'_, Msg> {
    ui::tabs(seasons(detail).into_iter().map(|number| {
        let label = if number == 0 {
            "Specials".to_owned()
        } else {
            format!("Season {number}")
        };
        (label, detail.season == Some(number), Msg::Season(number))
    }))
}

/// Adds a line for every AniList entry after the first one: a season can be split over
/// several entries, and the strip would otherwise hide all but the first.
fn further_entries<'a>(
    app: &App,
    mut lines: iced::widget::Column<'a, Msg>,
    mappings: &[&Mapping],
) -> iced::widget::Column<'a, Msg> {
    let mut seen = vec![mappings.first().map(|m| m.media_id)];
    for mapping in mappings.iter().skip(1) {
        if seen.contains(&Some(mapping.media_id)) {
            continue;
        }
        seen.push(Some(mapping.media_id));
        let progress = match app.core.entry_for(mapping.media_id) {
            Some(entry) => format!(
                "{} of {}",
                entry.progress,
                entry
                    .media
                    .total_units()
                    .map_or("?".to_owned(), |t| t.to_string())
            ),
            None => "not on your AniList yet".to_owned(),
        };
        lines = lines.push(ui::muted(format!(
            "{} · {progress}",
            mapping::range_label(mapping)
        )));
    }
    lines
}

/// Strip with the state on AniList and the actions for it.
fn anilist_summary<'a>(app: &'a App, item: &'a LibraryItem) -> Element<'a, Msg> {
    let row_data = app.library.rows.iter().find(|r| r.item.id == item.id);
    let season = selected_season(app, &item.id);
    // Every season has its own AniList entries; the strip shows those of the selected season.
    let season_maps: Vec<&Mapping> = row_data
        .map(|r| match season {
            Some(season) => season_mappings(&r.mappings, season),
            None => r.mappings.iter().collect(),
        })
        .unwrap_or_default();
    let mapping = season_maps.first().copied();
    let unsure = season_maps.iter().any(|m| m.source == MappingSource::Guess);
    let entry = mapping.and_then(|m| app.core.entry_for(m.media_id));
    let cord = if unsure { theme::WARN } else { theme::TRACK };
    let mut summary = row![ui::icon(
        if unsure { Icon::Question } else { Icon::Knot },
        18.0,
        if mapping.is_some() {
            cord
        } else {
            theme::TEXT_3
        },
    )]
    .spacing(theme::S3)
    .align_y(Center);
    match (mapping, &entry) {
        (Some(mapping), Some(entry)) => {
            let mut facts = row![
                ui::tag(
                    entry.status.label(entry.media.kind),
                    theme::status_color(entry.status)
                ),
                ui::muted(format!(
                    "{} of {}",
                    entry.progress,
                    entry
                        .media
                        .total_units()
                        .map_or("?".to_owned(), |t| t.to_string())
                )),
            ]
            .spacing(theme::S2)
            .align_y(Center);
            // A season in the middle of a long entry says which of its episodes it holds.
            if let Some(range) = mapping::anilist_range(mapping) {
                facts = facts.push(ui::muted(format!("This season: {range}")));
            }
            if entry.score_raw > 0
                && let Some(viewer) = app.core.viewer()
            {
                facts = facts.push(ui::muted(format!(
                    "Score {}",
                    viewer.score_format.display(entry.score_raw)
                )));
            }
            summary = summary.push(further_entries(
                app,
                column![
                    text(ui::ellipsize(&mapping.title, 48))
                        .size(theme::T_BODY)
                        .font(theme::MEDIUM),
                    facts,
                ]
                .spacing(3),
                &season_maps,
            ));
        }
        (Some(mapping), None) => {
            summary = summary.push(further_entries(
                app,
                column![
                    text(ui::ellipsize(&mapping.title, 48))
                        .size(theme::T_BODY)
                        .font(theme::MEDIUM),
                    ui::muted("Not on your AniList yet"),
                ]
                .spacing(3),
                &season_maps,
            ));
        }
        (None, _) => {
            let partly = season.is_some() && row_data.is_some_and(|r| !r.mappings.is_empty());
            summary = summary.push(ui::muted(if partly {
                "This season has no AniList match"
            } else {
                "No AniList match"
            }));
        }
    }
    let mut actions = row![].spacing(theme::S2).align_y(Center);
    if unsure {
        actions = actions
            .push(ui::tag("Unsure, not synced", theme::WARN))
            .push(ui::primary("Confirm", Msg::ConfirmMapping(item.id.clone())));
    }
    if entry.is_some() {
        actions = actions.push(ui::secondary("Edit entry", Msg::EditEntry(item.clone())));
    } else if let (Some(mapping), Some(detail), true) =
        (mapping, &app.library.detail, app.auth.anilist_logged_in)
    {
        // Matched but not tracked yet: pick a list and add it right here.
        let options: Vec<anilist::StatusOption> = anilist::status_options(MediaKind::Anime);
        let selected = anilist::StatusOption(detail.add_status, MediaKind::Anime);
        actions = actions
            .push(
                pick_list(options, Some(selected), |option| Msg::AddStatus(option.0))
                    .text_size(theme::T_SMALL)
                    .padding([7, 12])
                    .style(theme::pick)
                    .menu_style(theme::pick_menu),
            )
            .push(ui::tool(
                Icon::Plus,
                if detail.adding {
                    "Adding…"
                } else {
                    "Add to AniList"
                },
                (!detail.adding).then_some(Msg::AddToList(mapping.media_id)),
                theme::primary,
                theme::BG,
            ));
    }
    actions = actions.push(ui::secondary(
        if mapping.is_some() {
            "Change match…"
        } else {
            "Choose match…"
        },
        Msg::Map(item.clone()),
    ));
    container(
        row![summary, ui::spacer(), actions]
            .spacing(theme::S4)
            .align_y(Center),
    )
    .padding([theme::S3, theme::S4])
    .max_width(960)
    .style(theme::strip(cord))
    .into()
}

/// Episodes of the season on screen.
fn shown_episodes(detail: &Detail) -> Vec<Episode> {
    detail
        .episodes
        .iter()
        .filter(|e| Some(e.episode.season_number) == detail.season)
        .map(|e| e.episode.clone())
        .collect()
}

/// Downloads the movie or the season on screen. Once every file is here it shows so and
/// leads to the Downloads page; while some are on their way it leads there too.
fn download_button<'a>(app: &'a App, detail: &'a Detail) -> Element<'a, Msg> {
    let movie = detail.item.kind == ItemKind::Movie;
    let ids: Vec<String> = if movie {
        vec![detail.item.id.clone()]
    } else {
        shown_episodes(detail).into_iter().map(|e| e.id).collect()
    };
    let states: Vec<Option<&DownloadState>> = ids
        .iter()
        .map(|id| downloads::find(app, id).map(|d| &d.state))
        .collect();
    let all_done = !states.is_empty()
        && states
            .iter()
            .all(|s| matches!(s, Some(DownloadState::Done)));
    let on_its_way = states.iter().all(|s| {
        matches!(
            s,
            Some(
                DownloadState::Done
                    | DownloadState::Queued
                    | DownloadState::Active
                    | DownloadState::Retrying { .. }
            )
        )
    });
    let (glyph, message, tip) = if all_done {
        (
            Icon::Downloaded,
            Some(Msg::ShowDownloads),
            if movie {
                "Downloaded · show in Downloads"
            } else {
                "Season downloaded · show in Downloads"
            },
        )
    } else if !states.is_empty() && on_its_way {
        (
            Icon::Download,
            Some(Msg::ShowDownloads),
            "Downloading · show progress",
        )
    } else {
        (
            Icon::Download,
            (!states.is_empty()).then_some(Msg::DownloadShown),
            if movie {
                "Download for offline"
            } else {
                "Download this season for offline"
            },
        )
    };
    ui::icon_button(glyph, 20.0, theme::TEXT, message, tip, theme::over_picture)
}

/// The download state of one episode, as a small button in its row.
fn episode_download<'a>(app: &'a App, episode_id: &str) -> Element<'a, Msg> {
    let quiet = |glyph, color, message, tip| {
        ui::icon_button(glyph, 16.0, color, Some(message), tip, theme::quiet)
    };
    let Some(download) = downloads::find(app, episode_id) else {
        return quiet(
            Icon::Download,
            theme::TEXT_2,
            Msg::DownloadEpisode(episode_id.to_owned()),
            "Download for offline",
        );
    };
    let id = download.item_id.clone();
    match &download.state {
        DownloadState::Done => quiet(
            Icon::Downloaded,
            theme::TEXT,
            Msg::ShowDownloads,
            "Downloaded",
        ),
        DownloadState::Active => {
            let percent = download.fraction().map_or(0.0, |f| f * 100.0);
            ui::with_tip(
                container(
                    text(format!("{percent:.0} %"))
                        .size(theme::T_LABEL)
                        .font(theme::MONO)
                        .color(theme::TEXT_2),
                )
                .center_x(29)
                .center_y(29),
                "Downloading",
            )
        }
        DownloadState::Queued | DownloadState::Retrying { .. } => quiet(
            Icon::Clock,
            theme::TEXT_2,
            Msg::ShowDownloads,
            "Waiting to download",
        ),
        DownloadState::Paused => quiet(
            Icon::Pause,
            theme::TEXT_2,
            Msg::RetryDownload(id),
            "Download paused · continue",
        ),
        DownloadState::Failed(error) => quiet(
            Icon::Download,
            theme::BAD,
            Msg::RetryDownload(id),
            error.as_str(),
        ),
    }
}

/// The heart of the title page: outlined, or filled in Jellyfin red for a favorite.
fn favorite_button(item: &LibraryItem) -> Element<'_, Msg> {
    let (glyph, tint, tip) = if item.favorite {
        (Icon::HeartFilled, theme::WATCH, "Remove from favorites")
    } else {
        (Icon::Heart, theme::TEXT, "Add to favorites")
    };
    ui::icon_button(
        glyph,
        20.0,
        tint,
        Some(Msg::SetFavorite(item.id.clone(), !item.favorite)),
        tip,
        theme::over_picture,
    )
}

pub fn detail_view(app: &App) -> Element<'_, Message> {
    let Some(detail) = &app.library.detail else {
        return Space::new().into();
    };
    let item = &detail.item;
    let backdrop_key = item
        .has_backdrop
        .then(|| ImageKey::Backdrop(item.id.clone()));
    let backdrop = ui::picture(&app.images, backdrop_key, Fill, BACKDROP_HEIGHT, want);
    let poster_key = item.has_poster.then(|| ImageKey::Poster(item.id.clone()));
    let german = german_tags(
        std::iter::once(item.german).chain(detail.episodes.iter().map(|e| e.episode.german)),
    );
    let facts: Vec<String> = [
        item.year.map(|y| y.to_string()),
        item.status.clone(),
        item.runtime_secs
            .filter(|_| item.kind == ItemKind::Movie)
            .map(|r| format!("{} min", r / 60)),
        item.community_rating.map(|r| format!("★ {r:.1}")),
    ]
    .into_iter()
    .flatten()
    .chain(item.genres.iter().take(3).cloned())
    .chain(
        german
            .into_iter()
            .map(|track| german_label(track).to_owned()),
    )
    .collect();
    let next_episode = detail
        .episodes
        .iter()
        .find(|e| !e.episode.played)
        .map(|e| e.episode.id.clone());
    let play_label = if item.kind == ItemKind::Movie || next_episode.is_some() {
        if item.position_secs > 0 {
            "Resume"
        } else {
            "Play"
        }
    } else {
        "Play again"
    };
    let overview = item.overview.as_deref().unwrap_or("");
    let header = row![
        ui::picture(&app.images, poster_key, POSTER.0, POSTER.1, want),
        column![
            ui::title_art(
                &app.images,
                &item.id,
                &item.name,
                iced::Size::new(440.0, 150.0),
                1.0,
                want,
            ),
            ui::facts(facts),
            row![
                ui::icon_label(
                    Icon::Play,
                    play_label,
                    Msg::Play(item.clone(), next_episode),
                    theme::primary,
                    theme::BG,
                ),
                ui::watched_button(
                    item.played,
                    20.0,
                    theme::TEXT,
                    Msg::SetPlayed(item.id.clone(), !item.played),
                    theme::over_picture,
                ),
                favorite_button(item),
                download_button(app, detail),
            ]
            .spacing(theme::S3)
            .align_y(Center),
            container(
                text(ui::ellipsize(overview, 420))
                    .size(theme::T_BODY)
                    .line_height(1.55)
                    .color(theme::alpha(theme::TEXT, 0.86))
            )
            .max_width(720),
            anilist_summary(app, item),
        ]
        .spacing(theme::S4)
        .width(Fill),
    ]
    .spacing(theme::S6)
    .align_y(Bottom);
    let layer = |style: fn(&iced::Theme) -> container::Style| {
        container(Space::new())
            .width(Fill)
            .height(BACKDROP_HEIGHT)
            .style(style)
    };
    let hero = stack![
        backdrop,
        layer(theme::hero_side),
        layer(theme::hero_fade),
        column![
            // Below the bar, which floats over the picture.
            container(ui::icon_button(
                Icon::ArrowBack,
                20.0,
                theme::TEXT,
                Some(Msg::CloseDetail),
                "Back (Esc)",
                theme::ghost_button,
            ))
            .padding(iced::Padding {
                top: topbar::HEIGHT,
                right: ui::PAGE_PADDING,
                bottom: 0.0,
                left: ui::PAGE_PADDING,
            }),
            container(header)
                .height(Fill)
                .align_y(Bottom)
                .padding([0.0, ui::PAGE_PADDING]),
        ]
        .height(BACKDROP_HEIGHT),
    ]
    .height(BACKDROP_HEIGHT);
    let mut body = column![hero].spacing(theme::S5);
    if item.kind == ItemKind::Series {
        let episodes: Vec<&EpisodeRow> = detail
            .episodes
            .iter()
            .filter(|e| Some(e.episode.season_number) == detail.season)
            .collect();
        let list: Element<'_, Msg> = if detail.loading && detail.episodes.is_empty() {
            container(ui::muted("Loading episodes…"))
                .padding([theme::S4, 0.0])
                .into()
        } else {
            let show_german = mixed(detail.episodes.iter().map(|e| e.episode.german));
            episode_grid(app, item, episodes, show_german)
        };
        body = body.push(
            container(column![season_tabs(detail), list].spacing(theme::S4))
                .padding([0.0, ui::PAGE_PADDING]),
        );
    }
    let page: Element<'_, Msg> = ui::remembered_scroll(
        ui::DETAIL_SCROLL,
        body.padding(iced::padding::bottom(theme::S6)),
        Msg::Scrolled,
    );
    page.map(Message::Library)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_collects_its_german_tracks_once_dub_first() {
        use GermanTrack::{Dub, Sub};
        assert_eq!(
            german_tags([Some(Sub), None, Some(Dub), Some(Sub)]),
            vec![Dub, Sub]
        );
        assert_eq!(german_tags([None, None]), Vec::<GermanTrack>::new());
    }

    #[test]
    fn episodes_are_marked_only_when_they_differ() {
        use GermanTrack::{Dub, Sub};
        assert!(!mixed([Some(Dub), Some(Dub)]));
        assert!(!mixed([None, None]));
        assert!(!mixed([]));
        assert!(mixed([Some(Dub), Some(Sub)]));
        assert!(mixed([Some(Sub), None]));
    }

    #[test]
    fn query_reflects_filters_and_ignores_all() {
        let mut state = State::default();
        let everything = LibraryQuery {
            sort: LibrarySort::DateAdded,
            ..LibraryQuery::default()
        };
        assert_eq!(state.query(), everything);
        state.genre = "Fantasy".into();
        state.year = "2023".into();
        state.kind = "Movies".into();
        state.sort = "Date added".into();
        let query = state.query();
        assert_eq!(query.genres, vec!["Fantasy".to_owned()]);
        assert_eq!(query.years, vec![2023]);
        assert_eq!(query.kind, Some(ItemKind::Movie));
        assert_eq!(query.sort, LibrarySort::DateAdded);
    }

    #[tokio::test]
    async fn the_filters_offer_what_the_library_has() {
        let dir = tempfile::tempdir().unwrap();
        let core = musubi_core::Core::open(
            musubi_core::Paths::under(dir.path()).unwrap(),
            musubi_core::CoreOptions::default(),
        )
        .await
        .unwrap();
        let mut app = App::boot(core, None, false).0;
        let row = |year, genres: &[&str]| LibraryRow {
            item: LibraryItem {
                id: "s1".into(),
                kind: ItemKind::Series,
                name: "Show".into(),
                overview: None,
                year,
                status: None,
                genres: genres.iter().map(|g| (*g).to_owned()).collect(),
                community_rating: None,
                runtime_secs: None,
                provider_ids: Default::default(),
                has_poster: false,
                has_backdrop: false,
                played: false,
                unplayed_count: None,
                position_secs: 0,
                favorite: false,
                german: None,
            },
            mappings: vec![],
            entry: None,
            unsure: false,
        };
        let all = vec![
            row(Some(2016), &["Fantasy", "Action"]),
            row(Some(2023), &["Fantasy"]),
            row(None, &[]),
        ];
        let _ = update(&mut app, Msg::Loaded(1, Ok(all.clone())));
        assert_eq!(app.library.filters.genres, ["Action", "Fantasy"]);
        assert_eq!(app.library.filters.years, [2023, 2016]);

        // A narrowed list must not take the other choices away.
        app.library.genre = "Action".into();
        let _ = update(&mut app, Msg::Loaded(2, Ok(all[..1].to_vec())));
        assert_eq!(app.library.filters.years, [2023, 2016]);
    }

    #[test]
    fn only_lines_near_the_window_are_built() {
        let height = card_height(306.0, ViewSize::Medium);
        let top = lines_shown(0.0, 800.0, height);
        assert_eq!(top.start, 0);
        assert!((4..8).contains(&top.end), "{top:?}");
        let middle = lines_shown(20_000.0, 800.0, height);
        assert!(middle.start > 40 && middle.len() < 10, "{middle:?}");
        let pitch = height + LINE_GAP;
        assert!(middle.start as f32 * pitch < 20_000.0);
        assert!(middle.end as f32 * pitch > 20_800.0);
    }

    #[test]
    fn a_new_sort_starts_in_its_usual_order() {
        let mut state = State::default();
        assert_eq!(state.query().sort, LibrarySort::DateAdded);
        assert!(!state.ascending(), "newest first");
        assert!(!state.narrowed(), "the order hides nothing");
        state.apply(Filter::Reverse);
        assert!(state.ascending() && state.query().reversed);
        assert!(!state.narrowed());

        state.apply(Filter::Sort("Name".into()));
        assert!(state.ascending() && !state.query().reversed, "A to Z");
        state.apply(Filter::Reverse);
        assert!(!state.ascending());
        assert_eq!(state.active_filters(), 0);
        state.apply(Filter::Unplayed(true));
        assert_eq!(state.active_filters(), 1);
    }

    #[test]
    fn favorites_narrow_the_library_that_is_open() {
        let mut state = State {
            libraries: vec![Library {
                id: "l1".into(),
                name: "Anime".into(),
                collection_type: None,
            }],
            ..State::default()
        };
        state.apply(Filter::Library("Anime".into()));
        state.apply(Filter::Favorites(true));
        let query = state.query();
        assert!(query.favorites_only && state.narrowed());
        assert_eq!(query.library_id.as_deref(), Some("l1"));

        state.downloaded = Some(vec![]);
        state.apply(Filter::Library("Anime".into()));
        assert!(state.downloaded.is_none(), "a library tab shows all again");
    }
}
