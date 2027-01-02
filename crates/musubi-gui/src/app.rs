//! Hauptzustand: verbindet Seiten, Kern, Tastenkürzel und Dialoge.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use iced::keyboard::{self, Key, key::Named};
use iced::widget::image::Handle;
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Space, column, container, row, stack, text};
use iced::{Element, Fill, Subscription, Task, Theme};
use musubi_core::domain::MediaKind;
use musubi_core::{AuthStatus, Config, Core, CoreEvent, PlayerCommand, Service, ViewConfig};
use tokio::sync::broadcast;

use crate::images::{ImageCache, ImageKey};
use crate::ui;
use crate::{
    anilist, downloads, finished, hero, home, kura, library, mapping, motion, profile, search,
    settings, setup, sidebar, sync, theme, topbar, updates, video, whats_new, window,
};

const TOAST_SECONDS: u64 = 5;
/// Version dieses Builds.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Git-Stand dieses Builds, gesetzt von `build.rs`.
pub const COMMIT: &str = env!("MUSUBI_COMMIT");
const SEEK_STEP: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Library,
    Search,
    AniList,
    Mapping,
    Sync,
    Settings,
    Profile,
    KuraDiscover,
    KuraCalendar,
    KuraRequests,
}

impl Page {
    /// Whether the page only exists while a Kura server is connected.
    pub fn needs_kura(self) -> bool {
        matches!(
            self,
            Self::KuraDiscover | Self::KuraCalendar | Self::KuraRequests
        )
    }
}

/// Order of the shortcuts Ctrl+1 to Ctrl+9. New pages go at the end, so the shortcuts
/// people know stay the same. Pages after the ninth have none.
pub const NAVIGATION: [(Page, &str); 11] = [
    (Page::Home, "Home"),
    (Page::Library, "Library"),
    (Page::AniList, "AniList"),
    (Page::Mapping, "Mapping"),
    (Page::Sync, "Sync"),
    (Page::Settings, "Settings"),
    (Page::Profile, "Profile"),
    (Page::Search, "Search"),
    (Page::KuraDiscover, "Discover"),
    (Page::KuraCalendar, "Calendar"),
    (Page::KuraRequests, "Requests"),
];

const SHORTCUTS: [(&str, &str); 14] = [
    ("Ctrl+F", "Search"),
    ("Ctrl+1 to 9", "Switch page"),
    ("Ctrl+R", "Refresh"),
    ("Ctrl+Mouse wheel", "Library, AniList: size of the covers"),
    (
        "Space, Left / Right, F, M",
        "In the player: pause, seek, fullscreen, mute",
    ),
    ("S", "In the player: skip intro, recap or credits"),
    ("Ctrl+P", "Play or pause"),
    ("Alt+Left / Right", "Seek 10 seconds"),
    ("Ctrl+. / Ctrl+,", "Next or previous episode"),
    ("Ctrl+J", "Cycle subtitles"),
    ("Ctrl+K", "Cycle audio"),
    ("Ctrl+Shift+S", "Stop playback"),
    ("F1", "Show this list"),
    ("Esc", "Close dialog or go back"),
];

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant, reason = "UI messages are short-lived")]
pub enum Message {
    Navigate(Page),
    Refresh,
    Tick,
    Escape,
    ToggleHelp,
    ToggleMenu,
    Resized(iced::Size),
    /// The window came to the front, or something else did.
    Focused(bool),
    /// Ctrl and the mouse wheel: 1 for larger covers, -1 for smaller ones.
    Zoom(i32),
    /// The page moved under the bar.
    Scrolled(ui::Scrolled),
    /// A frame of a running animation.
    Frame(Instant),
    Core(CoreEvent),
    WantImage(ImageKey),
    ImageLoaded(ImageKey, Result<Handle, String>),
    Notify(Result<(), String>),
    Home(home::Msg),
    Library(library::Msg),
    Search(search::Msg),
    AniList(anilist::Msg),
    Mapping(mapping::Msg),
    Sync(sync::Msg),
    Settings(settings::Msg),
    Profile(profile::Msg),
    Downloads(downloads::Msg),
    Kura(kura::Msg),
    Setup(setup::Msg),
    Update(updates::Msg),
    Finished(finished::Msg),
    Window(window::Msg),
    WhatsNew(whats_new::Msg),
    Video(video::Msg),
    Player(PlayerCommand),
}

pub struct App {
    pub core: Core,
    pub page: Page,
    /// The page before this one; marks in the navigation glide over from there.
    pub previous: Page,
    pub auth: AuthStatus,
    pub config: Config,
    pub images: ImageCache,
    pub home: home::State,
    pub library: library::State,
    pub search: search::State,
    pub anilist: anilist::State,
    pub mapping: mapping::State,
    pub sync: sync::State,
    pub settings: settings::State,
    pub profile: profile::State,
    pub downloads: downloads::State,
    pub kura: kura::State,
    pub setup: Option<setup::State>,
    /// The window, unless Musubi runs in the tray only.
    pub window: Option<iced::window::Id>,
    pub updates: updates::State,
    pub finished: finished::State,
    pub whats_new: whats_new::State,
    pub video: video::State,
    video_link: Option<video::VideoLink>,
    pub now: i64,
    /// Zählt Seitenwechsel. Asynchrone Ergebnisse von vorher dürfen die Ansicht nicht mehr
    /// umstellen, und die Seite bekommt bei jedem Wechsel frischen Widget-Zustand.
    pub nav_generation: u64,
    /// Counts every change of the visible view (page, detail page opened or closed).
    view_epoch: u64,
    /// Where the scroll areas of the current page and its detail page stand. A view that
    /// returns has fresh widget state and is put back there.
    scroll: HashMap<&'static str, AbsoluteOffset>,
    toast: Option<(String, bool, Instant)>,
    help: bool,
    /// Time of the last animation frame; every animated value is read at this instant.
    pub frame: Instant,
    /// The account menu is open.
    pub menu: bool,
    /// Size of the window in the measures everything is laid out in, see `scale`.
    pub size: iced::Size,
    /// How much larger everything is drawn, by the size of the window.
    pub scale: f32,
    /// Whether the user works with this window. Endless motion rests otherwise.
    pub focused: bool,
    /// When the visible view last changed; it fades in from then.
    view_changed_at: Instant,
}

/// Macht den Kern zum Schlüssel einer Subscription. Es gibt immer genau einen.
#[derive(Clone)]
struct CoreHandle(Core);

impl Hash for CoreHandle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "musubi-core".hash(state);
    }
}

fn core_events(handle: &CoreHandle) -> impl iced::futures::Stream<Item = Message> + use<> {
    let mut events = handle.0.subscribe();
    iced::stream::channel(64, async move |mut output| {
        use iced::futures::SinkExt;
        loop {
            match events.recv().await {
                Ok(event) => {
                    if output.send(Message::Core(event)).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    })
}

fn on_key(event: keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    let player = |command| Some(Message::Player(command));
    if modifiers.is_empty() {
        let video_key = match key.as_ref() {
            Key::Named(Named::Space) => Some(video::Key::Pause),
            Key::Named(Named::ArrowLeft) => Some(video::Key::Back),
            Key::Named(Named::ArrowRight) => Some(video::Key::Forward),
            Key::Character("f") => Some(video::Key::Fullscreen),
            Key::Character("m") => Some(video::Key::Mute),
            Key::Character("s") => Some(video::Key::Skip),
            Key::Named(Named::ArrowUp) => return Some(Message::Kura(kura::Msg::Move(-1))),
            Key::Named(Named::ArrowDown) => return Some(Message::Kura(kura::Msg::Move(1))),
            _ => None,
        };
        if let Some(video_key) = video_key {
            return Some(Message::Video(video::Msg::Key(video_key)));
        }
    }
    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Message::Escape),
        Key::Named(Named::F1) => Some(Message::ToggleHelp),
        Key::Named(Named::ArrowLeft) if modifiers.alt() => {
            player(PlayerCommand::SeekRelative(-SEEK_STEP))
        }
        Key::Named(Named::ArrowRight) if modifiers.alt() => {
            player(PlayerCommand::SeekRelative(SEEK_STEP))
        }
        Key::Character("s") | Key::Character("S") if modifiers.control() && modifiers.shift() => {
            player(PlayerCommand::Stop)
        }
        Key::Character(c) if modifiers.control() => match c {
            "r" => Some(Message::Refresh),
            "f" => Some(search::open()),
            "p" => player(PlayerCommand::TogglePause),
            "." => player(PlayerCommand::Next),
            "," => player(PlayerCommand::Previous),
            "j" => player(PlayerCommand::CycleSubtitle),
            "k" => player(PlayerCommand::CycleAudio),
            number => number
                .parse::<usize>()
                .ok()
                .and_then(|n| NAVIGATION.get(n.checked_sub(1)?))
                .map(|(page, _)| Message::Navigate(*page)),
        },
        _ => None,
    }
}

/// Text fields take Ctrl+1 and Ctrl+9 for digits, because these two have no control
/// character. They switch the page there as well.
fn on_taken_key(event: iced::Event, status: iced::event::Status) -> Option<Message> {
    let iced::Event::Keyboard(event) = event else {
        return None;
    };
    let is_digit = matches!(
        &event,
        keyboard::Event::KeyPressed { key: Key::Character(c), modifiers, .. }
            if modifiers.control() && c.parse::<u8>().is_ok()
    );
    (is_digit && status == iced::event::Status::Captured)
        .then(|| on_key(event))
        .flatten()
}

fn unix_now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl App {
    /// Builds the app and opens its window, unless it starts `hidden` in the tray.
    pub fn boot(
        core: Core,
        video: Option<video::VideoLink>,
        hidden: bool,
    ) -> (Self, Task<Message>) {
        let auth = core.auth_status();
        let config = core.config();
        let page = if auth.jellyfin_user.is_some() {
            Page::Home
        } else if auth.anilist_logged_in {
            Page::AniList
        } else {
            Page::Settings
        };
        let setup = core
            .setup_needed()
            .then(|| setup::State::new(&config, &auth));
        motion::set_reduced(config.ui.reduce_motion);
        let mut app = Self {
            page,
            previous: page,
            whats_new: whats_new::State::default(),
            setup,
            window: None,
            video: video::State::default(),
            video_link: video.clone(),
            images: ImageCache::default(),
            home: home::State::default(),
            library: library::State::default(),
            search: search::State::default(),
            anilist: anilist::State::default(),
            mapping: mapping::State::default(),
            sync: sync::State::default(),
            settings: settings::State::new(&config, core.autostart()),
            profile: profile::State::default(),
            downloads: downloads::State::default(),
            kura: kura::State::default(),
            updates: updates::State::default(),
            finished: finished::State::default(),
            now: unix_now(),
            nav_generation: 0,
            view_epoch: 0,
            scroll: HashMap::new(),
            toast: None,
            help: false,
            frame: Instant::now(),
            view_changed_at: Instant::now(),
            menu: false,
            size: window::SIZE,
            scale: 1.0,
            focused: true,
            auth,
            config,
            core,
        };
        if app.setup.is_some() {
            // The setup is news enough; the next update has something to compare with.
            whats_new::note_version(&mut app);
        }
        app.anilist.view = app.config.ui.anilist;
        app.library.view = app.config.ui.library;
        if video.is_none() {
            app.toast(
                "GStreamer is not available, video playback is disabled. See the README.",
                false,
            );
        }
        if let Err(error) = app.core.warn_if_expiring() {
            tracing::warn!(%error, "could not check the token expiry");
        }
        let task = Task::batch([
            app.load_everything(),
            library::load_cached(&app),
            updates::check(&app),
            whats_new::check(&app, app.setup.is_some()),
            window::start(&mut app, hidden),
        ]);
        (app, task)
    }

    pub fn theme(&self) -> Theme {
        theme::app_theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run_with(CoreHandle(self.core.clone()), core_events),
            keyboard::listen().filter_map(on_key),
            iced::event::listen_with(|event, status, _| on_taken_key(event, status)),
            if self.page == Page::Search {
                search::subscription()
            } else {
                Subscription::none()
            },
            window::subscription(),
            iced::window::resize_events().map(|(_, size)| Message::Resized(size)),
            iced::window::events().filter_map(|(_, event)| match event {
                iced::window::Event::Focused => Some(Message::Focused(true)),
                iced::window::Event::Unfocused => Some(Message::Focused(false)),
                _ => None,
            }),
            iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick),
            video::subscription(&self.video, self.video_link.as_ref()),
            if self.page == Page::Home && !self.video.is_active() {
                home::subscription(&self.home)
            } else {
                Subscription::none()
            },
            if self.animating() {
                iced::window::frames().map(Message::Frame)
            } else {
                Subscription::none()
            },
        ])
    }

    /// Whether anything on screen is in motion. Frames are only requested meanwhile, so an
    /// idle window costs nothing.
    fn animating(&self) -> bool {
        if home::gliding(&self.home) {
            return true;
        }
        !motion::reduced()
            && (self.images.fading()
                || hero::entering(self)
                || self.setup.as_ref().is_some_and(|s| s.moving(self.frame))
                || self.frame.saturating_duration_since(self.view_changed_at) < theme::FADE)
    }

    /// Starts the fade-in of a view that just became visible.
    fn fade_view(&mut self) {
        self.frame = Instant::now();
        self.view_changed_at = self.frame;
    }

    fn load_everything(&mut self) -> Task<Message> {
        Task::batch([
            home::load(self),
            hero::load(self),
            library::load_libraries(self),
            library::load_everything(self),
            anilist::load(self, MediaKind::Anime),
            mapping::load(self),
            sync::load(self),
            downloads::load(self),
            mapping::auto_match(self),
        ])
    }

    pub fn toast(&mut self, text: impl Into<String>, ok: bool) {
        self.toast = Some((text.into(), ok, Instant::now()));
    }

    /// Changes the config and keeps the GUI's copy in step, e.g. for a view preference.
    pub fn remember(&mut self, change: impl FnOnce(&mut Config)) {
        if let Err(error) = self.core.update_config(change) {
            self.toast(format!("Could not save that setting: {error}"), false);
        }
        self.config = self.core.config();
        motion::set_reduced(self.config.ui.reduce_motion);
    }

    pub fn report(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.toast(error, false);
        }
    }

    /// Lädt nach einer Anmeldung Status, Konfiguration und alle Daten neu.
    pub fn after_auth_change(&mut self) -> Task<Message> {
        self.auth = self.core.auth_status();
        self.config = self.core.config();
        self.settings.reload(&self.config);
        self.load_everything()
    }

    pub fn want_image(&mut self, key: ImageKey) -> Task<Message> {
        match self.images.request(&self.core, key) {
            Some(task) => task.map(|(key, result)| Message::ImageLoaded(key, result)),
            None => Task::none(),
        }
    }

    fn on_core_event(&mut self, event: CoreEvent) -> Task<Message> {
        match event {
            // Der Player zeichnet Position und Pause selbst.
            CoreEvent::Playback(_) => {}
            CoreEvent::PlaybackEnded => return home::load(self),
            CoreEvent::LibraryChanged => {
                return Task::batch([home::load(self), library::reload_view(self)]);
            }
            CoreEvent::ListChanged(kind) => anilist::list_changed(self, kind),
            CoreEvent::DownloadsChanged => {
                return Task::batch([downloads::load(self), library::load_downloaded(self)]);
            }
            CoreEvent::DownloadProgress {
                item_id,
                received,
                total,
            } => downloads::progress(self, &item_id, received, total),
            CoreEvent::Finished(entry) => return finished::ask(self, *entry),
            CoreEvent::ShowWindow => return window::show(self),
            CoreEvent::Quit => return window::quit(self),
            CoreEvent::MappingsChanged => return mapping::load(self),
            CoreEvent::MatchProgress { done, total } => self.mapping.set_progress(done, total),
            CoreEvent::Notice { ok, message } => {
                self.toast(message, ok);
                return sync::load_status(self);
            }
            CoreEvent::RateLimited(Some(wait)) => {
                self.toast(
                    format!("AniList rate limit reached, waiting {} s", wait.as_secs()),
                    false,
                );
            }
            CoreEvent::RateLimited(None) => {}
            CoreEvent::AuthRequired(Service::AniList) => {
                self.toast("AniList session expired, please log in again", false);
            }
            CoreEvent::AuthRequired(Service::Jellyfin) => {
                self.toast("Jellyfin session expired, please log in again", false);
            }
            CoreEvent::AuthRequired(Service::Kura) => {
                self.toast("Kura no longer accepts the API key", false);
            }
            CoreEvent::TokenExpiring { days } => {
                self.toast(
                    format!("AniList token expires in {days} days, please log in again"),
                    false,
                );
            }
        }
        Task::none()
    }

    /// Resets the view when the page changes, also on another click on the current page:
    /// closes the detail page and dialogs and forgets the scroll positions.
    fn reset_view(&mut self, page: Page) {
        self.previous = self.page;
        self.page = page;
        self.home.hero.stop();
        self.nav_generation += 1;
        self.view_changed();
        self.library.detail = None;
        self.anilist.close_modal();
        self.mapping.close_modal();
        self.kura.close_modal();
        self.help = false;
        self.menu = false;
    }

    /// A page that is visited from another one opens at its first tab, with nothing searched
    /// or filtered. Links that lead to a certain part of a page use [`Self::show_part`].
    fn start_over(&mut self, page: Page) {
        if page == self.page {
            return;
        }
        match page {
            Page::Library => self.library.start_over(),
            Page::Search => {
                self.search.clear();
            }
            Page::AniList => self.anilist.start_over(),
            Page::Settings => self.settings.show(settings::Tab::default()),
            Page::KuraDiscover | Page::KuraCalendar | Page::KuraRequests => self.kura.start_over(),
            Page::Home | Page::Mapping | Page::Sync | Page::Profile => {}
        }
    }

    /// Whether a restart would tear the user out of something.
    pub fn is_busy(&self) -> bool {
        self.video.is_active() || self.setup.is_some() || self.anilist.has_modal()
    }

    /// Wechselt die Seite und lädt ihre Daten neu.
    fn navigate(&mut self, page: Page) -> Task<Message> {
        if page.needs_kura() && self.auth.kura.is_none() {
            return Task::none();
        }
        self.reset_view(page);
        match page {
            Page::Home => home::load(self),
            Page::Library => library::load(self),
            Page::Mapping => mapping::load(self),
            Page::Sync => sync::load(self),
            Page::Profile => profile::load(self),
            Page::Search => search::load(self),
            Page::KuraDiscover => Task::batch([
                kura::load(self, false),
                iced::widget::operation::focus(ui::KURA_SEARCH),
            ]),
            Page::KuraCalendar | Page::KuraRequests => kura::load(self, false),
            Page::AniList | Page::Settings => Task::none(),
        }
    }

    fn on_escape(&mut self) -> Task<Message> {
        if self.menu {
            self.menu = false;
        } else if self.help {
            self.help = false;
        } else if whats_new::close(self)
            || self.updates.close_modal()
            || self.anilist.close_modal()
            || self.mapping.close_modal()
            || self.finished.close_modal()
            || self.kura.close_modal()
            || (self.page == Page::KuraDiscover && self.kura.clear_search())
            || (self.page == Page::Search && !self.shows_detail() && self.search.step_back())
        {
        } else {
            return self.close_detail();
        }
        Task::none()
    }

    /// Closes the detail page. The list behind it gets fresh widget state and scrolls back
    /// to where it was.
    pub fn close_detail(&mut self) -> Task<Message> {
        if self.library.detail.take().is_none() {
            return Task::none();
        }
        self.fresh_view();
        self.scroll.remove(ui::DETAIL_SCROLL);
        self.restore_scroll()
    }

    /// A detail page opens at the top; the list behind it keeps its place for the way back.
    pub fn detail_opened(&mut self) {
        self.home.hero.stop();
        self.fresh_view();
        self.scroll.remove(ui::DETAIL_SCROLL);
    }

    /// Another page or tab shows and starts at the top.
    pub fn view_changed(&mut self) {
        self.fresh_view();
        self.scroll.clear();
    }

    /// Gives the visible view fresh widget state and fades it in.
    fn fresh_view(&mut self) {
        self.view_epoch += 1;
        self.fade_view();
    }

    /// Notes where a scroll area stands.
    pub fn scrolled(&mut self, to: ui::Scrolled) {
        self.scroll.insert(to.id, to.offset);
    }

    /// How far a scroll area of the visible view has moved.
    pub fn scroll_of(&self, id: &str) -> f32 {
        self.scroll.get(id).map_or(0.0, |offset| offset.y)
    }

    /// Whether a page next to the panel on the left has room for two cards side by side.
    pub fn is_wide(&self) -> bool {
        self.size.width >= 1200.0
    }

    /// Opens a page of the current area without loading it anew; from elsewhere it is a
    /// change of the page.
    pub fn show_part(&mut self, page: Page) -> Task<Message> {
        if self.page == page && !self.shows_detail() {
            self.menu = false;
            self.view_changed();
            Task::none()
        } else {
            self.navigate(page)
        }
    }

    /// Whether the page shows covers in a size the user picks.
    fn zooms(&self) -> bool {
        !self.shows_detail()
            && match self.page {
                Page::Library => true,
                Page::AniList => self.auth.anilist_logged_in,
                _ => false,
            }
    }

    /// Picks the next size of covers and keeps the titles on screen where they are.
    fn zoom(&mut self, step: i32) -> Task<Message> {
        if !self.zooms() {
            return Task::none();
        }
        let is_library = self.page == Page::Library;
        let before = if is_library {
            self.library.view
        } else {
            self.anilist.view
        };
        let after = ViewConfig {
            size: before.size.step(step),
            ..before
        };
        if after == before {
            return Task::none();
        }
        let room = |app: &Self, view| {
            if is_library {
                library::room_per_title(app, view)
            } else {
                anilist::room_per_title(view)
            }
        };
        let share = room(self, after) / room(self, before);
        let task = if is_library {
            library::update(self, library::Msg::View(after))
        } else {
            anilist::update(self, anilist::Msg::View(after))
        };
        if let Some(offset) = self.scroll.get_mut(ui::PAGE_SCROLL) {
            offset.y *= share;
        }
        Task::batch([task, self.restore_scroll()])
    }

    /// Whether the visible view has been there long enough for all its parts to have come in.
    pub fn settled(&self) -> bool {
        self.view_changed_at.elapsed() > Duration::from_millis(1500)
    }

    /// Whether there is a player for videos.
    pub fn plays_video(&self) -> bool {
        self.video_link.is_some()
    }

    /// Scrolls the visible view back to where it was. Areas that are not on screen ignore it.
    pub fn restore_scroll(&self) -> Task<Message> {
        Task::batch(
            self.scroll
                .iter()
                .map(|(&id, &offset)| ui::scroll_to(ui::Scrolled { id, offset })),
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(page) => {
                self.start_over(page);
                return self.navigate(page);
            }
            Message::Refresh => {
                self.menu = false;
                let profile = if self.page == Page::Profile {
                    profile::load(self)
                } else {
                    Task::none()
                };
                let kura = kura::load(self, true);
                return Task::batch([self.load_everything(), profile, kura]);
            }
            Message::Tick => {
                self.now = unix_now();
                if self
                    .toast
                    .as_ref()
                    .is_some_and(|(_, _, at)| at.elapsed().as_secs() >= TOAST_SECONDS)
                {
                    self.toast = None;
                }
                return Task::batch([kura::tick(self), hero::tick(self), updates::tick(self)]);
            }
            Message::Escape if self.video.is_active() => {
                return video::update(self, video::Msg::Escape);
            }
            Message::Escape => return self.on_escape(),
            Message::ToggleHelp => {
                self.menu = false;
                self.help = !self.help;
            }
            Message::ToggleMenu => self.menu = !self.menu,
            Message::Resized(size) => return window::resized(self, size),
            Message::Focused(focused) => self.focused = focused,
            Message::Zoom(step) => return self.zoom(step),
            Message::Scrolled(to) => self.scrolled(to),
            Message::Frame(at) => {
                let dt = at.saturating_duration_since(self.frame);
                self.frame = at;
                self.images.tick(at);
                return home::frame(self, dt);
            }
            Message::Core(event) => return self.on_core_event(event),
            Message::WantImage(key) => return self.want_image(key),
            Message::ImageLoaded(key, result) => self.images.loaded(key, result),
            Message::Notify(result) => self.report(result),
            Message::Home(msg) => return home::update(self, msg),
            Message::Library(msg) => return library::update(self, msg),
            Message::Search(msg) => return search::update(self, msg),
            Message::AniList(msg) => return anilist::update(self, msg),
            Message::Mapping(msg) => return mapping::update(self, msg),
            Message::Sync(msg) => return sync::update(self, msg),
            Message::Settings(msg) => return settings::update(self, msg),
            Message::Profile(msg) => return profile::update(self, msg),
            Message::Downloads(msg) => return downloads::update(self, msg),
            Message::Kura(msg) => return kura::update(self, msg),
            Message::Setup(msg) => return setup::update(self, msg),
            Message::Update(msg) => return updates::update(self, msg),
            Message::Finished(msg) => return finished::update(self, msg),
            Message::Window(msg) => return window::update(self, msg),
            Message::WhatsNew(msg) => {
                self.menu = false;
                return whats_new::update(self, msg);
            }
            Message::Video(msg) => return video::update(self, msg),
            Message::Player(command) => {
                let core = self.core.clone();
                return ui::perform(
                    async move { core.player_command(command).await },
                    Message::Notify,
                );
            }
        }
        Task::none()
    }

    /// Ob die Detailansicht zur aktuellen Seite gehört.
    fn shows_detail(&self) -> bool {
        self.library
            .detail
            .as_ref()
            .is_some_and(|d| d.origin == self.page && d.opened_at == self.nav_generation)
    }

    /// The open detail page, if it belongs to the current page.
    pub fn shown_detail(&self) -> Option<&library::Detail> {
        self.library.detail.as_ref().filter(|_| self.shows_detail())
    }

    /// Whether the page itself is on screen, with nothing over it that takes the attention.
    pub fn undisturbed(&self) -> bool {
        !self.shows_detail()
            && !self.video.is_active()
            && self.setup.is_none()
            && !self.help
            && whats_new::dialog(self).is_none()
            && finished::dialog(self).is_none()
    }

    /// The current page. Iced keeps widget state such as the scroll position as long as the
    /// same widget type sits in the same place. So the nesting depth changes with every view
    /// change, and the new view is sure to start fresh and at the top. A veil in the page
    /// colour lies over it and clears while the view fades in; it is always there, because
    /// adding and removing it would itself reset the page's state.
    fn page_view(&self) -> Element<'_, Message> {
        let content = self.framed_page();
        let content = if self.view_epoch.is_multiple_of(2) {
            content
        } else {
            // A column, not a container: containers pass their content's state through and
            // add no depth.
            column![content].width(Fill).height(Fill).into()
        };
        let veil = 1.0 - theme::fade_in(self.frame.saturating_duration_since(self.view_changed_at));
        let page = stack![
            container(content).width(Fill).height(Fill),
            container(Space::new())
                .width(Fill)
                .height(Fill)
                .style(theme::veil(veil))
        ];
        // The panel on the left stays while its pages change, so its mark can glide.
        match sidebar::view(self).filter(|_| !self.shows_detail()) {
            Some(panel) => row![panel, page].into(),
            None => page.into(),
        }
    }

    /// Whether the visible page has a picture at its top edge.
    pub fn runs_under_bar(&self) -> bool {
        self.shows_detail()
            || match self.page {
                Page::Home => home::banner_picture(self).is_some(),
                _ => false,
            }
    }

    /// The page with what all pages share: it scrolls as a whole and passes under the bar,
    /// with room for the bar and the tabs of its area at the top.
    fn framed_page(&self) -> Element<'_, Message> {
        if self.shows_detail() {
            return library::detail_view(self);
        }
        let content = self.page_content();
        let tabs = topbar::tabs(self).map(|tabs| {
            container(row![tabs, ui::spacer()])
                .padding([0.0, ui::PAGE_PADDING])
                .width(Fill)
        });
        let bar = Space::new().height(topbar::HEIGHT);
        let page: Element<'_, Message> = if self.runs_under_bar() {
            stack![content, column![bar].push(tabs)].into()
        } else {
            column![bar]
                .push(tabs.map(|tabs| {
                    tabs.padding(iced::Padding {
                        top: 0.0,
                        right: ui::PAGE_PADDING,
                        bottom: theme::S5,
                        left: ui::PAGE_PADDING,
                    })
                }))
                .push(content)
                .into()
        };
        let page = ui::remembered_scroll(ui::PAGE_SCROLL, page, Message::Scrolled);
        motion::zoom(page, self.zooms().then_some(Message::Zoom))
    }

    fn page_content(&self) -> Element<'_, Message> {
        match self.page {
            Page::Home => home::view(self),
            Page::Library => library::view(self),
            Page::AniList => anilist::view(self),
            Page::Mapping => mapping::view(self),
            Page::Sync => sync::view(self),
            Page::Settings => settings::view(self),
            Page::Profile => profile::view(self),
            Page::Search => search::view(self),
            Page::KuraDiscover | Page::KuraCalendar | Page::KuraRequests => kura::view(self),
        }
    }

    fn help_body(&self) -> Element<'_, Message> {
        let rows = SHORTCUTS
            .iter()
            .map(|(keys, action)| {
                row![
                    text(*keys)
                        .size(theme::T_SMALL)
                        .font(theme::SEMIBOLD)
                        .width(190)
                        .color(theme::TEXT),
                    text(*action).size(theme::T_SMALL).color(theme::TEXT_2),
                ]
                .padding([7, 0])
                .into()
            })
            .collect();
        ui::divided(rows).into()
    }

    fn toast_view(&self) -> Option<Element<'_, Message>> {
        let (message, ok, _) = self.toast.as_ref()?;
        let bottom = if self.video.is_active() {
            video::TOAST_BOTTOM
        } else {
            84.0
        };
        Some(
            iced::widget::bottom_right(ui::toast(message, *ok))
                .padding(iced::padding::bottom(bottom).right(theme::S5))
                .into(),
        )
    }

    /// Dialogs and the toast lie over the page in a stack that is always there. Wrapping the
    /// page only while one shows would reset its widget state, scroll position included.
    pub fn view(&self) -> Element<'_, Message> {
        if self.video.is_active() {
            return stack![video::view(self)]
                .push(self.toast_view())
                .width(Fill)
                .height(Fill)
                .into();
        }
        let shell = stack![self.page_view(), topbar::view(self)];
        let help = self.help.then(|| {
            ui::modal(
                "Keyboard shortcuts",
                460.0,
                column![
                    self.help_body(),
                    ui::secondary("Close", Message::ToggleHelp)
                ]
                .spacing(theme::S4)
                .into(),
            )
        });
        stack![shell]
            .push(topbar::menu(self))
            .push(anilist::dialog(self))
            .push(mapping::dialog(self))
            .push(kura::dialog(self))
            .push(updates::dialog(self))
            .push(finished::dialog(self))
            .push(whats_new::dialog(self))
            .push(help)
            .push(self.setup.as_ref().map(|state| setup::dialog(self, state)))
            .push(self.toast_view())
            .width(Fill)
            .height(Fill)
            .into()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn press(key: Key, modifiers: keyboard::Modifiers) -> Option<Message> {
        on_key(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    use iced::advanced::widget::{Tree, tree};
    use musubi_core::domain::{ItemKind, LibraryItem};
    use musubi_core::{CoreOptions, Paths, ViewSize};

    /// Any scroll area, to find those of a page by their tag.
    fn any_scroll() -> Element<'static, Message> {
        iced::widget::scrollable(text("")).into()
    }

    pub async fn app(dir: &std::path::Path) -> App {
        let core = Core::open(Paths::under(dir).unwrap(), CoreOptions::default())
            .await
            .unwrap();
        App::boot(core, None, false).0
    }

    fn show() -> LibraryItem {
        show_with_id("s1")
    }

    pub fn show_with_id(id: &str) -> LibraryItem {
        LibraryItem {
            id: id.into(),
            kind: ItemKind::Series,
            name: "Show".into(),
            overview: None,
            year: None,
            status: None,
            genres: vec![],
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
        }
    }

    #[tokio::test]
    async fn every_page_switch_closes_the_detail_view_and_dialogs() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        for (from, to) in [
            (Page::Home, Page::Library),
            (Page::Library, Page::AniList),
            (Page::Library, Page::Library),
            (Page::Home, Page::Home),
        ] {
            app.page = from;
            let _ = library::open_detail(&mut app, show());
            mapping::open_change_dialog(&mut app, show(), Some(2));
            assert!(app.shows_detail());

            let _ = app.update(Message::Navigate(to));

            assert_eq!(app.page, to);
            assert!(app.library.detail.is_none(), "{from:?} -> {to:?}");
            assert!(!app.shows_detail());
            assert!(!app.mapping.close_modal(), "dialog stayed open");
        }
    }

    #[tokio::test]
    async fn every_view_change_gets_fresh_widget_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Library;
        let mut last = app.view_epoch;
        let mut changed = |app: &App| {
            let flipped = app.view_epoch % 2 != last % 2;
            last = app.view_epoch;
            flipped
        };
        let _ = library::open_detail(&mut app, show());
        assert!(changed(&app), "opening the detail view");
        let _ = app.close_detail();
        assert!(changed(&app), "closing the detail view");
        let _ = library::open_detail(&mut app, show());
        assert!(changed(&app));
        // Seitenwechsel bei offener Detailseite ist ein einziger Wechsel, kein doppelter.
        let _ = app.update(Message::Navigate(Page::Home));
        assert!(changed(&app), "switching the page");
    }

    #[tokio::test]
    async fn opening_the_same_page_again_drops_its_widget_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Settings;
        fn tags(tree: &Tree, depth: usize) -> Vec<(usize, tree::Tag)> {
            let below = tree.children.iter().flat_map(|t| tags(t, depth + 1));
            std::iter::once((depth, tree.tag)).chain(below).collect()
        }
        let scroll_depth = |app: &App| {
            let scrollable = Tree::new(any_scroll());
            tags(&Tree::new(app.page_view()), 0)
                .into_iter()
                .find(|(_, tag)| *tag == scrollable.tag)
                .map(|(depth, _)| depth)
        };
        let before = scroll_depth(&app);
        assert!(before.is_some());
        let _ = app.update(Message::Navigate(Page::Settings));
        assert_ne!(scroll_depth(&app), before);
    }

    #[tokio::test]
    async fn the_news_count_as_seen_once_they_were_closed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        assert!(app.config.ui.last_seen_version.is_some(), "after the setup");
        app.remember(|c| c.ui.last_seen_version = None);

        let loaded = |notes| {
            Message::WhatsNew(whats_new::Msg::Loaded {
                asked: false,
                notes,
            })
        };
        let _ = app.update(loaded(Err("offline".to_owned())));
        let _ = app.update(loaded(Ok(vec![])));
        assert!(whats_new::dialog(&app).is_none());
        assert!(
            app.config.ui.last_seen_version.is_none(),
            "asks again later"
        );

        let _ = app.update(loaded(Ok(vec![musubi_core::ReleaseNotes {
            version: musubi_core::Version::current(),
            text: "- **Something.** New.".to_owned(),
        }])));
        assert!(whats_new::dialog(&app).is_some());
        let _ = app.update(Message::Escape);
        assert!(whats_new::dialog(&app).is_none());
        assert!(app.config.ui.last_seen_version.is_some());
    }

    #[tokio::test]
    async fn a_hidden_start_has_no_window_until_it_is_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let core = app(dir.path()).await.core;
        let mut app = App::boot(core, None, true).0;
        assert!(app.window.is_none());

        let _ = app.update(Message::Core(CoreEvent::ShowWindow));
        let window = app.window;
        assert!(window.is_some());
        let _ = app.update(Message::Core(CoreEvent::ShowWindow));
        assert_eq!(app.window, window, "the open window is used again");
    }

    #[tokio::test]
    async fn dialogs_and_toasts_leave_the_page_behind_them_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Settings;
        app.setup = None;
        app.toast = None;
        let mut tree = Tree::new(app.view());
        // Every widget that gets replaced loses its tag's state, so marking the page's
        // scroll area shows whether it survives.
        fn first_scroll(tree: &mut Tree) -> Option<&mut Tree> {
            if tree.tag == Tree::new(any_scroll()).tag {
                return Some(tree);
            }
            tree.children.iter_mut().find_map(first_scroll)
        }
        first_scroll(&mut tree).unwrap().state = tree::State::new(42_u8);
        let kept = |tree: &mut Tree| {
            matches!(&first_scroll(tree).unwrap().state,
                tree::State::Some(state) if state.downcast_ref::<u8>() == Some(&42))
        };

        app.toast("Saved", true);
        tree.diff(app.view());
        assert!(kept(&mut tree), "a toast appears");
        app.help = true;
        tree.diff(app.view());
        assert!(kept(&mut tree), "a dialog opens under the toast");
        app.toast = None;
        app.help = false;
        tree.diff(app.view());
        assert!(kept(&mut tree), "both are gone");
    }

    #[tokio::test]
    async fn the_list_keeps_its_place_behind_a_detail_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Library;
        let at = |id, y| ui::Scrolled {
            id,
            offset: AbsoluteOffset { x: 0.0, y },
        };
        let scrolled = Message::Scrolled;
        let _ = app.update(scrolled(at(ui::PAGE_SCROLL, 900.0)));

        let _ = library::open_detail(&mut app, show());
        let _ = app.update(scrolled(at(ui::DETAIL_SCROLL, 300.0)));
        let _ = app.update(Message::Escape);
        assert_eq!(app.scroll[ui::PAGE_SCROLL].y, 900.0);

        // Another title starts at the top, whatever was read in the last one.
        let _ = library::open_detail(&mut app, show());
        assert!(!app.scroll.contains_key(ui::DETAIL_SCROLL));

        // A click in the bar starts over.
        let _ = app.update(Message::Navigate(Page::Library));
        assert!(app.scroll.is_empty());
    }

    #[tokio::test]
    async fn detail_only_shows_on_the_page_that_opened_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Home;
        let _ = library::open_detail(&mut app, show());
        // Ein Pfad, der die Seite ohne Reset wechselt, darf keine fremde Detailseite zeigen.
        app.page = Page::Library;
        assert!(!app.shows_detail());
    }

    #[tokio::test]
    async fn a_detail_from_before_the_last_click_never_shows_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Home;
        let _ = library::open_detail(&mut app, show());
        let stale = app.library.detail.take();

        let _ = app.update(Message::Navigate(Page::Home));
        // Selbst wenn ein Pfad den alten Zustand nach dem Klick zurückschreibt, bleibt die
        // Startseite sichtbar.
        app.library.detail = stale;

        assert_eq!(app.page, Page::Home);
        assert!(!app.shows_detail());
        let _ = library::open_detail(&mut app, show());
        assert!(app.shows_detail(), "opening it again after the click works");
    }

    #[tokio::test]
    async fn a_late_home_result_does_not_pull_back_to_a_detail_view() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Home;
        let clicked_at = app.nav_generation;
        let _ = app.update(Message::Navigate(Page::Library));

        let _ = app.update(Message::Home(home::Msg::Opened(clicked_at, Ok(show()))));

        assert_eq!(app.page, Page::Library);
        assert!(app.library.detail.is_none());

        // Ohne Seitenwechsel öffnet das Ergebnis die Detailseite wie gewohnt.
        let _ = app.update(Message::Navigate(Page::Home));
        let now = app.nav_generation;
        let _ = app.update(Message::Home(home::Msg::Opened(now, Ok(show()))));
        assert!(app.shows_detail());
    }

    #[tokio::test]
    async fn downloads_are_a_part_of_the_settings_and_marks_know_the_page_before() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        let _ = app.update(Message::Navigate(Page::Library));
        let _ = app.update(Message::Navigate(Page::Sync));
        assert_eq!(
            app.previous,
            Page::Library,
            "the mark glides over from there"
        );
        assert!(sidebar::view(&app).is_some());
        assert!(topbar::tabs(&app).is_none(), "the panel has its pages");
        let _ = app.update(Message::Navigate(Page::Library));
        assert!(topbar::tabs(&app).is_none(), "it brings its own tabs");
        assert!(sidebar::view(&app).is_none());

        let _ = downloads::show(&mut app);
        assert_eq!(app.settings.tab(), settings::Tab::Downloads);
    }

    #[tokio::test]
    async fn the_panel_opens_a_list_from_any_page_of_its_area() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        let _ = app.update(Message::Navigate(Page::Sync));
        let _ = app.update(Message::AniList(anilist::Msg::Tab(anilist::Tab::Manga)));
        assert_eq!(app.page, Page::AniList);
        assert_eq!(app.anilist.tab(), anilist::Tab::Manga);

        let epoch = app.view_epoch;
        let _ = app.update(Message::AniList(anilist::Msg::Tab(anilist::Tab::Anime)));
        assert_ne!(app.view_epoch, epoch, "the next list starts at the top");
    }

    #[tokio::test]
    async fn the_wheel_picks_the_size_of_covers_and_keeps_the_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Library;
        let at = |y| {
            Message::Scrolled(ui::Scrolled {
                id: ui::PAGE_SCROLL,
                offset: AbsoluteOffset { x: 0.0, y },
            })
        };
        let _ = app.update(at(4000.0));
        let _ = app.update(Message::Zoom(1));
        assert_eq!(app.library.view.size, ViewSize::Large);
        assert_eq!(app.core.config().ui.library.size, ViewSize::Large);
        assert!(app.scroll_of(ui::PAGE_SCROLL) > 4000.0, "larger covers");
        let _ = app.update(Message::Zoom(1));
        assert_eq!(app.library.view.size, ViewSize::Large, "the end");
        let _ = app.update(Message::Zoom(-1));
        assert!((app.scroll_of(ui::PAGE_SCROLL) - 4000.0).abs() < 1.0);

        app.page = Page::Home;
        let _ = app.update(Message::Zoom(-1));
        assert_eq!(
            app.library.view.size,
            ViewSize::Medium,
            "only where it counts"
        );
    }

    #[tokio::test]
    async fn a_setting_counts_as_soon_as_it_is_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        let edit = |edit| Message::Settings(settings::Msg::Edit(edit));
        let _ = app.update(edit(settings::Edit::BannerTrailers(false)));
        assert!(!app.config.ui.banner_trailers);
        assert!(
            !app.core.config().ui.banner_trailers,
            "written, not only shown"
        );

        // What was typed into a login changes nothing by itself.
        let _ = app.update(edit(settings::Edit::KuraUrl("http://typed".to_owned())));
        assert!(app.core.config().kura.url.is_none());
    }

    #[tokio::test]
    async fn only_the_answer_to_the_last_keystroke_shows() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Search;
        let search = Message::Search;
        let row = |id: &str| musubi_core::LibraryRow {
            item: show_with_id(id),
            mappings: vec![],
            entry: None,
            unsure: false,
        };
        let _ = app.update(search(search::Msg::Typed("fr".to_owned())));
        let _ = app.update(search(search::Msg::Typed("fri".to_owned())));
        let _ = app.update(search(search::Msg::Found(1, Ok(vec![row("old")]))));
        assert!(app.search.found_ids().is_empty());
        let _ = app.update(search(search::Msg::Found(2, Ok(vec![row("new")]))));
        assert_eq!(app.search.found_ids(), ["new"]);

        let _ = app.update(Message::Escape);
        assert!(app.search.found_ids().is_empty(), "Esc clears the search");
        assert_eq!(app.page, Page::Search);

        // A genre stays in the search and is what Esc removes last.
        let _ = app.update(search(search::Msg::Genre(Some("Drama".to_owned()))));
        assert_eq!(app.page, Page::Search);
        let _ = app.update(search(search::Msg::Typed("fr".to_owned())));
        let _ = app.update(Message::Escape);
        assert_eq!(app.search.genre(), Some("Drama"));
        let _ = app.update(Message::Escape);
        assert_eq!(app.search.genre(), None);

        // Backspace only takes the genre when there is no letter left to take.
        let _ = app.update(search(search::Msg::Genre(Some("Drama".to_owned()))));
        let _ = app.update(search(search::Msg::Typed("f".to_owned())));
        let _ = app.update(search(search::Msg::Typed(String::new())));
        let _ = app.update(search(search::Msg::Backspace));
        assert_eq!(app.search.genre(), Some("Drama"));
        tokio::time::sleep(search::SAME_KEY).await;
        let _ = app.update(search(search::Msg::Backspace));
        assert_eq!(app.search.genre(), None);

        let _ = app.update(search(search::Msg::Genre(Some("Drama".to_owned()))));
        let _ = app.update(Message::Navigate(Page::Home));
        let _ = app.update(Message::Navigate(Page::Search));
        assert_eq!(app.search.genre(), None, "a new visit starts empty");
    }

    #[tokio::test]
    async fn pages_open_at_their_first_tab_unless_a_link_names_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Home;
        let _ = app.update(Message::Settings(settings::Msg::Tab(settings::Tab::Kura)));
        assert_eq!(app.settings.tab(), settings::Tab::Kura, "a link to it");
        let _ = app.update(Message::Navigate(Page::Settings));
        assert_eq!(
            app.settings.tab(),
            settings::Tab::Kura,
            "no other page between"
        );
        let _ = app.update(Message::Navigate(Page::AniList));
        let _ = app.update(Message::Navigate(Page::Settings));
        assert_eq!(app.settings.tab(), settings::Tab::Overview);

        app.auth.anilist_logged_in = true;
        let _ = app.update(Message::Profile(profile::Msg::OpenStatus(
            musubi_core::domain::ListStatus::Paused,
        )));
        assert_eq!(app.anilist.tab(), anilist::Tab::Anime);
        let _ = app.update(Message::Navigate(Page::Sync));
        let _ = app.update(Message::Navigate(Page::AniList));
        assert_eq!(app.anilist.tab(), anilist::Tab::Overview);

        let library = |id: &str, name: &str| musubi_core::domain::Library {
            id: id.to_owned(),
            name: name.to_owned(),
            collection_type: None,
        };
        let libraries = vec![library("a", "Anime"), library("m", "Movies")];
        let _ = app.update(Message::Library(library::Msg::Libraries(Ok(libraries))));
        assert_eq!(app.library.open_library(), "Anime");
        let _ = app.update(Message::Navigate(Page::Library));
        let _ = app.update(Message::Library(library::Msg::Tab("Movies".to_owned())));
        let _ = app.update(Message::Scrolled(ui::Scrolled {
            id: ui::PAGE_SCROLL,
            offset: AbsoluteOffset { x: 0.0, y: 700.0 },
        }));
        let _ = library::open_detail(&mut app, show());
        let _ = app.close_detail();
        assert_eq!(app.library.open_library(), "Movies", "back from a title");
        assert_eq!(app.scroll_of(ui::PAGE_SCROLL), 700.0);
        let _ = app.update(Message::Navigate(Page::Home));
        let _ = app.update(Message::Navigate(Page::Library));
        assert_eq!(app.library.open_library(), "Anime");
    }

    #[tokio::test]
    async fn the_banner_rests_while_nobody_looks_at_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.setup = None;
        app.page = Page::Home;
        assert!(app.undisturbed());
        app.help = true;
        assert!(!app.undisturbed());
        app.help = false;
        let _ = library::open_detail(&mut app, show());
        assert!(!app.undisturbed());
    }

    #[tokio::test]
    async fn kura_pages_do_not_open_without_a_server() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::Settings;
        let _ = app.update(Message::Navigate(Page::KuraDiscover));
        assert_eq!(app.page, Page::Settings);

        app.auth.kura = Some(musubi_core::domain::KuraAccount {
            name: "eden".to_owned(),
            admin: false,
        });
        let _ = app.update(Message::Navigate(Page::KuraDiscover));
        assert_eq!(app.page, Page::KuraDiscover);
    }

    #[test]
    fn number_shortcuts_switch_pages_and_ignore_zero() {
        let two = press(Key::Character("2".into()), keyboard::Modifiers::CTRL);
        assert!(matches!(two, Some(Message::Navigate(Page::Library))));
        assert!(press(Key::Character("0".into()), keyboard::Modifiers::CTRL).is_none());
        let seven = press(Key::Character("7".into()), keyboard::Modifiers::CTRL);
        assert!(matches!(seven, Some(Message::Navigate(Page::Profile))));
        let eight = press(Key::Character("8".into()), keyboard::Modifiers::CTRL);
        assert!(matches!(eight, Some(Message::Navigate(Page::Search))));
        let nine = press(Key::Character("9".into()), keyboard::Modifiers::CTRL);
        assert!(matches!(nine, Some(Message::Navigate(Page::KuraDiscover))));
        assert!(press(Key::Character("2".into()), keyboard::Modifiers::empty()).is_none());
    }

    #[test]
    fn a_text_field_does_not_swallow_the_page_shortcuts() {
        let pressed = |modifiers| {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Character("9".into()),
                modified_key: Key::Character("9".into()),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Digit9),
                location: keyboard::Location::Standard,
                modifiers,
                text: Some("9".into()),
                repeat: false,
            })
        };
        use iced::event::Status;
        let ctrl = keyboard::Modifiers::CTRL;
        let taken = on_taken_key(pressed(ctrl), Status::Captured);
        assert!(matches!(taken, Some(Message::Navigate(Page::KuraDiscover))));
        // The others already arrive through the usual way.
        assert!(on_taken_key(pressed(ctrl), Status::Ignored).is_none());
        let plain = pressed(keyboard::Modifiers::empty());
        assert!(on_taken_key(plain, Status::Captured).is_none());
    }
}
