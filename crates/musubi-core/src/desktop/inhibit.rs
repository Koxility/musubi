//! Keeps the screen on while a video plays.

use tokio::sync::broadcast::Receiver;

use super::next;
use crate::CoreEvent;

const SERVICE: &str = "org.freedesktop.ScreenSaver";
const PATH: &str = "/org/freedesktop/ScreenSaver";

/// The desktop's promise not to lock or blank the screen. It also ends when the connection
/// closes, so a crash cannot keep the screen on.
struct Inhibition {
    bus: zbus::Connection,
    cookie: u32,
}

impl Inhibition {
    async fn start() -> zbus::Result<Self> {
        let bus = zbus::Connection::session().await?;
        let reply = bus
            .call_method(
                Some(SERVICE),
                PATH,
                Some(SERVICE),
                "Inhibit",
                &("Musubi", "Playing a video"),
            )
            .await?;
        let cookie = reply.body().deserialize()?;
        Ok(Self { bus, cookie })
    }

    async fn end(self) -> zbus::Result<()> {
        self.bus
            .call_method(
                Some(SERVICE),
                PATH,
                Some(SERVICE),
                "UnInhibit",
                &(self.cookie,),
            )
            .await?;
        Ok(())
    }
}

/// Whether the screen has to stay on after `event`; `None` if it says nothing about that.
fn wanted(event: &CoreEvent) -> Option<bool> {
    match event {
        CoreEvent::Playback(state) => Some(!state.paused),
        CoreEvent::PlaybackEnded => Some(false),
        _ => None,
    }
}

pub(super) async fn run(mut events: Receiver<CoreEvent>) {
    let mut active: Option<Inhibition> = None;
    while let Some(event) = next(&mut events).await {
        match (wanted(&event), active.is_some()) {
            (Some(true), false) => match Inhibition::start().await {
                Ok(inhibition) => active = Some(inhibition),
                Err(error) => {
                    tracing::warn!(%error, "the screen cannot be kept on");
                    return;
                }
            },
            (Some(false), true) => {
                if let Some(inhibition) = active.take()
                    && let Err(error) = inhibition.end().await
                {
                    tracing::debug!(%error, "the screen saver did not answer");
                }
            }
            _ => {}
        }
    }
}
