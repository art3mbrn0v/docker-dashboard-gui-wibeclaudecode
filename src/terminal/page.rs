//! The terminal itself: it runs the shell of the user and tells the assistant what is typed.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::gtk::{self, gdk, gio, glib};
use adw::prelude::*;
use vte4::{Format, PtyFlags, Terminal, TerminalExt, TerminalExtManual};

use super::advice::{Advice, advise};
use super::line::is_plain;
use super::manual::Library;
use super::panel::{Panel, Wish};
use super::{look, recipes, shell};
use crate::settings::protection::Protection;
use crate::ui::{ask, on};

/// How long the terminal has to be quiet before the assistant looks at it again.
const PAUSE: Duration = Duration::from_millis(120);
/// A command on more rows than this is not read as a whole.
const MOST_ROWS: i64 = 30;
/// Empties the line in every shell. Most of them keep it for Ctrl+Y.
const CTRL_U: &[u8] = b"\x15";

pub struct TerminalPage {
    pub view: adw::BreakpointBin,
    /// Shows and hides the assistant.
    pub toggle: gtk::ToggleButton,
    terminal: Terminal,
    panel: Panel,
    library: Library,
    protection: Rc<Protection>,
    /// The shell, while it runs.
    process: Cell<Option<i32>>,
    /// The line that the panel explains.
    line: RefCell<String>,
    is_waiting: Cell<bool>,
    /// The assistant works on an answer, and whether something has changed since.
    is_asking: Cell<bool>,
    is_late: Cell<bool>,
}

impl TerminalPage {
    pub fn new(protection: Rc<Protection>) -> Rc<Self> {
        let terminal = Terminal::builder()
            .scrollback_lines(10_000)
            .scroll_on_keystroke(true)
            .audible_bell(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        let toggle = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-right-symbolic")
            .tooltip_text("Show the assistant")
            .build();
        let page = Rc::new_cyclic(|page: &std::rc::Weak<Self>| {
            let page = page.clone();
            let panel = Panel::new(move |wish| {
                if let Some(page) = page.upgrade() {
                    page.type_for_user(&wish);
                }
            });
            Self {
                view: layout(&terminal, &panel.widget, &toggle),
                toggle,
                terminal,
                panel,
                library: Library::default(),
                protection,
                process: Cell::new(None),
                line: RefCell::default(),
                is_waiting: Cell::new(false),
                is_asking: Cell::new(false),
                is_late: Cell::new(false),
            }
        });
        look::apply(&page.terminal);
        page.add_keys_and_menu();
        page.terminal
            .connect_contents_changed(on(&page, |page, _| page.look_soon()));
        page.terminal
            .connect_cursor_moved(on(&page, |page, _| page.look_soon()));
        page.panel
            .search
            .connect_search_changed(on(&page, |page, _| page.look_soon()));
        page.terminal.connect_child_exited({
            let page = Rc::downgrade(&page);
            move |_, _| {
                if let Some(page) = page.upgrade() {
                    page.process.set(None);
                    page.say("The shell has ended.");
                }
            }
        });
        page
    }

    /// The section is on the screen: there has to be a shell.
    pub fn open(self: &Rc<Self>) {
        if self.process.get().is_none() {
            self.start();
        }
    }

    pub fn focus(&self) {
        self.terminal.grab_focus();
    }

    /// Whether the window can be closed without ending a program in the terminal.
    pub async fn may_end(&self) -> bool {
        !self.is_busy()
            || ask::confirm(
                &self.view,
                "End the Program in the Terminal?",
                "A program is still running there. It ends together with this window.",
                "End",
            )
            .await
    }

    pub fn is_busy(&self) -> bool {
        self.process
            .get()
            .is_some_and(|shell| !shell::is_waiting(shell))
    }

    fn start(self: &Rc<Self>) {
        let page = self.clone();
        let program = shell::program();
        glib::spawn_future_local(async move {
            let home = glib::home_dir();
            let argv = [program.as_str()];
            let child = page.terminal.spawn_future(
                PtyFlags::DEFAULT,
                home.to_str(),
                &argv,
                &[],
                glib::SpawnFlags::DEFAULT,
                || {},
                -1,
            );
            match child.await {
                Ok(child) => page.process.set(Some(child.0)),
                Err(e) => page.say(&format!("Cannot start {program}: {e}")),
            }
            page.look_soon();
        });
    }

    /// A line of this program, not of the shell.
    fn say(&self, text: &str) {
        let text = format!("\r\n{text} Press Enter for a new one.\r\n");
        self.terminal.feed(text.as_bytes());
    }

    /// Looks at the line once the terminal is quiet, but at least now and then.
    fn look_soon(self: &Rc<Self>) {
        if self.is_waiting.replace(true) {
            return;
        }
        glib::timeout_add_local_once(PAUSE, {
            let page = Rc::downgrade(self);
            move || {
                if let Some(page) = page.upgrade() {
                    page.is_waiting.set(false);
                    glib::spawn_future_local(page.look());
                }
            }
        });
    }

    /// One question at a time: answers come in their order, and a slow Docker does not
    /// collect processes.
    async fn look(self: Rc<Self>) {
        if self.is_asking.replace(true) {
            self.is_late.set(true);
            return;
        }
        loop {
            self.is_late.set(false);
            let (line, advice) = self.advice().await;
            if !self.is_late.get() {
                self.line.replace(line);
                self.panel.show(advice);
                break;
            }
        }
        self.is_asking.set(false);
    }

    /// The line, and what to say about it.
    async fn advice(&self) -> (String, Advice) {
        let search = self.panel.search.text();
        if !search.trim().is_empty() {
            let docker = self.library.get(&[]).await;
            let found = docker.map(|docker| recipes::search(&search, &docker));
            return (self.typed(), found.map_or(Advice::NoDocker, Advice::Found));
        }
        let Some(shell) = self.process.get().filter(|_| !self.is_busy()) else {
            return (String::new(), Advice::Busy);
        };
        let line = self.typed();
        let folder: Option<PathBuf> = shell::folder(shell);
        let is_protected = |name: &str| self.protection.is_protected(name);
        let advice = advise(&self.library, &line, folder.as_deref(), is_protected).await;
        (line, advice)
    }

    /// The line up to the cursor, with the prompt. Rows that belong together come as one.
    fn typed(&self) -> String {
        let (column, row) = self.terminal.cursor_position();
        let first = (row - MOST_ROWS).max(0);
        let (text, _) = self
            .terminal
            .text_range_format(Format::Text, first, 0, row, column);
        let text = text.unwrap_or_default();
        text.rsplit('\n').next().unwrap_or_default().to_owned()
    }

    /// Puts a text into the line of the shell. It has no line break, so nothing is run.
    fn type_for_user(self: &Rc<Self>, wish: &Wish) {
        if self.process.get().is_none() || self.is_busy() {
            return;
        }
        let (Wish::Command(text) | Wish::Rest(text)) = wish;
        if !text
            .split(' ')
            .all(|word| word.is_empty() || is_plain(word))
        {
            return; // The shell could understand it as something else.
        }
        let line = self.typed();
        match wish {
            Wish::Command(command) => {
                // A half-typed command would be mixed with this one.
                if line.contains("docker ") {
                    self.terminal.feed_child(CTRL_U);
                }
                self.terminal
                    .feed_child(format!("docker {command}").as_bytes());
                self.panel.search.set_text("");
            }
            // Something was typed after the offers were made.
            Wish::Rest(_) if line != *self.line.borrow() => {}
            Wish::Rest(rest) => self.terminal.feed_child(rest.as_bytes()),
        }
        self.focus();
    }

    fn add_keys_and_menu(self: &Rc<Self>) {
        let copy = on(self, |page, _: &Terminal| {
            page.terminal.copy_clipboard_format(Format::Text);
        });
        let paste = on(self, |page, _: &Terminal| page.terminal.paste_clipboard());
        let actions = gio::SimpleActionGroup::new();
        for (name, run) in [
            ("copy", Box::new(copy) as Box<dyn Fn(&Terminal)>),
            ("paste", Box::new(paste)),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let terminal = self.terminal.downgrade();
            action.connect_activate(move |_, _| {
                if let Some(terminal) = terminal.upgrade() {
                    run(&terminal);
                }
            });
            actions.add_action(&action);
        }
        self.terminal
            .insert_action_group("terminal", Some(&actions));
        let menu = gio::Menu::new();
        menu.append(Some("Copy"), Some("terminal.copy"));
        menu.append(Some("Paste"), Some("terminal.paste"));
        self.terminal.set_context_menu_model(Some(&menu));

        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_propagation_phase(gtk::PropagationPhase::Capture);
        for (keys, action) in [
            ("<Control><Shift>c", "terminal.copy"),
            ("<Control><Shift>v", "terminal.paste"),
        ] {
            shortcuts.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(keys),
                Some(gtk::NamedAction::new(action)),
            ));
        }
        self.terminal.add_controller(shortcuts);

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let page = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
            match page.upgrade() {
                Some(page) if is_enter && page.process.get().is_none() => {
                    page.start();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.terminal.add_controller(keys);
    }
}

/// The assistant is on the right. In a narrow window it lies over the terminal when it is
/// wanted.
fn layout(terminal: &Terminal, panel: &gtk::Box, toggle: &gtk::ToggleButton) -> adw::BreakpointBin {
    let scrolled = gtk::ScrolledWindow::builder().child(terminal).build();
    let split = adw::OverlaySplitView::builder()
        .content(&scrolled)
        .sidebar(panel)
        .sidebar_position(gtk::PackType::End)
        .min_sidebar_width(320.0)
        .max_sidebar_width(380.0)
        .build();
    split
        .bind_property("show-sidebar", toggle, "active")
        .sync_create()
        .bidirectional()
        .build();
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        760.0,
        adw::LengthUnit::Sp,
    ));
    narrow.add_setters(&[(&split, "collapsed", true), (&split, "show-sidebar", false)]);
    let view = adw::BreakpointBin::builder()
        .width_request(300)
        .height_request(200)
        .child(&split)
        .build();
    view.add_breakpoint(narrow);
    view
}
