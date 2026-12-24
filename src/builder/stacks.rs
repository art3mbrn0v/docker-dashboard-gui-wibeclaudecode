//! Ready-made compose files: several containers that are already linked, with health checks,
//! limits, ports for this machine only, and no password in the text.

pub struct Stack {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub text: &'static str,
    /// Files that belong beside the compose file: path and content.
    pub files: &'static [(&'static str, &'static str)],
}

const FIRST_PAGE: &[(&str, &str)] = &[("www/index.php", include_str!("stacks/index.php"))];

pub const STACKS: &[Stack] = &[
    Stack {
        title: "LAMP",
        subtitle: "PHP on Apache, MariaDB, phpMyAdmin",
        text: include_str!("stacks/lamp.yml"),
        files: FIRST_PAGE,
    },
    Stack {
        title: "LEMP",
        subtitle: "nginx, PHP-FPM, MariaDB",
        text: include_str!("stacks/lemp.yml"),
        files: FIRST_PAGE,
    },
    Stack {
        title: "WordPress",
        subtitle: "WordPress, MariaDB",
        text: include_str!("stacks/wordpress.yml"),
        files: &[],
    },
    Stack {
        title: "PostgreSQL",
        subtitle: "PostgreSQL, Adminer",
        text: include_str!("stacks/postgres.yml"),
        files: &[],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::{compose, connect};
    use crate::links;

    #[test]
    fn stacks_are_linked_without_problems_and_can_be_edited() {
        for stack in STACKS {
            let title = stack.title;
            let value = compose::parse(stack.text).unwrap();
            let members = connect::members(&value);
            let links = links::links(&members);
            assert!(links.len() + 1 >= members.len(), "{title}");
            assert_eq!(links::problems(&members, &links), [""; 0], "{title}");
            for member in &members {
                let path = ["services", &member.name, "restart"];
                let new = compose::set_text(stack.text, &path, "always").unwrap();
                assert_ne!(new, stack.text, "{title}");
            }
            for link in &links {
                let (from, to) = (&members[link.from].name, &members[link.to].name);
                let alone = connect::disconnect(stack.text, from, to).unwrap();
                let again = connect::connect(&alone, from, to).unwrap();
                let again = connect::members(&compose::parse(&again).unwrap());
                assert!(links::links(&again).len() == links.len(), "{title}: {from}");
            }
        }
    }

    #[test]
    fn stacks_are_reached_only_from_this_machine_and_hold_no_password() {
        for stack in STACKS {
            let value = compose::parse(stack.text).unwrap();
            for service in compose::services(&value) {
                let list = |list| compose::entries(&value, &service, list).unwrap();
                for port in list(compose::List::Ports) {
                    assert!(port.text.starts_with("127.0.0.1:"), "{}", port.text);
                }
                for variable in list(compose::List::Environment) {
                    let (name, value) = variable.text.split_once('=').unwrap();
                    assert!(
                        !name.contains("PASSWORD") || value.starts_with("${"),
                        "{name}"
                    );
                }
                let limit = compose::field(&value, &["services", &service, "mem_limit"]);
                assert!(matches!(limit, compose::Field::Text(text) if !text.is_empty()));
            }
        }
    }
}
