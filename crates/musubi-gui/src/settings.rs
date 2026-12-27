//! Logins and settings.

use iced::widget::{column, container, row, slider, text};
use iced::{Center, Element, Fill, Task};
use musubi_core::domain::{KuraAccount, SegmentKind};
use musubi_core::{BannerSource, Config, PlayerConfig, Service, SkipMode};

use crate::anilist_login::{self, Outcome};
use crate::app::{App, COMMIT, Message, VERSION};
use crate::{
    downloads, hero, logo, motion, quick_connect, setup, theme, ui, updates, whats_new, window,
};

/// Whoever answers the online lookup of skip times.
const SKIP_TIMES_URL: &str = "https://theintrodb.org";
/// Widest the settings get, so a line stays short enough to read.
const PAGE_WIDTH: f32 = 800.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    General,
    Accounts,
    Playback,
    Home,
    Downloads,
    About,
}

impl Tab {
    const ALL: [Self; 6] = [
        Self::General,
        Self::Accounts,
        Self::Playback,
        Self::Home,
        Self::Downloads,
        Self::About,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Accounts => "Accounts",
            Self::Playback => "Playback",
            Self::Home => "Home",
            Self::Downloads => "Downloads",
            Self::About => "About",
        }
    }
}

#[derive(Default)]
pub struct State {
    tab: Tab,
    url: String,
    user: String,
    password: String,
    api_key: String,
    kura_url: String,
    kura_key: String,
    /// The connected account whose login is being changed.
    changing: Option<Service>,
    /// The Kura key is being checked.
    kura_busy: bool,
    quick: quick_connect::State,
    anilist: anilist_login::State,
    auto_sync: bool,
    threshold: f64,
    ask_for_score: bool,
    keep_running: bool,
    reduce_motion: bool,
    banner: BannerSource,
    banner_trailers: bool,
    autostart: bool,
    player: PlayerConfig,
    notify: bool,
    notify_on_server: bool,
}

impl State {
    /// Opens the page at this tab.
    pub fn show(&mut self, tab: Tab) {
        self.tab = tab;
    }

    #[cfg(test)]
    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn new(config: &Config, autostart: bool) -> Self {
        let mut state = Self {
            autostart,
            ..Self::default()
        };
        state.reload(config);
        state
    }

    /// Takes over the config. Passwords that were not saved are not kept.
    pub fn reload(&mut self, config: &Config) {
        self.url = config.jellyfin.url.clone().unwrap_or_default();
        self.password.clear();
        self.api_key.clear();
        self.kura_url = config.kura.url.clone().unwrap_or_default();
        self.kura_key.clear();
        self.anilist.reload(config);
        self.auto_sync = config.sync.auto_sync;
        self.threshold = config.sync.watched_threshold * 100.0;
        self.ask_for_score = config.sync.ask_for_score;
        self.keep_running = config.ui.keep_running;
        self.reduce_motion = config.ui.reduce_motion;
        self.banner = config.ui.banner.clone();
        self.banner_trailers = config.ui.banner_trailers;
        self.player = config.player;
        self.notify = config.notifications.new_episodes;
        self.notify_on_server = config.notifications.on_server;
    }

    fn apply(&self, config: &mut Config) {
        config.sync.auto_sync = self.auto_sync;
        config.sync.watched_threshold = self.threshold / 100.0;
        config.sync.ask_for_score = self.ask_for_score;
        config.ui.keep_running = self.keep_running;
        config.ui.reduce_motion = self.reduce_motion;
        config.ui.banner = self.banner.clone();
        config.ui.banner_trailers = self.banner_trailers;
        config.player = self.player;
        config.notifications.new_episodes = self.notify;
        config.notifications.on_server = self.notify_on_server;
        config.anilist.client_id = self.anilist.own_client_id();
    }
}

#[derive(Debug, Clone)]
pub enum Edit {
    Url(String),
    User(String),
    Password(String),
    ApiKey(String),
    KuraUrl(String),
    KuraKey(String),
    AutoSync(bool),
    Threshold(f64),
    Autoplay(bool),
    AskForScore(bool),
    KeepRunning(bool),
    ReduceMotion(bool),
    Banner(BannerSource),
    BannerTrailers(bool),
    Autostart(bool),
    Notify(bool),
    NotifyOnServer(bool),
    Skip(SegmentKind, SkipMode),
    SkipTimesOnline(bool),
}

impl Edit {
    /// Whether the change counts at once. Logins wait for their button, and the slider for
    /// the pointer to let go.
    fn saves(&self) -> bool {
        !matches!(
            self,
            Self::Url(_)
                | Self::User(_)
                | Self::Password(_)
                | Self::ApiKey(_)
                | Self::KuraUrl(_)
                | Self::KuraKey(_)
                | Self::Threshold(_)
        )
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    Edit(Edit),
    /// Shows the login of a connected account again, or puts it away.
    Change(Option<Service>),
    LoginJellyfin,
    Quick(quick_connect::Msg),
    AniList(anilist_login::Msg),
    LogoutJellyfin,
    LogoutAniList,
    ConnectKura,
    DisconnectKura,
    KuraConnected(Result<KuraAccount, String>),
    KuraDisconnected(Result<(), String>),
    LoggedIn(Result<String, String>),
    Save,
    RunSetup,
    OpenSkipTimes,
}

fn logged_in(result: Result<String, String>) -> Message {
    Message::Settings(Msg::LoggedIn(result))
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let core = app.core.clone();
    match msg {
        Msg::Tab(tab) => {
            app.settings.tab = tab;
            app.view_changed();
            if tab == Tab::Downloads {
                return downloads::load(app);
            }
        }
        Msg::Edit(edit) => {
            let saves = edit.saves();
            let s = &mut app.settings;
            match edit {
                Edit::Url(v) => s.url = v,
                Edit::User(v) => s.user = v,
                Edit::Password(v) => s.password = v,
                Edit::ApiKey(v) => s.api_key = v,
                Edit::KuraUrl(v) => s.kura_url = v,
                Edit::KuraKey(v) => s.kura_key = v,
                Edit::AutoSync(v) => s.auto_sync = v,
                Edit::Threshold(v) => s.threshold = v,
                Edit::ReduceMotion(v) => s.reduce_motion = v,
                Edit::Banner(v) => s.banner = v,
                Edit::BannerTrailers(v) => s.banner_trailers = v,
                Edit::Autoplay(v) => s.player.autoplay_next = v,
                Edit::AskForScore(v) => s.ask_for_score = v,
                Edit::KeepRunning(v) => s.keep_running = v,
                Edit::Autostart(v) => s.autostart = v,
                Edit::Notify(v) => s.notify = v,
                Edit::NotifyOnServer(v) => s.notify_on_server = v,
                Edit::Skip(kind, mode) => *s.player.skip_mode_mut(kind) = mode,
                Edit::SkipTimesOnline(v) => s.player.skip_times_online = v,
            }
            if saves {
                return save(app);
            }
        }
        Msg::Change(service) => app.settings.changing = service,
        Msg::LoginJellyfin => {
            let s = &mut app.settings;
            if s.url.trim().is_empty() || s.user.trim().is_empty() {
                app.toast("Server URL and username are required.", false);
                return Task::none();
            }
            let credentials = setup::JellyfinLogin {
                url: s.url.trim().to_owned(),
                user: s.user.trim().to_owned(),
                password: std::mem::take(&mut s.password),
                api_key: std::mem::take(&mut s.api_key),
            };
            return ui::perform(credentials.run(core), logged_in);
        }
        Msg::Quick(msg) => {
            let s = &mut app.settings;
            let (task, outcome) = quick_connect::update(&mut s.quick, &core, &s.url, msg);
            let task = task.map(|m| Message::Settings(Msg::Quick(m)));
            return match outcome {
                Outcome::Nothing => task,
                Outcome::LoggedIn(name) => Task::batch([task, Task::done(logged_in(Ok(name)))]),
                Outcome::Failed(error) => {
                    app.toast(error, false);
                    task
                }
            };
        }
        Msg::AniList(msg) => {
            let (task, outcome) = anilist_login::update(&mut app.settings.anilist, &core, msg);
            let task = task.map(|m| Message::Settings(Msg::AniList(m)));
            return match outcome {
                Outcome::Nothing => task,
                Outcome::LoggedIn(name) => Task::batch([task, Task::done(logged_in(Ok(name)))]),
                Outcome::Failed(error) => {
                    app.toast(error, false);
                    task
                }
            };
        }
        Msg::LogoutJellyfin => {
            return ui::perform(
                async move {
                    core.logout_jellyfin().await?;
                    Ok("logged out".to_owned())
                },
                logged_in,
            );
        }
        Msg::LogoutAniList => {
            return ui::perform(
                async move {
                    core.logout_anilist().await?;
                    Ok("logged out".to_owned())
                },
                logged_in,
            );
        }
        Msg::ConnectKura => {
            let s = &mut app.settings;
            if s.kura_busy {
                return Task::none();
            }
            if s.kura_url.trim().is_empty() || s.kura_key.trim().is_empty() {
                app.toast("Kura's address and an API key are required.", false);
                return Task::none();
            }
            s.kura_busy = true;
            let (url, key) = (s.kura_url.clone(), s.kura_key.clone().into());
            return ui::perform(
                async move { core.connect_kura(&url, &key).await },
                |result| Message::Settings(Msg::KuraConnected(result)),
            );
        }
        Msg::KuraConnected(result) => {
            app.settings.kura_busy = false;
            match result {
                Ok(account) => {
                    kura_changed(app);
                    app.toast(format!("Connected to Kura as {}", account.name), true);
                }
                Err(error) => app.toast(error, false),
            }
        }
        Msg::DisconnectKura => {
            return ui::perform(async move { core.disconnect_kura().await }, |result| {
                Message::Settings(Msg::KuraDisconnected(result))
            });
        }
        Msg::KuraDisconnected(result) => {
            kura_changed(app);
            app.report(result);
        }
        Msg::LoggedIn(Ok(name)) => {
            app.settings.changing = None;
            app.toast(format!("Done: {name}"), true);
            return app.after_auth_change();
        }
        Msg::LoggedIn(Err(error)) => app.toast(error, false),
        Msg::Save => return save(app),
        Msg::OpenSkipTimes => {
            if open::that_detached(SKIP_TIMES_URL).is_err() {
                app.toast(format!("Could not open {SKIP_TIMES_URL}"), false);
            }
        }
        Msg::RunSetup => app.setup = Some(setup::State::new(&app.config, &app.auth)),
    }
    Task::none()
}

/// Writes the settings as they are on screen. Every change does this at once.
fn save(app: &mut App) -> Task<Message> {
    let core = app.core.clone();
    let autostart = app.settings.autostart;
    let result = core
        .update_config(|c| app.settings.apply(c))
        .and_then(|()| {
            if core.autostart() == autostart {
                Ok(())
            } else {
                core.set_autostart(autostart)
            }
        });
    if let Err(error) = result {
        app.toast(format!("Could not save that setting: {error}"), false);
        // What is on screen has to be what counts.
        app.settings.autostart = core.autostart();
        app.settings.reload(&core.config());
        return Task::none();
    }
    let before = std::mem::replace(&mut app.config, core.config());
    motion::set_reduced(app.config.ui.reduce_motion);
    let mut tasks = Vec::new();
    if app.config.ui.keep_running != before.ui.keep_running {
        tasks.push(window::update_tray(app));
    }
    // Another library means other titles.
    if app.config.ui.banner != before.ui.banner {
        tasks.push(hero::load(app));
    }
    Task::batch(tasks)
}

/// Takes over a new or removed Kura login. Other settings that are not saved yet stay as
/// they are on screen.
pub fn kura_changed(app: &mut App) {
    app.auth = app.core.auth_status();
    app.config = app.core.config();
    app.settings.kura_url = app.config.kura.url.clone().unwrap_or_default();
    app.settings.kura_key.clear();
    app.settings.changing = None;
    app.kura.reset();
}

/// Head of a section: the name on the left, the connection state on the right in the
/// cord colour.
fn service_head<'a>(
    name: &'a str,
    connected: bool,
    detail: String,
    cord: iced::Color,
) -> Element<'a, Msg> {
    row![
        text(name).size(theme::T_SECTION).font(theme::SEMIBOLD),
        ui::tag(
            if connected {
                "Connected"
            } else {
                "Not connected"
            },
            if connected { cord } else { theme::TEXT_2 }
        ),
        ui::muted(detail),
    ]
    .spacing(theme::S3)
    .align_y(Center)
    .into()
}

/// A connected account needs no form, only what can be done with it.
fn connected<'a>(head: Element<'a, Msg>, service: Service, log_out: Msg) -> Element<'a, Msg> {
    let leave = if service == Service::Kura {
        "Disconnect"
    } else {
        "Log out"
    };
    column![
        head,
        row![
            ui::secondary("Change login", Msg::Change(Some(service))),
            ui::quiet(leave, log_out),
        ]
        .spacing(theme::S2),
    ]
    .spacing(theme::S4)
    .into()
}

/// Whether the card of this account shows its form.
fn shows_form(s: &State, service: Service, is_connected: bool) -> bool {
    !is_connected || s.changing == Some(service)
}

/// Puts the form of a connected account away again.
fn keep<'a>(is_connected: bool) -> Option<Element<'a, Msg>> {
    is_connected.then(|| ui::quiet("Cancel", Msg::Change(None)))
}

fn half<'a>(field: Element<'a, Msg>) -> Element<'a, Msg> {
    container(field).width(Fill).into()
}

/// What the player does with intros, recaps and credits, one row of choices each.
fn skipping(player: &PlayerConfig) -> Element<'_, Msg> {
    let line = |name: &'static str, kind| {
        let choices = [
            ("Off", SkipMode::Off),
            ("Show a button", SkipMode::Button),
            ("Skip automatically", SkipMode::Auto),
        ]
        .map(|(label, mode)| {
            let active = player.skip_mode(kind) == mode;
            ui::chip(
                label,
                active,
                Msg::Edit(Edit::Skip(kind, mode)),
                theme::TEXT,
            )
        });
        row![
            text(name).size(theme::T_BODY).width(90),
            row(choices).spacing(theme::S2),
        ]
        .align_y(Center)
        .into()
    };
    let content = column![
        column([
            line("Intro", SegmentKind::Intro),
            line("Recap", SegmentKind::Recap),
            line("Credits", SegmentKind::Outro),
        ])
        .spacing(theme::S2),
        ui::setting(
            "Look up missing times online",
            None,
            player.skip_times_online,
            |v| Msg::Edit(Edit::SkipTimesOnline(v))
        ),
        row![
            ui::muted("Asks TheIntroDB for the series, season and episode you play."),
            ui::quiet("theintrodb.org", Msg::OpenSkipTimes),
        ]
        .spacing(theme::S2)
        .align_y(Center),
    ]
    .spacing(theme::S3);
    ui::setting_group(
        "Intros, recaps and credits",
        Some(
            "The times come from your Jellyfin server (10.10 or newer), where a plugin such as \
             Intro Skipper detects them.",
        ),
        content,
    )
}

/// Version and git commit of this build, so bug reports are unambiguous, and the update
/// button next to them.
fn about(app: &App) -> Element<'_, Message> {
    let fact = |name: &'static str, value: &'static str| {
        row![
            ui::muted(name),
            text(value)
                .size(theme::T_SMALL)
                .font(theme::MONO)
                .color(theme::TEXT),
        ]
        .spacing(6)
        .align_y(Center)
    };
    column![
        row![
            logo::mark(56.0),
            column![
                text("Musubi").size(theme::T_SECTION).font(theme::DISPLAY),
                ui::muted("Watch on Jellyfin, track on AniList."),
            ]
            .spacing(3),
        ]
        .spacing(theme::S4)
        .align_y(Center),
        row![fact("Version", VERSION), fact("Commit", COMMIT)].spacing(theme::S5),
        column![updates::action(&app.updates)]
            .push(updates::hint(&app.updates))
            .spacing(theme::S2),
        row![
            ui::secondary("What's new", Message::WhatsNew(whats_new::Msg::Open)),
            ui::secondary("Run setup again", Message::Settings(Msg::RunSetup)),
        ]
        .spacing(theme::S2),
    ]
    .spacing(theme::S5)
    .into()
}

fn jellyfin(app: &App) -> Element<'_, Msg> {
    let s = &app.settings;
    let edit = |wrap: fn(String) -> Edit| move |v: String| Msg::Edit(wrap(v));
    let is_connected = app.auth.jellyfin_user.is_some();
    let head = service_head(
        "Jellyfin",
        is_connected,
        setup::jellyfin_status(&app.auth),
        theme::WATCH,
    );
    if !shows_form(s, Service::Jellyfin, is_connected) {
        return connected(head, Service::Jellyfin, Msg::LogoutJellyfin);
    }
    column![
        head,
        ui::field("Server URL", &s.url, edit(Edit::Url)),
        row![
            half(ui::field("Username", &s.user, edit(Edit::User))),
            half(ui::secret_field(
                "Password (never stored)",
                &s.password,
                edit(Edit::Password),
                Some(Msg::LoginJellyfin)
            )),
        ]
        .spacing(theme::S3),
        ui::secret_field(
            "Or an API key instead of the password",
            &s.api_key,
            edit(Edit::ApiKey),
            None
        ),
        row![ui::primary("Log in to Jellyfin", Msg::LoginJellyfin),]
            .push(keep(is_connected))
            .spacing(theme::S2)
            .align_y(Center),
        quick_connect::view(&s.quick).map(Msg::Quick),
    ]
    .spacing(theme::S3)
    .into()
}

fn anilist(app: &App) -> Element<'_, Msg> {
    let is_connected = app.auth.anilist_logged_in;
    let head = service_head(
        "AniList",
        is_connected,
        setup::anilist_status(&app.auth),
        theme::TRACK,
    );
    if !shows_form(&app.settings, Service::AniList, is_connected) {
        return connected(head, Service::AniList, Msg::LogoutAniList);
    }
    column![
        head,
        anilist_login::view(&app.settings.anilist, app.auth.anilist_logged_in).map(Msg::AniList),
    ]
    .push(keep(is_connected))
    .spacing(theme::S3)
    .into()
}

fn kura(app: &App) -> Element<'_, Msg> {
    let s = &app.settings;
    let account = app.auth.kura.as_ref();
    let status = account.map_or_else(String::new, |account| account.name.clone());
    let key_label = if account.is_some() {
        "Kura API key (saved; enter another to replace it)"
    } else {
        "Kura API key"
    };
    let action = if s.kura_busy {
        ui::muted("Checking the key…")
    } else {
        ui::primary("Connect to Kura", Msg::ConnectKura)
    };
    let head = service_head("Kura", account.is_some(), status, theme::KURA);
    if !shows_form(s, Service::Kura, account.is_some()) {
        return connected(head, Service::Kura, Msg::DisconnectKura);
    }
    column![
        head,
        ui::muted(
            "Adds an area with Discover, Calendar and Requests. Create the key in Kura under \
             Settings → User → API keys."
        ),
        ui::field("Kura address", &s.kura_url, |v| Msg::Edit(Edit::KuraUrl(v))),
        ui::secret_field(
            key_label,
            &s.kura_key,
            |v| Msg::Edit(Edit::KuraKey(v)),
            Some(Msg::ConnectKura)
        ),
        row![action]
            .push(keep(account.is_some()))
            .spacing(theme::S2)
            .align_y(Center),
    ]
    .spacing(theme::S3)
    .into()
}

fn sync(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Sync",
        Some("What happens on AniList while you watch."),
        column![
            ui::setting(
                "Update AniList automatically while watching",
                None,
                s.auto_sync,
                |v| Msg::Edit(Edit::AutoSync(v))
            ),
            ui::setting(
                "Ask for a score when I finish a title",
                None,
                s.ask_for_score,
                |v| Msg::Edit(Edit::AskForScore(v))
            ),
            column![
                row![
                    text("Count an episode as watched at")
                        .size(theme::T_BODY)
                        .width(Fill),
                    text(format!("{:.0}%", s.threshold))
                        .size(theme::T_BODY)
                        .font(theme::SEMIBOLD)
                        .color(theme::TEXT),
                ],
                slider(50.0..=100.0, s.threshold, |v| Msg::Edit(Edit::Threshold(v)))
                    .step(1.0)
                    .on_release(Msg::Save)
                    .style(theme::form_slider),
            ]
            .spacing(theme::S2),
        ]
        .spacing(theme::S4),
    )
}

fn player(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Player",
        None,
        column![ui::setting(
            "Play the next episode automatically",
            None,
            s.player.autoplay_next,
            |v| Msg::Edit(Edit::Autoplay(v))
        ),]
        .spacing(theme::S4),
    )
}

fn notifications(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Notifications",
        None,
        column![
            ui::setting(
                "When an episode I am waiting for has aired",
                None,
                s.notify,
                |v| Msg::Edit(Edit::Notify(v))
            ),
            ui::setting(
                "When it is on my Jellyfin server",
                None,
                s.notify_on_server,
                |v| Msg::Edit(Edit::NotifyOnServer(v))
            ),
        ]
        .spacing(theme::S4),
    )
}

fn background(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Background",
        None,
        column![
            ui::setting(
                "Keep running when I close the window",
                Some(
                    "New episodes are announced and downloads go on. The tray icon brings the \
                 window back; without a tray, closing the window ends Musubi."
                ),
                s.keep_running,
                |v| Msg::Edit(Edit::KeepRunning(v))
            ),
            ui::setting(
                "Start with the computer, in the tray",
                None,
                s.autostart,
                |v| Msg::Edit(Edit::Autostart(v))
            ),
        ]
        .spacing(theme::S4),
    )
}

/// The entries of the pick list for the banner that are not a library.
const BANNER_AUTO: &str = "Anime library";
const BANNER_ALL: &str = "All libraries";

fn banner(app: &App) -> Element<'_, Msg> {
    let s = &app.settings;
    let libraries = app.library.libraries();
    let selected = match &s.banner {
        BannerSource::Auto => BANNER_AUTO.to_owned(),
        BannerSource::All => BANNER_ALL.to_owned(),
        // A library that is gone counts as all of them.
        BannerSource::Library(id) => libraries
            .iter()
            .find(|l| l.id == *id)
            .map_or_else(|| BANNER_ALL.to_owned(), |l| l.name.clone()),
    };
    let names: Vec<String> = [BANNER_AUTO, BANNER_ALL]
        .map(str::to_owned)
        .into_iter()
        .chain(libraries.iter().map(|l| l.name.clone()))
        .collect();
    let source = ui::pick(names, Some(selected), move |name| {
        let library = libraries.iter().find(|l| l.name == name);
        Msg::Edit(Edit::Banner(match (name.as_str(), library) {
            (BANNER_AUTO, _) => BannerSource::Auto,
            (_, Some(library)) => BannerSource::Library(library.id.clone()),
            _ => BannerSource::All,
        }))
    });
    ui::setting_group(
        "Banner",
        Some("The large picture on Home shows random titles from your server."),
        column![
            column![ui::label("Titles from"), source].spacing(6),
            ui::setting(
                "Play trailers in the banner",
                Some("Silently, and only where your server has a trailer file."),
                s.banner_trailers,
                |v| Msg::Edit(Edit::BannerTrailers(v))
            ),
        ]
        .spacing(theme::S4),
    )
}

fn motion_group(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Motion",
        None,
        ui::setting(
            "Reduce motion",
            Some("Changes show at once, and the banner waits for you to move on."),
            s.reduce_motion,
            |v| Msg::Edit(Edit::ReduceMotion(v)),
        ),
    )
}

pub fn view(app: &App) -> Element<'_, Message> {
    let s = &app.settings;
    let tabs = ui::tabs(Tab::ALL.map(|tab| (tab.name().to_owned(), tab == s.tab, Msg::Tab(tab))));
    let groups: Vec<Element<'_, Message>> = match s.tab {
        Tab::General => [motion_group(s), notifications(s), background(s)]
            .map(|group| group.map(Message::Settings))
            .into(),
        Tab::Accounts => [jellyfin(app), anilist(app), kura(app)]
            .map(|group| group.map(Message::Settings))
            .into(),
        Tab::Playback => [player(s), skipping(&s.player), sync(s)]
            .map(|group| group.map(Message::Settings))
            .into(),
        Tab::Home => vec![banner(app).map(Message::Settings)],
        Tab::Downloads => vec![downloads::view(app)],
        Tab::About => vec![about(app)],
    };
    let groups = groups
        .into_iter()
        .enumerate()
        .map(|(index, group)| motion::rise(group, index * 2));
    column![
        tabs.map(Message::Settings),
        container(
            column![ui::page_title(s.tab.name())]
                .extend(groups)
                .spacing(theme::S6)
        )
        .max_width(PAGE_WIDTH),
    ]
    .spacing(theme::S5)
    .padding(iced::Padding {
        top: 0.0,
        right: ui::PAGE_PADDING,
        bottom: theme::S7,
        left: ui::PAGE_PADDING,
    })
    .into()
}
