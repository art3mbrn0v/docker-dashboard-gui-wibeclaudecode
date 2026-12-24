//! One folder of this machine for data that several containers use. The Builder puts it into
//! a container with one click, and this part watches how full it is.
//!
//! The limit is a promise of the user to themselves: Docker cannot limit such a folder, so
//! nothing is stopped or deleted here, there is only a warning.

mod group;
mod measure;
mod scan;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use adw::gtk::{gio, glib};
use adw::prelude::*;

use crate::docker::units;
use crate::settings::Settings;
use crate::ui::job;
use crate::ui::turn::Turn;
use crate::ui::{clock, now, on};
use measure::{Measured, measure};

/// Reading every file is work for the disk, so it is not done often.
const PAUSE: Duration = Duration::from_secs(10 * 60);
const GIGABYTE: f64 = 1e9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Fine,
    Warning,
    Critical,
}

impl Level {
    fn of(share: f64) -> Self {
        match share {
            0.9.. => Self::Critical,
            0.8.. => Self::Warning,
            _ => Self::Fine,
        }
    }
}

type Notify = Box<dyn Fn(&str)>;

pub struct SharedFolder {
    settings: Rc<Settings>,
    /// Above every section, when the folder gets full.
    pub banner: adw::Banner,
    used: RefCell<Option<Measured>>,
    /// Time and result of the last scan.
    scanned: RefCell<Option<String>>,
    /// The level that the user knows about.
    told: Cell<Level>,
    notify: RefCell<Option<Notify>>,
    /// The part of the settings page about this folder.
    group: group::Group,
    turn: Turn,
}

impl SharedFolder {
    pub fn new(settings: Rc<Settings>) -> Rc<Self> {
        let folder = Rc::new(Self {
            group: group::Group::new(&settings),
            settings,
            banner: adw::Banner::builder().button_label("Open Folder").build(),
            used: RefCell::default(),
            scanned: RefCell::default(),
            told: Cell::new(Level::Fine),
            notify: RefCell::default(),
            turn: Turn::default(),
        });
        folder.group.connect(&folder);
        let open = on(&folder, |folder, banner: &adw::Banner| {
            folder.open(banner.upcast_ref());
        });
        folder.banner.connect_button_clicked(open);
        folder
    }

    /// Begins to watch. `notify` is called when the folder has become fuller than 80% and
    /// again at 90%.
    pub fn start(self: &Rc<Self>, notify: impl Fn(&str) + 'static) {
        self.notify.replace(Some(Box::new(notify)));
        self.refresh();
        let folder = Rc::downgrade(self);
        glib::timeout_add_local(PAUSE, move || match folder.upgrade() {
            Some(folder) => {
                folder.refresh();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }

    /// The part for the settings page.
    pub fn group(&self) -> &adw::PreferencesGroup {
        &self.group.widget
    }

    /// Measures again, if there is a folder.
    pub fn refresh(self: &Rc<Self>) {
        let turn = self.turn.next();
        let Some(path) = self.path() else {
            self.used.replace(None);
            self.show();
            return;
        };
        let folder = self.clone();
        glib::spawn_future_local(async move {
            let used = gio::spawn_blocking(move || measure(&path)).await;
            if turn.is_current() {
                folder.used.replace(used.ok());
                folder.show();
            }
        });
    }

    fn path(&self) -> Option<PathBuf> {
        let path = self.settings.get().shared_folder.clone();
        (!path.is_empty()).then(|| path.into())
    }

    fn show(&self) {
        let used = self.used.borrow();
        let limit = self.settings.get().shared_limit;
        let scanned = self.scanned.borrow();
        self.group
            .show(self.path().as_deref(), used.as_ref(), scanned.as_deref());
        let share = used.as_ref().map_or(0.0, |used| {
            used.bytes as f64 / (f64::from(limit) * GIGABYTE)
        });
        let level = Level::of(share);
        let text = used.as_ref().map(|used| message(used, limit, share));
        let text = text.unwrap_or_default();
        self.banner.set_title(&glib::markup_escape_text(&text));
        self.banner.set_revealed(level > Level::Fine);
        if level == Level::Critical {
            self.banner.add_css_class("error");
        } else {
            self.banner.remove_css_class("error");
        }
        // Each level once, and again only after it was better in between.
        if level > self.told.replace(level)
            && let Some(notify) = &*self.notify.borrow()
        {
            notify(&text);
        }
    }

    /// Looks for harmful files. The answer stays in the settings until the next one.
    fn scan(self: &Rc<Self>) {
        if let Some(path) = self.path() {
            let folder = self.clone();
            job::open(&self.group.widget, scan::job(&path), move |result| {
                if folder.path().as_ref() == Some(&path) {
                    let result = format!("{}: {result}", clock(now()));
                    folder.scanned.replace(Some(result));
                    folder.show();
                }
            });
        }
    }

    fn open(&self, parent: &adw::gtk::Widget) {
        if let Some(path) = self.path() {
            let launcher = adw::gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
            let window = crate::ui::window_of(parent);
            launcher.launch(window.as_ref(), gio::Cancellable::NONE, |result| {
                if let Err(e) = result {
                    eprintln!("cannot open the shared folder: {e}");
                }
            });
        }
    }
}

fn message(used: &Measured, limit: u32, share: f64) -> String {
    let what = match share {
        1.0.. => "Critical: the shared folder is over its limit",
        0.9.. => "Critical: the shared folder is almost full",
        _ => "Warning: the shared folder is getting full",
    };
    let size = units::readable(used.bytes as f64);
    let percent = (share * 100.0).floor();
    format!("{what}: {size} of {limit}GB, {percent}%")
}

/// Whether a folder can be shared with containers, or why not.
fn check(folder: &Path, home: &Path) -> Result<String, &'static str> {
    // A container would see the keys and passwords of the user.
    if home.starts_with(folder) {
        return Err("This folder contains your whole home folder. Choose one of its own");
    }
    let path = folder
        .to_str()
        .ok_or("The name of this folder is not text")?;
    if path.contains(':') {
        return Err("Compose cannot use a folder with a colon in its name");
    }
    Ok(path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_begin_at_80_and_90_percent() {
        let used = |bytes| Measured {
            bytes,
            is_complete: true,
        };
        for (bytes, level, text) in [
            (7_999_999_999, Level::Fine, "getting full"),
            (
                8_000_000_000,
                Level::Warning,
                "getting full: 8.0GB of 10GB, 80%",
            ),
            (
                9_000_000_000,
                Level::Critical,
                "almost full: 9.0GB of 10GB, 90%",
            ),
            (
                12_000_000_000,
                Level::Critical,
                "over its limit: 12.0GB of 10GB, 120%",
            ),
        ] {
            let share = bytes as f64 / 1e10;
            assert_eq!(Level::of(share), level);
            let message = message(&used(bytes), 10, share);
            assert!(message.contains(text), "{message}");
        }
    }

    #[test]
    fn the_home_folder_is_not_shared() {
        let home = Path::new("/home/me");
        for wrong in ["/", "/home", "/home/me", "/data/a:b"] {
            assert!(check(Path::new(wrong), home).is_err(), "{wrong}");
        }
        assert_eq!(
            check(Path::new("/home/me/shared"), home).as_deref(),
            Ok("/home/me/shared")
        );
    }
}
