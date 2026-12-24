//! Search, commands, files and the Builder on the real Docker and the real Docker Hub.
//! Uses the sample containers of dev/compose.yml and its own project `dsgui-test`, which
//! it removes again. Run by hand:
//! `cargo test --test dev_tools -- --ignored`

mod common;

use std::path::Path;

use adw::gtk;
use adw::prelude::*;
use common::{docker, find_where, pause, snapshot, wait_until, with_window};

const WEB: &str = "dsgui-dev-web-1";

const VOLUME: &str = "dsgui-dev_cache-data";

/// Containers that show a volume.
fn helpers() -> usize {
    let filter = "label=local.lab.docker-service-gui.helper";
    docker(&["ps", "--all", "--quiet", "--filter", filter])
        .lines()
        .count()
}

#[test]
#[ignore = "needs a graphical session, the sample containers and the internet"]
fn everything_new_works_for_real() {
    with_window(async |ui| {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dsgui-test");
        std::fs::create_dir_all(&folder).unwrap();

        ui.open("Images");
        ui.click_label("Find and Pull…");
        let field = || find_where(ui.win.upcast_ref(), &|e: &gtk::SearchEntry| e.is_mapped());
        wait_until(|| field().is_some(), "search").await;
        field().unwrap().set_text("nginx");
        wait_until(|| ui.sees("Official build of Nginx."), "Docker Hub").await;
        pause(2500).await;
        snapshot(&ui.win, "real-search");
        ui.activate_row("nginx");
        wait_until(|| ui.sees("amd64"), "tags").await;
        pause(500).await;
        snapshot(&ui.win, "real-tags");
        ui.close_dialog().await;

        ui.open("Containers");
        wait_until(|| ui.button(&format!("Files of {WEB}")).is_some(), "table").await;
        ui.click(&format!("Commands in {WEB}"));
        pause(300).await;
        let entry = ui.entry(|e| e.is_editable());
        entry.set_text("nginx -v && pwd");
        entry.emit_activate();
        wait_until(|| ui.content().contains("nginx version"), "command").await;
        ui.close_dialog().await;

        ui.click(&format!("Files of {WEB}"));
        wait_until(|| ui.sees("entries"), "files").await;
        let path = ui.entry(|e| e.is_editable());
        assert_eq!(path.text(), "/", "the image has no WORKDIR");
        path.set_text("/etc/nginx");
        path.emit_activate();
        wait_until(|| ui.sees("nginx.conf"), "folder").await;
        let place = folder.join("nginx.conf");
        let _ = std::fs::remove_file(&place);
        ui.receive(&["/etc/nginx/nginx.conf"], &folder);
        wait_until(|| ui.sees("Saved as "), "download").await;
        assert!(
            std::fs::read_to_string(&place)
                .unwrap()
                .contains("worker_processes")
        );
        ui.close_dialog().await;

        // A volume, through a helper that must not stay behind.
        let place = folder.join("dump.rdb");
        let _ = std::fs::remove_file(&place);
        ui.open("Volumes");
        wait_until(
            || ui.button(&format!("Files in {VOLUME}")).is_some(),
            "volumes",
        )
        .await;
        ui.click(&format!("Files in {VOLUME}"));
        wait_until(|| ui.sees("dump.rdb"), "files of the volume").await;
        assert_eq!(helpers(), 1);
        ui.receive(&["/dump.rdb"], &folder);
        wait_until(|| ui.sees("Saved as "), "download").await;
        assert!(std::fs::read(&place).unwrap().starts_with(b"REDIS"));
        ui.close_dialog().await;
        wait_until(|| helpers() == 0, "end of the helper").await;

        let file = folder.join("compose.yml");
        std::fs::write(&file, "name: dsgui-test\nservices: {}\n").unwrap();
        ui.open_page("Builder");
        ui.open_file(&file);
        wait_until(|| ui.sees("Add the first one"), "file").await;
        ui.click_label("Add Service…");
        pause(300).await;
        ui.entry(|e| e.is_editable() && e.text().is_empty())
            .set_text("sleeper");
        ui.answer("Add").await;
        pause(300).await;
        for (title, text) in [("Image", "busybox:stable"), ("Command", "sleep 600")] {
            let row = find_where(ui.win.upcast_ref(), &|r: &adw::EntryRow| r.title() == title);
            row.unwrap().set_text(text);
            pause(50).await;
        }
        ui.click("Add to Volumes");
        ui.entry(|e| e.placeholder_text().as_deref() == Some("Name or path here"))
            .set_text("data");
        ui.entry(|e| e.placeholder_text().as_deref() == Some("/path/inside"))
            .set_text("/data");
        wait_until(|| ui.sees("Docker understands this file"), "check").await;
        ui.click_label("Start…");
        wait_until(|| ui.question().is_some(), "question").await;
        ui.answer("Start").await;
        wait_until(|| ui.sees("Done"), "start").await;
        let state = docker(&[
            "inspect",
            "--format={{.State.Status}}",
            "dsgui-test-sleeper-1",
        ]);
        assert_eq!(state, "running");
        ui.close_dialog().await;

        docker(&["compose", "-p", "dsgui-test", "down", "-v", "-t", "1"]);
        let left = ["ps", "volume", "network"].map(|what| match what {
            "ps" => docker(&["ps", "-aq", "--filter", "name=dsgui-test"]),
            what => docker(&[what, "ls", "-q", "--filter", "name=dsgui-test"]),
        });
        assert_eq!(left, ["", "", ""], "something was left behind");
    });
}
