//! The tray icon, which is the way back to a Musubi without a window.

use std::sync::Weak;
use std::sync::atomic::Ordering;

use ksni::menu::StandardItem;
use ksni::{MenuItem, ToolTip, TrayMethods};

use crate::inner::Inner;
use crate::{Core, CoreEvent};

/// A square picture for desktops that do not find the installed icon.
#[derive(Debug, Clone)]
pub struct TrayIcon {
    pub size: u32,
    /// Rows of red, green, blue and alpha bytes.
    pub rgba: Vec<u8>,
}

impl TrayIcon {
    /// The tray protocol puts alpha first.
    fn argb(&self) -> ksni::Icon {
        let data = self
            .rgba
            .chunks_exact(4)
            .flat_map(|p| [p[3], p[0], p[1], p[2]])
            .collect();
        ksni::Icon {
            width: self.size as i32,
            height: self.size as i32,
            data,
        }
    }
}

pub(crate) struct Tray {
    inner: Weak<Inner>,
    icon: Option<TrayIcon>,
}

impl Tray {
    fn emit(&self, event: CoreEvent) {
        if let Some(inner) = self.inner.upgrade() {
            inner.emit(event);
        }
    }

    fn shown(&self, shown: bool) {
        if let Some(inner) = self.inner.upgrade() {
            inner.tray_shown.store(shown, Ordering::Relaxed);
        }
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "musubi".to_owned()
    }

    fn title(&self) -> String {
        "Musubi".to_owned()
    }

    fn icon_name(&self) -> String {
        "musubi".to_owned()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.iter().map(TrayIcon::argb).collect()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "Musubi".to_owned(),
            ..ToolTip::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.emit(CoreEvent::ShowWindow);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let item = |label: &str, event: CoreEvent| {
            StandardItem {
                label: label.to_owned(),
                activate: Box::new(move |tray: &mut Self, _token| tray.emit(event.clone())),
                ..StandardItem::default()
            }
            .into()
        };
        vec![
            item("Open Musubi", CoreEvent::ShowWindow),
            MenuItem::Separator,
            item("Quit", CoreEvent::Quit),
        ]
    }

    fn tray_available(&self) {
        self.shown(true);
    }

    fn tray_unavailable(&self, _: ksni::Error) -> bool {
        self.shown(false);
        // It comes back when the panel restarts, or appears after an autostart.
        true
    }
}

impl Core {
    /// Shows or hides the tray icon, as the settings say.
    pub async fn update_tray(&self, icon: Option<TrayIcon>) {
        let mut tray = self.inner.tray.lock().await;
        let wanted = self.config().ui.keep_running;
        match (wanted, tray.take()) {
            (true, Some(running)) => *tray = Some(running),
            (true, None) => {
                // Before the start, because the tray itself reports when nobody shows it.
                self.inner.tray_shown.store(true, Ordering::Relaxed);
                let new = Tray {
                    inner: std::sync::Arc::downgrade(&self.inner),
                    icon,
                };
                match new.assume_sni_available(true).spawn().await {
                    Ok(handle) => *tray = Some(handle),
                    Err(error) => {
                        self.inner.tray_shown.store(false, Ordering::Relaxed);
                        tracing::info!(%error, "no tray icon on this desktop");
                    }
                }
            }
            (false, running) => {
                self.inner.tray_shown.store(false, Ordering::Relaxed);
                if let Some(running) = running {
                    running.shutdown().await;
                }
            }
        }
    }

    /// Whether closing the window may leave Musubi running: the user wants it, a tray icon
    /// leads back to it, and no update waits for a restart.
    pub fn stays_in_background(&self) -> bool {
        self.config().ui.keep_running
            && self.inner.tray_shown.load(Ordering::Relaxed)
            && !self.binary_replaced()
    }

    /// Whether an update has replaced the program since it was started. Linux marks the path
    /// of a running program whose file is gone.
    pub fn binary_replaced(&self) -> bool {
        std::fs::read_link("/proc/self/exe")
            .is_ok_and(|path| path.to_string_lossy().ends_with(" (deleted)"))
    }

    /// Gets ready to go on as the program an update has put in the place of this one: the
    /// caller quits, and `main` runs [`Self::replacement`]. Fails if that program does not
    /// even start, so a broken update does not leave the user without the app.
    pub async fn prepare_restart(&self, hidden: bool) -> crate::Result<()> {
        let link = tokio::fs::read_link("/proc/self/exe").await?;
        let link = link.to_string_lossy();
        let program = link.strip_suffix(" (deleted)").unwrap_or(&link);
        let answer = tokio::process::Command::new(program)
            .arg("--version")
            .output()
            .await?;
        if !answer.status.success() {
            return Err(crate::CoreError::Update(
                "the new version does not start".to_owned(),
            ));
        }
        let mut command = std::process::Command::new(program);
        if hidden {
            command.args(["gui", "--hidden"]);
        }
        if let Ok(mut next) = self.inner.replacement.lock() {
            *next = Some(command);
        }
        Ok(())
    }

    /// What to run once the app has ended, after [`Self::prepare_restart`].
    pub fn replacement(&self) -> Option<std::process::Command> {
        self.inner.replacement.lock().ok()?.take()
    }

    /// Tells the user, once, that closing the window did not end Musubi.
    pub async fn explain_background(&self) {
        if self.config().ui.background_explained {
            return;
        }
        let sent = super::notify::send(
            "Musubi keeps running",
            "It goes on with downloads and tells you about new episodes. Quit it from its \
             tray icon, or change this in Settings.",
        )
        .await;
        if let Err(error) = sent {
            tracing::debug!(%error, "the desktop shows no notifications");
        }
        if let Err(error) = self.update_config(|c| c.ui.background_explained = true) {
            tracing::warn!(%error, "could not save that the tray was explained");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_reordered_for_the_tray() {
        let icon = TrayIcon {
            size: 1,
            rgba: vec![1, 2, 3, 255],
        };
        assert_eq!(icon.argb().data, [255, 1, 2, 3]);
    }

    #[tokio::test]
    async fn without_a_tray_closing_the_window_ends_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::Paths::under(dir.path()).unwrap();
        let core = Core::open(paths, crate::CoreOptions::default())
            .await
            .unwrap();
        assert!(core.config().ui.keep_running, "on by default");
        assert!(!core.stays_in_background(), "nothing leads back to it");

        core.inner.tray_shown.store(true, Ordering::Relaxed);
        assert!(core.stays_in_background());
        core.update_config(|c| c.ui.keep_running = false).unwrap();
        assert!(!core.stays_in_background());
    }
}
