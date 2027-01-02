//! Logins and settings.

use iced::widget::{column, container, row, slider, text};
use iced::{Center, Element, Fill, Task};
use musubi_core::domain::{ItemKind, KuraAccount, SegmentKind, format_size};
use musubi_core::{
    BannerSource, Config, PlayerConfig, Service, SkipMode, SubtitleSize, SubtitleStyle,
};

use crate::anilist_login::{self, Outcome};
use crate::app::{App, COMMIT, Message, Page, VERSION};
use crate::icons::Icon;
use crate::{
    downloads, hero, motion, quick_connect, setup, sync, theme, ui, updates, whats_new, window,
};

/// Whoever answers the online lookup of skip times.
const SKIP_TIMES_URL: &str = "https://theintrodb.org";
/// Width of a pick list.
const PICK_WIDTH: f32 = 384.0;
/// Widest a login form gets.
const FORM_WIDTH: f32 = 560.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Overview,
    General,
    Home,
    Playback,
    Downloads,
    Jellyfin,
    AniList,
    Kura,
}

/// The tabs as the panel on the left lists them.
pub const GROUPS: [(Option<&str>, &[Tab]); 4] = [
    (None, &[Tab::Overview]),
    (Some("App"), &[Tab::General, Tab::Home]),
    (Some("Watching"), &[Tab::Playback, Tab::Downloads]),
    (Some("Accounts"), &[Tab::Jellyfin, Tab::AniList, Tab::Kura]),
];

impl Tab {
    pub fn name(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::General => "General",
            Self::Home => "Home",
            Self::Playback => "Playback",
            Self::Downloads => "Downloads",
            Self::Jellyfin => "Jellyfin",
            Self::AniList => "AniList",
            Self::Kura => "Kura",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Overview => Icon::Dashboard,
            Self::General => Icon::Filter,
            Self::Home => Icon::Home,
            Self::Playback => Icon::Playback,
            Self::Downloads => Icon::Download,
            Self::Jellyfin => Icon::Server,
            Self::AniList => Icon::List,
            Self::Kura => Icon::Kura,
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
    SubtitleSize(SubtitleSize),
    SubtitleStyle(SubtitleStyle),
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
            let shown = app.show_part(Page::Settings);
            if tab == Tab::Downloads {
                return Task::batch([shown, downloads::load(app)]);
            }
            return shown;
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
                Edit::SubtitleSize(v) => s.player.subtitle_size = v,
                Edit::SubtitleStyle(v) => s.player.subtitle_style = v,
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

/// Card of an account: its state at the top right.
fn account<'a>(
    is_connected: bool,
    user: String,
    content: impl Into<Element<'a, Msg>>,
) -> Element<'a, Msg> {
    let state = if is_connected {
        ui::tag("Connected", theme::OK)
    } else {
        ui::tag("Not connected", theme::TEXT_2)
    };
    let name = if is_connected {
        user
    } else {
        "Log in".to_owned()
    };
    ui::panel(name, None, Some(state), content)
}

/// A connected account needs no form, only what can be done with it.
fn connected<'a>(service: Service, log_out: Msg) -> Element<'a, Msg> {
    let leave = if service == Service::Kura {
        "Disconnect"
    } else {
        "Log out"
    };
    row![
        ui::secondary("Change login", Msg::Change(Some(service))),
        ui::quiet(leave, log_out),
    ]
    .spacing(theme::S2)
    .into()
}

/// Keeps the fields of a login short enough to read.
fn form<'a>(fields: iced::widget::Column<'a, Msg>) -> Element<'a, Msg> {
    container(fields.spacing(theme::S4))
        .max_width(FORM_WIDTH)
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

/// How plain text subtitles are drawn, one row of choices each.
fn subtitle_look(player: &PlayerConfig) -> Element<'_, Msg> {
    let sizes = [
        ("Small", SubtitleSize::Small),
        ("Medium", SubtitleSize::Medium),
        ("Large", SubtitleSize::Large),
    ]
    .map(|(label, size)| {
        let active = player.subtitle_size == size;
        (label, active, Msg::Edit(Edit::SubtitleSize(size)))
    });
    let styles = [
        ("Shadow", SubtitleStyle::Shadow),
        ("Dark box", SubtitleStyle::Box),
    ]
    .map(|(label, style)| {
        let active = player.subtitle_style == style;
        (label, active, Msg::Edit(Edit::SubtitleStyle(style)))
    });
    ui::panel(
        "Subtitles",
        Some("Styled (ASS) subtitles keep the look their authors gave them."),
        None,
        column![
            ui::choices("Size", sizes),
            ui::choices("Background", styles)
        ]
        .spacing(theme::S4),
    )
}

/// What the player does with intros, recaps and credits, one row of choices each.
fn skipping(player: &PlayerConfig) -> Element<'_, Msg> {
    let line = |name: &'static str, kind| {
        let options = [
            ("Off", SkipMode::Off),
            ("Show a button", SkipMode::Button),
            ("Skip automatically", SkipMode::Auto),
        ]
        .map(|(label, mode)| {
            let active = player.skip_mode(kind) == mode;
            (label, active, Msg::Edit(Edit::Skip(kind, mode)))
        });
        ui::choices(name, options)
    };
    let content = column![
        line("Intro", SegmentKind::Intro),
        line("Recap", SegmentKind::Recap),
        line("Credits", SegmentKind::Outro),
        ui::divider(),
        ui::setting(
            "Look up missing times online",
            Some("Asks TheIntroDB for the series, season and episode you play."),
            player.skip_times_online,
            |v| Msg::Edit(Edit::SkipTimesOnline(v))
        ),
    ]
    .spacing(theme::S4);
    ui::panel(
        "Intros, recaps and credits",
        Some(
            "The times come from your Jellyfin server (10.10 or newer), where a plugin such as \
             Intro Skipper detects them.",
        ),
        Some(ui::link("theintrodb.org", Msg::OpenSkipTimes)),
        content,
    )
}

/// A connection on the overview: who is logged in, and the way to its settings.
fn connection<'a>(
    tab: Tab,
    is_connected: bool,
    user: String,
    cord: iced::Color,
) -> Element<'a, Message> {
    let (words, color) = if is_connected {
        (user, cord)
    } else {
        ("Not connected".to_owned(), theme::TEXT_3)
    };
    row![
        container(ui::icon(tab.icon(), 16.0, color))
            .center(36)
            .style(theme::solid(theme::HOVER, theme::PILL)),
        column![ui::field_name(tab.name()), ui::muted(words)].width(Fill),
        ui::secondary(
            if is_connected { "Manage" } else { "Connect" },
            Message::Settings(Msg::Tab(tab))
        ),
    ]
    .spacing(theme::S3)
    .align_y(Center)
    .into()
}

/// How Musubi is doing: connections, titles, downloads and the latest changes.
fn overview(app: &App) -> Vec<Element<'_, Message>> {
    let kinds = |kind| {
        let rows = app.library.everything.iter();
        rows.filter(|r| r.item.kind == kind).count().to_string()
    };
    let numbers = row![
        ui::stat(Icon::Movies, "Movies", kinds(ItemKind::Movie), theme::TEXT),
        ui::stat(Icon::Tv, "Series", kinds(ItemKind::Series), theme::TEXT),
        ui::stat(
            Icon::Download,
            "Downloaded",
            downloads::used(app).map_or_else(|| "–".to_owned(), format_size),
            theme::TEXT
        ),
    ]
    .spacing(theme::S4);
    let auth = &app.auth;
    let kura = auth.kura.as_ref();
    let connections = ui::panel(
        "Connections",
        None,
        None,
        column![
            connection(
                Tab::Jellyfin,
                auth.jellyfin_user.is_some(),
                setup::jellyfin_status(auth),
                theme::WATCH
            ),
            connection(
                Tab::AniList,
                auth.anilist_logged_in,
                setup::anilist_status(auth),
                theme::TRACK
            ),
            connection(
                Tab::Kura,
                kura.is_some(),
                kura.map_or_else(String::new, |account| account.name.clone()),
                theme::KURA
            ),
        ]
        .spacing(theme::S3),
    );
    let left = column![connections, downloads::storage_card(app)].spacing(theme::S4);
    let mut parts: Vec<Element<'_, Message>> = Vec::new();
    parts.extend(updates::hint(&app.updates));
    parts.extend(downloads::running(app));
    parts.push(numbers.into());
    parts.push(ui::pair(app.is_wide(), left, sync::recent(app)));
    parts
}

fn jellyfin(app: &App) -> Element<'_, Msg> {
    let s = &app.settings;
    let edit = |wrap: fn(String) -> Edit| move |v: String| Msg::Edit(wrap(v));
    let is_connected = app.auth.jellyfin_user.is_some();
    let content = if shows_form(s, Service::Jellyfin, is_connected) {
        form(column![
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
            row![ui::primary("Log in to Jellyfin", Msg::LoginJellyfin)]
                .push(keep(is_connected))
                .spacing(theme::S2)
                .align_y(Center),
            quick_connect::view(&s.quick).map(Msg::Quick),
        ])
    } else {
        connected(Service::Jellyfin, Msg::LogoutJellyfin)
    };
    account(is_connected, setup::jellyfin_status(&app.auth), content)
}

fn anilist(app: &App) -> Element<'_, Msg> {
    let is_connected = app.auth.anilist_logged_in;
    let content = if shows_form(&app.settings, Service::AniList, is_connected) {
        form(
            column![anilist_login::view(&app.settings.anilist, is_connected).map(Msg::AniList)]
                .push(keep(is_connected)),
        )
    } else {
        connected(Service::AniList, Msg::LogoutAniList)
    };
    account(is_connected, setup::anilist_status(&app.auth), content)
}

fn kura(app: &App) -> Element<'_, Msg> {
    let s = &app.settings;
    let user = app.auth.kura.as_ref();
    let is_connected = user.is_some();
    let content = if shows_form(s, Service::Kura, is_connected) {
        let key_label = if is_connected {
            "API key (saved; enter another to replace it)"
        } else {
            "API key"
        };
        let action = if s.kura_busy {
            ui::muted("Checking the key…")
        } else {
            ui::primary("Connect to Kura", Msg::ConnectKura)
        };
        form(column![
            ui::muted(
                "Adds an area with Discover, Calendar and Requests. Create the key in Kura \
                 under Settings → User → API keys."
            ),
            ui::field("Address", &s.kura_url, |v| Msg::Edit(Edit::KuraUrl(v))),
            ui::secret_field(
                key_label,
                &s.kura_key,
                |v| Msg::Edit(Edit::KuraKey(v)),
                Some(Msg::ConnectKura)
            ),
            row![action]
                .push(keep(is_connected))
                .spacing(theme::S2)
                .align_y(Center),
        ])
    } else {
        connected(Service::Kura, Msg::DisconnectKura)
    };
    account(
        is_connected,
        user.map_or_else(String::new, |account| account.name.clone()),
        content,
    )
}

fn sync_group(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Progress",
        Some("What happens on AniList while you watch."),
        ui::setting_list(vec![
            ui::setting(
                "Update AniList automatically while watching",
                None,
                s.auto_sync,
                |v| Msg::Edit(Edit::AutoSync(v)),
            ),
            ui::setting(
                "Ask for a score when I finish a title",
                None,
                s.ask_for_score,
                |v| Msg::Edit(Edit::AskForScore(v)),
            ),
            column![
                row![
                    container(ui::field_name("Count an episode as watched at")).width(Fill),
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
            .spacing(theme::S3)
            .into(),
        ]),
    )
}

fn player(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Player",
        None,
        ui::setting(
            "Play the next episode automatically",
            None,
            s.player.autoplay_next,
            |v| Msg::Edit(Edit::Autoplay(v)),
        ),
    )
}

fn notifications(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Notifications",
        None,
        ui::setting_list(vec![
            ui::setting(
                "When an episode I am waiting for has aired",
                None,
                s.notify,
                |v| Msg::Edit(Edit::Notify(v)),
            ),
            ui::setting(
                "When it is on my Jellyfin server",
                None,
                s.notify_on_server,
                |v| Msg::Edit(Edit::NotifyOnServer(v)),
            ),
        ]),
    )
}

fn background(s: &State) -> Element<'_, Msg> {
    ui::setting_group(
        "Background",
        None,
        ui::setting_list(vec![
            ui::setting(
                "Keep running when I close the window",
                Some(
                    "New episodes are announced and downloads go on. The tray icon brings the \
                 window back; without a tray, closing the window ends Musubi.",
                ),
                s.keep_running,
                |v| Msg::Edit(Edit::KeepRunning(v)),
            ),
            ui::setting(
                "Start with the computer, in the tray",
                None,
                s.autostart,
                |v| Msg::Edit(Edit::Autostart(v)),
            ),
        ]),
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
            column![ui::field_name("Titles from"), source.width(PICK_WIDTH)].spacing(theme::S2),
            ui::divider(),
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
    let (hint, actions) = if s.tab == Tab::Overview {
        let actions = vec![
            updates::action(&app.updates),
            ui::tool(
                Icon::Star,
                "What's new",
                Some(Message::WhatsNew(whats_new::Msg::Open)),
                theme::secondary,
                theme::TEXT,
            ),
            ui::tool(
                Icon::Sync,
                "Run setup again",
                Some(Message::Settings(Msg::RunSetup)),
                theme::secondary,
                theme::TEXT,
            ),
        ];
        // The commit makes a bug report unambiguous.
        (
            Some(format!("Version {VERSION}   Commit {COMMIT}")),
            actions,
        )
    } else {
        (None, Vec::new())
    };
    let parts: Vec<Element<'_, Message>> = match s.tab {
        Tab::Overview => overview(app),
        Tab::General => [motion_group(s), notifications(s), background(s)]
            .map(|part| part.map(Message::Settings))
            .into(),
        Tab::Home => vec![banner(app).map(Message::Settings)],
        Tab::Playback => [player(s), subtitle_look(&s.player), skipping(&s.player)]
            .map(|part| part.map(Message::Settings))
            .into(),
        Tab::Downloads => vec![downloads::view(app)],
        Tab::Jellyfin => vec![jellyfin(app).map(Message::Settings)],
        Tab::AniList => [anilist(app), sync_group(s)]
            .map(|part| part.map(Message::Settings))
            .into(),
        Tab::Kura => vec![kura(app).map(Message::Settings)],
    };
    let parts = parts
        .into_iter()
        .enumerate()
        .map(|(index, part)| motion::rise(part, index * 2));
    // The cards of an overview stand a little further apart than those of a form.
    let gap = if s.tab == Tab::Overview {
        theme::S5
    } else {
        theme::S4
    };
    ui::beside_panel(
        column![ui::page_header(s.tab.name(), hint, actions)]
            .extend(parts)
            .spacing(gap),
    )
}
