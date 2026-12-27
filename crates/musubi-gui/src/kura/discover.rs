//! Finding a title: a search that suggests while typing, and what is new on the sites.

use iced::widget::{button, column, container, mouse_area, responsive, row, text, text_input};
use iced::{Center, Element, Fill, Shrink};
use musubi_core::KuraFront;
use musubi_core::domain::{KuraRelease, KuraTitle, ReleaseCard, kura_episode_codes, release_cards};

use super::{Msg, in_library, languages, note, padded, want};
use crate::app::App;
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{motion, search, theme, ui};

const PREVIEW: (f32, f32) = (190.0, 285.0);
const THUMB: (f32, f32) = (34.0, 48.0);
/// Width of the search field and its suggestions, the same as on the search page.
const SEARCH: f32 = search::FIELD;
const SUGGESTIONS: f32 = 860.0;
/// Seasons with new episodes at most, and the lines they get.
pub const RELEASES: usize = 24;
const RELEASE_LINES: usize = 3;
/// Width a card of new episodes is meant to have, and its cover.
const RELEASE: f32 = ui::COVER * 1.9;
const RELEASE_COVER: (f32, f32) = (56.0, 84.0);
/// Lines of covers at most.
const COVER_LINES: usize = 2;
/// How long the empty search field shows one idea.
const HINT_SECONDS: i64 = 4;

/// The search field. While it is empty it names titles that are popular right now.
fn field(app: &App) -> Element<'_, Msg> {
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
        ui::icon(Icon::Search, 18.0, theme::KURA),
        text_input(&hint, &state.search)
            .id(ui::KURA_SEARCH)
            .on_input(Msg::Search)
            .on_submit(Msg::Submit)
            .size(theme::T_PANEL)
            .padding([11.0, 0.0])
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
        .padding([0.0, theme::S4])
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

/// The cover of a title that is new or popular, or whose page was read.
fn cover_of(app: &App, front: &KuraFront, release: &KuraRelease) -> Option<ImageKey> {
    let known = front.new.iter().chain(&front.popular);
    let listed = known
        .filter(|title| title.slug == release.slug)
        .find_map(|title| app.kura.cover_of(title));
    listed.or_else(|| app.kura.listed_cover(&release.site, &release.slug))
}

fn release<'a>(app: &'a App, front: &KuraFront, card: ReleaseCard, width: f32) -> Element<'a, Msg> {
    let episode = card.release;
    let cover = cover_of(app, front, &episode);
    let title = KuraTitle {
        site: episode.site,
        slug: episode.slug,
        title: episode.title,
        cover_url: None,
        downloaded: false,
        aliases: Vec::new(),
    };
    // Several episodes at once leave the choice to the dialog.
    let only = match card.numbers.as_slice() {
        [number] => Some((episode.season, *number)),
        _ => None,
    };
    let room = width - RELEASE_COVER.0 - 3.0 * theme::S3;
    button(
        row![
            ui::picture(&app.images, cover, RELEASE_COVER.0, RELEASE_COVER.1, want),
            column![
                text(ui::ellipsize(&title.title, (room / 7.8) as usize))
                    .size(theme::T_BODY)
                    .font(theme::MEDIUM),
                row![
                    text(kura_episode_codes(episode.season, &card.numbers))
                        .size(theme::T_SMALL)
                        .color(theme::KURA),
                    text(episode.released)
                        .size(theme::T_SMALL)
                        .color(theme::TEXT_3),
                ]
                .spacing(theme::S2),
                languages(card.languages),
            ]
            .spacing(theme::S1)
            .width(Fill),
        ]
        .spacing(theme::S3)
        .align_y(Center),
    )
    .width(width)
    .padding(theme::S3)
    .style(theme::choice(false))
    .on_press(Msg::Open(title, only))
    .into()
}

fn releases<'a>(app: &'a App, front: &'a KuraFront) -> Element<'a, Msg> {
    responsive(move |size| {
        let (columns, width) = ui::fit(size.width, RELEASE, ui::GAP);
        let mut cards = release_cards(&front.releases);
        cards.truncate(whole_lines(
            cards.len().min(RELEASES),
            columns,
            RELEASE_LINES,
        ));
        let mut cards = cards
            .into_iter()
            .map(|card| release(app, front, card, width))
            .peekable();
        let mut lines = column![].spacing(ui::GAP);
        while cards.peek().is_some() {
            lines = lines.push(row(cards.by_ref().take(columns)).spacing(ui::GAP));
        }
        lines.into()
    })
    .height(Shrink)
    .into()
}

/// How many of `count` things fill whole lines, or all of them when they do not even fill one.
fn whole_lines(count: usize, columns: usize, lines: usize) -> usize {
    if count < columns {
        count
    } else {
        (count / columns).min(lines) * columns
    }
}

fn cover_card<'a>(app: &'a App, title: &'a KuraTitle, width: f32) -> Element<'a, Msg> {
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
    .padding(0)
    .style(theme::bare)
    .on_press(Msg::Open(title.clone(), None));
    motion::lift(card)
}

/// Covers in the size they have everywhere.
pub fn grid<'a>(app: &'a App, titles: Vec<&'a KuraTitle>) -> Element<'a, Msg> {
    responsive(move |size| {
        let (columns, width) = ui::fit(size.width, ui::COVER, ui::GAP);
        let cards = titles.iter().map(|t| cover_card(app, t, width));
        ui::card_grid(columns, cards.collect())
    })
    .height(Shrink)
    .into()
}

/// Whole lines of covers, however wide the window is.
fn covers<'a>(app: &'a App, titles: &'a [KuraTitle]) -> Element<'a, Msg> {
    responsive(move |size| {
        let (columns, width) = ui::fit(size.width, ui::COVER, ui::GAP);
        let shown = &titles[..whole_lines(titles.len(), columns, COVER_LINES)];
        let cards = shown.iter().map(|t| cover_card(app, t, width));
        ui::card_grid(columns, cards.collect())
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
    top = top.push(container(field(app)).max_width(SEARCH));
    let top = container(top).center_x(Fill).padding(iced::Padding {
        top: 0.0,
        right: ui::PAGE_PADDING,
        bottom: theme::S6,
        left: ui::PAGE_PADDING,
    });

    let front = state.site.as_ref().and_then(|site| state.fronts.get(site));
    let below: Element<'_, Msg> = if !state.search.trim().is_empty() {
        container(container(suggestions(app)).max_width(SUGGESTIONS))
            .center_x(Fill)
            .padding(iced::Padding {
                top: 0.0,
                right: ui::PAGE_PADDING,
                bottom: theme::S6,
                left: ui::PAGE_PADDING,
            })
            .into()
    } else if let Some((front, _)) = front {
        let mut parts = column![].spacing(theme::S6);
        if !front.releases.is_empty() {
            parts = parts.push(ui::section(
                ui::shelf_title("Latest episodes"),
                releases(app, front),
            ));
        }
        for (name, titles) in [("New titles", &front.new), ("Popular", &front.popular)] {
            if !titles.is_empty() {
                parts = parts.push(ui::section(ui::shelf_title(name), covers(app, titles)));
            }
        }
        padded(parts)
    } else {
        note(state.front_error.as_deref(), "Loading from Kura…")
    };
    column![top, below].into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_lines_show() {
        assert_eq!(whole_lines(18, 14, 2), 14);
        assert_eq!(whole_lines(18, 8, 2), 16);
        assert_eq!(whole_lines(40, 8, 2), 16);
        assert_eq!(whole_lines(5, 8, 2), 5, "better a few than none");
    }
}
