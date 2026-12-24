//! Which containers work together and how. The same rules serve a compose file and
//! containers that exist already; both are first turned into [`Member`]s.
//!
//! One member uses another if it starts after it, or if one of its variables holds the
//! other's address. Being in one network is not a use: it only makes one possible.

mod map;
mod running;

use std::collections::BTreeSet;

pub use map::open;
pub use running::open_running;

/// What a member waits for before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Wait {
    Started,
    Healthy,
    Completed,
}

impl Wait {
    /// From the condition in a compose file.
    pub fn from_condition(text: &str) -> Self {
        match text {
            "service_healthy" => Self::Healthy,
            "service_completed_successfully" => Self::Completed,
            _ => Self::Started,
        }
    }
}

/// A service of a compose file, or a container.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub image: String,
    /// Other names under which it is found in its networks.
    pub aliases: Vec<String>,
    pub networks: Vec<String>,
    /// Names of members.
    pub starts_after: Vec<(String, Wait)>,
    /// "NAME=value"
    pub variables: Vec<String>,
    /// Named volumes and folders of the machine.
    pub volumes: Vec<String>,
    pub has_health_check: bool,
    /// Whether it works now; nothing for a file.
    pub is_running: Option<bool>,
}

/// `from` uses `to`; both are places in the list of members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    /// Networks that both are in.
    pub networks: Vec<String>,
    pub wait: Option<Wait>,
    /// Names of the variables that hold the address.
    pub variables: Vec<String>,
    /// Volumes and folders that both see.
    pub volumes: Vec<String>,
}

pub fn links(members: &[Member]) -> Vec<Link> {
    let mut links = Vec::new();
    for (from, user) in members.iter().enumerate() {
        for (to, used) in members.iter().enumerate() {
            if from == to {
                continue;
            }
            let wait = user
                .starts_after
                .iter()
                .find(|(name, _)| *name == used.name);
            let wait = wait.map(|(_, wait)| *wait);
            let variables = variables_for(user, used);
            if wait.is_none() && variables.is_empty() {
                continue;
            }
            links.push(Link {
                from,
                to,
                networks: shared(&user.networks, &used.networks),
                wait,
                variables,
                volumes: shared(&user.volumes, &used.volumes),
            });
        }
    }
    links
}

fn shared(a: &[String], b: &[String]) -> Vec<String> {
    a.iter().filter(|name| b.contains(name)).cloned().collect()
}

/// Variables of `user` that hold the address of `used`.
pub fn variables_for(user: &Member, used: &Member) -> Vec<String> {
    let names = || std::iter::once(&used.name).chain(&used.aliases);
    let pairs = user.variables.iter().filter_map(|v| v.split_once('='));
    pairs
        .filter(|(variable, value)| names().any(|name| is_address(variable, value, name)))
        .map(|(variable, _)| variable.to_owned())
        .collect()
}

/// Whether a value like "db", "db:5432" or "postgres://app@db/app" leads to `host`. A bare
/// name counts only in a variable that sounds like an address: a user may also be called
/// "db".
fn is_address(variable: &str, value: &str, host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    let variable = variable.to_uppercase();
    let sounds_like = |word| variable.contains(word);
    if value == host {
        let words = [
            "HOST", "SERVER", "ADDR", "URL", "ENDPOINT", "UPSTREAM", "BACKEND", "BROKER",
        ];
        return words.into_iter().any(sounds_like);
    }
    let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    value.match_indices(host).any(|(at, _)| {
        let before = &value[..at];
        let after = &value[at + host.len()..];
        let is_whole = !before.ends_with(is_part) && !after.starts_with(is_part);
        let port = after.strip_prefix(':').unwrap_or_default();
        let has_port = port.starts_with(|c: char| c.is_ascii_digit());
        let in_url = before.ends_with("//") || (before.ends_with('@') && before.contains("//"));
        let in_list = before.is_empty() || before.ends_with(',');
        is_whole && (in_url || (in_list && has_port))
    })
}

/// What will not work, or not always, the worst first.
pub fn problems(members: &[Member], links: &[Link]) -> Vec<String> {
    let mut found = BTreeSet::new();
    for link in links {
        let (user, used) = (&members[link.from], &members[link.to]);
        let (from, to) = (&user.name, &used.name);
        if link.networks.is_empty() {
            let text = format!("{from} cannot reach {to}: they have no network in common");
            found.insert((0, text));
        }
        if link.wait == Some(Wait::Healthy) && !used.has_health_check {
            let text = format!(
                "{from} waits until {to} is healthy, but {to} has no health check here. \
                 It starts only if the image brings one"
            );
            found.insert((1, text));
        }
        if link.wait.is_none() {
            let text = format!("{from} may start before {to}, nothing makes it wait");
            found.insert((2, text));
        }
        if link.wait == Some(Wait::Started) && used.has_health_check {
            let text = format!(
                "{from} does not wait until {to} is ready, although {to} has a health check"
            );
            found.insert((3, text));
        }
    }
    for member in members.iter().filter(|_| members.len() > 1) {
        for (variable, value) in member.variables.iter().filter_map(|v| v.split_once('=')) {
            let is_own = ["localhost", "127.0.0.1"]
                .iter()
                .any(|host| is_address(variable, value, host));
            if is_own && !is_listening(variable) {
                let text = format!(
                    "{variable} of {} leads to the container itself. \
                     Another container is reached by its name",
                    member.name
                );
                found.insert((4, text));
            }
        }
    }
    found.into_iter().map(|(_, text)| text).collect()
}

/// Variables that say where a program listens, not where it finds others.
fn is_listening(variable: &str) -> bool {
    let variable = variable.to_uppercase();
    ["LISTEN", "BIND", "PUBLIC", "ALLOWED"]
        .iter()
        .any(|word| variable.contains(word))
}

/// A link in words: "through back, waits until it is healthy, DB_HOST".
pub fn describe(link: &Link) -> String {
    let mut parts = Vec::new();
    if link.networks.is_empty() {
        parts.push("no network in common".to_owned());
    } else {
        parts.push(format!("through {}", link.networks.join(", ")));
    }
    parts.extend(link.wait.map(|wait| {
        match wait {
            Wait::Started => "starts after it",
            Wait::Healthy => "waits until it is healthy",
            Wait::Completed => "waits until it has finished",
        }
        .to_owned()
    }));
    if !link.variables.is_empty() {
        parts.push(format!("address in {}", link.variables.join(", ")));
    }
    if !link.volumes.is_empty() {
        parts.push(format!("same data in {}", link.volumes.join(", ")));
    }
    parts.join(" · ")
}
/// Members without a link stand below the others, so many side by side.
const ALONE_IN_A_ROW: usize = 4;

/// Column and row for every member: whoever uses another one stands left of it.
/// Members without links come last, below the others.
fn places(count: usize, links: &[Link]) -> Vec<(usize, usize)> {
    let mut columns = vec![0_usize; count];
    // As many rounds as there are members are enough, unless they use each other in a
    // circle; then the last round ends it.
    for _ in 0..count {
        let mut changed = false;
        for link in links {
            let wanted = columns[link.from] + 1;
            if columns[link.to] < wanted && wanted < count {
                columns[link.to] = wanted;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let is_linked = |i: usize| links.iter().any(|link| link.from == i || link.to == i);
    let mut rows = vec![0_usize; count.max(1)];
    let mut places = vec![(0, 0); count];
    for i in (0..count).filter(|i| is_linked(*i)) {
        places[i] = (columns[i], rows[columns[i]]);
        rows[columns[i]] += 1;
    }
    let first_free = rows.iter().max().copied().unwrap_or_default();
    for (n, i) in (0..count).filter(|i| !is_linked(*i)).enumerate() {
        places[i] = (n % ALONE_IN_A_ROW, first_free + n / ALONE_IN_A_ROW);
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, networks: &[&str], variables: &[&str]) -> Member {
        let texts = |list: &[&str]| list.iter().map(|&text| text.to_owned()).collect();
        Member {
            name: name.to_owned(),
            networks: texts(networks),
            variables: texts(variables),
            ..Member::default()
        }
    }

    #[test]
    fn addresses_are_told_from_other_texts() {
        for (variable, value) in [
            ("DB_HOST", "db"),
            ("ANYTHING", "db:5432"),
            ("BROKERS", "mq:1,db:5432"),
            ("DATABASE_URL", "postgres://app:pw@db:5432/app"),
            ("URL", "http://db/"),
            ("URL", "redis://db"),
        ] {
            assert!(is_address(variable, value, "db"), "{variable}={value}");
        }
        for (variable, value) in [
            ("DB_USER", "db"),
            ("URL", "http://mydb/"),
            ("URL", "http://db.example.com/"),
            ("NOTE", "db: main"),
            ("FILE", "/data/db"),
            ("URL", "http://web/db"),
        ] {
            assert!(!is_address(variable, value, "db"), "{variable}={value}");
        }
    }

    #[test]
    fn a_stack_is_linked_and_its_weak_spots_are_named() {
        let mut web = member(
            "web",
            &["front", "back"],
            &["DB_HOST=db", "CACHE=cache:6379"],
        );
        web.starts_after.push(("db".into(), Wait::Healthy));
        let mut db = member("db", &["back"], &["MARIADB_USER=web"]);
        db.has_health_check = true;
        let cache = member("cache", &["other"], &["API_URL=http://localhost:80"]);
        let all = [web, db, cache];
        let found = links(&all);
        let ends: Vec<_> = found.iter().map(|link| (link.from, link.to)).collect();
        assert_eq!(ends, [(0, 1), (0, 2)]);
        assert_eq!(
            describe(&found[0]),
            "through back · waits until it is healthy · address in DB_HOST"
        );
        let problems = problems(&all, &found);
        assert_eq!(problems.len(), 3);
        assert!(problems[0].starts_with("web cannot reach cache"));
        assert!(problems[1].starts_with("web may start before cache"));
        assert!(problems[2].starts_with("API_URL of cache leads to the container itself"));
    }

    #[test]
    fn users_stand_left_of_what_they_use() {
        let link = |from, to| Link {
            from,
            to,
            networks: Vec::new(),
            wait: None,
            variables: Vec::new(),
            volumes: Vec::new(),
        };
        // 0 uses 1 and 2, 1 uses 2; 3 is alone.
        let all = [link(0, 1), link(0, 2), link(1, 2)];
        assert_eq!(places(4, &all), [(0, 0), (1, 0), (2, 0), (0, 1)]);
        // A circle ends too, and everything stays inside.
        let circle = places(2, &[link(0, 1), link(1, 0)]);
        assert!(circle.iter().all(|(column, _)| *column < 2));
        assert!(places(0, &[]).is_empty());
    }
}
