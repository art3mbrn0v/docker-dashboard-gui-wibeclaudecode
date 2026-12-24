//! Links between the services of a compose file: reading them, and making or removing one
//! in the text.

use serde_norway::{Mapping, Value};

use super::compose::{self, List, Row};
use super::known;
use crate::links::{self, Member, Wait};

/// The network of a project that Compose makes by itself.
const DEFAULT: &str = "default";

pub fn members(value: &Value) -> Vec<Member> {
    let services = compose::services(value).into_iter();
    services.map(|name| member(value, name)).collect()
}

fn member(value: &Value, name: String) -> Member {
    let part = |key: &str| compose::get(value, &["services", &name, key]);
    let text = |key: &str| part(key).and_then(compose::scalar);
    let listed = |list| compose::entries(value, &name, list).unwrap_or_default();

    let mut networks: Vec<String> = listed(List::Networks).into_iter().map(|e| e.text).collect();
    if networks.is_empty() && part("network_mode").is_none() {
        networks.push(DEFAULT.to_owned());
    }
    let mut aliases: Vec<String> = [text("container_name"), text("hostname")]
        .into_iter()
        .flatten()
        .collect();
    let details = part("networks").and_then(Value::as_mapping);
    for network in details.into_iter().flat_map(Mapping::values) {
        let names = network.as_mapping().and_then(|n| n.get("aliases"));
        let names = names.and_then(Value::as_sequence).into_iter().flatten();
        aliases.extend(names.filter_map(compose::scalar));
    }
    let starts_after = match part("depends_on") {
        Some(Value::Sequence(names)) => names
            .iter()
            .filter_map(compose::scalar)
            .map(|name| (name, Wait::Started))
            .collect(),
        Some(Value::Mapping(services)) => services
            .iter()
            .filter_map(|(service, details)| {
                let condition = details.as_mapping().and_then(|d| d.get("condition"));
                let condition = condition.and_then(Value::as_str).unwrap_or_default();
                Some((compose::scalar(service)?, Wait::from_condition(condition)))
            })
            .collect(),
        _ => Vec::new(),
    };
    let volumes = listed(List::Volumes).into_iter();
    let volumes = volumes.filter_map(|entry| {
        let (source, _) = entry.text.split_once(':')?;
        (!source.is_empty()).then(|| source.to_owned())
    });
    let is_off = |check: &Value| {
        let check = check.as_mapping();
        check.is_some_and(|check| check.get("disable").is_some_and(|off| *off == true))
    };
    Member {
        image: text("image").unwrap_or_else(|| "built here".to_owned()),
        aliases,
        networks,
        starts_after,
        variables: listed(List::Environment)
            .into_iter()
            .map(|e| e.text)
            .collect(),
        volumes: volumes.collect(),
        has_health_check: part("healthcheck").is_some_and(|check| !is_off(check)),
        is_running: None,
        name,
    }
}

/// "db:3306", or only the name if the port is not known.
pub fn address(member: &Member) -> String {
    match known::port(&member.image) {
        Some(port) => format!("{}:{port}", member.name),
        None => member.name.clone(),
    }
}

/// Makes `user` use `used`: a network that both are in, the order of the start, and the
/// address, if it is known in which variable the image expects it.
pub fn connect(text: &str, user: &str, used: &str) -> Result<String, String> {
    let members = members(&compose::parse(text)?);
    let (from, to) = pair(&members, user, used)?;
    let mut text = text.to_owned();
    if !from.networks.iter().any(|name| to.networks.contains(name)) {
        let (Some(first), false) = (to.networks.first(), from.networks.is_empty()) else {
            return Err("One of them uses the network of the machine or of another \
                        container. Change this in the text first."
                .to_owned());
        };
        let mut rows = keep_all(&text, user, List::Networks)?;
        if rows.is_empty() {
            // Listing one network takes the service out of the one it had without a list.
            rows.push(Row::New(DEFAULT.to_owned()));
        }
        rows.push(Row::New(first.clone()));
        text = compose::set_entries(&text, user, List::Networks, &rows)?;
    }
    if !from.starts_after.iter().any(|(name, _)| name == used) {
        text = compose::start_after(&text, user, used, to.has_health_check)?;
    }
    if let Some(variable) = known::variable(&from.image, &to.image) {
        let begin = format!("{variable}=");
        if !from.variables.iter().any(|v| v.starts_with(&begin)) {
            let mut rows = keep_all(&text, user, List::Environment)?;
            rows.push(Row::New(format!("{begin}{used}")));
            text = compose::set_entries(&text, user, List::Environment, &rows)?;
        }
    }
    Ok(text)
}

/// Removes the order of the start and the variables with the address. Networks stay:
/// something else may need them.
pub fn disconnect(text: &str, user: &str, used: &str) -> Result<String, String> {
    let members = members(&compose::parse(text)?);
    let (from, to) = pair(&members, user, used)?;
    let variables = links::variables_for(from, to);
    let text = keep(text, user, List::DependsOn, |entry| entry != used)?;
    keep(&text, user, List::Environment, |entry| {
        let name = entry.split('=').next().unwrap_or_default();
        !variables.iter().any(|variable| variable == name)
    })
}

fn pair<'a>(
    members: &'a [Member],
    user: &str,
    used: &str,
) -> Result<(&'a Member, &'a Member), String> {
    let find = |name: &str| {
        let member = members.iter().find(|member| member.name == name);
        member.ok_or_else(|| format!("There is no service {name}"))
    };
    Ok((find(user)?, find(used)?))
}

fn keep_all(text: &str, service: &str, list: List) -> Result<Vec<Row>, String> {
    let entries = compose::entries(&compose::parse(text)?, service, list);
    let count = entries.ok_or(super::source::REFUSED)?.len();
    Ok((0..count).map(Row::Keep).collect())
}

fn keep(
    text: &str,
    service: &str,
    list: List,
    fits: impl Fn(&str) -> bool,
) -> Result<String, String> {
    let entries = compose::entries(&compose::parse(text)?, service, list);
    let entries = entries.ok_or(super::source::REFUSED)?;
    let rows: Vec<Row> = (0..entries.len())
        .filter(|i| fits(&entries[*i].text))
        .map(Row::Keep)
        .collect();
    if rows.len() == entries.len() {
        return Ok(text.to_owned());
    }
    compose::set_entries(text, service, list, &rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::{Link, links};

    const FILE: &str = "\
services:
  site: # the blog
    image: wordpress:6
  db:
    image: mariadb:11.8
    networks:
      - back # not reachable from outside
    healthcheck:
      test: [\"CMD\", \"healthcheck.sh\"]

networks:
  back:
";

    fn links_of(text: &str) -> Vec<Link> {
        links(&members(&compose::parse(text).unwrap()))
    }

    #[test]
    fn connecting_sets_network_order_and_address() {
        assert!(links_of(FILE).is_empty());
        let text = connect(FILE, "site", "db").unwrap();
        let expected = "\
  site: # the blog
    image: wordpress:6
    networks:
      - default
      - back
    depends_on:
      db:
        condition: service_healthy
    environment:
      - WORDPRESS_DB_HOST=db
";
        assert!(text.contains(expected), "{text}");
        assert!(text.contains("- back # not reachable from outside"));
        let found = links_of(&text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].networks, ["back"]);
        assert_eq!(found[0].wait, Some(Wait::Healthy));
        assert_eq!(found[0].variables, ["WORDPRESS_DB_HOST"]);
        // Doing it again changes nothing.
        assert_eq!(connect(&text, "site", "db").unwrap(), text);

        let text = disconnect(&text, "site", "db").unwrap();
        assert!(links_of(&text).is_empty());
        assert!(!text.contains("depends_on") && !text.contains("WORDPRESS_DB_HOST"));
        assert!(text.contains("# the blog") && text.contains("      - back\n"));
    }

    #[test]
    fn links_are_read_from_long_and_short_forms() {
        let text = "\
services:
  web:
    build: .
    container_name: front
    environment: {API: 'http://worker:8000/', OTHER: 1}
    depends_on: [cache]
    networks: {back: {aliases: [www]}, front: }
  cache: {image: redis, networks: [back]}
  worker: {image: app, networks: [back], healthcheck: {disable: true}}
  host: {image: app, network_mode: host}
";
        let all = members(&compose::parse(text).unwrap());
        assert_eq!(all[0].aliases, ["front", "www"]);
        assert_eq!(all[0].networks, ["back", "front"]);
        assert!(all[3].networks.is_empty() && !all[2].has_health_check);
        assert_eq!(address(&all[1]), "cache:6379");
        let found: Vec<_> = links(&all).into_iter().map(|l| (l.from, l.to)).collect();
        assert_eq!(found, [(0, 1), (0, 2)]);
        assert!(connect(text, "host", "cache").is_err());
        assert!(connect(text, "web", "nobody").is_err());
    }

    #[test]
    fn a_short_list_becomes_long_when_it_has_to_wait() {
        let text = "\
services:
  web:
    image: app
    depends_on:
      - cache
  cache:
    image: redis
  db:
    image: postgres:18
    healthcheck:
      test: pg_isready
";
        let new = connect(text, "web", "db").unwrap();
        let all = members(&compose::parse(&new).unwrap());
        assert_eq!(
            all[0].starts_after,
            [
                ("cache".to_owned(), Wait::Started),
                ("db".to_owned(), Wait::Healthy)
            ]
        );
        // A comment in the list would be lost, so the short form stays.
        let noted = text.replace("- cache", "- cache # first");
        let new = connect(&noted, "web", "db").unwrap();
        assert!(new.contains("- cache # first\n      - db\n"), "{new}");
    }
}
