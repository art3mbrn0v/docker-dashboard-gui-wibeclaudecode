//! The map of the containers that exist, one Compose project at a time.

use std::collections::BTreeMap;

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::{Member, Wait, map};
use crate::docker::inspect::{Details, Mount, inspect_all};
use crate::ui::{error_message, line, margins, scroll, stack_of, with_header};

/// Containers without a project are shown together under this name.
const NO_PROJECT: &str = "Without a Project";

pub fn open_running(parent: &impl IsA<gtk::Widget>) {
    let content = adw::Bin::builder()
        .child(&adw::Spinner::new())
        .height_request(200)
        .build();
    let picker = gtk::DropDown::builder()
        .tooltip_text("Compose project")
        .visible(false)
        .build();
    let page = stack_of(0);
    page.append(&content);
    let view = with_header(&scroll(&page));
    let bar = margins(line(12), 6, 18);
    bar.append(&picker);
    view.add_top_bar(&bar);
    let dialog = adw::Dialog::builder()
        .title("Map of Containers")
        .content_width(1000)
        .content_height(680)
        .child(&view)
        .build();
    dialog.present(Some(parent));

    glib::spawn_future_local(async move {
        let answer = inspect_all().await;
        if let Some(problem) = answer.problem {
            page.prepend(&margins(error_message(&problem), 12, 18));
        }
        let projects = projects(&answer.rows);
        let names: Vec<&str> = projects.iter().map(|(name, _)| name.as_str()).collect();
        picker.set_model(Some(&gtk::StringList::new(&names)));
        picker.set_visible(!projects.is_empty());
        let show = move |picker: &gtk::DropDown| {
            let project = projects.get(picker.selected() as usize);
            let members = project.map_or(&[][..], |(_, members)| members);
            content.set_child(Some(&map::content(members)));
        };
        show(&picker);
        picker.connect_selected_notify(show);
    });
}

/// Members of every project; the containers without one come last.
fn projects(all: &[Details]) -> Vec<(String, Vec<Member>)> {
    let mut projects: BTreeMap<(bool, &str), Vec<Member>> = BTreeMap::new();
    for container in all {
        let project = container.project();
        let key = match project {
            "" => (true, NO_PROJECT),
            name => (false, name),
        };
        projects.entry(key).or_default().push(member(container));
    }
    projects
        .into_iter()
        .map(|((_, name), members)| (name.to_owned(), members))
        .collect()
}

fn member(container: &Details) -> Member {
    let service = container.service();
    let name = if service.is_empty() {
        container.name()
    } else {
        service
    };
    let networks = container.networks();
    let aliases = networks.iter().flat_map(|network| &network.names);
    let project = container.project();
    Member {
        name: name.to_owned(),
        image: container.config.image.clone(),
        aliases: aliases.filter(|alias| *alias != name).cloned().collect(),
        networks: networks
            .iter()
            .map(|member| {
                let network = member.network.as_str();
                let short = network.strip_prefix(project);
                let short = short.and_then(|rest| rest.strip_prefix('_'));
                short.unwrap_or(network).to_owned()
            })
            .collect(),
        starts_after: container
            .depends_on()
            .into_iter()
            .map(|(service, condition)| (service.to_owned(), Wait::from_condition(condition)))
            .collect(),
        variables: container.config.env.clone(),
        volumes: container.mounts.iter().filter_map(place).collect(),
        has_health_check: container.has_health_check(),
        is_running: Some(container.state.running),
    }
}

/// The volume or the folder; nothing for memory, which nobody can share.
fn place(mount: &Mount) -> Option<String> {
    let place = if mount.name.is_empty() {
        &mount.source
    } else {
        &mount.name
    };
    (!place.is_empty()).then(|| place.clone())
}

#[cfg(test)]
mod tests {
    use super::super::links;
    use super::*;

    #[test]
    fn projects_are_apart_and_use_the_names_of_the_file() {
        let read = |text: &str| serde_json::from_str::<Details>(text).unwrap();
        let labels = |project: &str, service: &str, after: &str| {
            format!(
                r#""Labels":{{"com.docker.compose.project":"{project}",
                "com.docker.compose.service":"{service}","com.docker.compose.depends_on":"{after}"}}"#
            )
        };
        let all = [
            read(r#"{"Name":"/alone","Config":{"Image":"app"}}"#),
            read(&format!(
                r#"{{"Name":"/demo-web-1","State":{{"Running":true}},"Config":{{{}}},
                "Mounts":[{{"Type":"bind","Source":"/srv"}},{{"Type":"tmpfs"}}],
                "NetworkSettings":{{"Networks":{{"demo_back":{{}}}}}}}}"#,
                labels("demo", "web", "db:service_healthy:true")
            )),
            read(&format!(
                r#"{{"Name":"/demo-db-1","Config":{{{}}},
                "Mounts":[{{"Type":"bind","Source":"/srv"}},{{"Type":"tmpfs"}}],
                "NetworkSettings":{{"Networks":{{"demo_back":{{"DNSNames":["demo-db-1","db"]}}}}}}}}"#,
                labels("demo", "db", "")
            )),
        ];
        let projects = projects(&all);
        let names: Vec<&str> = projects.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["demo", NO_PROJECT]);
        let members = &projects[0].1;
        assert_eq!(members[1].aliases, ["demo-db-1"]);
        let found = links(members);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].networks, ["back"]);
        assert_eq!(found[0].wait, Some(Wait::Healthy));
        assert_eq!(found[0].volumes, ["/srv"]);
    }
}
