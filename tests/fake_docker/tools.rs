//! Networks, search, logs, commands, files, statistics and the Builder.

use std::fs;
use std::path::{Path, PathBuf};

use adw::gtk::{self, gdk, gio, glib};
use adw::prelude::*;

use crate::common::{Ui, find_where, pause, snapshot, wait_until};

const NAMELESS: &str = "3f2a9c1be07d4458a6120f9be3c7d8514e6fa0b2c93d7e18f5a4b6c0d9e2f731";

fn folder() -> PathBuf {
    std::env::var_os("DOCKER_CONFIG")
        .expect("DOCKER_CONFIG")
        .into()
}

fn read(name: &str) -> String {
    fs::read_to_string(folder().join(name)).unwrap_or_default()
}

pub async fn tools(ui: Ui) {
    // Statistics is the first page.
    wait_until(|| ui.sees("12.50% CPU"), "Statistics").await;
    wait_until(|| ui.sees("2MB can be freed"), "Statistics").await;
    assert!(ui.sees("1 running, 1 not running, 1 in trouble"));
    assert!(ui.sees("web (2 times)") && ui.sees("web (80)") && ui.sees("No memory limit"));
    assert!(ui.sees("Runs an older image") && !ui.sees("Health check fails"));
    assert!(ui.sees("22.9kB / 1.68kB") && ui.sees("Some containers may take all memory"));
    assert!(ui.sees("web, 80/tcp inside"), "ports in use");
    snapshot(&ui.win, "statistics-fake");
    ui.activate_row("job");
    wait_until(|| ui.sees("3: the program reported an error"), "details").await;
    ui.close_dialog().await;

    let section = ui.open("Networks");
    wait_until(|| section.rows() == 2, "Networks").await;
    assert!(
        !ui.button("Cannot delete bridge: it belongs to Docker itself")
            .unwrap()
            .is_sensitive()
    );
    assert!(
        ui.button("Cannot delete demo_front: containers use it")
            .is_some()
    );
    ui.click_label("Create Network…");
    pause(300).await;
    ui.entry(|_| true).set_text("back office");
    pause(100).await;
    assert!(ui.sees("Latin letters"));
    ui.entry(|_| true).set_text("back");
    ui.answer("Create").await;
    wait_until(|| ui.button("Delete back").is_some(), "a new network").await;
    ui.click("Delete back");
    pause(100).await;
    assert_eq!(ui.question().as_deref(), Some("Delete back?"));
    ui.answer("Delete").await;
    wait_until(|| section.rows() == 2, "the network is gone").await;

    let section = ui.open("Images");
    wait_until(|| section.page() == "table", "Images").await;
    assert!(
        ui.button("Cannot delete app:one: a container uses it")
            .is_some()
    );
    let section = ui.open("Volumes");
    wait_until(
        || {
            ui.button("Cannot delete demo_data: a container uses it")
                .is_some()
        },
        "Volumes",
    )
    .await;
    // Volumes without a name get one of 64 characters; the question must still fit.
    ui.click(&format!("Delete {NAMELESS}"));
    pause(500).await;
    snapshot(&ui.win, "long-name");
    assert!(ui.sees(NAMELESS), "the whole name is in the question");
    ui.answer("Cancel").await;
    ui.click("Delete unused");
    pause(100).await;
    ui.answer("Delete").await;
    wait_until(|| section.failures().is_some(), "a refused deletion").await;
    assert!(
        section
            .failures()
            .unwrap()
            .starts_with("Cannot delete unused.")
    );

    search(&ui).await;
    in_container(&ui).await;
    in_volume(&ui).await;
}

async fn search(ui: &Ui) {
    ui.open("Images");
    ui.click_label("Find and Pull…");
    pause(300).await;
    let field = find_where(ui.win.upcast_ref(), &|e: &gtk::SearchEntry| e.is_mapped());
    let field = field.unwrap();
    // Cleared while the answer is awaited: the spinner must not turn for ever.
    field.set_text("slow");
    pause(800).await;
    assert!(!ui.sees("Search Docker Hub"), "the search is running");
    field.set_text("");
    pause(100).await;
    assert!(ui.sees("Search Docker Hub"), "nothing is searched any more");
    field.set_text("nginx");
    pause(100).await;
    assert!(ui.sees("docker pull nginx:latest"));
    wait_until(|| ui.sees("Official build of Nginx."), "search").await;
    let logo = || {
        find_where(ui.win.upcast_ref(), &|a: &adw::Avatar| a.is_mapped())
            .is_some_and(|a| a.custom_image().is_some())
    };
    wait_until(logo, "logo").await;
    snapshot(&ui.win, "search");
    ui.activate_row("nginx");
    wait_until(|| ui.sees("2026-12-19 · amd64, arm64"), "tags").await;
    pause(400).await;
    snapshot(&ui.win, "tags");
    let filter = find_where(ui.win.upcast_ref(), &|e: &gtk::SearchEntry| {
        e.is_mapped()
            && e.placeholder_text()
                .is_some_and(|t| t.starts_with("Filter"))
    });
    filter.unwrap().set_text("alp");
    wait_until(|| ui.sees("20.0MB"), "filtered tags").await;
    ui.click("docker pull nginx:alpine");
    wait_until(|| ui.sees("Done"), "pull").await;
    assert_eq!(read("pulled"), "nginx:alpine\n");
    ui.close_dialog().await;
    ui.close_dialog().await;
}

async fn in_container(ui: &Ui) {
    ui.open("Containers");
    wait_until(|| ui.button("Log of web").is_some(), "Containers").await;
    pause(300).await;
    snapshot(&ui.win, "containers-fake");
    ui.choose("web", "details");
    wait_until(|| ui.sees("demo, service web"), "details").await;
    assert!(ui.sees("volume demo_data") && ui.sees("/start.sh serve"));
    assert!(ui.sees("hidden, it looks like a secret") && !ui.sees("very secret"));
    pause(300).await;
    snapshot(&ui.win, "details");
    ui.close_dialog().await;
    ui.click("Log of web");
    pause(300).await;
    let ready = || {
        let text = ui.content();
        text.contains("first line") && text.contains("second line")
    };
    wait_until(ready, "log").await;
    ui.close_dialog().await;

    assert!(ui.button("Commands in job").is_none(), "job does not run");
    ui.click("Commands in web");
    pause(300).await;
    let command = ui.entry(|e| {
        e.placeholder_text()
            .is_some_and(|t| t.starts_with("Command"))
    });
    command.set_text("echo $((40 + 2)); exit 7");
    command.emit_activate();
    wait_until(|| ui.content().contains("Failed, exit code 7"), "command").await;
    assert!(ui.content().contains("\n42\n"));
    snapshot(&ui.win, "commands");
    let output = ui.text().downgrade();
    drop(command);
    ui.close_dialog().await;
    wait_until(|| output.upgrade().is_none(), "memory of the closed dialog").await;

    ui.click("Files of web");
    wait_until(|| ui.sees("readme.txt"), "files").await;
    let path = ui.entry(|e| e.tooltip_text().as_deref() == Some("The open folder"));
    assert_eq!(path.text(), "/srv/app", "WORKDIR is the first folder");
    pause(300).await;
    snapshot(&ui.win, "files");

    // The chooser of files belongs to the system, so the files are dropped instead.
    let source = folder().join("readme.txt");
    fs::write(&source, "new").unwrap();
    let dialog = ui.win.visible_dialog().unwrap();
    let view = dialog.child().unwrap();
    let controllers = view.observe_controllers();
    let target = controllers
        .iter::<glib::Object>()
        .flatten()
        .find_map(|c| c.downcast::<gtk::DropTarget>().ok())
        .expect("files cannot be dropped");
    let files = gdk::FileList::from_array(&[gio::File::for_path(&source)]);
    target.emit_by_name::<bool>(
        "drop",
        &[&glib::BoxedValue(files.to_value()), &1.0_f64, &1.0_f64],
    );
    pause(100).await;
    assert_eq!(ui.question().as_deref(), Some("Replace the files?"));
    ui.answer("Replace").await;
    wait_until(|| ui.sees("Uploaded to /srv/app: 1"), "upload").await;
    assert_eq!(
        read("copied"),
        format!("{} web1:/srv/app/\n", source.display())
    );

    let target = folder().join("downloads");
    fs::create_dir_all(&target).unwrap();
    ui.receive(&["/srv/app/readme.txt"], &target);
    wait_until(|| ui.sees("Saved as "), "download").await;
    let place = target.join("readme.txt").display().to_string();
    assert!(read("copied").ends_with(&format!("web1:/srv/app/readme.txt {place}\n")));
    // A link that an earlier download has left may lead anywhere.
    std::os::unix::fs::symlink(folder().join("outside"), &place).unwrap();
    let before = read("copied");
    ui.receive(&["/srv/app/readme.txt"], &target);
    wait_until(|| ui.sees("is a link to another place"), "link").await;
    assert_eq!(read("copied"), before);

    ui.click("One folder up");
    wait_until(|| ui.sees("1 entries"), "folder").await;
    path.set_text("/nowhere");
    path.emit_activate();
    wait_until(|| ui.sees("No such file or directory"), "missing folder").await;
    ui.close_dialog().await;
}

async fn in_volume(ui: &Ui) {
    ui.open("Volumes");
    wait_until(|| ui.button("Files in demo_data").is_some(), "Volumes").await;
    ui.click("Files in demo_data");
    wait_until(|| ui.sees("3 entries"), "files of a volume").await;
    let helper = read("helper");
    assert!(helper.contains("source=demo_data,target=/volume,readonly"));
    assert!(helper.contains("--network=none") && helper.contains("--cap-drop=ALL"));
    assert!(!ui.sees("Upload…"), "a volume is only read");

    ui.activate_row("dump.sql");
    wait_until(|| ui.sees_text("select 1;"), "text file").await;
    ui.close_dialog().await;
    ui.activate_row("photo.png");
    wait_until(|| ui.sees("photo.png: This is not a text file"), "picture").await;

    ui.check("Choose dump.sql");
    ui.check("Choose logs");
    wait_until(|| ui.sees("Download Selected (2)…"), "choice").await;
    pause(300).await;
    snapshot(&ui.win, "volume-files");
    ui.receive(&["/dump.sql", "/logs"], &folder());
    wait_until(|| ui.sees("Saved 2 items in "), "download").await;
    let copied = read("copied");
    let copied: Vec<&str> = copied.lines().rev().take(2).collect();
    assert!(copied[1].contains(":/volume/dump.sql ") && copied[0].contains(":/volume/logs "));

    ui.activate_row("logs");
    wait_until(|| ui.sees("today.log") && ui.sees("1 entries"), "folder").await;
    assert!(
        !ui.sees("Download Selected"),
        "the choice belongs to its folder"
    );
    ui.close_dialog().await;
    let ended = || folder().join("helper-ended").exists();
    wait_until(ended, "end of the helper container").await;
}

const COMPOSE: &str = "\
# Mine
services:
  web:
    image: nginx:alpine # stable
    ports:
      - \"127.0.0.1:80:80\"
";

pub async fn builder(ui: Ui) {
    let file = folder().join("compose.yml");
    fs::write(&file, COMPOSE).unwrap();
    // The protected container is named in the question before the start.
    ui.open("Containers");
    wait_until(|| ui.button("Protect web").is_some(), "Containers").await;
    ui.click("Protect web");

    ui.open_page("Builder");
    wait_until(|| ui.sees("running(1)"), "projects").await;
    ui.activate_row("demo");
    wait_until(
        || ui.sees("Docker understands this file") || ui.sees("Health Check"),
        "file",
    )
    .await;
    let text = ui.text();
    assert_eq!(ui.content(), COMPOSE);

    let image = row(&ui, "Image");
    image.set_text("nginx:1.29");
    let expected = COMPOSE.replace("nginx:alpine", "nginx:1.29");
    wait_until(|| ui.content() == expected, "changed image").await;
    ui.click("Add to Volumes");
    let hint =
        |hint: &'static str| ui.entry(move |e| e.placeholder_text().as_deref() == Some(hint));
    hint("Name or path here").set_text("data");
    pause(300).await;
    assert!(!ui.content().contains("volumes"), "the row is not finished");
    hint("/path/inside").set_text("/data");
    let volume = "    volumes:\n      - data:/data\n\nvolumes:\n  data:\n";
    wait_until(|| ui.content().ends_with(volume), "new volume").await;
    wait_until(|| ui.sees("The volume data already exists"), "new volume").await;
    wait_until(|| ui.sees("Docker understands this file"), "check").await;
    snapshot(&ui.win, "builder-compose");

    // The form follows the text, and waits while the text is broken.
    let good = ui.content();
    text.set_text(&good.replace("nginx:1.29", "caddy:2"));
    wait_until(|| row(&ui, "Image").text() == "caddy:2", "form").await;
    text.set_text("services:\n  web: [");
    wait_until(
        || ui.sees("The form waits until the text is correct"),
        "form",
    )
    .await;
    text.set_text(&format!("{good}broken: 1\n"));
    wait_until(|| ui.sees("additional properties"), "Docker's answer").await;
    text.set_text(&good);
    wait_until(|| ui.sees("Docker understands this file"), "check").await;

    // Somebody else changes the file; then it is saved and started.
    assert_eq!(fs::read_to_string(&file).unwrap(), COMPOSE);
    fs::write(&file, "services: {}\n").unwrap();
    ui.click_label("Start…");
    wait_until(|| ui.question().is_some(), "question").await;
    assert_eq!(ui.question().as_deref(), Some("Replace the file?"));
    ui.answer("Replace").await;
    wait_until(|| ui.question().is_some(), "question").await;
    assert!(ui.sees("Protected, and may be replaced: web"));
    ui.answer("Start").await;
    wait_until(|| ui.sees("Done"), "start").await;
    assert_eq!(read("started.yml"), good);
    ui.close_dialog().await;
    // The fake Docker only looks for the word.
    ui.text()
        .set_text(&format!("{good}# /var/run/docker.sock\n"));
    ui.click_label("Start…");
    wait_until(|| ui.question().is_some(), "question").await;
    assert!(ui.sees("web can control this whole machine"));
    assert!(ui.sees("web can be reached from your network, port 81"));
    ui.answer("Cancel").await;
    ui.text().set_text(&good);
    ui.click_label("Save");
    wait_until(|| fs::read_to_string(&file).unwrap() == good, "save").await;

    shared_folder(&ui, &file).await;
    linked(&ui, &file).await;
    ready_made(&ui).await;
    dockerfile(&ui).await;
}

/// A folder with a limit: warnings above every section, and one click in the Builder.
async fn shared_folder(ui: &Ui, file: &Path) {
    let folder = folder().join("for all");
    fs::create_dir_all(&folder).unwrap();
    ui.open_settings();
    wait_until(|| ui.sees("Not used"), "settings").await;
    let set = |path: &str| {
        let group = find_where(ui.win.upcast_ref(), &|group: &adw::PreferencesGroup| {
            group.title() == "Shared Folder"
        });
        let action = "shared.set-shared-folder";
        let path = path.to_variant();
        group.unwrap().activate_action(action, Some(&path)).unwrap();
    };
    set("/home");
    assert!(ui.sees("This folder contains your whole home folder"));
    set(&folder.display().to_string());
    wait_until(|| ui.sees("0B used"), "measuring").await;
    assert_eq!(ui.banner(), None);

    // Space is given to the file without writing it.
    let big = folder.join("big");
    let made = std::process::Command::new("fallocate")
        .args(["--length", "850MB"])
        .arg(&big)
        .status();
    assert!(made.unwrap().success());
    ui.spin("Limit in GB", 1.0);
    ui.refresh();
    let banner = |text: &'static str| move || ui.banner().is_some_and(|b| b.contains(text));
    wait_until(banner("getting full: 850MB of 1GB, 85%"), "warning").await;
    pause(400).await;
    snapshot(&ui.win, "shared-warning");
    ui.spin("Limit in GB", 2.0);
    wait_until(|| ui.banner().is_none(), "a greater limit").await;
    fs::write(folder.join("more"), vec![1; 60_000_000]).unwrap();
    ui.spin("Limit in GB", 1.0);
    ui.refresh();
    wait_until(banner("almost full: 910MB of 1GB, 91%"), "critical").await;
    let notes = ui.notes.borrow().join("\n");
    assert!(notes.contains("Shared folder Warning: the shared folder is getting full"));
    assert!(notes.contains("almost full"));
    fs::remove_file(big).unwrap();
    ui.refresh();
    wait_until(|| ui.banner().is_none(), "space again").await;

    // The scanner here is a fake one, see tests/fake-docker/clamscan.
    ui.click_label("Scan");
    wait_until(|| ui.sees("Nothing harmful was found"), "a clean folder").await;
    ui.close_dialog().await;
    assert!(
        ui.sees(": Nothing harmful was found"),
        "kept in the settings"
    );
    fs::write(folder.join("harmful"), "").unwrap();
    ui.click_label("Scan");
    wait_until(|| ui.sees("Something was found"), "a find").await;
    assert!(ui.sees_text("harmful: Test.Signature FOUND"));
    pause(400).await;
    snapshot(&ui.win, "scan");
    ui.close_dialog().await;
    ui.refresh();
    pause(400).await;
    snapshot(&ui.win, "scan-settings");
    assert!(ui.sees(": Something was found"), "kept after a refresh");

    ui.open_page("Builder");
    ui.open_file(file);
    wait_until(|| ui.button("Add the shared folder").is_some(), "Builder").await;
    ui.click("Add the shared folder");
    let line = format!("      - \"{}:/shared:ro\"\n", folder.display());
    wait_until(|| ui.content().contains(&line), "shared folder").await;
    ui.click("Close this file");
    wait_until(|| ui.question().is_some(), "question").await;
    ui.answer("Discard").await;
}

/// Services are linked with one switch, and the map shows them.
async fn linked(ui: &Ui, file: &Path) {
    let services = "  site:\n    image: wordpress:6\n  db:\n    image: mariadb:11\n";
    fs::write(file, format!("services:\n{services}")).unwrap();
    ui.open_file(file);
    wait_until(|| ui.sees("Uses db"), "switch").await;
    assert!(ui.sees("reached as db:3306"));
    ui.switch("Uses db", true);
    let linked = "    depends_on:\n      - db\n    environment:\n      - WORDPRESS_DB_HOST=db\n";
    wait_until(|| ui.content().contains(linked), "link").await;
    wait_until(|| ui.sees("through default · starts after it"), "row").await;
    pause(600).await;
    snapshot(&ui.win, "builder-links");
    ui.click("All services and their links as a picture");
    wait_until(|| ui.sees("site → db"), "map").await;
    pause(300).await;
    snapshot(&ui.win, "builder-map");
    ui.close_dialog().await;
    ui.switch("Uses db", false);
    let before = fs::read_to_string(file).unwrap();
    wait_until(|| ui.content() == before, "removed link").await;
    ui.click("Close this file");
}

/// A file that needs a password gets one, but only when the user agrees.
async fn ready_made(ui: &Ui) {
    wait_until(|| ui.sees("Ready-Made Stacks"), "start page").await;
    ui.activate_row("LAMP");
    wait_until(
        || ui.sees("Uses phpmyadmin") || ui.sees("Uses web"),
        "stack",
    )
    .await;
    let stack = ui.content();
    assert!(stack.contains("dockerfile_inline") && !ui.sees("Worth a Look"));
    let missing = "Still without a value: DB_PASSWORD, DB_ROOT_PASSWORD";
    wait_until(|| ui.sees(missing), "note").await;
    snapshot(&ui.win, "builder-stack");
    ui.click("All services and their links as a picture");
    wait_until(|| ui.sees("phpmyadmin → db"), "map").await;
    pause(300).await;
    snapshot(&ui.win, "builder-stack-map");
    ui.close_dialog().await;

    // The chooser of the system cannot be used here, so the same text is opened from a file.
    let folder = folder().join("stack");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("compose.yml");
    fs::write(&file, &stack).unwrap();
    ui.open_file(&file);
    wait_until(|| ui.sees(&file.display().to_string()), "file").await;
    let secrets = folder.join(".env");
    for (answer, exists) in [("Cancel", false), ("Make", true)] {
        ui.open_file(&file);
        pause(300).await;
        ui.click("Save (Ctrl+S)");
        wait_until(|| ui.question().is_some(), "question").await;
        assert_eq!(ui.question().as_deref(), Some("Make what this file needs?"));
        ui.answer(answer).await;
        assert_eq!(secrets.exists(), exists);
    }
    let made = fs::read_to_string(&secrets).unwrap();
    assert_eq!(made.lines().count(), 2);
    wait_until(|| ui.sees("Docker understands this file"), "check").await;
    ui.click("Save (Ctrl+S)");
    pause(200).await;
    assert_eq!(ui.question(), None, "nothing is missing any more");
}

async fn dockerfile(ui: &Ui) {
    let file = folder().join("Dockerfile");
    fs::write(&file, "FROM alpine:3\nCMD [\"sh\"]\n").unwrap();
    ui.open_file(&file);
    wait_until(|| ui.button("Delete step 2").is_some(), "Dockerfile").await;
    let text = ui.text();
    ui.entry(|e| e.text() == "alpine:3").set_text("alpine:3.22");
    let changed = || ui.content() == "FROM alpine:3.22\nCMD [\"sh\"]\n";
    wait_until(changed, "changed step").await;
    ui.click("Delete step 2");
    wait_until(|| ui.content() == "FROM alpine:3.22\n", "deleted step").await;
    snapshot(&ui.win, "builder-dockerfile");
    ui.click_label("Build…");
    wait_until(|| ui.question().is_some(), "name").await;
    pause(300).await;
    ui.entry(|e| e.is_editable() && e.text().is_empty())
        .set_text("app:1.0");
    ui.answer("Build").await;
    wait_until(|| ui.sees("Done"), "build").await;
    assert!(read("built").contains("--tag app:1.0 --file "));
    ui.close_dialog().await;

    several_images(ui).await;

    // Closing the window with unsaved work asks first.
    text.set_text("FROM scratch\n");
    ui.win.close();
    wait_until(|| ui.question().is_some(), "question").await;
    assert_eq!(ui.question().as_deref(), Some("Discard the changes?"));
    ui.answer("Cancel").await;
    ui.click("Close this file");
    wait_until(|| ui.question().is_some(), "question").await;
    ui.answer("Discard").await;
    wait_until(|| ui.sees("New Dockerfile"), "start page").await;
}

/// Images of one file are shown apart, and built one after the other.
async fn several_images(ui: &Ui) {
    let folder = folder().join("My App");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Dockerfile");
    let text = "FROM alpine:3 AS base\nRUN true\n\nFROM base AS web\nCMD [\"web\"]\n";
    fs::write(&file, text).unwrap();
    ui.open_file(&file);
    wait_until(|| ui.sees("built on alpine:3"), "images").await;
    ui.click_label("Add Image…");
    wait_until(|| ui.question().is_some(), "name").await;
    pause(300).await;
    ui.entry(|e| e.is_editable() && e.text().is_empty())
        .set_text("worker");
    ui.answer("Add").await;
    let with_worker = format!("{text}\nFROM base AS worker\n");
    wait_until(|| ui.content() == with_worker, "new image").await;
    assert!(ui.sees("built on base"));
    pause(500).await;
    snapshot(&ui.win, "builder-images");

    ui.click_label("Build…");
    wait_until(|| ui.question().is_some(), "images").await;
    assert_eq!(ui.question().as_deref(), Some("Build Images"));
    pause(500).await;
    snapshot(&ui.win, "builder-build");
    ui.answer("Build").await;
    wait_until(|| ui.sees("Done"), "build").await;
    let built = read("built");
    let built: Vec<&str> = built.lines().rev().take(2).collect();
    assert!(built[1].contains("--tag my-app-web:latest --target web --file "));
    assert!(built[0].contains("--tag my-app-worker:latest --target worker --file "));
    ui.close_dialog().await;
}

fn row(ui: &Ui, title: &str) -> adw::EntryRow {
    find_where(ui.win.upcast_ref(), &|row: &adw::EntryRow| {
        row.is_mapped() && row.title() == title
    })
    .unwrap_or_else(|| panic!("no field {title:?}"))
}
