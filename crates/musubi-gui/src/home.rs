//! Home in the style of a media centre: a large banner (see [`hero`]) and shelves.

use std::time::{Duration, Instant};

use iced::widget::{button, center, column, container, hover, stack, text};
use iced::{Element, Fill, Padding, Subscription, Task, mouse};
use musubi_core::HomeShelves;
use musubi_core::domain::{LibraryItem, ShelfItem};

use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::{hero, library, motion, theme, ui};

const SHELF_PADDING: Padding = Padding {
    top: 0.0,
    right: ui::PAGE_PADDING,
    bottom: 0.0,
    left: ui::PAGE_PADDING,
};
/// Inset of the cards of a shelf. With the space between them it makes the gap covers have
/// everywhere.
const CARD_PADDING: f32 = (ui::GAP - theme::S3) / 2.0;
/// The pointer must travel this far before a press is a drag and not a click on a card.
const DRAG_THRESHOLD: f32 = 6.0;
/// Seconds in which a glide covers about two thirds of what is left of it.
const GLIDE_TAU: f32 = 0.12;
/// A flick carries the shelf on by this many seconds of its speed.
const FLICK: f32 = 0.3;
const FLICK_MAX: f32 = 2400.0;
/// A pointer that rested this long before the release was placed, not flicked.
const REST: Duration = Duration::from_millis(80);

/// A shelf held with the mouse button.
struct Drag {
    shelf: &'static str,
    /// Pointer position and time of the last movement; `None` until the first one.
    last: Option<(f32, Instant)>,
    travelled: f32,
    /// Pixels per second, smoothed.
    velocity: f32,
}

#[derive(Default)]
pub struct State {
    shelves: HomeShelves,
    pub hero: hero::State,
    loading: bool,
    /// The shelf under the pointer.
    hovered: Option<&'static str>,
    drag: Option<Drag>,
    /// The last press turned into a drag, so the click that ends it must not open a card.
    dragged: bool,
    /// A shelf easing towards its target and the distance it still has to go.
    glide: Option<(&'static str, f32)>,
    /// How far the shelves have grown while the banner scrolls away, from 0 to 1.
    grown: f32,
}

/// How much larger the shelves get once the banner scrolls away.
const GROWTH: f32 = 0.25;
/// They are done after this share of the window, well before the first one is in full view.
const GROWN_AFTER: f32 = 0.33;
/// Longest step they grow by at once, so they never jump after a pause.
const FRAME: Duration = Duration::from_millis(34);

#[derive(Debug, Clone)]
pub enum Msg {
    WantImage(ImageKey),
    Loaded(Result<HomeShelves, String>),
    Play(ShelfItem),
    Open(ShelfItem),
    /// Carries the navigation generation of the click: whoever switched pages meanwhile
    /// must not be thrown back into a detail page.
    Opened(u64, Result<LibraryItem, String>),
    /// Something about the banner.
    Hero(hero::Msg),
    /// Scrolls a shelf sideways.
    Scroll(&'static str, f32),
    /// The page or a shelf moved.
    Scrolled(ui::Scrolled),
    /// The pointer entered a shelf, or left it.
    Hover(Option<&'static str>),
    Pressed,
    /// The pointer's horizontal position while a shelf is held.
    Moved(f32),
    Released,
}

fn on_press(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    matches!(
        event,
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    )
    .then_some(Message::Home(Msg::Pressed))
}

fn on_drag(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    let iced::Event::Mouse(event) = event else {
        return None;
    };
    let msg = match event {
        mouse::Event::CursorMoved { position } => Msg::Moved(position.x),
        mouse::Event::ButtonReleased(mouse::Button::Left) | mouse::Event::CursorLeft => {
            Msg::Released
        }
        _ => return None,
    };
    Some(Message::Home(msg))
}

/// Raw pointer events for dragging a shelf. Cards are buttons and swallow the press, so a
/// widget around them never sees it. Movement is only listened to while a shelf is held.
pub fn subscription(state: &State) -> Subscription<Message> {
    if state.drag.is_some() {
        iced::event::listen_with(on_drag)
    } else if state.hovered.is_some() {
        iced::event::listen_with(on_press)
    } else {
        Subscription::none()
    }
}

/// How far a glide with `pending` pixels left moves within `dt`: fast first, then settling.
fn glide_step(pending: f32, dt: Duration) -> f32 {
    pending * (1.0 - (-dt.as_secs_f32() / GLIDE_TAU).exp())
}

/// Sends a shelf on its way by `distance` pixels, on top of what it still has to go.
fn glide(app: &mut App, shelf: &'static str, distance: f32) -> Task<Message> {
    if motion::reduced() {
        return ui::scroll_shelf(shelf, distance);
    }
    let pending = match app.home.glide {
        Some((gliding, pending)) if gliding == shelf => pending,
        _ => 0.0,
    };
    app.home.glide = Some((shelf, pending + distance));
    app.frame = Instant::now();
    Task::none()
}

/// The size the shelves should have where the page stands now. Without a banner or with
/// reduced motion there is only the large one.
fn growth_wanted(app: &App) -> f32 {
    if motion::reduced() || hero::picture(app).is_none() {
        return 1.0;
    }
    (app.scroll_of(ui::PAGE_SCROLL) / (app.size.height * GROWN_AFTER)).clamp(0.0, 1.0)
}

/// Gives the shelves their size at once, for a page that is new on screen.
pub fn settle(app: &mut App) {
    app.home.grown = growth_wanted(app);
}

/// Whether a shelf moves or all of them grow.
pub fn moving(app: &App) -> bool {
    app.home.glide.is_some() || (app.page == Page::Home && app.home.grown != growth_wanted(app))
}

/// The next size on the way from `grown` to `wanted`.
fn grow_step(grown: f32, wanted: f32, dt: Duration) -> f32 {
    let next = grown + glide_step(wanted - grown, dt.min(FRAME));
    if (wanted - next).abs() < 0.004 {
        wanted
    } else {
        next
    }
}

/// Width of a cover on a shelf right now.
fn cover(app: &App) -> f32 {
    ui::page_cover(app.size) * (1.0 + GROWTH * app.home.grown)
}

/// Moves a gliding shelf on by one frame, and the size of all of them.
pub fn frame(app: &mut App, dt: Duration) -> Task<Message> {
    if app.page == Page::Home {
        app.home.grown = grow_step(app.home.grown, growth_wanted(app), dt);
    }
    let Some((shelf, pending)) = app.home.glide else {
        return Task::none();
    };
    let step = glide_step(pending, dt);
    let left = pending - step;
    app.home.glide = (left.abs() > 0.5).then_some((shelf, left));
    ui::scroll_shelf(shelf, step)
}

pub fn load(app: &mut App) -> Task<Message> {
    if app.auth.jellyfin_user.is_none() {
        return Task::none();
    }
    app.home.loading = true;
    // The pointer may be anywhere by now; the shelf reports itself again when it is over one.
    app.home.hovered = None;
    app.home.drag = None;
    let core = app.core.clone();
    ui::perform(async move { core.home().await }, |r| {
        Message::Home(Msg::Loaded(r))
    })
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::WantImage(key) => return app.want_image(key),
        Msg::Loaded(result) => {
            app.home.loading = false;
            match result {
                Ok(shelves) => app.home.shelves = shelves,
                Err(error) => app.toast(error, false),
            }
        }
        Msg::Play(_) | Msg::Open(_) if app.home.dragged => {}
        Msg::Play(item) => {
            let core = app.core.clone();
            return ui::perform(
                async move {
                    let library = core.library_item(&item.library_id).await?;
                    let episode = item.is_episode.then_some(item.id.as_str());
                    core.play(&library, episode).await
                },
                Message::Notify,
            );
        }
        Msg::Open(item) => {
            let core = app.core.clone();
            let generation = app.nav_generation;
            return ui::perform(
                async move { core.library_item(&item.library_id).await },
                move |r| Message::Home(Msg::Opened(generation, r)),
            );
        }
        Msg::Opened(generation, _) if generation != app.nav_generation => {}
        Msg::Opened(_, Ok(item)) if app.page == Page::Home => {
            app.home.hovered = None;
            return library::open_detail(app, item);
        }
        Msg::Opened(_, Ok(_)) => {}
        Msg::Opened(_, Err(error)) => app.toast(error, false),
        Msg::Hero(msg) => return hero::update(app, msg),
        Msg::Scroll(id, step) => return glide(app, id, step),
        Msg::Scrolled(to) => app.scrolled(to),
        Msg::Hover(shelf) => {
            app.home.hovered = shelf;
            if shelf.is_none() && app.home.drag.is_none() {
                app.home.dragged = false;
            }
        }
        Msg::Pressed => {
            if let Some(shelf) = app.home.hovered {
                app.home.dragged = false;
                // Grabbing a shelf stops it.
                app.home.glide = None;
                app.home.drag = Some(Drag {
                    shelf,
                    last: None,
                    travelled: 0.0,
                    velocity: 0.0,
                });
            }
        }
        Msg::Moved(x) => {
            let Some(drag) = &mut app.home.drag else {
                return Task::none();
            };
            let now = Instant::now();
            let Some((last_x, at)) = drag.last.replace((x, now)) else {
                return Task::none();
            };
            // The cards follow the pointer, so the shelf scrolls the other way.
            let dx = last_x - x;
            let dt = now.duration_since(at).as_secs_f32().max(0.001);
            drag.travelled += dx.abs();
            drag.velocity = 0.6 * drag.velocity + 0.4 * dx / dt;
            if drag.travelled > DRAG_THRESHOLD {
                let shelf = drag.shelf;
                app.home.dragged = true;
                return ui::scroll_shelf(shelf, dx);
            }
        }
        Msg::Released => {
            if let Some(drag) = app.home.drag.take()
                && app.home.dragged
                && drag.last.is_some_and(|(_, at)| at.elapsed() < REST)
            {
                let flick = (drag.velocity * FLICK).clamp(-FLICK_MAX, FLICK_MAX);
                return glide(app, drag.shelf, flick);
            }
        }
    }
    Task::none()
}

fn want(key: ImageKey) -> Msg {
    Msg::WantImage(key)
}

fn wide_image(item: &ShelfItem) -> ImageKey {
    if item.has_image {
        ImageKey::Poster(item.id.clone())
    } else {
        ImageKey::Backdrop(item.library_id.clone())
    }
}

/// Time left of a started episode, e.g. `12 min left`.
fn remaining(item: &ShelfItem) -> Option<String> {
    let runtime = item.runtime_secs.filter(|r| *r > 0)?;
    (item.position_secs > 0).then(|| {
        let minutes = runtime.saturating_sub(item.position_secs).div_ceil(60);
        format!("{minutes} min left")
    })
}

fn play_overlay<'a>(item: &ShelfItem, size: (f32, f32)) -> Element<'a, Msg> {
    center(
        button(
            center(ui::icon(Icon::Play, 26.0, theme::BG))
                .width(58)
                .height(58),
        )
        .padding(0)
        .style(theme::play_overlay)
        .on_press(Msg::Play(item.clone())),
    )
    .width(size.0)
    .height(size.1)
    .into()
}

/// A card: the picture grows under the pointer, the text below stays. Both open the title.
fn card<'a>(
    item: &ShelfItem,
    picture: Element<'a, Msg>,
    words: Element<'a, Msg>,
    width: f32,
) -> Element<'a, Msg> {
    let open = |content| {
        button(content)
            .padding(0)
            .style(theme::bare)
            .on_press(Msg::Open(item.clone()))
    };
    container(column![picture, open(words).width(width)].spacing(theme::S2 + 2.0))
        .padding(CARD_PADDING)
        .into()
}

fn picture_button<'a>(item: &ShelfItem, picture: Element<'a, Msg>) -> Element<'a, Msg> {
    button(picture)
        .padding(0)
        .style(theme::bare)
        .on_press(Msg::Open(item.clone()))
        .into()
}

fn wide_card<'a>(app: &'a App, item: &ShelfItem) -> Element<'a, Msg> {
    let width = (cover(app) * ui::WIDE / ui::COVER).floor();
    let size = (width, (width * 9.0 / 16.0).floor());
    let fits = |font: f32| (width / (font * 0.56)) as usize;
    let picture = ui::picture(&app.images, Some(wide_image(item)), size.0, size.1, want);
    let image = ui::with_progress(picture, item.progress(), size, theme::WATCH);
    let detail = match (item.subtitle.as_deref(), remaining(item)) {
        (Some(subtitle), Some(left)) => {
            let rest = fits(theme::T_SMALL).saturating_sub(left.len() + 3);
            format!("{} · {left}", ui::ellipsize(subtitle, rest))
        }
        (Some(subtitle), None) => ui::ellipsize(subtitle, fits(theme::T_SMALL)),
        (None, Some(left)) => left,
        (None, None) => String::new(),
    };
    let words = column![
        text(ui::ellipsize(&item.title, fits(theme::T_CARD)))
            .size(theme::T_CARD)
            .font(theme::SEMIBOLD),
        text(detail).size(theme::T_SMALL).color(theme::TEXT_2),
    ]
    .spacing(3);
    let picture = hover(picture_button(item, image), play_overlay(item, size));
    card(item, motion::lift(picture), words.into(), size.0)
}

fn poster_card<'a>(app: &'a App, item: &ShelfItem) -> Element<'a, Msg> {
    let width = cover(app).floor();
    let size = (width, (width * 1.5).floor());
    let key = ImageKey::Poster(item.library_id.clone());
    let year = item.year.map(|y| y.to_string()).unwrap_or_default();
    let picture = ui::picture(&app.images, Some(key), size.0, size.1, want);
    let words = column![
        text(ui::ellipsize(
            &item.title,
            (width / (theme::T_BODY * 0.56)) as usize
        ))
        .size(theme::T_BODY)
        .font(theme::MEDIUM),
        ui::muted(year),
    ]
    .spacing(3);
    let picture = motion::lift(picture_button(item, picture));
    card(item, picture, words.into(), size.0)
}

/// The title in the banner and the height of its picture, while Home shows one.
pub fn banner_picture(app: &App) -> Option<(&str, f32)> {
    app.auth.jellyfin_user.as_ref()?;
    hero::picture(app)
}

/// Whether a trailer plays in the banner.
pub fn shows_clip(app: &App) -> bool {
    app.page == Page::Home && app.home.hero.plays()
}

/// IDs of the shelves with a genre.
const GENRES: [&str; 2] = ["home-genre-1", "home-genre-2"];

pub fn view(app: &App) -> Element<'_, Message> {
    page(app).map(Message::Home)
}

fn page(app: &App) -> Element<'_, Msg> {
    let shelves = &app.home.shelves;
    if app.auth.jellyfin_user.is_none() {
        return ui::empty_state(
            Icon::Home,
            "No Jellyfin server yet",
            "Log in to Jellyfin in Settings to see what to watch next.",
        );
    }
    let banner = hero::view(app);
    let genres = &app.home.hero.showcase.genres;
    let nothing = shelves.continue_watching.is_empty()
        && shelves.latest.is_empty()
        && shelves.favorites.is_empty()
        && genres.is_empty();
    if banner.is_none() && nothing {
        return if app.home.loading {
            container(ui::muted("Loading your library…"))
                .center_x(Fill)
                .padding([140.0, 0.0])
                .into()
        } else {
            ui::empty_state(
                Icon::Home,
                "Nothing to watch yet",
                "Titles appear here once your Jellyfin libraries have content.",
            )
        };
    }
    let events = || ui::ShelfEvents {
        on_step: Msg::Scroll,
        on_hover: Msg::Hover,
        on_scroll: Msg::Scrolled,
    };
    let mut content = column![].push(banner).spacing(theme::S5);
    // Each shelf comes in after the one above it.
    let mut place = 1;
    let mut shelf = |title, id, cards| {
        place += 3;
        let shelf = ui::shelf(title, id, cards, SHELF_PADDING, CARD_PADDING, events());
        motion::slide_up(shelf, place)
    };
    if !shelves.continue_watching.is_empty() {
        let cards = shelves.continue_watching.iter();
        content = content.push(shelf(
            "Continue Watching",
            "home-continue",
            cards.map(|i| wide_card(app, i)).collect(),
        ));
    }
    let posters = |items: &'_ [ShelfItem]| -> Vec<Element<'_, Msg>> {
        items.iter().map(|i| poster_card(app, i)).collect()
    };
    let rows = [
        ("Favorites", "home-favorites", &shelves.favorites),
        ("Recently Added", "home-latest", &shelves.latest),
    ];
    let genres = genres
        .iter()
        .zip(GENRES)
        .map(|((name, items), id)| (name.as_str(), id, items));
    for (title, id, items) in rows.into_iter().chain(genres) {
        if !items.is_empty() {
            content = content.push(shelf(title, id, posters(items)));
        }
    }
    let content = content.padding(iced::padding::bottom(theme::S6));
    // The picture lies under the shelves as well, so they overlap its lower end.
    match hero::backdrop(app) {
        Some(backdrop) => stack![content].push_under(backdrop).into(),
        None => stack![content].into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelves_grow_smoothly_and_come_to_rest() {
        let frame = Duration::from_millis(16);
        for (from, to) in [(0.0_f32, 1.0_f32), (1.0, 0.0), (0.3, 0.6)] {
            let mut grown = from;
            let mut frames = 0;
            while grown != to {
                let next = grow_step(grown, to, frame);
                assert!((next - to).abs() < (grown - to).abs());
                grown = next;
                frames += 1;
            }
            assert!((10..90).contains(&frames), "{frames}");
        }
        // A frame long after the last one is still a small step.
        assert!(grow_step(0.0, 1.0, Duration::from_secs(9)) < 0.3);
    }

    #[test]
    fn a_glide_starts_fast_settles_and_covers_its_distance() {
        let frame = Duration::from_millis(16);
        let mut pending = 820.0_f32;
        let first = glide_step(pending, frame);
        let mut frames = 0;
        while pending.abs() > 0.5 {
            let step = glide_step(pending, frame);
            assert!(step <= first && step > 0.0);
            pending -= step;
            frames += 1;
        }
        // Done in well under a second at 60 frames per second, without overshooting.
        assert!((20..60).contains(&frames), "{frames} frames");
        assert!(pending >= 0.0);
        // A long frame never jumps past the target, and a backwards glide mirrors it.
        assert!(glide_step(820.0, Duration::from_secs(5)) <= 820.0);
        assert_eq!(glide_step(-820.0, frame), -first);
    }
}
