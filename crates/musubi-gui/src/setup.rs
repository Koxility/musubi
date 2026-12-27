//! Guided setup, over the whole window: one step for each service, then a summary.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use iced::widget::image::Handle;
use iced::widget::{Space, column, container, opaque, row, scrollable, stack, text};
use iced::{Center, Color, Element, Fill, FillPortion, Shrink, Task, Vector};
use musubi_core::domain::KuraAccount;
use musubi_core::{AuthStatus, Config, Core};
use secrecy::SecretString;

use crate::anilist_login::{self, Outcome};
use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::motion::{self, Entrance, Lights, Marker};
use crate::{hero, logo, quick_connect, settings, theme, ui};

/// How long the knot of the logo takes, and the farewell at the end.
const TYING: Duration = Duration::from_millis(1100);
const FAREWELL: Duration = Duration::from_millis(1100);
/// Parts of the text that come in one after another.
const PARTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Jellyfin,
    AniList,
    Kura,
    Sync,
}

impl Step {
    const ALL: [Self; 4] = [Self::Jellyfin, Self::AniList, Self::Kura, Self::Sync];

    fn name(self) -> &'static str {
        match self {
            Self::Jellyfin => "Jellyfin",
            Self::AniList => "AniList",
            Self::Kura => "Kura",
            Self::Sync => "Finish",
        }
    }

    fn cord(self) -> Color {
        match self {
            Self::Jellyfin => theme::WATCH,
            Self::AniList => theme::TRACK,
            Self::Kura => theme::KURA,
            Self::Sync => theme::OK,
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Jellyfin => Self::AniList,
            Self::AniList => Self::Kura,
            Self::Kura | Self::Sync => Self::Sync,
        }
    }

    fn previous(self) -> Self {
        match self {
            Self::Jellyfin | Self::AniList => Self::Jellyfin,
            Self::Kura => Self::AniList,
            Self::Sync => Self::Kura,
        }
    }

    /// The headline and what the step is good for.
    fn pitch(self) -> (&'static str, &'static str) {
        match self {
            Self::Jellyfin => (
                "Watch from your Jellyfin server",
                "Musubi plays the anime in your library, and picks up where you stopped on \
                 any other device.",
            ),
            Self::AniList => (
                "Track it all on AniList",
                "Every episode you finish is counted on your list. Your anime and manga lists \
                 can be edited here as well.",
            ),
            Self::Kura => (
                "Ask for new titles with Kura",
                "Optional. With your own Kura server you can search for titles, see when new \
                 episodes come out, and request them.",
            ),
            Self::Sync => (
                "Ready to watch",
                "Everything here can be changed later in Settings.",
            ),
        }
    }

    fn connected(self, auth: &AuthStatus) -> bool {
        match self {
            Self::Jellyfin => auth.jellyfin_user.is_some(),
            Self::AniList => auth.anilist_logged_in,
            Self::Kura => auth.kura.is_some(),
            Self::Sync => true,
        }
    }
}

pub struct State {
    step: Step,
    url: String,
    user: String,
    password: String,
    api_key: String,
    quick: quick_connect::State,
    anilist: anilist_login::State,
    kura_url: String,
    kura_key: String,
    /// Shows the API key instead of the password.
    by_key: bool,
    /// Shows the login of a service that is connected already.
    again: bool,
    auto_sync: bool,
    message: Option<(String, bool)>,
    /// Counts the steps shown; every one comes in anew.
    shown: u64,
    /// The last step was a step back, so this one comes from the other side.
    backwards: bool,
    /// When this step came on, and when the logo began to tie its knot.
    entered: Instant,
    tied: Instant,
    /// Set once the setup is done and says goodbye.
    leaving: Option<Instant>,
}

/// Credentials of a Jellyfin login. An API key takes precedence over the password.
pub struct JellyfinLogin {
    pub url: String,
    pub user: String,
    pub password: String,
    pub api_key: String,
}

impl JellyfinLogin {
    pub async fn run(self, core: Core) -> musubi_core::Result<String> {
        if self.api_key.is_empty() {
            let password = SecretString::from(self.password);
            core.login_jellyfin(&self.url, &self.user, &password).await
        } else {
            let key = SecretString::from(self.api_key);
            core.login_jellyfin_api_key(&self.url, key, &self.user)
                .await
        }
    }
}

pub fn jellyfin_status(auth: &AuthStatus) -> String {
    match (&auth.jellyfin_user, &auth.jellyfin_url) {
        (Some(user), Some(url)) => format!("{user} on {url}"),
        _ => "Not logged in".to_owned(),
    }
}

pub fn anilist_status(auth: &AuthStatus) -> String {
    match (&auth.anilist_user, auth.anilist_logged_in) {
        (Some(user), _) => user.clone(),
        (None, true) => "Logged in".to_owned(),
        _ => "Not logged in".to_owned(),
    }
}

impl State {
    pub fn new(config: &Config, auth: &AuthStatus) -> Self {
        Self {
            step: if auth.jellyfin_user.is_some() && !auth.anilist_logged_in {
                Step::AniList
            } else {
                Step::Jellyfin
            },
            url: config.jellyfin.url.clone().unwrap_or_default(),
            user: auth.jellyfin_user.clone().unwrap_or_default(),
            password: String::new(),
            api_key: String::new(),
            quick: quick_connect::State::default(),
            anilist: anilist_login::State::new(config),
            kura_url: config.kura.url.clone().unwrap_or_default(),
            kura_key: String::new(),
            by_key: false,
            again: false,
            auto_sync: config.sync.auto_sync,
            message: None,
            shown: 0,
            backwards: false,
            entered: Instant::now(),
            tied: Instant::now(),
            leaving: None,
        }
    }

    fn go(&mut self, step: Step) {
        let place = |step| Step::ALL.iter().position(|s| *s == step);
        self.backwards = place(step) < place(self.step);
        self.shown += 1;
        self.entered = Instant::now();
        // At the end the two cords come together once more.
        if step == Step::Sync {
            self.tied = self.entered;
        }
        self.step = step;
        self.again = false;
        self.message = None;
    }

    /// Whether something moves that is drawn from the app's frame clock.
    pub fn moving(&self, now: Instant) -> bool {
        self.leaving.is_some()
            || now.saturating_duration_since(self.tied) < TYING
            || motion::staggered(now.saturating_duration_since(self.entered), PARTS) < 1.0
    }

    /// How far the farewell has come, from 0 to 1.
    fn farewell(&self, now: Instant) -> f32 {
        self.leaving.map_or(0.0, |since| {
            let passed = now.saturating_duration_since(since).as_secs_f32();
            (passed / FAREWELL.as_secs_f32()).min(1.0)
        })
    }

    fn info(&mut self, text: &str) {
        self.message = Some((text.to_owned(), false));
    }

    fn error(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), true));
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
}

#[derive(Debug, Clone)]
pub enum Msg {
    Edit(Edit),
    LoginJellyfin,
    Quick(quick_connect::Msg),
    AniList(anilist_login::Msg),
    LoggedIn(Result<String, String>),
    ConnectKura,
    KuraConnected(Result<KuraAccount, String>),
    /// Switches between password and API key.
    ByKey(bool),
    /// Shows the login although the service is connected.
    Again,
    Back,
    Next,
    /// The farewell is over.
    Leave,
    Close,
}

fn logged_in(result: Result<String, String>) -> Message {
    Message::Setup(Msg::LoggedIn(result))
}

fn finish(app: &mut App, auto_sync: Option<bool>) -> Task<Message> {
    let result = app.core.update_config(|c| {
        c.ui.setup_completed = true;
        if let Some(enabled) = auto_sync {
            c.sync.auto_sync = enabled;
        }
    });
    match result {
        Ok(()) => {
            app.setup = None;
            app.config = app.core.config();
            app.settings.reload(&app.config);
        }
        Err(error) => {
            if let Some(state) = &mut app.setup {
                state.leaving = None;
                state.error(error.to_string());
            }
        }
    }
    Task::none()
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let core = app.core.clone();
    match msg {
        Msg::Close => return finish(app, None),
        Msg::Next if app.setup.as_ref().is_some_and(|s| s.leaving.is_some()) => {
            return Task::none();
        }
        Msg::Next
            if !motion::reduced() && app.setup.as_ref().is_some_and(|s| s.step == Step::Sync) =>
        {
            app.frame = Instant::now();
            if let Some(state) = &mut app.setup {
                state.leaving = Some(app.frame);
            }
            return Task::perform(tokio::time::sleep(FAREWELL), |()| {
                Message::Setup(Msg::Leave)
            });
        }
        Msg::Next | Msg::Leave if app.setup.as_ref().is_some_and(|s| s.step == Step::Sync) => {
            let auto_sync = app.setup.as_ref().map(|s| s.auto_sync);
            let task = finish(app, auto_sync);
            // The button promises something to watch.
            return if app.setup.is_none() && app.auth.jellyfin_user.is_some() {
                // The banner makes its entrance where the user can see it.
                let banner = hero::enter(app);
                Task::batch([task, banner, Task::done(Message::Navigate(Page::Home))])
            } else {
                task
            };
        }
        Msg::LoggedIn(Ok(name)) => {
            app.toast(format!("Done: {name}"), true);
            app.auth = core.auth_status();
            let auth = app.auth.clone();
            if let Some(state) = &mut app.setup {
                let step = state.step;
                if matches!(step, Step::Jellyfin | Step::AniList) && step.connected(&auth) {
                    state.go(step.next());
                }
            }
            return app.after_auth_change();
        }
        Msg::KuraConnected(Ok(account)) => {
            settings::kura_changed(app);
            app.toast(format!("Connected to Kura as {}", account.name), true);
            if let Some(state) = app.setup.as_mut().filter(|s| s.step == Step::Kura) {
                state.kura_key.clear();
                state.go(Step::Sync);
            }
            return Task::none();
        }
        _ => {}
    }
    let Some(state) = &mut app.setup else {
        return Task::none();
    };
    match msg {
        Msg::Edit(edit) => match edit {
            Edit::Url(v) => state.url = v,
            Edit::User(v) => state.user = v,
            Edit::Password(v) => state.password = v,
            Edit::ApiKey(v) => state.api_key = v,
            Edit::KuraUrl(v) => state.kura_url = v,
            Edit::KuraKey(v) => state.kura_key = v,
            Edit::AutoSync(v) => state.auto_sync = v,
        },
        Msg::LoginJellyfin => {
            if state.url.trim().is_empty() || state.user.trim().is_empty() {
                state.error("Server URL and username are required.");
                return Task::none();
            }
            state.info("Logging in…");
            let credentials = JellyfinLogin {
                url: state.url.trim().to_owned(),
                user: state.user.trim().to_owned(),
                password: std::mem::take(&mut state.password),
                api_key: std::mem::take(&mut state.api_key),
            };
            return ui::perform(credentials.run(core), logged_in);
        }
        Msg::Quick(msg) => {
            state.message = None;
            let (task, outcome) = quick_connect::update(&mut state.quick, &core, &state.url, msg);
            let task = task.map(|m| Message::Setup(Msg::Quick(m)));
            return match outcome {
                Outcome::Nothing => task,
                Outcome::LoggedIn(name) => Task::batch([task, Task::done(logged_in(Ok(name)))]),
                Outcome::Failed(error) => {
                    state.error(error);
                    task
                }
            };
        }
        Msg::AniList(msg) => {
            let starting = matches!(
                msg,
                anilist_login::Msg::Start | anilist_login::Msg::UseToken
            );
            let (task, outcome) = anilist_login::update(&mut state.anilist, &core, msg);
            let task = task.map(|m| Message::Setup(Msg::AniList(m)));
            return match outcome {
                Outcome::Nothing => {
                    if starting {
                        state.message = None;
                    }
                    task
                }
                Outcome::LoggedIn(name) => Task::batch([task, Task::done(logged_in(Ok(name)))]),
                Outcome::Failed(error) => {
                    state.error(error);
                    task
                }
            };
        }
        Msg::ConnectKura => {
            if state.kura_url.trim().is_empty() || state.kura_key.trim().is_empty() {
                state.error("Kura's address and an API key are required.");
                return Task::none();
            }
            state.info("Checking the key…");
            let (url, key) = (state.kura_url.clone(), state.kura_key.clone().into());
            return ui::perform(
                async move { core.connect_kura(&url, &key).await },
                |result| Message::Setup(Msg::KuraConnected(result)),
            );
        }
        Msg::LoggedIn(Err(error)) | Msg::KuraConnected(Err(error)) => state.error(error),
        Msg::ByKey(by_key) => {
            state.by_key = by_key;
            // Only what is on screen counts for the login.
            state.password.clear();
            state.api_key.clear();
        }
        Msg::Again => state.again = true,
        Msg::Back => state.go(state.step.previous()),
        Msg::Next => state.go(state.step.next()),
        Msg::Leave | Msg::Close | Msg::LoggedIn(Ok(_)) | Msg::KuraConnected(Ok(_)) => {}
    }
    Task::none()
}

fn jellyfin_form(state: &State) -> Element<'_, Msg> {
    let edit = |wrap: fn(String) -> Edit| move |v: String| Msg::Edit(wrap(v));
    let (secret, other) = if state.by_key {
        (
            ui::secret_field(
                "API key",
                &state.api_key,
                edit(Edit::ApiKey),
                Some(Msg::LoginJellyfin),
            ),
            ui::quiet("Use the password instead", Msg::ByKey(false)),
        )
    } else {
        (
            ui::secret_field(
                "Password (never stored)",
                &state.password,
                edit(Edit::Password),
                Some(Msg::LoginJellyfin),
            ),
            ui::quiet("Use an API key instead", Msg::ByKey(true)),
        )
    };
    column![
        ui::field(
            "Server address, e.g. http://192.168.1.10:8096",
            &state.url,
            edit(Edit::Url)
        ),
        ui::field("Username", &state.user, edit(Edit::User)),
        secret,
        row![ui::primary("Log in to Jellyfin", Msg::LoginJellyfin), other]
            .spacing(theme::S2)
            .align_y(Center),
        ui::divider(),
        ui::muted("Or approve a code in a Jellyfin app you are logged in to:"),
        quick_connect::view(&state.quick).map(Msg::Quick),
    ]
    .spacing(theme::S3)
    .into()
}

fn kura_form(state: &State) -> Element<'_, Msg> {
    column![
        ui::field("Kura address", &state.kura_url, |v| Msg::Edit(
            Edit::KuraUrl(v)
        )),
        ui::secret_field(
            "API key",
            &state.kura_key,
            |v| Msg::Edit(Edit::KuraKey(v)),
            Some(Msg::ConnectKura)
        ),
        ui::muted("Create the key in Kura under Settings → User → API keys."),
        row![ui::primary("Connect to Kura", Msg::ConnectKura)],
    ]
    .spacing(theme::S3)
    .into()
}

/// A mark that springs up, `wait` short beats after the step came on.
fn check_or<'a>(glyph: Icon, size: f32, color: Color, wait: u32) -> Element<'a, Msg> {
    motion::enter(
        ui::icon(glyph, size, color),
        Entrance {
            scale: 0.0,
            delay: Duration::from_millis(90) * wait,
            duration: Duration::from_millis(480),
            spring: true,
            ..Entrance::default()
        },
    )
}

fn check<'a>(size: f32, color: Color, wait: u32) -> Element<'a, Msg> {
    check_or(Icon::CheckCircle, size, color, wait)
}

/// A service that is connected: who as, and a way to log in differently.
fn connected<'a>(step: Step, detail: String) -> Element<'a, Msg> {
    column![
        row![
            check(26.0, step.cord(), 1),
            column![
                text(format!("{} is connected", step.name()))
                    .size(theme::T_CARD)
                    .font(theme::SEMIBOLD),
                ui::muted(detail),
            ]
            .spacing(3),
        ]
        .spacing(theme::S3)
        .align_y(Center),
        row![ui::secondary("Log in differently", Msg::Again)],
    ]
    .spacing(theme::S4)
    .into()
}

fn detail(step: Step, auth: &AuthStatus) -> String {
    match step {
        Step::Jellyfin => jellyfin_status(auth),
        Step::AniList => anilist_status(auth),
        _ => auth
            .kura
            .as_ref()
            .map_or_else(|| "Not connected".to_owned(), |kura| kura.name.clone()),
    }
}

fn summary<'a>(state: &'a State, auth: &AuthStatus) -> Element<'a, Msg> {
    let services = [Step::Jellyfin, Step::AniList, Step::Kura];
    let services = services.into_iter().enumerate().map(|(index, step)| {
        let (glyph, color, words) = if step.connected(auth) {
            (Icon::CheckCircle, step.cord(), theme::TEXT)
        } else {
            (Icon::Close, theme::TEXT_3, theme::TEXT_3)
        };
        row![
            check_or(glyph, 18.0, color, 2 + 3 * index as u32),
            text(step.name())
                .size(theme::T_BODY)
                .font(theme::MEDIUM)
                .color(words)
                .width(80),
            ui::muted(detail(step, auth)),
        ]
        .spacing(theme::S3)
        .align_y(Center)
        .into()
    });
    column![
        column(services).spacing(theme::S3),
        ui::divider(),
        ui::setting(
            "Update AniList automatically while watching",
            Some("When off, AniList only changes when you apply a sync."),
            state.auto_sync,
            |v| Msg::Edit(Edit::AutoSync(v))
        ),
    ]
    .spacing(theme::S4)
    .into()
}

/// The steps in a pill like the one of the navigation: done, current, and still to come.
fn steps<'a>(current: Step, auth: &AuthStatus) -> Element<'a, Msg> {
    let steps = Step::ALL.iter().enumerate().map(|(index, &step)| {
        let active = step == current;
        let done = step != Step::Sync && step.connected(auth);
        let words = if active { theme::TEXT } else { theme::TEXT_2 };
        let mark: Element<'a, Msg> = if done {
            ui::icon(Icon::Check, 14.0, step.cord())
        } else {
            text((index + 1).to_string())
                .size(theme::T_LABEL)
                .font(theme::SEMIBOLD)
                .color(if active { step.cord() } else { theme::TEXT_3 })
                .into()
        };
        container(
            row![
                mark,
                text(step.name())
                    .size(theme::T_BODY)
                    .font(theme::MEDIUM)
                    .color(words),
            ]
            .spacing(theme::S2)
            .align_y(Center),
        )
        .padding([7.0, 14.0])
        .into()
    });
    let steps = motion::marked(
        row(steps).spacing(2),
        Marker {
            on: Step::ALL.iter().position(|step| *step == current),
            from: None,
            fill: theme::alpha(theme::TEXT, 0.13),
            line: Color::TRANSPARENT,
            radius: theme::PILL,
        },
    );
    container(steps)
        .padding(theme::S1)
        .style(theme::pill_track)
        .into()
}

/// The lights of the page for a step: the colour of its service, both cords at the end.
fn lights<'a>(step: Step, gather: bool) -> Element<'a, Msg> {
    static LIGHTS: LazyLock<[Handle; 3]> =
        LazyLock::new(|| [theme::WATCH, theme::TRACK, theme::KURA].map(motion::light));
    let weights = match step {
        Step::Jellyfin => [1.0, 0.12, 0.12],
        Step::AniList => [0.12, 1.0, 0.12],
        Step::Kura => [0.12, 0.12, 1.0],
        Step::Sync => [0.95, 0.95, 0.0],
    };
    Lights {
        colors: LIGHTS.iter().cloned().zip(weights).collect(),
        gather,
    }
    .into()
}

/// The setup, to be laid over everything.
pub fn dialog<'a>(app: &'a App, state: &'a State) -> Element<'a, Message> {
    let (auth, step) = (&app.auth, state.step);
    let is_connected = step.connected(auth);
    let form = match step {
        Step::Sync => summary(state, auth),
        _ if is_connected && !state.again => connected(step, detail(step, auth)),
        Step::Jellyfin => jellyfin_form(state),
        Step::AniList => anilist_login::view(&state.anilist, is_connected).map(Msg::AniList),
        Step::Kura => kura_form(state),
    };
    let message = state.message.as_ref().map(|(message, error)| {
        if *error {
            ui::error_line(message.as_str())
        } else {
            ui::muted(message.as_str())
        }
    });
    // Everything of a step comes in from the side it lies on.
    let side = if state.backwards { -1.0 } else { 1.0 };
    let elapsed = app.frame.saturating_duration_since(state.entered);
    let farewell = state.farewell(app.frame);
    let seen = |part| motion::staggered(elapsed, part) * (1.0 - farewell * 2.0).max(0.0);
    let part = |index: u32, content: Element<'a, Msg>| {
        motion::enter(
            content,
            Entrance {
                from: Vector::new(48.0 * side, 0.0),
                delay: motion::STAGGER * index,
                key: state.shown,
                ..Entrance::default()
            },
        )
    };
    let card = container(column![form].push(message).spacing(theme::S3))
        .padding(theme::S5)
        .width(Fill)
        .style(theme::dialog);
    let card = motion::enter(
        card,
        Entrance {
            from: Vector::new(150.0 * side, 0.0),
            scale: 0.93,
            duration: Duration::from_millis(560),
            key: state.shown,
            ..Entrance::default()
        },
    );

    let (headline, pitch) = match step {
        Step::Sync if auth.jellyfin_user.is_some() && auth.anilist_logged_in => (
            step.pitch().0,
            "Musubi now matches your library with AniList in the background. Everything here \
             can be changed later in Settings.",
        ),
        Step::Sync if auth.jellyfin_user.is_none() => ("Almost there", step.pitch().1),
        _ => step.pitch(),
    };
    let next = match (step, is_connected) {
        (Step::Sync, _) if auth.jellyfin_user.is_some() => ui::primary("Start watching", Msg::Next),
        (Step::Sync, _) => ui::primary("Finish", Msg::Next),
        (_, true) => ui::primary("Continue", Msg::Next),
        (_, false) => ui::secondary("Skip this step", Msg::Next),
    };
    let actions = row![]
        .push((step != Step::Jellyfin).then(|| ui::secondary("Back", Msg::Back)))
        .push(next)
        .spacing(theme::S2);
    let tying = app
        .frame
        .saturating_duration_since(state.tied)
        .as_secs_f32();
    let tying = if motion::reduced() {
        1.0
    } else {
        motion::ease_out(tying / TYING.as_secs_f32())
    };
    let mark = logo::tying(92.0, tying);
    let words = column![
        mark,
        part(
            1,
            text(headline)
                .size(theme::T_HERO)
                .font(theme::DISPLAY)
                .line_height(1.1)
                .color(theme::alpha(theme::TEXT, seen(1)))
                .into()
        ),
        part(
            2,
            text(pitch)
                .size(theme::T_CARD)
                .line_height(1.55)
                .color(theme::alpha(theme::TEXT, 0.8 * seen(2)))
                .into()
        ),
        part(3, actions.into()),
    ]
    .spacing(theme::S5);
    let content = container(
        row![
            words.width(FillPortion(6)),
            container(card).width(FillPortion(5)),
        ]
        .spacing(theme::S6 * 2.0)
        .align_y(Center),
    )
    .max_width(1120)
    .padding(iced::Padding {
        top: theme::S5,
        right: ui::PAGE_PADDING,
        bottom: theme::S6,
        left: ui::PAGE_PADDING,
    });
    let top = row![
        Space::new().width(Fill),
        steps(step, auth),
        container(ui::quiet("Set up later", Msg::Close))
            .width(Fill)
            .align_x(iced::Right),
    ]
    .padding([theme::S3, ui::PAGE_PADDING])
    .align_y(Center);
    // In a low window the form scrolls; otherwise it stands in the middle.
    let body = container(
        scrollable(container(content).center_x(Fill))
            .height(Shrink)
            .style(theme::scroll),
    )
    .height(Fill)
    .align_y(Center);
    let fill = |style: fn(&iced::Theme) -> container::Style| {
        container(Space::new())
            .width(Fill)
            .height(Fill)
            .style(style)
    };
    // In the end everything sinks into the dark, from which Home comes up.
    let veil = ((farewell - 0.45) / 0.55).max(0.0);
    let page: Element<'a, Msg> = stack![
        fill(theme::page),
        lights(step, state.leaving.is_some()),
        fill(theme::dusk),
        column![top, body],
        container(Space::new())
            .width(Fill)
            .height(Fill)
            .style(theme::veil(veil)),
    ]
    .into();
    opaque(page.map(Message::Setup))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_lead_to_the_end_and_back() {
        for pair in Step::ALL.windows(2) {
            assert_eq!(pair[0].next(), pair[1]);
            assert_eq!(pair[1].previous(), pair[0]);
        }
        assert_eq!(Step::Sync.next(), Step::Sync);
        assert_eq!(Step::Jellyfin.previous(), Step::Jellyfin);
    }
}
