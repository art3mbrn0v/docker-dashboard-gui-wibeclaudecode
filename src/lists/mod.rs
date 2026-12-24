//! The sections that are tables, and everything that opens from their rows.

mod actions;
mod containers;
pub mod details_dialog;
mod exec_dialog;
mod files_dialog;
mod images;
mod networks;
mod removal;
mod search_dialog;
mod section;
mod usage;
mod volumes;

use std::cmp::Ordering;

pub use containers::containers;
pub use images::images;
pub use networks::networks;
pub use section::{Owner, Section};
pub use volumes::volumes;

use crate::docker::units;

/// Docker writes sizes as text, "664kB" and "1.2GB".
fn by_size(a: &str, b: &str) -> Ordering {
    units::size_in_bytes(a).total_cmp(&units::size_in_bytes(b))
}

fn by_count(a: &str, b: &str) -> Ordering {
    count(a).cmp(&count(b))
}

/// "N/A" counts as zero.
fn count(text: &str) -> u64 {
    text.parse().unwrap_or(0)
}
