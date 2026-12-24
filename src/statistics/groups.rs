//! The parts of the Statistics page, each made from its facts.

use adw::gtk::{self, gio};
use adw::prelude::*;

use super::facts::{self, DiskUse, Finding, Load, Machine, UsedPort};
use crate::docker::inspect::Details;
use crate::docker::{Answer, Container, Health, units};
use crate::lists::details_dialog;
use crate::ui::plain_row;

pub fn group(title: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder().title(title).build()
}

pub fn problem_row(problem: &str) -> adw::ActionRow {
    let row = plain_row("Not everything could be loaded", problem);
    row.add_css_class("error");
    row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    row
}

fn value(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes(["numeric"])
        .build()
}

/// A share of something as a thin line; the number always stands next to it.
fn meter(part: f64) -> gtk::ProgressBar {
    gtk::ProgressBar::builder()
        .fraction(part.clamp(0.0, 1.0))
        .valign(gtk::Align::Center)
        .width_request(120)
        .build()
}

pub fn total_row(loads: &[Load]) -> adw::ActionRow {
    let cpu: f64 = loads.iter().map(Load::cpu_percent).sum();
    let memory: f64 = loads.iter().map(Load::memory_bytes).sum();
    let memory = units::readable(memory);
    let row = plain_row("All Running Containers", "100% is one processor core");
    row.add_suffix(&value(&format!("{cpu:.1}% CPU   {memory} memory")));
    row
}

pub fn limits_row(details: &[Details]) -> adw::ActionRow {
    let (note, sum) = match facts::promised_memory(details) {
        Some(sum) => (
            "The most that all running containers may take together",
            units::readable(sum),
        ),
        None => (
            "Some containers may take all memory of the machine",
            "none".to_owned(),
        ),
    };
    let row = plain_row("Memory Limit in Total", note);
    row.add_suffix(&value(&sum));
    row
}

pub fn container_row(
    page: &gtk::ScrolledWindow,
    container: &Container,
    load: Option<&Load>,
) -> adw::ActionRow {
    let status = format!("{} · {}", container.status, container.image);
    let row = plain_row(&container.name, &status);
    row.set_activatable(true);
    row.set_tooltip_text(Some("Show the details"));
    let (id, name) = (container.id.clone(), container.name.clone());
    // The row is soon replaced by a new one, so the window belongs to the page.
    let page = page.clone();
    row.connect_activated(move |_| details_dialog::open(&page, &id, &name));
    if container.health() == Health::Bad {
        let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        icon.add_css_class("error");
        icon.set_tooltip_text(Some("In trouble"));
        row.add_prefix(&icon);
    }
    if let Some(load) = load {
        let traffic = value(&load.network);
        traffic.add_css_class("dim-label");
        traffic.set_tooltip_text(Some(
            "Received and sent through the network since the start",
        ));
        row.add_suffix(&traffic);
        row.add_suffix(&value(&format!("{} CPU   {}", load.cpu, load.memory)));
        let meter = meter(load.memory_part());
        meter.set_tooltip_text(Some(&format!("{} of its memory", load.memory_share)));
        row.add_suffix(&meter);
    }
    row
}

/// Free and total bytes of the disk where Docker keeps its data.
pub fn disk_place(machine: &Machine) -> Option<(u64, u64)> {
    // The path of another machine says nothing about this one.
    if std::env::var_os("DOCKER_HOST").is_some() {
        return None;
    }
    let info = gio::File::for_path(&machine.docker_root_dir)
        .query_filesystem_info("filesystem::free,filesystem::size", gio::Cancellable::NONE)
        .ok()?;
    let read = |name| Some(info.attribute_uint64(name)).filter(|bytes| *bytes > 0);
    Some((read("filesystem::free")?, read("filesystem::size")?))
}

pub fn disk_group(disk: &Answer<DiskUse>, place: Option<(u64, u64)>) -> adw::PreferencesGroup {
    let group = group("Disk Space");
    let sizes = disk.rows.iter().map(|d| units::size_in_bytes(&d.size));
    let all: f64 = sizes.sum();
    if let Some((free, size)) = place {
        let (free, size) = (free as f64, size as f64);
        let line = plain_row(
            "The Whole Disk",
            "Where Docker keeps its data, with everything else on it",
        );
        let used = meter(1.0 - free / size);
        used.set_tooltip_text(Some(&format!("{:.0}% used", 100.0 - 100.0 * free / size)));
        line.add_suffix(&used);
        line.add_suffix(&value(&format!(
            "{} free of {}",
            units::readable(free),
            units::readable(size)
        )));
        group.add(&line);
    }
    if !disk.rows.is_empty() {
        let line = plain_row("Docker in Total", "");
        line.add_suffix(&value(&units::readable(all)));
        group.add(&line);
    }
    for kind in &disk.rows {
        let (title, note) = match kind.kind.as_str() {
            "Local Volumes" => ("Volumes", "used by containers"),
            "Containers" => ("Containers", "running"),
            "Build Cache" => ("Build Cache", "in use now"),
            other => (other, "used by containers"),
        };
        let line = plain_row(
            title,
            &format!("{}, of them {} {note}", kind.total_count, kind.active),
        );
        let spare = kind.reclaimable.split(' ').next().unwrap_or_default();
        if units::size_in_bytes(spare) > 0.0 {
            let label = value(&format!("{spare} can be freed"));
            label.add_css_class("dim-label");
            line.add_suffix(&label);
        }
        line.add_suffix(&value(&kind.size));
        group.add(&line);
    }
    if let Some(problem) = &disk.problem {
        group.add(&problem_row(problem));
    }
    group
}

/// Which container a port of this machine leads to.
pub fn port_group(ports: &[UsedPort], problem: Option<&str>) -> adw::PreferencesGroup {
    let group = group("Ports in Use");
    if let Some(problem) = problem {
        group.add(&problem_row(problem));
    }
    for used in ports {
        let port = &used.port;
        let row = plain_row(
            &port.number.to_string(),
            &format!("{}, {} inside", used.container, port.inside),
        );
        let place = value(if port.is_open {
            "whole network"
        } else {
            "this machine only"
        });
        place.add_css_class(if port.is_open { "warning" } else { "dim-label" });
        row.add_suffix(&place);
        group.add(&row);
    }
    if ports.is_empty() && problem.is_none() {
        group.add(&plain_row(
            "No Ports",
            "No container can be reached from outside",
        ));
    }
    group
}

pub fn attention_group(found: &[Finding], problem: Option<&str>) -> adw::PreferencesGroup {
    let group = group("Worth a Look");
    if let Some(problem) = problem {
        group.add(&problem_row(problem));
    }
    for finding in found {
        let line = plain_row(
            finding.title,
            &format!("{}\n{}", finding.names.join(", "), finding.advice),
        );
        line.add_suffix(&value(&finding.names.len().to_string()));
        group.add(&line);
    }
    if found.is_empty() && problem.is_none() {
        group.add(&plain_row("Nothing Stands Out", ""));
    }
    group
}

pub fn machine_group(machine: &Result<Machine, String>) -> adw::PreferencesGroup {
    let group = group("This Docker");
    match machine {
        Err(problem) => group.add(&problem_row(problem)),
        Ok(m) => {
            let memory = units::readable(m.mem_total as f64);
            for (title, text) in [
                ("Version", m.server_version.clone()),
                (
                    "System",
                    format!("{}, {}", m.operating_system, m.kernel_version),
                ),
                ("Processor Cores", m.processors.to_string()),
                ("Memory", memory),
                (
                    "Data Folder",
                    format!("{} ({})", m.docker_root_dir, m.driver),
                ),
                ("Log Driver", m.logging_driver.clone()),
            ] {
                let line = plain_row(title, "");
                line.add_suffix(&value(&text));
                group.add(&line);
            }
        }
    }
    group
}
