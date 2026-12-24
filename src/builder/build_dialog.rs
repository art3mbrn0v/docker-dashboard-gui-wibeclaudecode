//! Asks which images of a Dockerfile to build, and what to call them.

use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;

use super::dockerfile::Stage;
use crate::docker::names::check_image;
use crate::ui::{ask, boxed_list};

/// What to build: the stage, unless it is the whole file, and the name of the image.
pub type Target = (Option<String>, String);

/// `folder` gives the beginning of the names. An empty answer means Cancel.
pub async fn ask(parent: &impl IsA<gtk::Widget>, stages: &[Stage], folder: &str) -> Vec<Target> {
    let named: Vec<&Stage> = stages.iter().filter(|stage| stage.name.is_some()).collect();
    if named.len() < 2 {
        let hint = "A name for the new image, for example app:1.0";
        let name = ask::text(parent, "Build an Image", hint, "Build", check_image);
        return name.await.map(|name| (None, name)).into_iter().collect();
    }
    let list = boxed_list();
    let mut rows = Vec::new();
    for stage in named {
        let name = stage.name.as_deref().unwrap_or_default();
        let row = adw::EntryRow::builder().use_markup(false).build();
        row.set_title(name);
        row.set_text(&format!("{}:latest", suggested_name(folder, name)));
        let choice = gtk::CheckButton::builder()
            .tooltip_text(format!("Build {name}"))
            .valign(gtk::Align::Center)
            // What others build on is needed only by them.
            .active(!stage.is_used)
            .build();
        row.add_prefix(&choice);
        list.append(&row);
        rows.push((name.to_owned(), choice, row));
    }
    let dialog = adw::AlertDialog::new(
        Some("Build Images"),
        Some("Which images of this file to build, and their names"),
    );
    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[("cancel", "Cancel"), ("yes", "Build")]);
    dialog.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("yes"));
    dialog.set_close_response("cancel");
    let rows = Rc::new(rows);
    let update = {
        let (dialog, rows) = (dialog.downgrade(), Rc::downgrade(&rows));
        move || {
            if let (Some(dialog), Some(rows)) = (dialog.upgrade(), rows.upgrade()) {
                let mut chosen = rows.iter().filter(|(_, choice, _)| choice.is_active());
                let is_any = chosen.clone().next().is_some();
                let are_right = chosen.all(|(_, _, row)| check_image(&row.text()).is_ok());
                dialog.set_response_enabled("yes", is_any && are_right);
            }
        }
    };
    for (_, choice, row) in &*rows {
        let (on_choice, on_text) = (update.clone(), update.clone());
        choice.connect_toggled(move |_| on_choice());
        row.connect_changed(move |_| on_text());
    }
    if dialog.choose_future(Some(parent)).await != "yes" {
        return Vec::new();
    }
    let chosen = rows.iter().filter(|(_, choice, _)| choice.is_active());
    chosen
        .filter_map(|(stage, _, row)| Some((Some(stage.clone()), check_image(&row.text()).ok()?)))
        .collect()
}

/// "My App" and "web" give "my-app-web". Names of images have only small letters.
fn suggested_name(folder: &str, stage: &str) -> String {
    let name = format!("{folder}-{stage}").to_lowercase();
    let words = name.split(|c: char| !c.is_ascii_alphanumeric());
    words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_names_are_allowed() {
        assert_eq!(suggested_name("My App", "web"), "my-app-web");
        assert_eq!(suggested_name("", "Web_1"), "web-1");
        assert!(check_image(&suggested_name("--x", "y")).is_ok());
    }
}
