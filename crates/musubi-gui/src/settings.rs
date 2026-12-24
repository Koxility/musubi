//! Logins and settings.

use iced::widget::{column, container, row, slider, text};
use iced::{Center, Element, Fill, Task};
use musubi_core::domain::SegmentKind;
use musubi_core::{Config, PlayerConfig, SkipMode};

use crate::anilist_login::{self, Outcome};
use crate::app::{App, COMMIT, Message, VERSION};
use crate::{logo, quick_connect, setup, theme, ui, updates, whats_new, window};

/// Whoever answers the online lookup of skip times.
const SKIP_TIMES_URL: &str = "https://theintrodb.org";

#[derive(Default)]
pub struct State {
    url: String,
    user: String,
    password: String,
    api_key: String,
    quick: quick_connect::State,
    anilist: anilist_login::State,
    auto_sync: bool,
    threshold: f64,
    ask_for_score: bool,
    keep_running: bool,
    autostart: bool,
    player: PlayerConfig,
    notify: bool,
    notify_on_server: bool,
}

impl State {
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
        self.anilist.reload(config);
        self.auto_sync = config.sync.auto_sync;
        self.threshold = config.sync.watched_threshold * 100.0;
        self.ask_for_score = config.sync.ask_for_score;
        self.keep_running = config.ui.keep_running;
        self.player = config.player;
        self.notify = config.notifications.new_episodes;
        self.notify_on_server = config.notifications.on_server;
    }

    fn apply(&self, config: &mut Config) {
        config.sync.auto_sync = self.auto_sync;
        config.sync.watched_threshold = self.threshold / 100.0;
        config.sync.ask_for_score = self.ask_for_score;
        config.ui.keep_running = self.keep_running;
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
    AutoSync(bool),
    Threshold(f64),
    Autoplay(bool),
    AskForScore(bool),
    KeepRunning(bool),
    Autostart(bool),
    Notify(bool),
    NotifyOnServer(bool),
    Skip(SegmentKind, SkipMode),
    SkipTimesOnline(bool),
}

#[derive(Debug, Clone)]
pub enum Msg {
    Edit(Edit),
    LoginJellyfin,
    Quick(quick_connect::Msg),
    AniList(anilist_login::Msg),
    LogoutJellyfin,
    LogoutAniList,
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
        Msg::Edit(edit) => {
            let s = &mut app.settings;
            match edit {
                Edit::Url(v) => s.url = v,
                Edit::User(v) => s.user = v,
                Edit::Password(v) => s.password = v,
                Edit::ApiKey(v) => s.api_key = v,
                Edit::AutoSync(v) => s.auto_sync = v,
                Edit::Threshold(v) => s.threshold = v,
                Edit::Autoplay(v) => s.player.autoplay_next = v,
                Edit::AskForScore(v) => s.ask_for_score = v,
                Edit::KeepRunning(v) => s.keep_running = v,
                Edit::Autostart(v) => s.autostart = v,
                Edit::Notify(v) => s.notify = v,
                Edit::NotifyOnServer(v) => s.notify_on_server = v,
                Edit::Skip(kind, mode) => *s.player.skip_mode_mut(kind) = mode,
                Edit::SkipTimesOnline(v) => s.player.skip_times_online = v,
            }
        }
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
        Msg::LoggedIn(Ok(name)) => {
            app.toast(format!("Done: {name}"), true);
            return app.after_auth_change();
        }
        Msg::LoggedIn(Err(error)) => app.toast(error, false),
        Msg::Save => {
            let result = core
                .update_config(|c| app.settings.apply(c))
                .and_then(|()| core.set_autostart(app.settings.autostart));
            match result {
                Ok(()) => {
                    app.config = core.config();
                    app.toast("Settings saved", true);
                    return window::update_tray(app);
                }
                Err(error) => app.toast(error.to_string(), false),
            }
        }
        Msg::OpenSkipTimes => {
            if open::that_detached(SKIP_TIMES_URL).is_err() {
                app.toast(format!("Could not open {SKIP_TIMES_URL}"), false);
            }
        }
        Msg::RunSetup => app.setup = Some(setup::State::new(&app.config, &app.auth)),
    }
    Task::none()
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
        ui::heading(name),
        ui::spacer(),
        ui::muted(detail),
        ui::tag(
            if connected {
                "Connected"
            } else {
                "Not connected"
            },
            if connected { cord } else { theme::TEXT_2 }
        ),
    ]
    .spacing(theme::S3)
    .align_y(Center)
    .into()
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
    column![
        column([
            line("Intro", SegmentKind::Intro),
            line("Recap", SegmentKind::Recap),
            line("Credits", SegmentKind::Outro),
        ])
        .spacing(theme::S2),
        ui::muted(
            "The times come from your Jellyfin server (10.10 or newer), where a plugin such as \
             Intro Skipper detects them."
        ),
        ui::toggle(
            "Look up missing times online",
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
    .spacing(theme::S2)
    .into()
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
    let line = row![
        logo::mark(36.0),
        column![
            text("Musubi").size(theme::T_BODY).font(theme::DISPLAY),
            ui::muted("Watch on Jellyfin, track on AniList."),
        ]
        .spacing(1),
        ui::spacer(),
        fact("Version", VERSION),
        fact("Commit", COMMIT),
        ui::quiet("What's new", Message::WhatsNew(whats_new::Msg::Open)),
        updates::action(&app.updates),
    ]
    .spacing(theme::S4)
    .align_y(Center);
    match updates::hint(&app.updates) {
        Some(hint) => column![line, row![ui::spacer(), hint]]
            .spacing(theme::S2)
            .into(),
        None => line.into(),
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let s = &app.settings;
    let edit = |wrap: fn(String) -> Edit| move |v: String| Msg::Edit(wrap(v));
    let jellyfin = column![
        service_head(
            "Jellyfin",
            app.auth.jellyfin_user.is_some(),
            setup::jellyfin_status(&app.auth),
            theme::WATCH
        ),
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
        row![
            ui::primary("Log in to Jellyfin", Msg::LoginJellyfin),
            ui::quiet("Log out", Msg::LogoutJellyfin),
        ]
        .spacing(theme::S2)
        .align_y(Center),
        quick_connect::view(&s.quick).map(Msg::Quick),
    ]
    .spacing(theme::S3);
    let anilist = column![
        service_head(
            "AniList",
            app.auth.anilist_logged_in,
            setup::anilist_status(&app.auth),
            theme::TRACK
        ),
        anilist_login::view(&s.anilist, app.auth.anilist_logged_in).map(Msg::AniList),
        row![ui::quiet("Log out", Msg::LogoutAniList)],
    ]
    .spacing(theme::S3);
    let preferences = column![
        ui::heading("Sync and player"),
        ui::toggle(
            "Update AniList automatically while watching",
            s.auto_sync,
            |v| Msg::Edit(Edit::AutoSync(v))
        ),
        ui::toggle(
            "Ask for a score when I finish a title",
            s.ask_for_score,
            |v| Msg::Edit(Edit::AskForScore(v))
        ),
        ui::toggle(
            "Notify me when an episode I am waiting for has aired",
            s.notify,
            |v| Msg::Edit(Edit::Notify(v))
        ),
        ui::toggle(
            "Notify me when it is on my Jellyfin server",
            s.notify_on_server,
            |v| Msg::Edit(Edit::NotifyOnServer(v))
        ),
        ui::toggle(
            "Play the next episode automatically",
            s.player.autoplay_next,
            |v| { Msg::Edit(Edit::Autoplay(v)) }
        ),
        skipping(&s.player),
        column![
            row![
                text("Count an episode as watched at").size(theme::T_BODY),
                text(format!("{:.0}%", s.threshold))
                    .size(theme::T_BODY)
                    .font(theme::SEMIBOLD)
                    .color(theme::TEXT),
            ]
            .spacing(6),
            slider(50.0..=100.0, s.threshold, |v| Msg::Edit(Edit::Threshold(v)))
                .step(1.0)
                .style(theme::form_slider),
        ]
        .spacing(theme::S2),
        column![
            ui::toggle(
                "Keep running in the background when I close the window",
                s.keep_running,
                |v| Msg::Edit(Edit::KeepRunning(v))
            ),
            ui::muted(
                "New episodes are announced and downloads go on. The tray icon brings the \
                 window back; without a tray, closing the window ends Musubi."
            ),
        ]
        .spacing(theme::S2),
        ui::toggle("Start with the computer, in the tray", s.autostart, |v| {
            Msg::Edit(Edit::Autostart(v))
        }),
        row![ui::primary("Save settings", Msg::Save)],
    ]
    .spacing(theme::S4);
    let header: Element<'_, Msg> = ui::page_header(
        "Settings",
        None,
        vec![ui::secondary("Run setup again", Msg::RunSetup)],
    );
    let cards = [
        header,
        ui::card(jellyfin),
        ui::card(anilist),
        ui::card(preferences),
        ui::divider(),
    ]
    .into_iter()
    .map(|part| part.map(Message::Settings));
    let body = column(cards)
        .push(about(app))
        .spacing(theme::S4)
        .max_width(820)
        .padding(iced::Padding {
            top: theme::S5,
            right: ui::PAGE_PADDING,
            bottom: theme::S6,
            left: ui::PAGE_PADDING,
        });
    ui::scroll(body)
}
