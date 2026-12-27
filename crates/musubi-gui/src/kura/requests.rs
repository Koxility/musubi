//! What was asked for, and what Kura downloads right now.

use iced::widget::{column, responsive, row, text};
use iced::{Center, Color, Element, Fill, Shrink};
use musubi_core::domain::{KuraRequest, QueueTitle, RequestAction, RequestState};

use super::{Msg, note, padded, want};
use crate::app::App;
use crate::icons::Icon;
use crate::{theme, ui};

const COVER: (f32, f32) = (64.0, 96.0);
/// Narrowest card.
const CARD: f32 = 560.0;

fn request<'a>(app: &'a App, request: &'a KuraRequest) -> Element<'a, Msg> {
    let account = app.auth.kura.as_ref();
    let admin = account.is_some_and(|a| a.admin);
    let own = account.is_some_and(|a| a.name == request.user_name);
    let (state, color) = match request.state {
        RequestState::Open => ("Waiting", theme::WARN),
        RequestState::Accepted => ("Accepted", theme::OK),
        RequestState::Rejected => ("Rejected", theme::BAD),
        RequestState::Unknown => ("Unknown", theme::TEXT_2),
    };
    let mut facts = vec![request.picked.label()];
    if let Some(language) = request.language {
        facts.push(language.label().to_owned());
    }
    if admin && !own {
        facts.push(format!("asked by {}", request.user_name));
    }
    if !request.matched {
        facts.push("title not found yet, choose it in Kura".to_owned());
    }
    if let Some(day) = chrono::DateTime::from_timestamp(request.created_at, 0) {
        let day = day.with_timezone(&chrono::Local);
        facts.push(day.format("%d.%m.%Y").to_string());
    }
    facts.retain(|fact| !fact.is_empty());
    let cover = app.kura.listed_cover(&request.site, &request.slug);
    let mut line = row![
        ui::picture(&app.images, cover, COVER.0, COVER.1, want),
        column![
            text(ui::ellipsize(&request.series_title, 70))
                .size(theme::T_BODY)
                .font(theme::MEDIUM),
            ui::muted(facts.join(", ")),
        ]
        .spacing(2)
        .width(Fill)
    ]
    .spacing(theme::S3)
    .align_y(Center);
    if request.state == RequestState::Open {
        let decide = |action| Msg::Decide(request.id, action);
        if own {
            line = line.push(ui::quiet("Withdraw", decide(RequestAction::Cancel)));
        }
        if admin {
            line = line.push(ui::quiet("Reject", decide(RequestAction::Reject)));
            if request.matched {
                line = line.push(ui::secondary("Accept", decide(RequestAction::Accept)));
            }
        }
    }
    ui::card(line.push(ui::tag(state, color)))
}

fn queued(app: &App, title: QueueTitle) -> Element<'_, Msg> {
    let cover = app.kura.listed_cover(&title.site, &title.slug);
    let episodes = if title.total == 1 {
        "episode"
    } else {
        "episodes"
    };
    let mut detail = format!("{} of {} {episodes}", title.done, title.total);
    if !title.running.is_empty() {
        detail = format!("{detail}, now {}", title.running.join(", "));
    }
    let (state, color): (&str, Color) = if !title.running.is_empty() {
        ("Downloading", theme::KURA)
    } else if title.is_waiting() {
        ("Waiting", theme::TEXT_2)
    } else if title.failed > 0 {
        ("Failed", theme::BAD)
    } else {
        ("Done", theme::OK)
    };
    let mut lines = column![
        row![
            column![
                text(ui::ellipsize(&title.title, 70))
                    .size(theme::T_BODY)
                    .font(theme::MEDIUM),
                ui::muted(detail),
            ]
            .spacing(2)
            .width(Fill),
            text(format!("{:.0}%", title.progress * 100.0))
                .size(theme::T_SMALL)
                .color(theme::TEXT_2),
            ui::tag(state, color),
        ]
        .spacing(theme::S3)
        .align_y(Center)
    ]
    .spacing(theme::S2);
    if title.done < title.total {
        lines = lines.push(ui::bar(title.progress, theme::KURA, 3.0));
    }
    if let Some(error) = title.error {
        let failed = format!("{} failed: {}", title.failed, ui::ellipsize(&error, 160));
        lines = lines.push(ui::error_line(failed));
    }
    ui::card(
        row![
            ui::picture(&app.images, cover, COVER.0, COVER.1, want),
            lines.width(Fill)
        ]
        .spacing(theme::S3)
        .align_y(Center),
    )
}

/// A part of the page: its cards next to each other while there is room.
fn part<'a, T: 'a>(
    name: &'static str,
    hint: Option<&'static str>,
    items: Vec<T>,
    build: impl Fn(&T) -> Element<'a, Msg> + 'a,
) -> Element<'a, Msg> {
    let cards =
        responsive(move |size| ui::columns(size.width, CARD, items.iter().map(&build).collect()))
            .height(Shrink);
    let head = column![ui::shelf_title(name)].push(hint.map(ui::muted));
    ui::section(head.spacing(theme::S1).into(), cards)
}

pub fn view(app: &App) -> Element<'_, Msg> {
    let state = &app.kura;
    let titles = state.queue.as_ref().map(|queue| queue.titles());
    let (Some(requests), Some(titles)) = (&state.requests, titles) else {
        return note(state.poll_error.as_deref(), "Loading from Kura…");
    };
    // The queue is news while something in it moves or went wrong.
    let queue = titles
        .iter()
        .any(|t| !t.running.is_empty() || t.is_waiting() || t.failed > 0)
        .then(|| {
            let paused = state.queue.as_ref().is_some_and(|q| q.paused);
            let hint = "The queue is paused. Running downloads finish, and new ones wait.";
            part("Queue", paused.then_some(hint), titles, |title| {
                queued(app, title.clone())
            })
        });
    if requests.is_empty() && queue.is_none() {
        return ui::empty_state(
            Icon::Inbox,
            "No requests yet",
            "Find a title under Discover or in the Calendar and ask for it there.",
        );
    }
    let asked = (!requests.is_empty()).then(|| {
        // What waits comes first, then the newest.
        let mut sorted: Vec<&KuraRequest> = requests.iter().collect();
        sorted.sort_by_key(|r| (r.state != RequestState::Open, -r.created_at));
        part("Requests", None, sorted, |r| request(app, r))
    });
    let error = state.poll_error.as_deref().map(ui::error_line);
    padded(
        column![]
            .push(error)
            .push(queue)
            .push(asked)
            .spacing(theme::S6),
    )
}
