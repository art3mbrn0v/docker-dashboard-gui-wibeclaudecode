//! A growing text with the output of commands, and the commands that are running for it.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

/// Older lines are dropped, or a chatty log would take all memory.
const MOST_LINES: i32 = 5000;
const SIGINT: i32 = 2;

thread_local! {
    static RUNNING: RefCell<Vec<gio::Subprocess>> = const { RefCell::new(Vec::new()) };
}

/// Ends every command that still runs. Used when the window closes.
pub fn end_all() {
    RUNNING.with_borrow(|all| all.iter().for_each(|process| process.send_signal(SIGINT)));
}

pub enum Ended {
    Done,
    /// The command has ended with this code.
    Exit(i32),
    Failed(String),
    Stopped,
}

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Done => f.write_str("Done"),
            Self::Exit(code) => write!(f, "Failed, exit code {code}"),
            Self::Failed(problem) => f.write_str(problem),
            Self::Stopped => f.write_str("Stopped"),
        }
    }
}

pub struct OutputView {
    pub widget: gtk::ScrolledWindow,
    text: gtk::TextView,
    process: RefCell<Option<gio::Subprocess>>,
    stopped: Cell<bool>,
}

impl OutputView {
    pub fn new() -> Self {
        let text = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .monospace(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(12)
            .right_margin(12)
            .build();
        let widget = gtk::ScrolledWindow::builder()
            .child(&text)
            .vexpand(true)
            .build();
        Self {
            widget,
            text,
            process: RefCell::default(),
            stopped: Cell::new(false),
        }
    }

    /// Shows a finished text instead of the output of a command, from its beginning.
    pub fn show(&self, text: &str) {
        self.text.buffer().set_text(text);
    }

    /// Asks the command to end, so that it can cancel its work in Docker.
    pub fn stop(&self) {
        self.stopped.set(true);
        if let Some(process) = self.process.borrow().as_ref() {
            process.send_signal(SIGINT);
        }
    }

    /// Runs a command without a time limit and shows what it prints.
    pub async fn run(&self, command: &[String], folder: Option<&Path>) -> Ended {
        self.stopped.set(false);
        let launcher = gio::SubprocessLauncher::new(
            gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_MERGE,
        );
        if let Some(folder) = folder {
            launcher.set_cwd(folder);
        }
        let argv: Vec<&OsStr> = command.iter().map(OsStr::new).collect();
        let process = match launcher.spawn(&argv) {
            Ok(process) => process,
            Err(e) => return Ended::Failed(format!("Cannot run {}: {e}", command[0])),
        };
        self.process.replace(Some(process.clone()));
        RUNNING.with_borrow_mut(|all| all.push(process.clone()));
        let out = process.stdout_pipe().expect("stdout was asked for");
        let mut lines = Lines {
            pipe: out,
            waiting: Vec::new(),
        };
        while let Some(line) = lines.next().await {
            self.add(&clean(&String::from_utf8_lossy(&line)));
        }
        let ended = process.wait_future().await;
        self.process.take();
        RUNNING.with_borrow_mut(|all| all.retain(|other| *other != process));
        if ended.is_ok() && process.is_successful() {
            Ended::Done
        } else if self.stopped.get() {
            Ended::Stopped
        } else if process.has_exited() {
            Ended::Exit(process.exit_status())
        } else {
            Ended::Failed("Failed".to_owned())
        }
    }

    pub fn add(&self, line: &str) {
        let position = self.widget.vadjustment();
        // Follows the end, unless the user has scrolled up to read.
        let at_end = position.value() + position.page_size() >= position.upper() - 40.0;
        let buffer = self.text.buffer();
        let mut end = buffer.end_iter();
        buffer.insert(&mut end, line);
        buffer.insert(&mut end, "\n");
        let extra = buffer.line_count() - MOST_LINES;
        if extra > 0
            && let Some(mut cut) = buffer.iter_at_line(extra)
        {
            buffer.delete(&mut buffer.start_iter(), &mut cut);
        }
        if at_end {
            let text = self.text.clone();
            glib::idle_add_local_once(move || {
                let buffer = text.buffer();
                let mark = buffer.create_mark(None, &buffer.end_iter(), false);
                text.scroll_mark_onscreen(&mark);
                buffer.delete_mark(&mark);
            });
        }
    }
}

/// A longer line is shown in pieces: a program may never end one, and the window would
/// collect it in memory.
const LONGEST: usize = 10_000;

struct Lines {
    pipe: gio::InputStream,
    /// Read, but not yet a whole line.
    waiting: Vec<u8>,
}

impl Lines {
    async fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(line) = cut_line(&mut self.waiting) {
                return Some(line);
            }
            // Below the priority of drawing, so a flood of lines does not freeze the window.
            let more = self
                .pipe
                .read_bytes_future(32 << 10, glib::Priority::DEFAULT_IDLE);
            match more.await {
                Ok(more) if !more.is_empty() => self.waiting.extend_from_slice(&more),
                // The last line may have no end.
                _ if self.waiting.is_empty() => return None,
                _ => return Some(std::mem::take(&mut self.waiting)),
            }
        }
    }
}

/// Takes the first line, or a piece of a line that is too long.
fn cut_line(text: &mut Vec<u8>) -> Option<Vec<u8>> {
    let end = text.iter().take(LONGEST).position(|byte| *byte == b'\n');
    if let Some(end) = end {
        let mut line: Vec<u8> = text.drain(..=end).collect();
        line.pop();
        return Some(line);
    }
    if text.len() < LONGEST {
        return None;
    }
    // Not in the middle of a letter: its other bytes begin with the bits 10.
    let is_start = |at: &usize| text[*at] & 0b1100_0000 != 0b1000_0000;
    let end = (LONGEST - 3..LONGEST).rev().find(is_start);
    Some(text.drain(..end.unwrap_or(LONGEST)).collect())
}

/// The line without colour codes, and without what a carriage return has overwritten.
fn clean(line: &str) -> String {
    let line = line.trim_end_matches('\r');
    let line = line.rsplit('\r').next().unwrap_or_default();
    let mut text = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next_if_eq(&'[').is_some() {
                // Parameters, then one letter that ends the code.
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            } else {
                chars.next();
            }
        } else if c == '\t' || !c.is_control() {
            text.push(c);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_come_in_pieces() {
        let mut text = b"one\n\ntwo".to_vec();
        assert_eq!(cut_line(&mut text).as_deref(), Some(&b"one"[..]));
        assert_eq!(cut_line(&mut text).as_deref(), Some(&b""[..]));
        assert_eq!(cut_line(&mut text), None);
        assert_eq!(text, b"two");
        // Letters of two bytes, moved by one so that the limit is inside of a letter.
        let long = format!("x{}", "\u{e9}".repeat(LONGEST));
        let mut text = long.clone().into_bytes();
        let mut whole = String::new();
        while let Some(piece) = cut_line(&mut text) {
            assert!(piece.len() <= LONGEST);
            whole += std::str::from_utf8(&piece).unwrap();
        }
        whole += std::str::from_utf8(&text).unwrap();
        assert_eq!(whole, long);
    }

    #[test]
    fn codes_for_the_terminal_are_removed() {
        assert_eq!(clean("\u{1b}[31mred\u{1b}[0m plain"), "red plain");
        assert_eq!(clean("10%\r50%\r100%"), "100%");
        assert_eq!(clean("dos line\r"), "dos line");
        assert_eq!(clean("a\tb\u{7}c\0"), "a\tbc");
        assert_eq!(clean("\u{1b}"), "");
    }
}
