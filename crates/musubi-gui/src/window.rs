//! The window and the life without one: opening, closing into the tray, and quitting.

use std::time::Duration;

use iced::window::{self, Id};
use iced::{Element, Subscription, Task};

use crate::app::{App, Message};
use crate::{logo, video};

/// How long a start without a window waits for a tray to appear. Right after login the
/// panel is often later than the programs.
const TRAY_WAIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub enum Msg {
    Opened,
    CloseRequested(Id),
    /// The tray had its time to appear after a start without a window.
    TrayDue,
    Nothing,
}

/// Size of a new window.
pub const SIZE: iced::Size = iced::Size::new(1360.0, 880.0);

fn settings() -> window::Settings {
    window::Settings {
        size: SIZE,
        min_size: Some(iced::Size::new(960.0, 620.0)),
        icon: logo::window_icon(),
        // Musubi decides itself what closing the window means.
        exit_on_close_request: false,
        platform_specific: window::settings::PlatformSpecific {
            // Has to match `StartupWMClass` in `packaging/musubi.desktop`.
            application_id: "io.github.musubi.Musubi".to_owned(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn subscription() -> Subscription<Message> {
    window::close_requests().map(|id| Message::Window(Msg::CloseRequested(id)))
}

/// There is only ever one window, so its ID does not matter here.
pub fn view(app: &App, _: Id) -> Element<'_, Message> {
    app.view()
}

/// Shows the tray icon and, unless `hidden`, the window.
pub fn start(app: &mut App, hidden: bool) -> Task<Message> {
    let tray = update_tray(app);
    let first = if hidden {
        Task::perform(tokio::time::sleep(TRAY_WAIT), |()| {
            Message::Window(Msg::TrayDue)
        })
    } else {
        show(app)
    };
    Task::batch([tray, first])
}

/// Shows or removes the tray icon after a change of the settings.
pub fn update_tray(app: &App) -> Task<Message> {
    let core = app.core.clone();
    Task::perform(
        async move { core.update_tray(logo::tray_icon()).await },
        |()| Message::Window(Msg::Nothing),
    )
}

/// Opens the window, or brings the open one to the front.
pub fn show(app: &mut App) -> Task<Message> {
    if let Some(id) = app.window {
        return Task::batch([window::minimize(id, false), window::gain_focus(id)]);
    }
    let (id, opened) = window::open(settings());
    app.window = Some(id);
    opened.map(|_| Message::Window(Msg::Opened))
}

/// Stops the video, so that Jellyfin hears where it was, and ends the app.
pub fn quit(app: &mut App) -> Task<Message> {
    video::update(app, video::Msg::Stop).chain(iced::exit())
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        // The widgets of the new window know nothing of the old one's scroll positions.
        Msg::Opened => app.restore_scroll(),
        Msg::CloseRequested(id) if app.window == Some(id) => {
            if !app.core.stays_in_background() {
                return quit(app);
            }
            app.window = None;
            app.home.hero.stop();
            let core = app.core.clone();
            let explain = Task::perform(async move { core.explain_background().await }, |()| {
                Message::Window(Msg::Nothing)
            });
            let stop = video::update(app, video::Msg::Stop);
            Task::batch([stop.chain(window::close(id)), explain])
        }
        Msg::TrayDue if app.window.is_none() && !app.core.stays_in_background() => show(app),
        Msg::CloseRequested(_) | Msg::TrayDue | Msg::Nothing => Task::none(),
    }
}
