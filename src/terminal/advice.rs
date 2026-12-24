//! What the assistant says about a line of the terminal.

use std::path::Path;

use super::explain::{Next, Part, Reading};
use super::line::{Typed, docker_command};
use super::manual::{Library, Manual};
use super::offers::{Offer, offers};
use super::warnings::{Warning, warnings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advice {
    /// There is no `docker` in the line: common tasks can help.
    Start,
    /// Another program has the terminal.
    Busy,
    /// The program `docker` does not answer.
    NoDocker,
    /// Tasks and commands that fit to a search.
    Found(Vec<(String, String)>),
    Command(Explained),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explained {
    /// For example "docker compose up".
    pub command: String,
    pub about: String,
    pub warnings: Vec<Warning>,
    pub parts: Vec<Part>,
    /// What the offers are; empty if nothing has to follow.
    pub next: String,
    pub offers: Vec<Offer>,
    pub has_options: bool,
}

/// `folder` is the one the shell is in, `is_protected` tells it for a container.
pub async fn advise(
    library: &Library,
    line: &str,
    folder: Option<&Path>,
    is_protected: impl Fn(&str) -> bool,
) -> Advice {
    // Most lines need no answer of Docker.
    if docker_command(line, |_| true).is_none() {
        return Advice::Start;
    }
    let Some(mut reading) = Reading::new(library).await else {
        return Advice::NoDocker;
    };
    let Some(typed) = docker_command(line, |typed| makes_sense(typed, &reading.manual)) else {
        return Advice::Start;
    };
    for word in &typed.words {
        reading.take(library, word, false).await;
    }
    let (mut next, mut found, mut has_options) = (String::new(), Vec::new(), false);
    if let Some(open) = &typed.open {
        (next, found) = offers(&reading, open, folder).await;
        has_options = open.text.is_empty()
            && reading.takes_options()
            && !reading.path.is_empty()
            && reading.next() != Next::Command
            && !reading.manual.options.is_empty();
        if !open.text.is_empty() {
            reading.take(library, &open.text, true).await;
        }
    }
    let names = std::iter::once("docker").chain(reading.path.iter().map(String::as_str));
    Advice::Command(Explained {
        command: names.collect::<Vec<_>>().join(" "),
        about: reading.manual.about.clone(),
        warnings: warnings(&reading, is_protected),
        parts: reading.parts,
        next,
        offers: found,
        has_options,
    })
}

fn makes_sense(typed: &Typed, docker: &Manual) -> bool {
    let mut words = typed.words.iter();
    words.clone().all(|word| word.starts_with('-'))
        || words.any(|word| docker.command(word).is_some())
}

#[cfg(test)]
mod tests {
    use adw::glib;

    use super::*;
    use crate::terminal::explain::tests::library;

    fn explained(line: &str) -> Explained {
        let library = library();
        let advice = advise(&library, line, None, |_| false);
        match glib::MainContext::new().block_on(advice) {
            Advice::Command(explained) => explained,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn a_line_is_explained_while_it_is_typed() {
        let start = explained("me@host:~$ docker ");
        assert_eq!(
            (start.command.as_str(), start.next.as_str()),
            ("docker", "Commands")
        );
        assert_eq!(start.offers.len(), 7);

        let command = explained("$ docker run");
        assert_eq!(command.command, "docker run");
        assert_eq!(
            command.about,
            "Create and run a new container from an image"
        );
        assert!(command.offers.is_empty() && command.parts.is_empty());

        let option = explained("$ docker run --r");
        assert_eq!(option.offers[0].text, "--rm");
        assert!(option.parts.is_empty(), "--r may become a right one");

        let value = explained("$ docker run --name=we");
        assert_eq!(value.parts[0].text, "--name we");
        assert!(explained("$ docker run nginx -").offers.is_empty());
    }

    #[test]
    fn mistakes_and_finished_commands_are_explained_too() {
        let wrong = explained("$ docker rnu ");
        assert!(!wrong.parts[0].is_known && wrong.command == "docker");
        let done = explained("$ docker compose down -v; echo ");
        assert_eq!(done.command, "docker compose down");
        assert!(done.warnings[0].is_serious && done.next.is_empty());
    }

    #[test]
    fn other_lines_bring_the_common_tasks() {
        let library = library();
        for line in ["", "$ ls -l", "docker git:(main) "] {
            let advice = advise(&library, line, None, |_| false);
            assert_eq!(glib::MainContext::new().block_on(advice), Advice::Start);
        }
    }
}
