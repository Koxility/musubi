//! What the user's Kura server offers: finding titles, the calendar, and their requests
//! with the download queue. The area only shows while Kura is connected.

mod calendar;
mod discover;
mod requests;
mod title;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Row, column, container, row, text};
use iced::{Center, Element, Fill, Task};
use musubi_core::KuraFront;
use musubi_core::domain::{
    CalendarDay, KuraCatalog, KuraLanguage, KuraOrdered, KuraQueue, KuraRequest, KuraSeries,
    KuraSite, KuraTitle, RequestAction, release_cards,
};

use crate::app::{App, Message, Page};
use crate::images::ImageKey;
use crate::{theme, topbar, ui};

pub use title::dialog;

/// Suggestions shown at once.
const SUGGESTIONS: usize = 7;
/// A pause in typing this long looks up the pages of the suggestions, for their covers.
const LOOK_UP_AFTER: Duration = Duration::from_millis(200);
/// How often the requests and the queue are read again while they are on screen.
const POLL_SECONDS: i64 = 3;
/// A front page or calendar older than this is read again when its page opens.
const STALE_SECONDS: i64 = 10 * 60;

type SeriesKey = (KuraSite, String);

#[derive(Default)]
pub struct State {
    /// Counts connections, so a late answer of a server that was left is dropped.
    generation: u64,
    sites: Vec<KuraSite>,
    site: Option<KuraSite>,
    fronts: HashMap<KuraSite, (KuraFront, i64)>,
    front_error: Option<String>,
    catalogs: HashMap<KuraSite, KuraCatalog>,
    catalog_error: bool,
    search: String,
    /// Counts keystrokes; a look-up only starts for the last one.
    typed: u64,
    suggestions: Vec<KuraTitle>,
    /// The suggestion shown large.
    picked: usize,
    /// Title pages read so far.
    series: HashMap<SeriesKey, KuraSeries>,
    calendar: Option<(Vec<CalendarDay>, i64)>,
    calendar_error: Option<String>,
    day: usize,
    requests: Option<Vec<KuraRequest>>,
    queue: Option<KuraQueue>,
    poll_error: Option<String>,
    polling: bool,
    polled_at: i64,
    title: Option<title::State>,
    /// Titles whose page was already asked for, so a failing one is not asked again and again.
    looked_up: HashSet<SeriesKey>,
}

impl State {
    /// Forgets everything of the server, for another one or none.
    pub fn reset(&mut self) {
        *self = Self {
            generation: self.generation + 1,
            ..Self::default()
        };
    }

    /// Back to the first tabs with nothing searched, for a visit from another page.
    pub fn start_over(&mut self) {
        self.clear_search();
        self.day = self.calendar.as_ref().map_or(0, |(days, _)| {
            days.iter().position(|d| d.today).unwrap_or(0)
        });
    }

    pub fn close_modal(&mut self) -> bool {
        self.title.take().is_some()
    }

    /// Clears the search; true when there was one.
    pub fn clear_search(&mut self) -> bool {
        let had = !self.search.is_empty();
        self.search.clear();
        self.suggestions.clear();
        self.typed += 1;
        had
    }

    /// The cover of a title that is only known by its place on the site.
    fn listed_cover(&self, site: &KuraSite, slug: &str) -> Option<ImageKey> {
        let series = self.series.get(&(site.clone(), slug.to_owned()))?;
        series.summary.cover_url.clone().map(ImageKey::Kura)
    }

    fn cover_of<'a>(&'a self, title: &'a KuraTitle) -> Option<ImageKey> {
        let known = self.series.get(&(title.site.clone(), title.slug.clone()));
        title
            .cover_url
            .as_ref()
            .or_else(|| known.and_then(|s| s.summary.cover_url.as_ref()))
            .map(|url| ImageKey::Kura(url.clone()))
    }
}

/// An answer with the generation it was asked in.
#[derive(Debug, Clone)]
pub enum Loaded {
    Sites(Result<Vec<KuraSite>, String>),
    Front(KuraSite, Result<KuraFront, String>),
    Catalog(KuraSite, Result<KuraCatalog, String>),
    Series(SeriesKey, Result<KuraSeries, String>),
    Calendar(Result<Vec<CalendarDay>, String>),
    Activity(Result<(Vec<KuraRequest>, KuraQueue), String>),
    Ordered(SeriesKey, Result<KuraOrdered, String>),
    Decided(Result<(), String>),
}

#[derive(Debug, Clone)]
pub enum Msg {
    WantImage(ImageKey),
    Loaded(u64, Loaded),
    Site(KuraSite),
    Search(String),
    /// Typing paused since this keystroke.
    LookUp(u64),
    /// The pointer or an arrow key picked a suggestion.
    Pick(usize),
    Move(i32),
    Submit,
    ClearSearch,
    Day(usize),
    /// Opens a title, with the episode it was found by.
    Open(KuraTitle, Option<(u32, u32)>),
    Close,
    WholeTitle,
    Episode,
    Season(u32),
    Language(Option<KuraLanguage>),
    Order,
    Decide(i64, RequestAction),
}

fn want(key: ImageKey) -> Msg {
    Msg::WantImage(key)
}

/// Runs a call of the core and hands its answer to this page.
fn ask<T: Send + 'static>(
    app: &App,
    future: impl Future<Output = musubi_core::Result<T>> + Send + 'static,
    wrap: impl Fn(Result<T, String>) -> Loaded + Send + 'static,
) -> Task<Message> {
    let generation = app.kura.generation;
    ui::perform(future, move |result| {
        Message::Kura(Msg::Loaded(generation, wrap(result)))
    })
}

fn load_sites(app: &App) -> Task<Message> {
    let core = app.core.clone();
    ask(app, async move { core.kura_sites().await }, Loaded::Sites)
}

fn load_front(app: &App, force: bool) -> Task<Message> {
    let Some(site) = app.kura.site.clone() else {
        return Task::none();
    };
    let mut tasks = Vec::new();
    let fresh = app
        .kura
        .fronts
        .get(&site)
        .is_some_and(|(_, at)| app.now - at < STALE_SECONDS);
    if force || !fresh {
        let (core, wanted, key) = (app.core.clone(), site.clone(), site.clone());
        tasks.push(ask(
            app,
            async move { core.kura_front(&wanted).await },
            move |r| Loaded::Front(key.clone(), r),
        ));
    }
    if force || !app.kura.catalogs.contains_key(&site) {
        let (core, wanted) = (app.core.clone(), site.clone());
        tasks.push(ask(
            app,
            async move { core.kura_catalog(&wanted).await },
            move |r| Loaded::Catalog(site.clone(), r),
        ));
    }
    Task::batch(tasks)
}

/// Reads the sites and their lists of titles, for the search over all of them.
pub fn load_catalogs(app: &App) -> Task<Message> {
    if app.auth.kura.is_none() {
        return Task::none();
    }
    if app.kura.sites.is_empty() {
        return load_sites(app);
    }
    let missing = app
        .kura
        .sites
        .iter()
        .filter(|site| !app.kura.catalogs.contains_key(site));
    Task::batch(missing.map(|site| {
        let (core, wanted, key) = (app.core.clone(), site.clone(), site.clone());
        ask(
            app,
            async move { core.kura_catalog(&wanted).await },
            move |r| Loaded::Catalog(key.clone(), r),
        )
    }))
}

/// The best titles for a search over all sites, taking turns between them.
pub fn matching<'a>(app: &'a App, query: &str, limit: usize) -> Vec<&'a KuraTitle> {
    let state = &app.kura;
    let mut lists: Vec<_> = state
        .sites
        .iter()
        .filter_map(|site| state.catalogs.get(site))
        .map(|catalog| catalog.suggest(query, limit).into_iter())
        .collect();
    let mut found = Vec::new();
    while found.len() < limit {
        let before = found.len();
        found.extend(lists.iter_mut().filter_map(Iterator::next));
        if found.len() == before {
            break;
        }
    }
    found.truncate(limit);
    found
}

/// Reads the pages of these titles, because the list of a site has no covers.
pub fn look_up_titles(app: &App, titles: &[KuraTitle]) -> Task<Message> {
    let keys = titles.iter().map(|t| (t.site.clone(), t.slug.clone()));
    Task::batch(keys.map(|key| load_series(app, key)))
}

fn load_calendar(app: &App, force: bool) -> Task<Message> {
    let fresh = app
        .kura
        .calendar
        .as_ref()
        .is_some_and(|(_, at)| app.now - at < STALE_SECONDS);
    if fresh && !force {
        return Task::none();
    }
    let core = app.core.clone();
    ask(
        app,
        async move { core.kura_calendar().await },
        Loaded::Calendar,
    )
}

fn load_activity(app: &mut App) -> Task<Message> {
    if app.kura.polling {
        return Task::none();
    }
    app.kura.polling = true;
    app.kura.polled_at = app.now;
    let core = app.core.clone();
    ask(
        app,
        async move { tokio::try_join!(core.kura_requests(), core.kura_queue()) },
        Loaded::Activity,
    )
}

fn load_series(app: &App, key: SeriesKey) -> Task<Message> {
    if app.kura.series.contains_key(&key) {
        return Task::none();
    }
    let (core, (site, slug)) = (app.core.clone(), key.clone());
    ask(
        app,
        async move { core.kura_series(&site, &slug).await },
        move |r| Loaded::Series(key.clone(), r),
    )
}

/// Loads what the visible Kura page shows. `force` also reads again what is still fresh.
pub fn load(app: &mut App, force: bool) -> Task<Message> {
    if app.auth.kura.is_none() {
        return Task::none();
    }
    match app.page {
        Page::KuraDiscover => {
            app.kura.front_error = None;
            Task::batch([load_sites(app), load_front(app, force)])
        }
        Page::KuraCalendar => {
            app.kura.calendar_error = None;
            load_calendar(app, force)
        }
        Page::KuraRequests => load_activity(app),
        _ => Task::none(),
    }
}

/// Called every second: keeps the queue moving while someone looks at it.
pub fn tick(app: &mut App) -> Task<Message> {
    let visible = app.page == Page::KuraRequests && app.window.is_some() && !app.video.is_active();
    if visible && app.auth.kura.is_some() && app.now - app.kura.polled_at >= POLL_SECONDS {
        return load_activity(app);
    }
    Task::none()
}

fn suggest(state: &mut State) {
    state.suggestions = state
        .site
        .as_ref()
        .and_then(|site| state.catalogs.get(site))
        .map(|catalog| {
            let found = catalog.suggest(&state.search, SUGGESTIONS);
            found.into_iter().cloned().collect()
        })
        .unwrap_or_default();
    state.picked = 0;
}

fn open(app: &mut App, title: KuraTitle, episode: Option<(u32, u32)>) -> Task<Message> {
    let key = (title.site.clone(), title.slug.clone());
    app.kura.title = Some(title::State::new(title, episode));
    load_series(app, key)
}

fn loaded(app: &mut App, answer: Loaded) -> Task<Message> {
    let now = app.now;
    let state = &mut app.kura;
    match answer {
        Loaded::Sites(Ok(sites)) => {
            // The account may have become an admin, or stopped being one.
            app.auth = app.core.auth_status();
            let known = state.site.as_ref().is_some_and(|s| sites.contains(s));
            if !known {
                state.site = sites.first().cloned();
            }
            state.sites = sites;
            if app.page == Page::Search {
                return load_catalogs(app);
            }
            if !known {
                return load_front(app, false);
            }
        }
        Loaded::Sites(Err(error)) => state.front_error = Some(error),
        Loaded::Front(site, Ok(front)) => {
            state.fronts.insert(site, (front, now));
            return look_up_listed(app);
        }
        Loaded::Front(site, Err(error)) => {
            if state.site.as_ref() == Some(&site) {
                state.front_error = Some(error);
            }
        }
        Loaded::Catalog(site, Ok(catalog)) => {
            state.catalog_error = false;
            state.catalogs.insert(site, catalog);
            // Someone may have typed before the list was there.
            suggest(state);
            return look_up(app);
        }
        Loaded::Catalog(_, Err(error)) => {
            tracing::warn!(%error, "Kura's title list could not be read");
            state.catalog_error = true;
        }
        Loaded::Series(key, Ok(series)) => {
            state.series.insert(key, series);
        }
        Loaded::Series(key, Err(error)) => {
            // For a suggestion only its cover is missing; an open dialog needs the seasons.
            if let Some(title) = state.title.as_mut().filter(|t| t.is(&key)) {
                title.error = Some(error);
            }
        }
        Loaded::Calendar(Ok(days)) => {
            if state.calendar.is_none() {
                state.day = days.iter().position(|d| d.today).unwrap_or(0);
            }
            state.day = state.day.min(days.len().saturating_sub(1));
            state.calendar = Some((days, now));
        }
        Loaded::Calendar(Err(error)) => state.calendar_error = Some(error),
        Loaded::Activity(result) => {
            state.polling = false;
            match result {
                Ok((requests, queue)) => {
                    state.requests = Some(requests);
                    state.queue = Some(queue);
                    state.poll_error = None;
                    return look_up_listed(app);
                }
                Err(error) => state.poll_error = Some(error),
            }
        }
        Loaded::Ordered(key, Ok(ordered)) => {
            if state.title.as_ref().is_some_and(|t| t.is(&key)) {
                state.title = None;
            }
            match ordered {
                KuraOrdered::Requested => app.toast("Request sent to Kura", true),
                KuraOrdered::Queued(0) => {
                    app.toast("Nothing to add, Kura has these episodes already", true);
                }
                KuraOrdered::Queued(1) => app.toast("1 episode added to the queue", true),
                KuraOrdered::Queued(n) => {
                    app.toast(format!("{n} episodes added to the queue"), true);
                }
            }
            // Its list shows the order at once instead of after the next round.
            app.kura.polled_at = 0;
        }
        Loaded::Ordered(key, Err(error)) => match state.title.as_mut().filter(|t| t.is(&key)) {
            Some(title) => {
                title.sending = false;
                title.error = Some(error);
            }
            None => app.toast(error, false),
        },
        Loaded::Decided(result) => {
            app.kura.polled_at = 0;
            app.report(result);
        }
    }
    Task::none()
}

/// Covers looked up for the requests, the queue and the latest episodes at most.
const LISTED: usize = 60;

/// Reads the pages of titles that are only known by their place on the site once: only those
/// have their covers.
fn look_up_listed(app: &mut App) -> Task<Message> {
    let state = &app.kura;
    let requests = state.requests.iter().flatten();
    let requested = requests
        .filter(|r| r.matched)
        .map(|r| (r.site.clone(), r.slug.clone()));
    let queue = state.queue.as_ref().map(KuraQueue::titles);
    let queued = queue.into_iter().flatten().map(|t| (t.site, t.slug));
    let mut keys: Vec<SeriesKey> = Vec::new();
    let front = state.site.as_ref().and_then(|site| state.fronts.get(site));
    let released = front.map(|(front, _)| release_cards(&front.releases));
    let released = released.into_iter().flatten().take(discover::RELEASES);
    let released = released.map(|card| (card.release.site, card.release.slug));
    for key in queued.chain(requested).chain(released) {
        let known = state.series.contains_key(&key) || state.looked_up.contains(&key);
        if !known && !keys.contains(&key) && state.looked_up.len() + keys.len() < LISTED {
            keys.push(key);
        }
    }
    app.kura.looked_up.extend(keys.iter().cloned());
    let app = &*app;
    Task::batch(keys.into_iter().map(|key| load_series(app, key)))
}

/// Reads the pages of the suggestions: the full list of a site has no covers.
fn look_up(app: &App) -> Task<Message> {
    let wanted = app.kura.suggestions.iter();
    Task::batch(wanted.map(|t| load_series(app, (t.site.clone(), t.slug.clone()))))
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::WantImage(key) => return app.want_image(key),
        Msg::Loaded(generation, answer) => {
            if generation == app.kura.generation {
                return loaded(app, answer);
            }
        }
        Msg::Site(site) => {
            app.kura.site = Some(site);
            app.kura.front_error = None;
            suggest(&mut app.kura);
            app.view_changed();
            return Task::batch([load_front(app, false), look_up(app)]);
        }
        Msg::Search(value) => {
            let state = &mut app.kura;
            state.search = value;
            state.typed += 1;
            suggest(state);
            let typed = state.typed;
            return Task::perform(tokio::time::sleep(LOOK_UP_AFTER), move |()| {
                Message::Kura(Msg::LookUp(typed))
            });
        }
        Msg::LookUp(typed) => {
            if typed == app.kura.typed {
                return look_up(app);
            }
        }
        Msg::Pick(index) => app.kura.picked = index,
        Msg::Move(step) => {
            let count = app.kura.suggestions.len() as i32;
            if app.page == Page::KuraDiscover && app.kura.title.is_none() && count > 0 {
                app.kura.picked = (app.kura.picked as i32 + step).rem_euclid(count) as usize;
            }
        }
        Msg::Submit => {
            if let Some(title) = app.kura.suggestions.get(app.kura.picked).cloned() {
                return open(app, title, None);
            }
        }
        Msg::ClearSearch => {
            app.kura.clear_search();
        }
        Msg::Day(index) => {
            app.kura.day = index;
            let day = iced::widget::selector::id(calendar::section(index));
            return iced::widget::selector::find(day).then(|found| match found {
                // The page scrolls below the bar.
                Some(day) => ui::scroll_to(ui::Scrolled {
                    id: ui::PAGE_SCROLL,
                    offset: AbsoluteOffset {
                        x: 0.0,
                        y: day.bounds().y - topbar::HEIGHT,
                    },
                }),
                None => Task::none(),
            });
        }
        Msg::Open(title, episode) => return open(app, title, episode),
        Msg::Close => {
            app.kura.close_modal();
        }
        Msg::WholeTitle | Msg::Episode | Msg::Season(_) | Msg::Language(_) => {
            if let Some(title) = &mut app.kura.title {
                title.choose(&msg);
            }
        }
        Msg::Order => {
            let Some(title) = app.kura.title.as_mut().filter(|t| t.can_send()) else {
                return Task::none();
            };
            title.sending = true;
            title.error = None;
            let (key, order) = (title.key(), title.order());
            let core = app.core.clone();
            return ask(
                app,
                async move { core.kura_order(&order).await },
                move |r| Loaded::Ordered(key.clone(), r),
            );
        }
        Msg::Decide(id, action) => {
            let core = app.core.clone();
            return ask(
                app,
                async move { core.kura_decide(id, action).await },
                Loaded::Decided,
            );
        }
    }
    Task::none()
}

pub fn view(app: &App) -> Element<'_, Message> {
    match app.page {
        Page::KuraCalendar => calendar::view(app),
        Page::KuraRequests => requests::view(app),
        _ => discover::view(app),
    }
    .map(Message::Kura)
}

/// Frame of a Kura page: a header that stays, and the content below it.
fn page<'a>(header: Element<'a, Msg>, content: Element<'a, Msg>) -> Element<'a, Msg> {
    column![
        container(header).padding(iced::Padding {
            top: 0.0,
            right: ui::PAGE_PADDING,
            bottom: theme::S4,
            left: ui::PAGE_PADDING,
        }),
        content,
    ]
    .into()
}

/// Covers of titles from any site, for the search.
pub fn cards<'a>(app: &'a App, titles: Vec<&'a KuraTitle>) -> Element<'a, Msg> {
    discover::grid(app, titles)
}

/// Content of a page with the side padding they share.
fn padded<'a>(content: impl Into<Element<'a, Msg>>) -> Element<'a, Msg> {
    container(content)
        .padding(iced::Padding {
            top: 0.0,
            right: ui::PAGE_PADDING,
            bottom: theme::S6,
            left: ui::PAGE_PADDING,
        })
        .width(Fill)
        .into()
}

/// A line that says what is wrong or still on its way.
fn note<'a>(error: Option<&'a str>, loading: &'a str) -> Element<'a, Msg> {
    padded(match error {
        Some(error) => ui::error_line(error),
        None => ui::muted(loading),
    })
}

/// The languages of an episode as small tags.
fn languages<'a>(languages: impl IntoIterator<Item = KuraLanguage>) -> Element<'a, Msg> {
    let tags = languages.into_iter().map(|language| {
        let short = match language {
            KuraLanguage::GermanDub => "DE",
            KuraLanguage::GermanSub => "DE sub",
            KuraLanguage::EnglishSub => "EN sub",
            KuraLanguage::English => "EN",
            KuraLanguage::Unknown => "Other",
        };
        ui::tag(short, theme::TEXT_2)
    });
    Row::with_children(tags).spacing(theme::S1).into()
}

/// Mark of a title that is in a library of the server.
fn in_library<'a>() -> Element<'a, Msg> {
    row![
        ui::icon(crate::icons::Icon::CheckCircle, 14.0, theme::OK),
        text("In your library")
            .size(theme::T_LABEL)
            .color(theme::TEXT_2),
    ]
    .spacing(theme::S1)
    .align_y(Center)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use musubi_core::{Core, CoreOptions, Paths};

    async fn app(dir: &std::path::Path) -> App {
        let core = Core::open(Paths::under(dir).unwrap(), CoreOptions::default())
            .await
            .unwrap();
        App::boot(core, None, false).0
    }

    fn title(name: &str) -> KuraTitle {
        KuraTitle {
            site: KuraSite::aniworld(),
            slug: name.to_lowercase(),
            title: name.to_owned(),
            cover_url: None,
            downloaded: false,
            aliases: vec![],
        }
    }

    #[tokio::test]
    async fn typing_suggests_and_the_arrows_walk_around() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.page = Page::KuraDiscover;
        app.kura.site = Some(KuraSite::aniworld());
        let _ = update(&mut app, Msg::Search("bo".into()));
        assert!(app.kura.suggestions.is_empty(), "the list is not there yet");

        let catalog = KuraCatalog::new(vec![title("Bocchi"), title("Boruto"), title("Frieren")]);
        let answer = Loaded::Catalog(KuraSite::aniworld(), Ok(catalog));
        let _ = update(&mut app, Msg::Loaded(0, answer));
        assert_eq!(app.kura.suggestions.len(), 2);

        let _ = update(&mut app, Msg::Move(-1));
        assert_eq!(app.kura.picked, 1);
        let _ = update(&mut app, Msg::Submit);
        assert!(app.kura.title.is_some());
        let _ = app.update(Message::Escape);
        assert!(app.kura.title.is_none(), "first the dialog");
        assert!(!app.kura.search.is_empty());
        let _ = app.update(Message::Escape);
        assert!(app.kura.search.is_empty(), "then the search");
    }

    #[tokio::test]
    async fn answers_of_a_server_that_was_left_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path()).await;
        app.kura.reset();
        let late = Loaded::Activity(Ok((vec![], KuraQueue::default())));
        let _ = update(&mut app, Msg::Loaded(0, late));
        assert!(app.kura.requests.is_none());
    }
}
