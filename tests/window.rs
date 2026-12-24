//! Opens the real window on the real Docker, so it needs a graphical session:
//! `cargo test --test window -- --ignored`. GUI_SNAPSHOT=DIR also saves pictures there.
//! It only reads from Docker, and passes with Docker empty or stopped as well.

mod common;

use common::{SECTIONS, pause, snapshot, wait_until, with_window};

#[test]
#[ignore = "needs a graphical session"]
fn sections_open_and_load() {
    with_window(async |ui| {
        // The first page; every part has replaced its "Asking Docker" line.
        wait_until(|| !ui.sees("Asking Docker"), "Statistics").await;
        pause(300).await;
        snapshot(&ui.win, "statistics");
        for name in SECTIONS {
            let section = ui.open(name);
            let loaded = || matches!(section.page().as_str(), "table" | "empty" | "error");
            wait_until(|| loaded() && !section.is_updating(), name).await;
            println!("{name}: {}", section.page());
            pause(300).await;
            snapshot(&ui.win, name);
        }
        ui.open_page("Builder");
        wait_until(|| ui.sees("Projects on This Machine"), "Builder").await;
        pause(300).await;
        snapshot(&ui.win, "builder");
        ui.open_help();
        pause(300).await;
        assert!(ui.sees(concat!("Version ", env!("CARGO_PKG_VERSION"))));
        assert!(ui.sees("Protect what must keep running"));
        assert!(ui.sees("Rows named <none>"));
        ui.refresh();
        snapshot(&ui.win, "help");
    });
}
