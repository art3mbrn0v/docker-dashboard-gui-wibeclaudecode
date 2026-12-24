//! Reading what Docker has printed.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

use super::command::{self, Output};

/// Rows that could be read, and what went wrong with the rest.
#[derive(Debug)]
pub struct Answer<T> {
    pub rows: Vec<T>,
    pub problem: Option<String>,
}

impl<T> Answer<T> {
    /// Nothing could be read.
    pub fn failed(problem: String) -> Self {
        Self {
            rows: Vec::new(),
            problem: Some(problem),
        }
    }

    /// Adds what the Docker service says about the problem, if there is one.
    pub async fn explained(self) -> Self {
        Self {
            problem: match self.problem {
                Some(problem) => Some(command::explain(problem).await),
                None => None,
            },
            rows: self.rows,
        }
    }

    /// For a command that prints exactly one row.
    pub fn only(mut self, missing: &str) -> Result<T, String> {
        match (self.rows.pop(), self.problem) {
            (_, Some(problem)) => Err(short_error(&problem)),
            (Some(row), None) => Ok(row),
            (None, None) => Err(missing.to_owned()),
        }
    }
}

/// Docker's reason without the wrapping that repeats what the user just did.
pub fn short_error(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with("Error: failed to start containers:"))
        .map(|line| line.trim_start_matches("Error response from daemon: "))
        .collect();
    if lines.is_empty() {
        text.to_owned()
    } else {
        lines.join("\n")
    }
}

/// One JSON object per line. A line that cannot be read does not spoil the others.
pub fn parse_lines<T: DeserializeOwned>(output: Output) -> Answer<T> {
    let mut rows = Vec::new();
    let mut unreadable = Vec::new();
    for line in output.text.lines().filter(|line| !line.trim().is_empty()) {
        match serde_json::from_str(line) {
            Ok(row) => rows.push(row),
            Err(e) => unreadable.push(e),
        }
    }
    let problem = output.problem.or_else(|| {
        let first = unreadable.first()?;
        Some(format!(
            "{} of {} rows could not be read: {first}",
            unreadable.len(),
            unreadable.len() + rows.len()
        ))
    });
    Answer { rows, problem }
}

/// One JSON array; Docker may write `null` for an empty one.
pub fn parse_array<T: DeserializeOwned>(output: Output) -> Answer<T> {
    if let Some(problem) = output.problem {
        return Answer::failed(problem);
    }
    match serde_json::from_str::<Option<Vec<T>>>(&output.text) {
        Ok(rows) => Answer {
            rows: rows.unwrap_or_default(),
            problem: None,
        },
        Err(e) => Answer::failed(format!("Unexpected answer: {e}")),
    }
}

/// Docker writes `null` for an empty list or mapping, and leaves out what does not apply.
pub fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    input: D,
) -> Result<T, D::Error> {
    Ok(Option::deserialize(input)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, PartialEq, Deserialize)]
    struct Row {
        name: String,
    }

    fn output(text: &str) -> Output {
        Output {
            text: text.into(),
            ..Output::default()
        }
    }

    #[test]
    fn empty_answer_is_an_empty_list() {
        let answer = parse_lines::<Row>(output(""));
        assert_eq!((answer.rows, answer.problem), (vec![], None));
        for empty in ["[]", "null"] {
            let answer = parse_array::<Row>(output(empty));
            assert_eq!((answer.rows, answer.problem), (vec![], None));
        }
        assert!(parse_array::<Row>(output("oops")).problem.is_some());
    }

    #[test]
    fn readable_rows_survive_a_broken_one() {
        let good = r#"{"name":"data"}"#;
        let answer = parse_lines::<Row>(output(&format!("{good}\nnot json\n{good}\n")));
        assert_eq!(answer.rows.len(), 2);
        let problem = answer.problem.unwrap();
        assert!(problem.starts_with("1 of 3 rows could not be read"));
    }

    #[test]
    fn rows_printed_before_a_failure_are_kept() {
        let answer = parse_lines::<Row>(Output {
            text: r#"{"name":"data"}"#.into(),
            problem: Some("daemon went away".into()),
            timed_out: false,
        });
        assert_eq!(answer.rows.len(), 1);
        assert_eq!(answer.problem.as_deref(), Some("daemon went away"));
    }

    #[test]
    fn the_only_row_is_taken_or_missed() {
        let only = |text| parse_lines::<Row>(output(text)).only("nothing");
        assert_eq!(only(r#"{"name":"data"}"#).unwrap().name, "data");
        assert_eq!(only("").unwrap_err(), "nothing");
        assert!(only("not json").is_err());
    }

    #[test]
    fn docker_errors_lose_their_wrapping() {
        let text = "Error response from daemon: port is already allocated\n\
                    Error: failed to start containers: 97f8ef137e07";
        assert_eq!(short_error(text), "port is already allocated");
        assert_eq!(short_error("plain text"), "plain text");
    }
}
