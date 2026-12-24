//! Abgleich zwischen Jellyfin und AniList mit Vorschau.

use iced::widget::{column, container, responsive, row, text};
use iced::{Center, Element, Fill, Task};
use musubi_core::{OutboxItem, SyncDirection, SyncLogEntry, SyncReport, SyncRow};

use crate::app::{App, Message};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{theme, ui};

#[derive(Default)]
pub struct State {
    rows: Vec<SyncRow>,
    pending: Vec<OutboxItem>,
    log: Vec<SyncLogEntry>,
    busy: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    WantImage(ImageKey),
    Diff(Result<Vec<SyncRow>, String>),
    Status(Result<(Vec<OutboxItem>, Vec<SyncLogEntry>), String>),
    Direction(usize, SyncDirection),
    Reload,
    Apply,
    Applied(Result<SyncReport, String>),
    Flush,
}

pub fn load_status(app: &App) -> Task<Message> {
    let core = app.core.clone();
    ui::perform(
        async move { Ok((core.pending_writes().await?, core.sync_log(50).await?)) },
        |r| Message::Sync(Msg::Status(r)),
    )
}

pub fn load(app: &mut App) -> Task<Message> {
    let status = load_status(app);
    if app.auth.jellyfin_user.is_none() || !app.auth.anilist_logged_in {
        return status;
    }
    app.sync.busy = true;
    let core = app.core.clone();
    let diff = ui::perform(async move { core.sync_diff().await }, |r| {
        Message::Sync(Msg::Diff(r))
    });
    Task::batch([diff, status])
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::WantImage(key) => return app.want_image(key),
        Msg::Diff(result) => {
            app.sync.busy = false;
            match result {
                Ok(rows) => app.sync.rows = rows,
                Err(error) => app.toast(error, false),
            }
        }
        Msg::Status(Ok((pending, log))) => {
            app.sync.pending = pending;
            app.sync.log = log;
        }
        Msg::Status(Err(error)) => app.toast(error, false),
        Msg::Direction(index, direction) => {
            if let Some(row) = app.sync.rows.get_mut(index) {
                row.direction = direction;
            }
        }
        Msg::Reload => return load(app),
        Msg::Apply => {
            let chosen: Vec<SyncRow> = app
                .sync
                .rows
                .iter()
                .filter(|r| r.direction != SyncDirection::Skip)
                .cloned()
                .collect();
            if chosen.is_empty() {
                return Task::none();
            }
            app.sync.busy = true;
            let core = app.core.clone();
            return ui::perform(async move { core.apply_sync(&chosen).await }, |r| {
                Message::Sync(Msg::Applied(r))
            });
        }
        Msg::Applied(Ok(report)) => {
            app.toast(
                format!(
                    "{} pushed, {} episodes marked, {} conflicts, {} failed",
                    report.pushed, report.pulled, report.conflicts, report.failed
                ),
                report.failed == 0,
            );
            return load(app);
        }
        Msg::Applied(Err(error)) => {
            app.sync.busy = false;
            app.toast(error, false);
        }
        Msg::Flush => {
            let core = app.core.clone();
            return ui::perform(async move { core.flush_outbox().await }, Message::Notify);
        }
    }
    Task::none()
}

/// Stand eines Dienstes in der Farbe seiner Kordel.
fn side<'a>(name: &'a str, value: String, cord: iced::Color) -> Element<'a, Msg> {
    row![
        container(iced::widget::Space::new())
            .width(6)
            .height(6)
            .style(theme::solid(cord, 3.0)),
        ui::muted(name),
        text(value).size(theme::T_SMALL).font(theme::SEMIBOLD),
    ]
    .spacing(6)
    .align_y(Center)
    .into()
}

fn diff_row<'a>(app: &'a App, index: usize, row_data: &'a SyncRow) -> Element<'a, Msg> {
    let poster = ImageKey::Poster(row_data.series_id.clone());
    let total = row_data.total.map_or("?".to_owned(), |t| t.to_string());
    let choices = [
        ("To AniList", SyncDirection::Push, theme::TRACK),
        ("To Jellyfin", SyncDirection::Pull, theme::WATCH),
        ("Skip", SyncDirection::Skip, theme::TEXT),
    ]
    .map(|(label, direction, cord)| {
        let active = row_data.direction == direction;
        ui::chip(label, active, Msg::Direction(index, direction), cord)
    });
    row![
        ui::picture(&app.images, Some(poster), 44, 66, Msg::WantImage),
        column![
            text(ui::ellipsize(&row_data.media_title, 60))
                .size(theme::T_BODY)
                .font(theme::MEDIUM),
            row![
                side(
                    "Jellyfin",
                    row_data.jellyfin_progress.to_string(),
                    theme::WATCH
                ),
                side(
                    "AniList",
                    format!("{} of {total}", row_data.anilist_progress),
                    theme::TRACK
                ),
            ]
            .spacing(theme::S4),
        ]
        .spacing(theme::S1)
        .width(Fill),
        row(choices).spacing(theme::S2),
    ]
    .spacing(theme::S3)
    .padding([theme::S2, theme::S2])
    .align_y(Center)
    .into()
}

fn when(timestamp: i64) -> String {
    chrono::DateTime::from_timestamp(timestamp, 0)
        .map(|t| t.with_timezone(&chrono::Local).format("%F %R").to_string())
        .unwrap_or_default()
}

fn group<'a>(rows: Vec<Element<'a, Msg>>) -> Element<'a, Msg> {
    container(ui::divided(rows))
        .padding([theme::S1, theme::S2])
        .width(Fill)
        .style(theme::surface)
        .into()
}

/// From this width on, the history stands beside the differences.
const TWO_COLUMNS: f32 = 1100.0;

fn differences(app: &App) -> Element<'_, Msg> {
    let state = &app.sync;
    let note = |content: Element<'static, Msg>| {
        container(content)
            .padding(theme::S4)
            .width(Fill)
            .style(theme::surface)
            .into()
    };
    let content: Element<'_, Msg> = if !state.rows.is_empty() {
        let rows = state.rows.iter().enumerate();
        group(rows.map(|(i, r)| diff_row(app, i, r)).collect())
    } else if state.busy {
        note(ui::muted("Comparing Jellyfin and AniList…"))
    } else {
        note(
            row![
                ui::icon(Icon::Knot, 20.0, theme::TRACK),
                text("Jellyfin and AniList agree.").size(theme::T_BODY),
            ]
            .spacing(theme::S3)
            .align_y(Center)
            .into(),
        )
    };
    ui::section(ui::heading_count("Differences", state.rows.len()), content)
}

/// Changes that AniList has not taken yet.
fn waiting(state: &State) -> Option<Element<'_, Msg>> {
    if state.pending.is_empty() {
        return None;
    }
    let rows = state.pending.iter().map(|item| {
        let details = match (item.attempts, item.last_error.as_deref()) {
            (0, _) => "Waiting to be sent".to_owned(),
            (n, Some(error)) => format!("{n} attempts, last error: {error}"),
            (n, None) => format!("{n} attempts"),
        };
        row![
            ui::icon(Icon::Clock, 16.0, theme::WARN),
            column![
                text(format!("Change for AniList entry {}", item.media_id))
                    .size(theme::T_SMALL)
                    .font(theme::MEDIUM),
                ui::muted(details),
            ]
            .spacing(2),
        ]
        .spacing(theme::S3)
        .padding([theme::S2, theme::S2])
        .align_y(Center)
        .into()
    });
    let heading = row![
        ui::heading_count("Waiting to be sent", state.pending.len()),
        ui::spacer(),
        ui::quiet("Retry now", Msg::Flush)
    ]
    .align_y(Center);
    Some(ui::section(heading.into(), group(rows.collect())))
}

fn history(state: &State) -> Element<'_, Msg> {
    let rows = state.log.iter().map(|entry| {
        let (glyph, color, words) = if entry.ok {
            (Icon::Check, theme::OK, theme::TEXT)
        } else {
            (Icon::Close, theme::BAD, theme::BAD)
        };
        row![
            ui::icon(glyph, 14.0, color),
            column![
                text(ui::ellipsize(&entry.message, 110))
                    .size(theme::T_SMALL)
                    .color(words),
                text(when(entry.at))
                    .size(theme::T_LABEL)
                    .color(theme::TEXT_3),
            ]
            .spacing(2)
            .width(Fill),
        ]
        .spacing(theme::S3)
        .padding([7.0, theme::S2])
        .align_y(Center)
        .into()
    });
    let content = if state.log.is_empty() {
        ui::card(ui::muted("Nothing synced yet."))
    } else {
        group(rows.collect())
    };
    ui::section(ui::heading("History"), content)
}

pub fn view(app: &App) -> Element<'_, Message> {
    let state = &app.sync;
    let hint = "Where Jellyfin and AniList differ, choose which side is right.";
    let bar = ui::page_bar(
        container(ui::muted(hint)).padding(iced::padding::bottom(theme::S4)),
        vec![
            ui::tool(
                Icon::Sync,
                "Compare again",
                Some(Msg::Reload),
                theme::secondary,
                theme::TEXT,
            ),
            ui::tool(
                Icon::Check,
                "Apply changes",
                (!state.rows.is_empty() && !state.busy).then_some(Msg::Apply),
                theme::primary,
                theme::BG,
            ),
        ],
    );
    let content = responsive(move |size| {
        let now = column![differences(app)]
            .push(waiting(state))
            .spacing(theme::S5);
        if size.width >= TWO_COLUMNS {
            row![
                now.width(iced::FillPortion(2)),
                container(history(state)).width(Fill)
            ]
            .spacing(theme::S5)
            .into()
        } else {
            column![now, history(state)].spacing(theme::S5).into()
        }
    })
    .height(iced::Shrink);
    let body = column![bar, content]
        .spacing(theme::S5)
        .padding(iced::Padding {
            top: theme::S2,
            right: ui::PAGE_PADDING,
            bottom: theme::S6,
            left: ui::PAGE_PADDING,
        });
    let page: Element<'_, Msg> = ui::scroll(body);
    page.map(Message::Sync)
}
