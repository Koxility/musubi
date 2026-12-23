//! The Jellyfin login by code, shared by the setup wizard and the Settings page.
//!
//! Musubi shows a code, the user approves it in a Jellyfin app they are already logged in
//! to, and no password is typed here.

use iced::widget::{column, row, text};
use iced::{Center, Element, Task};
use musubi_core::{Core, QuickConnect};

use crate::anilist_login::Outcome;
use crate::icons::Icon;
use crate::{theme, ui};

#[derive(Default)]
pub struct State {
    code: Option<String>,
    /// The running login. Dropping the handle ends it.
    waiting: Option<iced::task::Handle>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Start,
    Cancel,
    /// The server handed out a code.
    Started(Result<QuickConnect, String>),
    Finished(Result<String, String>),
}

impl State {
    /// Runs a step of the login; it replaces and thereby ends an earlier one.
    fn run(&mut self, task: Task<Msg>) -> Task<Msg> {
        let (task, handle) = task.abortable();
        self.waiting = Some(handle.abort_on_drop());
        task
    }
}

/// `url` is the server address on the page around the button.
pub fn update(state: &mut State, core: &Core, url: &str, msg: Msg) -> (Task<Msg>, Outcome) {
    let core = core.clone();
    match msg {
        Msg::Start => {
            let url = url.trim().to_owned();
            if url.is_empty() {
                let missing = "Enter the server URL first.".to_owned();
                return (Task::none(), Outcome::Failed(missing));
            }
            state.code = None;
            let task = ui::perform(
                async move { core.start_quick_connect(&url).await },
                Msg::Started,
            );
            (state.run(task), Outcome::Nothing)
        }
        Msg::Cancel => {
            *state = State::default();
            (Task::none(), Outcome::Nothing)
        }
        Msg::Started(Ok(login)) => {
            state.code = Some(login.code().to_owned());
            let task = ui::perform(
                async move { core.finish_quick_connect(login).await },
                Msg::Finished,
            );
            (state.run(task), Outcome::Nothing)
        }
        Msg::Finished(Ok(name)) => {
            *state = State::default();
            (Task::none(), Outcome::LoggedIn(name))
        }
        Msg::Started(Err(error)) | Msg::Finished(Err(error)) => {
            *state = State::default();
            (Task::none(), Outcome::Failed(error))
        }
    }
}

/// The button, or the code while it waits for approval.
pub fn view(state: &State) -> Element<'_, Msg> {
    if state.waiting.is_none() {
        return ui::secondary("Use Quick Connect", Msg::Start);
    }
    let Some(code) = &state.code else {
        return row![
            ui::muted("Asking the server for a code…"),
            ui::quiet("Cancel", Msg::Cancel),
        ]
        .spacing(theme::S2)
        .align_y(Center)
        .into();
    };
    column![
        row![
            ui::icon(Icon::Clock, 16.0, theme::WATCH),
            text(code)
                .size(theme::T_TITLE)
                .font(theme::MONO)
                .color(theme::TEXT),
            ui::secondary("Cancel", Msg::Cancel),
        ]
        .spacing(theme::S3)
        .align_y(Center),
        ui::muted(
            "Enter this code in a Jellyfin app you are logged in to, under your profile → \
             Quick Connect. Musubi logs in by itself once you approve it."
        ),
    ]
    .spacing(theme::S2)
    .into()
}
