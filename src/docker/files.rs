//! Files of a container. Copying is `docker cp`, which also works while the container is
//! stopped; looking through folders needs a running one with `ls` inside.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::command;

/// WORKDIR of the container, where its program starts.
pub async fn work_dir(id: &str) -> String {
    let format = "--format={{.Config.WorkingDir}}";
    let command = ["docker", "inspect", "--type=container", format, id];
    let output = command::run(&command, command::quick()).await;
    join("/", output.text.trim())
}

/// Names in a folder, folders first; `ls` marks them with a slash at the end.
/// The names may come together with a problem, if only a part could be read.
pub async fn list(id: &str, folder: &str) -> (Vec<String>, Result<(), String>) {
    let command = ["docker", "exec", id, "ls", "-1Ap", "--", folder];
    let output = command::run(&command, command::quick()).await;
    let mut names: Vec<String> = output.text.lines().map(str::to_owned).collect();
    names.sort_by_key(|name| (!name.ends_with('/'), name.to_lowercase()));
    (names, output.done())
}

/// So much of a file is shown.
const PREVIEW: usize = 100_000;

/// The beginning of a text file, and whether that is all of it.
pub async fn read(id: &str, path: &str) -> Result<(String, bool), String> {
    let size = (PREVIEW + 1).to_string();
    let command = ["docker", "exec", id, "head", "-c", &size, "--", path];
    let bytes = command::run_for_bytes(&command, command::quick()).await?;
    let is_all = bytes.len() <= PREVIEW;
    let text = as_text(&bytes[..bytes.len().min(PREVIEW)]);
    let text = text.ok_or("This is not a text file. It can be downloaded.")?;
    Ok((text.to_owned(), is_all))
}

/// Text that may have been cut in the middle of a letter.
fn as_text(bytes: &[u8]) -> Option<&str> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) if e.error_len().is_none() => std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    (!text.contains('\0')).then_some(text)
}

/// Copies a file or a folder of this machine into a folder of the container.
pub async fn upload(id: &str, source: &Path, folder: &str) -> Result<(), String> {
    // The slash at the end: Docker must not make a file with the name of the folder.
    let target = format!("{id}:{}/", folder.trim_end_matches('/'));
    copy(source.as_os_str(), target.as_ref()).await
}

/// Copies a file or a folder of the container to a place on this machine.
pub async fn download(id: &str, path: &str, target: &Path) -> Result<(), String> {
    copy(format!("{id}:{path}").as_ref(), target.as_os_str()).await
}

/// Of a link the file behind it is copied. The link itself would lead to a place on the other
/// side, and a container could choose which one.
async fn copy(from: &OsStr, to: &OsStr) -> Result<(), String> {
    let words = ["docker", "cp", "--quiet", "--follow-link"].map(OsString::from);
    let command = [&words[..], &[from.to_owned(), to.to_owned()]].concat();
    command::run(&command, command::slow()).await.done()
}

/// A path inside the container without "." and "..".
pub fn join(folder: &str, name: &str) -> String {
    let whole = if name.starts_with('/') {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_told_from_other_files() {
        assert_eq!(as_text("caf\u{e9}".as_bytes()), Some("caf\u{e9}"));
        // Cut in the middle of the last letter.
        assert_eq!(as_text(&"caf\u{e9}".as_bytes()[..4]), Some("caf"));
        assert_eq!(as_text(b"\x89PNG\0"), None);
        assert_eq!(as_text(b"a\0b"), None);
        assert_eq!(as_text(b""), Some(""));
    }

    #[test]
    fn paths_stay_inside_and_clean() {
        assert_eq!(join("/", ""), "/");
        assert_eq!(join("/app", "src"), "/app/src");
        assert_eq!(join("/app/src", ".."), "/app");
        assert_eq!(join("/", "../.."), "/");
        assert_eq!(join("/app", "/etc//nginx/"), "/etc/nginx");
    }
}
