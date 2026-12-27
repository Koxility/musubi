//! Search across everything: the user's own library first, then what Kura could add to it.

use std::collections::{BTreeMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::time::{Duration, Instant};

use iced::widget::{button, column, container, row, stack, text, text_input};
use iced::{Bottom, Center, Element, Fill, Padding, Subscription, Task, keyboard};
use musubi_core::domain::{KuraTitle, LibraryItem, LibraryQuery, LibrarySort};
use musubi_core::{LibraryRow, ViewSize};

use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{kura, library, motion, theme, ui};

/// Typing has to rest this long before the server is asked.
const REST: Duration = Duration::from_millis(250);
/// Messages this close together belong to one press of a key.
pub const SAME_KEY: Duration = Duration::from_millis(50);
/// Titles from Kura at most.
const FROM_KURA: usize = 18;
/// Titles drawn for the surprise; the page shows as many as fit on a line.
const SURPRISES: usize = 24;
/// Height of the tile of a genre for its width.
const TILE_SHAPE: f32 = 0.42;
/// A genre most of the library belongs to says nothing.
const COMMON: f32 = 2.0 / 3.0;
/// Width of the search field.
pub const FIELD: f32 = 672.0;

#[derive(Default)]
pub struct State {
    query: String,
    /// Only titles of this genre show.
    genre: Option<String>,
    /// When the last letter was taken away: the same key press must not take the genre too,
    /// and it is not certain which of its two messages comes first.
    emptied: Option<Instant>,
    /// Titles drawn at random, by ID.
    surprises: Vec<String>,
    /// Counts keystrokes, so only the last one asks and only its answer shows.
    typed: u64,
    /// The titles found, with the number of the keystroke they answer.
    found: Option<(u64, Vec<LibraryRow>)>,
    error: Option<String>,
}

impl State {
    /// Empties the search.
    pub fn clear(&mut self) {
        *self = Self {
            typed: self.typed + 1,
            surprises: std::mem::take(&mut self.surprises),
            ..Self::default()
        };
    }

    /// Takes back the text, then the genre; false when there is nothing to take back.
    pub fn step_back(&mut self) -> bool {
        let had = !self.query.is_empty() || self.genre.is_some();
        let genre = self.genre.take();
        let keeps = !self.query.is_empty();
        self.clear();
        self.genre = genre.filter(|_| keeps);
        had
    }

    /// Whether anything is searched for.
    fn is_empty(&self) -> bool {
        self.genre.is_none() && self.query.trim().is_empty()
    }

    #[cfg(test)]
    pub fn genre(&self) -> Option<&str> {
        self.genre.as_deref()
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
    /// Shows a genre, or all of them again.
    Genre(Option<String>),
    Backspace,
    /// Draws other titles.
    Surprise,
}

/// Backspace in the empty field takes the genre away. The field keeps the key to itself, so
/// it has to be listened for apart from the other shortcuts.
pub fn subscription() -> Subscription<Message> {
    iced::event::listen_with(|event, _, _| match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Backspace),
            ..
        }) => Some(Message::Search(Msg::Backspace)),
        _ => None,
    })
}

/// Draws titles nobody has started yet. `RandomState` is seeded anew each time.
fn draw(app: &mut App) {
    let dice = RandomState::new();
    let mut open: Vec<&str> = app
        .library
        .everything
        .iter()
        .filter(|row| !row.item.played && row.item.position_secs == 0)
        .filter(|row| row.entry.as_ref().is_none_or(|e| e.progress == 0))
        .map(|row| row.item.id.as_str())
        .collect();
    open.sort_unstable();
    open.dedup();
    open.sort_by_cached_key(|id| dice.hash_one(id));
    let drawn = open.into_iter().take(SURPRISES).map(str::to_owned);
    app.search.surprises = drawn.collect();
}

/// Draws the first titles once the library is there.
pub fn draw_if_empty(app: &mut App) {
    if app.search.surprises.is_empty() {
        draw(app);
    }
}

/// Asks the library for what the field says.
fn ask(app: &App) -> Task<Message> {
    let state = &app.search;
    if app.auth.jellyfin_user.is_none() {
        return Task::none();
    }
    let query = LibraryQuery {
        search: Some(state.query.trim().to_owned()).filter(|text| !text.is_empty()),
        genres: state.genre.iter().cloned().collect(),
        // Without a word there is no best match, so the best rated come first.
        sort: if state.query.trim().is_empty() {
            LibrarySort::Rating
        } else {
            LibrarySort::default()
        },
        ..LibraryQuery::default()
    };
    let (core, typed) = (app.core.clone(), state.typed);
    ui::perform(async move { core.library(&query).await }, move |r| {
        Message::Search(Msg::Found(typed, r))
    })
}

/// Puts the cursor in the field, draws new titles and makes sure Kura's are there.
pub fn load(app: &mut App) -> Task<Message> {
    draw(app);
    Task::batch([
        kura::load_catalogs(app),
        iced::widget::operation::focus(ui::SEARCH),
    ])
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let state = &mut app.search;
    match msg {
        Msg::Typed(query) => {
            state.emptied = query.is_empty().then(Instant::now);
            state.query = query;
            state.typed += 1;
            state.error = None;
            if state.is_empty() {
                state.found = None;
                return Task::none();
            }
            let typed = state.typed;
            return Task::perform(tokio::time::sleep(REST), move |()| {
                Message::Search(Msg::Rested(typed))
            });
        }
        Msg::Rested(typed) if typed == state.typed => {
            let titles: Vec<KuraTitle> = on_kura(app).into_iter().cloned().collect();
            let covers = kura::look_up_titles(app, &titles);
            return Task::batch([ask(app), covers]);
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
        Msg::Genre(genre) => {
            state.genre = genre;
            state.typed += 1;
            state.error = None;
            state.found = None;
            app.view_changed();
            let focus = iced::widget::operation::focus(ui::SEARCH);
            if app.search.is_empty() {
                return focus;
            }
            return Task::batch([ask(app), focus]);
        }
        Msg::Backspace => {
            let same_key = state.emptied.is_some_and(|at| at.elapsed() < SAME_KEY);
            if same_key || !state.query.is_empty() {
                return Task::none();
            }
            if state.genre.is_some() {
                return update(app, Msg::Genre(None));
            }
        }
        Msg::Surprise => draw(app),
    }
    Task::none()
}

/// What Kura has for the search and the library does not.
fn on_kura(app: &App) -> Vec<&KuraTitle> {
    // Kura's lists do not name genres.
    if app.auth.kura.is_none() || app.search.genre.is_some() || app.search.query.trim().is_empty() {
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
    let genre = state.genre.as_deref().map(|genre| {
        button(
            row![
                text(genre).size(theme::T_SMALL).font(theme::MEDIUM),
                ui::icon(Icon::Close, 12.0, theme::TEXT_2),
            ]
            .spacing(6)
            .align_y(Center),
        )
        .padding([4, 10])
        .style(theme::chip(true, theme::TEXT))
        .on_press(Msg::Genre(None))
    });
    let hint = if state.genre.is_some() {
        "Search in this genre"
    } else {
        "Search for a series or movie"
    };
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
        row![ui::icon(Icon::Search, 18.0, theme::TEXT_2)]
            .push(genre)
            .push(
                text_input(hint, &state.query)
                    .id(ui::SEARCH)
                    .on_input(Msg::Typed)
                    .size(16)
                    .padding([11.0, 0.0])
                    .style(theme::bare_input),
            )
            .push(clear)
            .spacing(theme::S3)
            .align_y(Center),
    )
    .max_width(FIELD)
    .padding([0.0, theme::S4])
    .style(theme::search_field)
    .into()
}

/// A genre with how many titles it has and one that stands for it.
struct Genre<'a> {
    name: &'a str,
    count: usize,
    scene: Option<&'a LibraryItem>,
}

/// The genres of the library by name, without those nearly everything belongs to. Each gets
/// the picture of its best rated title that no other genre shows, the small genres choosing
/// first.
fn genres<'a>(rows: &'a [LibraryRow]) -> Vec<Genre<'a>> {
    let mut titles: BTreeMap<&str, Vec<&LibraryItem>> = BTreeMap::new();
    for item in rows.iter().map(|row| &row.item) {
        for genre in &item.genres {
            titles.entry(genre).or_default().push(item);
        }
    }
    let most = rows.len() as f32 * COMMON;
    let mut sorted: Vec<_> = titles
        .into_iter()
        .filter(|(_, items)| rows.len() < 3 || items.len() as f32 <= most)
        .collect();
    sorted.sort_by_key(|(name, items)| (items.len(), *name));
    let mut taken = HashSet::new();
    let mut genres: Vec<Genre<'a>> = sorted
        .into_iter()
        .map(|(name, items)| {
            let rating = |item: &LibraryItem| item.community_rating.unwrap_or(0.0);
            let scene = items
                .iter()
                .copied()
                .filter(|item| item.has_backdrop && !taken.contains(item.id.as_str()))
                .max_by(|a, b| rating(a).total_cmp(&rating(b)));
            taken.extend(scene.map(|item| item.id.as_str()));
            Genre {
                name,
                count: items.len(),
                scene,
            }
        })
        .collect();
    genres.sort_by_key(|genre| genre.name);
    genres
}

fn tile<'a>(app: &'a App, genre: &Genre<'a>, (width, height): (f32, f32)) -> Element<'a, Message> {
    let key = genre.scene.map(|item| ImageKey::Scene(item.id.clone()));
    let count = match genre.count {
        1 => "1 title".to_owned(),
        n => format!("{n} titles"),
    };
    let words = column![
        text(genre.name).size(theme::T_PANEL).font(theme::SEMIBOLD),
        text(count)
            .size(theme::T_LABEL)
            .color(theme::alpha(theme::TEXT, 0.75)),
    ];
    let face = stack![
        ui::picture(&app.images, key, width, height, Message::WantImage),
        container(words)
            .width(width)
            .height(height)
            .padding(theme::S3)
            .align_y(Bottom)
            .style(theme::tile_shade),
    ];
    let open = Msg::Genre(Some(genre.name.to_owned()));
    motion::lift(
        button(face)
            .padding(0)
            .style(theme::tile)
            .on_press(Message::Search(open)),
    )
}

/// The genres of the library, to start from without a word in mind.
fn genre_tiles(app: &App) -> Option<Element<'_, Message>> {
    let genres = genres(&app.library.everything);
    if genres.is_empty() {
        return None;
    }
    let line = app.size.width - 2.0 * ui::PAGE_PADDING;
    let (columns, width) = ui::fit(line, ui::WIDE, ui::GAP);
    let height = (width * TILE_SHAPE).floor();
    let mut genres = genres.into_iter();
    let shares = ui::spread(genres.len(), columns);
    let lines = shares.into_iter().enumerate().map(|(place, share)| {
        // Every line reaches both edges, also one with fewer tiles.
        let gaps = ui::GAP * (share - 1) as f32;
        let size = (((line - gaps) / share as f32).floor(), height);
        let tiles = genres
            .by_ref()
            .take(share)
            .enumerate()
            .map(|(index, genre)| {
                motion::rise_unless(app.settled(), tile(app, &genre, size), place * 3 + index)
            });
        row(tiles.collect::<Vec<_>>()).spacing(ui::GAP).into()
    });
    Some(
        column![
            ui::shelf_title("Genres"),
            column(lines.collect::<Vec<_>>()).spacing(ui::GAP)
        ]
        .spacing(theme::S3)
        .into(),
    )
}

/// One line of titles drawn at random, and the button that draws again.
fn surprise(app: &App) -> Option<Element<'_, Message>> {
    let by_id = |id: &String| app.library.everything.iter().find(|r| r.item.id == *id);
    let rows: Vec<&LibraryRow> = app
        .search
        .surprises
        .iter()
        .filter_map(by_id)
        .take(library::per_line(app))
        .collect();
    if rows.is_empty() {
        return None;
    }
    let again = ui::tool(
        Icon::Shuffle,
        "Shuffle",
        Some(Message::Search(Msg::Surprise)),
        theme::secondary,
        theme::TEXT,
    );
    Some(
        column![
            row![ui::shelf_title("Surprise me"), ui::spacer(), again].align_y(Center),
            library::cards(app, rows, ViewSize::Medium).map(Message::Library),
        ]
        .spacing(theme::S3)
        .into(),
    )
}

pub fn view(app: &App) -> Element<'_, Message> {
    let state = &app.search;
    let mut page =
        column![container(field(state).map(Message::Search)).center_x(Fill)].spacing(theme::S6);
    if state.is_empty() {
        page = page.push(surprise(app)).push(genre_tiles(app));
    } else {
        let found = state.found.as_ref().map(|(_, rows)| rows);
        let wanted = on_kura(app);
        if let Some(error) = &state.error {
            page = page.push(ui::error_line(error.as_str()));
        }
        if let Some(rows) = found.filter(|rows| !rows.is_empty()) {
            page = page.push(
                column![
                    ui::shelf_title(state.genre.as_deref().unwrap_or("In your library")),
                    library::cards(app, rows.iter().collect(), ViewSize::Medium)
                        .map(Message::Library),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::show_with_id;

    #[test]
    fn genres_count_their_titles_and_share_out_the_pictures() {
        let row = |id: &str, rating, genres: &[&str]| LibraryRow {
            item: LibraryItem {
                genres: genres.iter().map(|g| (*g).to_owned()).collect(),
                community_rating: Some(rating),
                has_backdrop: true,
                ..show_with_id(id)
            },
            mappings: vec![],
            entry: None,
            unsure: false,
        };
        let rows = [
            row("best", 9.0, &["Drama", "Music"]),
            row("good", 8.0, &["Drama"]),
        ];
        let genres = genres(&rows);
        let shown: Vec<_> = genres
            .iter()
            .map(|g| (g.name, g.count, g.scene.map(|item| item.id.as_str())))
            .collect();
        // Music has no other choice, so Drama takes its second best.
        assert_eq!(
            shown,
            [("Drama", 2, Some("good")), ("Music", 1, Some("best"))]
        );

        // What nearly everything belongs to gets no tile, and no picture shows twice.
        let rows = [
            row("a", 9.0, &["Animation", "Mecha", "Sci-Fi"]),
            row("b", 8.0, &["Animation"]),
            row("c", 7.0, &["Animation"]),
        ];
        let genres = super::genres(&rows);
        let names: Vec<_> = genres.iter().map(|g| g.name).collect();
        assert_eq!(names, ["Mecha", "Sci-Fi"]);
        assert!(genres[0].scene.is_some() && genres[1].scene.is_none());
    }
}
