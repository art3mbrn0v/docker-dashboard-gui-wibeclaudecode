//! The line in front of the cursor, taken apart the way a shell does it.

/// A `docker` command that was typed, without the word `docker`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Typed {
    pub words: Vec<String>,
    /// The word at the cursor, maybe still empty. Nothing if the command has ended already,
    /// for example with a pipe.
    pub open: Option<OpenWord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenWord {
    pub text: String,
    /// It has quotes or backslashes, so nothing can simply be put behind it.
    pub is_quoted: bool,
}

const COMMAND: &str = "docker";

/// Finds the last `docker` command. The line begins with the prompt of the shell, in which
/// the word may appear too, so `fits` tells whether the words make sense. Without such a
/// command the last one counts that is still being typed: it may have a mistake.
pub fn docker_command(line: &str, fits: impl Fn(&Typed) -> bool) -> Option<Typed> {
    let mut found = None;
    let mut wrong = None;
    let mut from = 0;
    while let Some(start) = next_command(line, from) {
        let (typed, length) = read(&line[start..]);
        if fits(&typed) {
            // What follows is a part of this command, up to its end.
            from = start + length;
            found = Some(typed);
        } else {
            from = start;
            wrong = typed.open.is_some().then_some(typed);
        }
    }
    found.or(wrong)
}

/// Where the words after the next `docker` begin.
fn next_command(line: &str, from: usize) -> Option<usize> {
    let rest = &line[from..];
    rest.match_indices(COMMAND).find_map(|(at, _)| {
        let is_start = rest[..at]
            .chars()
            .next_back()
            .or_else(|| line[..from].chars().next_back())
            .is_none_or(|c| c.is_whitespace() || ";|&(`".contains(c));
        let end = at + COMMAND.len();
        let is_end = rest[end..].starts_with(char::is_whitespace);
        (is_start && is_end).then_some(from + end)
    })
}

/// Reads words until the end of the command, and tells where that is.
fn read(text: &str) -> (Typed, usize) {
    let mut words = Vec::new();
    let mut word = OpenWord::default();
    let mut quote = None;
    let mut letters = text.char_indices();
    while let Some((at, letter)) = letters.next() {
        match (quote, letter) {
            (Some(open), _) if letter == open => quote = None,
            (Some('\''), _) => word.text.push(letter),
            (_, '\\') => {
                word.is_quoted = true;
                word.text.extend(letters.next().map(|(_, next)| next));
            }
            (Some(_), _) => word.text.push(letter),
            (None, '\'' | '"') => {
                quote = Some(letter);
                word.is_quoted = true;
            }
            (None, ';' | '|' | '&' | '(' | ')' | '<' | '>' | '`' | '\n') => {
                // The 2 of "2>errors" is not a word of the command.
                let is_stream = "<>".contains(letter) && word.text.parse::<u8>().is_ok();
                if !is_stream {
                    words.extend(finished(&mut word));
                }
                return (Typed { words, open: None }, at);
            }
            (None, _) if letter.is_whitespace() => words.extend(finished(&mut word)),
            (None, _) => word.text.push(letter),
        }
    }
    let open = Some(word);
    (Typed { words, open }, text.len())
}

fn finished(word: &mut OpenWord) -> Option<String> {
    let word = std::mem::take(word);
    (word.is_quoted || !word.text.is_empty()).then_some(word.text)
}

/// Whether a text means itself in every shell, so that it can be typed for the user.
pub fn is_plain(text: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || "._-/:@=,+".contains(c);
    !text.is_empty() && text.chars().all(fits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(line: &str) -> Option<(Vec<String>, Option<String>)> {
        let known = ["run", "ps", "exec"];
        let command = docker_command(line, |typed| {
            let first = typed.words.first();
            first.is_none_or(|word| known.contains(&word.as_str()))
        })?;
        Some((command.words, command.open.map(|word| word.text)))
    }

    fn words(words: &[&str], open: Option<&str>) -> Option<(Vec<String>, Option<String>)> {
        let words = words.iter().map(|&word| word.to_owned()).collect();
        Some((words, open.map(str::to_owned)))
    }

    #[test]
    fn the_command_is_found_behind_the_prompt() {
        assert_eq!(
            typed("me@host:~$ docker run -d ng"),
            words(&["run", "-d"], Some("ng"))
        );
        assert_eq!(
            typed("~/docker $ sudo docker ps "),
            words(&["ps"], Some(""))
        );
        // The prompt shows a folder with this name.
        assert_eq!(typed("docker git:(main) docker ps"), words(&[], Some("ps")));
        assert_eq!(
            typed("docker run docker ps"),
            words(&["run", "docker"], Some("ps"))
        );
        assert_eq!(typed("$ docker rnu "), words(&["rnu"], Some("")));
        assert_eq!(typed("docker git:(main) "), None);
        for none in [
            "",
            "$ dockerd ",
            "$ my-docker ps",
            "$ docker",
            "$ ls /docker ",
        ] {
            assert_eq!(typed(none), None, "{none:?}");
        }
    }

    #[test]
    fn the_last_command_of_a_line_counts() {
        assert_eq!(
            typed("$ docker ps && docker run "),
            words(&["run"], Some(""))
        );
        assert_eq!(typed("$ docker ps|grep web"), words(&["ps"], None));
        assert_eq!(typed("$ docker ps 2>errors"), words(&["ps"], None));
        assert_eq!(typed("$ x=$(docker ps -q) "), words(&["ps", "-q"], None));
    }

    #[test]
    fn quotes_keep_a_word_together() {
        let line = r#"$ docker exec web sh -c "a; b | c" 'x "y' a\ b "" "#;
        let expected = ["exec", "web", "sh", "-c", "a; b | c", "x \"y", "a b", ""];
        assert_eq!(typed(line), words(&expected, Some("")));
        assert_eq!(typed("$ docker run 'a b"), words(&["run"], Some("a b")));
    }

    #[test]
    fn only_harmless_texts_are_typed_for_the_user() {
        assert!(is_plain("registry.local:5000/app@sha256") && is_plain("--rm"));
        for wrong in [
            "", "a b", "a;b", "a\n", "$(x)", "a'", "`x`", "a|b", "~x", "*", "é",
        ] {
            assert!(!is_plain(wrong), "{wrong:?}");
        }
    }
}
