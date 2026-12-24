//! The dialog after the last episode of a title: a score for AniList, and what comes next.

use std::collections::VecDeque;

use iced::widget::{column, row, text};
use iced::{Center, Element, Fill, Task};
use musubi_core::Sequel;
use musubi_core::domain::{EntryPatch, ListEntry, ListStatus, Media, ScoreFormat};

use crate::app::{App, Message};
use crate::{anilist, library, theme, ui};

/// Titles finished and not yet dealt with. The first one is on screen as soon as the player
/// is closed; a binge can finish several.
#[derive(Default)]
pub struct State {
    waiting: VecDeque<Finished>,
}

struct Finished {
    entry: ListEntry,
    score: String,
    error: Option<String>,
    sequel: Option<Sequel>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Score(String),
    Save,
    Later,
    SequelFound(i64, Result<Option<Box<Sequel>>, String>),
    AddSequel,
    OpenSequel,
}

impl State {
    /// Puts the dialog on screen away; `false` if none was open.
    pub fn close_modal(&mut self) -> bool {
        self.waiting.pop_front().is_some()
    }
}

/// Called when an entry was completed by watching it and has no score yet.
pub fn ask(app: &mut App, entry: ListEntry) -> Task<Message> {
    let media_id = entry.media.id;
    if app
        .finished
        .waiting
        .iter()
        .any(|f| f.entry.media.id == media_id)
    {
        return Task::none();
    }
    app.finished.waiting.push_back(Finished {
        entry,
        score: String::new(),
        error: None,
        sequel: None,
    });
    let core = app.core.clone();
    ui::perform(
        async move { core.sequel_of(media_id).await },
        move |found| {
            let found = found.map(|sequel| sequel.map(Box::new));
            Message::Finished(Msg::SequelFound(media_id, found))
        },
    )
}

fn format(app: &App) -> ScoreFormat {
    app.core
        .viewer()
        .map(|viewer| viewer.score_format)
        .unwrap_or_default()
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let format = format(app);
    let core = app.core.clone();
    if let Msg::SequelFound(media_id, found) = msg {
        match found {
            Ok(sequel) => {
                let finished = &mut app.finished.waiting;
                if let Some(f) = finished.iter_mut().find(|f| f.entry.media.id == media_id) {
                    f.sequel = sequel.map(|sequel| *sequel);
                }
            }
            // The score is what matters here; the dialog works without the sequel.
            Err(error) => tracing::debug!(%error, "no sequel looked up"),
        }
        return Task::none();
    }
    let Some(current) = app.finished.waiting.front_mut() else {
        return Task::none();
    };
    match msg {
        Msg::Score(score) => {
            current.score = score;
            current.error = None;
        }
        Msg::Save => match format.parse(&current.score) {
            Ok(0) => current.error = Some("Pick a score first, or choose Not now.".to_owned()),
            Ok(raw) => {
                let patch = EntryPatch {
                    score_raw: Some(raw),
                    ..EntryPatch::new(current.entry.media.id)
                };
                app.finished.close_modal();
                return ui::perform(async move { core.save_entry(patch).await }, Message::Notify);
            }
            Err(error) => current.error = Some(error.to_string()),
        },
        Msg::Later => {
            app.finished.close_modal();
        }
        Msg::AddSequel => {
            if let Some(sequel) = &mut current.sequel {
                sequel.on_list = true;
                let media = sequel.media.clone();
                return ui::perform(
                    async move { core.add_to_list(media, ListStatus::Planning).await },
                    Message::Notify,
                );
            }
        }
        Msg::OpenSequel => {
            if let Some((item, season)) = current.sequel.take().and_then(|s| s.library) {
                app.finished.close_modal();
                return library::open_detail_at(app, item, season);
            }
        }
        Msg::SequelFound(..) => {}
    }
    Task::none()
}

/// Buttons for the formats with few steps, a text field for the finer ones.
fn score_input(format: ScoreFormat, score: &str) -> Element<'_, Msg> {
    let labels: Vec<String> = match format {
        ScoreFormat::Point3 => [":(", ":|", ":)"].map(str::to_owned).into(),
        ScoreFormat::Point5 | ScoreFormat::Point10 => {
            (1..=format.max_points()).map(|n| n.to_string()).collect()
        }
        ScoreFormat::Point10Decimal | ScoreFormat::Point100 => {
            return ui::field(
                if format == ScoreFormat::Point100 {
                    "Your score, 1 to 100"
                } else {
                    "Your score, 0.1 to 10.0"
                },
                score,
                Msg::Score,
            );
        }
    };
    let chips = labels.into_iter().map(|label| {
        let active = label == score;
        ui::chip(label.clone(), active, Msg::Score(label), theme::TRACK)
    });
    column![ui::label("Your score"), row(chips).spacing(theme::S2)]
        .spacing(6)
        .into()
}

/// One title with its cover, facts below the name and room for an action.
fn title<'a>(app: &'a App, media: &Media, line: String) -> iced::widget::Row<'a, Message> {
    row![
        anilist::cover(app, media, 48.0, 68.0).map(Message::AniList),
        column![
            text(ui::ellipsize(media.title.preferred(), 60))
                .size(theme::T_TITLE)
                .font(theme::DISPLAY),
            ui::muted(line),
        ]
        .spacing(theme::S1)
        .width(Fill),
    ]
    .spacing(theme::S4)
    .align_y(Center)
}

/// The dialog for the title finished first, to be laid over the page.
pub fn dialog(app: &App) -> Option<Element<'_, Message>> {
    let current = app.finished.waiting.front()?;
    let mut body = column![
        title(app, &current.entry.media, "Completed on AniList".to_owned()),
        score_input(format(app), &current.score).map(Message::Finished),
    ]
    .spacing(theme::S4);
    if let Some(error) = &current.error {
        body = body.push(ui::error_line(error.as_str()));
    }
    if let Some(sequel) = &current.sequel {
        let (line, action) = if sequel.library.is_some() {
            (
                "The sequel is in your library",
                Some(ui::secondary("Open", Msg::OpenSequel)),
            )
        } else if sequel.on_list {
            ("The sequel is on your AniList", None)
        } else {
            (
                "The story goes on",
                Some(ui::secondary("Add to Planning", Msg::AddSequel)),
            )
        };
        body = body.push(ui::divider()).push(
            title(app, &sequel.media, line.to_owned())
                .push(action.map(|button| button.map(Message::Finished))),
        );
    }
    let actions: Element<'_, Msg> = row![
        ui::spacer(),
        ui::quiet("Not now", Msg::Later),
        ui::primary("Save score", Msg::Save),
    ]
    .spacing(theme::S2)
    .into();
    Some(ui::modal(
        "You finished it",
        520.0,
        body.push(actions.map(Message::Finished)).into(),
    ))
}
