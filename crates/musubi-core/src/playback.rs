//! Runs a playback: the queue, reports to Jellyfin, and the sync once an episode is watched.
//!
//! A downloaded file plays from disk, also while online. Its progress is not reported live;
//! where the user stopped is stored and sent to Jellyfin when the server answers.

use std::sync::Arc;
use std::time::Duration;

use musubi_domain::{Download, ItemKind, LibraryItem, Previews};
use musubi_jellyfin::{PlaybackTarget, ProgressReport};
use musubi_player::{
    EmbeddedSubtitle, EndReason, OpenRequest, PlayItem, PlayerCommand, PlayerEvent, SessionHandle,
    SubtitleTrack,
};
use secrecy::SecretString;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::inner::{ActivePlayback, JellyfinSession};
use crate::skip_times::SkipQuery;
use crate::{Core, CoreError, CoreEvent, PlaybackState, Result};

const REPORT_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
struct QueueEntry {
    id: String,
    season: u32,
    number: u32,
    title: String,
    /// The episode alone, such as `S1:E3 · Name`; missing for a movie.
    episode: Option<String>,
    runtime_secs: Option<u64>,
    resume_secs: Option<f64>,
    /// The downloaded file, if there is one; it plays instead of the stream.
    local: Option<Download>,
}

/// Where an entry of the queue plays from.
#[derive(Debug, Clone)]
enum Source {
    Stream(PlaybackTarget),
    Local,
}

struct CurrentFile {
    index: usize,
    source: Source,
    position: f64,
    duration: Option<f64>,
    paused: bool,
    last_report: Instant,
    synced: bool,
}

struct Run {
    core: Core,
    jellyfin: JellyfinSession,
    session: SessionHandle,
    item: LibraryItem,
    queue: Vec<QueueEntry>,
    /// Sources already handed to the player; the index matches the queue.
    targets: Vec<Source>,
    current: Option<CurrentFile>,
    threshold: f64,
    max_bitrate: Option<u64>,
    generation: u64,
}

/// A `file://` URI for GStreamer, with the path properly escaped.
fn file_uri(path: &std::path::Path) -> Result<SecretString> {
    url::Url::from_file_path(path)
        .map(|u| SecretString::from(u.to_string()))
        .map_err(|()| CoreError::Invalid(format!("not a full path: {}", path.display())))
}

fn play_item(entry: &QueueEntry, source: &Source) -> Result<PlayItem> {
    let embedded = match source {
        Source::Stream(target) => target
            .embedded_text
            .iter()
            .filter_map(|s| {
                Some(EmbeddedSubtitle {
                    track: i32::try_from(s.track).ok()?,
                    url: s.url.clone(),
                })
            })
            .collect(),
        Source::Local => Vec::new(),
    };
    let (url, subtitles) = match (source, &entry.local) {
        (Source::Stream(target), _) => (
            target.url.clone(),
            target
                .subtitles
                .iter()
                .map(|s| SubtitleTrack {
                    url: s.url.clone(),
                    title: s.title.clone(),
                    language: s.language.clone(),
                })
                .collect(),
        ),
        (Source::Local, Some(download)) => (
            file_uri(&download.path)?,
            download
                .subtitles
                .iter()
                .filter_map(|s| {
                    Some(SubtitleTrack {
                        url: file_uri(&s.path).ok()?,
                        title: s.title.clone(),
                        language: s.language.clone(),
                    })
                })
                .collect(),
        ),
        (Source::Local, None) => {
            return Err(CoreError::Invalid(format!(
                "{} is not downloaded",
                entry.title
            )));
        }
    };
    Ok(PlayItem {
        url,
        title: entry.title.clone(),
        start_secs: entry.resume_secs,
        subtitles,
        embedded,
    })
}

/// Picks the downloaded file if there is one, else asks Jellyfin for a stream.
async fn source_for(
    jellyfin: &JellyfinSession,
    entry: &QueueEntry,
    max_bitrate: Option<u64>,
) -> Result<Source> {
    if entry.local.is_some() {
        return Ok(Source::Local);
    }
    Ok(Source::Stream(
        jellyfin
            .client
            .playback_target(&jellyfin.user_id, &entry.id, max_bitrate)
            .await?,
    ))
}

impl Run {
    fn report<'a>(current: &'a CurrentFile, target: &'a PlaybackTarget) -> ProgressReport<'a> {
        ProgressReport {
            target,
            position_secs: current.position,
            paused: current.paused,
        }
    }

    /// Stores where the user is in a downloaded file, for Jellyfin to hear later.
    async fn record_local(&self, current: &CurrentFile) {
        let id = &self.queue[current.index].id;
        if let Err(error) = self
            .core
            .record_watch_state(id, current.position as u64, current.synced)
            .await
        {
            tracing::warn!(%error, "could not store where playback stopped");
        }
    }

    async fn report_progress(&mut self) {
        if let Some(current) = &mut self.current {
            current.last_report = Instant::now();
        }
        let Some(current) = &self.current else {
            return;
        };
        match &current.source {
            Source::Stream(target) => {
                if let Err(error) = self
                    .jellyfin
                    .client
                    .report_progress(Self::report(current, target))
                    .await
                {
                    tracing::warn!(%error, "progress report failed");
                }
            }
            Source::Local => self.record_local(current).await,
        }
    }

    async fn finish_current(&mut self) {
        let Some(current) = self.current.take() else {
            return;
        };
        match &current.source {
            Source::Stream(target) => {
                if let Err(error) = self
                    .jellyfin
                    .client
                    .report_stopped(Self::report(&current, target))
                    .await
                {
                    tracing::warn!(%error, "stop report failed");
                }
            }
            Source::Local => self.record_local(&current).await,
        }
    }

    /// Queues the next episode as soon as the current one plays.
    async fn append_next(&mut self, index: usize) -> Result<()> {
        let next = index + 1;
        if next != self.targets.len() {
            return Ok(());
        }
        let Some(entry) = self.queue.get(next).cloned() else {
            return Ok(());
        };
        let source = source_for(&self.jellyfin, &entry, self.max_bitrate).await?;
        self.session.append(play_item(&entry, &source)?).await?;
        self.targets.push(source);
        Ok(())
    }

    async fn on_started(&mut self, index: usize) {
        self.finish_current().await;
        let Some(source) = self.targets.get(index).cloned() else {
            return;
        };
        let position = self.queue[index].resume_secs.unwrap_or(0.0);
        let current = CurrentFile {
            index,
            source,
            position,
            duration: None,
            paused: false,
            last_report: Instant::now(),
            synced: false,
        };
        if let Source::Stream(target) = &current.source
            && let Err(error) = self
                .jellyfin
                .client
                .report_started(Self::report(&current, target))
                .await
        {
            tracing::warn!(%error, "start report failed");
        }
        self.current = Some(current);
        self.look_up_segments(index);
        self.look_up_previews(index);
        if let Err(error) = self.append_next(index).await {
            tracing::warn!(%error, "could not queue the next episode");
        }
    }

    /// Fetches the skippable parts of an episode in the background, so neither the start nor
    /// the next progress report waits for it.
    fn look_up_segments(&self, index: usize) {
        let player = self.core.inner.config().player;
        if !player.skips_anything() {
            return;
        }
        let client = self.jellyfin.client.clone();
        let session = self.session.clone();
        let entry = &self.queue[index];
        let id = entry.id.clone();
        let online = player
            .skip_times_online
            .then(|| SkipQuery::new(&self.item, entry.season, entry.number, entry.runtime_secs))
            .flatten();
        let inner = Arc::clone(&self.core.inner);
        tokio::spawn(async move {
            let mut segments = client.segments(&id).await.unwrap_or_else(|error| {
                tracing::warn!(%error, "could not fetch the skippable parts from Jellyfin");
                vec![]
            });
            if segments.is_empty()
                && let Some(query) = online
            {
                segments = inner.skip_times(query).await.unwrap_or_else(|error| {
                    tracing::warn!(%error, "could not fetch the skippable parts from TheIntroDB");
                    vec![]
                });
            }
            if segments.is_empty() {
                return;
            }
            if let Err(error) = session.set_segments(index, segments).await {
                tracing::debug!(%error, "playback ended before its skippable parts arrived");
            }
        });
    }

    /// Tells the player in the background whether there are pictures for the seek bar. The
    /// pictures themselves are fetched when the seek bar needs them.
    fn look_up_previews(&self, index: usize) {
        let JellyfinSession {
            client, user_id, ..
        } = self.jellyfin.clone();
        let session = self.session.clone();
        let id = self.queue[index].id.clone();
        tokio::spawn(async move {
            match client.previews(&user_id, &id).await {
                Ok(Some(previews)) => {
                    if let Err(error) = session.set_previews(index, previews).await {
                        tracing::debug!(%error, "playback ended before its previews arrived");
                    }
                }
                Ok(None) => {}
                Err(error) => tracing::debug!(%error, "no previews for the seek bar"),
            }
        });
    }

    fn publish(&self) {
        let Some(current) = &self.current else { return };
        let entry = &self.queue[current.index];
        self.core.inner.emit(CoreEvent::Playback(PlaybackState {
            item_id: entry.id.clone(),
            library_id: self.item.id.clone(),
            name: self.item.name.clone(),
            episode: entry.episode.clone(),
            position: current.position,
            duration: current.duration,
            paused: current.paused,
            has_next: current.index + 1 < self.queue.len(),
            has_previous: current.index > 0,
        }));
    }

    async fn mark_watched(&mut self) {
        let Some(current) = &mut self.current else {
            return;
        };
        if current.synced {
            return;
        }
        current.synced = true;
        let entry = self.queue[current.index].clone();
        let result = self
            .core
            .on_episode_watched(&self.item, entry.season, entry.number)
            .await;
        if let Err(error) = result {
            tracing::warn!(%error, "sync after playback failed");
            self.core.inner.emit(CoreEvent::Notice {
                ok: false,
                message: format!("Sync failed: {error}"),
            });
        }
    }

    async fn on_position(&mut self, position: f64, duration: Option<f64>, paused: bool) {
        let Some(current) = &mut self.current else {
            return;
        };
        current.position = position;
        current.duration = duration.or(current.duration);
        current.paused = paused;
        let reached = current
            .duration
            .is_some_and(|d| d > 0.0 && position / d >= self.threshold);
        let report_due = current.last_report.elapsed() >= REPORT_INTERVAL;
        self.publish();
        if report_due {
            self.report_progress().await;
        }
        if reached {
            self.mark_watched().await;
        }
    }

    async fn run(mut self, mut events: mpsc::Receiver<PlayerEvent>) {
        while let Some(event) = events.recv().await {
            match event {
                PlayerEvent::Started { index } => self.on_started(index).await,
                PlayerEvent::Position {
                    position,
                    duration,
                    paused,
                } => {
                    self.on_position(position, duration, paused).await;
                }
                PlayerEvent::Paused(paused) => {
                    if let Some(current) = &mut self.current {
                        current.paused = paused;
                    }
                    self.publish();
                    self.report_progress().await;
                }
                PlayerEvent::Seeked => self.report_progress().await,
                PlayerEvent::Ended { index, reason } => {
                    let is_current = self.current.as_ref().is_some_and(|c| c.index == index);
                    if is_current {
                        if reason == EndReason::Eof {
                            self.mark_watched().await;
                        }
                        self.finish_current().await;
                    }
                    if let EndReason::Error(message) = reason {
                        self.core.inner.emit(CoreEvent::Notice {
                            ok: false,
                            message: format!("Playback failed: {message}"),
                        });
                    }
                }
                PlayerEvent::Exited => break,
            }
        }
        self.finish_current().await;
        self.core.deactivate(self.generation);
        self.core.inner.emit(CoreEvent::PlaybackEnded);
        self.core.inner.emit(CoreEvent::LibraryChanged);
    }
}

impl Core {
    fn active_session(&self) -> Option<SessionHandle> {
        let active = self.inner.active.lock().unwrap_or_else(|e| e.into_inner());
        active.as_ref().map(|a| a.session.clone())
    }

    pub fn is_playing(&self) -> bool {
        self.active_session().is_some()
    }

    /// Plays a title. Without `episode_id` it starts at the first unwatched episode.
    pub async fn play(&self, item: &LibraryItem, episode_id: Option<&str>) -> Result<()> {
        // Without a player there is no point in asking Jellyfin.
        let player = self.inner.player_backend()?;
        let jellyfin = self.require_jellyfin()?;
        let config = self.inner.config();
        let queue = self
            .build_queue(&jellyfin, item, episode_id, config.player.autoplay_next)
            .await?;
        let first = queue
            .first()
            .ok_or_else(|| CoreError::Invalid(format!("{} has no episodes", item.name)))?;
        let max_bitrate = config.jellyfin.max_bitrate;
        let source = source_for(&jellyfin, first, max_bitrate).await?;

        if let Some(previous) = self.active_session() {
            let _ = previous.command(PlayerCommand::Stop).await;
        }

        let request = OpenRequest {
            http_headers: jellyfin.client.stream_auth_header().into_iter().collect(),
            first: play_item(first, &source)?,
        };
        let (session, events) = player.open(request).await?;

        let generation = self.activate(session.clone());

        let run = Run {
            core: self.clone(),
            jellyfin,
            session,
            item: item.clone(),
            queue,
            targets: vec![source],
            current: None,
            threshold: config.sync.watched_threshold,
            max_bitrate,
            generation,
        };
        tokio::spawn(run.run(events));
        Ok(())
    }

    /// The trailer file of a title, ready for a player.
    pub async fn trailer(&self, item_id: &str, title: &str) -> Result<OpenRequest> {
        let jellyfin = self.require_jellyfin()?;
        let trailers = jellyfin
            .client
            .local_trailers(&jellyfin.user_id, item_id)
            .await?;
        let id = trailers
            .first()
            .ok_or_else(|| CoreError::Invalid(format!("{title} has no trailer on the server")))?;
        let max_bitrate = self.inner.config().jellyfin.max_bitrate;
        let target = jellyfin
            .client
            .playback_target(&jellyfin.user_id, id, max_bitrate)
            .await?;
        Ok(OpenRequest {
            http_headers: jellyfin.client.stream_auth_header().into_iter().collect(),
            first: PlayItem {
                url: target.url,
                title: format!("{title} · Trailer"),
                start_secs: None,
                subtitles: vec![],
                embedded: Vec::new(),
            },
        })
    }

    /// Plays the trailer file of a title. Neither Jellyfin nor AniList hears of it, so it
    /// never counts as watched.
    pub async fn play_trailer(&self, item_id: &str, title: &str) -> Result<()> {
        let player = self.inner.player_backend()?;
        let request = self.trailer(item_id, title).await?;
        if let Some(previous) = self.active_session() {
            let _ = previous.command(PlayerCommand::Stop).await;
        }
        let (session, mut events) = player.open(request).await?;
        let generation = self.activate(session);
        let core = self.clone();
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                match event {
                    PlayerEvent::Ended {
                        reason: EndReason::Error(message),
                        ..
                    } => core.inner.emit(CoreEvent::Notice {
                        ok: false,
                        message: format!("Playback failed: {message}"),
                    }),
                    PlayerEvent::Exited => break,
                    _ => {}
                }
            }
            core.deactivate(generation);
            core.inner.emit(CoreEvent::PlaybackEnded);
        });
        Ok(())
    }

    /// Makes `session` the one that commands go to. Returns its number.
    fn activate(&self, session: SessionHandle) -> u64 {
        let generation = {
            let mut counter = self
                .inner
                .generation
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *counter += 1;
            *counter
        };
        *self.inner.active.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActivePlayback {
            generation,
            session,
        });
        generation
    }

    /// Forgets a session that ended, unless a newer one took over.
    fn deactivate(&self, generation: u64) {
        let mut active = self.inner.active.lock().unwrap_or_else(|e| e.into_inner());
        if active.as_ref().is_some_and(|a| a.generation == generation) {
            *active = None;
        }
    }

    async fn build_queue(
        &self,
        jellyfin: &JellyfinSession,
        item: &LibraryItem,
        episode_id: Option<&str>,
        autoplay: bool,
    ) -> Result<Vec<QueueEntry>> {
        let mut local = self.local_files().await?;
        if item.kind == ItemKind::Movie {
            // What was watched offline is newer than what the server knows.
            let (position, played) = self
                .offline_state(&item.id)
                .await?
                .unwrap_or((item.position_secs, item.played));
            return Ok(vec![QueueEntry {
                id: item.id.clone(),
                season: 1,
                number: 1,
                title: item.name.clone(),
                episode: None,
                runtime_secs: item.runtime_secs,
                resume_secs: (!played && position > 0).then_some(position as f64),
                local: local.remove(&item.id),
            }]);
        }
        let episodes = match jellyfin.client.episodes(&jellyfin.user_id, &item.id).await {
            Ok(episodes) => episodes,
            Err(error) => {
                let error = CoreError::from(error);
                let downloaded = if crate::offline::unreachable(&error) {
                    self.offline_episodes(&item.id).await?
                } else {
                    vec![]
                };
                if downloaded.is_empty() {
                    return Err(error);
                }
                downloaded
            }
        };
        let start = match episode_id {
            Some(id) => episodes
                .iter()
                .position(|e| e.id == id)
                .ok_or_else(|| CoreError::Invalid("episode not found".to_owned()))?,
            None => episodes
                .iter()
                .position(|e| !e.played && e.season_number > 0)
                .unwrap_or(0),
        };
        let in_specials = episodes.get(start).is_some_and(|e| e.season_number == 0);
        Ok(episodes
            .iter()
            .enumerate()
            .skip(start)
            .filter(|(i, e)| *i == start || (autoplay && (in_specials || e.season_number > 0)))
            .take(if autoplay { usize::MAX } else { 1 })
            .map(|(_, e)| QueueEntry {
                id: e.id.clone(),
                season: e.season_number,
                number: e.number,
                title: format!(
                    "{} S{:02}E{:02} - {}",
                    item.name, e.season_number, e.number, e.name
                ),
                episode: Some(format!("S{}:E{} · {}", e.season_number, e.number, e.name)),
                runtime_secs: e.runtime_secs,
                resume_secs: (!e.played && e.position_secs > 0).then_some(e.position_secs as f64),
                local: local.remove(&e.id),
            })
            .collect())
    }

    /// One sheet of preview pictures for the seek bar, as an image file.
    pub async fn preview_sheet(&self, previews: &Previews, sheet: u32) -> Result<Vec<u8>> {
        let jellyfin = self.require_jellyfin()?;
        Ok(jellyfin.client.preview_sheet(previews, sheet).await?)
    }

    /// Steuert die laufende Wiedergabe.
    pub async fn player_command(&self, command: PlayerCommand) -> Result<()> {
        if let Some(session) = self.active_session() {
            session.command(command).await?;
        }
        Ok(())
    }
}
