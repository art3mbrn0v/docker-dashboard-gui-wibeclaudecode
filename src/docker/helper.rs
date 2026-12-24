//! A small container that makes the files of a volume readable.
//!
//! A volume can be reached only through a container. This one sees nothing but the volume,
//! read-only, and has no network. It runs `cat`, which ends with its input: closing the
//! window, or the end of this program in any way, also ends and removes the container.

use std::time::Duration;

use adw::gtk::{gio, glib};
use adw::prelude::*;

use super::command::{self, Output};
use super::images::{Image, images};
use super::inspect::inspect_all;
use super::names::with_tag;

/// Marks such containers, so that the window does not list them.
pub const LABEL: &str = "local.lab.docker-service-gui.helper";
/// Where the volume is inside of it.
pub const FOLDER: &str = "/volume";
/// Small images that surely have `cat` and `ls`.
const PREFERRED: [&str; 4] = ["busybox", "alpine", "debian", "ubuntu"];
const MOST_TRIES: usize = 6;

pub struct Helper {
    /// Name of the container.
    pub name: String,
    process: gio::Subprocess,
}

impl Helper {
    /// Uses an image that is here already; nothing is pulled.
    pub async fn start(volume: &str) -> Result<Self, String> {
        // Docker would silently make a new volume with this name.
        let command = ["docker", "volume", "inspect", "--format={{.Name}}", volume];
        command::run(&command, command::quick()).await.done()?;

        let used = inspect_all().await.rows.into_iter();
        let used = used.filter(|c| c.mounts.iter().any(|mount| mount.name == volume));
        let used: Vec<String> = used.map(|c| c.config.image).collect();
        let mut last_problem = None;
        for image in candidates(&images().await.rows, &used) {
            match Self::run(volume, &image).await {
                Ok(helper) => return Ok(helper),
                Err(problem) => last_problem = Some(problem),
            }
        }
        let hint = "Looking into a volume needs an image with the program cat. \
                    Pull busybox in the section Images, it is very small.";
        Err(match last_problem {
            Some(problem) => format!("{hint}\n{problem}"),
            None => hint.to_owned(),
        })
    }

    async fn run(volume: &str, image: &str) -> Result<Self, String> {
        let name = format!("dsgui-volume-{}", glib::uuid_string_random());
        let label = format!("--label={LABEL}=1");
        let mount = format!("--mount=type=volume,source={volume},target={FOLDER},readonly");
        let name_option = format!("--name={name}");
        let command = [
            "docker",
            "run",
            "--rm",
            "--interactive",
            "--pull=never",
            &name_option,
            &label,
            &mount,
            "--network=none",
            "--read-only",
            "--user=0",
            // Only the right to read what belongs to other users.
            "--cap-drop=ALL",
            "--cap-add=DAC_READ_SEARCH",
            "--security-opt=no-new-privileges",
            "--pids-limit=32",
            "--entrypoint=cat",
            image,
        ];
        let argv = command.map(AsRef::as_ref);
        let flags = gio::SubprocessFlags::STDIN_PIPE
            | gio::SubprocessFlags::STDOUT_PIPE
            | gio::SubprocessFlags::STDERR_PIPE;
        let process = gio::Subprocess::newv(&argv, flags).map_err(|e| e.to_string())?;
        let helper = Self { name, process };
        // It works as soon as it repeats the first line.
        let answer = glib::future_with_timeout(command::quick(), helper.echo()).await;
        match answer {
            Ok(true) => Ok(helper),
            Ok(false) => Err(helper.last_words().await),
            Err(_) => Err("No answer from the helper container".to_owned()),
        }
    }

    async fn echo(&self) -> bool {
        let (Some(input), Some(output)) = (self.process.stdin_pipe(), self.process.stdout_pipe())
        else {
            return false;
        };
        let priority = glib::Priority::DEFAULT;
        let sent = input.write_all_future(b"ready\n".to_vec(), priority).await;
        let lines = gio::DataInputStream::new(&output);
        let line = lines.read_line_utf8_future(priority).await;
        sent.is_ok() && matches!(line, Ok(Some(_)))
    }

    /// Why it has ended at once.
    async fn last_words(&self) -> String {
        let Some(errors) = self.process.stderr_pipe() else {
            return String::new();
        };
        let read = errors.read_bytes_future(4000, glib::Priority::DEFAULT);
        let text = glib::future_with_timeout(Duration::from_secs(2), read).await;
        let text = text.ok().and_then(Result::ok);
        let text = text.map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned());
        let output = Output {
            problem: text,
            ..Output::default()
        };
        output.done().err().unwrap_or_default()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if let Some(input) = self.process.stdin_pipe() {
            let _ = input.close(gio::Cancellable::NONE);
        }
    }
}

/// Images to try, the most promising first: small known ones, then those that already work
/// with this volume.
fn candidates(images: &[Image], used: &[String]) -> Vec<String> {
    let mut names: Vec<String> = images.iter().filter_map(Image::full_name).collect();
    let rank = |name: &String| {
        let known = PREFERRED
            .iter()
            .position(|known| name.split(':').next() == Some(*known));
        let is_used = used.iter().any(|used| with_tag(used) == *name);
        match known {
            Some(place) => place,
            None if is_used => PREFERRED.len(),
            None if name.contains("alpine") => PREFERRED.len() + 1,
            None => PREFERRED.len() + 2,
        }
    };
    names.sort_by_key(rank);
    names.truncate(MOST_TRIES);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_images_are_tried_first() {
        let image = |repository: &str, tag: &str| Image {
            repository: repository.into(),
            tag: tag.into(),
            id: String::new(),
            size: String::new(),
            created: String::new(),
            containers: String::new(),
        };
        let images = [
            image("other", "1"),
            image("nginx", "alpine"),
            image("<none>", "<none>"),
            image("postgres", "latest"),
            image("busybox", "stable"),
        ];
        assert_eq!(
            candidates(&images, &["postgres".to_owned()]),
            [
                "busybox:stable",
                "postgres:latest",
                "nginx:alpine",
                "other:1"
            ]
        );
        assert!(candidates(&[], &[]).is_empty());
    }
}
