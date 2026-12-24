//! What Docker keeps of earlier builds.

use super::answer::short_error;
use super::command::{self, Output};

/// Disk space taken by the build cache, for example "1.78MB".
pub async fn size() -> Result<String, String> {
    total(command::run(&["docker", "buildx", "du"], command::quick()).await)
}

/// Deletes the whole build cache and returns how much was freed. Images, containers
/// and volumes are not touched.
pub async fn clear() -> Result<String, String> {
    let command = ["docker", "builder", "prune", "--all", "--force"];
    let output = command::run(&command, command::slow()).await;
    if output.timed_out {
        let problem = output.problem.unwrap_or_default();
        return Err(format!("{problem}. Docker may still finish it later"));
    }
    total(output)
}

/// The size from the last line, "Total: 1.78MB".
fn total(output: Output) -> Result<String, String> {
    if let Some(problem) = output.problem {
        return Err(short_error(&problem));
    }
    output
        .text
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("Total:"))
        .map(|size| size.trim().to_owned())
        .ok_or_else(|| "Docker did not say the size of the build cache".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_size_is_in_the_last_line() {
        let output = |text: &str| Output {
            text: text.into(),
            ..Output::default()
        };
        let text =
            "ID  RECLAIMABLE  SIZE\nabc  true  1.7MB\nReclaimable:\t1.7MB\nTotal:\t\t1.78MB\n";
        assert_eq!(total(output(text)).as_deref(), Ok("1.78MB"));
        assert!(total(output("something else")).is_err());
    }
}
