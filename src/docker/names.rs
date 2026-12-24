//! Checks names before they get into a command: a text that starts with a dash would be
//! an option there.

/// Checks what was typed: the clean value, or what is wrong with it.
pub type Check = fn(&str) -> Result<String, &'static str>;

/// Names of networks, services and the like.
pub fn check_name(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if text.starts_with(|c: char| c.is_ascii_alphanumeric()) && text.chars().all(fits) {
        Ok(text.to_owned())
    } else {
        Err("Latin letters, digits, dots, dashes and underscores; a letter or digit first")
    }
}

/// An image inside of a Dockerfile.
pub fn check_stage(text: &str) -> Result<String, &'static str> {
    let is_small = !text.contains(|c: char| c.is_ascii_uppercase());
    check_name(text)
        .ok()
        .filter(|name| is_small && name.starts_with(|c: char| c.is_ascii_lowercase()))
        .ok_or("Small latin letters, digits, dots, dashes and underscores; a letter first")
}

/// An image with an optional registry and tag.
pub fn check_image(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    let fits = |c: char| c.is_ascii_alphanumeric() || "._-/:@".contains(c);
    if text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text.chars().all(fits)
        && !text.ends_with([':', '/', '@'])
    {
        Ok(text.to_owned())
    } else {
        Err("For example nginx:alpine or registry.local:5000/app:1.2")
    }
}

/// Docker itself means "latest" by a name without a tag; here it is said.
pub fn with_tag(image: &str) -> String {
    // The colon of "host:5000/app" is not one of a tag.
    let last = image.rsplit('/').next().unwrap_or_default();
    if last.contains([':', '@']) {
        image.to_owned()
    } else {
        format!("{image}:latest")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_cannot_be_smuggled_in_as_names() {
        for wrong in ["", " ", "--help", "-t", "a b", "a;b", "a\nb"] {
            assert!(check_name(wrong).is_err(), "{wrong:?}");
            assert!(check_image(wrong).is_err(), "{wrong:?}");
        }
        assert_eq!(check_name(" my-net_1 ").as_deref(), Ok("my-net_1"));
        for image in [
            "nginx",
            "nginx:alpine",
            "registry.local:5000/team/app:1.2",
            "a@sha256:00ff",
        ] {
            assert_eq!(check_image(image).as_deref(), Ok(image));
        }
        assert!(check_image("nginx:").is_err());
        assert!(check_stage("web-1").is_ok());
        assert!(check_stage("Web").is_err() && check_stage("1").is_err());
    }

    #[test]
    fn a_port_is_not_a_tag() {
        for (typed, full) in [
            ("nginx", "nginx:latest"),
            ("nginx:alpine", "nginx:alpine"),
            ("registry.local:5000/app", "registry.local:5000/app:latest"),
            ("app@sha256:00ff", "app@sha256:00ff"),
        ] {
            assert_eq!(with_tag(typed), full);
        }
    }
}
