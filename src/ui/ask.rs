//! Questions in front of the window.

use adw::gtk;
use adw::prelude::*;

use crate::docker::names::Check;

/// Asks before something that hurts if it was a wrong click. Cancel is the default.
pub async fn confirm(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    verb: &str,
) -> bool {
    let look = adw::ResponseAppearance::Destructive;
    question(parent, heading, body, (verb, look)).await
}

/// Asks before something that only adds. Cancel is the default here too.
pub async fn offer(parent: &impl IsA<gtk::Widget>, heading: &str, body: &str, verb: &str) -> bool {
    let look = adw::ResponseAppearance::Suggested;
    question(parent, heading, body, (verb, look)).await
}

async fn question(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    (verb, look): (&str, adw::ResponseAppearance),
) -> bool {
    // A long name does not fit into the heading, so the whole one goes into the text.
    let short = shorten(heading);
    let body = if short == heading {
        body.to_owned()
    } else {
        format!("{heading}\n\n{body}")
    };
    let dialog = adw::AlertDialog::new(Some(&short), Some(&body));
    dialog.add_responses(&[("cancel", "Cancel"), ("yes", verb)]);
    dialog.set_response_appearance("yes", look);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.choose_future(Some(parent)).await == "yes"
}

/// Cuts the middle out of long words: "Delete 3f2a9c1be0…d9e2f731?".
fn shorten(text: &str) -> String {
    let word = |word: &str| {
        let letters: Vec<char> = word.chars().collect();
        if letters.len() <= 22 {
            return word.to_owned();
        }
        let head: String = letters[..10].iter().collect();
        let tail: String = letters[letters.len() - 9..].iter().collect();
        format!("{head}…{tail}")
    };
    text.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

/// Asks for one line of text. The button works only when `check` accepts the text.
pub async fn text(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    verb: &str,
    check: Check,
) -> Option<String> {
    new_text(parent, heading, body, verb, check, "").await
}

/// The same with a text to begin with, which has to be changed.
pub async fn new_text(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    verb: &str,
    check: Check,
    old: &str,
) -> Option<String> {
    let entry = gtk::Entry::builder()
        .activates_default(true)
        .text(old)
        .build();
    let hint = gtk::Label::builder()
        .wrap(true)
        .css_classes(["dim-label", "caption"])
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&entry);
    content.append(&hint);
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.set_extra_child(Some(&content));
    dialog.add_responses(&[("cancel", "Cancel"), ("yes", verb)]);
    dialog.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("yes"));
    dialog.set_close_response("cancel");
    dialog.set_response_enabled("yes", false);
    let (weak, old) = (dialog.downgrade(), old.to_owned());
    entry.connect_changed(move |entry| {
        let result = check(&entry.text());
        if let Some(dialog) = weak.upgrade() {
            let is_new = result.as_ref().is_ok_and(|text| *text != old);
            dialog.set_response_enabled("yes", is_new);
        }
        // Nobody is told off for an empty field.
        let empty = entry.text().trim().is_empty();
        hint.set_label(result.err().filter(|_| !empty).unwrap_or_default());
    });
    let answer = dialog.choose_future(Some(parent)).await;
    (answer == "yes")
        .then(|| check(&entry.text()).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_are_cut_in_the_middle() {
        assert_eq!(shorten("Delete web?"), "Delete web?");
        let long = "a".repeat(40);
        assert_eq!(shorten(&format!("Delete {long}?")).chars().count(), 27);
    }
}
