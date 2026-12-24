//! Helpers for tests that open the real window.
#![allow(dead_code)] // each test program uses its own part

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;
use docker_service_gui::window;

/// What the schedule starts.
pub const PROGRAM: &str = env!("CARGO_BIN_EXE_docker-service-gui");

/// The sections that are tables.
pub const SECTIONS: [&str; 4] = ["Images", "Containers", "Volumes", "Networks"];

thread_local! {
    /// The window of this test, to tell what is in it when a test fails.
    static OPEN: RefCell<Option<glib::WeakRef<adw::ApplicationWindow>>> = const { RefCell::new(None) };
}

/// Every text on the screen, one per line.
fn everything() -> String {
    let win = OPEN.with_borrow(|open| open.as_ref().and_then(glib::WeakRef::upgrade));
    let texts = RefCell::new(Vec::new());
    if let Some(win) = win {
        find_where(win.upcast_ref(), &|label: &gtk::Label| {
            if label.is_mapped() && !label.label().is_empty() {
                texts.borrow_mut().push(label.label().to_string());
            }
            false
        });
        find_where(win.upcast_ref(), &|view: &gtk::TextView| {
            let buffer = view.buffer();
            if view.is_mapped() {
                let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
                texts.borrow_mut().push(text.to_string());
            }
            false
        });
    }
    texts.into_inner().join("\n")
}

/// Opens the window, runs `scenario` in it and closes it. Any failure ends the process,
/// otherwise the window would stay open and the test would never finish.
pub fn with_window(scenario: impl AsyncFn(Ui) + 'static) {
    std::panic::set_hook(Box::new(|info| {
        // Written directly: what the test harness captures is lost on exit.
        let _ = writeln!(std::io::stderr(), "{info}");
        std::process::exit(101);
    }));
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
        let _ = writeln!(std::io::stderr(), "the scenario took longer than a minute");
        std::process::exit(101);
    });
    let app = adw::Application::builder()
        .application_id("local.lab.DockerServiceGui.Test")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let finished = Rc::new(Cell::new(false));
    let scenario = Rc::new(scenario);
    app.connect_activate({
        let finished = finished.clone();
        move |app| {
            let notes = Rc::new(RefCell::new(Vec::new()));
            let win = window::build(app, &config_dir(), Path::new(PROGRAM), {
                let notes = notes.clone();
                move |_, i| notes.borrow_mut().push(format!("{} {}", i.name, i.text))
            });
            // The real pointer may happen to be over the window; the test must not feel it.
            win.content().unwrap().set_can_target(false);
            win.present();
            OPEN.replace(Some(win.downgrade()));
            let (finished, scenario) = (finished.clone(), scenario.clone());
            glib::spawn_future_local(async move {
                let ui = Ui {
                    win: win.clone(),
                    notes,
                };
                scenario(ui).await;
                finished.set(true);
                win.close();
            });
        }
    });
    app.run_with_args::<&str>(&[]);
    assert!(finished.get(), "the window closed too early");
}

/// An empty directory instead of the user's own settings.
fn config_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(std::process::id().to_string());
    // The schedule starts the program itself, which finds its files by this variable.
    let dir = match std::env::var_os("FAKE_DOCKER") {
        Some(_) => glib::user_config_dir(),
        None => dir,
    };
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub struct Ui {
    pub win: adw::ApplicationWindow,
    /// Notifications that would have gone to the desktop.
    pub notes: Rc<RefCell<Vec<String>>>,
}

impl Ui {
    fn sidebar_row(&self, name: &str) -> gtk::ListBoxRow {
        find_where(self.win.upcast_ref(), &|row: &gtk::ListBoxRow| {
            find_where(row.upcast_ref(), &|l: &gtk::Label| l.label() == name).is_some()
        })
        .unwrap_or_else(|| panic!("no {name:?} in the sidebar"))
    }

    /// Opens a page that need not be a table.
    #[track_caller]
    pub fn open_page(&self, name: &str) {
        let list: gtk::ListBox = find(self.win.upcast_ref()).expect("no sidebar list");
        list.select_row(Some(&self.sidebar_row(name)));
    }

    /// Clicks a row that is not selected but acts at once.
    #[track_caller]
    pub fn activate_row(&self, text: &str) {
        let label = find_where(self.win.upcast_ref(), &|label: &gtk::Label| {
            let is_in_row = || label.ancestor(gtk::ListBoxRow::static_type()).is_some();
            label.is_mapped() && label.label() == text && is_in_row()
        });
        // The nearest one: rows can be inside of other rows.
        let row = label.and_then(|label| label.ancestor(gtk::ListBoxRow::static_type()));
        row.unwrap_or_else(|| panic!("no row {text:?}"))
            .emit_by_name::<()>("activate", &[]);
    }

    /// The text field that is on the screen and fits.
    #[track_caller]
    pub fn entry(&self, fits: impl Fn(&gtk::Entry) -> bool) -> gtk::Entry {
        find_where(self.win.upcast_ref(), &|entry: &gtk::Entry| {
            entry.is_mapped() && fits(entry)
        })
        .expect("no such field")
    }

    /// The text that can be edited or read as a whole.
    #[track_caller]
    pub fn text(&self) -> gtk::TextBuffer {
        find_where(self.win.upcast_ref(), &|view: &gtk::TextView| {
            view.is_mapped()
        })
        .expect("no text is open")
        .buffer()
    }

    /// The whole text of [`Ui::text`].
    #[track_caller]
    pub fn content(&self) -> String {
        let text = self.text();
        text.text(&text.start_iter(), &text.end_iter(), true).into()
    }

    /// Opens a file in the Builder without the file dialog of the system.
    #[track_caller]
    pub fn open_file(&self, path: &Path) {
        let path = path.display().to_string().to_variant();
        gtk::prelude::WidgetExt::activate_action(&self.win, "win.open-file", Some(&path)).unwrap();
    }

    /// Downloads from the open Files window without the file dialog of the system.
    #[track_caller]
    pub fn receive(&self, paths: &[&str], folder: &Path) {
        let paths: Vec<String> = paths.iter().map(|&path| path.to_owned()).collect();
        let value = (paths, folder.display().to_string()).to_variant();
        let dialog = self.win.visible_dialog().expect("no dialog is open");
        let view = dialog.child().unwrap();
        view.activate_action("files.receive", Some(&value)).unwrap();
    }

    /// Closes the open dialog and waits until it has left the screen: while it fades out,
    /// its fields could be taken for those of the next one.
    pub async fn close_dialog(&self) {
        let dialog = self.win.visible_dialog().expect("no dialog is open");
        // Work that is still running keeps its window open.
        wait_until(|| dialog.can_close(), "end of the work").await;
        dialog.close();
        wait_until(|| !dialog.is_mapped(), "dialog").await;
    }

    /// Clicks a visible button with this label.
    #[track_caller]
    pub fn click_label(&self, label: &str) {
        find_where(self.win.upcast_ref(), &|b: &gtk::Button| {
            b.is_mapped() && b.label().as_deref() == Some(label)
        })
        .unwrap_or_else(|| panic!("no button {label:?}"))
        .emit_clicked();
    }

    /// Clicks a section in the sidebar.
    #[track_caller]
    pub fn open(&self, name: &str) -> OpenSection {
        self.open_page(name);
        let stack: gtk::Stack = find(self.win.upcast_ref()).expect("no section stack");
        assert_eq!(stack.visible_child_name().as_deref(), Some(name));
        let view = stack.visible_child().unwrap();
        let pages: gtk::Stack = find(&view).expect("no pages");
        // Under the pages: the problem line, then the progress line.
        let problem = pages
            .next_sibling()
            .and_downcast::<gtk::Revealer>()
            .unwrap();
        let updating = problem
            .next_sibling()
            .and_downcast::<gtk::Revealer>()
            .unwrap();
        // Only containers have actions, and a line for the failed ones.
        let failures = updating.next_sibling().and_downcast::<gtk::Revealer>();
        let usage = failures
            .as_ref()
            .and_then(|f| f.next_sibling())
            .and_downcast::<gtk::Box>();
        OpenSection {
            failures,
            usage,
            pages,
            problem,
            updating,
        }
    }

    /// The button with this tooltip in the table, for example "Stop web".
    pub fn button(&self, tooltip: &str) -> Option<gtk::Button> {
        find_where(self.win.upcast_ref(), &|button: &gtk::Button| {
            button.is_mapped() && button.tooltip_text().as_deref() == Some(tooltip)
        })
    }

    /// Chooses an item from the menu of a row in the table.
    #[track_caller]
    pub fn choose(&self, name: &str, action: &str) {
        let tooltip = format!("More for {name}");
        let menu = find_where(self.win.upcast_ref(), &|menu: &gtk::MenuButton| {
            menu.is_mapped() && menu.tooltip_text().as_deref() == Some(&tooltip)
        });
        let menu = menu.unwrap_or_else(|| panic!("no menu for {name:?}"));
        gtk::prelude::WidgetExt::activate_action(&menu, &format!("row.{action}"), None).unwrap();
    }

    /// Moves the pointer onto the row with this text, or away from it.
    #[track_caller]
    pub fn hover(&self, text: &str, inside: bool) {
        let label = find_where(self.win.upcast_ref(), &|label: &gtk::Label| {
            label.is_mapped() && label.label() == text
        });
        let cell = label.and_then(|l| l.parent()).expect("no such row");
        let motion = cell
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .find_map(|c| c.downcast::<gtk::EventControllerMotion>().ok())
            .expect("the cell does not watch the pointer");
        if inside {
            motion.emit_by_name::<()>("enter", &[&1.0_f64, &1.0_f64]);
        } else {
            motion.emit_by_name::<()>("leave", &[]);
        }
    }

    /// Number of containers in trouble in the sidebar.
    pub fn badge(&self) -> Option<String> {
        let row = self.sidebar_row("Containers").child()?;
        let badge = row.last_child().and_downcast::<gtk::Label>()?;
        badge.is_visible().then(|| badge.label().into())
    }

    /// Text above the sections about what went wrong with containers.
    pub fn incidents(&self) -> Option<String> {
        let stack: gtk::Stack = find(self.win.upcast_ref()).unwrap();
        let bar = stack
            .prev_sibling()
            .and_downcast::<gtk::Revealer>()
            .unwrap();
        let label: gtk::Label = find(bar.upcast_ref()).unwrap();
        bar.reveals_child().then(|| label.label().into())
    }

    /// Heading of the open question, if there is one.
    pub fn question(&self) -> Option<String> {
        let dialog = self.win.visible_dialog()?.downcast::<adw::AlertDialog>();
        let dialog = dialog.expect("the open dialog is not a question");
        // The dialog counts as mapped some time before its first frame, and only that one
        // brings its text and its buttons.
        let is_drawn = |label: &gtk::Label| label.is_mapped();
        find_where(dialog.upcast_ref(), &is_drawn)?;
        dialog.heading().map(Into::into)
    }

    /// Presses a button of the open question and waits until it closes.
    pub async fn answer(&self, label: &str) {
        let dialog = self.win.visible_dialog().expect("no question is open");
        let fits = |b: &gtk::Button| b.is_mapped() && b.label().as_deref() == Some(label);
        let button = || find_where(dialog.upcast_ref(), &fits);
        // The question is open before its first frame, and a covered window waits for one.
        wait_until(|| button().is_some(), label).await;
        button().unwrap().emit_clicked();
        wait_until(|| !dialog.is_mapped(), "question").await;
    }

    /// Clicks a button in the table.
    #[track_caller]
    pub fn click(&self, tooltip: &str) {
        let button = self.button(tooltip);
        button
            .unwrap_or_else(|| panic!("no button {tooltip:?}"))
            .emit_clicked();
    }

    pub fn open_settings(&self) {
        self.open_page("Settings");
    }

    pub fn open_help(&self) {
        self.open_page("Help");
    }

    /// Fills a field of the open form.
    #[track_caller]
    pub fn fill(&self, title: &str, text: &str) {
        let form = self.win.visible_dialog().expect("no form is open");
        let fits = |row: &adw::PreferencesRow| row.title() == title;
        let row = find_where(form.upcast_ref(), &fits).unwrap_or_else(|| panic!("no {title:?}"));
        row.dynamic_cast::<gtk::Editable>().unwrap().set_text(text);
    }

    /// Presses a button of the open form.
    #[track_caller]
    pub fn press(&self, label: &str) {
        let form = self.win.visible_dialog().expect("no form is open");
        let fits = |b: &gtk::Button| b.label().as_deref() == Some(label);
        find_where(form.upcast_ref(), &fits)
            .unwrap_or_else(|| panic!("no {label:?}"))
            .emit_clicked();
    }

    /// Whether this text is on the screen, forms included.
    pub fn sees(&self, text: &str) -> bool {
        find_where(self.win.upcast_ref(), &|label: &gtk::Label| {
            label.is_mapped() && label.label().contains(text)
        })
        .is_some()
    }

    /// Whether the open text of several lines contains this.
    pub fn sees_text(&self, text: &str) -> bool {
        let fits = |view: &gtk::TextView| {
            let buffer = view.buffer();
            let all = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
            view.is_mapped() && all.contains(text)
        };
        find_where(self.win.upcast_ref(), &fits).is_some()
    }

    /// Sets a check mark.
    #[track_caller]
    pub fn check(&self, tooltip: &str) {
        let mark = find_where(self.win.upcast_ref(), &|mark: &gtk::CheckButton| {
            mark.is_mapped() && mark.tooltip_text().as_deref() == Some(tooltip)
        });
        mark.unwrap_or_else(|| panic!("no check mark {tooltip:?}"))
            .set_active(true);
    }

    /// The line above every section about the shared folder.
    pub fn banner(&self) -> Option<String> {
        let banner = find_where(self.win.upcast_ref(), &|banner: &adw::Banner| {
            banner.is_revealed()
        });
        banner.map(|banner| banner.title().into())
    }

    /// Sets the number of a row.
    #[track_caller]
    pub fn spin(&self, title: &str, value: f64) {
        let row = find_where(self.win.upcast_ref(), &|row: &adw::SpinRow| {
            row.is_mapped() && row.title() == title
        });
        row.unwrap_or_else(|| panic!("no number {title:?}"))
            .set_value(value);
    }

    /// Changes a switch that stands alone.
    #[track_caller]
    pub fn toggle(&self, tooltip: &str) {
        let switch = find_where(self.win.upcast_ref(), &|switch: &gtk::Switch| {
            switch.is_mapped() && switch.tooltip_text().as_deref() == Some(tooltip)
        });
        let switch = switch.unwrap_or_else(|| panic!("no switch {tooltip:?}"));
        switch.set_active(!switch.is_active());
    }

    /// Chooses from the list of a row.
    #[track_caller]
    pub fn select(&self, title: &str, choice: &str) {
        let row = find_where(self.win.upcast_ref(), &|row: &adw::ComboRow| {
            row.is_mapped() && row.title() == title
        });
        let row = row.unwrap_or_else(|| panic!("no row {title:?}"));
        let model = row.model().and_downcast::<gtk::StringList>().unwrap();
        let place = (0..model.n_items()).find(|i| model.string(*i).as_deref() == Some(choice));
        row.set_selected(place.unwrap_or_else(|| panic!("no choice {choice:?}")));
    }

    /// A list that stands alone.
    pub fn list(&self, tooltip: &str) -> Option<gtk::DropDown> {
        find_where(self.win.upcast_ref(), &|list: &gtk::DropDown| {
            list.is_mapped() && list.tooltip_text().as_deref() == Some(tooltip)
        })
    }

    /// Chooses from such a list.
    #[track_caller]
    pub fn pick(&self, tooltip: &str, choice: &str) {
        let list = self.list(tooltip);
        let list = list.unwrap_or_else(|| panic!("no list {tooltip:?}"));
        let model = list.model().and_downcast::<gtk::StringList>().unwrap();
        let place = (0..model.n_items()).find(|i| model.string(*i).as_deref() == Some(choice));
        list.set_selected(place.unwrap_or_else(|| panic!("no choice {choice:?}")));
    }

    /// Turns the switch of a row.
    pub fn switch(&self, title: &str, on: bool) {
        let row = find_where(self.win.upcast_ref(), &|row: &adw::SwitchRow| {
            row.is_mapped() && row.title() == title
        });
        row.unwrap_or_else(|| panic!("no switch {title:?}"))
            .set_active(on);
    }

    pub fn refresh(&self) {
        gtk::prelude::WidgetExt::activate_action(&self.win, "win.refresh", None).unwrap();
    }
}

pub struct OpenSection {
    pages: gtk::Stack,
    problem: gtk::Revealer,
    updating: gtk::Revealer,
    failures: Option<gtk::Revealer>,
    usage: Option<gtk::Box>,
}

impl OpenSection {
    pub fn page(&self) -> String {
        self.pages.visible_child_name().unwrap().into()
    }

    pub fn is_updating(&self) -> bool {
        self.updating.reveals_child()
    }

    pub fn problem(&self) -> Option<String> {
        let label: gtk::Label = find(self.problem.upcast_ref()).unwrap();
        self.problem.reveals_child().then(|| label.label().into())
    }

    /// The line about resources: its title and text.
    pub fn usage(&self) -> (String, String) {
        let name = self.usage.as_ref().unwrap().first_child();
        let name = name.and_downcast::<gtk::Label>().unwrap();
        let text = name.next_sibling().and_downcast::<gtk::Label>().unwrap();
        (name.label().into(), text.label().into())
    }

    /// The line about failed actions.
    pub fn failures(&self) -> Option<String> {
        let line = self.failures.as_ref()?;
        let label: gtk::Label = find(line.upcast_ref()).unwrap();
        line.reveals_child().then(|| label.label().into())
    }

    /// Text of the page that replaces the table when there is nothing to show.
    pub fn error_page(&self) -> String {
        let page = self
            .pages
            .child_by_name("error")
            .and_downcast::<adw::StatusPage>();
        page.unwrap().description().unwrap_or_default().into()
    }

    pub fn rows(&self) -> u32 {
        let table: gtk::ColumnView = find(&self.pages.child_by_name("table").unwrap()).unwrap();
        table.model().unwrap().n_items()
    }
}

/// What the real Docker says.
pub fn docker(arguments: &[&str]) -> String {
    let output = Command::new("docker").args(arguments).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

pub async fn pause(milliseconds: u64) {
    glib::timeout_future(Duration::from_millis(milliseconds)).await;
}

pub async fn wait_until(ready: impl Fn() -> bool, name: &str) {
    for _ in 0..300 {
        if ready() {
            return;
        }
        pause(100).await;
    }
    panic!(
        "{name}: Docker did not answer within 30 seconds. On the screen:\n{}",
        everything()
    );
}

/// First widget of the given type, depth first.
pub fn find<W: IsA<gtk::Widget>>(root: &gtk::Widget) -> Option<W> {
    find_where(root, &|_| true)
}

pub fn find_where<W: IsA<gtk::Widget>>(root: &gtk::Widget, fits: &dyn Fn(&W) -> bool) -> Option<W> {
    if let Some(found) = root.downcast_ref::<W>().filter(|w| fits(w)) {
        return Some(found.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find_where(&widget, fits) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

/// Saves a picture if GUI_SNAPSHOT names a directory.
pub fn snapshot(win: &adw::ApplicationWindow, name: &str) {
    let Ok(dir) = std::env::var("GUI_SNAPSHOT") else {
        return;
    };
    std::fs::create_dir_all(&dir).expect("cannot make the directory for pictures");
    let path = format!("{dir}/{}.png", name.to_lowercase());
    let (w, h) = (f64::from(win.width()), f64::from(win.height()));
    let snap = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(win)).snapshot(&snap, w, h);
    // Nothing is drawn while the window is covered or the screen is off; a picture is
    // only for people, so the test goes on.
    let Some(node) = snap.to_node() else {
        eprintln!("no picture of {name}");
        return;
    };
    let renderer = win.renderer().expect("the window has no renderer");
    renderer
        .render_texture(node, None)
        .save_to_png(path)
        .expect("cannot save the picture");
}
