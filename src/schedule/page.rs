//! The Schedule section: the tasks, when they come next, and how they went.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::runner::{Outcome, forget_outcome, last_outcome};
use super::units::{Clock, next_times, runs_without_sign_in};
use super::{Schedule, Task, task_dialog};
use crate::ui::job::{self, Job};
use crate::ui::message_bar::MessageBar;
use crate::ui::{
    ask, icon_button, margins, message, now, on, on_async, plain_row, stack_of, wide_page,
};

pub struct SchedulePage {
    pub view: gtk::Box,
    schedule: Schedule,
    clock: Clock,
    config_dir: PathBuf,
    list: adw::Bin,
    /// That timers of the user need somebody to be signed in.
    hint: gtk::Label,
    bar: MessageBar,
}

impl SchedulePage {
    pub fn new(config_dir: PathBuf, clock: Clock) -> Rc<Self> {
        let hint = message();
        hint.set_visible(false);
        hint.add_css_class("dim-label");
        let page = Rc::new(Self {
            view: stack_of(0),
            schedule: Schedule::load(&config_dir),
            clock,
            config_dir,
            list: adw::Bin::new(),
            hint,
            bar: MessageBar::new(gtk::RevealerTransitionType::SlideUp),
        });
        let content = margins(stack_of(18), 24, 12);
        content.append(&page.list);
        content.append(&page.hint);
        page.view.append(&wide_page(&content));
        page.view.append(&page.bar.widget);
        page.bar.on_dismiss(on(&page, |page, _| page.bar.show(&[])));
        if let Some(problem) = page.schedule.problem() {
            page.fail(problem);
        } else {
            // This program may have moved since the timers were written.
            page.set_clock();
        }
        page
    }

    pub fn refresh(self: &Rc<Self>) {
        let page = self.clone();
        glib::spawn_future_local(async move {
            let next = next_times().await;
            page.show(&next);
            let is_limited = runs_without_sign_in().await == Some(false);
            page.hint
                .set_visible(is_limited && !page.schedule.tasks().is_empty());
            page.hint.set_label(
                "Tasks run only while you are signed in, also without this window. To run them \
                 always, enter once in a terminal: loginctl enable-linger",
            );
        });
    }

    /// The tasks of a renamed container follow it.
    pub fn renamed(self: &Rc<Self>, old: &str, new: &str) -> Result<(), String> {
        if self.schedule.rename(old, new)? {
            self.set_clock();
        }
        Ok(())
    }

    fn show(self: &Rc<Self>, next: &BTreeMap<String, i64>) {
        let add = gtk::Button::builder()
            .label("Add Task…")
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        add.connect_clicked(on_async(self, Self::add));
        let group = adw::PreferencesGroup::builder()
            .title("Schedule")
            .description("The system does these at their time, also while this window is closed")
            .header_suffix(&add)
            .build();
        let tasks = self.schedule.tasks();
        if tasks.is_empty() {
            let hint = "For example: clear the build cache every Sunday, stop a project in the \
                        evening, get the newest image every night.";
            group.add(&plain_row("No Tasks Yet", hint));
        }
        for task in &tasks {
            let last = last_outcome(&self.config_dir, &task.id);
            group.add(&self.row(task, next.get(&task.id).copied(), last.as_ref()));
        }
        self.list.set_child(Some(&group));
    }

    fn row(
        self: &Rc<Self>,
        task: &Task,
        next: Option<i64>,
        last: Option<&Outcome>,
    ) -> adw::ActionRow {
        let mut lines = vec![task.when()];
        if let Some(next) = next.filter(|_| task.is_on) {
            lines[0] += &format!(" · next {}", moment(next));
        }
        if let Some(last) = last {
            let result = last.problem.as_deref().unwrap_or("done");
            lines.push(format!("Last time {}: {result}", moment(last.time)));
        }
        let title = task.title();
        let row = plain_row(&title, &lines.join("\n"));
        row.set_title_lines(0);
        if last.is_some_and(|last| last.problem.is_some()) {
            let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
            icon.add_css_class("error");
            row.add_prefix(&icon);
        }
        let run = icon_button("media-playback-start-symbolic", &format!("Do now: {title}"));
        let delete = icon_button("user-trash-symbolic", &format!("Delete task: {title}"));
        let switch = gtk::Switch::builder()
            .active(task.is_on)
            .valign(gtk::Align::Center)
            .tooltip_text(format!("On or off: {title}"))
            .build();
        let id = task.id.clone();
        run.connect_clicked(on(self, move |page, _| page.run_now(&id)));
        let id = task.id.clone();
        delete.connect_clicked(on(self, move |page, _| {
            glib::spawn_future_local(page.clone().delete(id.clone()));
        }));
        let id = task.id.clone();
        switch.connect_active_notify(on(self, move |page, switch: &gtk::Switch| {
            page.changed(page.schedule.switch(&id, switch.is_active()));
        }));
        row.add_suffix(&run);
        row.add_suffix(&delete);
        row.add_suffix(&switch);
        row
    }

    async fn add(self: Rc<Self>) {
        if let Some(task) = task_dialog::ask(&self.view).await {
            self.changed(self.schedule.add(task));
        }
    }

    async fn delete(self: Rc<Self>, id: String) {
        let Some(task) = self.schedule.get(&id) else {
            return;
        };
        let body = format!("{}. {}.", task.title(), task.when());
        if ask::confirm(&self.view, "Delete the task?", &body, "Delete").await {
            let result = self.schedule.remove(&id);
            if result.is_ok() {
                forget_outcome(&self.config_dir, &id);
            }
            self.changed(result);
        }
    }

    /// The same program and the same way as at its time, only with the output in a window.
    fn run_now(self: &Rc<Self>, id: &str) {
        let Some(task) = self.schedule.get(id) else {
            return;
        };
        let program = self.clock.program().to_string_lossy();
        let job = Job::new(task.title(), &[&program, "--run-task", id]);
        let page = self.clone();
        job::open(&self.view, job, move |_| page.refresh());
    }

    /// Something in the file has changed, or could not be changed.
    fn changed(self: &Rc<Self>, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.bar.show(&[]);
                self.set_clock();
            }
            Err(problem) => {
                self.fail(&problem);
                self.refresh();
            }
        }
    }

    fn set_clock(self: &Rc<Self>) {
        let page = self.clone();
        glib::spawn_future_local(async move {
            if let Err(problem) = page.clock.set(&page.schedule.tasks()).await {
                page.fail(&problem);
            }
            page.refresh();
        });
    }

    fn fail(&self, problem: &str) {
        self.bar.show(&[problem.to_owned()]);
    }
}

/// "today 23:00", or with the day of another date.
fn moment(time: i64) -> String {
    let at = |time| glib::DateTime::from_unix_local(time).ok();
    let (Some(then), Some(today)) = (at(time), at(now())) else {
        return "?".to_owned();
    };
    let is_today = (then.year(), then.day_of_year()) == (today.year(), today.day_of_year());
    // Names of days would come in the language of the system, the window is English.
    let form = if is_today {
        "today %H:%M"
    } else {
        "%Y-%m-%d %H:%M"
    };
    then.format(form).map(Into::into).unwrap_or_default()
}
