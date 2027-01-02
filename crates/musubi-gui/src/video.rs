//! Videowiedergabe im App-Fenster über GStreamer.
//!
//! [`EmbeddedPlayer`] erfüllt den Vertrag `PlayerBackend` des Kerns, Fortschritt, Gesehen-Schwelle
//! und Sync laufen dort. GStreamer-Objekte leben auf dem UI-Thread, der
//! Kern spricht über einen Kanal mit ihnen.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use iced::mouse::Interaction;
use iced::widget::image::Handle;
use iced::widget::{
    Space, button, center, column, container, image, mouse_area, opaque, responsive, rich_text,
    row, scrollable, slider, span, stack, text,
};
use iced::{
    Center, Color, ContentFit, Element, Fill, Rectangle, Right, Subscription, Task, window,
};
use iced_video_player::{Video, VideoPlayer};
use musubi_core::domain::{Previews, Segment, SegmentKind, SkipTarget, segment_at};
use musubi_core::{
    PlayerBackend, PlayerCommand, PlayerConfig, SkipMode, SubtitleSize, SubtitleStyle,
};
use musubi_player::{
    EndReason, OpenRequest, PlayItem, PlayerEvent, PlayerSession, Result as PlayerResult,
    SessionHandle, SubtitleTrack,
};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::{Mutex, mpsc};

use crate::app::{App, Message};
use crate::icons::Icon;
use crate::subtitles::{Cues, Place, Run, Source};
use crate::{theme, ui};

const REQUIRED_ELEMENTS: [&str; 5] = [
    "playbin",
    "appsink",
    "videoconvert",
    "souphttpsrc",
    "matroskademux",
];
const VIDEO_SINK: &str = "videoconvert ! videoscale ! appsink name=iced_video drop=true \
                          caps=video/x-raw,format=NV12,pixel-aspect-ratio=1/1";
const SEEK_STEP: f64 = 10.0;
const PREROLL_TIMEOUT: u64 = 60;
const CONTROLS_VISIBLE: Duration = Duration::from_secs(3);
const POSITION_INTERVAL: Duration = Duration::from_secs(1);
const EVENT_BUFFER: usize = 256;
/// Distance of the skip button from the bottom, clear of the seek bar and its buttons.
const SKIP_BOTTOM: f32 = 116.0;
/// Distance of a toast from the bottom while the player is open, clear of the skip button.
pub const TOAST_BOTTOM: f32 = SKIP_BOTTOM + 60.0;
/// Space left and right of the seek bar: the edge, a time of fixed width, and a gap. The
/// preview picture is placed with the same numbers.
const BAR_PADDING: f32 = 24.0;
const TIME_WIDTH: f32 = 52.0;
const TIME_GAP: f32 = 14.0;
/// Width of the preview picture above the seek bar, and its distance from the bottom.
const PREVIEW_WIDTH: f32 = 240.0;
const PREVIEW_BOTTOM: f32 = 92.0;
/// Distance of the track menu from the bottom edge, just above the row of buttons.
const MENU_BOTTOM: f32 = 66.0;
const MENU_WIDTH: f32 = 260.0;
const MENU_MAX_HEIGHT: f32 = 320.0;
/// Text subtitles: limits of the font size. Their height as a share of the window is chosen
/// in the settings.
const SUBTITLE_SIZE: (f32, f32) = (14.0, 64.0);
/// Distance of subtitles from the edges, and clear of the title and the controls.
const SUBTITLE_EDGE: f32 = 32.0;
/// Room left and right of a subtitle, as a share of the picture's width.
const SUBTITLE_SIDE: f32 = 0.05;
/// Where the copies that shade a subtitle letter lie: a thin rim and a drop to the lower right.
const SUBTITLE_SHADOW: [(f32, f32); 9] = [
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
    (-1.0, 0.0),
    (1.0, 0.0),
    (-1.0, 1.0),
    (0.0, 1.0),
    (1.0, 1.0),
    (2.0, 2.0),
];
/// How long to wait for the next part of an external subtitle file.
const SUBTITLE_TIMEOUT: u64 = 20;
/// The same for a track the server has to cut out of the video first, which takes a while.
const EXTRACT_TIMEOUT: u64 = 90;
const SUBTITLE_UNDER_TITLE: f32 = 96.0;

#[derive(Debug, Clone)]
pub enum Command {
    Open(Box<OpenRequest>, mpsc::Sender<PlayerEvent>),
    Append(Box<PlayItem>),
    /// The parts of this playlist item that can be skipped.
    Segments(usize, Vec<Segment>),
    /// This playlist item has pictures for the seek bar.
    Previews(usize, Previews),
    Control(PlayerCommand),
}

/// Empfängerseite für die Befehle des Kerns.
#[derive(Clone)]
pub struct VideoLink(Arc<Mutex<mpsc::UnboundedReceiver<Command>>>);

impl std::fmt::Debug for VideoLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VideoLink")
    }
}

impl Hash for VideoLink {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "musubi-video".hash(state);
    }
}

struct EmbeddedPlayer {
    commands: mpsc::UnboundedSender<Command>,
}

struct EmbeddedSession {
    commands: mpsc::UnboundedSender<Command>,
}

fn send(commands: &mpsc::UnboundedSender<Command>, command: Command) -> PlayerResult<()> {
    commands
        .send(command)
        .map_err(|_| musubi_player::PlayerError::Disconnected)
}

#[async_trait]
impl PlayerSession for EmbeddedSession {
    async fn append(&self, item: PlayItem) -> PlayerResult<()> {
        send(&self.commands, Command::Append(Box::new(item)))
    }

    async fn set_segments(&self, index: usize, segments: Vec<Segment>) -> PlayerResult<()> {
        send(&self.commands, Command::Segments(index, segments))
    }

    async fn set_previews(&self, index: usize, previews: Previews) -> PlayerResult<()> {
        send(&self.commands, Command::Previews(index, previews))
    }

    async fn command(&self, command: PlayerCommand) -> PlayerResult<()> {
        send(&self.commands, Command::Control(command))
    }
}

#[async_trait]
impl PlayerBackend for EmbeddedPlayer {
    async fn open(
        &self,
        request: OpenRequest,
    ) -> PlayerResult<(SessionHandle, mpsc::Receiver<PlayerEvent>)> {
        let (events, receiver) = mpsc::channel(EVENT_BUFFER);
        send(&self.commands, Command::Open(Box::new(request), events))?;
        let session = EmbeddedSession {
            commands: self.commands.clone(),
        };
        Ok((Arc::new(session), receiver))
    }
}

/// Der eingebettete Player, sofern GStreamer und alle nötigen Plugins vorhanden sind.
pub fn embedded_player() -> Option<(Arc<dyn PlayerBackend>, VideoLink)> {
    if let Err(error) = gst::init() {
        tracing::warn!(%error, "GStreamer could not be started");
        return None;
    }
    let missing: Vec<&str> = REQUIRED_ELEMENTS
        .into_iter()
        .filter(|name| gst::ElementFactory::find(name).is_none())
        .collect();
    if !missing.is_empty() {
        tracing::warn!(?missing, "GStreamer plugins are missing");
        return None;
    }
    let (commands, receiver) = mpsc::unbounded_channel();
    let player: Arc<dyn PlayerBackend> = Arc::new(EmbeddedPlayer { commands });
    Some((player, VideoLink(Arc::new(Mutex::new(receiver)))))
}

/// Wiedergabeliste. Der Kern hängt Folgeepisoden an, sobald eine Episode läuft.
#[derive(Debug, Default)]
struct Playlist {
    items: Vec<PlayItem>,
    index: usize,
}

impl Playlist {
    fn next_index(&self) -> Option<usize> {
        (self.index + 1 < self.items.len()).then_some(self.index + 1)
    }

    fn previous_index(&self) -> Option<usize> {
        self.index.checked_sub(1)
    }
}

/// Nächster Untertitelzustand: alle Spuren der Reihe nach, danach aus.
fn next_subtitle(current: i32, count: i32, enabled: bool) -> (i32, bool) {
    if count == 0 {
        return (current, false);
    }
    if !enabled {
        return (0, true);
    }
    if current + 1 >= count {
        (current, false)
    } else {
        (current + 1, true)
    }
}

/// Which list of tracks is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Subtitles,
    Audio,
}

/// What the menu calls the track at `index`: its language and, if it says more, its title.
fn track_label(index: i32, language: Option<&str>, title: Option<&str>) -> String {
    let language = language.and_then(language_name);
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    match (language, title) {
        (Some(language), Some(title)) if !title.eq_ignore_ascii_case(&language) => {
            format!("{language} · {title}")
        }
        (Some(language), _) => language,
        (None, Some(title)) => title.to_owned(),
        (None, None) => format!("Track {}", index + 1),
    }
}

/// English name of an ISO 639 code. Unknown codes are shown as they are.
fn language_name(code: &str) -> Option<String> {
    let name = match code.to_ascii_lowercase().as_str() {
        "" | "und" => return None,
        "de" | "deu" | "ger" => "German",
        "en" | "eng" => "English",
        "ja" | "jpn" => "Japanese",
        "fr" | "fra" | "fre" => "French",
        "es" | "spa" => "Spanish",
        "it" | "ita" => "Italian",
        "pt" | "por" => "Portuguese",
        "ru" | "rus" => "Russian",
        "ko" | "kor" => "Korean",
        "zh" | "zho" | "chi" => "Chinese",
        other => return Some(other.to_uppercase()),
    };
    Some(name.to_owned())
}

/// The name of every audio or text track of the running stream. An external subtitle file
/// carries no tags of its own, so what Jellyfin says about it stands in.
fn track_names(session: &Session, video: &Video, kind: TrackKind) -> Vec<String> {
    let external = session
        .playlist
        .items
        .get(session.playlist.index)
        .and_then(|item| item.subtitles.first());
    track_names_of(&video.pipeline(), external, kind)
}

fn track_names_of(
    pipeline: &gst::Pipeline,
    external: Option<&SubtitleTrack>,
    kind: TrackKind,
) -> Vec<String> {
    let (count, signal) = match kind {
        TrackKind::Subtitles => ("n-text", "get-text-tags"),
        TrackKind::Audio => ("n-audio", "get-audio-tags"),
    };
    let external = external.filter(|_| kind == TrackKind::Subtitles);
    (0..pipeline.property::<i32>(count))
        .map(|index| {
            let tags = pipeline.emit_by_name::<Option<gst::TagList>>(signal, &[&index]);
            let tags = tags.as_deref();
            let language = tags.and_then(|t| {
                t.get::<gst::tags::LanguageCode>()
                    .map(|v| v.get().to_owned())
            });
            let title = tags.and_then(|t| t.get::<gst::tags::Title>().map(|v| v.get().to_owned()));
            match external {
                Some(file) if language.is_none() && title.is_none() => {
                    track_label(index, file.language.as_deref(), file.title.as_deref())
                }
                _ => track_label(index, language.as_deref(), title.as_deref()),
            }
        })
        .collect()
}

/// Zerlegt `Name: Wert`. Der Wert darf selbst Doppelpunkte enthalten.
fn split_header(header: &str) -> Option<(&str, &str)> {
    let (name, value) = header.split_once(':')?;
    Some((name.trim(), value.trim()))
}

/// GStreamer-Objekte eines fertig geladenen Streams.
#[derive(Debug, Clone)]
pub struct Prepared {
    pipeline: gst::Pipeline,
    sink: gst_app::AppSink,
    cues: SharedCues,
}

/// Filled on GStreamer's threads, read when the picture is drawn.
type SharedCues = Arc<std::sync::Mutex<Cues>>;

fn lock(cues: &SharedCues) -> std::sync::MutexGuard<'_, Cues> {
    // A poisoned lock still holds the lines collected so far.
    cues.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Takes every plain text line off `pad` into `cues`. It goes no further: GStreamer's text
/// overlay holds one line at a time and everything behind it would arrive too late.
fn collect(pad: &gst::Pad, source: Source, cues: &SharedCues) {
    let cues = cues.clone();
    pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
        let kind = pad
            .current_caps()
            .and_then(|caps| caps.structure(0).map(|s| s.name().to_string()));
        // The external file passes its pad unparsed and is read on its own. Every other
        // track counts as one of the video's, even before it has a line to show.
        if kind.as_deref() != Some("application/x-subtitle") {
            lock(&cues).track(source);
        }
        if kind.as_deref() == Some("text/x-raw")
            && let Some(buffer) = info.buffer()
            && let (Some(start), Some(duration)) = (buffer.pts(), buffer.duration())
            && let Ok(data) = buffer.map_readable()
        {
            let line = String::from_utf8_lossy(&data);
            let end = start + duration;
            lock(&cues).add(source, start.into(), end.into(), &line);
            return gst::PadProbeReturn::Drop;
        }
        gst::PadProbeReturn::Ok
    });
}

/// Takes over drawing plain text subtitles from GStreamer. Without `assrender`, styled
/// subtitles go through GStreamer's text overlay too, so it then has to keep drawing.
fn take_over_text(element: &gst::Element) -> bool {
    if gst::ElementFactory::find("assrender").is_none() {
        return false;
    }
    let Some(bin) = element.downcast_ref::<gst::Bin>() else {
        return false;
    };
    bin.connect_deep_element_added(|_, _, added| {
        // No line reaches the overlay any more, so the picture must not wait for one.
        if added.factory().is_some_and(|f| f.name() == "textoverlay") {
            added.set_property("wait-text", false);
        }
    });
    true
}

fn pipeline_error(pipeline: &gst::Pipeline) -> String {
    pipeline
        .bus()
        .and_then(|bus| bus.timed_pop_filtered(gst::ClockTime::ZERO, &[gst::MessageType::Error]))
        .and_then(|message| match message.view() {
            // Nur der Fehlertext: Die Debug-Zeile kann die Stream-URL samt Zugangsdaten enthalten.
            gst::MessageView::Error(error) => Some(error.error().to_string()),
            _ => None,
        })
        .unwrap_or_else(|| "the video could not be opened".to_owned())
}

fn wait_for_preroll(pipeline: &gst::Pipeline) -> Result<(), String> {
    let (result, _, _) = pipeline.state(gst::ClockTime::from_seconds(PREROLL_TIMEOUT));
    result.map(|_| ()).map_err(|_| pipeline_error(pipeline))
}

/// Reads a whole external subtitle file into `cues`. Inside the playback pipeline its lines
/// would only come one at a time. A styled file yields nothing here and is drawn by `assrender`.
fn read_subtitle_file(
    uri: &str,
    headers: &[(String, String)],
    source_of_lines: Source,
    patience: u64,
    cues: &SharedCues,
) -> Result<(), String> {
    let source = gst::Element::make_from_uri(gst::URIType::Src, uri, None)
        .map_err(|_| "the subtitle file has an unknown address".to_owned())?;
    add_headers(&source, headers);
    let sink = gst_app::AppSink::builder().sync(false).build();
    let pipeline = gst::Pipeline::new();
    let chain = [&source, sink.upcast_ref()];
    pipeline.add_many(chain).map_err(|e| e.to_string())?;
    gst::Element::link_many(chain).map_err(|e| e.to_string())?;
    if pipeline.set_state(gst::State::Playing).is_err() {
        let error = pipeline_error(&pipeline);
        let _ = pipeline.set_state(gst::State::Null);
        return Err(error);
    }
    let patience = gst::ClockTime::from_seconds(patience);
    let mut file = Vec::new();
    while let Some(sample) = sink.try_pull_sample(patience) {
        if let Some(buffer) = sample.buffer()
            && let Ok(data) = buffer.map_readable()
        {
            file.extend_from_slice(&data);
        }
    }
    let complete = sink.is_eos();
    let _ = pipeline.set_state(gst::State::Null);
    // Files that are not UTF-8 are in practice Western European ones.
    let content = String::from_utf8(file)
        .unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect());
    lock(cues).set_file(source_of_lines, &content);
    complete
        .then_some(())
        .ok_or_else(|| "the file did not arrive completely".to_owned())
}

/// Sends the Jellyfin login along, where the source is an HTTP one.
fn add_headers(source: &gst::Element, headers: &[(String, String)]) {
    if source.has_property("extra-headers", None) {
        let mut structure = gst::Structure::new_empty("extra-headers");
        for (name, value) in headers {
            structure.set(name.as_str(), value.as_str());
        }
        source.set_property("extra-headers", &structure);
    }
}

/// Öffnet einen Stream bis zum ersten Bild. Blockiert und läuft deshalb abseits des UI-Threads.
/// `own_text` says whether the caller draws plain text subtitles itself.
fn prepare(item: &PlayItem, headers: &[String], own_text: bool) -> Result<Prepared, String> {
    let description = format!("playbin video-sink=\"{VIDEO_SINK}\"");
    let element = gst::parse::launch(&description).map_err(|e| e.to_string())?;
    element.set_property("uri", item.url.expose_secret());
    if let Some(subtitle) = item.subtitles.first() {
        element.set_property("suburi", subtitle.url.expose_secret());
    }
    let extra: Vec<(String, String)> = headers
        .iter()
        .filter_map(|h| split_header(h).map(|(n, v)| (n.to_owned(), v.to_owned())))
        .collect();
    let login = extra.clone();
    element.connect("source-setup", false, move |args| {
        let source = args.get(1).and_then(|v| v.get::<gst::Element>().ok())?;
        add_headers(&source, &extra);
        None
    });
    let cues = SharedCues::default();
    // A subtitle that cannot be read must not keep the video from playing.
    if own_text
        && let Some(subtitle) = item.subtitles.first()
        && let Err(error) = read_subtitle_file(
            subtitle.url.expose_secret(),
            &login,
            Source::External,
            SUBTITLE_TIMEOUT,
            &cues,
        )
    {
        tracing::warn!(%error, "the subtitle file could not be read");
    }
    let own_text = own_text && take_over_text(&element);
    let pipeline = element
        .downcast::<gst::Pipeline>()
        .map_err(|_| "unexpected GStreamer pipeline".to_owned())?;
    let opened = (|| {
        pipeline
            .set_state(gst::State::Paused)
            .map_err(|_| pipeline_error(&pipeline))?;
        wait_for_preroll(&pipeline)?;
        let tracks: i32 = if own_text {
            pipeline.property("n-text")
        } else {
            0
        };
        for index in 0..tracks {
            let pad = pipeline.emit_by_name::<Option<gst::Pad>>("get-text-pad", &[&index]);
            if let Some(pad) = pad {
                collect(&pad, Source::Track(index), &cues);
            }
        }
        // Lines read during preroll have passed already; seeking, if only to the start,
        // sends them again.
        let start = item.start_secs.filter(|s| *s > 0.0);
        if start.is_some() || tracks > 0 {
            let start = start.unwrap_or(0.0);
            pipeline
                .seek_simple(
                    gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                    gst::ClockTime::from_seconds_f64(start),
                )
                .map_err(|e| e.to_string())?;
            wait_for_preroll(&pipeline)?;
        }
        let bin_sink: gst::Element = pipeline.property("video-sink");
        let sink = bin_sink
            .downcast::<gst::Bin>()
            .ok()
            .and_then(|bin| bin.by_name("iced_video"))
            .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
            .ok_or_else(|| "the video sink is missing".to_owned())?;
        Ok(sink)
    })();
    // Whole files of the tracks inside the video: a line that began before the point
    // playback starts or jumps to is only in there. With an external file, GStreamer
    // numbers the tracks differently, so the lines read while playing have to do.
    if opened.is_ok() && own_text && item.subtitles.is_empty() && !item.embedded.is_empty() {
        let (tracks, login, cues) = (item.embedded.clone(), login.clone(), cues.clone());
        std::thread::spawn(move || {
            for subtitle in tracks {
                if let Err(error) = read_subtitle_file(
                    subtitle.url.expose_secret(),
                    &login,
                    Source::Track(subtitle.track),
                    EXTRACT_TIMEOUT,
                    &cues,
                ) {
                    tracing::warn!(%error, track = subtitle.track, "a subtitle track could not be read");
                }
            }
        });
    }
    match opened {
        Ok(sink) => Ok(Prepared {
            pipeline,
            sink,
            cues,
        }),
        Err(error) => {
            let _ = pipeline.set_state(gst::State::Null);
            Err(error)
        }
    }
}

/// Opens the first item of `request` for a small player outside of a session.
pub async fn prepare_clip(request: OpenRequest) -> Result<Prepared, String> {
    let headers: Vec<String> = request
        .http_headers
        .iter()
        .map(|h| h.expose_secret().to_owned())
        .collect();
    tokio::task::spawn_blocking(move || prepare(&request.first, &headers, false))
        .await
        .map_err(|e| e.to_string())?
}

/// Starts a prepared clip.
pub fn open_clip(prepared: Prepared, muted: bool) -> Result<Video, String> {
    // Before it plays, so not even its first moment is heard.
    prepared.pipeline.set_property("mute", muted);
    Video::from_gst_pipeline(prepared.pipeline, prepared.sink, None).map_err(|e| e.to_string())
}

/// Ends a prepared clip that nobody wants any more.
pub fn discard(prepared: &Prepared) {
    let _ = prepared.pipeline.set_state(gst::State::Null);
}

/// Where playback is. While a jump is loading GStreamer cannot say, and the video widget
/// turns that into 0; a second jump would then start from the beginning.
#[derive(Default)]
struct Playhead(Cell<f64>);

impl Playhead {
    /// Takes over what the player says, or keeps the last known place while it is silent.
    fn read(&self, live: Option<f64>) -> f64 {
        if let Some(live) = live {
            self.0.set(live);
        }
        self.0.get()
    }

    fn jump(&self, to: f64) {
        self.0.set(to);
    }
}

struct Session {
    events: mpsc::Sender<PlayerEvent>,
    headers: Vec<String>,
    playlist: Playlist,
    video: Option<Video>,
    playhead: Playhead,
    subtitles_on: bool,
    /// Plain text lines of the current item.
    cues: SharedCues,
    last_position: Instant,
    /// The parts of the current item that can be skipped.
    segments: Vec<Segment>,
    /// Segments skipped automatically. Once each, so that going back into an intro on
    /// purpose shows it.
    auto_skipped: Vec<usize>,
    /// Pictures for the seek bar of the current item, if the server has any.
    previews: Option<Previews>,
    /// Their sheets, fetched when first pointed at. `None` while on the way or not to be had.
    sheets: HashMap<u32, Option<Handle>>,
}

impl Session {
    fn emit(&self, event: PlayerEvent) {
        if self.events.try_send(event).is_err() {
            tracing::debug!("playback event dropped");
        }
    }

    /// Where playback is, in seconds. During a jump that is where it leads.
    fn position(&self) -> f64 {
        let live = self
            .video
            .as_ref()
            .and_then(|video| video.pipeline().query_position::<gst::ClockTime>());
        self.playhead.read(live.map(gst::ClockTime::seconds_f64))
    }

    /// The segment on screen, unless its kind is switched off.
    fn skippable(&self, config: &PlayerConfig) -> Option<(usize, Segment, SkipMode)> {
        self.video.as_ref()?;
        let position = self.position();
        let (index, segment) = segment_at(&self.segments, position)?;
        let mode = config.skip_mode(segment.kind);
        (mode != SkipMode::Off).then_some((index, segment, mode))
    }

    fn skip_target(&self, segment: &Segment) -> SkipTarget {
        let duration = self
            .video
            .as_ref()
            .map_or(0.0, |v| v.duration().as_secs_f64());
        segment.skip_target(duration, self.playlist.next_index().is_some())
    }

    fn title(&self) -> &str {
        self.playlist
            .items
            .get(self.playlist.index)
            .map_or("", |i| i.title.as_str())
    }

    fn report_position(&self, video: &Video) {
        self.emit(PlayerEvent::Position {
            position: self.position(),
            duration: Some(video.duration().as_secs_f64()).filter(|d| *d > 0.0),
            paused: video.paused(),
        });
    }
}

pub struct State {
    session: Option<Session>,
    generation: u64,
    controls_until: Instant,
    fullscreen: bool,
    seek_preview: Option<f64>,
    /// Where on the seek bar the pointer rests, in seconds.
    hovered: Option<f64>,
    volume: f64,
    /// Lautstärke vor dem Stummschalten.
    unmuted_volume: f64,
    menu: Option<TrackKind>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            session: None,
            generation: 0,
            controls_until: Instant::now(),
            fullscreen: false,
            seek_preview: None,
            hovered: None,
            volume: 1.0,
            unmuted_volume: 1.0,
            menu: None,
        }
    }
}

impl State {
    pub fn is_active(&self) -> bool {
        self.session.is_some()
    }

    fn show_controls(&mut self) {
        self.controls_until = Instant::now() + CONTROLS_VISIBLE;
    }

    fn controls_visible(&self) -> bool {
        let paused = self
            .session
            .as_ref()
            .and_then(|s| s.video.as_ref())
            .is_none_or(Video::paused);
        paused
            || Instant::now() < self.controls_until
            || self.seek_preview.is_some()
            || self.menu.is_some()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Key {
    Pause,
    Back,
    Forward,
    Fullscreen,
    Mute,
    Skip,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Command(Command),
    Prepared(u64, Result<Prepared, String>),
    EndOfStream,
    Tick,
    Activity,
    Control(PlayerCommand),
    /// Skips the segment on screen.
    Skip,
    Key(Key),
    Stop,
    ToggleFullscreen,
    SeekPreview(f64),
    /// The pointer moved over the seek bar, or left it.
    SeekHover(Option<f64>),
    /// A sheet of preview pictures arrived, for the item loaded in this generation.
    Sheet(u64, u32, Result<Vec<u8>, String>),
    SeekCommit,
    Volume(f64),
    ToggleMute,
    ToggleMenu(TrackKind),
    CloseMenu,
    /// Closes the track menu, or the player if none is open.
    Escape,
    /// `None` turns subtitles off.
    PickSubtitle(Option<i32>),
    PickAudio(i32),
    /// The picture changed, so the subtitles may have to.
    NewFrame,
}

fn command_stream(link: &VideoLink) -> impl iced::futures::Stream<Item = Message> + use<> {
    let link = link.clone();
    iced::stream::channel(32, async move |mut output| {
        use iced::futures::SinkExt;
        let mut receiver = link.0.lock().await;
        while let Some(command) = receiver.recv().await {
            if output
                .send(Message::Video(Msg::Command(command)))
                .await
                .is_err()
            {
                return;
            }
        }
    })
}

pub fn subscription(state: &State, link: Option<&VideoLink>) -> Subscription<Message> {
    let commands = link.map_or_else(Subscription::none, |link| {
        Subscription::run_with(link.clone(), command_stream)
    });
    let ticks = if state.is_active() {
        iced::time::every(Duration::from_millis(250)).map(|_| Message::Video(Msg::Tick))
    } else {
        Subscription::none()
    };
    Subscription::batch([commands, ticks])
}

/// Lädt den Eintrag `index` im Hintergrund. Das Ergebnis kommt als [`Msg::Prepared`].
fn load(app: &mut App, index: usize) -> Task<Message> {
    let Some(session) = &mut app.video.session else {
        return Task::none();
    };
    let Some(item) = session.playlist.items.get(index).cloned() else {
        return Task::none();
    };
    session.playlist.index = index;
    session.video = None;
    session.playhead.jump(item.start_secs.unwrap_or(0.0));
    session.segments.clear();
    session.auto_skipped.clear();
    session.previews = None;
    session.sheets.clear();
    app.video.hovered = None;
    app.video.menu = None;
    let headers = session.headers.clone();
    app.video.generation += 1;
    let generation = app.video.generation;
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || prepare(&item, &headers, true))
                .await
                .map_err(|e| e.to_string())?
        },
        move |result| Message::Video(Msg::Prepared(generation, result)),
    )
}

fn set_fullscreen(on: bool) -> Task<Message> {
    let mode = if on {
        window::Mode::Fullscreen
    } else {
        window::Mode::Windowed
    };
    window::latest().then(move |id| match id {
        Some(id) => window::set_mode(id, mode),
        None => Task::none(),
    })
}

/// Closes the session after the end of the last item was reported.
fn close(app: &mut App) -> Task<Message> {
    let Some(session) = app.video.session.take() else {
        return Task::none();
    };
    session.emit(PlayerEvent::Exited);
    app.video.generation += 1;
    app.video.seek_preview = None;
    app.video.hovered = None;
    // The player took the place of the page, whose scroll areas start over now.
    let restore = app.restore_scroll();
    app.video.menu = None;
    if app.video.fullscreen {
        app.video.fullscreen = false;
        return Task::batch([restore, set_fullscreen(false)]);
    }
    restore
}

/// Bricht die Wiedergabe ab und meldet das Ende an den Kern.
fn finish(app: &mut App, reason: EndReason) -> Task<Message> {
    if let Some(session) = &app.video.session {
        session.emit(PlayerEvent::Ended {
            index: session.playlist.index,
            reason,
        });
    }
    close(app)
}

fn jump(app: &mut App, index: Option<usize>) -> Task<Message> {
    let Some(index) = index else {
        return Task::none();
    };
    if let Some(session) = &app.video.session {
        session.emit(PlayerEvent::Ended {
            index: session.playlist.index,
            reason: EndReason::Stopped,
        });
    }
    load(app, index)
}

/// Leaves the segment on screen: to its end, or on to the next episode from the credits.
fn skip(app: &mut App) -> Task<Message> {
    let config = app.config.player;
    let Some(session) = &mut app.video.session else {
        return Task::none();
    };
    let Some((_, segment, _)) = session.skippable(&config) else {
        return Task::none();
    };
    match session.skip_target(&segment) {
        // To the frame: a jump to the keyframe before it could land inside the segment.
        SkipTarget::Position(end) => {
            seek(session, end, true);
            Task::none()
        }
        // Whoever reached the credits has watched the episode.
        SkipTarget::NextEpisode => end_item(app),
    }
}

/// Ends the current item as watched and plays the next one, or closes the player.
fn end_item(app: &mut App) -> Task<Message> {
    let Some(session) = &app.video.session else {
        return Task::none();
    };
    session.emit(PlayerEvent::Ended {
        index: session.playlist.index,
        reason: EndReason::Eof,
    });
    match session.playlist.next_index() {
        Some(index) => load(app, index),
        None => close(app),
    }
}

fn seek_to(session: &mut Session, target: f64) {
    seek(session, target, false);
}

fn seek(session: &mut Session, target: f64, accurate: bool) {
    let Some(video) = &mut session.video else {
        return;
    };
    let duration = video.duration().as_secs_f64();
    let upper = if duration > 0.0 { duration } else { f64::MAX };
    let position = Duration::from_secs_f64(target.clamp(0.0, upper));
    if let Err(error) = video.seek(position, accurate) {
        tracing::warn!(%error, "seeking failed");
        return;
    }
    session.playhead.jump(position.as_secs_f64());
    session.emit(PlayerEvent::Seeked);
}

fn cycle_subtitle(session: &mut Session) {
    let Some(video) = &session.video else {
        return;
    };
    let pipeline = video.pipeline();
    let count: i32 = pipeline.property("n-text");
    let current: i32 = pipeline.property("current-text");
    let (next, enabled) = next_subtitle(current, count, session.subtitles_on);
    set_subtitle(session, enabled.then_some(next));
}

/// Shows the subtitle track, or none.
fn set_subtitle(session: &mut Session, track: Option<i32>) {
    let Some(video) = &session.video else {
        return;
    };
    let pipeline = video.pipeline();
    let flags = pipeline.property_value("flags");
    let Some(class) = gst::glib::FlagsClass::with_type(flags.type_()) else {
        return;
    };
    let Some(builder) = class.builder_with_value(flags) else {
        return;
    };
    let builder = if track.is_some() {
        builder.set_by_nick("text")
    } else {
        builder.unset_by_nick("text")
    };
    if let Some(value) = builder.build() {
        pipeline.set_property_from_value("flags", &value);
    }
    if let Some(track) = track {
        pipeline.set_property("current-text", track);
    }
    session.subtitles_on = track.is_some();
}

fn cycle_audio(session: &Session) {
    let Some(video) = &session.video else {
        return;
    };
    let pipeline = video.pipeline();
    let count: i32 = pipeline.property("n-audio");
    if count > 1 {
        let current: i32 = pipeline.property("current-audio");
        pipeline.set_property("current-audio", (current + 1) % count);
    }
}

fn apply(app: &mut App, command: PlayerCommand) -> Task<Message> {
    app.video.show_controls();
    if matches!(command, PlayerCommand::Stop) {
        return finish(app, EndReason::Quit);
    }
    let Some(session) = &mut app.video.session else {
        return Task::none();
    };
    match command {
        PlayerCommand::TogglePause => {
            if let Some(paused) = session.video.as_ref().map(|v| !v.paused()) {
                return apply(app, PlayerCommand::SetPaused(paused));
            }
        }
        PlayerCommand::SetPaused(paused) => {
            if let Some(video) = &mut session.video
                && video.paused() != paused
            {
                video.set_paused(paused);
                session.emit(PlayerEvent::Paused(paused));
            }
        }
        PlayerCommand::SeekRelative(delta) => {
            let position = session.position();
            seek_to(session, position + delta);
        }
        PlayerCommand::SeekAbsolute(position) => seek_to(session, position),
        PlayerCommand::CycleSubtitle => cycle_subtitle(session),
        PlayerCommand::CycleAudio => cycle_audio(session),
        PlayerCommand::Next => {
            let index = session.playlist.next_index();
            return jump(app, index);
        }
        PlayerCommand::Previous => {
            let index = session.playlist.previous_index();
            return jump(app, index);
        }
        PlayerCommand::Stop => {}
    }
    Task::none()
}

fn on_command(app: &mut App, command: Command) -> Task<Message> {
    match command {
        Command::Open(request, events) => {
            app.home.hero.stop();
            let request = *request;
            let headers = request
                .http_headers
                .iter()
                .map(|h: &SecretString| h.expose_secret().to_owned())
                .collect();
            app.video.session = Some(Session {
                events,
                headers,
                playlist: Playlist {
                    items: vec![request.first],
                    index: 0,
                },
                video: None,
                playhead: Playhead::default(),
                subtitles_on: true,
                cues: SharedCues::default(),
                last_position: Instant::now(),
                segments: vec![],
                auto_skipped: vec![],
                previews: None,
                sheets: HashMap::new(),
            });
            app.video.show_controls();
            load(app, 0)
        }
        Command::Append(item) => {
            if let Some(session) = &mut app.video.session {
                session.playlist.items.push(*item);
            }
            Task::none()
        }
        Command::Segments(index, segments) => {
            if let Some(session) = &mut app.video.session
                && session.playlist.index == index
            {
                session.segments = segments;
            }
            Task::none()
        }
        Command::Previews(index, previews) => {
            if let Some(session) = &mut app.video.session
                && session.playlist.index == index
            {
                session.previews = Some(previews);
            }
            Task::none()
        }
        Command::Control(command) => apply(app, command),
    }
}

fn on_prepared(app: &mut App, generation: u64, result: Result<Prepared, String>) -> Task<Message> {
    if generation != app.video.generation {
        if let Ok(stale) = result {
            discard(&stale);
        }
        return Task::none();
    }
    let opened = result.and_then(|prepared| {
        if let Some(session) = &mut app.video.session {
            session.cues = prepared.cues;
        }
        Video::from_gst_pipeline(prepared.pipeline, prepared.sink, None).map_err(|e| e.to_string())
    });
    match opened {
        Ok(mut video) => {
            video.set_volume(app.video.volume);
            let Some(session) = &mut app.video.session else {
                return Task::none();
            };
            session.emit(PlayerEvent::Started {
                index: session.playlist.index,
            });
            session.report_position(&video);
            session.last_position = Instant::now();
            session.video = Some(video);
            if !session.subtitles_on {
                set_subtitle(session, None);
            }
            Task::none()
        }
        Err(error) => {
            app.toast(format!("Playback failed: {error}"), false);
            finish(app, EndReason::Error(error))
        }
    }
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::Command(command) => return on_command(app, command),
        Msg::Prepared(generation, result) => return on_prepared(app, generation, result),
        Msg::EndOfStream => return end_item(app),
        Msg::Skip => return skip(app),
        Msg::Tick => {
            if let Some(session) = &mut app.video.session
                && session.last_position.elapsed() >= POSITION_INTERVAL
                && let Some(video) = &session.video
            {
                session.report_position(video);
                session.last_position = Instant::now();
            }
            let config = app.config.player;
            if app.video.seek_preview.is_none()
                && let Some(session) = &mut app.video.session
                && let Some((index, _, SkipMode::Auto)) = session.skippable(&config)
                && !session.auto_skipped.contains(&index)
            {
                session.auto_skipped.push(index);
                return skip(app);
            }
        }
        Msg::Activity => app.video.show_controls(),
        Msg::NewFrame => {}
        Msg::Control(command) => return apply(app, command),
        Msg::Key(key) if app.video.is_active() => {
            return match key {
                Key::Pause => apply(app, PlayerCommand::TogglePause),
                Key::Back => apply(app, PlayerCommand::SeekRelative(-SEEK_STEP)),
                Key::Forward => apply(app, PlayerCommand::SeekRelative(SEEK_STEP)),
                Key::Fullscreen => update(app, Msg::ToggleFullscreen),
                Key::Mute => update(app, Msg::ToggleMute),
                Key::Skip => skip(app),
            };
        }
        Msg::Key(_) => {}
        Msg::Stop => return apply(app, PlayerCommand::Stop),
        Msg::Escape => {
            if app.video.menu.take().is_none() {
                return apply(app, PlayerCommand::Stop);
            }
        }
        Msg::ToggleMenu(kind) => {
            app.video.show_controls();
            app.video.menu = (app.video.menu != Some(kind)).then_some(kind);
        }
        Msg::CloseMenu => {
            app.video.show_controls();
            app.video.menu = None;
        }
        Msg::PickSubtitle(track) => {
            app.video.show_controls();
            app.video.menu = None;
            if let Some(session) = &mut app.video.session {
                set_subtitle(session, track);
            }
        }
        Msg::PickAudio(track) => {
            app.video.show_controls();
            app.video.menu = None;
            if let Some(video) = app.video.session.as_ref().and_then(|s| s.video.as_ref()) {
                video.pipeline().set_property("current-audio", track);
            }
        }
        Msg::ToggleFullscreen => {
            app.video.fullscreen = !app.video.fullscreen;
            return set_fullscreen(app.video.fullscreen);
        }
        Msg::SeekPreview(position) => {
            app.video.show_controls();
            app.video.seek_preview = Some(position);
            return fetch_sheet(app, position);
        }
        Msg::SeekHover(position) => {
            app.video.show_controls();
            app.video.hovered = position;
            if let Some(position) = position {
                return fetch_sheet(app, position);
            }
        }
        Msg::Sheet(generation, sheet, result) => {
            if generation != app.video.generation {
                return Task::none();
            }
            match result {
                Ok(bytes) => {
                    if let Some(session) = &mut app.video.session {
                        let handle = Handle::from_bytes(bytes);
                        session.sheets.insert(sheet, Some(handle));
                    }
                }
                Err(error) => tracing::debug!(%error, "a sheet of previews is missing"),
            }
        }
        Msg::SeekCommit => {
            if let Some(position) = app.video.seek_preview.take() {
                return apply(app, PlayerCommand::SeekAbsolute(position));
            }
        }
        Msg::Volume(volume) => set_volume(app, volume),
        Msg::ToggleMute => {
            let state = &mut app.video;
            if state.volume > 0.0 {
                state.unmuted_volume = state.volume;
                set_volume(app, 0.0);
            } else {
                let restored = app.video.unmuted_volume.max(0.05);
                set_volume(app, restored);
            }
        }
    }
    Task::none()
}

/// Gets the sheet with the preview for `position`, once per sheet and item.
fn fetch_sheet(app: &mut App, position: f64) -> Task<Message> {
    let generation = app.video.generation;
    let Some(session) = &mut app.video.session else {
        return Task::none();
    };
    let Some(previews) = &session.previews else {
        return Task::none();
    };
    let Some(sheet) = previews.tile_at(position).map(|tile| tile.sheet) else {
        return Task::none();
    };
    if session.sheets.contains_key(&sheet) {
        return Task::none();
    }
    session.sheets.insert(sheet, None);
    let (core, previews) = (app.core.clone(), previews.clone());
    ui::perform(
        async move { core.preview_sheet(&previews, sheet).await },
        move |result| Message::Video(Msg::Sheet(generation, sheet, result)),
    )
}

fn set_volume(app: &mut App, volume: f64) {
    app.video.show_controls();
    app.video.volume = volume;
    if let Some(video) = app.video.session.as_mut().and_then(|s| s.video.as_mut()) {
        video.set_volume(volume);
    }
}

/// Icon-Button über dem Video. Ohne Nachricht ist er abgeschwächt.
fn control<'a>(icon: Icon, size: f32, message: Option<Msg>, label: &'a str) -> Element<'a, Msg> {
    ui::icon_button(
        icon,
        size,
        theme::ON_VIDEO,
        message,
        label,
        theme::icon_button,
    )
}

/// Wie `control`, aber farbig hervorgehoben, solange die Funktion an ist.
fn toggle<'a>(icon: Icon, on: bool, message: Msg, label: &'a str) -> Element<'a, Msg> {
    let color = if on { theme::WATCH } else { theme::ON_VIDEO };
    ui::icon_button(icon, 22.0, color, Some(message), label, theme::icon_button)
}

fn top_bar<'a>(title: &'a str) -> Element<'a, Msg> {
    let (series, episode) = ui::split_title(title);
    let mut heading = column![
        text(ui::ellipsize(series, 90))
            .size(theme::T_TITLE)
            .font(theme::DISPLAY)
            .color(theme::ON_VIDEO)
    ]
    .spacing(2);
    if let Some(episode) = episode {
        heading = heading.push(
            text(ui::ellipsize(&episode, 110))
                .size(theme::T_SMALL)
                .color(theme::ON_VIDEO_MUTED),
        );
    }
    container(
        row![
            control(Icon::ArrowBack, 24.0, Some(Msg::Stop), "Back (Esc)"),
            heading
        ]
        .spacing(14)
        .align_y(Center),
    )
    .padding(iced::padding::top(18).left(20).right(28).bottom(56))
    .width(Fill)
    .style(theme::scrim_top)
    .into()
}

/// Rückspulen, Wiedergabe und Vorspulen in der Bildmitte, wie bei Streaming-Diensten.
fn center_controls<'a>(video: &'a Video) -> Element<'a, Msg> {
    let command = Msg::Control;
    let play = if video.paused() {
        (Icon::Play, "Play (Space)")
    } else {
        (Icon::Pause, "Pause (Space)")
    };
    center(
        row![
            control(
                Icon::Replay10,
                34.0,
                Some(command(PlayerCommand::SeekRelative(-SEEK_STEP))),
                "Back 10 s (Left)",
            ),
            ui::icon_button(
                play.0,
                40.0,
                theme::ON_VIDEO,
                Some(command(PlayerCommand::TogglePause)),
                play.1,
                theme::play_button,
            ),
            control(
                Icon::Forward10,
                34.0,
                Some(command(PlayerCommand::SeekRelative(SEEK_STEP))),
                "Forward 10 s (Right)",
            ),
        ]
        .spacing(36)
        .align_y(Center),
    )
    .into()
}

fn volume_icon(volume: f64) -> Icon {
    match volume {
        v if v <= 0.0 => Icon::VolumeOff,
        v if v < 0.5 => Icon::VolumeLow,
        _ => Icon::Volume,
    }
}

fn bottom_bar<'a>(state: &'a State, session: &'a Session, video: &'a Video) -> Element<'a, Msg> {
    let duration = video.duration().as_secs_f64().max(1.0);
    let position = state
        .seek_preview
        .unwrap_or_else(|| session.position())
        .min(duration);
    let command = Msg::Control;
    let playlist = &session.playlist;
    let previous = playlist
        .previous_index()
        .map(|_| command(PlayerCommand::Previous));
    let next = playlist.next_index().map(|_| command(PlayerCommand::Next));
    let play = if video.paused() {
        (Icon::Play, "Play (Space)")
    } else {
        (Icon::Pause, "Pause (Space)")
    };
    let time = |seconds: f64| {
        text(ui::format_time(seconds))
            .size(theme::T_SMALL)
            .width(TIME_WIDTH)
    };
    let track = responsive(move |size| {
        mouse_area(
            slider(0.0..=duration, position, Msg::SeekPreview)
                .on_release(Msg::SeekCommit)
                .height(18)
                .style(theme::seek_slider),
        )
        .on_move(move |at| {
            let share = f64::from(at.x / size.width.max(1.0)).clamp(0.0, 1.0);
            Msg::SeekHover(Some(share * duration))
        })
        .on_exit(Msg::SeekHover(None))
        .into()
    })
    .height(18);
    let seek = row![
        time(position).color(theme::ON_VIDEO).align_x(Right),
        track,
        time(duration).color(theme::ON_VIDEO_MUTED),
    ]
    .spacing(TIME_GAP)
    .align_y(Center);
    // Wiedergabe zwischen den Episoden-Sprüngen, wie bei Streaming-Diensten.
    let left = row![
        control(Icon::SkipPrevious, 22.0, previous, "Previous episode"),
        control(
            play.0,
            26.0,
            Some(command(PlayerCommand::TogglePause)),
            play.1
        ),
        control(Icon::SkipNext, 22.0, next, "Next episode"),
        row![
            control(
                volume_icon(state.volume),
                22.0,
                Some(Msg::ToggleMute),
                "Mute (M)"
            ),
            container(
                slider(0.0..=1.0, state.volume, Msg::Volume)
                    .step(0.01)
                    .height(18)
                    .style(theme::volume_slider)
            )
            .width(96),
        ]
        .spacing(2)
        .align_y(Center),
    ]
    .spacing(6)
    .align_y(Center);
    let fullscreen = if state.fullscreen {
        (Icon::FullscreenExit, "Exit full screen (F)")
    } else {
        (Icon::Fullscreen, "Full screen (F)")
    };
    let right = row![
        toggle(
            Icon::Subtitles,
            session.subtitles_on,
            Msg::ToggleMenu(TrackKind::Subtitles),
            "Subtitles (Ctrl+J)"
        ),
        control(
            Icon::Audio,
            22.0,
            Some(Msg::ToggleMenu(TrackKind::Audio)),
            "Audio track (Ctrl+K)"
        ),
        control(
            fullscreen.0,
            22.0,
            Some(Msg::ToggleFullscreen),
            fullscreen.1
        ),
    ]
    .spacing(6)
    .align_y(Center);
    container(column![seek, row![left, ui::spacer(), right].align_y(Center)].spacing(10))
        .padding(
            iced::padding::top(64)
                .left(BAR_PADDING)
                .right(BAR_PADDING)
                .bottom(18),
        )
        .width(Fill)
        .style(theme::scrim_bottom)
        .into()
}

fn menu_entry<'a>(label: String, active: bool, message: Msg) -> Element<'a, Msg> {
    let mark: Element<'a, Msg> = if active {
        ui::icon(Icon::Check, 16.0, theme::TEXT)
    } else {
        Space::new().width(16).into()
    };
    button(
        row![mark, text(label).size(theme::T_BODY)]
            .spacing(theme::S2)
            .align_y(Center),
    )
    .width(Fill)
    .padding([theme::S2, theme::S3])
    .style(theme::row_button)
    .on_press(message)
    .into()
}

/// The open list of tracks, above the buttons in the bottom right corner.
fn track_menu<'a>(session: &Session, video: &Video, kind: TrackKind) -> Element<'a, Msg> {
    let names = track_names(session, video, kind);
    let pipeline = video.pipeline();
    let mut list = column![].spacing(2);
    let heading = match kind {
        TrackKind::Subtitles => {
            let current: i32 = pipeline.property("current-text");
            let shown = (session.subtitles_on && !names.is_empty()).then_some(current);
            list = list.push(menu_entry(
                "None".to_owned(),
                shown.is_none(),
                Msg::PickSubtitle(None),
            ));
            for (index, name) in (0..).zip(names) {
                let message = Msg::PickSubtitle(Some(index));
                list = list.push(menu_entry(name, shown == Some(index), message));
            }
            "Subtitles"
        }
        TrackKind::Audio => {
            let current: i32 = pipeline.property("current-audio");
            if names.is_empty() {
                list = list.push(ui::muted("No audio tracks"));
            }
            for (index, name) in (0..).zip(names) {
                let message = Msg::PickAudio(index);
                list = list.push(menu_entry(name, current == index, message));
            }
            "Audio"
        }
    };
    let panel = container(
        column![
            container(text(heading).size(theme::T_SMALL).color(theme::TEXT_2))
                .padding([theme::S1, theme::S3]),
            container(scrollable(list).style(theme::scroll)).max_height(MENU_MAX_HEIGHT),
        ]
        .spacing(theme::S1),
    )
    .width(MENU_WIDTH)
    .padding(theme::S2)
    .style(theme::surface);
    container(opaque(panel))
        .align_right(Fill)
        .align_bottom(Fill)
        .padding(iced::padding::right(24).bottom(MENU_BOTTOM))
        .into()
}

/// How the settings want plain text subtitles.
#[derive(Clone, Copy)]
struct Look {
    size: SubtitleSize,
    style: SubtitleStyle,
}

impl Look {
    /// Height of a line as a share of the window.
    fn share(self) -> f32 {
        match self.size {
            SubtitleSize::Small => 0.034,
            SubtitleSize::Medium => 0.042,
            SubtitleSize::Large => 0.054,
        }
    }
}

/// The text lines due now, each at the top, middle or bottom of the window.
fn subtitle_layer<'a>(
    session: &Session,
    video: &Video,
    controls: bool,
    config: &PlayerConfig,
) -> Element<'a, Msg> {
    let track: i32 = video.pipeline().property("current-text");
    let due = lock(&session.cues)
        .due(track, video.position())
        .into_iter()
        .map(|cue| (cue.place, cue.runs.clone()))
        .collect();
    let (width, height) = video.size();
    let look = Look {
        size: config.subtitle_size,
        style: config.subtitle_style,
    };
    subtitle_overlay(due, width as f32 / height.max(1) as f32, controls, look)
}

/// `aspect` is the picture's width by its height; lines stay within the picture.
fn subtitle_overlay<'a>(
    due: Vec<(Place, Vec<Run>)>,
    aspect: f32,
    controls: bool,
    look: Look,
) -> Element<'a, Msg> {
    responsive(move |size| {
        let text_size = (size.height * look.share()).clamp(SUBTITLE_SIZE.0, SUBTITLE_SIZE.1);
        let picture = size.width.min(size.height * aspect);
        let side = (size.width - picture) / 2.0 + picture * SUBTITLE_SIDE;
        let sides = iced::padding::left(side).right(side);
        let block = |place: Place| {
            let lines = due
                .iter()
                .filter(|(p, _)| *p == place)
                .map(|(_, runs)| match look.style {
                    SubtitleStyle::Shadow => shaded(runs, text_size),
                    SubtitleStyle::Box => boxed(runs, text_size),
                });
            container(column(lines).spacing(theme::S1).width(Fill)).width(Fill)
        };
        let (top, bottom) = if controls {
            (SUBTITLE_UNDER_TITLE, SKIP_BOTTOM)
        } else {
            (SUBTITLE_EDGE, SUBTITLE_EDGE)
        };
        stack![
            block(Place::Top).padding(sides.top(top)),
            block(Place::Middle).padding(sides).center_y(Fill),
            block(Place::Bottom)
                .align_bottom(Fill)
                .padding(sides.bottom(bottom)),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    })
    .into()
}

/// The words of one subtitle, italic ones slanted.
fn words<'a>(runs: &[Run], size: f32) -> iced::widget::text::Rich<'a, (), Msg> {
    let spans: Vec<iced::widget::text::Span<'a, (), iced::Font>> = runs
        .iter()
        .map(|run| {
            span(run.text.clone()).font(if run.italic {
                theme::ITALIC
            } else {
                theme::SEMIBOLD
            })
        })
        .collect();
    rich_text(spans).size(size).align_x(Center)
}

/// One subtitle in white over dark copies of itself.
fn shaded<'a>(runs: &[Run], size: f32) -> Element<'a, Msg> {
    const REACH: f32 = 2.0;
    // Every copy gets the same room, so all of them break into lines alike.
    let copy = |(x, y): (f32, f32), color| {
        container(words(runs, size).color(color).width(Fill)).padding(
            iced::padding::left(REACH + x)
                .right(REACH - x)
                .top(REACH + y)
                .bottom(REACH - y),
        )
    };
    SUBTITLE_SHADOW
        .iter()
        .fold(stack![], |layers, &at| {
            layers.push(copy(at, theme::ON_VIDEO_SHADOW))
        })
        .push(copy((0.0, 0.0), theme::ON_VIDEO))
        .width(Fill)
        .into()
}

/// One subtitle in white on a dark box.
fn boxed<'a>(runs: &[Run], size: f32) -> Element<'a, Msg> {
    let plate = container(words(runs, size).color(theme::ON_VIDEO))
        .padding([theme::S1, theme::S3])
        .style(theme::subtitle_box);
    container(plate).center_x(Fill).into()
}

fn loading<'a>() -> Element<'a, Msg> {
    center(
        column![
            ui::icon(
                Icon::Play,
                34.0,
                Color {
                    a: 0.35,
                    ..theme::ON_VIDEO
                }
            ),
            text("Loading")
                .size(theme::T_SMALL)
                .color(theme::ON_VIDEO_MUTED),
        ]
        .spacing(12)
        .align_x(Center),
    )
    .into()
}

/// The button that skips the segment on screen. It shows for as long as the segment plays,
/// also while the other controls are hidden, and keeps its place above them.
fn skip_button<'a>(session: &Session, config: &PlayerConfig) -> Option<Element<'a, Msg>> {
    let (_, segment, _) = session.skippable(config)?;
    let label = match (session.skip_target(&segment), segment.kind) {
        (SkipTarget::NextEpisode, _) => "Next episode",
        (_, SegmentKind::Intro) => "Skip intro",
        (_, SegmentKind::Recap) => "Skip recap",
        (_, SegmentKind::Outro) => "Skip credits",
    };
    let skip = button(
        row![
            text(label).size(theme::T_BODY).font(theme::SEMIBOLD),
            ui::icon(Icon::SkipNext, 18.0, theme::ON_VIDEO),
        ]
        .spacing(theme::S2)
        .align_y(Center),
    )
    .padding([theme::S3, theme::S4])
    .style(theme::skip_button)
    .on_press(Msg::Skip);
    Some(
        iced::widget::bottom_right(skip)
            .padding(iced::padding::bottom(SKIP_BOTTOM).right(theme::S5))
            .into(),
    )
}

/// Left edge of a preview that sits over `share` of the seek bar, in a window of this width.
fn preview_left(share: f32, window: f32) -> f32 {
    let start = BAR_PADDING + TIME_WIDTH + TIME_GAP;
    let track = (window - 2.0 * start).max(0.0);
    let last = (window - BAR_PADDING - PREVIEW_WIDTH).max(BAR_PADDING);
    (start + share * track - PREVIEW_WIDTH / 2.0).clamp(BAR_PADDING, last)
}

/// The picture and time of the place on the seek bar that the pointer or a drag is at.
fn preview<'a>(state: &State, session: &Session) -> Option<Element<'a, Msg>> {
    let position = state.seek_preview.or(state.hovered)?;
    let duration = session.video.as_ref()?.duration().as_secs_f64().max(1.0);
    let previews = session.previews.as_ref()?;
    let tile = previews.tile_at(position)?;
    let height = PREVIEW_WIDTH * previews.height as f32 / previews.width.max(1) as f32;
    let sheet = session.sheets.get(&tile.sheet).cloned().flatten();
    let region = Rectangle {
        x: tile.x,
        y: tile.y,
        width: previews.width,
        height: previews.height,
    };
    let share = (position / duration) as f32;
    Some(
        responsive(move |size| {
            let picture: Element<'_, Msg> = match &sheet {
                // The upper layer of a clipping stack cuts the sheet off at the edge of the
                // picture. The software renderer ignores the crop's own bounds.
                Some(sheet) => stack![
                    Space::new().width(PREVIEW_WIDTH).height(height),
                    image(sheet.clone())
                        .crop(region)
                        .width(PREVIEW_WIDTH)
                        .height(height)
                ]
                .clip(true)
                .into(),
                None => Space::new().width(PREVIEW_WIDTH).height(height).into(),
            };
            let time = text(ui::format_time(position))
                .size(theme::T_SMALL)
                .font(theme::SEMIBOLD)
                .color(theme::ON_VIDEO);
            let card = column![container(picture).style(theme::preview), time]
                .spacing(theme::S2)
                .align_x(Center);
            iced::widget::bottom(row![
                Space::new().width(preview_left(share, size.width)),
                card
            ])
            .padding(iced::padding::bottom(PREVIEW_BOTTOM))
            .into()
        })
        .into(),
    )
}

pub fn view(app: &App) -> Element<'_, Message> {
    let state = &app.video;
    let Some(session) = &state.session else {
        return Space::new().into();
    };
    let picture: Element<'_, Msg> = match &session.video {
        Some(video) => VideoPlayer::new(video)
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Contain)
            .on_end_of_stream(Msg::EndOfStream)
            .on_new_frame(Msg::NewFrame)
            .into(),
        None => loading(),
    };
    let visible = state.controls_visible();
    let surface = mouse_area(
        container(picture)
            .width(Fill)
            .height(Fill)
            .style(theme::video),
    )
    .on_move(|_| Msg::Activity)
    // With a menu open, a click beside it only closes it.
    .on_press(if state.menu.is_some() {
        Msg::CloseMenu
    } else {
        Msg::Control(PlayerCommand::TogglePause)
    })
    .on_double_click(Msg::ToggleFullscreen)
    .interaction(if visible {
        Interaction::Idle
    } else {
        Interaction::Hidden
    });
    let mut layers = stack![surface].width(Fill).height(Fill);
    if let Some(video) = &session.video
        && session.subtitles_on
    {
        layers = layers.push(subtitle_layer(session, video, visible, &app.config.player));
    }
    if visible {
        let (middle, bottom): (Element<'_, Msg>, Element<'_, Msg>) = match &session.video {
            Some(video) => (center_controls(video), bottom_bar(state, session, video)),
            None => (Space::new().height(Fill).into(), Space::new().into()),
        };
        layers = layers.push(column![
            top_bar(session.title()),
            container(middle).height(Fill),
            bottom
        ]);
        if let (Some(kind), Some(video)) = (state.menu, &session.video) {
            layers = layers.push(track_menu(session, video, kind));
        }
    }
    // The preview takes the place of the skip button while it shows.
    let over_bar = visible.then(|| preview(state, session)).flatten();
    // An open track menu sits where the skip button would be.
    let over_bar = over_bar.or_else(|| {
        skip_button(session, &app.config.player).filter(|_| state.menu.is_none() || !visible)
    });
    layers = layers.push(over_bar);
    Element::from(layers).map(Message::Video)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str) -> PlayItem {
        PlayItem {
            url: SecretString::from("http://server/video"),
            title: title.to_owned(),
            start_secs: None,
            subtitles: vec![],
            embedded: Vec::new(),
        }
    }

    #[test]
    fn playlist_only_moves_within_its_items() {
        let mut list = Playlist {
            items: vec![item("a")],
            index: 0,
        };
        assert_eq!(list.next_index(), None);
        assert_eq!(list.previous_index(), None);
        list.items.push(item("b"));
        assert_eq!(list.next_index(), Some(1));
        list.index = 1;
        assert_eq!(list.next_index(), None);
        assert_eq!(list.previous_index(), Some(0));
    }

    #[test]
    fn a_jump_counts_from_where_the_last_one_leads() {
        let playhead = Playhead::default();
        assert_eq!(playhead.read(Some(100.0)), 100.0);
        // The player is silent while it loads.
        playhead.jump(playhead.read(None) + 10.0);
        playhead.jump(playhead.read(None) + 10.0);
        assert_eq!(playhead.read(None), 120.0);
        assert_eq!(playhead.read(Some(120.5)), 120.5);
    }

    #[test]
    fn a_preview_follows_the_pointer_but_stays_in_the_window() {
        assert_eq!(preview_left(0.0, 1360.0), BAR_PADDING);
        assert_eq!(
            preview_left(0.5, 1360.0),
            1360.0 / 2.0 - PREVIEW_WIDTH / 2.0
        );
        assert_eq!(
            preview_left(1.0, 1360.0),
            1360.0 - BAR_PADDING - PREVIEW_WIDTH
        );
        assert_eq!(preview_left(1.0, 100.0), BAR_PADDING, "a tiny window");
    }

    #[test]
    fn subtitles_cycle_through_tracks_then_off_then_first() {
        assert_eq!(next_subtitle(0, 2, true), (1, true));
        assert_eq!(next_subtitle(1, 2, true), (1, false));
        assert_eq!(next_subtitle(1, 2, false), (0, true));
        assert_eq!(next_subtitle(-1, 0, true), (-1, false));
    }

    #[test]
    fn tracks_are_named_by_language_then_title_then_position() {
        let label = |language: Option<&str>, title: Option<&str>| track_label(1, language, title);
        assert_eq!(label(Some("de"), None), "German");
        assert_eq!(label(Some("jpn"), None), "Japanese");
        assert_eq!(label(Some("GER"), Some("Signs")), "German · Signs");
        assert_eq!(label(Some("en"), Some("English")), "English");
        assert_eq!(label(Some("nl"), None), "NL");
        assert_eq!(label(None, Some("Commentary")), "Commentary");
        assert_eq!(label(Some("und"), None), "Track 2");
        assert_eq!(label(None, Some("  ")), "Track 2");
    }

    #[test]
    fn auth_headers_keep_colons_in_their_value() {
        assert_eq!(
            split_header("Authorization: MediaBrowser Token=\"a:b\""),
            Some(("Authorization", "MediaBrowser Token=\"a:b\""))
        );
        assert_eq!(split_header("broken"), None);
    }

    #[tokio::test]
    async fn the_backend_hands_commands_to_the_interface() {
        let (commands, mut receiver) = mpsc::unbounded_channel();
        let player = EmbeddedPlayer { commands };
        let request = OpenRequest {
            http_headers: vec![],
            first: item("a"),
        };

        let (session, _events) = player.open(request).await.unwrap();
        session.command(PlayerCommand::TogglePause).await.unwrap();
        session.append(item("b")).await.unwrap();

        assert!(matches!(receiver.recv().await, Some(Command::Open(..))));
        assert!(matches!(
            receiver.recv().await,
            Some(Command::Control(PlayerCommand::TogglePause))
        ));
        assert!(matches!(receiver.recv().await, Some(Command::Append(..))));
    }
}
