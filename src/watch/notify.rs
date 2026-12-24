//! Desktop notifications, through the service every Linux desktop has. The other way,
//! `gio::Notification`, would need the program to be installed with a launcher file.

use std::collections::HashMap;

use adw::gtk::{gio, glib};
use adw::prelude::*;

use super::Incident;

/// Notifies about an incident, unless the user is looking at the window anyway.
pub fn desktop(window: &adw::ApplicationWindow, incident: &Incident) {
    if window.is_active() {
        return;
    }
    let bus = window.application().and_then(|app| app.dbus_connection());
    let Some(bus) = bus else {
        eprintln!("no session bus, the notification is not shown");
        return;
    };
    let Incident { name, text, .. } = incident.clone();
    glib::spawn_future_local(async move { send(&bus, &name, &text).await });
}

/// Notifies about a task of the schedule that has failed while the window may be closed.
pub async fn about_task(title: &str, problem: &str) {
    match gio::bus_get_future(gio::BusType::Session).await {
        Ok(bus) => send(&bus, title, problem).await,
        // Nobody is signed in to the desktop.
        Err(e) => eprintln!("cannot show a notification: {e}"),
    }
}

async fn send(bus: &gio::DBusConnection, title: &str, text: &str) {
    let body = glib::markup_escape_text(text);
    let hints = HashMap::from([("urgency", 1_u8.to_variant())]);
    let message = (
        "Docker Services",
        0_u32, // replaces no earlier notification
        "dialog-warning",
        title,
        body.as_str(),
        Vec::<String>::new(),
        hints,
        -1_i32, // the desktop decides how long it stays
    )
        .to_variant();
    let sent = bus
        .call_future(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "Notify",
            Some(&message),
            None,
            gio::DBusCallFlags::NONE,
            5000,
        )
        .await;
    if let Err(e) = sent {
        eprintln!("cannot show a notification: {e}");
    }
}
