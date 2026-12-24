//! Volumes. Their names come at once, their sizes only after measuring the disk.

use serde::Deserialize;

use super::answer::{Answer, parse_array, parse_lines};
use super::{COMPOSE_PROJECT, command};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Volume {
    pub name: String,
    pub driver: String,
    pub size: String,
    /// Number of containers that use the volume, stopped ones included.
    pub links: String,
    labels: String,
}

impl Volume {
    /// Compose project; empty for volumes made in another way.
    pub fn project(&self) -> &str {
        self.labels
            .split(',')
            .find_map(|label| label.strip_prefix(COMPOSE_PROJECT)?.strip_prefix('='))
            .unwrap_or_default()
    }
}

/// Quick, but leaves "N/A" in place of the size and the number of containers.
const VOLUME_NAMES: &[&str] = &["docker", "volume", "ls", "--format", "{{json .}}"];

/// The same volumes with nothing missing. Docker measures the disk for it,
/// so it may take a while with a lot of data.
const VOLUMES: &[&str] = &[
    "docker",
    "system",
    "df",
    "-v",
    "--format",
    "{{json .Volumes}}",
];

/// Hands the names to `early` as soon as they are known, then measures the volumes.
/// If measuring fails, the answer still lists the volumes, without their sizes.
pub async fn volumes(early: impl FnOnce(Vec<Volume>)) -> Answer<Volume> {
    let names = parse_lines(command::run(VOLUME_NAMES, command::quick()).await);
    if names.problem.is_some() || names.rows.is_empty() {
        return names.explained().await;
    }
    early(names.rows.clone());
    let measured = parse_array(command::run(VOLUMES, command::slow()).await);
    let Some(problem) = measured.problem else {
        return measured;
    };
    let answer = Answer {
        rows: names.rows,
        problem: Some(format!("Volume sizes are unknown. {problem}")),
    };
    answer.explained().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_volumes_with_and_without_a_project() {
        let text = r#"[
            {"Availability":"N/A","Driver":"local","Labels":"a=b,com.docker.compose.project=demo","Links":"2","Name":"data","Size":"3MB"},
            {"Availability":"N/A","Driver":"local","Labels":"com.docker.volume.anonymous=","Links":"0","Name":"ff50","Size":"0B"}
        ]"#;
        let volumes: Vec<Volume> = serde_json::from_str(text).unwrap();
        assert_eq!(volumes[0].project(), "demo");
        assert_eq!(
            (volumes[0].links.as_str(), volumes[0].size.as_str()),
            ("2", "3MB")
        );
        assert_eq!(volumes[1].project(), "");
    }
}
