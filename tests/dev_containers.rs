//! Clicks the buttons on real containers, the sample ones from dev/compose.yml:
//! `cargo test --test dev_containers -- --ignored`. Other containers are not touched.

mod common;

use common::{pause, snapshot, wait_until, with_window};

#[test]
#[ignore = "changes the sample containers and needs a graphical session"]
fn sample_containers_stop_and_start() {
    with_window(async |ui| {
        let section = ui.open("Containers");
        let has = |tooltip: &str| ui.button(tooltip).is_some();
        wait_until(|| has("Stop dsgui-dev-cache-1"), "is dev/compose.yml up?").await;

        ui.hover("dsgui-dev-web-1", true);
        wait_until(|| section.usage().1.starts_with("CPU "), "usage").await;
        println!("{:?}", section.usage());

        ui.click("Stop dsgui-dev-cache-1");
        wait_until(|| has("Start dsgui-dev-cache-1"), "stop").await;
        ui.click("Start dsgui-dev-cache-1");
        wait_until(|| has("Restart dsgui-dev-cache-1"), "start").await;
        ui.click("Restart dsgui-dev-cache-1");
        pause(100).await;
        wait_until(|| has("Restart dsgui-dev-cache-1"), "restart").await;

        // It starts without an error and fails at once; the table must show that.
        ui.click("Start dsgui-dev-crashed-1");
        pause(3500).await;
        assert!(has("Start dsgui-dev-crashed-1"));
        assert_eq!(section.failures(), None);
        snapshot(&ui.win, "dev-containers");
    });
}
