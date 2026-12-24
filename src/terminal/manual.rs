//! What `docker … --help` says, taken apart. The texts are Docker's own, so they always
//! fit the version that is installed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::docker::command;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manual {
    /// What stands after the command: "IMAGE", "COMMAND", "ARG".
    places: Vec<String>,
    /// The last place can be filled again and again.
    repeats: bool,
    pub about: String,
    pub options: Vec<Choice>,
    /// Name and description.
    pub commands: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub short: Option<char>,
    pub long: String,
    /// The kind of its value, like "string"; nothing for a switch.
    pub value: Option<String>,
    pub about: String,
}

impl Choice {
    /// Whether the next word belongs to it. A value in brackets needs a "=".
    pub fn takes_value(&self) -> bool {
        self.value.as_ref().is_some_and(|kind| !kind.contains("[="))
    }
}

enum Section {
    Usage,
    About,
    Options,
    Commands,
    Other,
}

impl Manual {
    /// For a command that did not answer.
    pub fn with_about(about: &str) -> Self {
        Self {
            about: about.to_owned(),
            ..Self::default()
        }
    }

    /// What the argument with this number is, counted from 0.
    pub fn place(&self, number: usize) -> Option<String> {
        let last = self.places.last().filter(|_| self.repeats);
        self.places.get(number).or(last).cloned()
    }

    /// Whether a program and its own options can follow.
    pub fn runs_program(&self) -> bool {
        self.places.iter().any(|place| place == "COMMAND")
    }

    pub fn option(&self, name: &str) -> Option<&Choice> {
        self.options.iter().find(|option| option.long == name)
    }

    pub fn short_option(&self, name: char) -> Option<&Choice> {
        self.options
            .iter()
            .find(|option| option.short == Some(name))
    }

    pub fn command(&self, name: &str) -> Option<&str> {
        let command = self.commands.iter().find(|(known, _)| known == name);
        command.map(|(_, about)| about.as_str())
    }

    /// Reads the text for `docker` with these words after it.
    pub fn parse(text: &str, path: &[String]) -> Self {
        let mut manual = Self::default();
        let mut section = Section::Other;
        for line in text.lines() {
            let words = line.trim();
            let is_heading = !line.starts_with(' ') && words.ends_with(':');
            if let Some(usage) = line.strip_prefix("Usage:") {
                section = Section::Usage;
                manual.set_usage(usage, path);
            } else if words.is_empty() {
                if matches!(section, Section::Usage) {
                    section = Section::About;
                } else if matches!(section, Section::About) && !manual.about.is_empty() {
                    section = Section::Other;
                }
            } else if is_heading && words.contains("Options") {
                section = Section::Options;
            } else if is_heading && words.contains("Commands") {
                section = Section::Commands;
            } else if is_heading {
                section = Section::Other;
            } else {
                match section {
                    // There are several ways to use it, so no place has one meaning.
                    Section::Usage => {
                        manual.places.clear();
                        manual.repeats = false;
                    }
                    Section::About => add(&mut manual.about, words),
                    Section::Options => manual.add_option(line),
                    Section::Commands => manual.add_command(line),
                    Section::Other => {}
                }
            }
        }
        manual
    }

    fn set_usage(&mut self, usage: &str, path: &[String]) {
        // "PATH | URL | -" is one place.
        let usage = usage.replace(" | ", "|");
        let mut words = usage.split_whitespace().skip(1).peekable();
        for name in path {
            words.next_if(|word| word == name);
        }
        for word in words.filter(|word| *word != "[OPTIONS]") {
            let place = word.trim_matches(['[', ']', '.']).to_owned();
            self.repeats = word.contains("...") || place == "SERVICES";
            // "VOLUME [VOLUME...]" is one place too.
            if self.places.last() != Some(&place) {
                self.places.push(place);
            }
        }
    }

    fn add_option(&mut self, line: &str) {
        let words = line.trim();
        // A description may go on with the name of another option, but further right.
        let start = if indent(line) <= 6 {
            option_start(words)
        } else {
            None
        };
        let Some((short, rest)) = start else {
            if let Some(last) = self.options.last_mut() {
                add(&mut last.about, words);
            }
            return;
        };
        let (long, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        // Two spaces stand before the description; one before the kind of the value.
        let (value, about) = match rest.split_once("  ") {
            Some((value, about)) => (value.trim(), about.trim()),
            None => (rest.trim(), ""),
        };
        self.options.push(Choice {
            short,
            long: long.to_owned(),
            value: (!value.is_empty()).then(|| value.to_owned()),
            about: about.to_owned(),
        });
    }

    fn add_command(&mut self, line: &str) {
        match line.trim().split_once("  ") {
            Some((name, about)) if indent(line) == 2 => {
                // A star marks a plugin.
                let name = name.trim_end_matches('*').to_owned();
                self.commands.push((name, about.trim().to_owned()));
            }
            _ => {
                if let Some((_, about)) = self.commands.last_mut() {
                    add(about, line.trim());
                }
            }
        }
    }
}

/// "-d, --detach  …" gives 'd' and "detach  …"; nothing for the rest of a description.
fn option_start(words: &str) -> Option<(Option<char>, &str)> {
    if let Some(rest) = words.strip_prefix("--") {
        return rest
            .starts_with(char::is_alphanumeric)
            .then_some((None, rest));
    }
    let (short, rest) = words.strip_prefix('-')?.split_once(", --")?;
    let mut letters = short.chars();
    let short = letters.next()?;
    letters.next().is_none().then_some((Some(short), rest))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn add(text: &mut String, more: &str) {
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(more);
}

/// The manuals that were needed so far, by the words after `docker`.
#[derive(Default)]
pub struct Library {
    known: RefCell<HashMap<Vec<String>, Rc<Manual>>>,
}

impl Library {
    /// Nothing if Docker did not answer. `path` has to be made of commands that a manual
    /// lists: anything else would be run.
    pub async fn get(&self, path: &[String]) -> Option<Rc<Manual>> {
        if let Some(manual) = self.known.borrow().get(path) {
            return Some(manual.clone());
        }
        let mut words = vec!["docker"];
        words.extend(path.iter().map(String::as_str));
        words.push("--help");
        let output = command::run(&words, command::quick()).await;
        let manual = Rc::new(Manual::parse(&output.text, path));
        let is_good = output.problem.is_none() && *manual != Manual::default();
        is_good.then(|| {
            self.known
                .borrow_mut()
                .insert(path.to_owned(), manual.clone());
            manual
        })
    }

    #[cfg(test)]
    pub fn add(&self, path: &[&str], text: &str) {
        let path: Vec<String> = path.iter().map(|&word| word.to_owned()).collect();
        let manual = Rc::new(Manual::parse(text, &path));
        self.known.borrow_mut().insert(path, manual);
    }
}

#[cfg(test)]
pub mod tests {
    use adw::glib;

    use super::*;

    pub const DOCKER: &str = include_str!("../../tests/fake-docker/help/docker.txt");

    pub const PS: &str = include_str!("../../tests/fake-docker/help/ps.txt");
    pub const STOP: &str = include_str!("../../tests/fake-docker/help/stop.txt");
    pub const RUN: &str = include_str!("../../tests/fake-docker/help/run.txt");

    pub const COMPOSE: &str = include_str!("../../tests/fake-docker/help/compose.txt");

    pub const DOWN: &str = include_str!("../../tests/fake-docker/help/compose-down.txt");

    #[test]
    fn a_help_text_is_taken_apart() {
        let run = Manual::parse(RUN, &["run".to_owned()]);
        assert_eq!(run.places, ["IMAGE", "COMMAND", "ARG"]);
        assert!(run.repeats);
        assert_eq!(run.about, "Create and run a new container from an image");
        assert_eq!(run.options.len(), 11);
        let detach = run.short_option('d').unwrap();
        assert_eq!((detach.long.as_str(), &detach.value), ("detach", &None));
        assert_eq!(
            detach.about,
            "Run container in background and print container ID"
        );
        assert_eq!(run.option("name").unwrap().value.as_deref(), Some("string"));

        let docker = Manual::parse(DOCKER, &[]);
        let names: Vec<&str> = docker.commands.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["run", "ps", "pull", "compose", "volume", "login", "stop"]
        );
        assert_eq!(docker.command("compose"), Some("Docker Compose"));
        assert_eq!(docker.options.len(), 2);
    }

    #[test]
    fn several_ways_to_use_a_command_give_no_names() {
        let text = "Usage:  docker cp A B\n\tdocker cp B A\n\nCopy\nfiles\n\nMore text\n";
        let cp = Manual::parse(text, &["cp".to_owned()]);
        assert_eq!((cp.place(0), cp.about.as_str()), (None, "Copy files"));
        let text = "Usage:  docker volume rm [OPTIONS] VOLUME [VOLUME...]";
        let rm = Manual::parse(text, &["volume".to_owned(), "rm".to_owned()]);
        assert_eq!(
            (rm.place(0), rm.place(5)),
            (rm.place(1), Some("VOLUME".into()))
        );
        let build = Manual::parse(
            "Usage:  docker build [OPTIONS] PATH | URL | -",
            &["build".to_owned()],
        );
        assert_eq!(
            (build.place(0), build.place(1)),
            (Some("PATH|URL|-".into()), None)
        );
    }

    #[test]
    #[ignore = "asks the installed Docker about each of its commands"]
    fn all_commands_of_the_installed_docker_are_understood() {
        glib::MainContext::new().block_on(async {
            let library = Library::default();
            let mut paths = vec![Vec::new()];
            let mut count = 0;
            while let Some(path) = paths.pop() {
                let manual = library.get(&path).await;
                let manual = manual.unwrap_or_else(|| panic!("no manual for {path:?}"));
                assert!(!manual.about.is_empty(), "{path:?} is not described");
                for option in &manual.options {
                    assert!(!option.about.is_empty(), "{path:?} {option:?}");
                }
                count += 1;
                for (name, about) in &manual.commands {
                    assert!(!about.is_empty(), "{path:?} {name}");
                    let mut next = path.clone();
                    next.push(name.clone());
                    paths.push(next);
                }
            }
            println!("{count} commands");
            assert!(count > 100);
        });
    }
}
