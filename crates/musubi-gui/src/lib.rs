//! Grafische Oberfläche mit Iced.
//!
//! Aufbau nach dem Elm-Muster: Jede Seite bringt ihren Zustand, ihre Nachrichten und ihre
//! Ansicht mit, [`app`] verbindet sie mit dem Kern.

mod anilist;
mod anilist_login;
mod app;
mod downloads;
mod finished;
mod hero;
mod home;
mod icons;
mod images;
mod kura;
mod library;
mod logo;
mod mapping;
mod motion;
mod profile;
mod quick_connect;
mod search;
mod settings;
mod setup;
mod sidebar;
mod subtitles;
mod sync;
mod theme;
mod topbar;
mod ui;
mod updates;
mod video;
mod whats_new;
mod window;

use anyhow::Context;
use musubi_core::Core;

use app::App;
pub use video::{VideoLink, embedded_player};

/// Runs the app until the user quits. With `hidden` it starts in the tray, without a window.
pub fn run(core: Core, video: Option<VideoLink>, hidden: bool) -> anyhow::Result<()> {
    // A daemon goes on without a window. Hiding the window instead is not an option,
    // because Wayland does not know hidden windows.
    let mut app = iced::daemon(
        move || App::boot(core.clone(), video.clone(), hidden),
        App::update,
        window::view,
    )
    .title("Musubi")
    .theme(|app: &App, _window| app.theme())
    .scale_factor(|app: &App, _window| app.scale)
    .subscription(App::subscription)
    .default_font(theme::BODY);
    for font in theme::FONT_FILES {
        app = app.font(font);
    }
    app.run().context("could not start the GUI")
}
