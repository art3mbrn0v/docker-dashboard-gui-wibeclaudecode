# Security

## What is trusted

Whoever may use the Docker socket is as powerful as root on this machine. That is how Docker
works, and this program changes nothing about it: it runs as the user and does only what the
user could do with `docker` in a terminal.

Trusted are the user, Docker itself and the settings files of the user. **Not trusted** is
everything that others have written: images and the programs in them, names of files inside of
containers, labels, logs, compose files and Dockerfiles from elsewhere, and what Docker Hub
answers.

## What is done about it

| Danger | Protection | Where |
|---|---|---|
| A name is taken for an option or a second command | No shell is used. Names that come from outside are checked, or stand after `--` | `docker/names.rs`, `schedule/runner.rs` |
| A download from a container is written to another place | Links are followed inside of the container, never copied. A target that is a link is refused | `docker/files.rs`, `lists/files_dialog.rs` |
| A program in a container prints without an end | An answer is cut off at 64 MB, a line at 10,000 bytes, a folder at 2,000 rows; every command has a time limit | `docker/command.rs`, `ui/output.rs` |
| Codes for the terminal in a log | They are removed | `ui/output.rs` |
| Foreign text is shown as markup | It is shown as plain text or escaped | `ui::plain_row` |
| Looking into a volume changes it | The helper container mounts it read-only, has no network and only the right to read | `docker/helper.rs` |
| Looking at a compose file contacts other servers | Parts from other servers are fetched only after the question before the start, which names them | `docker/projects.rs` |
| A compose file takes over the machine | Before the start the window names services with all rights, with the Docker socket, the root folder or every process, with the network of this machine, and open ports | `docker/preview.rs`, `docker/risks.rs` |
| An image has labels as if Compose had made its container, and names a file of somebody else | Getting the newest image works only with compose files on this machine. Compose itself would also take an address like `oci://…` there | `schedule/runner.rs` |
| A logo from Docker Hub leads elsewhere or fills the memory | Only known sites, HTTPS, PNG or JPEG, at most 1 MB and 2048 pixels | `docker/hub.rs` |
| Passwords are visible | `docker login` gets them through its standard input, and Docker or its password store keeps them. New ones for `.env` come from `/dev/urandom`, and the file gets the mode 0600. In details of a container they are hidden | `docker/registry.rs`, `builder/companions.rs`, `lists/details_dialog.rs` |
| The assistant of the terminal gives something away | Values of options are not passed to `docker __complete`, and nothing is asked if the command goes to another machine | `terminal/offers.rs` |
| The assistant runs something | It types only letters, digits and `._-/:@=,+`, and never Enter | `terminal/line.rs`, `terminal/page.rs` |
| A task of the schedule hurts something | Protected containers are refused; ids and names are checked again before the work; the service has `NoNewPrivileges` | `schedule/` |
| A dependency has a known hole | `cargo deny` checks advisories, licenses and sources in every `tools/check.sh`; versions are fixed in `Cargo.lock` | `deny.toml` |

`unsafe` code is forbidden in this project. The libraries (GTK, VTE) come from Debian and get
their security updates from there.

## What it does not protect against

- The protection of a container works in this window only. A terminal, also the one inside of the
  window, and other programs can stop or delete it.
- The limit of the shared folder only warns. A scan finds only what ClamAV knows.
- A downloaded folder can contain links. They lead to places on this machine, as with `docker cp`.
- Checking a Dockerfile by hand and building it run what its first line `# syntax=` names, inside
  of BuildKit. Docker does the same in the terminal.
- Passwords in the environment of a container are visible to everybody who may use Docker.
- Without a password store Docker keeps passwords of registries almost as plain text. The window
  says so when signing in.
