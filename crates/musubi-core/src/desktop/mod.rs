//! What Musubi tells the desktop over D-Bus. Everything here is optional: without a session
//! bus or without the service on it, the app works the same, just less integrated.

mod autostart;
mod inhibit;
mod instance;
mod mpris;
pub(crate) mod notify;
mod tray;

pub use instance::Instance;
pub(crate) use tray::Tray;
pub use tray::TrayIcon;

use tokio::sync::broadcast::{Receiver, error::RecvError};

use crate::{Core, CoreEvent};

/// The next event, or `None` once the core is gone.
async fn next(events: &mut Receiver<CoreEvent>) -> Option<CoreEvent> {
    loop {
        match events.recv().await {
            Ok(event) => return Some(event),
            // The next position report brings everything up to date again.
            Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return None,
        }
    }
}

impl Core {
    /// Offers playback to the media controls of the desktop and keeps the screen on while a
    /// video plays. Only for a running window, not for commands such as `musubi sync`.
    pub fn join_desktop(&self) {
        tokio::spawn(mpris::run(
            self.subscribe(),
            std::sync::Arc::downgrade(&self.inner),
        ));
        tokio::spawn(inhibit::run(self.subscribe()));
    }
}
