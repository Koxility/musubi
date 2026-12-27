//! One Musubi per desktop session. A second start shows the window of the first.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use zbus::fdo::{RequestNameFlags, RequestNameReply};

use crate::{Core, CoreEvent};

/// Copies built for development stay apart from the installed one.
#[cfg(not(debug_assertions))]
const NAME: &str = "io.github.musubi.Musubi";
#[cfg(debug_assertions)]
const NAME: &str = "io.github.musubi.Musubi.Dev";
const PATH: &str = "/io/github/musubi/Musubi";
const INTERFACE: &str = "io.github.musubi.Musubi";

/// How often and how long a second start waits for the first, which may still be starting
/// up or on its way out.
const RETRY: Duration = Duration::from_millis(250);
const ATTEMPTS: u32 = 40;

/// Proof that this process is the one Musubi of the session. It lasts as long as the value.
pub struct Instance {
    /// Keeps the name; missing without a session bus.
    bus: Option<zbus::Connection>,
    core: Arc<OnceLock<Core>>,
}

struct Service {
    core: Arc<OnceLock<Core>>,
}

#[zbus::interface(name = "io.github.musubi.Musubi")]
impl Service {
    /// Shows the window. `false` asks the caller to try again: either this copy is still
    /// starting, or it was updated on disk and makes way for the caller, the new version.
    fn activate(&self) -> bool {
        let Some(core) = self.core.get() else {
            return false;
        };
        let current = !core.binary_replaced();
        core.inner.emit(if current {
            CoreEvent::ShowWindow
        } else {
            CoreEvent::Quit
        });
        current
    }
}

impl Instance {
    /// `None` if another Musubi already runs. With `show`, its window comes to the front.
    pub async fn claim(show: bool) -> Option<Self> {
        let core = Arc::default();
        let bus = match zbus::Connection::session().await {
            Ok(bus) => bus,
            Err(error) => {
                tracing::debug!(%error, "no session bus, so other copies go unnoticed");
                return Some(Self { bus: None, core });
            }
        };
        let service = Service {
            core: Arc::clone(&core),
        };
        if let Err(error) = bus.object_server().at(PATH, service).await {
            tracing::warn!(%error, "later starts cannot reach this window");
        }
        for _ in 0..ATTEMPTS {
            let reply = bus
                .request_name_with_flags(NAME, RequestNameFlags::DO_NOT_QUEUE)
                .await;
            match reply {
                Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
                    return Some(Self {
                        bus: Some(bus),
                        core,
                    });
                }
                Ok(_) | Err(zbus::Error::NameTaken) => {}
                Err(error) => {
                    tracing::warn!(%error, "could not look for another running copy");
                    return Some(Self { bus: None, core });
                }
            }
            if !show {
                return None;
            }
            let shown = bus
                .call_method(Some(NAME), PATH, Some(INTERFACE), "Activate", &())
                .await
                .and_then(|reply| reply.body().deserialize::<bool>());
            match shown {
                Ok(true) => return None,
                // Soon it answers, or the name is free.
                Ok(false) => {}
                Err(error) => tracing::debug!(%error, "the running copy does not answer yet"),
            }
            tokio::time::sleep(RETRY).await;
        }
        tracing::warn!("another copy runs but does not answer");
        None
    }

    /// Makes way for the next copy, which may ask right after.
    pub async fn release(self) {
        if let Some(bus) = &self.bus
            && let Err(error) = bus.release_name(NAME).await
        {
            tracing::debug!(%error, "could not give up the name on the session bus");
        }
    }

    /// Answers later starts from now on.
    pub fn serve(&self, core: &Core) {
        let _ = self.core.set(core.clone());
    }
}
