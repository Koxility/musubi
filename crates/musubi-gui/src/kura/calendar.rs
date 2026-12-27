//! When new episodes come out: a week from today, one day at a time.

use iced::widget::{button, column, container, responsive, row, text};
use iced::{Center, Element, Fill, Shrink};
use musubi_core::domain::{CalendarCard, KuraSite, KuraTitle, kura_episode_code};

use super::{Msg, inset, languages, note, padded_grids, page, want};
use crate::app::App;
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{motion, theme, ui};

/// Narrowest cover; the cards of a line share its width.
const COVER_MIN: f32 = 156.0;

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
    let when = row![
        out,
        text(entry.time.clone())
            .size(theme::T_SMALL)
            .font(theme::SEMIBOLD),
        ui::spacer(),
        ui::muted(kura_episode_code(entry.season, entry.number)),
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
    let episode = entry.online.then_some((entry.season, entry.number));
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
    .padding(ui::CARD_INSET)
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
    let hint = "AniWorld, times are approximate and in German time";
    let header = ui::page_bar(
        ui::tabs(tabs, theme::KURA),
        vec![container(ui::muted(hint)).into()],
    );

    let Some(day) = days.get(state.day) else {
        return page(header, note(None, ""));
    };
    let mut cards = day.cards();
    cards.sort_by(|a, b| a.entry.time.cmp(&b.entry.time));
    let count = cards.len();
    let content = if cards.is_empty() {
        inset(ui::muted("Nothing announced for this day."))
    } else {
        responsive(move |size| {
            let (columns, width) = ui::fit(size.width, COVER_MIN, ui::CARD_INSET, theme::S1);
            let cards = cards.iter().map(|c| card(app, c.clone(), width));
            ui::card_grid(columns, cards.collect())
        })
        .height(Shrink)
        .into()
    };
    let heading = row![
        ui::heading_count(day.weekday_name(), count),
        ui::muted(day.date.as_str()),
    ]
    .spacing(theme::S3)
    .align_y(Center);
    page(
        header,
        padded_grids(
            column![inset(heading), content]
                .spacing(theme::S3)
                .width(Fill),
        ),
    )
}
