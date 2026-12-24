//! Common tasks for the beginning, and a search in them and in all commands of Docker.

use super::manual::Manual;

pub struct Recipe {
    pub task: &'static str,
    /// Without `docker`. A space at the end: something has to follow.
    pub command: &'static str,
}

const fn to(task: &'static str, command: &'static str) -> Recipe {
    Recipe { task, command }
}

pub const GROUPS: [(&str, &[Recipe]); 4] = [
    (
        "Look",
        &[
            to("Show running containers", "ps"),
            to("Show all containers", "ps --all"),
            to("Follow the log of a container", "logs --follow --tail 50 "),
            to("Show load and memory", "stats"),
            to("Show images", "images"),
            to("Show what takes disk space", "system df"),
        ],
    ),
    (
        "Work",
        &[
            to("Try an image, without leaving a container", "run --rm -it "),
            to("Run a command in a container", "exec -it "),
            to("Copy a file into or out of a container", "cp "),
            to("Download an image", "pull "),
            to("Restart a container", "restart "),
            to("Show every detail of a container", "inspect "),
        ],
    ),
    (
        "Compose, in the folder of the project",
        &[
            to("Start the project", "compose up --detach"),
            to("Show its containers", "compose ps"),
            to("Follow its logs", "compose logs --follow --tail 50"),
            to("Get newer images", "compose pull"),
            to("Stop it and remove its containers", "compose down"),
        ],
    ),
    (
        "Clean Up",
        &[
            to("Delete stopped containers", "container prune"),
            to("Delete images without a name", "image prune"),
            to("Clear the build cache", "builder prune"),
        ],
    ),
];

/// What fits to a search: the task or description, and the command.
pub fn search(text: &str, docker: &Manual) -> Vec<(String, String)> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let fits = |task: &str, command: &str| {
        let text = format!("{task} docker {command}").to_lowercase();
        words.iter().all(|word| text.contains(word))
    };
    let recipes = GROUPS.iter().flat_map(|(_, recipes)| recipes.iter());
    let recipes = recipes.map(|recipe| (recipe.task.to_owned(), recipe.command.to_owned()));
    let commands = docker.commands.iter();
    let commands = commands.map(|(name, about)| (about.clone(), format!("{name} ")));
    let mut found: Vec<(String, String)> = Vec::new();
    for (task, command) in recipes.chain(commands) {
        let is_new = found.iter().all(|(_, known)| *known != command);
        if is_new && fits(&task, &command) {
            found.push((task, command));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::line::is_plain;
    use crate::terminal::manual::tests::DOCKER;

    #[test]
    fn tasks_and_commands_are_found_by_their_words() {
        let docker = Manual::parse(DOCKER, &[]);
        let found = |text: &str| {
            let found = search(text, &docker).into_iter();
            found.map(|(_, command)| command).collect::<Vec<_>>()
        };
        assert_eq!(found("download"), ["pull "]);
        assert_eq!(found("Volumes manage"), ["volume "]);
        assert_eq!(found("no such thing"), Vec::<String>::new());
    }

    #[test]
    fn recipes_can_be_typed() {
        for recipe in GROUPS.iter().flat_map(|(_, recipes)| recipes.iter()) {
            assert!(
                recipe
                    .command
                    .split(' ')
                    .all(|w| w.is_empty() || is_plain(w))
            );
        }
    }
}
