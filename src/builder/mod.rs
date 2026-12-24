//! The Builder section: a compose file or a Dockerfile as a form, with its text beside it.
//! The text is what counts; the form only makes changes in it.

mod build_dialog;
mod companions;
mod compose;
mod compose_form;
mod connect;
mod dockerfile;
mod dockerfile_form;
mod entries_form;
mod file;
mod known;
mod later;
mod source;
mod stacks;
mod start_page;
mod yaml;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use adw::gtk::{self, gdk, glib};
use adw::prelude::*;

use compose_form::ComposeForm;
use dockerfile_form::DockerfileForm;
use source::{Source, text_of};
use stacks::Stack;

use crate::docker::preview::{Preview, preview};
use crate::docker::projects;
use crate::settings::Settings;
use crate::settings::protection::Protection;
use crate::ui::job::{self, Job};
use crate::ui::turn::Turn;
use crate::ui::{ask, line, main_button, margins, message, on, on_async, scroll, stack_of};

/// A pause in typing after which the form follows the text and Docker checks it.
const TYPING: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Compose,
    Dockerfile,
}

impl Kind {
    fn of(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()) {
            Some("yml" | "yaml") => Self::Compose,
            _ => Self::Dockerfile,
        }
    }

    fn file_name(self) -> &'static str {
        match self {
            Self::Compose => "compose.yml",
            Self::Dockerfile => "Dockerfile",
        }
    }
}

pub struct Builder {
    pub view: gtk::Stack,
    projects: adw::Bin,
    file_name: gtk::Label,
    save: gtk::Button,
    run: gtk::Button,
    forms: gtk::Stack,
    compose: Rc<ComposeForm>,
    dockerfile: Rc<DockerfileForm>,
    editor: gtk::TextView,
    text: gtk::TextBuffer,
    status: gtk::Label,
    protection: Rc<Protection>,
    kind: Cell<Kind>,
    path: RefCell<Option<PathBuf>>,
    /// Marks the version on the disk that was read, to notice changes by others.
    version: RefCell<Option<glib::GString>>,
    saved: RefCell<String>,
    /// The ready-made stack that the text began with.
    stack: Cell<Option<&'static Stack>>,
    /// The user does not want the passwords and first files that this file needs.
    alone: Cell<bool>,
    /// Counts the changes of the text.
    turn: Turn,
}

impl Builder {
    pub fn new(protection: Rc<Protection>, settings: Rc<Settings>) -> Rc<Self> {
        let editor = gtk::TextView::builder()
            .monospace(true)
            .top_margin(12)
            .bottom_margin(12)
            .left_margin(12)
            .right_margin(12)
            .build();
        let text = editor.buffer();
        text.set_enable_undo(true);
        let file_name = gtk::Label::builder()
            .hexpand(true)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Start)
            .build();
        let builder = Rc::new(Self {
            view: gtk::Stack::new(),
            projects: adw::Bin::new(),
            file_name,
            save: gtk::Button::with_label("Save"),
            // A button made without a label would keep the narrow shape of an icon.
            run: main_button("Start…"),
            forms: gtk::Stack::builder().vhomogeneous(false).build(),
            compose: ComposeForm::new(&text, settings),
            dockerfile: DockerfileForm::new(&text),
            editor,
            text,
            status: margins(message(), 8, 12),
            protection,
            kind: Cell::new(Kind::Compose),
            path: RefCell::default(),
            version: RefCell::default(),
            saved: RefCell::default(),
            stack: Cell::new(None),
            alone: Cell::new(false),
            turn: Turn::default(),
        });
        builder.view.add_named(&builder.start_page(), Some("start"));
        builder
            .view
            .add_named(&builder.editor_page(), Some("editor"));
        builder.listen();
        builder
    }

    fn editor_page(self: &Rc<Self>) -> gtk::Box {
        let close = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text("Close this file")
            .build();
        let save_as = gtk::Button::with_label("Save As…");
        let check = gtk::Button::builder()
            .label("Check")
            .tooltip_text("Let Docker read the file without starting anything")
            .build();
        let bar = margins(line(6), 6, 12);
        bar.append(&close);
        bar.append(&self.file_name);
        bar.append(&check);
        bar.append(&save_as);
        bar.append(&self.save);
        bar.append(&self.run);
        self.save.set_tooltip_text(Some("Save (Ctrl+S)"));

        self.forms.add_named(&self.compose.widget, Some("compose"));
        self.forms
            .add_named(&self.dockerfile.widget, Some("dockerfile"));
        let forms = margins(self.forms.clone(), 12, 12);
        forms.set_margin_bottom(24);
        let form = scroll(&forms);
        form.set_width_request(360);
        let text = gtk::ScrolledWindow::builder()
            .width_request(240)
            .child(&self.editor)
            .build();
        let panes = gtk::Paned::builder()
            .start_child(&form)
            .end_child(&text)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .position(540)
            .vexpand(true)
            .build();
        let page = stack_of(0);
        page.append(&bar);
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        page.append(&panes);
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        page.append(&self.status);

        close.connect_clicked(on_async(self, Self::ask_and_close));
        check.connect_clicked(on(self, |builder, _| builder.check()));
        self.save
            .connect_clicked(on_async(self, Self::save_quietly));
        save_as.connect_clicked(on_async(self, async |builder: Rc<Self>| {
            builder.save_as().await;
        }));
        self.run.connect_clicked(on_async(self, Self::run));
        page
    }

    fn listen(self: &Rc<Self>) {
        self.text
            .connect_changed(on(self, |builder, _| builder.text_changed()));

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let text = self.text.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            // A tab character is an error in YAML.
            if key == gdk::Key::Tab && !state.contains(gdk::ModifierType::CONTROL_MASK) {
                text.delete_selection(true, true);
                text.insert_at_cursor("  ");
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.editor.add_controller(keys);

        let shortcut = gtk::ShortcutController::new();
        shortcut.set_scope(gtk::ShortcutScope::Managed);
        let save = on_async(self, Self::save_quietly);
        shortcut.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control>s"),
            Some(gtk::CallbackAction::new(move |widget, _| {
                save(widget);
                glib::Propagation::Stop
            })),
        ));
        self.view.add_controller(shortcut);
    }

    /// By hand or by the form. The form follows, and Docker checks the text, after a pause.
    fn text_changed(self: &Rc<Self>) {
        self.show_name();
        self.say("", "dim-label");
        let turn = self.turn.next();
        let builder = self.clone();
        glib::timeout_add_local_once(TYPING, move || {
            if !turn.is_current() {
                return;
            }
            if builder.source().is_outdated() {
                builder.fill_form();
            }
            // Checking a Dockerfile asks the registry about its image, so only on demand.
            if builder.kind.get() == Kind::Compose {
                builder.check();
            }
        });
    }

    fn source(&self) -> &Source {
        match self.kind.get() {
            Kind::Compose => &self.compose.source,
            Kind::Dockerfile => &self.dockerfile.source,
        }
    }

    fn is_open(&self) -> bool {
        self.view.visible_child_name().as_deref() == Some("editor")
    }

    pub fn is_modified(&self) -> bool {
        // What was typed in the form a moment ago gets into the text.
        self.source().later.flush();
        self.is_open() && text_of(&self.text) != *self.saved.borrow()
    }

    /// Asks if there is something to lose.
    pub async fn may_discard(&self) -> bool {
        !self.is_modified()
            || ask::confirm(
                &self.view,
                "Discard the changes?",
                "The file in the Builder has not been saved.",
                "Discard",
            )
            .await
    }

    fn start(self: &Rc<Self>, kind: Kind, path: Option<PathBuf>, text: &str) {
        self.kind.set(kind);
        self.path.replace(path);
        self.version.replace(None);
        self.stack.set(None);
        self.alone.set(false);
        // Undo must not bring back the file that was open before.
        self.text.begin_irreversible_action();
        self.text.set_text(text);
        self.text.end_irreversible_action();
        self.text.place_cursor(&self.text.start_iter());
        self.saved.replace(text_of(&self.text));
        let (page, run, hint) = match kind {
            Kind::Compose => (
                "compose",
                "Start…",
                "Save and start the containers of this file",
            ),
            Kind::Dockerfile => ("dockerfile", "Build…", "Save and build an image"),
        };
        self.run.set_label(run);
        self.run.set_tooltip_text(Some(hint));
        self.forms.set_visible_child_name(page);
        self.view.set_visible_child_name("editor");
        match kind {
            Kind::Compose => self.compose.reset(),
            Kind::Dockerfile => self.dockerfile.show(),
        }
        self.show_name();
    }

    async fn ask_and_close(self: Rc<Self>) {
        if self.may_discard().await {
            self.saved.replace(text_of(&self.text));
            self.view.set_visible_child_name("start");
        }
    }

    fn fill_form(&self) {
        match self.kind.get() {
            Kind::Compose => self.compose.show(),
            Kind::Dockerfile => self.dockerfile.show(),
        }
    }

    fn show_name(&self) {
        let name = match &*self.path.borrow() {
            Some(path) => path.display().to_string(),
            None => format!("New {}", self.kind.get().file_name()),
        };
        let changed = text_of(&self.text) != *self.saved.borrow();
        self.file_name
            .set_label(&format!("{name}{}", if changed { " •" } else { "" }));
        self.file_name.set_tooltip_text(Some(if changed {
            "Has changes that are not saved"
        } else {
            &name
        }));
    }

    fn say(&self, text: &str, class: &str) {
        self.status.set_label(text);
        self.status.set_css_classes(&[class]);
    }

    /// Lets Docker read the text as it is on the screen, saved or not.
    fn check(self: &Rc<Self>) {
        self.say("Docker is reading the file…", "dim-label");
        let builder = self.clone();
        let turn = self.turn.current();
        glib::spawn_future_local(async move {
            let text = text_of(&builder.text);
            let mut unset = Vec::new();
            let result = match builder.kind.get() {
                Kind::Compose => {
                    let folder = builder.folder();
                    unset = file::missing_secrets(&text, folder.as_deref()).await;
                    let folder = folder.unwrap_or_else(glib::home_dir);
                    let folder = folder.to_string_lossy();
                    projects::check_compose(&text, &folder, unset.is_empty()).await
                }
                Kind::Dockerfile => projects::check_dockerfile(&text).await,
            };
            if !turn.is_current() {
                return; // The text is already different.
            }
            match result {
                Ok(()) if unset.is_empty() => {
                    builder.say("Docker understands this file", "success");
                }
                Ok(()) => {
                    let names = unset.join(", ");
                    let text = format!(
                        "Docker understands this file. Still without a value: {names}. \
                         Saving offers to make them."
                    );
                    builder.say(&text, "dim-label");
                }
                Err(problem) => builder.say(&problem, "error"),
            }
        });
    }

    fn folder(&self) -> Option<PathBuf> {
        Some(self.path.borrow().as_ref()?.parent()?.to_owned())
    }

    async fn run(self: Rc<Self>) {
        if (self.is_modified() || self.path.borrow().is_none()) && !self.save().await {
            return;
        }
        let Some(path) = self.path.borrow().clone() else {
            return;
        };
        let file = path.to_string_lossy();
        let job = match self.kind.get() {
            Kind::Compose => {
                if !self.may_start(&file).await {
                    return;
                }
                let command = ["docker", "compose", "--file", &file, "up", "--detach"];
                Job::new("Starting".to_owned(), &command)
            }
            Kind::Dockerfile => {
                let folder = self.folder().unwrap_or_default();
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                let stages = self.dockerfile.stages();
                let folder = folder.to_string_lossy();
                let mut job: Option<Job> = None;
                for (stage, name) in build_dialog::ask(&self.view, &stages, &name).await {
                    let mut command = vec!["docker", "build", "--progress=plain", "--tag", &name];
                    if let Some(stage) = &stage {
                        command.extend(["--target", stage]);
                    }
                    command.extend(["--file", &file, &folder]);
                    job = Some(match job {
                        Some(job) => job.then(&command),
                        None => Job::new("Building".to_owned(), &command),
                    });
                }
                let Some(job) = job else {
                    return;
                };
                job
            }
        };
        job::open(&self.view, job.in_folder(self.folder()), |_| {});
    }

    /// Always asks, and names what is protected: Compose replaces changed containers.
    async fn may_start(&self, file: &str) -> bool {
        let Preview { containers, notes } = match preview(file).await {
            Ok(preview) => preview,
            Err(problem) => {
                self.say(&problem, "error");
                return false;
            }
        };
        let is_protected = |name: &String| self.protection.is_protected(name);
        let protected: Vec<String> = containers.into_iter().filter(is_protected).collect();
        let mut body = "Missing images are pulled. Containers whose settings have changed \
                        are replaced; their volumes stay."
            .to_owned();
        if !notes.is_empty() {
            body += &format!("\n\nWorth a look before:\n{}", notes.join("\n"));
        }
        if !protected.is_empty() {
            let names = protected.join(", ");
            body += &format!("\n\nProtected, and may be replaced: {names}");
        }
        ask::confirm(&self.view, "Start these containers?", &body, "Start").await
    }
}
