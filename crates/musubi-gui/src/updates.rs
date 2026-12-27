//! The update check and where it shows: a small pill in the bar at the top, a
//! button in Settings, and a dialog when the update has to be done by hand.

use iced::widget::{button, column, row, text, text_input};
use iced::{Center, Element, Task};
use musubi_core::{InstallKind, Update, UpdateOutcome, Version};

use crate::app::{App, Message};
use crate::{theme, ui, window};

#[derive(Default)]
pub struct State {
    status: Status,
    /// An update was started here, so the app goes on as the new version once it is in place.
    restart: bool,
    manual: Option<Manual>,
}

#[derive(Default)]
enum Status {
    /// Not known yet, or the check failed. Shown like "up to date": nothing to offer.
    #[default]
    Unknown,
    UpToDate,
    Available(Update),
    Installing(Update),
    /// In place, running after a restart.
    Installed,
}

/// What the dialog for an update by hand shows.
struct Manual {
    version: Version,
    command: Option<String>,
    page: String,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Checked(Result<Option<Update>, String>),
    Install,
    Finished(Result<UpdateOutcome, String>),
    OpenPage,
    CopyCommand,
    CloseDialog,
    /// The new version is ready to take over, or it does not start.
    Ready(Result<(), String>),
}

impl State {
    /// The version that waits to be installed.
    pub fn waiting(&self) -> Option<Version> {
        match &self.status {
            Status::Available(update) | Status::Installing(update) => Some(update.version),
            _ => None,
        }
    }

    /// Closes the dialog; `false` if none was open.
    pub fn close_modal(&mut self) -> bool {
        self.manual.take().is_some()
    }
}

/// Asks for a newer release, once, at startup.
pub fn check(app: &App) -> Task<Message> {
    let core = app.core.clone();
    ui::perform(async move { core.check_for_update().await }, |result| {
        Message::Update(Msg::Checked(result))
    })
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::Checked(Ok(Some(update))) => app.updates.status = Status::Available(update),
        Msg::Checked(Ok(None)) => app.updates.status = Status::UpToDate,
        // Being offline is no reason for a notice; the next start asks again.
        Msg::Checked(Err(error)) => tracing::debug!(%error, "the update check failed"),
        Msg::Install => {
            let Status::Available(update) = std::mem::take(&mut app.updates.status) else {
                return Task::none();
            };
            let (core, job) = (app.core.clone(), update.clone());
            app.updates.status = Status::Installing(update);
            return ui::perform(async move { core.install_update(&job).await }, |result| {
                Message::Update(Msg::Finished(result))
            });
        }
        Msg::Finished(result) => {
            let Status::Installing(update) = std::mem::take(&mut app.updates.status) else {
                return Task::none();
            };
            let version = update.version;
            app.updates.status = Status::Available(update);
            match result {
                Ok(UpdateOutcome::Installed) => {
                    app.updates.status = Status::Installed;
                    app.updates.restart = true;
                    app.toast(
                        format!("Musubi {version} is installed and starts now."),
                        true,
                    );
                }
                Ok(UpdateOutcome::Started) => {
                    app.updates.restart = true;
                    app.toast(
                        "The update continues in a terminal. Musubi restarts once it is done.",
                        true,
                    );
                }
                Ok(UpdateOutcome::Manual { command, page }) => {
                    app.updates.manual = Some(Manual {
                        version,
                        command,
                        page,
                    });
                }
                Err(error) => app.toast(error, false),
            }
        }
        Msg::OpenPage => {
            if let Some(manual) = &app.updates.manual
                && let Err(error) = open::that_detached(&manual.page)
            {
                app.toast(format!("Could not open the browser: {error}"), false);
            }
        }
        Msg::CopyCommand => {
            if let Some(command) = app.updates.manual.as_ref().and_then(|m| m.command.clone()) {
                app.toast("Command copied", true);
                return iced::clipboard::write(command);
            }
        }
        Msg::Ready(Ok(())) => return window::quit(app),
        Msg::Ready(Err(error)) => {
            app.updates.status = Status::Installed;
            app.toast(format!("Restart Musubi by hand: {error}"), false);
        }
        Msg::CloseDialog => app.updates.manual = None,
    }
    Task::none()
}

/// Goes on as the new version once it is in place and the user is not in the middle of
/// something.
pub fn tick(app: &mut App) -> Task<Message> {
    if !app.updates.restart || app.is_busy() || !app.core.binary_replaced() {
        return Task::none();
    }
    app.updates.restart = false;
    let (core, hidden) = (app.core.clone(), app.window.is_none());
    ui::perform(
        async move { core.prepare_restart(hidden).await },
        |result| Message::Update(Msg::Ready(result)),
    )
}

/// The button for Settings: greyed out unless there is an update to install.
pub fn action(state: &State) -> Element<'_, Message> {
    let (label, message) = match &state.status {
        Status::Unknown | Status::UpToDate => ("Up to date".to_owned(), None),
        Status::Available(update) => (
            format!("Update to {}", update.version),
            Some(Message::Update(Msg::Install)),
        ),
        Status::Installing(_) => ("Updating…".to_owned(), None),
        Status::Installed => ("Restart to finish".to_owned(), None),
    };
    button(text(label).size(theme::T_SMALL).font(theme::MEDIUM))
        .padding([theme::S2, 14.0])
        .style(theme::info)
        .on_press_maybe(message)
        .into()
}

/// One line under the button's row that says how this copy gets its update.
pub fn hint(state: &State) -> Option<Element<'_, Message>> {
    let Status::Available(update) = &state.status else {
        return None;
    };
    Some(ui::muted(match &update.install {
        InstallKind::Script { .. } => {
            "Downloads the release, checks it and replaces this installation.".to_owned()
        }
        InstallKind::Pacman { package } => {
            format!("Opens a terminal and rebuilds the {package} package with makepkg.")
        }
        InstallKind::Other => "Shows how to update this copy by hand.".to_owned(),
    }))
}

/// How to update by hand, to be laid over the page.
pub fn dialog(app: &App) -> Option<Element<'_, Message>> {
    let manual = app.updates.manual.as_ref()?;
    let mut body = column![].spacing(theme::S4);
    body = match &manual.command {
        Some(command) => body
            .push(ui::muted(
                "No terminal could be opened. The package is prepared; run this command to \
                 build and install it:",
            ))
            .push(
                row![
                    text_input("", command)
                        .font(theme::MONO)
                        .size(theme::T_SMALL)
                        .padding([10, 12])
                        .style(theme::input),
                    ui::secondary("Copy", Message::Update(Msg::CopyCommand)),
                ]
                .spacing(theme::S2)
                .align_y(Center),
            ),
        None => body.push(ui::muted(
            "This copy was not installed by pacman or by install.sh, so Musubi cannot replace \
             it itself. The release page has the download and the steps for every way to \
             install.",
        )),
    };
    body = body.push(
        row![
            ui::primary("Open release page", Message::Update(Msg::OpenPage)),
            ui::secondary("Close", Message::Update(Msg::CloseDialog)),
        ]
        .spacing(theme::S2),
    );
    Some(ui::modal(
        format!("Update to Musubi {}", manual.version),
        520.0,
        body.into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;

    #[tokio::test]
    async fn the_app_goes_on_until_the_new_version_is_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.setup = None;
        app.updates.restart = true;
        // The program under test is still in its place.
        let _ = tick(&mut app);
        assert!(app.updates.restart);

        let _ = super::update(&mut app, Msg::Ready(Err("broken".to_owned())));
        assert!(matches!(app.updates.status, Status::Installed));
        assert!(app.core.replacement().is_none(), "nothing takes over");
    }
}
