//! Desktop notifications.

use std::collections::HashMap;

use crate::CoreEvent;
use crate::inner::Inner;

/// Shows a notification, or says why the desktop does not.
pub(crate) async fn send(title: &str, body: &str) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let actions: [&str; 0] = [];
    let hints = HashMap::from([("desktop-entry", zbus::zvariant::Value::from("musubi"))]);
    bus.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        // Replaces no earlier notification (0) and stays as long as the desktop likes (-1).
        &(
            "Musubi",
            0u32,
            "musubi",
            title,
            body,
            &actions[..],
            hints,
            -1i32,
        ),
    )
    .await?;
    Ok(())
}

/// Shows a notification, or a message in the window if the desktop shows none.
pub(crate) async fn announce(inner: &Inner, title: &str, body: &str) {
    if let Err(error) = send(title, body).await {
        tracing::warn!(%error, "the desktop shows no notifications");
        inner.emit(CoreEvent::Notice {
            ok: true,
            message: format!("{title}: {body}"),
        });
    }
}
