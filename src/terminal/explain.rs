//! What the words of a `docker` command mean, one by one.

use std::rc::Rc;

use super::manual::{Choice, Library, Manual};

/// A word, or an option with its value, and what it means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub text: String,
    pub about: String,
    pub is_known: bool,
}

/// What Docker expects at this place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Command,
    Value(Choice),
    /// A place from the usage, like "IMAGE".
    Place(String),
    /// Anything: it is for the program inside of the container.
    Inside,
    Nothing,
}

/// Reads a command from left to right.
#[derive(Clone)]
pub struct Reading {
    /// The words that choose the command, like "compose", "up".
    pub path: Vec<String>,
    pub manual: Rc<Manual>,
    pub parts: Vec<Part>,
    /// Long names with their values.
    pub options: Vec<(String, String)>,
    pub arguments: Vec<String>,
    /// The words with which Docker can be asked what may follow.
    pub question: Vec<String>,
    /// It talks to another Docker than the one of this machine.
    pub goes_elsewhere: bool,
    waiting: Option<Choice>,
    has_no_more_options: bool,
}

/// Options of `docker` itself that do not change which Docker is meant.
const HARMLESS: [&str; 2] = ["debug", "log-level"];
/// Options of `docker compose` that tell which project is meant.
const PROJECT: [&str; 5] = [
    "env-file",
    "file",
    "profile",
    "project-directory",
    "project-name",
];

impl Reading {
    /// Nothing if Docker does not answer.
    pub async fn new(library: &Library) -> Option<Self> {
        Some(Self {
            path: Vec::new(),
            manual: library.get(&[]).await?,
            parts: Vec::new(),
            options: Vec::new(),
            arguments: Vec::new(),
            question: Vec::new(),
            goes_elsewhere: false,
            waiting: None,
            has_no_more_options: false,
        })
    }

    pub fn next(&self) -> Next {
        if let Some(choice) = &self.waiting {
            return Next::Value(choice.clone());
        }
        if self.expects_command() {
            return Next::Command;
        }
        match self.manual.place(self.arguments.len()) {
            Some(place) if is_inside(&place) => Next::Inside,
            Some(place) => Next::Place(place),
            None => Next::Nothing,
        }
    }

    pub fn takes_options(&self) -> bool {
        self.waiting.is_none() && !self.has_no_more_options
    }

    fn expects_command(&self) -> bool {
        self.arguments.is_empty() && !self.manual.commands.is_empty()
    }

    /// `is_open`: the word may not be complete, so it is no mistake if nobody knows it.
    pub async fn take(&mut self, library: &Library, word: &str, is_open: bool) {
        if let Some(choice) = self.waiting.take() {
            self.set_value(&choice, word);
        } else if self.takes_options() && word == "--" {
            self.has_no_more_options = true;
        } else if self.takes_options() && word.starts_with("--") {
            self.take_long(word, is_open);
        } else if self.takes_options() && word.len() > 1 && word.starts_with('-') {
            self.take_short(word, is_open);
        } else if self.expects_command() {
            self.take_command(library, word, is_open).await;
        } else {
            self.take_argument(word);
        }
    }

    fn take_long(&mut self, word: &str, is_open: bool) {
        let name = &word[2..];
        let (name, value) = match name.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (name, None),
        };
        match self.manual.option(name).cloned() {
            Some(choice) => self.add_option(choice, format!("--{name}"), value),
            None if is_open => {}
            None => self.add_unknown(word, "Not an option of this command"),
        }
    }

    /// "-it" is the same as "-i -t", and "-p80:80" the same as "-p 80:80".
    fn take_short(&mut self, word: &str, is_open: bool) {
        let mut letters = word.chars();
        letters.next();
        while let Some(letter) = letters.next() {
            let text = format!("-{letter}");
            let Some(choice) = self.manual.short_option(letter).cloned() else {
                if !is_open {
                    self.add_unknown(&text, "Not an option of this command");
                }
                return;
            };
            let rest = letters.as_str();
            let value = rest.strip_prefix('=').unwrap_or(rest);
            if choice.takes_value() && !value.is_empty() {
                self.add_option(choice, text, Some(value));
                return;
            }
            self.add_option(choice, text, None);
        }
    }

    fn add_option(&mut self, choice: Choice, text: String, value: Option<&str>) {
        self.parts.push(Part {
            text,
            about: choice.about.clone(),
            is_known: true,
        });
        self.options.push((choice.long.clone(), String::new()));
        if self.path.is_empty() && !HARMLESS.contains(&choice.long.as_str()) {
            self.goes_elsewhere = true;
        }
        match value {
            Some(value) => self.set_value(&choice, value),
            None if choice.takes_value() => self.waiting = Some(choice),
            None => {}
        }
    }

    fn set_value(&mut self, choice: &Choice, value: &str) {
        if let (Some(part), Some(option)) = (self.parts.last_mut(), self.options.last_mut()) {
            part.text = format!("{} {value}", part.text);
            value.clone_into(&mut option.1);
        }
        if self.path == ["compose"] && PROJECT.contains(&choice.long.as_str()) {
            self.question.push(format!("--{}={value}", choice.long));
        }
    }

    async fn take_command(&mut self, library: &Library, word: &str, is_open: bool) {
        let Some(about) = self.manual.command(word) else {
            if !is_open {
                self.add_unknown(word, "Not in Docker's list of commands");
                self.arguments.push(word.to_owned());
            }
            return;
        };
        let about = about.to_owned();
        self.path.push(word.to_owned());
        self.question.push(word.to_owned());
        let manual = library.get(&self.path).await;
        self.manual = manual.unwrap_or_else(|| Rc::new(Manual::with_about(&about)));
    }

    fn take_argument(&mut self, word: &str) {
        let place = self.manual.place(self.arguments.len());
        let is_inside = place.as_deref().is_some_and(is_inside);
        self.arguments.push(word.to_owned());
        self.question.push(word.to_owned());
        if self.manual.runs_program() {
            self.has_no_more_options = true;
        }
        let about = place.as_deref().map_or("", describe);
        match self.parts.last_mut() {
            Some(last) if is_inside && last.about == about => {
                last.text = format!("{} {word}", last.text);
            }
            _ => self.parts.push(Part {
                text: word.to_owned(),
                about: about.to_owned(),
                is_known: true,
            }),
        }
    }

    fn add_unknown(&mut self, text: &str, about: &str) {
        self.parts.push(Part {
            text: text.to_owned(),
            about: about.to_owned(),
            is_known: false,
        });
    }
}

/// Both "[COMMAND]" and "[ARG...]" are one command inside of the container.
fn is_inside(place: &str) -> bool {
    matches!(place, "COMMAND" | "ARG")
}

/// The words that Docker uses for the places, in words for people.
pub fn describe(place: &str) -> &str {
    match place {
        "ARG" | "COMMAND" => "Runs inside the container",
        "CONTAINER" => "Container",
        "IMAGE" => "Image",
        "NETWORK" => "Network",
        "SERVICE" | "SERVICES" => "Service of the compose file",
        "VOLUME" => "Volume",
        "PATH|URL|-" => "Folder with the files for the build",
        other => other,
    }
}

#[cfg(test)]
pub mod tests {
    use adw::glib;

    use super::*;
    use crate::terminal::manual::tests::{COMPOSE, DOCKER, DOWN, PS, RUN, STOP};

    pub fn library() -> Library {
        let library = Library::default();
        library.add(&[], DOCKER);
        library.add(&["run"], RUN);
        library.add(&["compose"], COMPOSE);
        library.add(&["compose", "down"], DOWN);
        library.add(&["ps"], PS);
        library.add(&["stop"], STOP);
        library
    }

    pub fn read(command: &str) -> Reading {
        glib::MainContext::new().block_on(async {
            let library = library();
            let mut reading = Reading::new(&library).await.unwrap();
            for word in command.split_whitespace() {
                reading.take(&library, word, false).await;
            }
            reading
        })
    }

    fn parts(command: &str) -> Vec<String> {
        let parts = read(command).parts;
        let line = |part: &Part| format!("{} = {}", part.text, part.about);
        parts.iter().map(line).collect()
    }

    #[test]
    fn every_word_is_explained() {
        assert_eq!(
            parts("run -it --rm -p8080:80 --name=web nginx sh -c ls"),
            [
                "-i = Keep STDIN open even if not attached",
                "-t = Allocate a pseudo-TTY",
                "--rm = Automatically remove the container",
                "-p 8080:80 = Publish a container's port(s) to the host",
                "--name web = Assign a name to the container",
                "nginx = Image",
                "sh -c ls = Runs inside the container",
            ]
        );
        let reading = read("run -v data:/data nginx --help");
        assert_eq!(reading.options, [("volume".into(), "data:/data".into())]);
        assert_eq!(reading.arguments, ["nginx", "--help"]);
    }

    #[test]
    fn mistakes_are_marked() {
        let unknown = |command: &str| {
            let parts = read(command).parts;
            let unknown = parts.into_iter().filter(|part| !part.is_known);
            unknown.map(|part| part.text).collect::<Vec<_>>()
        };
        assert_eq!(unknown("run --detatch -dz nginx"), ["--detatch", "-z"]);
        assert_eq!(unknown("rnu nginx"), ["rnu"]);
        assert!(unknown("run -d nginx").is_empty());
    }

    #[test]
    fn it_is_known_what_comes_next() {
        assert_eq!(read("").next(), Next::Command);
        assert_eq!(read("compose").next(), Next::Command);
        assert_eq!(read("run").next(), Next::Place("IMAGE".into()));
        assert_eq!(read("run nginx").next(), Next::Inside);
        assert_eq!(read("ps").next(), Next::Nothing);
        let Next::Value(choice) = read("run --name").next() else {
            panic!("a value is missing");
        };
        assert_eq!(choice.long, "name");
        assert_eq!(
            read("compose down web").next(),
            Next::Place("SERVICES".into())
        );
    }

    #[test]
    fn docker_is_asked_without_values_that_may_be_secret() {
        let question = |command: &str| read(command).question.join(" ");
        assert_eq!(question("run -e PASSWORD=secret --name web"), "run");
        assert_eq!(
            question("compose -f a.yml --progress plain down web"),
            "compose --file=a.yml down web"
        );
        assert!(read("-H ssh://host ps").goes_elsewhere);
        assert!(!read("--debug run").goes_elsewhere);
    }
}
