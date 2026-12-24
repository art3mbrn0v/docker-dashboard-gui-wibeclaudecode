# docker-service-gui

A desktop window for Docker on this machine. Written in Rust with GTK 4 and libadwaita.
Actions on whole groups are meant to go through `dsctl` (`~/Labolatory/docker-services`).

**Status:** version 0.4.0. Sections Statistics, Images, Containers, Volumes, Networks, Builder,
Terminal, Schedule, Settings, Help and Exit.

## Design

- Sections are on the left, the table of the open section is on the right.
- Plain lists come straight from the `docker` command, which already knows the current
  context and `DOCKER_HOST`.
- Actions on groups will go through `dsctl`, so the terminal and the window always
  follow the same rules.
- Volumes may load slowly, because Docker measures the disk for their sizes. A wait longer
  than 0.3 s shows a spinner with a text; there is no progress bar, as Docker does not say
  how far it is.
- Every request has a time limit: 15 s for lists, 120 s for long work; Settings change them.
  `DOCKER_SERVICE_GUI_TIMEOUT` (seconds) replaces both.
- What could be loaded is always shown. A line under the table says what is missing or
  that the rows are old; a full error page appears only when there is nothing to show.
  Next to the error is the newest error from the Docker service log of the last
  10 minutes. It is a hint: Docker may have logged it for another reason.
- Buttons act on one container with `docker start`, `stop`, `restart` and `rm`; the limit is 120 s.
  A failure stays on the screen until it is dismissed or the action is tried again. After
  a start the table is read twice, to catch a container that fails at once.
- A protected container (the lock in its row) is stopped or restarted only after a question
  and cannot be deleted until the protection is removed. Deleting is offered for stopped
  containers only and always asks. The protection works in this window only: `docker` and
  `dsctl` in the terminal do not know about it.
- Protected names are in `~/.config/docker-service-gui/protected.json`. Names are used
  because Compose changes the id when it recreates a container. If the file cannot be read,
  every container counts as protected.
- The line under the container table shows the resources of the container under the
  pointer. Only that one is measured, about every two seconds, and only while the pointer
  stays there.
- Registries: signing in and out is `docker login` and `docker logout`, so it is shared with
  the terminal. This program never stores a password and passes it through standard input.
  Without a credential helper Docker keeps it in `~/.docker/config.json`, base64 only; the
  window warns about it and takes the read permission from other users before a sign-in.
- Clearing the build cache is `docker builder prune --all`, always after a question. It does
  not touch images, containers and volumes.
- Settings are in `~/.config/docker-service-gui/settings.json`: registry addresses and
  descriptions, notifications, time limits.
- A watcher listens to `docker events` while the window is open. It keeps the container
  table fresh, shows the number of containers in trouble in the sidebar, and writes every
  new incident above the sections. A desktop notification is sent only when the window
  does not have the focus. Nothing watches when the window is closed.
- A stop that somebody asked for is not an incident; Docker reports a `kill` before it.
  Three failures within 5 minutes are reported once as a loop.
- The watcher also reads the whole list every minute, and after a lost connection it
  compares the list with the last one, to find what broke unseen.
- Statistics loads its parts one by one, so a slow or broken one does not hide the others.
  Containers and their load are read again every 10 s while the page is open; the disk is
  measured only on opening and on Refresh. "Worth a Look" comes from `docker inspect`.
- Searching Docker Hub uses the site itself through `curl`, because `docker search` gives
  neither logos nor tags. The search address (`/api/search/v3`) is what the site uses and is
  not documented, so it may change. Only PNG and JPEG logos of a
  limited size from the sites of Docker Hub are shown.
- Deleting always asks. A network used by a stopped container cannot be deleted in the window:
  Docker would allow it, and the container could not start again.
- Long commands (pull, build, start, log, commands in a container) have no time limit; their
  output is shown as it comes and they can be stopped. They end with the window.
- Files are copied with `docker cp`. Looking through folders is `ls` inside the container, so
  it needs a running container with `ls`; uploading works without it.
- The files of a volume are read through a small container of its own: read-only, without a
  network, from an image that is here already. It is hidden from the tables and ends with
  its window, also if the program is killed.
- Builder: the text is what counts, the form only edits it. `src/builder/compose/` changes single
  lines, reads the result again and refuses the change if anything else has become different.
  Places written in a form it does not know (`{a: b}`, long port syntax) are left to the text.
- A cleared field removes its key only when the focus leaves it (`src/builder/later.rs`); otherwise
  retyping a value would move the key to the end and lose its comment.
- Volumes and networks used by a service are listed at the top level automatically, because
  Compose refuses them otherwise. Only entries made by the form are removed again.
- Starting a compose file always asks. The question names protected containers it may replace,
  services that can take over this machine or are open to the network, and ports that are
  taken already. Looking at a file fetches nothing from other servers, only starting it does.
- Links between containers: a common network, a start order and an address in a variable.
  One switch in the form sets all three; `docs/links.md` describes the rules.
- Ready-made stacks have no password in them. After saving, the window offers random ones and
  puts them into `.env`, readable only by the user. Nothing that exists is replaced.
- Terminal: VTE, the terminal of GNOME, runs the shell of the user. The assistant only reads the
  line at the cursor, while the shell waits for a command, and it never presses Enter.
  Explanations are the texts of `docker … --help` of the installed version; names of
  containers and images come from `docker __complete`, which the shells use for Tab. Values of
  options are not passed on, because they may be secret. A command on several lines, joined
  with backslashes, is not understood.
- Schedule: the clock is systemd's. Every task is a timer of the user which starts this
  program with `--run-task ID`, so the window need not be open, but the program has to stay
  where it was when the window was open last. `tools/install.sh` gives it a fixed place.
  Protected containers are refused, and a failure sends
  a desktop notification.
- Renewing a container pulls its image and lets Compose make it again, so it works only for
  containers of Compose projects whose files are on this machine. What was stopped stays
  stopped.
- The shared folder is an ordinary folder of this machine that the Builder adds to a container
  read-only. Docker cannot limit it: the limit only warns, nothing is deleted or stopped.
- Scanning the shared folder needs `clamscan` from ClamAV; without it the button is off and
  says what to install. Files are only read. A file too large to be checked counts as a find.
- Images and Volumes are loaded when their section opens and on Refresh (F5 or Ctrl+R).

## Security

Who may use Docker is as powerful as root here. What the window protects against, and what not, is
in [docs/security.md](docs/security.md).

## Requirements

Debian 13: `libgtk-4-dev`, `libadwaita-1-dev` and `libvte-2.91-gtk4-dev`; `curl` for the search;
systemd for the schedule; `clamav`, if the shared folder is to be scanned. The Rust version is
pinned in `rust-toolchain.toml`.

## Installing

```sh
sh tools/install.sh            # build and put it into the menu, for this user only
sh tools/install.sh --remove   # remove it; settings stay
```

The program goes to `~/.local/bin`, its launcher and icon to `~/.local/share`. Running it again
installs a newer version over the old one.

## Commands

```sh
cargo run                      # open the window
docker compose -f dev/compose.yml up -d      # sample containers to look at
docker compose -f dev/compose.yml down -v    # remove them and their volume
sh tools/check.sh              # format, lints, tests, dependencies
sh tools/check.sh --window     # plus the tests that open the window, on an invisible screen
```

What changed between versions is in `CHANGELOG.md`; every version has a git tag. The check
needs `gnome-shell` and `dbus-run-session` for its invisible screen; without them the windows
open on the desktop.

## Layout

Each folder of `src/` is one part of the window. `docker/` knows nothing about widgets, and
`ui/` knows nothing about Docker except the names it checks in a question.

| Path | What it is |
|---|---|
| `src/main.rs` | start-up; a second launch raises the existing window |
| `src/window.rs` | the main window: sidebar, header bar, closing |
| `src/help_page.rs` | the Help page; its texts must follow the program |
| `src/docker/` | everything asked of Docker, one file per subject |
| `src/docker/command.rs`, `answer.rs` | running a command with a time limit, reading what it prints |
| `src/docker/hub.rs`, `registry.rs` | Docker Hub; registries, `docker login` and `docker logout` |
| `src/docker/inspect.rs`, `risks.rs` | details of containers; what gives power over the machine |
| `src/docker/projects.rs`, `preview.rs` | compose files: reading one, and what to know before it is started |
| `src/docker/helper.rs` | the container that reads a volume |
| `src/docker/names.rs`, `units.rs` | checking names, reading and writing sizes |
| `src/ui/` | pieces that pages and dialogs are made of, and `on` for signal handlers |
| `src/ui/table.rs`, `message_bar.rs` | a sortable table for any kind of row, the red line |
| `src/ui/ask.rs`, `job.rs`, `output.rs` | questions, a dialog for a long command, its output |
| `src/ui/turn.rs` | drops late answers to old requests |
| `src/lists/section.rs` | a section with a table: loading, empty and error pages |
| `src/lists/images.rs`, `containers.rs`, `volumes.rs`, `networks.rs` | the four tables |
| `src/lists/actions.rs`, `removal.rs`, `usage.rs` | buttons in the rows, the line with resources |
| `src/lists/search_dialog.rs`, `files_dialog/`, `exec_dialog.rs` | finding images; files of a container or a volume, commands |
| `src/lists/details_dialog.rs` | what `docker inspect` knows about one container, in words |
| `src/builder/mod.rs`, `start_page.rs`, `file.rs` | the Builder: the editor, what is shown before, opening and saving |
| `src/builder/source.rs`, `later.rs` | the text that a form edits, and when it does |
| `src/builder/compose_form.rs`, `entries_form.rs`, `dockerfile_form.rs` | the forms |
| `src/builder/compose/`, `yaml.rs`, `dockerfile.rs` | changes in the text, without any window |
| `src/builder/connect.rs`, `known.rs` | linking two services; ports and variables of common images |
| `src/builder/stacks.rs`, `companions.rs` | ready-made stacks; passwords and first files beside them |
| `src/links/` | which containers use each other, and the map of it |
| `src/terminal/` | the shell; `advice.rs` puts together what the assistant says, `panel.rs` shows it |
| `src/schedule/` | tasks; `units.rs` writes the timers of systemd, `runner.rs` does the work |
| `src/shared_folder/` | its size and limit, the banner, the scan |
| `src/settings/` | the Settings page, the registry form, the JSON files, protected containers |
| `src/statistics/` | the Statistics page; `facts.rs` has its numbers and its advice, `groups.rs` shows them |
| `src/watch/` | listens to events: badge, incidents, notifications; `tracker.rs` decides what is trouble |
| `tests/window.rs` | opens every section; `GUI_SNAPSHOT=DIR` also saves pictures there |
| `tests/fake_docker.rs`, `tests/fake-docker/` | the window on a fake Docker: slow, stuck, half working |
| `tests/dev_containers.rs` | clicks the buttons on the sample containers; run by hand |
| `tests/dev_tools.rs`, `dev_images.rs`, `dev_stack.rs` | search, files, images, the Builder on real Docker; run by hand |
| `tests/dev_terminal.rs` | the assistant with the real shell and Docker, run by hand with `SHELL=/bin/bash` or another one |
| `tools/press-keys.py` | presses real keys in the terminal on the invisible screen; run by hand |
| `tests/dev_schedule.rs` | one timer of the real systemd; run by hand, takes a minute |
| `tools/check.sh` | all checks in one command; `window-tests.sh` and `jobs.sh` are its parts |
| `tools/hidden-screen.sh` | runs a command whose windows open on an invisible screen |
| `tools/install.sh`, `data/` | installing for this user; the icon |
| `dev/compose.yml` | sample containers in different states |
| `deny.toml` | rules for third-party crates |

## Next

1. Start, stop and restart of whole groups, through `dsctl`.
2. A "Problems" view based on `dsctl --analyze`.
