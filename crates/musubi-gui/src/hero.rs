//! The banner on Home: titles drawn by chance that take turns, each with its picture, its
//! facts and what to do with it. Where the server has a trailer file, it plays silently
//! behind the text after a moment.

use std::time::Instant;

use iced::widget::{Space, button, column, container, mouse_area, row, stack, text};
use iced::{Bottom, Center, ContentFit, Element, Fill, Padding, Size, Task, Vector};
use iced_video_player::{Video, VideoPlayer};
use musubi_core::Showcase;
use musubi_core::domain::{Featured, Trailer};

use crate::app::{App, Message, Page};
use crate::icons::Icon;
use crate::images::ImageKey;
use crate::motion::{self, Backdrop, Entrance};
use crate::video::{self, Prepared};
use crate::{home, library, theme, ui};

/// Seconds a title stays, and after how many its trailer starts.
const DWELL: u32 = 10;
const TRAILER_AFTER: u32 = 3;
/// How far the picture reaches below the banner, fading out behind the first shelf.
pub const OVERHANG: f32 = 170.0;
/// Share of the window the banner takes. The name of the first shelf and the top of its
/// cards stay in view below.
const SHARE: f32 = 0.9;
const MIN: f32 = 420.0;
/// Room for the lettering of a title.
const LETTERING: Size = Size::new(620.0, 250.0);
const TEXT_WIDTH: f32 = 620.0;
/// Height of the buttons.
const BUTTON: f32 = 40.0;
/// The text comes in by parts, this many.
const PARTS: usize = 6;

/// A trailer that plays in the banner.
struct Clip {
    video: Video,
    /// The title it belongs to.
    index: usize,
}

pub struct State {
    pub showcase: Showcase,
    shown: usize,
    /// Seconds the title has been on show while the user could see it.
    dwell: u32,
    /// The pointer is on the buttons: nothing changes under it.
    held: bool,
    /// When the title came on; its text fades in from then.
    entered: Instant,
    clip: Option<Clip>,
    /// Counts the trailers asked for. A late one that nobody waits for is thrown away.
    asked: u64,
    opening: bool,
    muted: bool,
    /// The user stopped the trailers in the banner, until the app starts again.
    stopped: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            showcase: Showcase::default(),
            shown: 0,
            dwell: 0,
            held: false,
            entered: Instant::now(),
            clip: None,
            asked: 0,
            opening: false,
            muted: true,
            stopped: false,
        }
    }
}

impl State {
    fn featured(&self) -> Option<&Featured> {
        self.showcase.banner.get(self.shown)
    }

    /// Whether a trailer plays in place of the picture.
    pub fn plays(&self) -> bool {
        self.clip.as_ref().is_some_and(|c| c.index == self.shown)
    }

    /// Ends the trailer in the banner, or its loading.
    pub fn stop(&mut self) {
        self.clip = None;
        self.opening = false;
        self.asked += 1;
    }

    fn step(&self, by: isize) -> usize {
        let count = self.showcase.banner.len().max(1) as isize;
        (self.shown as isize + by).rem_euclid(count) as usize
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(Result<Showcase, String>),
    Show(usize),
    Hold(bool),
    Watch,
    Open,
    Trailer,
    Favorite,
    /// The trailer that was asked for under this number.
    ClipReady(u64, Result<Prepared, String>),
    ClipEnded,
    Mute,
    StopClip,
}

pub fn load(app: &App) -> Task<Message> {
    if app.auth.jellyfin_user.is_none() {
        return Task::none();
    }
    let core = app.core.clone();
    ui::perform(async move { core.showcase().await }, |r| {
        send(Msg::Loaded(r))
    })
}

fn send(msg: Msg) -> Message {
    Message::Home(home::Msg::Hero(msg))
}

/// Height of the banner in a window of this size.
pub fn height(window: Size) -> f32 {
    (window.height * SHARE).max(MIN)
}

/// The title on show and the height of its picture.
pub fn picture(app: &App) -> Option<(&str, f32)> {
    let featured = app.home.hero.featured()?;
    Some((featured.item.id.as_str(), height(app.size) + OVERHANG))
}

/// Whether the text of the banner is still coming in.
pub fn entering(app: &App) -> bool {
    app.page == Page::Home
        && motion::staggered(
            app.frame.saturating_duration_since(app.home.hero.entered),
            PARTS,
        ) < 1.0
}

/// Whether the user looks at the banner: nothing lies over it and it is scrolled into view.
fn watched(app: &App) -> bool {
    app.page == Page::Home
        && app.focused
        && app.window.is_some()
        && app.undisturbed()
        && app.scroll_of(ui::PAGE_SCROLL) < height(app.size) * 0.5
}

/// Asks for the pictures of the title on show and of its neighbours.
fn pictures(app: &mut App) -> Task<Message> {
    let hero = &app.home.hero;
    let ids: Vec<String> = [0, 1, -1]
        .into_iter()
        .filter_map(|by| hero.showcase.banner.get(hero.step(by)))
        .map(|featured| featured.item.id.clone())
        .collect();
    let keys = ids.into_iter().flat_map(|id| {
        [
            ImageKey::Backdrop(id.clone()),
            ImageKey::Frost(id.clone()),
            ImageKey::Logo(id),
        ]
    });
    Task::batch(keys.map(|key| app.want_image(key)).collect::<Vec<_>>())
}

fn show(app: &mut App, index: usize) -> Task<Message> {
    let hero = &mut app.home.hero;
    hero.stop();
    hero.shown = index;
    hero.dwell = 0;
    app.frame = Instant::now();
    app.home.hero.entered = app.frame;
    pictures(app)
}

/// Lets the title on show make its entrance once more.
pub fn enter(app: &mut App) -> Task<Message> {
    let shown = app.home.hero.shown;
    show(app, shown)
}

fn open_clip(app: &mut App) -> Task<Message> {
    let Some(item) = app.home.hero.featured().map(|f| f.item.clone()) else {
        return Task::none();
    };
    let hero = &mut app.home.hero;
    hero.stop();
    hero.opening = true;
    let asked = hero.asked;
    let core = app.core.clone();
    Task::perform(
        async move {
            let request = core
                .trailer(&item.id, &item.name)
                .await
                .map_err(|e| e.to_string())?;
            video::prepare_clip(request).await
        },
        move |result| send(Msg::ClipReady(asked, result)),
    )
}

/// One second passed.
pub fn tick(app: &mut App) -> Task<Message> {
    if app.home.hero.showcase.banner.is_empty() {
        return Task::none();
    }
    let watched = watched(app);
    if let Some(clip) = &mut app.home.hero.clip
        && clip.video.paused() == watched
        && !clip.video.eos()
    {
        clip.video.set_paused(!watched);
    }
    // Without motion the banner only changes when the user asks for it.
    if !watched || motion::reduced() {
        return Task::none();
    }
    let trailers = app.config.ui.banner_trailers && app.plays_video();
    let hero = &mut app.home.hero;
    if hero.held || hero.opening || hero.clip.is_some() {
        return Task::none();
    }
    hero.dwell += 1;
    let has_file = hero
        .featured()
        .is_some_and(|featured| featured.trailer == Some(Trailer::File));
    if hero.dwell == TRAILER_AFTER && has_file && trailers && !hero.stopped {
        return open_clip(app);
    }
    if hero.dwell >= DWELL && hero.showcase.banner.len() > 1 {
        let next = hero.step(1);
        return show(app, next);
    }
    Task::none()
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::Loaded(Ok(showcase)) => {
            app.home.hero.showcase = showcase;
            return show(app, 0);
        }
        // The shelves below report the same trouble with the server.
        Msg::Loaded(Err(error)) => tracing::warn!(%error, "could not load the banner"),
        Msg::Show(index) => return show(app, index),
        Msg::Hold(held) => app.home.hero.held = held,
        Msg::Watch => {
            let Some(id) = app.home.hero.featured().map(|f| f.item.id.clone()) else {
                return Task::none();
            };
            let core = app.core.clone();
            return ui::perform(
                async move {
                    // Fresh from the server: it may have been watched since the draw.
                    let item = core.library_item(&id).await?;
                    core.play(&item, None).await
                },
                Message::Notify,
            );
        }
        Msg::Open => {
            if let Some(item) = app.home.hero.featured().map(|f| f.item.clone()) {
                app.home.hero.stop();
                return library::open_detail(app, item);
            }
        }
        Msg::Trailer => {
            let Some(featured) = app.home.hero.featured().cloned() else {
                return Task::none();
            };
            match featured.trailer {
                Some(Trailer::File) => {
                    app.home.hero.stop();
                    let core = app.core.clone();
                    let item = featured.item;
                    return ui::perform(
                        async move { core.play_trailer(&item.id, &item.name).await },
                        Message::Notify,
                    );
                }
                Some(Trailer::Web(url)) => {
                    if open::that_detached(url).is_err() {
                        app.toast("Could not open the browser", false);
                    }
                }
                None => {}
            }
        }
        Msg::Favorite => {
            if let Some(item) = app.home.hero.featured().map(|f| &f.item) {
                let change = library::Msg::SetFavorite(item.id.clone(), !item.favorite);
                return library::update(app, change);
            }
        }
        Msg::ClipReady(asked, result) => {
            let hero = &mut app.home.hero;
            if asked != hero.asked {
                if let Ok(late) = result {
                    video::discard(&late);
                }
                return Task::none();
            }
            hero.opening = false;
            match result.and_then(|ready| video::open_clip(ready, hero.muted)) {
                Ok(video) => {
                    hero.clip = Some(Clip {
                        video,
                        index: hero.shown,
                    });
                }
                Err(error) => tracing::warn!(%error, "could not play a trailer in the banner"),
            }
        }
        Msg::ClipEnded => {
            let next = app.home.hero.step(1);
            return show(app, next);
        }
        Msg::Mute => {
            let hero = &mut app.home.hero;
            hero.muted = !hero.muted;
            if let Some(clip) = &mut hero.clip {
                clip.video.set_muted(hero.muted);
            }
        }
        Msg::StopClip => {
            app.home.hero.stop();
            app.home.hero.stopped = true;
        }
    }
    Task::none()
}

/// Shows a changed heart on the title in the banner.
pub fn set_favorite_shown(app: &mut App, id: &str, favorite: bool) {
    let banner = &mut app.home.hero.showcase.banner;
    for featured in banner.iter_mut().filter(|f| f.item.id == id) {
        featured.item.favorite = favorite;
    }
}

fn want(key: ImageKey) -> home::Msg {
    home::Msg::WantImage(key)
}

fn plural(count: u32, one: &str) -> String {
    let ending = if count == 1 { "" } else { "s" };
    format!("{count} {one}{ending}")
}

/// Year, length and rating.
fn facts<'a>(featured: &Featured, opacity: f32) -> Element<'a, home::Msg> {
    let color = theme::alpha(theme::TEXT, 0.82 * opacity);
    let item = &featured.item;
    let minutes = item
        .runtime_secs
        .filter(|_| featured.episodes.is_none())
        .map(|secs| format!("{} min", secs / 60));
    let words = [
        item.year.map(|year| year.to_string()),
        featured.seasons.map(|n| plural(n, "Season")),
        featured.episodes.map(|n| plural(n, "Episode")),
        minutes,
    ];
    let mut line = row(words
        .into_iter()
        .flatten()
        .map(|word| text(word).size(theme::T_CARD).color(color).into()))
    .spacing(theme::S4 + theme::S1)
    .align_y(Center);
    if let Some(rating) = item.community_rating {
        line = line.push(
            row![
                ui::icon(Icon::Star, 15.0, color),
                text(format!("{rating:.1}"))
                    .size(theme::T_CARD)
                    .color(color),
            ]
            .spacing(5)
            .align_y(Center),
        );
    }
    line.into()
}

fn genres<'a>(featured: &Featured, opacity: f32) -> Element<'a, home::Msg> {
    let pills = featured.item.genres.iter().take(4).map(|genre| {
        container(
            text(genre.clone())
                .size(theme::T_SMALL)
                .font(theme::MEDIUM)
                .color(theme::alpha(theme::TEXT, opacity)),
        )
        .padding([4.0, 11.0])
        .style(theme::faded_fact(opacity))
        .into()
    });
    row(pills).spacing(theme::S2).into()
}

/// A square button on the picture that shows only an icon.
fn small<'a>(glyph: Icon, color: iced::Color, tip: &'a str, msg: Msg) -> Element<'a, home::Msg> {
    ui::with_tip(
        button(container(ui::icon(glyph, 16.0, color)).center(BUTTON))
            .padding(0)
            .style(theme::over_picture)
            .on_press(home::Msg::Hero(msg)),
        tip,
    )
}

fn labelled<'a>(
    glyph: Icon,
    label: &'a str,
    style: ui::ButtonStyle,
    color: iced::Color,
    msg: Msg,
) -> Element<'a, home::Msg> {
    let words = row![
        ui::icon(glyph, 16.0, color),
        text(label)
            .size(theme::T_CARD)
            .font(theme::SEMIBOLD)
            .color(color),
    ]
    .spacing(theme::S2 + 2.0)
    .align_y(Center);
    button(container(words).center_y(Fill))
        .height(BUTTON)
        .padding([0.0, 18.0])
        .style(style)
        .on_press(home::Msg::Hero(msg))
        .into()
}

fn actions<'a>(app: &App, featured: &Featured) -> Element<'a, home::Msg> {
    let hero = &app.home.hero;
    let watch = if featured.item.position_secs > 0 {
        "Resume"
    } else {
        "Watch Now"
    };
    let trailer = match &featured.trailer {
        Some(Trailer::File) => app.plays_video(),
        Some(Trailer::Web(_)) => true,
        None => false,
    };
    let (heart, tint, tip) = if featured.item.favorite {
        (Icon::HeartFilled, theme::WATCH, "Remove from favorites")
    } else {
        (Icon::Heart, theme::TEXT, "Add to favorites")
    };
    let sound = if hero.muted {
        (Icon::VolumeOff, "Sound on")
    } else {
        (Icon::Volume, "Sound off")
    };
    let clip = hero.plays().then(|| {
        row![
            small(sound.0, theme::TEXT, sound.1, Msg::Mute),
            small(Icon::Stop, theme::TEXT, "Stop the trailer", Msg::StopClip),
        ]
        .spacing(theme::S2)
    });
    let buttons = row![labelled(
        Icon::Play,
        watch,
        theme::primary,
        theme::BG,
        Msg::Watch
    )]
    .push(trailer.then(|| {
        labelled(
            Icon::Trailer,
            "Trailer",
            theme::over_picture,
            theme::TEXT,
            Msg::Trailer,
        )
    }))
    .push(small(heart, tint, tip, Msg::Favorite))
    .push(clip)
    .spacing(theme::S2 + 2.0);
    mouse_area(buttons)
        .on_enter(home::Msg::Hero(Msg::Hold(true)))
        .on_exit(home::Msg::Hero(Msg::Hold(false)))
        .into()
}

/// The text of the banner. Its parts come in one after another.
fn words<'a>(app: &'a App, featured: &'a Featured) -> Element<'a, home::Msg> {
    let elapsed = app.frame.saturating_duration_since(app.home.hero.entered);
    let seen = |part| motion::staggered(elapsed, part);
    let key = app.home.hero.shown as u64;
    let part = |index: u32, content: Element<'a, home::Msg>| {
        motion::enter(
            content,
            Entrance {
                from: Vector::new(-26.0, 0.0),
                delay: motion::STAGGER * index,
                key,
                ..Entrance::default()
            },
        )
    };
    let item = &featured.item;
    let title = button(ui::title_art(
        &app.images,
        &item.id,
        &item.name,
        LETTERING,
        seen(0),
        want,
    ))
    .padding(0)
    .style(theme::bare)
    .on_press(home::Msg::Hero(Msg::Open));
    let story = item
        .overview
        .as_deref()
        .filter(|story| !story.is_empty())
        .map(|story| {
            part(
                3,
                container(
                    text(ui::ellipsize(story, 175))
                        .size(theme::T_CARD)
                        .line_height(1.5)
                        .color(theme::alpha(theme::TEXT, 0.8 * seen(3))),
                )
                .max_width(TEXT_WIDTH)
                .into(),
            )
        });
    column![part(0, title.into())]
        .push((!item.genres.is_empty()).then(|| part(1, genres(featured, seen(1)))))
        .push(part(2, facts(featured, seen(2))))
        .push(story)
        .push(part(4, actions(app, featured)))
        .spacing(theme::S4 + 2.0)
        .into()
}

/// One dot per title at the lower right.
fn dots<'a>(shown: usize, count: usize) -> Element<'a, home::Msg> {
    let dots = (0..count).map(|index| {
        let (width, color) = if index == shown {
            (22.0, theme::TEXT)
        } else {
            (7.0, theme::alpha(theme::TEXT, 0.32))
        };
        button(
            container(Space::new())
                .width(width)
                .height(7)
                .style(theme::solid(color, theme::PILL)),
        )
        .padding([6, 0])
        .style(theme::bare)
        .on_press(home::Msg::Hero(Msg::Show(index)))
        .into()
    });
    row(dots).spacing(6).align_y(Center).into()
}

fn arrows<'a>(hero: &State) -> Element<'a, home::Msg> {
    let arrow = |glyph, tip, by| {
        ui::icon_button(
            glyph,
            19.0,
            theme::TEXT,
            Some(home::Msg::Hero(Msg::Show(hero.step(by)))),
            tip,
            theme::ghost_button,
        )
    };
    row![
        arrow(Icon::ChevronLeft, "Previous title", -1),
        ui::spacer(),
        arrow(Icon::ChevronRight, "Next title", 1),
    ]
    .into()
}

/// The part of the banner that takes room on the page.
pub fn view(app: &App) -> Option<Element<'_, home::Msg>> {
    let hero = &app.home.hero;
    let featured = hero.featured()?;
    let height = height(app.size);
    let count = hero.showcase.banner.len();
    let mut layers = stack![
        container(words(app, featured))
            .width(Fill)
            .height(height)
            .align_y(Bottom)
            .padding(Padding {
                top: 0.0,
                right: ui::PAGE_PADDING,
                bottom: theme::S5,
                left: ui::PAGE_PADDING + theme::S1,
            }),
    ];
    if count > 1 {
        layers = layers
            .push(
                container(dots(hero.shown, count))
                    .width(Fill)
                    .height(height)
                    .align_x(iced::Right)
                    .align_y(Bottom)
                    .padding(Padding {
                        top: 0.0,
                        right: ui::PAGE_PADDING,
                        bottom: theme::S6,
                        left: 0.0,
                    }),
            )
            .push(
                container(arrows(hero))
                    .width(Fill)
                    .height(height)
                    .align_y(Center)
                    .padding([0.0, 6.0]),
            );
    }
    Some(layers.into())
}

/// Height of the shade behind the bar.
const TOP_SHADE: f32 = 220.0;

/// The picture or trailer behind the banner and the top of the first shelf.
pub fn backdrop(app: &App) -> Option<Element<'_, home::Msg>> {
    let hero = &app.home.hero;
    let (id, height) = picture(app)?;
    let plays = hero.clip.as_ref().filter(|c| c.index == hero.shown);
    let film: Element<'_, home::Msg> = match plays {
        // The player reports a shrinking size whatever it is told, so the frame sets it.
        Some(clip) => container(
            VideoPlayer::new(&clip.video)
                .width(Fill)
                .height(Fill)
                .content_fit(ContentFit::Cover)
                .on_end_of_stream(home::Msg::Hero(Msg::ClipEnded)),
        )
        .width(Fill)
        .height(height)
        .into(),
        None => Space::new().width(Fill).height(height).into(),
    };
    let picture = Backdrop {
        handle: app.images.get(&ImageKey::Backdrop(id.to_owned())).cloned(),
        height,
        drifting: watched(app),
        hidden: plays.is_some(),
    };
    let layer = |height: f32, style: fn(&iced::Theme) -> container::Style| {
        container(Space::new())
            .width(Fill)
            .height(height)
            .style(style)
    };
    Some(
        stack![
            film,
            picture,
            container(Space::new())
                .width(1024)
                .height(height)
                .style(theme::hero_side),
            layer(height, theme::hero_floor),
            layer(TOP_SHADE, theme::hero_top),
        ]
        .height(height)
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn featured(id: &str) -> Featured {
        Featured {
            item: crate::app::tests::show_with_id(id),
            seasons: Some(1),
            episodes: Some(12),
            trailer: None,
        }
    }

    #[test]
    fn the_titles_go_round_in_both_directions() {
        let mut hero = State::default();
        assert_eq!(hero.step(1), 0, "no title, no step");
        hero.showcase.banner = vec![featured("a"), featured("b"), featured("c")];
        assert_eq!(hero.step(-1), 2);
        hero.shown = 2;
        assert_eq!(hero.step(1), 0);
    }

    #[test]
    fn counts_know_their_plural() {
        assert_eq!(plural(1, "Season"), "1 Season");
        assert_eq!(plural(24, "Episode"), "24 Episodes");
    }

    #[test]
    fn the_banner_leaves_room_for_the_first_shelf() {
        // The heading of the shelf, below its gap.
        let heading = theme::S5 + theme::T_SHELF * 1.3;
        for window in [620.0, 800.0, 1235.0] {
            assert!(
                window - height(Size::new(1700.0, window)) > heading,
                "{window}"
            );
        }
        assert_eq!(height(Size::new(960.0, 400.0)), MIN);
    }
}
