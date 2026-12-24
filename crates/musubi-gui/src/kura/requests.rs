//! What was asked for, and what Kura downloads right now.

use iced::widget::{column, container, row, text};
use iced::{Center, Color, Element, Fill};
use musubi_core::domain::{KuraRequest, QueueTitle, RequestAction, RequestState};

use super::{Msg, Tab, note, padded, page, want};
use crate::app::App;
use crate::icons::Icon;
use crate::{theme, ui};

const COVER: (f32, f32) = (44.0, 66.0);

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
        facts.push(day.format("%Y-%m-%d").to_string());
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
    line.push(ui::tag(state, color))
        .padding([theme::S3, theme::S2])
        .into()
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
    row![
        ui::picture(&app.images, cover, COVER.0, COVER.1, want),
        lines.width(Fill)
    ]
    .spacing(theme::S3)
    .padding([theme::S3, theme::S2])
    .align_y(Center)
    .into()
}

pub fn view(app: &App) -> Element<'_, Msg> {
    let state = &app.kura;
    let titles = state.queue.as_ref().map(|queue| queue.titles());
    let named = |name: &str, count: usize| {
        if count == 0 {
            name.to_owned()
        } else {
            format!("{name} {count}")
        }
    };
    let open = state.requests.as_ref().map_or(0, |requests| {
        let open = |r: &&KuraRequest| r.state == RequestState::Open;
        requests.iter().filter(open).count()
    });
    let active = titles.as_ref().map_or(0, |titles| {
        let active = |t: &&QueueTitle| !t.running.is_empty() || t.is_waiting();
        titles.iter().filter(active).count()
    });
    let tab = |label, tab| (label, state.tab == tab, Msg::Tab(tab));
    let header = ui::page_bar(
        ui::tabs(
            [
                tab(named("Requests", open), Tab::Requests),
                tab(named("Queue", active), Tab::Queue),
            ],
            theme::KURA,
        ),
        vec![],
    );

    let (Some(requests), Some(titles)) = (&state.requests, titles) else {
        let error = state.poll_error.as_deref();
        return page(header, note(error, "Loading from Kura…"));
    };
    let rows: Vec<Element<'_, Msg>> = match state.tab {
        Tab::Requests if requests.is_empty() => {
            let empty = ui::empty_state(
                Icon::Inbox,
                "No requests yet",
                "Find a title under Discover or in the Calendar and ask for it there.",
            );
            return page(header, empty);
        }
        Tab::Queue if titles.is_empty() => {
            let empty = ui::empty_state(
                Icon::Download,
                "The queue is empty",
                "Accepted requests show up here while Kura downloads them.",
            );
            return page(header, empty);
        }
        Tab::Requests => {
            // What waits comes first, then the newest.
            let mut sorted: Vec<&KuraRequest> = requests.iter().collect();
            sorted.sort_by_key(|r| (r.state != RequestState::Open, -r.created_at));
            sorted.into_iter().map(|r| request(app, r)).collect()
        }
        Tab::Queue => titles.into_iter().map(|t| queued(app, t)).collect(),
    };
    let mut content = column![].spacing(theme::S3);
    if let Some(error) = &state.poll_error {
        content = content.push(ui::error_line(error.as_str()));
    }
    if state.tab == Tab::Queue && state.queue.as_ref().is_some_and(|q| q.paused) {
        content = content.push(ui::muted(
            "The queue is paused. Running downloads finish, and new ones wait.",
        ));
    }
    let list = container(ui::divided(rows))
        .padding([theme::S1, theme::S3])
        .width(Fill)
        .style(theme::surface);
    page(header, ui::scroll(padded(content.push(list))))
}
