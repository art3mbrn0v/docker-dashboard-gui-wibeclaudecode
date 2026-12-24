//! Runs commands with a time limit and explains their failures.

use std::cell::Cell;
use std::ffi::OsStr;
use std::future::poll_fn;
use std::path::Path;
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use adw::gtk::{gio, glib};
use adw::prelude::*;

use super::answer::short_error;

/// What a command printed, and what went wrong if it did not end well.
/// Both can be present: a failed command may still have printed something useful.
#[derive(Debug, Default)]
pub struct Output {
    pub text: String,
    pub problem: Option<String>,
    /// The command was killed because the time was up.
    pub timed_out: bool,
}

impl Output {
    /// Whether the command has worked, or Docker's reason in short.
    pub fn done(self) -> Result<(), String> {
        self.problem
            .map_or(Ok(()), |problem| Err(short_error(&problem)))
    }
}

thread_local! {
    /// Seconds for quick and for slow commands, from the settings.
    static LIMITS: Cell<(u32, u32)> = const { Cell::new((15, 120)) };
}

pub fn set_limits(quick: u32, slow: u32) {
    LIMITS.set((quick.max(1), slow.max(1)));
}

/// Time limit for commands that normally answer at once.
pub fn quick() -> Duration {
    limit(LIMITS.get().0)
}

/// Time limit for work that may honestly be long: measuring the disk, or stopping
/// a container that was given time to finish.
pub fn slow() -> Duration {
    limit(LIMITS.get().1)
}

/// `DOCKER_SERVICE_GUI_TIMEOUT` (whole seconds) replaces every limit.
fn limit(seconds: u32) -> Duration {
    let custom = std::env::var("DOCKER_SERVICE_GUI_TIMEOUT")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value| *value > 0);
    Duration::from_secs(custom.unwrap_or(u64::from(seconds)))
}

/// What a command may need besides its arguments.
#[derive(Clone, Copy, Default)]
pub struct Setup<'a> {
    pub folder: Option<&'a Path>,
    /// For its standard input. Secrets go this way: arguments are visible to other users.
    pub input: Option<&'a str>,
    pub environment: &'a [(&'a str, &'a str)],
}

/// Runs a command. When the time is up the command is killed.
pub async fn run<S: AsRef<OsStr>>(command: &[S], limit: Duration) -> Output {
    run_with(command, Setup::default(), limit).await
}

pub async fn run_with<S: AsRef<OsStr>>(command: &[S], setup: Setup<'_>, limit: Duration) -> Output {
    let raw = collect(command, setup, limit).await;
    Output {
        text: String::from_utf8_lossy(&raw.bytes).into_owned(),
        problem: raw.problem,
        timed_out: raw.timed_out,
    }
}

/// For output that may be anything, not only text.
pub async fn run_for_bytes<S: AsRef<OsStr>>(
    command: &[S],
    limit: Duration,
) -> Result<Vec<u8>, String> {
    let raw = collect(command, Setup::default(), limit).await;
    raw.problem
        .map_or(Ok(raw.bytes), |problem| Err(short_error(&problem)))
}

/// Like [`Output`], before the bytes are taken for text.
#[derive(Default)]
struct Raw {
    bytes: Vec<u8>,
    problem: Option<String>,
    timed_out: bool,
}

/// No honest answer is that long. A program inside of a container could print forever, and
/// all of it would have to be kept in memory.
const LARGEST: usize = 64 << 20;

async fn collect<S: AsRef<OsStr>>(command: &[S], setup: Setup<'_>, limit: Duration) -> Raw {
    let argv: Vec<&OsStr> = command.iter().map(AsRef::as_ref).collect();
    let name = argv[0].to_string_lossy();
    let failed = |problem: String| Raw {
        problem: Some(problem),
        ..Raw::default()
    };
    let mut flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    if setup.input.is_some() {
        flags |= gio::SubprocessFlags::STDIN_PIPE;
    }
    let launcher = gio::SubprocessLauncher::new(flags);
    if let Some(folder) = setup.folder {
        launcher.set_cwd(folder);
    }
    for (name, value) in setup.environment {
        launcher.setenv(name, value, true);
    }
    let process = match launcher.spawn(&argv) {
        Ok(process) => process,
        Err(e) => return failed(format!("Cannot run {name}: {e}")),
    };
    // All at once: a program may wait until somebody reads what it prints.
    let talk = async {
        let output = both(
            read_all(process.stdout_pipe(), &process),
            read_all(process.stderr_pipe(), &process),
        );
        let ((), streams) = both(send(process.stdin_pipe(), setup.input), output).await;
        // An error here means only that nobody can tell how it has ended.
        let _ = process.wait_future().await;
        streams
    };
    let (out, err) = match glib::future_with_timeout(limit, talk).await {
        Ok((Some(out), Some(err))) => (out, err),
        Ok(_) => return failed(format!("The answer of {name} is too long")),
        Err(_) => {
            process.force_exit();
            let problem = format!("No answer from {name} within {} s", limit.as_secs());
            return Raw {
                timed_out: true,
                ..failed(problem)
            };
        }
    };
    let problem = (!process.is_successful()).then(|| match String::from_utf8_lossy(&err).trim() {
        "" => format!("{name} failed without a message"),
        text => text.to_owned(),
    });
    Raw {
        bytes: out,
        problem,
        timed_out: false,
    }
}

/// A pipe that is ready takes at least so much (PIPE_BUF). Writing more would stop this whole
/// program until the other one reads.
const SURE_TO_FIT: usize = 4096;

async fn send(pipe: Option<gio::OutputStream>, input: Option<&str>) {
    let (Some(pipe), Some(input)) = (pipe, input) else {
        return;
    };
    for part in input.as_bytes().chunks(SURE_TO_FIT) {
        let sent = pipe.write_all_future(part.to_vec(), glib::Priority::DEFAULT);
        if sent.await.is_err() {
            break; // It has ended without reading everything, and says itself why.
        }
    }
    let _ = pipe.close_future(glib::Priority::DEFAULT).await;
}

/// Everything the program prints. If that is too much, it is killed, and there is nothing.
async fn read_all(pipe: Option<gio::InputStream>, process: &gio::Subprocess) -> Option<Vec<u8>> {
    let mut all = Vec::new();
    let pipe = pipe?;
    // A pipe that breaks is one that has ended.
    while let Ok(bytes) = pipe
        .read_bytes_future(64 << 10, glib::Priority::DEFAULT)
        .await
    {
        if bytes.is_empty() {
            break;
        }
        all.extend_from_slice(&bytes);
        if all.len() > LARGEST {
            process.force_exit();
            return None;
        }
    }
    Some(all)
}

/// Waits for two pieces of work that go on at the same time.
async fn both<A, B>(first: impl Future<Output = A>, second: impl Future<Output = B>) -> (A, B) {
    let (mut first, mut second) = (pin!(first), pin!(second));
    let (mut a, mut b) = (None, None);
    poll_fn(move |context| {
        if a.is_none()
            && let Poll::Ready(done) = first.as_mut().poll(context)
        {
            a = Some(done);
        }
        if b.is_none()
            && let Poll::Ready(done) = second.as_mut().poll(context)
        {
            b = Some(done);
        }
        match (a.take(), b.take()) {
            (Some(a), Some(b)) => Poll::Ready((a, b)),
            rest => {
                (a, b) = rest;
                Poll::Pending
            }
        }
    })
    .await
}

/// Starts a command that keeps printing lines. Its errors are not kept.
pub fn stream<S: AsRef<OsStr>>(
    command: &[S],
) -> Result<(gio::Subprocess, gio::DataInputStream), glib::Error> {
    let argv: Vec<&OsStr> = command.iter().map(AsRef::as_ref).collect();
    let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
    let process = gio::Subprocess::newv(&argv, flags)?;
    let out = process.stdout_pipe().expect("stdout was asked for");
    Ok((process, gio::DataInputStream::new(&out)))
}

/// Adds what the Docker service on this machine says about itself.
pub async fn explain(problem: String) -> String {
    // Another Docker was chosen, so the local service has nothing to do with it.
    if std::env::var_os("DOCKER_HOST").is_some() {
        return problem;
    }
    let limit = Duration::from_secs(3);
    let state = run(&["systemctl", "is-active", "docker.service"], limit).await;
    let log = run(
        &[
            "journalctl",
            "--unit=docker.service",
            "--since=-10min",
            "--lines=2000",
            "--output=cat",
            "--no-pager",
            "--quiet",
        ],
        limit,
    )
    .await;

    let mut lines = vec![problem];
    let state = state.text.trim();
    if !state.is_empty() && state != "active" {
        lines.push(format!("The Docker service is not running: {state}"));
    }
    if let Some((time, error)) = last_service_error(&log.text) {
        lines.push(format!(
            "Last error in the Docker service log, {time}: {error}"
        ));
    }
    lines.join("\n")
}

/// Time (HH:MM) and text of the newest error in Docker's `key="value"` log lines.
fn last_service_error(log: &str) -> Option<(String, String)> {
    let line = log
        .lines()
        .rev()
        .find(|line| line.contains(" level=error ") || line.contains(" level=fatal "))?;
    let time = field(line, "time")?.get(11..16)?.to_owned();
    let message = field(line, "msg")?;
    let text = match field(line, "error") {
        Some(error) => format!("{message}: {error}"),
        None => message,
    };
    Some((time, text))
}

/// Value of `name="..."`, with the escaped quotes inside restored.
fn field(line: &str, name: &str) -> Option<String> {
    let start = format!("{name}=\"");
    let at = if line.starts_with(&start) {
        0
    } else {
        line.find(&format!(" {start}"))? + 1
    };
    let mut value = String::new();
    let mut chars = line[at + start.len()..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(value),
            '\\' => value.extend(chars.next()),
            _ => value.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = concat!(
        r#"time="2026-12-24T20:20:01.1+01:00" level=error msg="old""#,
        "\n",
        r#"time="2026-12-24T20:22:36.7+01:00" level=error msg="check failed" error="desc = \"transport\"""#,
        "\n",
        r#"time="2026-12-24T20:23:00.0+01:00" level=info msg="level is fine""#,
        "\n",
    );

    fn wait<T>(work: impl Future<Output = T>) -> T {
        glib::MainContext::new().block_on(work)
    }

    #[test]
    fn a_command_gets_what_it_needs() {
        // More than fits into a pipe, in both directions at the same time.
        let long = "x".repeat(1_000_000);
        let setup = Setup {
            folder: Some(Path::new("/usr")),
            input: Some(&long),
            environment: &[("WORD", "hello")],
        };
        let script = "pwd; echo $WORD; cat; echo problem >&2; exit 3";
        let limit = Duration::from_secs(20);
        let output = wait(run_with(&["sh", "-c", script], setup, limit));
        assert_eq!(output.text, format!("/usr\nhello\n{long}"));
        assert_eq!(output.problem.as_deref(), Some("problem"));
    }

    #[test]
    fn commands_that_do_not_end_are_stopped() {
        let limit = Duration::from_millis(300);
        let slow = wait(run(&["sleep", "20"], limit));
        assert!(slow.timed_out && slow.problem.is_some());
        let endless = wait(run(&["yes"], Duration::from_secs(20)));
        assert!(!endless.timed_out);
        assert_eq!(
            endless.problem.as_deref(),
            Some("The answer of yes is too long")
        );
        let missing = wait(run(&["no-such-program"], limit));
        assert!(missing.problem.unwrap().starts_with("Cannot run no-such"));
    }

    #[test]
    fn newest_service_error_is_found() {
        let (time, text) = last_service_error(LOG).unwrap();
        assert_eq!(time, "20:22");
        assert_eq!(text, r#"check failed: desc = "transport""#);
    }

    #[test]
    fn log_without_errors_gives_nothing() {
        assert_eq!(last_service_error(""), None);
        assert_eq!(
            last_service_error(r#"time="2026-12-24T20:23:00+01:00" level=info msg="ok""#),
            None
        );
        assert_eq!(last_service_error("garbage level=error more"), None);
    }
}
