//! Motion. The widgets here animate themselves: they keep their clock in the widget state and
//! ask for frames only while something moves, so the pages need no messages for it and an
//! idle window costs nothing.
//!
//! "Reduce motion" in the settings is one switch for all of them: everything is then drawn
//! in its final state at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay};
use iced::widget::image::Handle;
use iced::{
    Border, Color, ContentFit, Element, Event, Length, Rectangle, Renderer, Size, Theme,
    Transformation, Vector, keyboard, mouse, window,
};

use crate::theme;

static REDUCED: AtomicBool = AtomicBool::new(false);

/// Turns all motion off or on again.
pub fn set_reduced(reduced: bool) {
    REDUCED.store(reduced, Ordering::Relaxed);
}

pub fn reduced() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

/// Pause between the frames of a slow, endless motion. It looks the same as every frame.
const CALM: Duration = Duration::from_millis(33);
/// Longest step a clock takes, so a window that slept does not jump.
const LONGEST: Duration = Duration::from_millis(100);

/// Fast first, then settling.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Goes a little too far and comes back.
fn spring(t: f32) -> f32 {
    const PULL: f32 = 1.9;
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + (PULL + 1.0) * t.powi(3) + PULL * t.powi(2)
}

/// The share of `duration` that has passed after `delay`, from 0 to 1.
fn share(elapsed: Duration, delay: Duration, duration: Duration) -> f32 {
    if duration.is_zero() {
        return 1.0;
    }
    let passed = elapsed.saturating_sub(delay);
    (passed.as_secs_f32() / duration.as_secs_f32()).min(1.0)
}

/// How far a part of a staggered entrance has come: the parts start one after another.
pub fn staggered(elapsed: Duration, index: usize) -> f32 {
    if reduced() {
        return 1.0;
    }
    let delay = STAGGER * u32::try_from(index).unwrap_or(0);
    ease_out(share(elapsed, delay, ENTER))
}

/// Length of an entrance, and how much later each following part starts.
pub const ENTER: Duration = Duration::from_millis(420);
pub const STAGGER: Duration = Duration::from_millis(70);

/// A number on its way to a goal. A new goal starts from wherever it is.
#[derive(Debug, Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    since: Instant,
    duration: Duration,
}

impl Tween {
    fn at(value: f32, now: Instant, duration: Duration) -> Self {
        Self {
            from: value,
            to: value,
            since: now,
            duration,
        }
    }

    fn value(&self, now: Instant) -> f32 {
        if reduced() {
            return self.to;
        }
        let t = share(
            now.saturating_duration_since(self.since),
            Duration::ZERO,
            self.duration,
        );
        self.from + (self.to - self.from) * ease_out(t)
    }

    fn go(&mut self, to: f32, now: Instant) {
        if self.to != to {
            self.from = self.value(now);
            self.to = to;
            self.since = now;
        }
    }

    fn moving(&self, now: Instant) -> bool {
        !reduced() && self.from != self.to && now < self.since + self.duration
    }
}

fn redraw_time(event: &Event) -> Option<Instant> {
    match event {
        Event::Window(window::Event::RedrawRequested(now)) => Some(*now),
        _ => None,
    }
}

/// What the widgets of this module do with the element they wrap.
trait Effect<M> {
    type State: Default + 'static;

    /// Whether the effect keeps an event for itself, so the element never hears of it.
    fn takes(
        &self,
        _state: &mut Self::State,
        _event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _shell: &mut Shell<'_, M>,
    ) -> bool {
        false
    }

    /// Reacts to an event. Frames arrive as [`window::Event::RedrawRequested`].
    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    );

    fn draw(
        &self,
        state: &Self::State,
        renderer: &mut Renderer,
        layout: Layout<'_>,
        viewport: &Rectangle,
        content: &mut dyn FnMut(&mut Renderer),
    );
}

/// An element with an effect. Apart from drawing, it is the element itself.
struct Moving<'a, E, M> {
    effect: E,
    content: Element<'a, M>,
}

impl<M, E: Effect<M>> Widget<M, Theme, Renderer> for Moving<'_, E, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<E::State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(E::State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<E::State>();
        if self.effect.takes(state, event, layout, cursor, shell) {
            return;
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let state = tree.state.downcast_mut::<E::State>();
        self.effect.update(state, event, layout, cursor, shell);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<E::State>();
        self.effect
            .draw(state, renderer, layout, viewport, &mut |renderer| {
                self.content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    layout,
                    cursor,
                    viewport,
                );
            });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, M: 'a, E: Effect<M> + 'a> From<Moving<'a, E, M>> for Element<'a, M> {
    fn from(moving: Moving<'a, E, M>) -> Self {
        Self::new(moving)
    }
}

/// Scales around the middle of `bounds` and moves by `offset`.
fn around(bounds: Rectangle, scale: f32, offset: Vector) -> Transformation {
    let center = bounds.center();
    Transformation::translate(center.x + offset.x, center.y + offset.y)
        * Transformation::scale(scale)
        * Transformation::translate(-center.x, -center.y)
}

// Entrances -----------------------------------------------------------------------------

/// How an element comes in when it appears, or when its `key` changes.
#[derive(Debug, Clone, Copy)]
pub struct Entrance {
    /// Where it comes from, relative to its place.
    pub from: Vector,
    pub scale: f32,
    pub delay: Duration,
    pub duration: Duration,
    /// Comes out of the page background. Only right for elements that lie on it.
    pub fade: bool,
    pub spring: bool,
    pub key: u64,
}

impl Default for Entrance {
    fn default() -> Self {
        Self {
            from: Vector::ZERO,
            scale: 1.0,
            delay: Duration::ZERO,
            duration: ENTER,
            fade: false,
            spring: false,
            key: 0,
        }
    }
}

#[derive(Default)]
struct EntranceState {
    key: Option<u64>,
    since: Option<Instant>,
    now: Option<Instant>,
}

impl Entrance {
    fn share(&self, state: &EntranceState) -> f32 {
        match (state.since, state.now) {
            _ if reduced() || self.duration.is_zero() => 1.0,
            (Some(since), Some(now)) => share(
                now.saturating_duration_since(since),
                self.delay,
                self.duration,
            ),
            _ => 0.0,
        }
    }
}

impl<M> Effect<M> for Entrance {
    type State = EntranceState;

    fn update(
        &self,
        state: &mut EntranceState,
        event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    ) {
        let Some(now) = redraw_time(event) else {
            return;
        };
        if state.key != Some(self.key) {
            state.key = Some(self.key);
            state.since = Some(now);
        }
        state.now = Some(now);
        if self.share(state) < 1.0 {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        state: &EntranceState,
        renderer: &mut Renderer,
        layout: Layout<'_>,
        viewport: &Rectangle,
        content: &mut dyn FnMut(&mut Renderer),
    ) {
        let t = self.share(state);
        if t >= 1.0 {
            content(renderer);
            return;
        }
        let bounds = layout.bounds();
        let eased = if self.spring { spring(t) } else { ease_out(t) };
        let scale = self.scale + (1.0 - self.scale) * eased;
        let offset = self.from * (1.0 - eased);
        // An element that waits for its turn is not there yet.
        if t > 0.0 && scale > 0.0 {
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_transformation(around(bounds, scale, offset), |r| content(r));
            });
        }
        if self.fade && t > 0.0 {
            let moved = bounds + offset;
            if let Some(clip) = moved.expand(2.0).intersection(viewport) {
                renderer.with_layer(clip, |renderer| {
                    renderer.fill_quad(
                        Quad {
                            bounds: clip,
                            ..Quad::default()
                        },
                        theme::alpha(theme::BG, 1.0 - ease_out(t)),
                    );
                });
            }
        }
    }
}

/// Lets `content` come in as `entrance` says.
pub fn enter<'a, M: 'a>(content: impl Into<Element<'a, M>>, entrance: Entrance) -> Element<'a, M> {
    Moving {
        effect: entrance,
        content: content.into(),
    }
    .into()
}

/// Cards that wait at most this long, so a full page is there in half a second.
const LAST_CARD: usize = 14;

/// A part of a page that rises into its place, each `index` a little after the one before.
pub fn rise<'a, M: 'a>(content: impl Into<Element<'a, M>>, index: usize) -> Element<'a, M> {
    enter(
        content,
        Entrance {
            from: Vector::new(0.0, 22.0),
            delay: Duration::from_millis(28) * index.min(LAST_CARD) as u32,
            fade: true,
            ..Entrance::default()
        },
    )
}

/// Like [`rise`], but in its place at once when `settled`: for what is built after the page
/// came in, such as cards that scroll into view.
pub fn rise_unless<'a, M: 'a>(
    settled: bool,
    content: impl Into<Element<'a, M>>,
    index: usize,
) -> Element<'a, M> {
    if !settled {
        return rise(content, index);
    }
    let at_once = Entrance {
        duration: Duration::ZERO,
        ..Entrance::default()
    };
    enter(content, at_once)
}

/// Like [`rise`], for parts that do not lie on the plain page: they only move.
pub fn slide_up<'a, M: 'a>(content: impl Into<Element<'a, M>>, index: usize) -> Element<'a, M> {
    enter(
        content,
        Entrance {
            from: Vector::new(0.0, 46.0),
            delay: Duration::from_millis(28) * index.min(LAST_CARD) as u32,
            duration: Duration::from_millis(560),
            ..Entrance::default()
        },
    )
}

/// A dialog or menu that opens.
pub fn pop<'a, M: 'a>(content: impl Into<Element<'a, M>>, from: Vector) -> Element<'a, M> {
    enter(
        content,
        Entrance {
            from,
            scale: 0.94,
            duration: Duration::from_millis(220),
            ..Entrance::default()
        },
    )
}

// Hover ---------------------------------------------------------------------------------

const LIFTED: f32 = 1.045;
const LIFT: Duration = Duration::from_millis(200);

struct Lift;

#[derive(Default)]
struct LiftState {
    size: Option<Tween>,
    now: Option<Instant>,
}

impl<M> Effect<M> for Lift {
    type State = LiftState;

    fn update(
        &self,
        state: &mut LiftState,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    ) {
        let hovered = cursor.is_over(layout.bounds());
        let to = if hovered { LIFTED } else { 1.0 };
        if let Some(now) = redraw_time(event) {
            state.now = Some(now);
            let size = state.size.get_or_insert(Tween::at(1.0, now, LIFT));
            size.go(to, now);
            if size.moving(now) {
                shell.request_redraw();
            }
        } else if state.size.is_some_and(|size| size.to != to) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        state: &LiftState,
        renderer: &mut Renderer,
        layout: Layout<'_>,
        _viewport: &Rectangle,
        content: &mut dyn FnMut(&mut Renderer),
    ) {
        let scale = match (&state.size, state.now) {
            (Some(size), Some(now)) => size.value(now),
            _ => 1.0,
        };
        if scale <= 1.0 {
            content(renderer);
        } else {
            let grown = around(layout.bounds(), scale, Vector::ZERO);
            renderer.with_transformation(grown, |r| content(r));
        }
    }
}

/// Grows a little under the pointer.
pub fn lift<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Moving {
        effect: Lift,
        content: content.into(),
    }
    .into()
}

// Zoom ----------------------------------------------------------------------------------

/// Pixels a touchpad has to move for one step.
const ZOOM_PIXELS: f32 = 90.0;

/// Ctrl and the mouse wheel over what it wraps, in steps: 1 for larger, -1 for smaller.
struct Zoom<M> {
    on_step: Option<fn(i32) -> M>,
}

#[derive(Default)]
struct ZoomState {
    ctrl: bool,
    /// The part of a step that is not complete yet.
    pending: f32,
}

impl ZoomState {
    /// Adds a movement of the wheel and returns the step it completes.
    fn turn(&mut self, delta: mouse::ScrollDelta) -> Option<i32> {
        let moved = match delta {
            mouse::ScrollDelta::Lines { y, .. } => y,
            mouse::ScrollDelta::Pixels { y, .. } => y / ZOOM_PIXELS,
        };
        if moved * self.pending < 0.0 {
            self.pending = 0.0;
        }
        self.pending += moved;
        // A little less than one, so rounding never swallows a notch.
        (self.pending.abs() > 0.99).then(|| {
            let step = if self.pending > 0.0 { 1 } else { -1 };
            self.pending = 0.0;
            step
        })
    }
}

impl<M> Effect<M> for Zoom<M> {
    type State = ZoomState;

    fn takes(
        &self,
        state: &mut ZoomState,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    ) -> bool {
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.ctrl = modifiers.control();
                state.pending = 0.0;
                false
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let Some(on_step) = self.on_step.filter(|_| state.ctrl) else {
                    return false;
                };
                if !cursor.is_over(layout.bounds()) {
                    return false;
                }
                if let Some(step) = state.turn(*delta) {
                    shell.publish(on_step(step));
                }
                shell.capture_event();
                true
            }
            _ => false,
        }
    }

    fn update(
        &self,
        _: &mut ZoomState,
        _: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &mut Shell<'_, M>,
    ) {
    }

    fn draw(
        &self,
        _: &ZoomState,
        renderer: &mut Renderer,
        _: Layout<'_>,
        _: &Rectangle,
        content: &mut dyn FnMut(&mut Renderer),
    ) {
        content(renderer);
    }
}

/// Reports Ctrl and the mouse wheel over `content`, which then does not scroll.
pub fn zoom<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    on_step: Option<fn(i32) -> M>,
) -> Element<'a, M> {
    Moving {
        effect: Zoom { on_step },
        content: content.into(),
    }
    .into()
}

// Checks --------------------------------------------------------------------------------

const CHECK: Duration = Duration::from_millis(340);

/// Lets what it wraps jump into place when `on` turns true, not when it is new on screen.
struct Check {
    on: bool,
}

#[derive(Default)]
struct CheckState {
    on: Option<bool>,
    since: Option<Instant>,
    now: Option<Instant>,
}

impl CheckState {
    /// Notes the state at `now`; true while the jump goes on.
    fn turn(&mut self, on: bool, now: Instant) -> bool {
        if self.on != Some(on) {
            self.since = (self.on.is_some() && on).then_some(now);
            self.on = Some(on);
        }
        self.now = Some(now);
        self.share() < 1.0
    }

    fn share(&self) -> f32 {
        match (self.since, self.now) {
            (Some(since), Some(now)) if !reduced() => {
                share(now.saturating_duration_since(since), Duration::ZERO, CHECK)
            }
            _ => 1.0,
        }
    }
}

impl<M> Effect<M> for Check {
    type State = CheckState;

    fn update(
        &self,
        state: &mut CheckState,
        event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    ) {
        if let Some(now) = redraw_time(event)
            && state.turn(self.on, now)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        state: &CheckState,
        renderer: &mut Renderer,
        layout: Layout<'_>,
        _viewport: &Rectangle,
        content: &mut dyn FnMut(&mut Renderer),
    ) {
        let t = state.share();
        if t >= 1.0 {
            content(renderer);
        } else {
            let grown = around(layout.bounds(), 0.2 + 0.8 * spring(t), Vector::ZERO);
            renderer.with_transformation(grown, |r| content(r));
        }
    }
}

/// Lets `content` jump into place once `on` turns true.
pub fn check<'a, M: 'a>(on: bool, content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Moving {
        effect: Check { on },
        content: content.into(),
    }
    .into()
}

// Markers -------------------------------------------------------------------------------

const GLIDE: Duration = Duration::from_millis(280);

/// A mark behind one child of a row or column that glides to the next one.
#[derive(Debug, Clone, Copy)]
pub struct Marker {
    /// The child that carries the mark.
    pub on: Option<usize>,
    /// Where the mark comes from when the row is new on screen, such as the tab of the page
    /// the user just left.
    pub from: Option<usize>,
    pub fill: Color,
    /// Its border; transparent for none.
    pub line: Color,
    pub radius: f32,
}

#[derive(Default)]
struct MarkerState {
    from: Rectangle,
    to: Rectangle,
    /// The child the mark is on.
    on: Option<usize>,
    since: Option<Instant>,
    now: Option<Instant>,
}

impl MarkerState {
    fn share(&self) -> f32 {
        match (self.since, self.now) {
            _ if reduced() => 1.0,
            (Some(since), Some(now)) => ease_out(share(
                now.saturating_duration_since(since),
                Duration::ZERO,
                GLIDE,
            )),
            _ => 1.0,
        }
    }

    fn place(&self) -> Rectangle {
        let t = self.share();
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Rectangle {
            x: mix(self.from.x, self.to.x),
            y: mix(self.from.y, self.to.y),
            width: mix(self.from.width, self.to.width),
            height: mix(self.from.height, self.to.height),
        }
    }
}

impl Marker {
    /// Place of a child, relative to the row.
    fn child(layout: Layout<'_>, index: Option<usize>) -> Option<Rectangle> {
        let origin = layout.position();
        let bounds = layout.children().nth(index?)?.bounds();
        Some(bounds - Vector::new(origin.x, origin.y))
    }
}

impl<M> Effect<M> for Marker {
    type State = MarkerState;

    fn update(
        &self,
        state: &mut MarkerState,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    ) {
        let Some(now) = redraw_time(event) else {
            return;
        };
        state.now = Some(now);
        let target = Self::child(layout, self.on);
        if state.on != self.on {
            if let Some(to) = target {
                let from = match state.on {
                    Some(_) => state.place(),
                    None => Self::child(layout, self.from).unwrap_or(to),
                };
                (state.from, state.to, state.since) = (from, to, Some(now));
            }
            state.on = self.on;
        } else if let Some(to) = target {
            // The row itself was laid out anew.
            state.to = to;
        }
        if state.on.is_some() && state.share() < 1.0 {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        state: &MarkerState,
        renderer: &mut Renderer,
        layout: Layout<'_>,
        _viewport: &Rectangle,
        content: &mut dyn FnMut(&mut Renderer),
    ) {
        if state.on.is_some() {
            let origin = layout.position();
            renderer.fill_quad(
                Quad {
                    bounds: state.place() + Vector::new(origin.x, origin.y),
                    border: Border {
                        color: self.line,
                        width: 1.0,
                        radius: self.radius.into(),
                    },
                    snap: false,
                    ..Quad::default()
                },
                self.fill,
            );
        }
        content(renderer);
    }
}

/// Puts a gliding mark behind the children of `row`, which has to be a plain row or column.
pub fn marked<'a, M: 'a>(row: impl Into<Element<'a, M>>, marker: Marker) -> Element<'a, M> {
    Moving {
        effect: marker,
        content: row.into(),
    }
    .into()
}

// Pictures ------------------------------------------------------------------------------

/// Length of a cross-fade between two pictures.
pub const CROSS_FADE: Duration = Duration::from_millis(900);
/// How much a picture grows per second, and for how long.
const DRIFT: f32 = 0.006;
const DRIFT_SECS: f32 = 20.0;

struct Slide {
    handle: Handle,
    /// Seconds this picture has been drifting.
    age: f32,
}

/// The picture on show, and the one it covers while it fades in.
#[derive(Default)]
struct Slides {
    current: Option<Slide>,
    previous: Option<Slide>,
    since: Option<Instant>,
    now: Option<Instant>,
}

impl Slides {
    /// Moves on to the frame at `now`. A missing picture leaves the last one on show.
    fn tick(&mut self, handle: Option<&Handle>, drifting: bool, now: Instant) {
        let step = self
            .now
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last))
            .min(LONGEST);
        self.now = Some(now);
        if let Some(handle) = handle
            && self
                .current
                .as_ref()
                .is_none_or(|c| c.handle.id() != handle.id())
        {
            self.previous = self.current.take();
            self.current = Some(Slide {
                handle: handle.clone(),
                age: 0.0,
            });
            self.since = Some(now);
        }
        if self.share() >= 1.0 {
            self.previous = None;
        }
        if drifting && !reduced() {
            for slide in [&mut self.current, &mut self.previous]
                .into_iter()
                .flatten()
            {
                slide.age = (slide.age + step.as_secs_f32()).min(DRIFT_SECS);
            }
        }
    }

    fn share(&self) -> f32 {
        match (self.since, self.now) {
            _ if reduced() => 1.0,
            (Some(since), Some(now)) => share(
                now.saturating_duration_since(since),
                Duration::ZERO,
                CROSS_FADE,
            ),
            _ => 1.0,
        }
    }

    fn drifts(&self) -> bool {
        !reduced() && self.current.as_ref().is_some_and(|c| c.age < DRIFT_SECS)
    }

    /// Fills `area` with the picture, but only draws what lies in `clip`.
    fn draw(
        &self,
        renderer: &mut Renderer,
        area: Rectangle,
        clip: Rectangle,
        radius: f32,
        opacity: f32,
    ) {
        let fresh = ease_out(self.share());
        let shown = [
            (self.previous.as_ref(), 1.0),
            (self.current.as_ref(), fresh),
        ];
        for (slide, visible) in shown {
            let Some(slide) = slide else { continue };
            let size = renderer
                .measure_image(&slide.handle)
                .map_or(Size::new(16.0, 9.0), |s| {
                    Size::new(s.width as f32, s.height as f32)
                });
            let fitted = ContentFit::Cover.fit(size, area.size()) * (1.0 + DRIFT * slide.age);
            let place = Rectangle::new(
                area.center() - Vector::new(fitted.width / 2.0, fitted.height / 2.0),
                fitted,
            );
            renderer.draw_image(
                Image {
                    border_radius: radius.into(),
                    opacity: opacity * visible,
                    ..Image::new(slide.handle.clone())
                },
                place,
                clip,
            );
        }
    }
}

/// A large picture that drifts slowly and cross-fades to the next one.
pub struct Backdrop {
    pub handle: Option<Handle>,
    pub height: f32,
    /// Whether the picture drifts at the moment.
    pub drifting: bool,
    /// Fades out to show what lies below, such as a trailer.
    pub hidden: bool,
}

#[derive(Default)]
struct BackdropState {
    slides: Slides,
    opacity: Option<Tween>,
}

impl<M> Widget<M, Theme, Renderer> for Backdrop {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<BackdropState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(BackdropState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, self.height)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let Some(now) = redraw_time(event) else {
            return;
        };
        let state = tree.state.downcast_mut::<BackdropState>();
        let on_screen = layout.bounds().intersects(viewport);
        let drifting = self.drifting && !self.hidden && on_screen;
        state.slides.tick(self.handle.as_ref(), drifting, now);
        let opacity = state.opacity.get_or_insert(Tween::at(1.0, now, CROSS_FADE));
        opacity.go(if self.hidden { 0.0 } else { 1.0 }, now);
        if on_screen && (state.slides.share() < 1.0 || opacity.moving(now)) {
            shell.request_redraw();
        } else if drifting && state.slides.drifts() {
            shell.request_redraw_at(now + CALM);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<BackdropState>();
        let opacity = match (&state.opacity, state.slides.now) {
            (Some(opacity), Some(now)) => opacity.value(now),
            _ => 1.0,
        };
        let bounds = layout.bounds();
        if opacity > 0.0
            && let Some(clip) = bounds.intersection(viewport)
        {
            // The software renderer ignores the clip of a picture, a layer's clip it honours.
            renderer.with_layer(clip, |renderer| {
                state.slides.draw(renderer, bounds, bounds, 0.0, opacity);
            });
        }
    }
}

impl<'a, M: 'a> From<Backdrop> for Element<'a, M> {
    fn from(backdrop: Backdrop) -> Self {
        Self::new(backdrop)
    }
}

/// The surface of the bar at the top: tinted glass. iced cannot blur what lies behind a
/// widget, so over the banner it shows the matching part of a blurred copy instead.
pub struct Glass {
    /// How dark the glass is.
    pub tint: f32,
    /// The blurred copy of the picture behind the glass.
    pub frost: Option<Handle>,
    /// Where that picture lies in the window.
    pub area: Rectangle,
}

#[derive(Default)]
struct GlassState {
    slides: Slides,
    tint: Option<Tween>,
    frosted: Option<Tween>,
}

const TINT: Duration = Duration::from_millis(300);

impl<M> Effect<M> for Glass {
    type State = GlassState;

    fn update(
        &self,
        state: &mut GlassState,
        event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
    ) {
        let Some(now) = redraw_time(event) else {
            return;
        };
        state.slides.tick(self.frost.as_ref(), false, now);
        let tint = state.tint.get_or_insert(Tween::at(self.tint, now, TINT));
        tint.go(self.tint, now);
        let frosted = state.frosted.get_or_insert(Tween::at(0.0, now, TINT));
        frosted.go(if self.frost.is_some() { 1.0 } else { 0.0 }, now);
        if tint.moving(now) || frosted.moving(now) || state.slides.share() < 1.0 {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        state: &GlassState,
        renderer: &mut Renderer,
        layout: Layout<'_>,
        viewport: &Rectangle,
        content: &mut dyn FnMut(&mut Renderer),
    ) {
        let value = |tween: &Option<Tween>, or: f32| match (tween, state.slides.now) {
            (Some(tween), Some(now)) => tween.value(now),
            _ => or,
        };
        let bounds = layout.bounds();
        let frosted = value(&state.frosted, 0.0);
        if frosted > 0.0 && bounds.intersects(&self.area) {
            renderer.with_layer(bounds, |renderer| {
                state
                    .slides
                    .draw(renderer, self.area, bounds, theme::PILL, frosted);
            });
        }
        // Pictures lie above surfaces within a layer, so the tint needs the next one.
        renderer.with_layer(*viewport, |renderer| {
            // Two quads: a border replaces the fill below it, and the bare picture would shine
            // through as a bright rim.
            let mut pill = |color, width, fill| {
                renderer.fill_quad(
                    Quad {
                        bounds,
                        border: Border {
                            color,
                            width,
                            radius: theme::PILL.into(),
                        },
                        ..Quad::default()
                    },
                    fill,
                );
            };
            let tint = theme::alpha(theme::BG, value(&state.tint, self.tint));
            pill(Color::TRANSPARENT, 0.0, tint);
            pill(theme::LINE, 1.0, Color::TRANSPARENT);
            content(renderer);
        });
    }
}

/// Lays `content` on glass.
pub fn glass<'a, M: 'a>(content: impl Into<Element<'a, M>>, glass: Glass) -> Element<'a, M> {
    Moving {
        effect: glass,
        content: content.into(),
    }
    .into()
}

// Drifting lights -----------------------------------------------------------------------

/// Soft lights that drift over a dark page. Each colour has a weight; the lights fade from
/// one mix to the next, and gather in the middle when asked to.
pub struct Lights {
    pub colors: Vec<(Handle, f32)>,
    pub gather: bool,
}

#[derive(Default)]
struct LightsState {
    clock: f32,
    weights: Vec<f32>,
    gathered: f32,
    now: Option<Instant>,
}

/// A soft round light as a picture. The grain hides the steps of its long gradient.
pub fn light(color: Color) -> Handle {
    const SIZE: u32 = 256;
    let [r, g, b, _] = color.into_rgba8();
    let mut noise = 0x9e37_79b9_u32;
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let half = SIZE as f32 / 2.0;
            let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let near = (1.0 - (dx * dx + dy * dy).sqrt() / half).max(0.0);
            let soft = near * near * (3.0 - 2.0 * near);
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let grain = (noise % 256) as f32 / 256.0;
            pixels.extend([r, g, b, (soft * 255.0 + grain).min(255.0) as u8]);
        }
    }
    Handle::from_rgba(SIZE, SIZE, pixels)
}

/// Home, reach, speed and size of each light, as shares of the window.
const SPOTS: [(f32, f32, f32, f32, f32); 4] = [
    (0.18, 0.20, 0.10, 0.23, 1.15),
    (0.82, 0.30, 0.12, 0.17, 1.00),
    (0.62, 0.88, 0.14, 0.20, 1.25),
    (0.10, 0.92, 0.09, 0.27, 0.85),
];

impl<M> Widget<M, Theme, Renderer> for Lights {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<LightsState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(LightsState {
            weights: self.colors.iter().map(|(_, weight)| *weight).collect(),
            ..LightsState::default()
        })
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let Some(now) = redraw_time(event) else {
            return;
        };
        let state = tree.state.downcast_mut::<LightsState>();
        let step = state
            .now
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last))
            .min(LONGEST)
            .as_secs_f32();
        state.now = Some(now);
        let goals = self.colors.iter().map(|(_, weight)| *weight);
        let gather = if self.gather { 1.0 } else { 0.0 };
        if reduced() {
            state.weights = goals.collect();
            state.gathered = gather;
            return;
        }
        state.clock += step;
        let near = 1.0 - (-step / 0.35).exp();
        for (weight, goal) in state.weights.iter_mut().zip(goals) {
            *weight += (goal - *weight) * near;
        }
        state.gathered += (gather - state.gathered) * near;
        if self.gather {
            shell.request_redraw();
        } else {
            shell.request_redraw_at(now + CALM);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<LightsState>();
        let bounds = layout.bounds();
        let edge = bounds.width.max(bounds.height);
        renderer.with_layer(bounds, |renderer| {
            for (index, (x, y, reach, speed, size)) in SPOTS.into_iter().enumerate() {
                let phase = index as f32 * 1.7;
                let angle = state.clock * speed * 1.6 + phase;
                let (dx, dy) = (angle.sin() * reach, (angle * 0.8).cos() * reach);
                let mix = |from: f32| from + (0.5 - from) * state.gathered;
                let center = iced::Point::new(
                    bounds.x + bounds.width * mix(x + dx),
                    bounds.y + bounds.height * mix(y + dy),
                );
                let size = edge * size * (1.0 - 0.45 * state.gathered);
                let place = Rectangle::new(
                    center - Vector::new(size / 2.0, size / 2.0),
                    Size::new(size, size),
                );
                // The lights take turns with the colours, so a mix shows side by side.
                let count = self.colors.len().max(1);
                for (nth, (handle, _)) in self.colors.iter().enumerate() {
                    let own = if nth == index % count { 1.0 } else { 0.55 };
                    let weight = state.weights.get(nth).copied().unwrap_or(0.0);
                    let opacity = 0.5 * weight * own * (1.0 + 0.8 * state.gathered);
                    if opacity > 0.004 {
                        renderer.draw_image(
                            Image {
                                opacity: opacity.min(1.0),
                                ..Image::new(handle.clone())
                            },
                            place,
                            bounds,
                        );
                    }
                }
            }
        });
    }
}

impl<'a, M: 'a> From<Lights> for Element<'a, M> {
    fn from(lights: Lights) -> Self {
        Self::new(lights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_goal_starts_where_the_number_is() {
        let start = Instant::now();
        let second = Duration::from_secs(1);
        let mut tween = Tween::at(0.0, start, second);
        assert!(!tween.moving(start));
        tween.go(1.0, start);
        let half = tween.value(start + second / 2);
        assert!(half > 0.5 && half < 1.0, "eased out: {half}");
        tween.go(0.0, start + second / 2);
        assert_eq!(tween.value(start + second / 2), half);
        assert_eq!(tween.value(start + second * 2), 0.0);
        assert!(!tween.moving(start + second * 2));
    }

    #[test]
    fn the_wheel_zooms_by_notches_and_a_touchpad_by_distance() {
        let lines = |y| mouse::ScrollDelta::Lines { x: 0.0, y };
        let pixels = |y| mouse::ScrollDelta::Pixels { x: 0.0, y };
        let mut state = ZoomState::default();
        assert_eq!(state.turn(lines(1.0)), Some(1));
        assert_eq!(state.turn(lines(-1.0)), Some(-1));
        assert_eq!(state.turn(pixels(50.0)), None);
        assert_eq!(state.turn(pixels(50.0)), Some(1));
        // Turning back starts over.
        assert_eq!(state.turn(pixels(80.0)), None);
        assert_eq!(state.turn(pixels(-50.0)), None);
        assert_eq!(state.turn(pixels(-50.0)), Some(-1));
    }

    #[test]
    fn a_check_only_jumps_when_it_is_set() {
        let start = Instant::now();
        let mut state = CheckState::default();
        assert!(
            !state.turn(true, start),
            "it was set before the page opened"
        );
        assert!(!state.turn(false, start), "taking it away is quiet");
        assert!(state.turn(true, start));
        assert!(!state.turn(true, start + CHECK));
    }

    #[test]
    fn staggered_parts_start_one_after_another_and_all_arrive() {
        let early = STAGGER / 2;
        assert!(staggered(early, 0) > 0.0);
        assert_eq!(staggered(early, 1), 0.0);
        assert_eq!(staggered(ENTER + STAGGER * 5, 5), 1.0);
    }

    #[test]
    fn a_picture_stays_until_the_next_one_covers_it() {
        let start = Instant::now();
        let picture = |shade| Handle::from_rgba(1, 1, vec![shade; 4]);
        let (first, second) = (picture(1), picture(2));
        let mut slides = Slides::default();
        slides.tick(Some(&first), true, start);
        slides.tick(Some(&first), true, start + CROSS_FADE);
        assert!(slides.previous.is_none());
        assert!(slides.drifts());

        // The next picture is still loading.
        slides.tick(None, true, start + CROSS_FADE);
        assert!(slides.current.is_some());
        slides.tick(Some(&second), true, start + CROSS_FADE);
        assert!(slides.previous.is_some() && slides.share() < 1.0);
        slides.tick(Some(&second), true, start + CROSS_FADE * 2);
        assert!(slides.previous.is_none());
    }

    #[test]
    fn the_drift_of_a_picture_comes_to_an_end() {
        let start = Instant::now();
        let picture = Handle::from_rgba(1, 1, vec![1; 4]);
        let mut slides = Slides::default();
        for frame in 0..(DRIFT_SECS as u32 * 10 + 20) {
            slides.tick(Some(&picture), true, start + LONGEST * frame);
        }
        assert!(!slides.drifts());
    }
}
