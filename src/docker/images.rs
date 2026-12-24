//! Images on this machine.

use std::collections::HashMap;

use serde::Deserialize;

use super::answer::{Answer, parse_lines};
use super::command;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Image {
    pub repository: String,
    pub tag: String,
    pub id: String,
    pub size: String,
    pub created: String,
    /// Number of containers made from the image; "N/A" if Docker does not know.
    pub containers: String,
}

impl Image {
    /// "app:one"; nothing for an image that has lost its name.
    pub fn full_name(&self) -> Option<String> {
        let nameless = self.repository == "<none>" || self.tag == "<none>";
        (!nameless).then(|| format!("{}:{}", self.repository, self.tag))
    }
}

/// `-a` matters: without it Docker 29 hides images that have no name.
const IMAGES: &[&str] = &[
    "docker",
    "image",
    "ls",
    "-a",
    "--format",
    r#"{"repository":{{json .Repository}},"tag":{{json .Tag}},"id":{{json .ID}},"size":{{json .Size}},"created":{{json .CreatedAt}},"containers":{{json .Containers}}}"#,
];

pub async fn images() -> Answer<Image> {
    let output = command::run(IMAGES, command::quick()).await;
    parse_lines(output).explained().await
}

/// Full ids of the images that have a name now, by that name: "app:one".
pub async fn image_ids() -> HashMap<String, String> {
    let format = "{{.Repository}}:{{.Tag}}\t{{.ID}}";
    let command = ["docker", "image", "ls", "--no-trunc", "--format", format];
    let output = command::run(&command, command::quick()).await;
    let lines = output.text.lines();
    lines
        .filter_map(|line| line.split_once('\t'))
        .map(|(name, id)| (name.to_owned(), id.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_without_a_name_are_read() {
        let text = concat!(
            r#"{"repository":"app","tag":"one","id":"b80f6f44cf51","size":"664kB","created":"2026-12-24 20:22:26 +0100 CET","containers":"3"}"#,
            "\n",
            r#"{"repository":"\u003cnone\u003e","tag":"\u003cnone\u003e","id":"800fe8a4fc44","size":"664kB","created":"2026-12-24 20:22:27 +0100 CET","containers":"0"}"#,
            "\n",
        );
        let answer = parse_lines::<Image>(command::Output {
            text: text.into(),
            ..command::Output::default()
        });
        assert_eq!(answer.problem, None);
        assert_eq!(answer.rows.len(), 2);
        assert_eq!(answer.rows[0].full_name().as_deref(), Some("app:one"));
        assert_eq!(answer.rows[1].full_name(), None);
    }
}
