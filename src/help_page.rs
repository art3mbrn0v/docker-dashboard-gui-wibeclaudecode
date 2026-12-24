//! The Help page: version, what the program does, and advice.

use adw::gtk;
use adw::prelude::*;

use crate::ui::{plain_row, stack_of};

const ABOUT: &str = "Shows and manages Docker on this machine and watches over the containers \
    while the window is open. It uses the docker command, so it sees the same as the terminal.";

type Topic = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// Title, description and rows of every group.
const TOPICS: &[Topic] = &[
    (
        "Recommendations",
        "",
        &[
            (
                "Protect what must keep running",
                "Press the lock in the row of a container. Stopping and restarting it then asks \
                 first, and it cannot be deleted until the protection is removed. The protection \
                 works in the sections of this window, but not in a terminal.",
            ),
            (
                "Keep data in volumes",
                "Deleting a container also deletes everything written inside it. Only volumes \
                 and the image stay.",
            ),
            (
                "Give containers a health check",
                "Without one Docker knows only that a program is running, not that it works. \
                 With one this window also reports a container that runs but does not answer.",
            ),
            (
                "Set a memory limit",
                "Point at a container to see how much memory it uses. If the limit equals all \
                 memory of the machine, one container can take everything.",
            ),
            (
                "Sign in with an access token",
                "Not with your main password: a token can be revoked, and without a password \
                 store Docker keeps it almost as plain text.",
            ),
            (
                "Keep the window open",
                "Nobody watches the containers while it is closed. A minimized window is enough \
                 for notifications.",
            ),
        ],
    ),
    (
        "Sections",
        "",
        &[
            (
                "Statistics",
                "What runs and what does not, how much each container takes, ports in use, disk \
                 space and what can be freed. A click on a container shows its details. Worth a \
                 Look lists risky settings, like a port open to the network or a log without a \
                 size limit.",
            ),
            (
                "Images",
                "Every image on this machine. Find and Pull searches Docker Hub and shows the \
                 tags; for another registry write its address in front of the name. Rows named \
                 <none> have lost their name, usually after a new build, but still take disk \
                 space.",
            ),
            (
                "Containers",
                "Protect, start, stop, restart, rename, delete; then the log, the files and \
                 commands inside. The table follows Docker by itself. The red number in the \
                 sidebar counts the containers in trouble.",
            ),
            (
                "Files of a container",
                "Opens in the WORKDIR of the container. A click on a text file shows it; check \
                 marks choose several files to download. Upload copies files into the open \
                 folder, also by dropping them there. Uploaded files are lost when the \
                 container is deleted, unless the folder is a volume.",
            ),
            (
                "Commands in a container",
                "Every command starts in a new shell. For programs that ask questions press \
                 Open Terminal.",
            ),
            (
                "Volumes",
                "Places where containers keep their data. Names come at once; sizes take \
                 longer, because Docker measures the disk. The folder button shows the files \
                 and downloads them; nothing can be changed there. A deleted volume cannot be \
                 restored.",
            ),
            (
                "Networks",
                "Containers in one network find each other by name. Map shows which containers \
                 use each other. A network that is used, also by a stopped container, cannot be \
                 deleted here.",
            ),
            (
                "Builder",
                "Compose files and Dockerfiles as a form with the text beside it. The form \
                 changes only its own lines, so comments stay. Nothing is saved or started \
                 until you press the button; Ctrl+Z in the text takes a change back. Before a start \
                 the window names what can take over this machine, what is open to your network \
                 and which ports are taken.",
            ),
            (
                "Linking containers",
                "In a service switch on Uses with the name of another one. Both get into one \
                 network, the other one starts first, and its address is put into a variable. \
                 The ready-made stacks, like LAMP, are linked that way already.",
            ),
            (
                "Terminal",
                "Your own shell. Beside it an assistant explains docker commands while you type \
                 them, shows what can follow and warns before something is lost. A click types \
                 the choice, only you press Enter. The protection of containers does not hold \
                 here.",
            ),
            (
                "Schedule",
                "Clears the build cache, starts, stops, restarts or renews containers at a \
                 certain time, also while this window is closed. You have to be signed in to the \
                 desktop. Protected containers are left alone.",
            ),
            (
                "Settings",
                "Image registries and signing in to them, clearing the build cache, the shared \
                 folder, the theme, notifications, time limits.",
            ),
            (
                "Shared folder",
                "One folder of this machine for data that several containers use. The Builder \
                 adds it to a container as /shared, which can only read it. The limit warns at \
                 80% and 90% and never deletes anything. Scan looks for malware with ClamAV, if \
                 it is installed.",
            ),
        ],
    ),
    (
        "When Something Goes Wrong",
        "",
        &[
            (
                "A container failed",
                "The line above the table says what happened and when. A stop that somebody \
                 asked for is not reported, also when it was made in the terminal.",
            ),
            (
                "Docker does not answer",
                "The window stops waiting after the time from Settings, keeps showing what it \
                 knows and writes the error below. The error from the Docker service log is a \
                 hint and may have another cause: compare the time.",
            ),
        ],
    ),
    (
        "Keyboard",
        "",
        &[
            ("F5 or Ctrl+R", "Load the open section again"),
            ("Ctrl+S", "Save the file in the Builder"),
            (
                "Ctrl+Shift+C, Ctrl+Shift+V",
                "Copy and paste in the Terminal",
            ),
        ],
    ),
    (
        "Files",
        "",
        &[
            (
                "~/.config/docker-service-gui",
                "Settings, the list of protected containers and the schedule. No passwords.",
            ),
            (
                "~/.config/systemd/user",
                "Timers of the schedule, their names begin with docker-service-gui. They go \
                 away with their tasks.",
            ),
            (
                ".env beside a compose file",
                "Passwords for its containers, if you let the Builder make them. Keep it out of \
                 version control.",
            ),
            (
                "~/.docker/config.json",
                "Belongs to Docker. Sign-ins to registries are kept there.",
            ),
        ],
    ),
];

pub fn build() -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    page.add(&header());
    for (title, description, rows) in TOPICS {
        let group = adw::PreferencesGroup::builder()
            .title(*title)
            .description(*description)
            .build();
        for (title, text) in *rows {
            group.add(&plain_row(title, text));
        }
        page.add(&group);
    }
    page
}

fn header() -> adw::PreferencesGroup {
    let name = gtk::Label::builder()
        .label("Docker Services")
        .css_classes(["title-1"])
        .build();
    let version = gtk::Label::builder()
        .label(concat!("Version ", env!("CARGO_PKG_VERSION")))
        .selectable(true)
        .css_classes(["dim-label", "numeric"])
        .build();
    let about = gtk::Label::builder()
        .label(ABOUT)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .margin_top(12)
        .build();
    let content = stack_of(6);
    content.append(&name);
    content.append(&version);
    content.append(&about);
    let group = adw::PreferencesGroup::new();
    group.add(&content);
    group
}
