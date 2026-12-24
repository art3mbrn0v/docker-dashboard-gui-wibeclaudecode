//! What the Builder asks: compose files known to Docker, checking a file, building.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::command::{self, Output, Setup};

/// One line of `docker compose ls`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Project {
    pub name: String,
    /// "running(3)"
    pub status: String,
    config_files: String,
}

impl Project {
    /// Paths of its compose files.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.config_files.split(',')
    }
}

/// Projects of all containers, also of stopped ones.
pub async fn projects() -> Result<Vec<Project>, String> {
    let command = ["docker", "compose", "ls", "--all", "--format", "json"];
    let output = command::run(&command, command::quick()).await;
    let projects = serde_json::from_str(&output.text);
    output.done()?;
    projects.map_err(|e| format!("Unexpected answer: {e}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Variable {
    required: bool,
}

/// Asks `docker compose` about a file, or about a text if the file is "-". Parts that it
/// includes from other servers are not fetched: looking at a file must not contact anybody.
pub(super) async fn read_compose(file: &str, text: Option<&str>, words: &[&str]) -> Output {
    let command = [&["docker", "compose", "--file", file], words].concat();
    let setup = Setup {
        input: text,
        environment: &[
            ("COMPOSE_EXPERIMENTAL_GIT_REMOTE", "false"),
            ("COMPOSE_EXPERIMENTAL_OCI_REMOTE", "false"),
        ],
        ..Setup::default()
    };
    command::run_with(&command, setup, command::quick()).await
}

/// Whether the file could not be read because of such parts.
pub(super) fn includes_foreign_parts(problem: &str) -> bool {
    problem.contains("remote resource is disabled")
}

/// Variables without which a compose file does not work: "${NAME:?}".
pub async fn required_variables(text: &str) -> Vec<String> {
    let words = ["config", "--variables", "--format", "json"];
    let output = read_compose("-", Some(text), &words).await;
    // A broken file is explained by the check.
    let all: BTreeMap<String, Variable> = serde_json::from_str(&output.text).unwrap_or_default();
    let required = all.into_iter().filter(|(_, variable)| variable.required);
    required.map(|(name, _)| name).collect()
}

/// Lets Docker read a compose file that need not be saved. Paths in it start at `folder`.
/// Without `values` the variables in the text are left as they are.
pub async fn check_compose(text: &str, folder: &str, values: bool) -> Result<(), String> {
    let mut words = vec!["--project-directory", folder, "config", "--quiet"];
    if !values {
        words.push("--no-interpolate");
    }
    let checked = read_compose("-", Some(text), &words).await.done();
    checked.map_err(|problem| {
        if includes_foreign_parts(&problem) {
            "This file includes parts from another server. They are fetched only when it is \
             started, so it cannot be checked before."
                .to_owned()
        } else {
            problem
        }
    })
}

/// The same for a Dockerfile. Docker also asks the registry about its first image.
pub async fn check_dockerfile(text: &str) -> Result<(), String> {
    // The text comes alone: without the folder there is nothing to send.
    let command = ["docker", "build", "--check", "-"];
    let setup = Setup {
        input: Some(text),
        ..Setup::default()
    };
    let output = command::run_with(&command, setup, command::slow()).await;
    output.done()
}
