//! Search across everything: the user's own library first, then what Kura could add to it.

use std::time::Duration;

use iced::widget::{button, column, container, row, text, text_input};
use iced::{Center, Element, Fill, Padding, Task};
use musubi_core::LibraryRow;
use musubi_core::domain::{KuraTitle, LibraryQuery};

use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::{kura, library, motion, theme, ui};

/// Typing has to rest this long before the server is asked.
const REST: Duration = Duration::from_millis(250);
/// Titles from Kura at most, and genres while nothing is typed.
const FROM_KURA: usize = 18;
const GENRES: usize = 30;
/// Width of the search field.
const FIELD: f32 = 672.0;

#[derive(Default)]
pub struct State {
    query: String,
    /// Counts keystrokes, so only the last one asks and only its answer shows.
    typed: u64,
    /// The titles found, with the number of the keystroke they answer.
    found: Option<(u64, Vec<LibraryRow>)>,
    error: Option<String>,
}

impl State {
    /// Clears the search; true when there was one.
    pub fn clear(&mut self) -> bool {
        let had = !self.query.is_empty();
        *self = Self {
            typed: self.typed + 1,
            ..Self::default()
        };
        had
    }

    #[cfg(test)]
    pub fn found_ids(&self) -> Vec<&str> {
        let rows = self.found.iter().flat_map(|(_, rows)| rows);
        rows.map(|row| row.item.id.as_str()).collect()
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Typed(String),
    /// Typing paused since this keystroke.
    Rested(u64),
    Found(u64, Result<Vec<LibraryRow>, String>),
    Clear,
}

/// Puts the cursor in the field and makes sure Kura's titles are there.
pub fn load(app: &mut App) -> Task<Message> {
    Task::batch([
        kura::load_catalogs(app),
        iced::widget::operation::focus(ui::SEARCH),
    ])
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let state = &mut app.search;
    match msg {
        Msg::Typed(query) => {
            state.query = query;
            state.typed += 1;
            state.error = None;
            if state.query.trim().is_empty() {
                state.found = None;
                return Task::none();
            }
            let typed = state.typed;
            return Task::perform(tokio::time::sleep(REST), move |()| {
                Message::Search(Msg::Rested(typed))
            });
        }
        Msg::Rested(typed) if typed == state.typed => {
            let query = LibraryQuery {
                search: Some(state.query.trim().to_owned()),
                ..LibraryQuery::default()
            };
            let titles: Vec<KuraTitle> = on_kura(app).into_iter().cloned().collect();
            let covers = kura::look_up_titles(app, &titles);
            if app.auth.jellyfin_user.is_none() {
                return covers;
            }
            let core = app.core.clone();
            let ask = ui::perform(async move { core.library(&query).await }, move |r| {
                Message::Search(Msg::Found(typed, r))
            });
            return Task::batch([ask, covers]);
        }
        Msg::Found(typed, result) if typed == state.typed => match result {
            Ok(rows) => state.found = Some((typed, rows)),
            Err(error) => state.error = Some(error),
        },
        Msg::Rested(_) | Msg::Found(..) => {}
        Msg::Clear => {
            state.clear();
            return iced::widget::operation::focus(ui::SEARCH);
        }
    }
    Task::none()
}

/// What Kura has for the search and the library does not.
fn on_kura(app: &App) -> Vec<&KuraTitle> {
    if app.auth.kura.is_none() {
        return Vec::new();
    }
    let known = |title: &KuraTitle| {
        let found = app.search.found.iter().flat_map(|(_, rows)| rows);
        title.downloaded
            || found
                .into_iter()
                .any(|row| row.item.name.eq_ignore_ascii_case(&title.title))
    };
    kura::matching(app, app.search.query.trim(), FROM_KURA)
        .into_iter()
        .filter(|title| !known(title))
        .collect()
}

fn field(state: &State) -> Element<'_, Msg> {
    let clear = (!state.query.is_empty()).then(|| {
        ui::icon_button(
            Icon::Close,
            15.0,
            theme::TEXT_2,
            Some(Msg::Clear),
            "Clear the search",
            theme::quiet,
        )
    });
    container(
        row![
            ui::icon(Icon::Search, 18.0, theme::TEXT_2),
            text_input("Search for a series or movie", &state.query)
                .id(ui::SEARCH)
                .on_input(Msg::Typed)
                .size(16)
                .padding([11.0, 0.0])
                .style(theme::bare_input),
        ]
        .push(clear)
        .spacing(theme::S3)
        .align_y(Center),
    )
    .max_width(FIELD)
    .padding([0.0, theme::S4])
    .style(theme::search_field)
    .into()
}

/// The genres of the library, to start from without a word in mind.
fn genres(app: &App) -> Option<Element<'_, Message>> {
    let genres = app.library.all_genres();
    if genres.is_empty() {
        return None;
    }
    let tiles = genres
        .into_iter()
        .take(GENRES)
        .enumerate()
        .map(|(i, genre)| {
            let tile = button(text(genre.clone()).size(theme::T_BODY).font(theme::MEDIUM))
                .padding([theme::S3, theme::S4])
                .style(theme::secondary)
                .on_press(Message::Library(library::Msg::ShowGenre(genre)));
            motion::rise(tile, i)
        });
    Some(
        column![
            ui::shelf_title("Genres"),
            row(tiles)
                .spacing(theme::S2)
                .wrap()
                .vertical_spacing(theme::S2),
        ]
        .spacing(theme::S3)
        .into(),
    )
}

pub fn view(app: &App) -> Element<'_, Message> {
    let state = &app.search;
    let mut page =
        column![container(field(state).map(Message::Search)).center_x(Fill)].spacing(theme::S6);
    if state.query.trim().is_empty() {
        page = page.push(genres(app));
    } else {
        let found = state.found.as_ref().map(|(_, rows)| rows);
        let wanted = on_kura(app);
        if let Some(error) = &state.error {
            page = page.push(ui::error_line(error.as_str()));
        }
        if let Some(rows) = found.filter(|rows| !rows.is_empty()) {
            page = page.push(
                column![
                    ui::shelf_title("In your library"),
                    library::cards(app, rows.iter().collect()).map(Message::Library),
                ]
                .spacing(theme::S3),
            );
        }
        if !wanted.is_empty() {
            page = page.push(
                column![
                    ui::shelf_title("On Kura"),
                    ui::muted("Not in your library yet. Open a title to request it."),
                    kura::cards(app, wanted).map(Message::Kura),
                ]
                .spacing(theme::S2),
            );
        } else if found.is_some_and(Vec::is_empty) {
            page = page.push(ui::empty_state(
                Icon::Search,
                "Nothing found",
                "Try another spelling, or fewer words.",
            ));
        }
    }
    page.padding(Padding {
        top: 0.0,
        right: ui::PAGE_PADDING,
        bottom: theme::S6,
        left: ui::PAGE_PADDING,
    })
    .into()
}

/// Opens the search from anywhere.
pub fn open() -> Message {
    Message::Navigate(Page::Search)
}
