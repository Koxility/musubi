//! Wiederverwendbare Bausteine der Oberfläche.

use iced::widget::scrollable::{AbsoluteOffset, Direction, Scrollbar};
use iced::widget::tooltip::Position;
use iced::widget::{
    Column, Row, Space, button, center, column, container, image, mouse_area, opaque, pick_list,
    progress_bar, row, scrollable, sensor, space, stack, svg, text, text_input, toggler, tooltip,
};
use iced::{
    Center, Color, ContentFit, Element, Fill, FillPortion, Length, Padding, Size, Task, Vector,
};

use musubi_core::{ViewConfig, ViewMode, ViewSize};

use crate::icons::Icon;
use crate::images::{ImageCache, ImageKey};
use crate::motion::{self, Marker};
use crate::theme::{self, S1, S2, S3, S4, S5, S6};

pub use crate::theme::SEMIBOLD;

/// Button-Stil als Funktion, wie ihn `button::style` erwartet.
pub type ButtonStyle = fn(&iced::Theme, button::Status) -> button::Style;

/// Seitenrand, den alle Seiten ohne Titelbild teilen.
pub const PAGE_PADDING: f32 = theme::S7;

// Icons ---------------------------------------------------------------------------------

/// Ein Icon in fester Größe und Farbe.
pub fn icon<'a, M: 'a>(icon: Icon, size: f32, color: Color) -> Element<'a, M> {
    svg(icon.handle())
        .width(size)
        .height(size)
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

/// Attaches a short hint that shows on hover.
pub fn with_tip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    tip(content, label, Position::Top)
}

/// The same with the hint on the right, for what sits at the left edge of the window.
pub fn with_tip_right<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    tip(content, label, Position::Right)
}

fn tip<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
    position: Position,
) -> Element<'a, M> {
    tooltip(
        content,
        container(text(label).size(theme::T_LABEL))
            .padding([5, 9])
            .style(theme::tooltip),
        position,
    )
    .gap(8)
    .into()
}

/// Runder Icon-Button. Ohne Nachricht ist er sichtbar abgeschwächt und nicht klickbar.
pub fn icon_button<'a, M: Clone + 'a>(
    glyph: Icon,
    size: f32,
    color: Color,
    message: Option<M>,
    label: &'a str,
    style: ButtonStyle,
) -> Element<'a, M> {
    let tint = if message.is_some() {
        color
    } else {
        theme::alpha(color, color.a * 0.35)
    };
    let side = size * 1.8;
    let content = button(center(icon(glyph, size, tint)).width(side).height(side))
        .padding(0)
        .style(style)
        .on_press_maybe(message);
    with_tip(content, label)
}

/// Marks something as watched: an empty circle that gets its check.
pub fn watched_button<'a, M: Clone + 'a>(
    watched: bool,
    size: f32,
    empty: Color,
    message: M,
    style: ButtonStyle,
) -> Element<'a, M> {
    let side = size * 1.8;
    let check: Element<'a, M> = if watched {
        icon(Icon::CheckCircle, size, theme::OK)
    } else {
        icon(Icon::Circle, size, empty)
    };
    let content = button(
        center(motion::check(watched, check))
            .width(side)
            .height(side),
    )
    .padding(0)
    .style(style)
    .on_press(message);
    with_tip(
        content,
        if watched {
            "Mark as unwatched"
        } else {
            "Mark as watched"
        },
    )
}

/// Button mit Icon und Beschriftung, z. B. „Play“ auf der Detailseite.
pub fn icon_label<'a, M: Clone + 'a>(
    glyph: Icon,
    label: &'a str,
    message: M,
    style: ButtonStyle,
    color: Color,
) -> Element<'a, M> {
    button(
        row![
            icon(glyph, 18.0, color),
            text(label).size(theme::T_BODY).font(SEMIBOLD).color(color)
        ]
        .spacing(S2)
        .align_y(Center),
    )
    .padding([10, 22])
    .style(style)
    .on_press(message)
    .into()
}

/// Kleiner Button mit Icon und Beschriftung für Werkzeugleisten.
pub fn tool<'a, M: Clone + 'a>(
    glyph: Icon,
    label: &'a str,
    message: Option<M>,
    style: ButtonStyle,
    color: Color,
) -> Element<'a, M> {
    button(
        row![
            icon(glyph, 15.0, color),
            text(label).size(theme::T_SMALL).font(theme::MEDIUM)
        ]
        .spacing(6)
        .align_y(Center),
    )
    .padding([7, 12])
    .style(style)
    .on_press_maybe(message)
    .into()
}

/// The "+1" action of a list entry. Always solid and labelled, so it is easy to spot and
/// to hit on top of a cover. Without a message it is visibly disabled.
pub fn plus_one<'a, M: Clone + 'a>(message: Option<M>, tip: &'a str) -> Element<'a, M> {
    let color = if message.is_some() {
        theme::BG
    } else {
        theme::TEXT_3
    };
    let content = button(
        row![
            icon(Icon::Plus, 14.0, color),
            text("1").size(theme::T_BODY).font(SEMIBOLD).color(color)
        ]
        .spacing(2)
        .align_y(Center),
    )
    .padding([4.0, 11.0])
    .style(theme::count_up)
    .on_press_maybe(message);
    with_tip(content, tip)
}

/// Switch between grid and list and between the size presets. `modes` is false where a
/// page only has one layout.
pub fn view_controls<'a, M: Clone + 'a>(
    view: ViewConfig,
    modes: bool,
    on_change: impl Fn(ViewConfig) -> M + 'a,
) -> Element<'a, M> {
    let frame = |options: Vec<Element<'a, M>>| {
        container(row(options).spacing(2))
            .padding(3)
            .style(theme::segmented)
    };
    let segment = |content: Element<'a, M>, active: bool, message: M, tip: &'a str| {
        with_tip(
            button(center(content).width(30).height(26))
                .padding(0)
                .style(theme::segment(active))
                .on_press(message),
            tip,
        )
    };
    let mut controls = Row::new().spacing(S2).align_y(Center);
    if modes {
        let mode = |glyph, value: ViewMode, tip| {
            let active = view.mode == value;
            let color = if active { theme::TEXT } else { theme::TEXT_2 };
            segment(
                icon(glyph, 16.0, color),
                active,
                on_change(ViewConfig {
                    mode: value,
                    ..view
                }),
                tip,
            )
        };
        controls = controls.push(frame(vec![
            mode(Icon::Grid, ViewMode::Grid, "Grid view"),
            mode(Icon::List, ViewMode::List, "List view"),
        ]));
    }
    let sizes = ViewSize::ALL
        .into_iter()
        .map(|value| {
            let (letter, tip) = match value {
                ViewSize::Small => ("S", "Small"),
                ViewSize::Medium => ("M", "Medium"),
                ViewSize::Large => ("L", "Large"),
            };
            let active = view.size == value;
            segment(
                text(letter)
                    .size(theme::T_LABEL)
                    .font(if active { SEMIBOLD } else { theme::MEDIUM })
                    .into(),
                active,
                on_change(ViewConfig {
                    size: value,
                    ..view
                }),
                tip,
            )
        })
        .collect();
    controls.push(frame(sizes)).into()
}

// Texthilfen ----------------------------------------------------------------------------

/// Teilt Wiedergabetitel wie „Serie S01E02 - Name“ in Serie und Folge.
pub fn split_title(title: &str) -> (&str, Option<String>) {
    let found = title.char_indices().find_map(|(i, c)| {
        let rest = &title[i..];
        let code = rest.get(..7)?;
        let bytes = code.as_bytes();
        let shape = c == 'S'
            && bytes[1..3].iter().all(u8::is_ascii_digit)
            && bytes[3] == b'E'
            && bytes[4..6].iter().all(u8::is_ascii_digit);
        (shape && i > 0 && title[..i].ends_with(' ')).then_some(i)
    });
    let Some(at) = found else {
        return (title, None);
    };
    let series = title[..at].trim_end();
    let code = &title[at..];
    let season: u32 = code[1..3].parse().unwrap_or(0);
    let episode: u32 = code[4..6].trim_start_matches('0').parse().unwrap_or(0);
    let name = code
        .get(6..)
        .map(|r| r.trim_start_matches(|c: char| c.is_ascii_digit()))
        .map(|r| r.trim_start_matches(" - ").trim())
        .unwrap_or("");
    let label = if name.is_empty() {
        format!("S{season}:E{episode}")
    } else {
        format!("S{season}:E{episode} · {name}")
    };
    (series, Some(label))
}

/// Kürzt Text mit Auslassungszeichen, weil Iced Text nicht selbst abschneidet.
pub fn ellipsize(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_owned()
    } else {
        let mut short: String = value.chars().take(max.saturating_sub(1)).collect();
        short.push('…');
        short
    }
}

/// Zeit bis zu einem Ereignis, z. B. `2d 3h` oder `12m`.
pub fn countdown(seconds: i64) -> String {
    if seconds <= 0 {
        return "airing".to_owned();
    }
    let (days, hours, minutes) = (
        seconds / 86_400,
        seconds % 86_400 / 3_600,
        seconds % 3_600 / 60,
    );
    match (days, hours) {
        (0, 0) => format!("{}m", minutes.max(1)),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    }
}

/// How long ago something was, e.g. `5 minutes ago`.
pub fn ago(now: i64, at: i64) -> String {
    let minutes = (now - at).max(0) / 60;
    match minutes {
        0 => "just now".to_owned(),
        1 => "a minute ago".to_owned(),
        2..60 => format!("{minutes} minutes ago"),
        60..120 => "an hour ago".to_owned(),
        120..2_880 => format!("{} hours ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1_440),
    }
}

pub fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

// Text ----------------------------------------------------------------------------------

/// Seitentitel.
pub fn page_title<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    text(label)
        .size(theme::T_PAGE)
        .font(theme::DISPLAY)
        .color(theme::TEXT)
        .into()
}

/// Überschrift eines Abschnitts.
pub fn heading<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    text(label)
        .size(theme::T_TITLE)
        .font(theme::DISPLAY)
        .color(theme::TEXT)
        .into()
}

/// Überschrift mit einer Zahl dahinter, z. B. „Watching 12“.
pub fn heading_count<'a, M: 'a>(
    label: impl text::IntoFragment<'a>,
    count: usize,
) -> Element<'a, M> {
    row![
        heading(label),
        text(count.to_string())
            .size(theme::T_SMALL)
            .font(theme::MEDIUM)
            .color(theme::TEXT_3),
    ]
    .spacing(S2)
    .align_y(iced::Bottom)
    .into()
}

pub fn muted<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    text(label).size(theme::T_SMALL).color(theme::TEXT_2).into()
}

/// Name of a field in a form.
pub fn field_name<'a, M: 'a>(value: impl text::IntoFragment<'a>) -> Element<'a, M> {
    text(value)
        .size(theme::T_BODY)
        .font(theme::MEDIUM)
        .color(theme::TEXT)
        .into()
}

/// Small line above a control.
pub fn label<'a, M: 'a>(value: impl text::IntoFragment<'a>) -> Element<'a, M> {
    text(value)
        .size(theme::T_LABEL)
        .font(theme::MEDIUM)
        .color(theme::TEXT_2)
        .into()
}

pub fn error_line<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    text(label).size(theme::T_SMALL).color(theme::BAD).into()
}

// Buttons -------------------------------------------------------------------------------

fn text_button<'a, M: Clone + 'a>(
    label: &'a str,
    message: M,
    style: ButtonStyle,
) -> Element<'a, M> {
    button(text(label).size(theme::T_SMALL).font(theme::MEDIUM))
        .padding([S2, 14.0])
        .style(style)
        .on_press(message)
        .into()
}

/// The main action of a view or dialog.
pub fn primary<'a, M: Clone + 'a>(label: &'a str, message: M) -> Element<'a, M> {
    text_button(label, message, theme::primary)
}

pub fn secondary<'a, M: Clone + 'a>(label: &'a str, message: M) -> Element<'a, M> {
    text_button(label, message, theme::secondary)
}

pub fn quiet<'a, M: Clone + 'a>(label: &'a str, message: M) -> Element<'a, M> {
    text_button(label, message, theme::quiet)
}

pub fn danger<'a, M: Clone + 'a>(label: &'a str, message: M) -> Element<'a, M> {
    text_button(label, message, theme::danger)
}

/// Choice chip; the active one is edged in the cord colour.
pub fn chip<'a, M: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    active: bool,
    message: M,
    cord: Color,
) -> Element<'a, M> {
    button(text(label).size(theme::T_SMALL).font(theme::MEDIUM))
        .padding([5, 12])
        .style(theme::chip(active, cord))
        .on_press(message)
        .into()
}

/// Tabs, the active one underlined in the cord colour.
/// The main tabs of a page on a track of their own. `from` is the tab the mark comes from
/// when the page is new on screen.
pub fn page_tabs<'a, M: Clone + 'a>(
    items: impl IntoIterator<Item = (Icon, String, bool, M)>,
    from: Option<usize>,
) -> Element<'a, M> {
    let items: Vec<_> = items.into_iter().collect();
    let on = items.iter().position(|(_, _, active, _)| *active);
    let tabs = items.into_iter().map(|(glyph, label, active, message)| {
        let color = if active { theme::TEXT } else { theme::TEXT_2 };
        button(
            row![
                icon(glyph, 16.0, color),
                text(label).size(theme::T_BODY).font(theme::MEDIUM),
            ]
            .spacing(6)
            .align_y(Center),
        )
        .padding([5.0, 10.0])
        .style(theme::tab_item(active))
        .on_press(message)
        .into()
    });
    track(row(tabs).spacing(2), on, from)
}

/// The same without icons, for what a page itself offers to switch between.
pub fn tabs<'a, M: Clone + 'a>(
    items: impl IntoIterator<Item = (String, bool, M)>,
) -> Element<'a, M> {
    let items: Vec<_> = items.into_iter().collect();
    let on = items.iter().position(|(_, active, _)| *active);
    let tabs = items.into_iter().map(|(label, active, message)| {
        button(text(label).size(theme::T_BODY).font(theme::MEDIUM))
            .padding([5.0, 10.0])
            .style(theme::tab_item(active))
            .on_press(message)
            .into()
    });
    track(row(tabs).spacing(2), on, None)
}

/// The track of a row of tabs with the mark that glides to the active one.
fn track<'a, M: 'a>(
    tabs: impl Into<Element<'a, M>>,
    on: Option<usize>,
    from: Option<usize>,
) -> Element<'a, M> {
    let marked = motion::marked(
        tabs,
        Marker {
            on,
            from,
            fill: theme::INPUT,
            line: theme::INPUT_LINE,
            radius: theme::RADIUS,
        },
    );
    container(marked).padding(3).style(theme::tab_track).into()
}

// Inputs --------------------------------------------------------------------------------

pub fn field<'a, M: Clone + 'a>(
    name: &'a str,
    value: &'a str,
    on_input: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    column![
        field_name(name),
        text_input("", value)
            .on_input(on_input)
            .size(theme::T_BODY)
            .padding([10, 12])
            .style(theme::input),
    ]
    .spacing(6)
    .into()
}

pub fn secret_field<'a, M: Clone + 'a>(
    name: &'a str,
    value: &'a str,
    on_input: impl Fn(String) -> M + 'a,
    on_submit: Option<M>,
) -> Element<'a, M> {
    column![
        field_name(name),
        text_input("", value)
            .secure(true)
            .on_input(on_input)
            .on_submit_maybe(on_submit)
            .size(theme::T_BODY)
            .padding([10, 12])
            .style(theme::input),
    ]
    .spacing(6)
    .into()
}

/// Pick list in the app's style.
pub fn pick<'a, M: Clone + 'a>(
    options: Vec<String>,
    selected: Option<String>,
    on_select: impl Fn(String) -> M + 'a,
) -> iced::widget::PickList<'a, String, Vec<String>, String, M> {
    pick_list(options, selected, on_select)
        .text_size(theme::T_SMALL)
        .padding([7, 12])
        .style(theme::pick)
        .menu_style(theme::pick_menu)
}

/// A setting that is on or off: what it does on the left, the switch on the right.
/// Clicking the text switches as well.
pub fn setting<'a, M: Clone + 'a>(
    name: &'a str,
    hint: Option<&'a str>,
    value: bool,
    on_toggle: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    let press = on_toggle(!value);
    let words = column![field_name(name)]
        .push(hint.map(muted))
        .spacing(2)
        .width(Fill);
    row![
        mouse_area(words).on_press(press),
        toggler(value)
            .size(18)
            .style(theme::toggle)
            .on_toggle(on_toggle),
    ]
    .spacing(S4)
    .align_y(Center)
    .into()
}

/// Settings below each other with hairlines between them.
pub fn setting_list<'a, M: 'a>(settings: Vec<Element<'a, M>>) -> Element<'a, M> {
    let last = settings.len().saturating_sub(1);
    let rows = settings.into_iter().enumerate().map(|(index, setting)| {
        let edge = |outer| if outer { 0.0 } else { S3 };
        container(setting)
            .padding(iced::padding::top(edge(index == 0)).bottom(edge(index == last)))
            .into()
    });
    divided(rows.collect()).into()
}

/// A choice of a few, as boxes that share the line.
pub fn choices<'a, M: Clone + 'a>(
    name: &'a str,
    options: impl IntoIterator<Item = (&'a str, bool, M)>,
) -> Element<'a, M> {
    let boxes = options.into_iter().map(|(label, active, message)| {
        button(text(label).size(theme::T_BODY).font(theme::MEDIUM))
            .width(Fill)
            .padding(S3)
            .style(theme::choice(active))
            .on_press(message)
            .into()
    });
    column![field_name(name), row(boxes).spacing(S3)]
        .spacing(S2)
        .into()
}

/// Schalter mit Beschriftung.
pub fn toggle<'a, M: 'a>(
    name: &'a str,
    value: bool,
    on_toggle: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    toggler(value)
        .label(name)
        .size(18)
        .spacing(S3)
        .text_size(theme::T_BODY)
        .style(theme::toggle)
        .on_toggle(on_toggle)
        .into()
}

// Bilder und Fortschritt ----------------------------------------------------------------

/// Picture with a placeholder, loaded when it first scrolls into view.
pub fn picture<'a, M: Clone + 'a>(
    images: &'a ImageCache,
    key: Option<ImageKey>,
    width: impl Into<Length>,
    height: impl Into<Length>,
    want: fn(ImageKey) -> M,
) -> Element<'a, M> {
    let (width, height) = (width.into(), height.into());
    let placeholder = || -> Element<'a, M> {
        container(Space::new())
            .width(width)
            .height(height)
            .style(theme::placeholder)
            .into()
    };
    let Some(key) = key else {
        return placeholder();
    };
    let content: Element<'a, M> = match images.get(&key) {
        Some(handle) => {
            let picture = image(handle.clone())
                .opacity(images.opacity(&key))
                .width(width)
                .height(height)
                .content_fit(ContentFit::Cover)
                .border_radius(theme::R_COVER);
            if width == Length::Fill {
                // A picture that fills the width is cropped to its frame, often by a lot.
                // The software renderer ignores the image's own clip, so the part outside
                // the frame would cover what follows. The upper layer of a clipping stack
                // is a real clip in every renderer.
                stack![Space::new().width(width).height(height), picture]
                    .clip(true)
                    .into()
            } else {
                container(picture)
                    .width(width)
                    .height(height)
                    .clip(true)
                    .into()
            }
        }
        None => placeholder(),
    };
    sensor(content)
        .key(key.clone())
        .anticipate(600)
        .on_show(move |_| want(key.clone()))
        .into()
}

/// Picture of a user, or their initial while there is none.
pub fn avatar<'a, M: Clone + 'a>(
    images: &'a ImageCache,
    key: Option<ImageKey>,
    name: &str,
    size: f32,
    want: fn(ImageKey) -> M,
) -> Element<'a, M> {
    let known = key.as_ref().and_then(|key| Some((images.get(key)?, key)));
    let content: Element<'a, M> = match known {
        Some((handle, key)) => image(handle.clone())
            .opacity(images.opacity(key))
            .width(size)
            .height(size)
            .content_fit(ContentFit::Cover)
            .border_radius(theme::RADIUS)
            .into(),
        None => container(
            text(name.chars().next().map_or_else(
                || "?".to_owned(),
                |initial| initial.to_uppercase().to_string(),
            ))
            .size(size * 0.45)
            .font(theme::SEMIBOLD)
            .color(theme::BG),
        )
        .center_x(size)
        .center_y(size)
        .style(theme::solid(theme::TEXT, theme::RADIUS))
        .into(),
    };
    match key {
        Some(key) => sensor(content)
            .key(key.clone())
            .on_show(move |_| want(key.clone()))
            .into(),
        None => content,
    }
}

/// The name of a title: its own lettering if the server has it, else large text.
pub fn title_art<'a, M: Clone + 'a>(
    images: &'a ImageCache,
    item_id: &str,
    name: &str,
    size: Size,
    opacity: f32,
    want: fn(ImageKey) -> M,
) -> Element<'a, M> {
    let key = ImageKey::Logo(item_id.to_owned());
    let content: Element<'a, M> = match images.get(&key) {
        Some(handle) => container(
            image(handle.clone())
                .opacity(images.opacity(&key) * opacity)
                .content_fit(ContentFit::Contain),
        )
        .max_width(size.width)
        .max_height(size.height)
        .into(),
        None => container(
            text(ellipsize(name, 70))
                .size(theme::T_HERO)
                .font(theme::DISPLAY)
                .color(theme::alpha(theme::TEXT, opacity))
                .line_height(1.08),
        )
        .max_width(760)
        .into(),
    };
    sensor(content)
        .key(key.clone())
        .on_show(move |_| want(key.clone()))
        .into()
}

/// Facts about a title as a row of small outlined pills.
pub fn facts<'a, M: 'a>(values: impl IntoIterator<Item = String>) -> Element<'a, M> {
    let pills = values.into_iter().map(|value| {
        container(text(value).size(theme::T_LABEL).font(theme::MEDIUM))
            .padding([4, 11])
            .style(theme::fact)
            .into()
    });
    row(pills).spacing(S2).wrap().vertical_spacing(S2).into()
}

/// Dünner Fortschrittsbalken in einer Kordelfarbe.
pub fn progress<'a, M: 'a>(value: f32, width: impl Into<Length>, color: Color) -> Element<'a, M> {
    progress_bar(0.0..=1.0, value.clamp(0.0, 1.0))
        .length(width)
        .girth(3)
        .style(theme::progress(color))
        .into()
}

/// Legt einen Fortschrittsbalken an den unteren Rand eines Bildes.
pub fn with_progress<'a, M: 'a>(
    picture: Element<'a, M>,
    value: Option<f32>,
    size: (f32, f32),
    color: Color,
) -> Element<'a, M> {
    match value {
        Some(value) => stack![
            picture,
            iced::widget::bottom(progress(value, size.0, color))
                .width(size.0)
                .height(size.1)
        ]
        .into(),
        None => picture,
    }
}

// Aufbau --------------------------------------------------------------------------------

/// Scroll area of a page whose titles open a detail page.
pub const PAGE_SCROLL: &str = "page";
/// The field of the search page.
pub const SEARCH: &str = "search";
/// The search field for titles on Kura.
pub const KURA_SEARCH: &str = "kura-search";
/// Scroll area of the detail page.
pub const DETAIL_SCROLL: &str = "detail";

/// Where a scroll area with an ID stands. Pages pass it on to the app, which puts the area
/// back there when the view returns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scrolled {
    pub id: &'static str,
    pub offset: AbsoluteOffset,
}

/// Puts a scroll area back to where it was.
pub fn scroll_to<M: Send + 'static>(to: Scrolled) -> Task<M> {
    iced::widget::operation::scroll_to(to.id, to.offset)
}

/// Like [`scroll`], and reports its position, so it can be restored later.
pub fn remembered_scroll<'a, M: 'a>(
    id: &'static str,
    content: impl Into<Element<'a, M>>,
    on_scroll: fn(Scrolled) -> M,
) -> Element<'a, M> {
    scrollable(content)
        .id(id)
        .on_scroll(move |viewport| {
            on_scroll(Scrolled {
                id,
                offset: viewport.absolute_offset(),
            })
        })
        .width(Fill)
        .height(Fill)
        .style(theme::scroll)
        .into()
}

/// Kopf einer Seite: Titel, kurze Erklärung und Aktionen rechts.
pub fn page_header<'a, M: 'a>(
    title: &'a str,
    hint: Option<String>,
    actions: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    let mut titles = column![page_title(title)].spacing(S1);
    if let Some(hint) = hint {
        titles = titles.push(container(muted(hint)).max_width(640));
    }
    row![titles, spacer(), row(actions).spacing(S2).align_y(Center)]
        .align_y(Center)
        .spacing(S4)
        .into()
}

/// Abschnitt aus Überschrift und Inhalt.
pub fn section<'a, M: 'a>(
    title: Element<'a, M>,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    column![title, content.into()].spacing(S3).into()
}

/// What a shelf reports to its page.
pub struct ShelfEvents<M> {
    /// An arrow was pressed: scroll this shelf by so many pixels.
    pub on_step: fn(&'static str, f32) -> M,
    /// The shelf under the pointer; the page needs it to know which shelf a drag belongs to.
    pub on_hover: fn(Option<&'static str>) -> M,
    pub on_scroll: fn(Scrolled) -> M,
}

/// Heading of a row or grid of titles.
pub fn shelf_title<'a, M: 'a>(title: &'a str) -> Element<'a, M> {
    text(title)
        .size(theme::T_SHELF)
        .font(theme::DISPLAY)
        .color(theme::TEXT)
        .into()
}

/// Horizontal row of cards. It scrolls by dragging the cards, with a touchpad swipe, Shift
/// and the mouse wheel, the thin bar below the cards, and the arrows in its header, because
/// a plain mouse wheel only scrolls the page.
pub fn shelf<'a, M: Clone + 'a>(
    title: &'a str,
    id: &'static str,
    items: Vec<Element<'a, M>>,
    padding: Padding,
    card_inset: f32,
    events: ShelfEvents<M>,
) -> Element<'a, M> {
    let ShelfEvents {
        on_step,
        on_hover,
        on_scroll,
    } = events;
    // Cards have their own inset; their picture should still line up with the heading.
    let cards = Padding {
        left: padding.left - card_inset,
        bottom: S2,
        ..padding
    };
    let arrow = |glyph, label, step: f32| {
        icon_button(
            glyph,
            18.0,
            theme::TEXT,
            Some(on_step(id, step)),
            label,
            theme::over_picture,
        )
    };
    let heading = shelf_title(title);
    // No bar: the arrows, dragging and the wheel move a shelf.
    let bar = Scrollbar::hidden();
    column![
        container(
            row![
                heading,
                spacer(),
                arrow(Icon::ChevronLeft, "Scroll back", -SHELF_STEP),
                arrow(Icon::ChevronRight, "Scroll on", SHELF_STEP),
            ]
            .spacing(S2)
            .align_y(Center)
        )
        .padding(padding),
        mouse_area(
            scrollable(container(row(items).spacing(S3)).padding(cards))
                .id(id)
                .on_scroll(move |viewport| {
                    on_scroll(Scrolled {
                        id,
                        offset: viewport.absolute_offset(),
                    })
                })
                .direction(Direction::Horizontal(bar))
                .style(theme::scroll)
                .width(Fill)
        )
        .on_enter(on_hover(Some(id)))
        .on_exit(on_hover(None)),
    ]
    .spacing(S2)
    .into()
}

/// Scrolls a shelf by `step` pixels.
pub fn scroll_shelf<M: Send + 'static>(id: &'static str, step: f32) -> Task<M> {
    iced::widget::operation::scroll_by(id, AbsoluteOffset { x: step, y: 0.0 })
}

/// How far the arrows of a shelf scroll.
const SHELF_STEP: f32 = 820.0;

/// Fläche für eine Gruppe zusammengehöriger Zeilen.
pub fn card<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .padding(S4)
        .width(Fill)
        .style(theme::surface)
        .into()
}

/// Head of a part of a page: a line about it or its tabs on the left, its actions on the
/// right.
pub fn page_bar<'a, M: 'a>(
    left: impl Into<Element<'a, M>>,
    actions: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    row![
        container(left).width(Fill),
        row(actions).spacing(S2).align_y(Center),
    ]
    .spacing(S4)
    .align_y(Center)
    .into()
}

fn panel_head<'a, M: 'a>(
    name: impl text::IntoFragment<'a>,
    hint: Option<&'a str>,
    action: Option<Element<'a, M>>,
) -> Row<'a, M> {
    let words = column![
        text(name)
            .size(theme::T_PANEL)
            .font(SEMIBOLD)
            .color(theme::TEXT),
    ]
    .push(hint.map(muted))
    .spacing(S1)
    .width(Fill);
    row![words].push(action).spacing(S3).align_y(Center)
}

/// A card with a name, a line about it, and something to do at its top right.
pub fn panel<'a, M: 'a>(
    name: impl text::IntoFragment<'a>,
    hint: Option<&'a str>,
    action: Option<Element<'a, M>>,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    card(column![panel_head(name, hint, action), content.into()].spacing(S3))
}

/// A card for a single thing to do.
pub fn action_panel<'a, M: 'a>(
    name: &'a str,
    hint: &'a str,
    action: Element<'a, M>,
) -> Element<'a, M> {
    card(panel_head(name, Some(hint), Some(action)))
}

/// A part of the settings: its name, what it is about, and the choices.
pub fn setting_group<'a, M: 'a>(
    name: &'a str,
    hint: Option<&'a str>,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    panel(name, hint, None, content)
}

/// The way from a card to the page with all of it.
pub fn view_all<'a, M: Clone + 'a>(message: M) -> Element<'a, M> {
    link("View all", message)
}

/// Text that leads somewhere.
pub fn link<'a, M: Clone + 'a>(label: &'a str, message: M) -> Element<'a, M> {
    button(text(label).size(theme::T_SMALL))
        .padding(0)
        .style(theme::link)
        .on_press(message)
        .into()
}

/// Content of a page next to the panel on the left.
pub fn beside_panel<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .width(Fill)
        .padding(Padding {
            top: 0.0,
            right: S5,
            bottom: S5,
            left: S5,
        })
        .into()
}

/// Two parts side by side while there is room, else below each other.
pub fn pair<'a, M: 'a>(
    wide: bool,
    left: impl Into<Element<'a, M>>,
    right: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    if wide {
        row![container(left).width(Fill), container(right).width(Fill)]
            .spacing(S4)
            .into()
    } else {
        column![left.into(), right.into()].spacing(S4).into()
    }
}

/// Width every cover is meant to have; [`fit`] adjusts it so that a line comes out even.
pub const COVER: f32 = 220.0;
/// Between covers.
pub const GAP: f32 = 20.0;
/// Pictures in landscape next to covers: shelves, episodes, and the tiles of genres.
pub const WIDE: f32 = COVER * 1.45;

/// The width covers are meant to have in a size preset.
pub fn cover(size: ViewSize) -> f32 {
    match size {
        ViewSize::Small => COVER * 0.75,
        ViewSize::Medium => COVER,
        ViewSize::Large => COVER * 1.25,
    }
}

/// How many things of about the width `want` make up a line, and how wide each gets when
/// they share all of it.
pub fn fit(available: f32, want: f32, gap: f32) -> (usize, f32) {
    let columns = (((available + gap) / (want + gap)).round() as usize).max(1);
    let line = available - gap * (columns - 1) as f32;
    (columns, (line / columns as f32).floor())
}

/// Width of the covers on a page that uses the whole window.
pub fn page_cover(window: Size) -> f32 {
    fit(window.width - 2.0 * PAGE_PADDING, COVER, GAP).1
}

/// Spreads `count` things over lines of at most `columns`, as evenly as it goes.
pub fn spread(count: usize, columns: usize) -> Vec<usize> {
    let lines = count.div_ceil(columns.max(1));
    (0..lines)
        .map(|line| count / lines + usize::from(line < count % lines))
        .collect()
}

/// Lays cards side by side in as many equal columns as `min` allows.
pub fn columns<'a, M: 'a>(available: f32, min: f32, items: Vec<Element<'a, M>>) -> Element<'a, M> {
    let count = (((available + S4) / (min + S4)).floor() as usize).max(1);
    let mut lines = Column::new().spacing(S4);
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let mut line = Row::new().spacing(S4);
        for _ in 0..count {
            line =
                line.push(container(items.next().unwrap_or_else(|| spacer().into())).width(Fill));
        }
        lines = lines.push(line);
    }
    lines.into()
}

/// Lines of cover cards.
pub fn card_grid<'a, M: 'a>(columns: usize, cards: Vec<Element<'a, M>>) -> Element<'a, M> {
    let mut lines = Column::new().spacing(S5);
    let cards = cards.into_iter().enumerate();
    let mut cards = cards
        .map(|(index, card)| {
            motion::rise(card, index / columns.max(1) * 3 + index % columns.max(1))
        })
        .peekable();
    while cards.peek().is_some() {
        let line = cards.by_ref().take(columns.max(1));
        lines = lines.push(row(line).spacing(GAP));
    }
    lines.into()
}

/// Zeilen mit Haarlinien dazwischen.
pub fn divided<'a, M: 'a>(rows: Vec<Element<'a, M>>) -> Column<'a, M> {
    let mut list = Column::new();
    for (index, item) in rows.into_iter().enumerate() {
        if index > 0 {
            list = list.push(divider());
        }
        list = list.push(item);
    }
    list
}

pub fn divider<'a, M: 'a>() -> Element<'a, M> {
    container(Space::new())
        .width(Fill)
        .height(1)
        .style(theme::line)
        .into()
}

/// Key figure: what it counts, and the number below it.
pub fn stat<'a, M: 'a>(glyph: Icon, name: &'a str, value: String, color: Color) -> Element<'a, M> {
    card(
        column![
            row![
                icon(glyph, 16.0, theme::TEXT_2),
                text(name).size(theme::T_BODY).color(theme::TEXT_2),
            ]
            .spacing(S2)
            .align_y(Center),
            text(value)
                .size(theme::T_NUMBER)
                .font(theme::DISPLAY)
                .color(color),
        ]
        .spacing(S1),
    )
}

/// Waagerechter Balken: Anteil `fraction` in Farbe, der Rest als Spur.
pub fn bar<'a, M: 'a>(fraction: f32, color: Color, height: f32) -> Element<'a, M> {
    let filled = (fraction.clamp(0.0, 1.0) * 1000.0).round() as u16;
    let mut parts = Row::new().height(height);
    if filled > 0 {
        parts = parts.push(
            container(Space::new())
                .width(FillPortion(filled))
                .height(height)
                .style(theme::solid(color, height / 2.0)),
        );
    }
    if filled < 1000 {
        parts = parts.push(Space::new().width(FillPortion(1000 - filled)));
    }
    container(parts)
        .width(Fill)
        .style(theme::solid(theme::alpha(theme::TEXT, 0.06), height / 2.0))
        .into()
}

/// Leere Seite mit Icon, Aussage und nächstem Schritt.
pub fn empty_state<'a, M: 'a>(glyph: Icon, title: &'a str, hint: &'a str) -> Element<'a, M> {
    container(
        column![
            icon(glyph, 36.0, theme::TEXT_3),
            text(title)
                .size(theme::T_TITLE)
                .font(theme::DISPLAY)
                .color(theme::TEXT),
            container(muted(hint)).max_width(420),
        ]
        .spacing(S2)
        .align_x(Center),
    )
    .center_x(Fill)
    .padding([140.0, S6])
    .into()
}

/// A layer with a dialog in the middle that blocks everything behind it.
pub fn modal<'a, M: 'a>(
    title: impl text::IntoFragment<'a>,
    width: f32,
    body: Element<'a, M>,
) -> Element<'a, M> {
    let dialog = container(
        scrollable(
            column![
                text(title).size(theme::T_SECTION).font(theme::DISPLAY),
                body
            ]
            .spacing(S4)
            .padding(iced::padding::right(S3)),
        )
        .height(Length::Shrink)
        .style(theme::scroll),
    )
    .width(width)
    .max_height(780)
    .padding(S5)
    .style(theme::dialog);
    let dialog = motion::pop(dialog, Vector::new(0.0, 18.0));
    opaque(center(dialog).padding(S5).style(theme::dim))
}

pub fn spacer() -> Space {
    space().width(Fill)
}

/// Deckendes Kennzeichen, lesbar auf Bildern.
pub fn badge_row<'a, M: 'a>(label: String, color: iced::Color) -> Element<'a, M> {
    container(text(label).size(theme::T_CAPTION).font(SEMIBOLD))
        .padding([2, 6])
        .style(theme::badge(color))
        .align_y(Center)
        .into()
}

/// Getöntes Kennzeichen im Fließtext.
pub fn tag<'a, M: 'a>(label: impl text::IntoFragment<'a>, color: iced::Color) -> Element<'a, M> {
    container(text(label).size(theme::T_CAPTION).font(SEMIBOLD))
        .padding([2, 7])
        .style(theme::tag(color))
        .align_y(Center)
        .into()
}

/// Kurze Meldung unten rechts.
pub fn toast<'a, M: 'a>(message: &'a str, ok: bool) -> Element<'a, M> {
    let (glyph, color) = if ok {
        (Icon::CheckCircle, theme::TRACK)
    } else {
        (Icon::Question, theme::BAD)
    };
    let body = container(
        row![icon(glyph, 16.0, color), text(message).size(theme::T_SMALL)]
            .spacing(S2)
            .align_y(Center),
    )
    .padding([S3, S4])
    .max_width(520)
    .style(theme::toast(ok));
    motion::pop(body, Vector::new(40.0, 0.0))
}

/// Führt ein Kernergebnis in eine Nachricht über.
pub fn perform<T: Send + 'static, M: Send + 'static>(
    future: impl Future<Output = musubi_core::Result<T>> + Send + 'static,
    wrap: impl Fn(Result<T, String>) -> M + Send + 'static,
) -> Task<M> {
    Task::perform(async move { future.await.map_err(|e| e.to_string()) }, wrap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_share_the_line_and_keep_about_their_size() {
        for width in [864.0_f32, 1184.0, 1604.0, 1990.0, 2480.0] {
            let (columns, cover) = fit(width, COVER, GAP);
            assert!((cover / COVER - 1.0).abs() < 0.13, "{cover} at {width}");
            let used = columns as f32 * cover + (columns - 1) as f32 * GAP;
            assert!(used <= width && width - used < columns as f32 + 1.0);
        }
        assert_eq!(fit(50.0, COVER, GAP).0, 1);
        assert_eq!(fit(1990.0, COVER, GAP).0, 8);
    }

    #[test]
    fn lines_are_spread_evenly() {
        assert_eq!(spread(14, 6), [5, 5, 4]);
        assert_eq!(spread(12, 6), [6, 6]);
        assert_eq!(spread(3, 6), [3]);
        assert!(spread(0, 6).is_empty());
    }

    #[test]
    fn ago_names_the_largest_unit() {
        assert_eq!(ago(1_000, 990), "just now");
        assert_eq!(ago(1_000 + 5 * 60, 1_000), "5 minutes ago");
        assert_eq!(ago(1_000 + 3 * 3_600, 1_000), "3 hours ago");
        assert_eq!(ago(1_000 + 3 * 86_400, 1_000), "3 days ago");
    }

    #[test]
    fn countdown_picks_the_two_largest_units() {
        assert_eq!(countdown(0), "airing");
        assert_eq!(countdown(30), "1m");
        assert_eq!(countdown(3_720), "1h 2m");
        assert_eq!(countdown(2 * 86_400 + 3 * 3_600 + 59), "2d 3h");
    }

    #[test]
    fn playback_titles_split_into_series_and_episode() {
        assert_eq!(
            split_title("Frieren S01E07 - Like a Fairy Tale"),
            ("Frieren", Some("S1:E7 · Like a Fairy Tale".to_owned()))
        );
        assert_eq!(
            split_title("Show S02E10 - "),
            ("Show", Some("S2:E10".to_owned()))
        );
        assert_eq!(split_title("Akira"), ("Akira", None));
        assert_eq!(split_title("SPY x FAMILY"), ("SPY x FAMILY", None));
    }

    #[test]
    fn ellipsize_respects_unicode_and_limit() {
        assert_eq!(ellipsize("kurz", 10), "kurz");
        assert_eq!(ellipsize("ずっと真夜中でいいのに", 4), "ずっと…");
    }
}
