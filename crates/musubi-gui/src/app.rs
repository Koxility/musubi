//! Hauptzustand: verbindet Seiten, Kern, Tastenkürzel und Dialoge.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use iced::animation::Easing;
use iced::keyboard::{self, Key, key::Named};
use iced::widget::image::Handle;
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Space, button, column, container, row, stack, text};
use iced::{Animation, Center, Color, Element, Fill, Subscription, Task, Theme};
use musubi_core::domain::MediaKind;
use musubi_core::{AuthStatus, Config, Core, CoreEvent, PlayerCommand, Service};
use tokio::sync::broadcast;

use crate::icons::Icon;
use crate::images::{ImageCache, ImageKey};
use crate::ui;
use crate::{
    anilist, downloads, finished, home, kura, library, logo, mapping, profile, settings, setup,
    sync, theme, updates, video, whats_new, window,
};

const TOAST_SECONDS: u64 = 5;
/// Version dieses Builds.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Git-Stand dieses Builds, gesetzt von `build.rs`.
pub const COMMIT: &str = env!("MUSUBI_COMMIT");
/// Width of the navigation rail.
/// Kura's `--rail`.
const RAIL_WIDTH: f32 = 208.0;
const NAV_ICON: f32 = 16.0;
const MENU_ICON: f32 = 18.0;
/// Width of what is left of a hidden rail: the menu button and the rail's side padding.
const RAIL_HIDDEN: f32 = MENU_ICON * 1.8 + 2.0 * theme::S2;
const SEEK_STEP: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Library,
    AniList,
    Mapping,
    Sync,
    Settings,
    Profile,
    Downloads,
    KuraDiscover,
    KuraCalendar,
    KuraRequests,
}

impl Page {
    /// Whether the page only exists while a Kura server is connected.
    fn needs_kura(self) -> bool {
        matches!(
            self,
            Self::KuraDiscover | Self::KuraCalendar | Self::KuraRequests
        )
    }
}

/// Order of the shortcuts Ctrl+1 to Ctrl+9. New pages go at the end, so the shortcuts
/// people know stay the same. Pages after the ninth have none.
const NAVIGATION: [(Page, &str); 11] = [
    (Page::Home, "Home"),
    (Page::Library, "Library"),
    (Page::AniList, "AniList"),
    (Page::Mapping, "Mapping"),
    (Page::Sync, "Sync"),
    (Page::Settings, "Settings"),
    (Page::Profile, "Profile"),
    (Page::Downloads, "Downloads"),
    (Page::KuraDiscover, "Discover"),
    (Page::KuraCalendar, "Calendar"),
    (Page::KuraRequests, "Requests"),
];

/// A group of the sidebar: name, cord colour and its pages.
type RailGroup = (&'static str, Color, &'static [(Page, Icon)]);

/// The sidebar in groups, each with its cord colour. The one for Kura only shows while a
/// server is connected.
const RAIL: [RailGroup; 5] = [
    (
        "Watch",
        theme::WATCH,
        &[(Page::Home, Icon::Home), (Page::Library, Icon::Library)],
    ),
    (
        "Track",
        theme::TRACK,
        &[(Page::AniList, Icon::List), (Page::Profile, Icon::Profile)],
    ),
    (
        "Kura",
        theme::KURA,
        &[
            (Page::KuraDiscover, Icon::Search),
            (Page::KuraCalendar, Icon::Calendar),
            (Page::KuraRequests, Icon::Inbox),
        ],
    ),
    ("Offline", theme::TEXT, &[(Page::Downloads, Icon::Download)]),
    (
        "Connect",
        theme::TEXT,
        &[(Page::Mapping, Icon::Link), (Page::Sync, Icon::Sync)],
    ),
];

const SHORTCUTS: [(&str, &str); 13] = [
    ("Ctrl+1 to 9", "Switch page"),
    ("Ctrl+B", "Show or hide the sidebar"),
    ("Ctrl+R", "Refresh"),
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
    ToggleSidebar,
    /// A frame of a running animation.
    Frame(Instant),
    Core(CoreEvent),
    ImageLoaded(ImageKey, Result<Handle, String>),
    Notify(Result<(), String>),
    Home(home::Msg),
    Library(library::Msg),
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
    pub auth: AuthStatus,
    pub config: Config,
    pub images: ImageCache,
    pub home: home::State,
    pub library: library::State,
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
    /// Whether the navigation rail is shown; animates its width.
    rail: Animation<bool>,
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
            "b" => Some(Message::ToggleSidebar),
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
        let mut app = Self {
            page,
            whats_new: whats_new::State::default(),
            setup,
            window: None,
            video: video::State::default(),
            video_link: video.clone(),
            images: ImageCache::default(),
            home: home::State::default(),
            library: library::State::default(),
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
            rail: Animation::new(!config.ui.sidebar_collapsed)
                .duration(theme::MOTION)
                .easing(Easing::EaseOutCubic),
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
            window::subscription(),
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
        self.rail.is_animating(self.frame)
            || self.images.fading()
            || home::gliding(&self.home)
            || self.frame.saturating_duration_since(self.view_changed_at) < theme::FADE
    }

    /// Starts the fade-in of a view that just became visible.
    fn fade_view(&mut self) {
        self.frame = Instant::now();
        self.view_changed_at = self.frame;
    }

    fn load_everything(&mut self) -> Task<Message> {
        Task::batch([
            home::load(self),
            library::load(self),
            library::load_libraries(self),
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
            CoreEvent::DownloadsChanged => return downloads::load(self),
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
        self.page = page;
        self.nav_generation += 1;
        self.view_changed();
        self.library.detail = None;
        self.anilist.close_modal();
        self.mapping.close_modal();
        self.kura.close_modal();
        self.help = false;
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
            Page::Downloads => downloads::load(self),
            Page::KuraDiscover => Task::batch([
                kura::load(self, false),
                iced::widget::operation::focus(ui::KURA_SEARCH),
            ]),
            Page::KuraCalendar | Page::KuraRequests => kura::load(self, false),
            Page::AniList | Page::Settings => Task::none(),
        }
    }

    fn on_escape(&mut self) -> Task<Message> {
        if self.help {
            self.help = false;
        } else if whats_new::close(self)
            || self.updates.close_modal()
            || self.anilist.close_modal()
            || self.mapping.close_modal()
            || self.finished.close_modal()
            || self.kura.close_modal()
            || (self.page == Page::KuraDiscover && self.kura.clear_search())
        {
        } else if matches!(self.page, Page::Home | Page::Library | Page::Downloads) {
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
            Message::Navigate(page) => return self.navigate(page),
            Message::Refresh => {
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
                return kura::tick(self);
            }
            Message::Escape if self.video.is_active() => {
                return video::update(self, video::Msg::Stop);
            }
            Message::Escape => return self.on_escape(),
            Message::ToggleHelp => self.help = !self.help,
            Message::ToggleSidebar => {
                let shown = !self.rail.value();
                self.frame = Instant::now();
                self.rail.go_mut(shown, self.frame);
                self.remember(|config| config.ui.sidebar_collapsed = !shown);
            }
            Message::Frame(at) => {
                let dt = at.saturating_duration_since(self.frame);
                self.frame = at;
                self.images.tick(at);
                return home::frame(self, dt);
            }
            Message::Core(event) => return self.on_core_event(event),
            Message::ImageLoaded(key, result) => self.images.loaded(key, result),
            Message::Notify(result) => self.report(result),
            Message::Home(msg) => return home::update(self, msg),
            Message::Library(msg) => return library::update(self, msg),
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
            Message::WhatsNew(msg) => return whats_new::update(self, msg),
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

    fn label(page: Page) -> &'static str {
        NAVIGATION
            .iter()
            .find(|(p, _)| *p == page)
            .map_or("", |(_, label)| label)
    }

    fn nav_item(&self, page: Page, glyph: Icon, cord: Color) -> Element<'_, Message> {
        let active = self.page == page;
        let tint = if active { theme::TEXT } else { theme::TEXT_2 };
        // The narrow bar on the left shows the active page in the colour of its group.
        let marker = container(Space::new())
            .width(3)
            .height(theme::S4)
            .style(theme::solid(
                if active { cord } else { Color::TRANSPARENT },
                theme::PILL,
            ));
        button(
            row![
                marker,
                ui::icon(glyph, NAV_ICON, tint),
                text(Self::label(page))
                    .size(theme::T_SMALL)
                    .font(theme::MEDIUM),
            ]
            .spacing(theme::S3)
            .align_y(Center),
        )
        .width(Fill)
        .padding(iced::Padding {
            top: theme::S2,
            right: theme::S3,
            bottom: theme::S2,
            left: 0.0,
        })
        .style(theme::nav_button(active))
        .on_press(Message::Navigate(page))
        .into()
    }

    fn account_line<'a>(
        service: &'a str,
        user: Option<&'a str>,
        cord: Color,
    ) -> Element<'a, Message> {
        row![
            container(Space::new())
                .width(6)
                .height(6)
                .style(theme::solid(
                    if user.is_some() { cord } else { theme::TEXT_3 },
                    3.0,
                )),
            text(ui::ellipsize(user.unwrap_or(service), 22))
                .size(theme::T_LABEL)
                .color(if user.is_some() {
                    theme::TEXT_2
                } else {
                    theme::TEXT_3
                }),
        ]
        .spacing(theme::S2)
        .align_y(Center)
        .into()
    }

    fn menu_button(&self) -> Element<'_, Message> {
        ui::icon_button(
            Icon::Menu,
            MENU_ICON,
            theme::TEXT_2,
            Some(Message::ToggleSidebar),
            if self.rail.value() {
                "Hide sidebar (Ctrl+B)"
            } else {
                "Show sidebar (Ctrl+B)"
            },
            theme::quiet,
        )
    }

    fn navigation(&self) -> Element<'_, Message> {
        let brand = row![
            self.menu_button(),
            logo::mark(28.0),
            text("Musubi")
                .size(theme::T_SECTION)
                .font(theme::DISPLAY)
                .color(theme::TEXT),
        ]
        .spacing(theme::S3)
        .align_y(Center);
        let mut groups = column![].spacing(theme::S5);
        for (name, cord, pages) in RAIL {
            if self.auth.kura.is_none() && pages.iter().any(|(page, _)| page.needs_kura()) {
                continue;
            }
            let items = pages
                .iter()
                .map(|(page, glyph)| self.nav_item(*page, *glyph, cord));
            groups = groups.push(
                column![
                    container(
                        text(name)
                            .size(theme::T_LABEL)
                            .font(theme::MEDIUM)
                            .color(theme::TEXT_3)
                    )
                    .padding(iced::padding::left(theme::S4 - 1.0)),
                    column(items).spacing(2),
                ]
                .spacing(theme::S2),
            );
        }
        let matching: Element<'_, Message> = match self.mapping.progress() {
            Some((done, total)) => container(
                column![
                    ui::muted(format!("Matching {done} of {total}")),
                    ui::bar(done as f32 / total.max(1) as f32, theme::TRACK, 3.0),
                ]
                .spacing(6),
            )
            .padding([0.0, theme::S4])
            .into(),
            None => Space::new().into(),
        };
        // Shows which build runs, e.g. whether the launcher still opens an old binary.
        let version = text(format!("v{VERSION} · {COMMIT}"))
            .size(theme::T_CAPTION)
            .font(theme::MONO)
            .color(theme::TEXT_3);
        let mut footer =
            column![
                Self::account_line("Jellyfin", self.auth.jellyfin_user.as_deref(), theme::WATCH),
                Self::account_line("AniList", self.auth.anilist_user.as_deref(), theme::TRACK),
            ]
            .push(self.auth.kura.as_ref().map(|account| {
                Self::account_line("Kura", Some(account.name.as_str()), theme::KURA)
            }))
            .push(version)
            .spacing(6)
            .padding([0.0, theme::S4]);
        // Directly under the version, and only when a newer one is out.
        if let Some(badge) = updates::badge(&self.updates) {
            footer = footer.push(badge);
        }
        let rail = container(
            column![
                container(brand).padding(iced::Padding {
                    top: theme::S2,
                    right: 0.0,
                    bottom: theme::S3,
                    // The menu button keeps its place when the rail hides.
                    left: 0.0,
                }),
                // In a low window the groups scroll, and Settings below them stays in reach.
                ui::scroll(groups),
                matching,
                self.nav_item(Page::Settings, Icon::Settings, theme::TEXT),
                ui::divider(),
                footer,
            ]
            .spacing(theme::S4),
        )
        .padding(iced::Padding {
            top: theme::S4,
            right: theme::S2,
            bottom: theme::S4,
            left: theme::S2,
        })
        .width(RAIL_WIDTH)
        .height(Fill)
        .style(theme::rail);
        // Hidden, only the menu button is left. On the way there the full rail slides out
        // of a narrowing window, so nothing reflows.
        let rail: Element<'_, Message> = if self.rail.value() || self.rail.is_animating(self.frame)
        {
            container(rail)
                .width(self.rail.interpolate(RAIL_HIDDEN, RAIL_WIDTH, self.frame))
                .clip(true)
                .into()
        } else {
            container(self.menu_button())
                .padding(iced::Padding {
                    // Where the button sits in the open rail: centred on the logo.
                    top: theme::S4 + theme::S2 + 3.0,
                    right: theme::S2,
                    bottom: theme::S4,
                    left: theme::S2,
                })
                .width(RAIL_HIDDEN)
                .height(Fill)
                .style(theme::rail)
                .into()
        };
        row![
            rail,
            container(Space::new())
                .width(1)
                .height(Fill)
                .style(theme::line)
        ]
        .into()
    }

    /// Ob die Detailansicht zur aktuellen Seite gehört.
    fn shows_detail(&self) -> bool {
        self.library
            .detail
            .as_ref()
            .is_some_and(|d| d.origin == self.page && d.opened_at == self.nav_generation)
    }

    /// The current page. Iced keeps widget state such as the scroll position as long as the
    /// same widget type sits in the same place. So the nesting depth changes with every view
    /// change, and the new view is sure to start fresh and at the top. A veil in the page
    /// colour lies over it and clears while the view fades in; it is always there, because
    /// adding and removing it would itself reset the page's state.
    fn page_view(&self) -> Element<'_, Message> {
        let content = self.page_content();
        let content = if self.view_epoch.is_multiple_of(2) {
            content
        } else {
            // A column, not a container: containers pass their content's state through and
            // add no depth.
            column![content].width(Fill).height(Fill).into()
        };
        let veil = 1.0 - theme::fade_in(self.frame.saturating_duration_since(self.view_changed_at));
        stack![
            container(content).width(Fill).height(Fill),
            container(Space::new())
                .width(Fill)
                .height(Fill)
                .style(theme::veil(veil))
        ]
        .into()
    }

    fn page_content(&self) -> Element<'_, Message> {
        match self.page {
            Page::Home | Page::Library | Page::AniList | Page::Downloads if self.shows_detail() => {
                library::detail_view(self)
            }
            Page::Home => home::view(self),
            Page::Library => library::view(self),
            Page::AniList => anilist::view(self),
            Page::Mapping => mapping::view(self),
            Page::Sync => sync::view(self),
            Page::Settings => settings::view(self),
            Page::Profile => profile::view(self),
            Page::Downloads => downloads::view(self),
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
        let shell = row![
            self.navigation(),
            container(self.page_view()).width(Fill).height(Fill)
        ]
        .align_y(Center);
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
mod tests {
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
    use musubi_core::{CoreOptions, Paths};

    async fn app(dir: &std::path::Path) -> App {
        let core = Core::open(Paths::under(dir).unwrap(), CoreOptions::default())
            .await
            .unwrap();
        App::boot(core, None, false).0
    }

    #[tokio::test]
    async fn hiding_the_sidebar_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        assert!(app.rail.value());

        let _ = app.update(Message::ToggleSidebar);

        assert!(!app.rail.value());
        assert!(app.animating());
        assert!(app.core.config().ui.sidebar_collapsed);
        let again = App::boot(app.core.clone(), None, false).0;
        assert!(!again.rail.value());
        assert!(!again.rail.is_animating(again.frame));
    }

    fn show() -> LibraryItem {
        LibraryItem {
            id: "s1".into(),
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
            let scrollable = Tree::new(ui::scroll::<Message>(text("")));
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
            if tree.tag == Tree::new(ui::scroll::<Message>(text(""))).tag {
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
        let scrolled = |to| Message::Library(library::Msg::Scrolled(to));
        let _ = app.update(scrolled(at(ui::PAGE_SCROLL, 900.0)));

        let _ = library::open_detail(&mut app, show());
        let _ = app.update(scrolled(at(ui::DETAIL_SCROLL, 300.0)));
        let _ = app.update(Message::Escape);
        assert_eq!(app.scroll[ui::PAGE_SCROLL].y, 900.0);

        // Another title starts at the top, whatever was read in the last one.
        let _ = library::open_detail(&mut app, show());
        assert!(!app.scroll.contains_key(ui::DETAIL_SCROLL));

        // A click in the sidebar starts over.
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
        assert!(matches!(eight, Some(Message::Navigate(Page::Downloads))));
        let nine = press(Key::Character("9".into()), keyboard::Modifiers::CTRL);
        assert!(matches!(nine, Some(Message::Navigate(Page::KuraDiscover))));
        assert!(press(Key::Character("2".into()), keyboard::Modifiers::empty()).is_none());
    }
}
