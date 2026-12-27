//! When new episodes come out: a week from today, day by day.

use iced::widget::{button, column, container, responsive, row, text};
use iced::{Center, Element, Shrink};
use musubi_core::domain::{CalendarCard, CalendarDay, KuraSite, KuraTitle, kura_episode_codes};

use super::{Msg, languages, note, padded, page, want};
use crate::app::App;
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{motion, theme, ui};

/// The part of the page with this day, so the row of days can lead there.
pub fn section(index: usize) -> iced::widget::Id {
    iced::widget::Id::from(format!("kura-day-{index}"))
}

fn card<'a>(app: &'a App, card: CalendarCard, width: f32) -> Element<'a, Msg> {
    let entry = card.entry;
    let cover = ui::picture(
        &app.images,
        entry.cover_url.clone().map(ImageKey::Kura),
        width,
        (width * 1.5).floor(),
        want,
    );
    let out: Element<'a, Msg> = if entry.online {
        ui::with_tip(ui::icon(Icon::Check, 14.0, theme::OK), "Out now")
    } else {
        ui::icon(Icon::Clock, 13.0, theme::TEXT_3)
    };
    let time: Element<'a, Msg> = match entry.known_time() {
        Some(time) => text(time.to_owned())
            .size(theme::T_SMALL)
            .font(theme::SEMIBOLD)
            .into(),
        None => ui::muted("Time unknown"),
    };
    let when = row![
        out,
        time,
        ui::spacer(),
        ui::muted(kura_episode_codes(entry.season, &card.numbers)),
    ]
    .spacing(theme::S1)
    .align_y(Center);
    let title = KuraTitle {
        site: KuraSite::aniworld(),
        slug: entry.slug,
        title: entry.title,
        cover_url: entry.cover_url,
        downloaded: false,
        aliases: Vec::new(),
    };
    // An episode that is not out yet cannot be downloaded on its own.
    let episode = match card.numbers.as_slice() {
        [number] if entry.online => Some((entry.season, *number)),
        _ => None,
    };
    let card = button(
        column![
            cover,
            when,
            text(ui::ellipsize(&title.title, (width / 7.4) as usize))
                .size(theme::T_SMALL)
                .font(theme::MEDIUM),
            languages(card.languages),
        ]
        .spacing(theme::S2)
        .width(width),
    )
    .padding(0)
    .style(theme::bare)
    .on_press(Msg::Open(title, episode));
    motion::lift(card)
}

pub fn view(app: &App) -> Element<'_, Msg> {
    let state = &app.kura;
    let Some((days, _)) = &state.calendar else {
        let error = state.calendar_error.as_deref();
        return page(ui::spacer().into(), note(error, "Loading the calendar…"));
    };
    if days.is_empty() {
        let empty = ui::empty_state(
            Icon::Calendar,
            "No calendar",
            "Only AniWorld has one, and it is switched off on your Kura server.",
        );
        return page(ui::spacer().into(), empty);
    }
    let tabs = days.iter().enumerate().map(|(index, day)| {
        let name = if day.today {
            "Today"
        } else {
            day.weekday_name()
        };
        (name.to_owned(), index == state.day, Msg::Day(index))
    });
    let hint = "Approximate, in German time";
    let header = ui::page_bar(ui::tabs(tabs), vec![container(ui::muted(hint)).into()]);

    let days = days
        .iter()
        .enumerate()
        .map(|(index, day)| container(day_section(app, day)).id(section(index)).into());
    page(header, padded(column(days).spacing(theme::S6)))
}

/// A day with its name and what comes out.
fn day_section<'a>(app: &'a App, day: &'a CalendarDay) -> Element<'a, Msg> {
    let cards = day.cards();
    let name = if day.today {
        "Today"
    } else {
        day.weekday_name()
    };
    let heading = row![
        ui::shelf_title(name),
        ui::muted(if day.today {
            format!("{}, {}", day.weekday_name(), day.date)
        } else {
            day.date.clone()
        }),
    ]
    .spacing(theme::S3)
    .align_y(iced::Bottom);
    let content: Element<'a, Msg> = if cards.is_empty() {
        ui::muted("Nothing announced for this day.")
    } else {
        responsive(move |size| {
            let (columns, width) = ui::fit(size.width, ui::COVER, ui::GAP);
            let cards = cards.iter().map(|c| card(app, c.clone(), width));
            ui::card_grid(columns, cards.collect())
        })
        .height(Shrink)
        .into()
    };
    ui::section(heading.into(), content)
}
