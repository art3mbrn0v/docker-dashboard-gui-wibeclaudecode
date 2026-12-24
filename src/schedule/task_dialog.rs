//! Asks what to do and when.

use std::collections::BTreeSet;

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::{DAYS, Repeat, Target, Task, Work};
use crate::docker::{self, names::check_name};
use crate::ui::boxed_list;

const WORK: [(Work, &str); 5] = [
    (Work::ClearCache, "Clear the Build Cache"),
    (Work::Start, "Start"),
    (Work::Stop, "Stop"),
    (Work::Restart, "Restart"),
    (Work::Renew, "Get the Newest Image"),
];

/// Choices before the days of the week.
const REPEATS: [&str; 3] = ["Every Day", "Every Hour", "Once, at the Next Such Time"];

/// `None` if the user has cancelled.
pub async fn ask(parent: &impl IsA<gtk::Widget>) -> Option<Task> {
    let containers = docker::containers().await.rows;
    let projects: BTreeSet<&str> = containers.iter().map(|c| c.project.as_str()).collect();
    let projects = projects.into_iter().filter(|name| !name.is_empty());
    let mut targets: Vec<Target> = projects.map(|p| Target::Project(p.to_owned())).collect();
    targets.extend(containers.iter().map(|c| Target::Container(c.name.clone())));

    // Such a label did not come from Compose, and no task could be made for it.
    targets.retain(|target| check_name(target.name()).is_ok());

    let titles: Vec<&str> = WORK.iter().map(|(_, title)| *title).collect();
    let work = choice("What", &titles);
    let titles: Vec<String> = targets.iter().map(Target::describe).collect();
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    let target = choice("Container or Project", &titles);
    target.set_visible(false);
    let days = DAYS.map(|day| format!("Every {day}"));
    let days = days.iter().map(String::as_str);
    let titles: Vec<&str> = REPEATS.into_iter().chain(days).collect();
    let repeat = choice("When", &titles);
    let time = adw::EntryRow::builder().title("Time").text("03:00").build();
    let list = boxed_list();
    list.append(&work);
    list.append(&target);
    list.append(&repeat);
    list.append(&time);
    let hint = gtk::Label::builder()
        .wrap(true)
        .css_classes(["dim-label", "caption"])
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&list);
    content.append(&hint);

    let dialog = adw::AlertDialog::new(Some("New Task"), None);
    dialog.set_extra_child(Some(&content));
    dialog.add_responses(&[("cancel", "Cancel"), ("yes", "Add")]);
    dialog.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("yes"));
    dialog.set_close_response("cancel");
    let update = {
        let has_targets = !targets.is_empty();
        let (dialog, work, target) = (dialog.downgrade(), work.clone(), target.clone());
        let (time, hint) = (time.clone(), hint.clone());
        move || {
            let chosen = work_of(&work);
            let needs_target = chosen != Work::ClearCache;
            target.set_visible(needs_target);
            hint.set_label(match chosen {
                Work::ClearCache => "Images, containers and volumes stay.",
                Work::Start => "",
                Work::Stop | Work::Restart => "A protected container is left alone.",
                Work::Renew => {
                    "Pulls the images and makes the containers again if there is a newer one. \
                     Works for containers made by Compose. Volumes stay, and protected \
                     containers are left alone."
                }
            });
            if let Some(dialog) = dialog.upgrade() {
                let is_ready = parse_time(&time.text()).is_some() && (has_targets || !needs_target);
                dialog.set_response_enabled("yes", is_ready);
            }
        }
    };
    update();
    let again = update.clone();
    work.connect_selected_notify(move |_| again());
    time.connect_changed(move |_| update());

    if dialog.choose_future(Some(parent)).await != "yes" {
        return None;
    }
    let (hour, minute) = parse_time(&time.text())?;
    let work = work_of(&work);
    let target = targets.into_iter().nth(target.selected() as usize);
    Some(Task {
        id: new_id(),
        target: target.filter(|_| work != Work::ClearCache),
        work,
        repeat: match repeat.selected() as usize {
            0 => Repeat::Day,
            1 => Repeat::Hour,
            2 => Repeat::Once(next_date(hour, minute)?),
            day => Repeat::Week(day - REPEATS.len()),
        },
        hour,
        minute,
        is_on: true,
    })
}

fn choice(title: &str, titles: &[&str]) -> adw::ComboRow {
    adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(titles))
        .build()
}

fn work_of(row: &adw::ComboRow) -> Work {
    WORK.get(row.selected() as usize)
        .map_or(Work::ClearCache, |(work, _)| *work)
}

/// "7:05" and "07:05".
fn parse_time(text: &str) -> Option<(u8, u8)> {
    let (hour, minute) = text.trim().split_once(':')?;
    let number = |text: &str, limit: u8| {
        let is_plain = (1..=2).contains(&text.len()) && text.chars().all(|c| c.is_ascii_digit());
        text.parse().ok().filter(|n| is_plain && *n < limit)
    };
    Some((number(hour, 24)?, number(minute, 60)?))
}

/// Today if this time is still to come, otherwise tomorrow.
fn next_date(hour: u8, minute: u8) -> Option<String> {
    let now = glib::DateTime::now_local().ok()?;
    let is_over = (now.hour(), now.minute()) >= (i32::from(hour), i32::from(minute));
    let day = now.add_days(i32::from(is_over)).ok()?;
    day.format("%Y-%m-%d").ok().map(Into::into)
}

/// Eight letters and digits are enough for a handful of tasks.
fn new_id() -> String {
    glib::uuid_string_random().chars().take(8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_read_or_refused() {
        assert_eq!(parse_time(" 7:05 "), Some((7, 5)));
        assert_eq!(parse_time("23:59"), Some((23, 59)));
        for wrong in ["", "7", "24:00", "1:60", "+1:00", "1:000", "a:b", "1:2:3"] {
            assert_eq!(parse_time(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn once_is_today_or_tomorrow() {
        let now = glib::DateTime::now_local().unwrap();
        let past = next_date(now.hour() as u8, now.minute() as u8).unwrap();
        assert!(past > now.format("%Y-%m-%d").unwrap());
        assert_eq!(past.len(), 10);
        assert!(new_id().chars().all(|c| c.is_ascii_hexdigit()));
    }
}
