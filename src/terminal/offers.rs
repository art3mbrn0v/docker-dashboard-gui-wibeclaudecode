//! What can be typed next, to be chosen with a click.

use std::path::Path;
use std::time::Duration;

use super::explain::{Next, Reading, describe};
use super::line::{OpenWord, is_plain};
use super::manual::Choice;
use crate::docker::command::{self, Setup};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub text: String,
    pub about: String,
    /// What is still to be typed.
    pub rest: String,
}

/// Late suggestions are of no use.
const PATIENCE: Duration = Duration::from_secs(3);

/// The heading for the offers, and the offers. `folder` is the one the shell is in.
pub async fn offers(
    reading: &Reading,
    open: &OpenWord,
    folder: Option<&Path>,
) -> (String, Vec<Offer>) {
    if open.is_quoted {
        return (String::new(), Vec::new());
    }
    if open.text.starts_with('-') && reading.takes_options() {
        return ("Options".to_owned(), options(reading, &open.text));
    }
    let (title, place) = match reading.next() {
        Next::Command => {
            let commands = reading.manual.commands.iter();
            let offers = commands
                .filter_map(|(name, about)| offer(&open.text, name, name, about))
                .collect();
            return ("Commands".to_owned(), offers);
        }
        Next::Value(choice) => (format!("Value of --{}", choice.long), None),
        Next::Place(place) => (describe(&place).to_owned(), Some(place)),
        Next::Inside => return ("Any program in the container".to_owned(), Vec::new()),
        Next::Nothing => return (String::new(), Vec::new()),
    };
    let Some(question) = question(reading, open) else {
        return (title, Vec::new());
    };
    let setup = Setup {
        folder,
        ..Setup::default()
    };
    let answer = command::run_with(&question, setup, PATIENCE).await;
    let mut names = names(&answer.text, &open.text);
    // Docker offers the same image for every place, also when it has been typed already.
    if place.is_some() {
        names.retain(|offer| !reading.arguments.contains(&offer.text));
    }
    (title, names)
}

/// Asks Docker the way the shells do for their Tab key. Nothing is run by that. Nothing if
/// Docker should not be asked: another machine would have to answer, or a secret would
/// become visible in the list of processes.
fn question(reading: &Reading, open: &OpenWord) -> Option<Vec<String>> {
    let is_private = reading.path == ["login"] || open.text.contains('=');
    if reading.goes_elsewhere || is_private {
        return None;
    }
    let mut question = vec!["docker".to_owned(), "__complete".to_owned()];
    question.extend(reading.question.iter().cloned());
    if let Next::Value(choice) = reading.next() {
        question.push(format!("--{}", choice.long));
    }
    question.push(open.text.clone());
    Some(question)
}

/// Lines like "web<Tab>description", then ":4" with hints for the shell.
fn names(answer: &str, open: &str) -> Vec<Offer> {
    let lines = answer.lines().take_while(|line| !line.starts_with(':'));
    lines
        .filter_map(|line| {
            let (name, about) = line.split_once('\t').unwrap_or((line, ""));
            offer(open, name, name, about)
        })
        .collect()
}

fn options(reading: &Reading, open: &str) -> Vec<Offer> {
    let options = reading.manual.options.iter();
    options
        .filter_map(|choice| {
            offer(
                open,
                &format!("--{}", choice.long),
                &title(choice),
                &choice.about,
            )
        })
        .collect()
}

/// "-p, --publish list"
fn title(choice: &Choice) -> String {
    let short = choice.short.map(|letter| format!("-{letter}, "));
    let value = choice.value.as_ref().map(|kind| format!(" {kind}"));
    format!(
        "{}--{}{}",
        short.unwrap_or_default(),
        choice.long,
        value.unwrap_or_default()
    )
}

/// Nothing if the word does not go on like that, or if a shell could understand it as
/// something else.
fn offer(open: &str, word: &str, text: &str, about: &str) -> Option<Offer> {
    let rest = word.strip_prefix(open).filter(|rest| !rest.is_empty())?;
    is_plain(word).then(|| Offer {
        text: text.to_owned(),
        about: about.to_owned(),
        rest: format!("{rest} "),
    })
}

#[cfg(test)]
mod tests {
    use adw::glib;

    use super::*;
    use crate::terminal::explain::tests::read;

    fn word(text: &str) -> OpenWord {
        OpenWord {
            text: text.to_owned(),
            is_quoted: false,
        }
    }

    /// Only for what needs no answer of Docker.
    fn offered(command: &str, open: &str) -> (String, Vec<(String, String)>) {
        let reading = read(command);
        let open = word(open);
        let answer = offers(&reading, &open, None);
        let (title, offers) = glib::MainContext::new().block_on(answer);
        let pair = |offer: Offer| (offer.text, offer.rest);
        (title, offers.into_iter().map(pair).collect())
    }

    #[test]
    fn commands_and_options_go_on_from_what_is_typed() {
        let (title, offers) = offered("", "p");
        assert_eq!(title, "Commands");
        assert_eq!(
            offers,
            [("ps".into(), "s ".into()), ("pull".into(), "ull ".into())]
        );
        let (title, offers) = offered("run", "--p");
        assert_eq!(title, "Options");
        assert_eq!(
            offers,
            [
                ("--privileged".into(), "rivileged ".into()),
                ("-p, --publish list".into(), "ublish ".into()),
            ]
        );
        assert_eq!(offered("run", "-").1.len(), 11);
        assert!(offered("run nginx", "-").1.is_empty());
    }

    #[test]
    fn docker_is_asked_the_way_the_shells_do() {
        let question = |command: &str, open: &str| {
            question(&read(command), &word(open)).map(|words| words[2..].join(" "))
        };
        assert_eq!(question("run", "ng").unwrap(), "run ng");
        assert_eq!(question("run -d --name", "").unwrap(), "run --name ");
        assert_eq!(question("run -e", "PASSWORD=secret"), None);
        assert_eq!(question("login --password", "secret"), None);
        assert_eq!(question("-H ssh://host stop", ""), None);
    }

    #[test]
    fn only_harmless_names_are_offered() {
        let answer = "web\nweb-2\tnginx\nwe;reboot\nother\n:4\nCompletion ended\n";
        let offers = names(answer, "we");
        let rests: Vec<&str> = offers.iter().map(|offer| offer.rest.as_str()).collect();
        assert_eq!(rests, ["b ", "b-2 "]);
        assert_eq!(offers[1].about, "nginx");
    }
}
