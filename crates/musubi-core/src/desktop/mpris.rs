//! Media keys and the desktop's media controls, through the MPRIS interface.

use std::sync::{Mutex, Weak};
use std::time::Duration;

use mpris_server::zbus::{self, fdo};
use mpris_server::{
    LoopStatus, Metadata, PlaybackRate, PlaybackStatus, PlayerInterface, Property, RootInterface,
    Server, Signal, Time, TrackId, Volume,
};
use tokio::sync::broadcast::Receiver;
use tokio::time::Instant;

use super::next;
use crate::inner::Inner;
use crate::{Core, CoreEvent, PlaybackState, PlayerCommand};

/// Positions arrive about once a second. A larger gap to the expected one was a jump.
const JUMP_SECS: f64 = 2.0;
const ART_TIMEOUT: Duration = Duration::from_secs(5);

/// What plays, and when that was known.
#[derive(Debug, Clone)]
struct Playing {
    state: PlaybackState,
    at: Instant,
    /// A `file://` address in Musubi's own image cache. The server's address would carry
    /// the login token.
    art: Option<String>,
}

impl Playing {
    fn position(&self) -> f64 {
        let passed = if self.state.paused {
            0.0
        } else {
            self.at.elapsed().as_secs_f64()
        };
        let end = self.state.duration.unwrap_or(f64::MAX);
        (self.state.position + passed).min(end)
    }

    fn status(&self) -> PlaybackStatus {
        if self.state.paused {
            PlaybackStatus::Paused
        } else {
            PlaybackStatus::Playing
        }
    }

    /// The episode is the title and the series the artist, which is how desktops show two
    /// lines. A movie has only a title.
    fn metadata(&self) -> Metadata {
        let state = &self.state;
        let mut metadata = Metadata::new();
        metadata.set_trackid(Some(track_id(&state.item_id)));
        metadata.set_length(state.duration.map(time));
        metadata.set_art_url(self.art.clone());
        match &state.episode {
            Some(episode) => {
                metadata.set_title(Some(episode.as_str()));
                metadata.set_artist(Some([state.name.as_str()]));
                metadata.set_album(Some(state.name.as_str()));
            }
            None => metadata.set_title(Some(state.name.as_str())),
        }
        metadata
    }

    /// The properties that differ from `before`; all of them if nothing was known.
    fn changes(&self, before: Option<&Self>) -> Vec<Property> {
        let mut changes = vec![];
        if before.map(Self::metadata) != Some(self.metadata()) {
            changes.push(Property::Metadata(self.metadata()));
        }
        if before.map(Self::status) != Some(self.status()) {
            changes.push(Property::PlaybackStatus(self.status()));
        }
        if before.map(|b| b.state.has_next) != Some(self.state.has_next) {
            changes.push(Property::CanGoNext(self.state.has_next));
        }
        if before.map(|b| b.state.has_previous) != Some(self.state.has_previous) {
            changes.push(Property::CanGoPrevious(self.state.has_previous));
        }
        changes
    }

    /// Whether playback jumped since `before` instead of just going on.
    fn jumped_from(&self, before: &Self) -> bool {
        before.state.item_id == self.state.item_id
            && (before.position() - self.state.position).abs() > JUMP_SECS
    }
}

fn time(secs: f64) -> Time {
    Time::from_micros((secs * 1_000_000.0) as i64)
}

/// D-Bus wants an object path, which allows letters, digits and underscores only.
fn track_id(item_id: &str) -> TrackId {
    let id: String = item_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    TrackId::try_from(format!("/io/github/musubi/item/{id}"))
        .expect("the path has no empty part and only allowed characters")
}

struct Controls {
    inner: Weak<Inner>,
    playing: Mutex<Playing>,
}

impl Controls {
    fn playing(&self) -> Playing {
        self.playing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn send(&self, command: PlayerCommand) -> fdo::Result<()> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        // As a task of its own, because the interface asks for a `Sync` future, which the
        // player's is not.
        tokio::spawn(async move { Core { inner }.player_command(command).await })
            .await
            .map_err(|e| fdo::Error::Failed(e.to_string()))?
            .map_err(|e| fdo::Error::Failed(e.to_string()))
    }
}

impl RootInterface for Controls {
    async fn raise(&self) -> fdo::Result<()> {
        if let Some(inner) = self.inner.upgrade() {
            inner.emit(CoreEvent::ShowWindow);
        }
        Ok(())
    }

    async fn quit(&self) -> fdo::Result<()> {
        Ok(())
    }

    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_fullscreen(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }

    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn identity(&self) -> fdo::Result<String> {
        Ok("Musubi".to_owned())
    }

    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok("musubi".to_owned())
    }

    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![])
    }

    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![])
    }
}

impl PlayerInterface for Controls {
    async fn next(&self) -> fdo::Result<()> {
        self.send(PlayerCommand::Next).await
    }

    async fn previous(&self) -> fdo::Result<()> {
        self.send(PlayerCommand::Previous).await
    }

    async fn pause(&self) -> fdo::Result<()> {
        self.send(PlayerCommand::SetPaused(true)).await
    }

    async fn play_pause(&self) -> fdo::Result<()> {
        self.send(PlayerCommand::TogglePause).await
    }

    async fn stop(&self) -> fdo::Result<()> {
        self.send(PlayerCommand::Stop).await
    }

    async fn play(&self) -> fdo::Result<()> {
        self.send(PlayerCommand::SetPaused(false)).await
    }

    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        let secs = offset.as_micros() as f64 / 1_000_000.0;
        self.send(PlayerCommand::SeekRelative(secs)).await
    }

    async fn set_position(&self, track: TrackId, position: Time) -> fdo::Result<()> {
        // The specification asks to ignore a position meant for an earlier item.
        if track != track_id(&self.playing().state.item_id) {
            return Ok(());
        }
        let secs = position.as_micros() as f64 / 1_000_000.0;
        self.send(PlayerCommand::SeekAbsolute(secs)).await
    }

    async fn open_uri(&self, _: String) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("Musubi opens no addresses".into()))
    }

    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(self.playing().status())
    }

    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(LoopStatus::None)
    }

    async fn set_loop_status(&self, _: LoopStatus) -> zbus::Result<()> {
        Ok(())
    }

    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn set_rate(&self, _: PlaybackRate) -> zbus::Result<()> {
        Ok(())
    }

    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_shuffle(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }

    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(self.playing().metadata())
    }

    async fn volume(&self) -> fdo::Result<Volume> {
        Ok(1.0)
    }

    async fn set_volume(&self, _: Volume) -> zbus::Result<()> {
        Ok(())
    }

    async fn position(&self) -> fdo::Result<Time> {
        Ok(time(self.playing().position()))
    }

    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(self.playing().state.has_next)
    }

    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(self.playing().state.has_previous)
    }

    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

/// The cover of what plays, once it is in the image cache.
async fn art(inner: &Weak<Inner>, library_id: &str) -> Option<String> {
    let core = Core {
        inner: inner.upgrade()?,
    };
    let path = tokio::time::timeout(ART_TIMEOUT, core.poster(library_id))
        .await
        .ok()?
        .ok()?;
    url::Url::from_file_path(path).ok().map(Into::into)
}

/// Stores `playing` and tells the desktop what is different.
async fn publish(server: &Server<Controls>, playing: Playing) -> zbus::Result<()> {
    let before = std::mem::replace(
        &mut *server
            .imp()
            .playing
            .lock()
            .unwrap_or_else(|e| e.into_inner()),
        playing.clone(),
    );
    let changes = playing.changes(Some(&before));
    if !changes.is_empty() {
        server.properties_changed(changes).await?;
    }
    if playing.jumped_from(&before) {
        let position = time(playing.state.position);
        server.emit(Signal::Seeked { position }).await?;
    }
    Ok(())
}

/// Shows up on the bus while something plays, and only then, so the desktop does not list
/// an idle Musubi among its players.
pub(super) async fn run(mut events: Receiver<CoreEvent>, inner: Weak<Inner>) {
    let mut server: Option<Server<Controls>> = None;
    while let Some(event) = next(&mut events).await {
        match event {
            CoreEvent::Playback(state) => {
                let known = server.as_ref().map(|s| s.imp().playing());
                let same_art = known
                    .as_ref()
                    .is_some_and(|k| k.state.library_id == state.library_id);
                let library_id = state.library_id.clone();
                let mut playing = Playing {
                    state,
                    at: Instant::now(),
                    art: known.filter(|_| same_art).and_then(|k| k.art),
                };
                let result = match &server {
                    Some(server) => publish(server, playing.clone()).await,
                    None => {
                        let controls = Controls {
                            inner: inner.clone(),
                            playing: Mutex::new(playing.clone()),
                        };
                        match Server::new("musubi", controls).await {
                            Ok(new) => {
                                server = Some(new);
                                Ok(())
                            }
                            Err(error) => {
                                tracing::warn!(%error, "no media controls on this desktop");
                                return;
                            }
                        }
                    }
                };
                if let Err(error) = result {
                    tracing::debug!(%error, "the media controls were not updated");
                }
                if !same_art
                    && let Some(server) = &server
                    && let Some(art) = art(&inner, &library_id).await
                {
                    playing.art = Some(art);
                    let _ = publish(server, playing).await;
                }
            }
            CoreEvent::PlaybackEnded => {
                if let Some(server) = server.take() {
                    let _ = server.release_bus_name().await;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(position: f64, paused: bool) -> Playing {
        Playing {
            state: PlaybackState {
                item_id: "ab-12".into(),
                library_id: "s1".into(),
                name: "Frieren".into(),
                episode: Some("S1:E3 · Killing Magic".into()),
                position,
                duration: Some(1440.0),
                paused,
                has_next: true,
                has_previous: false,
            },
            at: Instant::now(),
            art: None,
        }
    }

    #[test]
    fn an_episode_shows_its_series_as_the_artist() {
        let metadata = playing(0.0, false).metadata();
        assert_eq!(metadata.title(), Some("S1:E3 · Killing Magic"));
        assert_eq!(metadata.artist(), Some(vec!["Frieren".to_owned()]));
        assert_eq!(metadata.length(), Some(Time::from_secs(1440)));

        let mut movie = playing(0.0, false);
        movie.state.episode = None;
        assert_eq!(movie.metadata().title(), Some("Frieren"));
        assert_eq!(movie.metadata().artist(), None);
    }

    #[test]
    fn only_differences_are_announced() {
        let before = playing(10.0, false);
        assert!(playing(11.0, false).changes(Some(&before)).is_empty());
        assert_eq!(
            playing(11.0, true).changes(Some(&before)),
            [Property::PlaybackStatus(PlaybackStatus::Paused)]
        );
        assert_eq!(before.changes(None).len(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn the_position_goes_on_between_reports_and_a_jump_is_noticed() {
        let before = playing(10.0, false);
        let paused = playing(10.0, true);
        tokio::time::advance(Duration::from_secs(5)).await;
        assert_eq!(before.position(), 15.0);
        assert_eq!(paused.position(), 10.0);

        assert!(!playing(15.5, false).jumped_from(&before));
        assert!(playing(90.0, false).jumped_from(&before));
        let mut other = playing(0.0, false);
        other.state.item_id = "next".into();
        assert!(!other.jumped_from(&before), "a new item is no jump");
    }
}
