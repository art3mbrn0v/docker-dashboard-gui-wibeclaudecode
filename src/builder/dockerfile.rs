//! Steps of a Dockerfile, and changes to one step that leave the rest of the text alone.

use std::ops::Range;

use super::source::REFUSED;

pub const EMPTY: &str = "FROM alpine:3\n";
/// Two images with a common beginning.
pub const SEVERAL: &str = include_str!("several.Dockerfile");

/// Instructions offered by the form: name, example, what it does.
pub const INSTRUCTIONS: &[(&str, &str, &str)] = &[
    ("FROM", "debian:13-slim", "The image to start from"),
    (
        "RUN",
        "apt-get update && apt-get install -y curl",
        "A command run while building",
    ),
    (
        "COPY",
        "src/ /app/",
        "Files from the folder of the Dockerfile",
    ),
    (
        "WORKDIR",
        "/app",
        "The folder for the next steps and for the program",
    ),
    (
        "ENV",
        "LEVEL=info",
        "A variable for the next steps and for the program",
    ),
    (
        "ARG",
        "VERSION=1.0",
        "A variable that exists only while building",
    ),
    (
        "EXPOSE",
        "8080",
        "The port the program listens on; does not open it",
    ),
    ("VOLUME", "/data", "A folder kept outside of the container"),
    (
        "USER",
        "1000:1000",
        "Who runs the next steps and the program",
    ),
    (
        "HEALTHCHECK",
        "CMD curl -f http://localhost:8080/ || exit 1",
        "How Docker checks the program",
    ),
    (
        "ENTRYPOINT",
        "[\"/app/server\"]",
        "The program that always starts",
    ),
    (
        "CMD",
        "[\"--port\", \"8080\"]",
        "The default command or arguments",
    ),
    (
        "LABEL",
        "org.opencontainers.image.title=app",
        "A note on the image",
    ),
    (
        "ADD",
        "https://example.com/file.tar.gz /tmp/",
        "Like COPY, also from the internet",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// First line, with the comments right above it.
    lead: usize,
    start: usize,
    end: usize,
    pub instruction: String,
    pub arguments: String,
    /// Takes several lines: it can be moved and deleted in the form, but not changed.
    pub is_long: bool,
}

pub fn steps(text: &str) -> Vec<Step> {
    let lines: Vec<&str> = text.lines().collect();
    // Directives like "# syntax=" work only at the very top, so they never move.
    let directives = lines
        .iter()
        .take_while(|line| directive(line).is_some())
        .count();
    let escape = lines[..directives]
        .iter()
        .filter_map(|line| directive(line))
        .find(|(name, _)| name == "escape")
        .and_then(|(_, value)| value.chars().next())
        .unwrap_or('\\');

    let mut steps = Vec::new();
    let (mut at, mut lead) = (directives, None);
    while at < lines.len() {
        let line = lines[at].trim();
        if line.is_empty() || line.starts_with('#') {
            lead = (!line.is_empty()).then(|| lead.unwrap_or(at));
            at += 1;
            continue;
        }
        let start = at;
        at = end_of_step(&lines, start, escape);
        let (instruction, arguments) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        steps.push(Step {
            lead: lead.take().unwrap_or(start),
            start,
            end: at,
            instruction: instruction.to_uppercase(),
            arguments: arguments.trim().to_owned(),
            is_long: at - start > 1,
        });
    }
    steps
}

/// The line after a step: past its continued lines and its "<<EOF" blocks.
fn end_of_step(lines: &[&str], start: usize, escape: char) -> usize {
    let mut at = start;
    let mut whole = String::new();
    while at < lines.len() {
        let line = lines[at].trim_end();
        at += 1;
        // Empty lines and comments inside a long step do not end it.
        if at - 1 > start && (line.is_empty() || line.trim_start().starts_with('#')) {
            continue;
        }
        let continued = line.strip_suffix(escape);
        whole.push_str(continued.unwrap_or(line));
        whole.push(' ');
        if continued.is_none() {
            break;
        }
    }
    for word in heredocs(&whole) {
        let block = &lines[at..];
        let last = block
            .iter()
            .position(|l| l.trim_start_matches('\t') == word);
        at = last.map_or(lines.len(), |last| at + last + 1);
    }
    at
}

fn directive(line: &str) -> Option<(String, String)> {
    let (name, value) = line.trim().strip_prefix('#')?.split_once('=')?;
    let name = name.trim().to_lowercase();
    ["syntax", "escape", "check"]
        .contains(&name.as_str())
        .then(|| (name, value.trim().to_owned()))
}

/// End words of the "<<EOF" blocks that start in a step.
fn heredocs(step: &str) -> Vec<String> {
    let name = step
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_uppercase();
    if !["RUN", "COPY", "ADD"].contains(&name.as_str()) {
        return Vec::new();
    }
    step.split_whitespace()
        .filter_map(|word| {
            let at = word.find("<<")?;
            let word = word[at + 2..].trim_start_matches('-');
            let word = word.trim_matches(['"', '\'']);
            let fits = |c: char| c.is_ascii_alphanumeric() || c == '_';
            (!word.is_empty() && word.chars().all(fits)).then(|| word.to_owned())
        })
        .collect()
}

pub fn change(text: &str, index: usize, name: &str, arguments: &str) -> Result<String, String> {
    let old = steps(text);
    let step = old.get(index).filter(|step| !step.is_long).ok_or(REFUSED)?;
    let line = format!("{name} {}", arguments.trim());
    edit(
        text,
        |lines| lines[step.start] = line,
        |steps| {
            steps[index] = (name.to_owned(), arguments.trim().to_owned());
        },
    )
}

/// Adds a step after the first `count` ones.
pub fn add(text: &str, count: usize, name: &str, arguments: &str) -> Result<String, String> {
    let old = steps(text);
    let place = count.checked_sub(1).and_then(|last| old.get(last));
    let place = place.map_or(text.lines().count(), |last| last.end);
    let line = format!("{name} {}", arguments.trim());
    edit(
        text,
        |lines| lines.insert(place, line),
        |steps| {
            let count = count.min(steps.len());
            steps.insert(count, (name.to_owned(), arguments.trim().to_owned()));
        },
    )
}

/// One image of the file: a FROM and the steps up to the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// Given with "AS"; without it other stages cannot build on this one.
    pub name: Option<String>,
    /// An image or an earlier stage.
    pub base: String,
    /// Its steps, the FROM included.
    pub steps: Range<usize>,
    /// Another stage builds on it or copies from it.
    pub is_used: bool,
}

pub fn stages(steps: &[Step]) -> Vec<Stage> {
    let mut stages: Vec<Stage> = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        if step.instruction == "FROM" {
            let mut words = step.arguments.split_whitespace();
            let base = words.by_ref().find(|word| !word.starts_with("--"));
            let is_as = words
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case("as"));
            let name = words.next().filter(|_| is_as);
            let base = base.unwrap_or_default().to_owned();
            use_stage(&mut stages, &base);
            stages.push(Stage {
                name: name.map(str::to_owned),
                base,
                steps: index..index + 1,
                is_used: false,
            });
        } else if let Some(stage) = stages.last_mut() {
            stage.steps.end = index + 1;
            // Also "RUN --mount=type=bind,from=NAME".
            let sources = step.arguments.split([' ', ',']).filter_map(|word| {
                let word = word.trim_start_matches("--");
                word.strip_prefix("from=")
            });
            for source in sources {
                use_stage(&mut stages, source);
            }
        }
    }
    stages
}

/// Marks an earlier stage as used; it is called by its name or number.
fn use_stage(stages: &mut [Stage], called: &str) {
    let number = called.parse().ok();
    let fits = |(place, stage): &(usize, &mut Stage)| {
        let name = stage.name.as_deref();
        name.is_some_and(|name| name.eq_ignore_ascii_case(called)) || number == Some(*place)
    };
    if let Some((_, stage)) = stages.iter_mut().enumerate().rfind(fits) {
        stage.is_used = true;
    }
}

/// Adds one more image that builds on the first stage, or on its image if it has no name.
pub fn add_image(text: &str, name: &str) -> Result<String, String> {
    let steps = steps(text);
    let stages = stages(&steps);
    let is_taken = |stage: &Stage| {
        let old = stage.name.as_deref();
        old.is_some_and(|old| old.eq_ignore_ascii_case(name))
    };
    if stages.iter().any(is_taken) {
        return Err(format!("There is already an image {name}"));
    }
    let base = stages.first().map_or("alpine:3", |first| {
        first.name.as_deref().unwrap_or(first.base.as_str())
    });
    let arguments = format!("{base} AS {name}");
    edit(
        text,
        |lines| {
            if lines.last().is_some_and(|last| !last.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("FROM {arguments}"));
        },
        |steps| steps.push(("FROM".to_owned(), arguments.clone())),
    )
}

pub fn remove(text: &str, index: usize) -> Result<String, String> {
    let old = steps(text);
    let step = old.get(index).ok_or(REFUSED)?;
    edit(
        text,
        |lines| drop(lines.drain(step.lead..step.end)),
        |steps| {
            steps.remove(index);
        },
    )
}

/// Swaps a step with the next one; the comments above them move along.
pub fn swap(text: &str, index: usize) -> Result<String, String> {
    let old = steps(text);
    let (Some(a), Some(b)) = (old.get(index), old.get(index + 1)) else {
        return Err(REFUSED.to_owned());
    };
    edit(
        text,
        |lines| {
            let moved: Vec<String> = [b.lead..b.end, a.end..b.lead, a.lead..a.end]
                .into_iter()
                .flat_map(|range| lines[range].to_vec())
                .collect();
            lines.splice(a.lead..b.end, moved);
        },
        |steps| steps.swap(index, index + 1),
    )
}

/// Makes the change in the lines, and checks that the steps are what they should be then.
fn edit(
    text: &str,
    in_lines: impl FnOnce(&mut Vec<String>),
    in_steps: impl FnOnce(&mut Vec<(String, String)>),
) -> Result<String, String> {
    let plain = |text: &str| -> Vec<(String, String)> {
        steps(text)
            .into_iter()
            .map(|step| (step.instruction, step.arguments))
            .collect()
    };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    in_lines(&mut lines);
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut new = lines.join(end);
    new.push_str(end);
    let mut expected = plain(text);
    in_steps(&mut expected);
    if plain(&new) == expected {
        Ok(new)
    } else {
        Err(REFUSED.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
# syntax=docker/dockerfile:1
# Small image
FROM alpine:3 AS build

# Tools
RUN apk add \\
    # for tests
    curl \\

    git
run <<EOF
echo one
FROM nothing
EOF
COPY . /app
CMD [\"/app/run\"]
";

    #[test]
    fn steps_are_found() {
        let found = steps(FILE);
        let names: Vec<&str> = found.iter().map(|s| s.instruction.as_str()).collect();
        assert_eq!(names, ["FROM", "RUN", "RUN", "COPY", "CMD"]);
        assert_eq!(found[0].arguments, "alpine:3 AS build");
        let long: Vec<bool> = found.iter().map(|s| s.is_long).collect();
        assert_eq!(long, [false, true, true, false, false]);
        assert!(steps("").is_empty());
    }

    #[test]
    fn one_step_changes_alone() {
        let new = change(FILE, 3, "COPY", "src /app").unwrap();
        assert_eq!(new, FILE.replace("COPY . /app", "COPY src /app"));
        assert_eq!(remove(FILE, 3).unwrap(), FILE.replace("COPY . /app\n", ""));
        assert!(
            remove(FILE, 0)
                .unwrap()
                .starts_with("# syntax=docker/dockerfile:1\n\n# Tools\n")
        );
        assert!(
            add(FILE, 5, "USER", "1000")
                .unwrap()
                .ends_with("run\"]\nUSER 1000\n")
        );
        let moved = swap(FILE, 0).unwrap();
        assert!(moved.starts_with("# syntax=docker/dockerfile:1\n# Tools\nRUN apk add"));
        assert_eq!(swap(&moved, 0).unwrap(), FILE);
    }

    #[test]
    fn a_file_may_hold_several_images() {
        let text = "\
FROM alpine:3 AS base
RUN apk add curl

FROM --platform=linux/amd64 base as web
COPY --from=tools /x /x

# Work
FROM base AS tools
RUN --mount=type=bind,from=0,target=/y true
FROM scratch
";
        let found = stages(&steps(text));
        let names: Vec<_> = found.iter().map(|stage| stage.name.as_deref()).collect();
        assert_eq!(names, [Some("base"), Some("web"), Some("tools"), None]);
        assert_eq!(found[1].steps, 2..4);
        // "tools" comes after "web", so it cannot be what "web" copies from.
        let used: Vec<bool> = found.iter().map(|stage| stage.is_used).collect();
        assert_eq!(used, [true, false, false, false]);

        let new = add(text, found[0].steps.end, "USER", "1000").unwrap();
        assert!(new.contains("RUN apk add curl\nUSER 1000\n\nFROM --platform"));
        let new = add_image(text, "job").unwrap();
        assert!(new.ends_with("FROM scratch\n\nFROM base AS job\n"));
        assert!(add_image(text, "WEB").is_err());
        assert_eq!(add_image("", "a").unwrap(), "FROM alpine:3 AS a\n");
        assert_eq!(add("", 0, "RUN", "x").unwrap(), "RUN x\n");

        let several = stages(&steps(SEVERAL));
        let open: Vec<_> = several.iter().filter(|stage| !stage.is_used).collect();
        assert!(open.len() == 2 && several.len() == 3);
    }

    #[test]
    fn a_change_that_swallows_the_next_step_is_refused() {
        assert!(change(FILE, 3, "COPY", ". /app \\").is_err());
        assert!(change(FILE, 3, "RUN", "cat <<END").is_err());
        assert!(change(FILE, 1, "RUN", "x").is_err());
        assert!(swap(FILE, 4).is_err());
    }
}
