//! Everything the window asks of Docker, through its command line client. No widgets here.
//!
//! The client already knows the current context and `DOCKER_HOST`, so the window
//! always looks at the same Docker as the terminal.

mod answer;
pub mod build_cache;
pub mod command;
mod containers;
pub mod files;
pub mod helper;
pub mod hub;
mod images;
pub mod inspect;
pub mod names;
mod networks;
pub mod preview;
pub mod projects;
pub mod registry;
pub mod risks;
pub mod units;
mod volumes;

pub use answer::{Answer, parse_lines};
pub use containers::{Action, Container, Health, Usage, act, containers, rename, usage};
pub use images::{Image, image_ids, images};
pub use networks::{Network, create_network, networks};
pub use volumes::{Volume, volumes};

/// The label by which Compose knows what belongs to a project.
const COMPOSE_PROJECT: &str = "com.docker.compose.project";

/// What can be deleted besides containers, which have an [`Action`] for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Volume,
    Network,
}

/// Deletes by name or id. Docker itself refuses what is still in use.
pub async fn remove(kind: Kind, name: &str) -> Result<(), String> {
    let kind = match kind {
        Kind::Image => "image",
        Kind::Volume => "volume",
        Kind::Network => "network",
    };
    let command = ["docker", kind, "rm", name];
    command::run(&command, command::slow()).await.done()
}
