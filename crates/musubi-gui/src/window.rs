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
    /// The size of the window, asked for after a change.
    Measured(iced::Size),
    Nothing,
}

/// Must match the name of `packaging/musubi.desktop`: Wayland finds the icon of a window
/// through the launcher entry with this name.
const APP_ID: &str = "musubi";

/// The window the measures in this crate are made for. In a larger one everything grows.
const DESIGNED_FOR: iced::Size = iced::Size::new(1700.0, 950.0);
/// Never smaller than designed, so text stays readable, and never clumsy.
const SCALE: std::ops::RangeInclusive<f32> = 1.0..=1.6;
/// Steps of the scale. Finer ones would only make text be drawn anew all the time.
const SCALE_STEP: f32 = 0.02;

/// How much larger than designed everything is drawn in a window of this size. It grows
/// with the root, so a window twice as large shows larger things and more of them.
pub fn scale_for(window: iced::Size) -> f32 {
    let room = (window.width / DESIGNED_FOR.width).min(window.height / DESIGNED_FOR.height);
    let stepped = (room.max(0.0).sqrt() / SCALE_STEP).round() * SCALE_STEP;
    stepped.clamp(*SCALE.start(), *SCALE.end())
}

/// Takes over a new size of the window. iced reports it divided by the scale it was drawn
/// with, which may not be the current one any more while the user drags the edge. So the
/// size is measured once more after every change.
pub fn resized(app: &mut App, reported: iced::Size) -> Task<Message> {
    take_size(app, reported);
    measure(app)
}

/// The answer to [`measure`]. Only a new scale makes it worth asking again.
pub fn measured(app: &mut App, size: iced::Size) -> Task<Message> {
    if take_size(app, size) {
        measure(app)
    } else {
        Task::none()
    }
}

fn measure(app: &App) -> Task<Message> {
    app.window.map_or(Task::none(), |id| {
        window::size(id).map(|size| Message::Window(Msg::Measured(size)))
    })
}

/// Adapts scale and layout; true when the scale is a new one.
fn take_size(app: &mut App, reported: iced::Size) -> bool {
    let window = reported * app.scale;
    let scale = scale_for(window);
    let changed = scale != app.scale;
    app.scale = scale;
    app.size = iced::Size::new(window.width / scale, window.height / scale);
    changed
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
            application_id: APP_ID.to_owned(),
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
    // iced sizes a new window by the scale, so it starts without one.
    app.scale = 1.0;
    app.size = SIZE;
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
        Msg::Measured(size) => measured(app, size),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_grows_with_the_window_but_slower() {
        let scale = |width, height| scale_for(iced::Size::new(width, height));
        assert_eq!(scale(960.0, 620.0), 1.0);
        assert_eq!(scale(1700.0, 1000.0), 1.0);
        assert!((scale(2560.0, 1430.0) - 1.22).abs() < 0.021);
        assert!((scale(3840.0, 2100.0) - 1.48).abs() < 0.021);
        assert!(scale(3440.0, 1400.0) < 1.23, "a wide window is not tall");
        assert_eq!(scale(20_000.0, 20_000.0), 1.6);
        assert_eq!(scale(0.0, 0.0), 1.0);
    }

    #[tokio::test]
    async fn the_scale_settles_even_after_an_outdated_report() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::tests::app(dir.path()).await;
        let window = iced::Size::new(3840.0, 2100.0);
        // Both reports were made before the first one changed the scale.
        let _ = resized(&mut app, window);
        let _ = resized(&mut app, window);
        // The answers are measured with the scale of their time.
        for _ in 0..3 {
            let answer = iced::Size::new(window.width / app.scale, window.height / app.scale);
            let _ = measured(&mut app, answer);
        }
        assert_eq!(app.scale, scale_for(window));
        assert!((app.size.width * app.scale - window.width).abs() < 1.0);
    }

    #[test]
    fn the_launcher_entry_names_the_window() {
        let entry = include_str!("../../../packaging/musubi.desktop");
        assert!(entry.contains(&format!("StartupWMClass={APP_ID}\n")));
    }
}
