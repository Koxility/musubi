//! Finding a title: a search that suggests while typing, and what is new on the sites.

use iced::widget::{button, column, container, mouse_area, responsive, row, text, text_input};
use iced::{Center, Element, Fill, Shrink};
use musubi_core::domain::{KuraRelease, KuraTitle, kura_episode_code};

use super::{Msg, in_library, inset, languages, note, padded_grids, want};
use crate::app::App;
use crate::icons::Icon;
use crate::{motion, theme, ui};

/// Narrowest cover; the cards of a line share its width.
const COVER_MIN: f32 = 156.0;
const PREVIEW: (f32, f32) = (190.0, 285.0);
const THUMB: (f32, f32) = (34.0, 48.0);
/// Width of the search field and its suggestions.
const SEARCH: f32 = 860.0;
const RELEASES: usize = 12;
/// Narrowest column of the latest episodes.
const RELEASE_WIDTH: f32 = 340.0;
/// How long the empty search field shows one idea.
const HINT_SECONDS: i64 = 4;

/// The search field. While it is empty it names titles that are popular right now.
fn search(app: &App) -> Element<'_, Msg> {
    let state = &app.kura;
    let hint = state
        .site
        .as_ref()
        .and_then(|site| state.fronts.get(site))
        .map(|(front, _)| &front.popular)
        .filter(|popular| !popular.is_empty())
        .map_or_else(
            || "Search for a title".to_owned(),
            |popular| {
                let ideas = popular.len().min(8) as i64;
                let idea = (app.now / HINT_SECONDS).rem_euclid(ideas) as usize;
                format!("Try “{}”", ui::ellipsize(&popular[idea].title, 60))
            },
        );
    let mut line = row![
        ui::icon(Icon::Search, 20.0, theme::KURA),
        text_input(&hint, &state.search)
            .id(ui::KURA_SEARCH)
            .on_input(Msg::Search)
            .on_submit(Msg::Submit)
            .size(theme::T_SECTION)
            .padding([theme::S3, 0.0])
            .style(theme::bare_input),
    ]
    .spacing(theme::S3)
    .align_y(Center);
    if !state.search.is_empty() {
        line = line.push(ui::icon_button(
            Icon::Close,
            16.0,
            theme::TEXT_2,
            Some(Msg::ClearSearch),
            "Clear the search",
            theme::quiet,
        ));
    }
    container(line)
        .padding([theme::S1, theme::S4])
        .style(theme::search_field)
        .into()
}

fn suggestion<'a>(app: &'a App, index: usize, title: &'a KuraTitle) -> Element<'a, Msg> {
    let active = index == app.kura.picked;
    let cover = app.kura.cover_of(title);
    let mut line = row![
        ui::picture(&app.images, cover, THUMB.0, THUMB.1, want),
        container(
            text(ui::ellipsize(&title.title, 58))
                .size(theme::T_BODY)
                .font(theme::MEDIUM)
        )
        .width(Fill),
    ]
    .spacing(theme::S3)
    .align_y(Center);
    if title.downloaded {
        line = line.push(ui::with_tip(
            ui::icon(Icon::CheckCircle, 16.0, theme::OK),
            "In your library",
        ));
    }
    mouse_area(
        button(line)
            .width(Fill)
            .padding([6.0, theme::S2])
            .style(theme::nav_button(active))
            .on_press(Msg::Open(title.clone(), None)),
    )
    .on_enter(Msg::Pick(index))
    .into()
}

/// The suggestions, with the picked one shown large on the left.
fn suggestions(app: &App) -> Element<'_, Msg> {
    let state = &app.kura;
    let Some(focus) = state
        .suggestions
        .get(state.picked)
        .or(state.suggestions.first())
    else {
        let ready = state
            .site
            .as_ref()
            .is_some_and(|site| state.catalogs.contains_key(site));
        return ui::card(if ready {
            ui::muted(format!("No title matches “{}”.", state.search.trim()))
        } else if state.catalog_error {
            ui::error_line("The list of titles could not be loaded. Ctrl+R tries again.")
        } else {
            ui::muted("Loading titles…")
        });
    };
    let story = state
        .series
        .get(&(focus.site.clone(), focus.slug.clone()))
        .map_or("", |series| series.description.as_str());
    let preview = column![
        ui::picture(
            &app.images,
            state.cover_of(focus),
            PREVIEW.0,
            PREVIEW.1,
            want
        ),
        text(ui::ellipsize(&focus.title, 48))
            .size(theme::T_CARD)
            .font(theme::SEMIBOLD),
        ui::muted(ui::ellipsize(story, 110)),
    ]
    .push(focus.downloaded.then(in_library))
    .spacing(theme::S2)
    .width(PREVIEW.0);
    let rows = state
        .suggestions
        .iter()
        .enumerate()
        .map(|(index, title)| suggestion(app, index, title));
    ui::card(
        row![
            preview,
            column![
                column(rows).spacing(2),
                ui::muted("Arrow keys to choose, Enter to open"),
            ]
            .spacing(theme::S3)
            .width(Fill),
        ]
        .spacing(theme::S4),
    )
}

fn release(episode: &KuraRelease) -> Element<'_, Msg> {
    let title = KuraTitle {
        site: episode.site.clone(),
        slug: episode.slug.clone(),
        title: episode.title.clone(),
        cover_url: None,
        downloaded: false,
        aliases: Vec::new(),
    };
    button(
        row![
            column![
                text(ui::ellipsize(&episode.title, 34))
                    .size(theme::T_SMALL)
                    .font(theme::MEDIUM),
                row![
                    text(kura_episode_code(episode.season, episode.number))
                        .size(theme::T_LABEL)
                        .color(theme::KURA),
                    text(episode.released.as_str())
                        .size(theme::T_LABEL)
                        .color(theme::TEXT_3),
                ]
                .spacing(theme::S2),
            ]
            .spacing(3)
            .width(Fill),
            languages(episode.language),
        ]
        .spacing(theme::S2)
        .align_y(Center),
    )
    .width(Fill)
    .padding([theme::S2, theme::S3])
    .style(theme::row_button)
    .on_press(Msg::Open(title, Some((episode.season, episode.number))))
    .into()
}

fn releases(list: &[KuraRelease]) -> Element<'_, Msg> {
    let shown = &list[..list.len().min(RELEASES)];
    responsive(move |size| {
        let columns = ((size.width / RELEASE_WIDTH) as usize).clamp(1, 3);
        let lines = shown.chunks(columns).map(|chunk| {
            let gaps = (chunk.len()..columns).map(|_| ui::spacer().into());
            row(chunk.iter().map(release).chain(gaps))
                .spacing(theme::S2)
                .into()
        });
        ui::card(column(lines).spacing(2))
    })
    .height(Shrink)
    .into()
}

fn cover_card<'a>(app: &'a App, title: &'a KuraTitle, width: f32, inset: f32) -> Element<'a, Msg> {
    let below = if title.downloaded {
        in_library()
    } else {
        ui::muted("")
    };
    let card = button(
        column![
            ui::picture(
                &app.images,
                app.kura.cover_of(title),
                width,
                (width * 1.5).floor(),
                want
            ),
            text(ui::ellipsize(&title.title, (width / 7.4) as usize))
                .size(theme::T_SMALL)
                .font(theme::MEDIUM),
            below,
        ]
        .spacing(theme::S1)
        .width(width),
    )
    .padding(inset)
    .style(theme::bare)
    .on_press(Msg::Open(title.clone(), None));
    motion::lift(card)
}

/// Covers that line up with the page although their cards have an inset.
pub fn grid<'a>(app: &'a App, titles: Vec<&'a KuraTitle>) -> Element<'a, Msg> {
    responsive(move |size| {
        let (columns, width) = ui::fit(size.width, COVER_MIN, 0.0, theme::S4);
        let cards = titles.iter().map(|t| cover_card(app, t, width, 0.0));
        let mut cards = cards.peekable();
        let mut lines = column![].spacing(theme::S3);
        while cards.peek().is_some() {
            lines = lines.push(row(cards.by_ref().take(columns)).spacing(theme::S4));
        }
        lines.into()
    })
    .height(Shrink)
    .into()
}

/// Two rows of covers, however wide the window is.
fn covers<'a>(app: &'a App, titles: &'a [KuraTitle]) -> Element<'a, Msg> {
    responsive(move |size| {
        let (columns, width) = ui::fit(size.width, COVER_MIN, ui::CARD_INSET, theme::S1);
        let shown = titles.iter().take(columns * 2);
        ui::card_grid(
            columns,
            shown
                .map(|t| cover_card(app, t, width, ui::CARD_INSET))
                .collect(),
        )
    })
    .height(Shrink)
    .into()
}

pub fn view(app: &App) -> Element<'_, Msg> {
    let state = &app.kura;
    let mut top = column![
        text("What do you want to watch?")
            .size(theme::T_PAGE)
            .font(theme::DISPLAY)
    ]
    .spacing(theme::S4)
    .align_x(Center);
    if state.sites.len() > 1 {
        let sites = state.sites.iter().map(|site| {
            let active = state.site.as_ref() == Some(site);
            ui::chip(site.name(), active, Msg::Site(site.clone()), theme::KURA)
        });
        top = top.push(row(sites).spacing(theme::S2));
    }
    top = top.push(container(search(app)).max_width(SEARCH));
    let top = container(top).center_x(Fill).padding(iced::Padding {
        top: 0.0,
        right: ui::PAGE_PADDING,
        bottom: theme::S5,
        left: ui::PAGE_PADDING,
    });

    let front = state.site.as_ref().and_then(|site| state.fronts.get(site));
    let below: Element<'_, Msg> = if !state.search.trim().is_empty() {
        container(container(suggestions(app)).max_width(SEARCH))
            .center_x(Fill)
            .padding(iced::Padding {
                top: 0.0,
                right: ui::PAGE_PADDING,
                bottom: theme::S6,
                left: ui::PAGE_PADDING,
            })
            .into()
    } else if let Some((front, _)) = front {
        let mut parts = column![].spacing(theme::S5);
        if !front.releases.is_empty() {
            parts = parts.push(inset(ui::section(
                ui::heading("Latest episodes"),
                releases(&front.releases),
            )));
        }
        for (name, titles) in [("New titles", &front.new), ("Popular", &front.popular)] {
            if !titles.is_empty() {
                parts = parts.push(ui::section(inset(ui::heading(name)), covers(app, titles)));
            }
        }
        padded_grids(parts)
    } else {
        note(state.front_error.as_deref(), "Loading from Kura…")
    };
    column![top, below].into()
}
