//! Library as a grid or a list, and the detail page of a title.

use iced::widget::{
    Space, button, center, column, container, hover, pick_list, responsive, row, stack, text,
    text_input,
};
use iced::{Bottom, Center, Color, Element, Fill, Task};
use musubi_core::domain::{DownloadState, Episode, ListEntry, ListStatus, MediaKind};
use musubi_core::domain::{
    ItemKind, Library, LibraryFilters, LibraryItem, LibraryQuery, LibrarySort, Mapping,
    MappingSource, is_unsure, season_mappings,
};
use musubi_core::{EpisodeRow, LibraryRow, ViewConfig, ViewMode, ViewSize};

use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{anilist, downloads, mapping, theme, topbar, ui};

/// Inset of the cards, so the hover surface shows around the poster.
const CARD_PADDING: f32 = 6.0;

/// Poster of a grid card for each size preset.
fn card_size(size: ViewSize) -> (f32, f32) {
    match size {
        ViewSize::Small => (132.0, 198.0),
        ViewSize::Medium => (172.0, 258.0),
        ViewSize::Large => (224.0, 336.0),
    }
}

/// Poster at the start of a list row for each size preset.
fn thumb_size(size: ViewSize) -> (f32, f32) {
    match size {
        ViewSize::Small => (40.0, 60.0),
        ViewSize::Medium => (60.0, 90.0),
        ViewSize::Large => (92.0, 138.0),
    }
}
const GAP: f32 = theme::S2;
const BACKDROP_HEIGHT: f32 = 620.0;
const POSTER: (f32, f32) = (240.0, 360.0);
/// Narrowest picture of an episode; the columns share what is left.
const EPISODE_MIN: f32 = 270.0;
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
    pub rows: Vec<LibraryRow>,
    filters: LibraryFilters,
    libraries: Vec<Library>,
    search: String,
    library: String,
    genre: String,
    year: String,
    status: String,
    kind: String,
    sort: String,
    unplayed: bool,
    /// The Favorites tab is open: Jellyfin favorites from every library.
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
            filters: LibraryFilters::default(),
            libraries: vec![],
            search: String::new(),
            library: ALL_LIBRARIES.to_owned(),
            genre: ALL_GENRES.to_owned(),
            year: ALL_YEARS.to_owned(),
            status: ALL_STATUSES.to_owned(),
            kind: ALL_TYPES.to_owned(),
            sort: SORTS[0].to_owned(),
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
    Unplayed(bool),
    /// Opens the Favorites tab; picking a library closes it again.
    Favorites,
}

#[derive(Debug, Clone)]
pub enum Msg {
    WantImage(ImageKey),
    Loaded(u64, Result<Vec<LibraryRow>, String>),
    Libraries(Result<Vec<Library>, String>),
    SearchChanged(String),
    Search,
    Filter(Filter),
    View(ViewConfig),
    Open(LibraryItem),
    CloseDetail,
    /// The list or the detail page moved.
    Scrolled(ui::Scrolled),
    Episodes(String, Result<Vec<EpisodeRow>, String>),
    Season(u32),
    Play(LibraryItem, Option<String>),
    SetPlayed(String, bool),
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
    fn apply(&mut self, filter: Filter) {
        match filter {
            Filter::Library(v) => {
                self.library = v;
                self.favorites = false;
            }
            Filter::Favorites => {
                self.library = ALL_LIBRARIES.to_owned();
                self.favorites = true;
            }
            Filter::Genre(v) => self.genre = v,
            Filter::Year(v) => self.year = v,
            Filter::Status(v) => self.status = v,
            Filter::Kind(v) => self.kind = v,
            Filter::Sort(v) => self.sort = v,
            Filter::Unplayed(v) => self.unplayed = v,
        }
    }

    /// Whether a search or filter hides titles, beyond the library or Favorites tab.
    fn narrowed(&self) -> bool {
        let query = LibraryQuery {
            library_id: None,
            favorites_only: false,
            sort: LibrarySort::default(),
            ..self.query()
        };
        query != LibraryQuery::default()
    }

    /// Whether the list has every title of every library.
    fn shows_everything(&self) -> bool {
        !self.narrowed() && !self.favorites && self.library == ALL_LIBRARIES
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

pub fn load_cached(app: &App) -> Task<Message> {
    let core = app.core.clone();
    ui::perform(async move { core.cached_library().await }, |r| {
        Message::Library(Msg::Loaded(0, r))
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
            if app.library.shows_everything() {
                app.library.filters = LibraryFilters::of(rows.iter().map(|r| &r.item));
            }
            app.library.applied = generation;
            app.library.rows = rows;
        }
        Msg::Loaded(_, Err(error)) => app.toast(error, false),
        Msg::Libraries(Ok(libraries)) => app.library.libraries = libraries,
        Msg::Libraries(Err(error)) => app.toast(error, false),
        Msg::SearchChanged(value) => app.library.search = value,
        Msg::Search => return load(app),
        Msg::Filter(filter) => {
            app.library.apply(filter);
            return load(app);
        }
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
            let core = app.core.clone();
            return ui::perform(
                async move { core.set_played(&id, played).await },
                Message::Notify,
            );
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
        Msg::ShowDownloads => return downloads::show(),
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

/// Shows `favorite` for this title on the open detail page and in the loaded rows.
fn set_favorite_shown(app: &mut App, id: &str, favorite: bool) {
    if let Some(detail) = app.library.detail.as_mut().filter(|d| d.item.id == id) {
        detail.item.favorite = favorite;
    }
    for row in app.library.rows.iter_mut().filter(|r| r.item.id == id) {
        row.item.favorite = favorite;
    }
}

/// Überträgt geänderte Zuordnungen auf die geladenen Zeilen, ohne die Bibliothek neu zu laden.
pub fn sync_mappings(app: &mut App) {
    let core = &app.core;
    let mappings = &app.mapping.mappings;
    for row in &mut app.library.rows {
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

/// Head of the library: title, search, libraries as tabs, filters and the view switch.
fn toolbar(state: &State, shown: usize) -> Element<'_, Msg> {
    let libraries = with_all(
        ALL_LIBRARIES,
        state.libraries.iter().map(|l| l.name.clone()),
    );
    let genres = with_all(ALL_GENRES, state.filters.genres.iter().cloned());
    let years = with_all(ALL_YEARS, state.filters.years.iter().map(i32::to_string));
    let search = text_input("Search your library", &state.search)
        .on_input(Msg::SearchChanged)
        .on_submit(Msg::Search)
        .size(theme::T_BODY)
        .padding([8, 12])
        .width(300)
        .style(theme::input);
    let count = match shown {
        1 => "1 title".to_owned(),
        n => format!("{n} titles"),
    };
    let favorites = (
        FAVORITES.to_owned(),
        state.favorites,
        Msg::Filter(Filter::Favorites),
    );
    // A few libraries show as tabs, many only fit a pick list. Favorites stays a tab after
    // them either way.
    let library: Element<'_, Msg> = if libraries.len() <= 6 {
        let tabs = libraries.into_iter().map(|name| {
            let active = name == state.library && !state.favorites;
            (name.clone(), active, Msg::Filter(Filter::Library(name)))
        });
        ui::tabs(tabs.chain([favorites]), theme::WATCH)
    } else {
        row![
            choice(libraries, &state.library, Filter::Library),
            ui::tabs([favorites], theme::WATCH),
        ]
        .spacing(theme::S5)
        .align_y(Center)
        .into()
    };
    let head = row![library, ui::spacer(), ui::muted(count), search]
        .spacing(theme::S4)
        .align_y(Center);
    let filters = row![
        row![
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
        ]
        .spacing(theme::S2)
        .align_y(Center)
        .wrap()
        .vertical_spacing(theme::S2),
        ui::spacer(),
        row![
            ui::muted("Sort by"),
            choice(fixed(&SORTS), &state.sort, Filter::Sort),
            ui::view_controls(state.view, true, Msg::View),
        ]
        .spacing(theme::S2)
        .align_y(Center),
    ]
    .spacing(theme::S3)
    .align_y(Center);
    column![head, filters].spacing(theme::S3).into()
}

/// Round mark on a poster.
fn poster_mark<'a>(glyph: Icon, color: Color, background: Color) -> Element<'a, Msg> {
    container(center(ui::icon(glyph, 12.0, color)).width(22).height(22))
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
        Some(count) => ui::badge_row(count.to_string(), theme::WATCH),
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

fn poster_card<'a>(
    app: &'a App,
    row_data: &'a LibraryRow,
    size: ViewSize,
    (width, height): (f32, f32),
) -> Element<'a, Msg> {
    let item = &row_data.item;
    let key = item.has_poster.then(|| ImageKey::Poster(item.id.clone()));
    let image = ui::picture(&app.images, key, width, height, want);
    let image = ui::with_progress(image, watched_share(item), (width, height), theme::WATCH);
    let title_size = match size {
        ViewSize::Small => theme::T_SMALL,
        ViewSize::Medium => theme::T_BODY,
        ViewSize::Large => theme::T_CARD,
    };
    // Roughly what fits on one line of the card at this font size.
    let fits = (width / (title_size * 0.5)) as usize;
    let subtitle: Element<'a, Msg> = match (&row_data.entry, item.year) {
        (Some(entry), _) => entry_line(entry, (width / 7.0) as usize),
        (None, Some(year)) => ui::muted(year.to_string()),
        (None, None) => ui::muted(""),
    };
    button(
        column![
            // Top right the state in Jellyfin, bottom left the connection to AniList.
            stack![
                image,
                container(watch_mark(item))
                    .width(width)
                    .padding(6)
                    .align_right(width),
                container(track_mark(row_data, theme::alpha(theme::BG, 0.82)))
                    .width(width)
                    .height(height)
                    .padding(6)
                    .align_y(Bottom),
            ],
            column![
                text(ui::ellipsize(&item.name, fits))
                    .size(title_size)
                    .font(theme::MEDIUM),
                subtitle,
            ]
            .spacing(2),
        ]
        .spacing(theme::S2),
    )
    .padding(CARD_PADDING)
    .style(theme::card_button)
    .on_press(Msg::Open(item.clone()))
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
        .rows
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
        } else if app.library.favorites && !app.library.narrowed() {
            ui::empty_state(
                Icon::Heart,
                "No favorites yet",
                "Use the heart on a title page to add a series or movie here.",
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
        return ui::remembered_scroll(
            ui::PAGE_SCROLL,
            container(
                container(ui::divided(lines))
                    .padding(theme::S1)
                    .width(Fill)
                    .style(theme::surface),
            )
            // The grid moves out by the card inset; the list lines up with the toolbar.
            .padding(iced::Padding {
                top: 0.0,
                right: CARD_PADDING,
                bottom: theme::S6,
                left: CARD_PADDING,
            }),
            Msg::Scrolled,
        );
    }
    responsive(move |size| {
        let card = card_size(view.size).0 + 2.0 * CARD_PADDING;
        let columns = (((size.width + GAP) / (card + GAP)).floor() as usize).max(1);
        // The covers grow into what is left of the line, so the grid reaches both edges.
        let line = size.width - GAP * (columns - 1) as f32;
        let width = (line / columns as f32 - 2.0 * CARD_PADDING).floor();
        let cover = (width, (width * 1.5).floor());
        let lines = rows.chunks(columns).map(|chunk| {
            row(chunk.iter().map(|r| poster_card(app, r, view.size, cover)))
                .spacing(GAP)
                .into()
        });
        ui::remembered_scroll(
            ui::PAGE_SCROLL,
            column(lines)
                .spacing(theme::S3)
                .width(Fill)
                .padding(iced::padding::bottom(theme::S6)),
            Msg::Scrolled,
        )
    })
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let rows = visible(app);
    let page: Element<'_, Msg> = column![
        container(toolbar(&app.library, rows.len())).padding(iced::Padding {
            top: theme::S2,
            right: ui::PAGE_PADDING,
            bottom: 0.0,
            left: ui::PAGE_PADDING,
        }),
        // The cards have their own inset, so the grid moves out by it.
        container(grid(app, rows)).padding(iced::Padding {
            top: 0.0,
            right: ui::PAGE_PADDING - CARD_PADDING,
            bottom: 0.0,
            left: ui::PAGE_PADDING - CARD_PADDING,
        }),
    ]
    .spacing(theme::S4)
    .into();
    page.map(Message::Library)
}

fn episode_card<'a>(
    app: &'a App,
    item: &'a LibraryItem,
    row_data: &'a EpisodeRow,
    width: f32,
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
    let (watched_color, watched_tip) = if episode.played {
        (theme::OK, "Mark as unwatched")
    } else {
        (theme::TEXT_3, "Mark as watched")
    };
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
            ui::icon_button(
                Icon::CheckCircle,
                16.0,
                watched_color,
                Some(Msg::SetPlayed(episode.id.clone(), !episode.played)),
                watched_tip,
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
) -> Element<'a, Msg> {
    responsive(move |size| {
        let gap = theme::S4;
        let columns = (((size.width + gap) / (EPISODE_MIN + gap)).floor() as usize).max(1);
        let width = ((size.width - gap * (columns - 1) as f32) / columns as f32).floor();
        let lines = rows.chunks(columns).map(|chunk| {
            row(chunk.iter().map(|e| episode_card(app, item, e, width)))
                .spacing(gap)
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
    ui::tabs(
        seasons(detail).into_iter().map(|number| {
            let label = if number == 0 {
                "Specials".to_owned()
            } else {
                format!("Season {number}")
            };
            (label, detail.season == Some(number), Msg::Season(number))
        }),
        theme::WATCH,
    )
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
    ui::icon_button(glyph, 20.0, theme::TEXT, message, tip, theme::ghost_button)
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
        theme::ghost_button,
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
            ui::title_art(&app.images, &item.id, &item.name, want),
            ui::facts(facts),
            row![
                ui::icon_label(
                    Icon::Play,
                    play_label,
                    Msg::Play(item.clone(), next_episode),
                    theme::primary_pill,
                    theme::BG,
                ),
                ui::icon_button(
                    Icon::CheckCircle,
                    20.0,
                    if item.played { theme::OK } else { theme::TEXT },
                    Some(Msg::SetPlayed(item.id.clone(), !item.played)),
                    if item.played {
                        "Mark as unwatched"
                    } else {
                        "Mark as watched"
                    },
                    theme::ghost_button,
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
                top: topbar::height(app) + theme::S2,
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
            episode_grid(app, item, episodes)
        };
        body = body.push(
            container(
                column![column![season_tabs(detail), ui::divider()], list].spacing(theme::S4),
            )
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
    fn query_reflects_filters_and_ignores_all() {
        let mut state = State::default();
        assert_eq!(state.query(), LibraryQuery::default());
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
    fn favorites_span_all_libraries_and_a_library_tab_closes_them() {
        let mut state = State {
            libraries: vec![Library {
                id: "lib-anime".into(),
                name: "Anime".into(),
                collection_type: None,
            }],
            library: "Anime".into(),
            ..State::default()
        };
        state.apply(Filter::Favorites);
        let query = state.query();
        assert!(query.favorites_only);
        assert_eq!(query.library_id, None, "favorites come from every library");
        assert!(!state.narrowed(), "the tab alone hides nothing");

        state.apply(Filter::Sort("Year".into()));
        assert!(!state.narrowed(), "sorting hides nothing either");
        state.apply(Filter::Unplayed(true));
        assert!(state.narrowed());

        state.apply(Filter::Library("Anime".into()));
        let query = state.query();
        assert!(!query.favorites_only);
        assert_eq!(query.library_id.as_deref(), Some("lib-anime"));
    }
}
