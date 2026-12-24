//! Starts a ready-made stack on the real Docker, looks at its map, renames and deletes one
//! of its containers. Everything belongs to the project `dsgui-stack`, which is removed at
//! the end. Pulls `postgres:18` and `adminer:5`, if they are not here. Run by hand:
//! `cargo test --test dev_stack -- --ignored`

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use adw::gtk::{self, gio};
use adw::prelude::*;
use common::{docker, pause, snapshot, wait_until, with_window};

const ADMINER: &str = "dsgui-stack-adminer-1";
const RENAMED: &str = "dsgui-stack-viewer";

/// Answers the file dialog of GTK, which opens where the desktop offers none.
#[allow(
    deprecated,
    reason = "the new interface has no way to answer from outside"
)]
async fn save_as(folder: &Path, name: &str) {
    let dialog = || {
        let all = gtk::Window::list_toplevels().into_iter();
        all.filter_map(|window| window.downcast::<gtk::FileChooserDialog>().ok())
            .find(|dialog| dialog.is_mapped())
    };
    wait_until(|| dialog().is_some(), "file dialog").await;
    let dialog = dialog().unwrap();
    let folder = gio::File::for_path(folder);
    dialog.set_current_folder(Some(&folder)).unwrap();
    dialog.set_current_name(name);
    pause(500).await;
    dialog.response(gtk::ResponseType::Accept);
}

#[test]
#[ignore = "needs a graphical session, Docker, two images and the free port 8080"]
fn a_ready_made_stack_starts() {
    with_window(async |ui| {
        docker(&["compose", "-p", "dsgui-stack", "down", "-v", "-t", "1"]);
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dsgui-stack-stack");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();

        ui.open_page("Builder");
        ui.activate_row("PostgreSQL");
        wait_until(|| ui.content().contains("name: postgres"), "stack").await;
        let text = ui.content().replace("name: postgres", "name: dsgui-stack");
        ui.text().set_text(&text);
        wait_until(|| ui.sees("Still without a value: DB_PASSWORD"), "check").await;
        ui.click_label("Start…");
        save_as(&folder, "compose.yml").await;
        wait_until(|| ui.question().is_some(), "password").await;
        assert_eq!(ui.question().as_deref(), Some("Make what this file needs?"));
        ui.answer("Make").await;
        let secrets = std::fs::metadata(folder.join(".env")).unwrap();
        assert_eq!(secrets.permissions().mode() & 0o777, 0o600);
        wait_until(|| ui.question().is_some(), "start").await;
        ui.answer("Start").await;
        wait_until(|| ui.sees("Done"), "start").await;
        ui.close_dialog().await;

        ui.open("Networks");
        ui.click_label("Map…");
        // The page behind the dialog names the project too.
        wait_until(|| ui.list("Compose project").is_some(), "map").await;
        ui.pick("Compose project", "dsgui-stack");
        wait_until(|| ui.sees("adminer:5"), "map").await;
        pause(500).await;
        snapshot(&ui.win, "real-map");
        ui.close_dialog().await;

        let containers = ui.open("Containers");
        let has = |tooltip: &str| ui.button(tooltip).is_some();
        wait_until(|| has(&format!("Stop {ADMINER}")), "container").await;
        ui.choose(ADMINER, "rename");
        wait_until(|| ui.question().is_some(), "new name").await;
        pause(300).await;
        ui.entry(|e| e.text() == ADMINER).set_text(RENAMED);
        ui.answer("Rename").await;
        wait_until(|| has(&format!("Stop {RENAMED}")), "new name").await;
        ui.click(&format!("Stop {RENAMED}"));
        let delete = format!("Delete {RENAMED}");
        wait_until(|| has(&delete), "stop").await;
        // Other containers may be in trouble meanwhile.
        let incidents = ui.incidents().unwrap_or_default();
        assert!(
            !incidents.contains(RENAMED),
            "a stop on purpose is no incident"
        );
        ui.click(&delete);
        wait_until(|| ui.question().is_some(), "question").await;
        ui.answer("Delete").await;
        wait_until(|| !has(&delete), "delete").await;
        assert_eq!(containers.failures(), None);
        assert!(has("Stop dsgui-stack-db-1"), "the other one still runs");

        docker(&["compose", "-p", "dsgui-stack", "down", "-v", "-t", "5"]);
        let left = [
            docker(&["ps", "-aq", "--filter", "name=dsgui-stack"]),
            docker(&["volume", "ls", "-q", "--filter", "name=dsgui-stack_"]),
            docker(&["network", "ls", "-q", "--filter", "name=dsgui-stack_"]),
        ];
        assert_eq!(left, ["", "", ""], "something was left behind");
    });
}
