//! Desktop window for Docker on this machine. `main.rs` opens it, the tests do too.
//!
//! `docker` talks to Docker and knows nothing about widgets, `ui` holds the pieces every
//! page is made of, and each of the other folders is one part of the window.

mod builder;
mod docker;
mod help_page;
mod links;
mod lists;
pub mod schedule;
mod settings;
mod shared_folder;
mod statistics;
mod terminal;
mod ui;
pub mod watch;
pub mod window;

/// Application id: GNOME uses it to match the window with its launcher.
pub const APP_ID: &str = "local.lab.DockerServiceGui";
