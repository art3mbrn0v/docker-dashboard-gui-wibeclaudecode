//! Pulls, builds and deletes images on the real Docker, and makes and deletes a volume and
//! a network. Everything it makes begins with `dsgui-test`. Run by hand:
//! `cargo test --test dev_images -- --ignored`

mod common;

use std::path::Path;

use adw::gtk;
use adw::prelude::*;
use common::{docker, find_where, pause, snapshot, wait_until, with_window};

const PULLED: &str = "hello-world:latest";
const WEB: &str = "dsgui-test-build-web:latest";
const WORKER: &str = "dsgui-test-build-worker:latest";

#[test]
#[ignore = "needs a graphical session, Docker and the internet"]
fn images_come_and_go() {
    with_window(async |ui| {
        let is_here = |image: &str| !docker(&["image", "ls", "--quiet", image]).is_empty();
        assert!(!is_here(PULLED), "{PULLED} would be deleted at the end");
        let delete = async |name: &str, what: &str| {
            let button = format!("Delete {name}");
            wait_until(|| ui.button(&button).is_some(), what).await;
            ui.click(&button);
            wait_until(|| ui.question().is_some(), "question").await;
            // A long name is cut in the heading and whole in the text.
            wait_until(|| ui.sees(&format!("Delete {name}?")), "name").await;
            ui.answer("Delete").await;
            wait_until(|| ui.button(&button).is_none(), what).await;
        };

        let images = ui.open("Images");
        ui.click_label("Find and Pull…");
        let field = || find_where(ui.win.upcast_ref(), &|e: &gtk::SearchEntry| e.is_mapped());
        wait_until(|| field().is_some(), "search").await;
        field().unwrap().set_text("hello-world");
        let command = format!("docker pull {PULLED}");
        wait_until(|| ui.sees(&command), "exact name").await;
        ui.click_label("Pull");
        wait_until(|| ui.sees("Done"), "pull").await;
        assert!(is_here(PULLED));
        ui.close_dialog().await;
        ui.close_dialog().await;
        delete(PULLED, "pulled image").await;
        assert!(!is_here(PULLED));
        assert_eq!(images.failures(), None);

        // Two images of one Dockerfile.
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dsgui-test-build");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Dockerfile");
        let text = "FROM busybox:stable AS base\nRUN echo common > /common\n\
                    FROM base AS web\nCMD [\"cat\", \"/common\"]\n\
                    FROM base AS worker\nCMD [\"true\"]\n";
        std::fs::write(&file, text).unwrap();
        ui.open_page("Builder");
        ui.open_file(&file);
        wait_until(|| ui.sees("built on busybox:stable"), "Dockerfile").await;
        ui.click_label("Build…");
        wait_until(|| ui.question().is_some(), "names").await;
        ui.answer("Build").await;
        wait_until(|| ui.sees("Done"), "build").await;
        snapshot(&ui.win, "real-build");
        assert!(is_here(WEB) && is_here(WORKER));
        let said = docker(&["run", "--rm", "--name=dsgui-test-run", WEB]);
        assert_eq!(said, "common");
        ui.close_dialog().await;
        ui.open("Images");
        delete(WEB, "built image").await;
        delete(WORKER, "built image").await;
        assert!(!is_here(WEB) && !is_here(WORKER));

        docker(&["volume", "create", "dsgui-test-data"]);
        ui.open("Volumes");
        ui.refresh();
        delete("dsgui-test-data", "volume").await;
        assert_eq!(
            docker(&["volume", "ls", "-q", "-f", "name=dsgui-test-data"]),
            ""
        );

        ui.open("Networks");
        ui.click_label("Create Network…");
        wait_until(|| ui.question().is_some(), "name").await;
        pause(300).await;
        ui.entry(|e| e.is_editable() && e.text().is_empty())
            .set_text("dsgui-test-net");
        ui.answer("Create").await;
        delete("dsgui-test-net", "network").await;
        assert_eq!(
            docker(&["network", "ls", "-q", "-f", "name=dsgui-test-net"]),
            ""
        );
    });
}
