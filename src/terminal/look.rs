//! The look of the terminal. It is always dark: prompts and programs choose their colours
//! for that, and some of them cannot be read on a light ground.

use adw::gtk;
use adw::gtk::gdk::RGBA;
use adw::prelude::*;
use vte4::{Terminal, TerminalExtManual};

const TEXT: &str = "#ffffff";
const GROUND: &str = "#1d1d20";
/// The palette of the GNOME console: black, red, green, yellow, blue, magenta, cyan, white,
/// then the same brighter.
const PALETTE: [&str; 16] = [
    "#241f31", "#c01c28", "#2ec27e", "#f5c211", "#1e78e4", "#9841bb", "#0ab9dc", "#c0bfbc",
    "#5e5c64", "#ed333b", "#57e389", "#f8e45c", "#51a1ff", "#c061cb", "#4fd2fd", "#f6f5f4",
];
/// The text does not touch the edge. Only a style sheet reaches the space inside.
const SPACE: &str = "vte-terminal { padding: 6px 12px; }";

pub fn apply(terminal: &Terminal) {
    let sheet = gtk::CssProvider::new();
    sheet.load_from_string(SPACE);
    let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
    gtk::style_context_add_provider_for_display(&terminal.display(), &sheet, priority);
    let palette = PALETTE.map(color);
    let palette: Vec<&RGBA> = palette.iter().collect();
    terminal.set_colors(Some(&color(TEXT)), Some(&color(GROUND)), &palette);
}

/// The texts are the constants above; the test reads each of them.
fn color(text: &str) -> RGBA {
    RGBA::parse(text).unwrap_or(RGBA::BLACK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_color_can_be_read() {
        for text in PALETTE.into_iter().chain([TEXT, GROUND]) {
            assert!(RGBA::parse(text).is_ok(), "{text}");
        }
    }
}
