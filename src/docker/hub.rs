//! Searching Docker Hub: images, their logos and tags.
//!
//! `docker search` gives neither logos nor tags, so this asks the site itself through
//! `curl`. What comes back was written by strangers: names are checked before they get
//! into a command, and logos are limited in size.

use adw::gtk::{gdk, glib};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{command, names};

const SITE: &str = "https://hub.docker.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The name for `docker pull`: "nginx" or "grafana/grafana".
    pub name: String,
    pub description: String,
    pub stars: u64,
    /// "1B+"
    pub pulls: String,
    pub official: bool,
    pub logo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Tag {
    pub name: String,
    /// Compressed size of the image for one kind of processor.
    #[serde(default)]
    pub full_size: u64,
    #[serde(default)]
    pub last_updated: Option<String>,
    #[serde(default)]
    images: Vec<TagImage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct TagImage {
    #[serde(default)]
    architecture: String,
}

impl Tag {
    /// "amd64, arm64"
    pub fn processors(&self) -> String {
        let mut names: Vec<&str> = self
            .images
            .iter()
            .map(|image| image.architecture.as_str())
            .filter(|name| !name.is_empty() && *name != "unknown")
            .collect();
        names.sort_unstable();
        names.dedup();
        names.join(", ")
    }
}

#[derive(Deserialize)]
struct Results<T> {
    results: Vec<T>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Entry {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    short_description: String,
    star_count: u64,
    rate_plans: Vec<Plan>,
    logo_url: Option<Logo>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Plan {
    repositories: Vec<Repository>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Repository {
    pull_count: String,
    is_official: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Logo {
    small: Option<String>,
}

pub async fn search(query: &str) -> Result<Vec<Found>, String> {
    let query = glib::Uri::escape_string(query, None, false);
    let url = format!("{SITE}/api/search/v3/catalog/search?query={query}&from=0&size=30");
    let answer: Results<Entry> = read(&url).await?;
    Ok(answer.results.into_iter().filter_map(found).collect())
}

fn found(entry: Entry) -> Option<Found> {
    // Other kinds are extensions, models and images that need a subscription.
    if entry.kind != "image" {
        return None;
    }
    let name = entry.id.strip_prefix("library/").unwrap_or(&entry.id);
    let repository = entry
        .rate_plans
        .into_iter()
        .flat_map(|plan| plan.repositories)
        .next()
        .unwrap_or_default();
    Some(Found {
        name: names::check_image(name).ok()?,
        description: entry.short_description,
        stars: entry.star_count,
        pulls: repository.pull_count,
        official: repository.is_official,
        logo: entry
            .logo_url
            .and_then(|logo| logo.small)
            .unwrap_or_default(),
    })
}

/// The newest tags, or those whose name contains `filter`.
pub async fn tags(name: &str, filter: &str) -> Result<Vec<Tag>, String> {
    let path = if name.contains('/') {
        name.to_owned()
    } else {
        format!("library/{name}")
    };
    let filter = glib::Uri::escape_string(filter, None, false);
    let url = format!("{SITE}/v2/repositories/{path}/tags?page_size=50&name={filter}");
    let answer: Results<Tag> = read(&url).await?;
    let fits = |tag: &Tag| names::check_image(&format!("{name}:{}", tag.name)).is_ok();
    Ok(answer.results.into_iter().filter(fits).collect())
}

fn curl<'a>(url: &'a str, limit: &'a str) -> [&'a str; 11] {
    [
        "curl",
        "--silent",
        "--show-error",
        "--fail",
        "--proto",
        "=https",
        "--max-time",
        "15",
        "--max-filesize",
        limit,
        url,
    ]
}

async fn read<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    let output = command::run(&curl(url, "8000000"), command::quick()).await;
    if let Some(problem) = output.problem {
        return Err(format!("Docker Hub does not answer. {problem}"));
    }
    serde_json::from_str(&output.text)
        .map_err(|e| format!("Docker Hub has answered in an unknown way: {e}"))
}

/// Where Docker Hub keeps its logos. Other places are not asked: whoever chooses the address
/// would learn who is searching, or could reach into the network of this machine.
const LOGO_SITES: [&str; 3] = [".gravatar.com", ".cloudfront.net", ".docker.com"];
/// In each direction. A small file can unpack to a picture that fills the memory.
const LARGEST_LOGO: u32 = 2048;

fn is_logo_address(url: &str) -> bool {
    let host = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next());
    host.is_some_and(|host| {
        // Nothing else: curl may understand other characters in another way than this.
        let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
        host.chars().all(is_name) && LOGO_SITES.iter().any(|site| host.ends_with(site))
    })
}

/// Width and height from the head of a PNG or JPEG file; nothing for everything else.
fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        return Some((number(16)?, number(20)?));
    }
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    // Blocks of a JPEG file: ff, kind, length in two bytes, content.
    let number = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let mut at = 2;
    loop {
        let [0xff, kind] = *bytes.get(at..at + 2)? else {
            return None;
        };
        // The kinds c0 to cf describe the picture, except these three.
        if (0xc0..=0xcf).contains(&kind) && !matches!(kind, 0xc4 | 0xc8 | 0xcc) {
            return Some((number(at + 7)?.into(), number(at + 5)?.into()));
        }
        at += 2 + usize::from(number(at + 2)?);
    }
}

/// The logo, if there is one that is safe to show.
pub async fn logo(url: &str) -> Option<gdk::Texture> {
    if !is_logo_address(url) {
        return None;
    }
    let bytes = command::run_for_bytes(&curl(url, "1000000"), command::quick()).await;
    let bytes = bytes.ok()?;
    let (width, height) = picture_size(&bytes)?;
    if width.max(height) > LARGEST_LOGO {
        return None;
    }
    gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_results_are_read() {
        let text = r#"{"total":3,"results":[
            {"id":"library/nginx","type":"image","short_description":"Official build","star_count":21451,
             "rate_plans":[{"repositories":[{"pull_count":"1B+","is_official":true}]}],
             "logo_url":{"small":"https://x/logo.png"}},
            {"id":"a/b","type":"image","short_description":"","star_count":0,"rate_plans":[],"logo_url":null},
            {"id":"--help","type":"image"},{"id":"dhi/nginx","type":"dhi"}]}"#;
        let answer: Results<Entry> = serde_json::from_str(text).unwrap();
        let found: Vec<Found> = answer.results.into_iter().filter_map(found).collect();
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].name.as_str(), found[0].official), ("nginx", true));
        assert_eq!(
            (found[1].name.as_str(), found[1].logo.as_str()),
            ("a/b", "")
        );
    }

    #[test]
    fn only_harmless_logos_are_shown() {
        assert!(is_logo_address("https://www.gravatar.com/avatar/1?s=80"));
        for wrong in [
            "http://www.gravatar.com/a",
            "https://router.local/a.png",
            "https://evil.example/.docker.com",
            "https://docker.com.evil.example/a",
            "https://evil.example#.docker.com/a",
            "https://evil.example?.docker.com/a",
            "https://me@evil.example\\.docker.com/a",
        ] {
            assert!(!is_logo_address(wrong), "{wrong}");
        }
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x40\0\x01\0\0";
        assert_eq!(picture_size(png), Some((64, 65536)));
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc2, 0, 11, 8, 0, 100, 0, 200, 3,
        ];
        assert_eq!(picture_size(&jpeg), Some((200, 100)));
        assert_eq!(picture_size(&jpeg[..15]), None);
        assert_eq!(picture_size(b"<svg>"), None);
    }

    #[test]
    fn tags_are_read() {
        let text = r#"{"name":"1.29","full_size":75901261,"last_updated":"2026-12-19T07:51:43Z",
            "images":[{"architecture":"arm64"},{"architecture":"amd64"},{"architecture":"unknown"},{"architecture":"arm64"}]}"#;
        let tag: Tag = serde_json::from_str(text).unwrap();
        assert_eq!(tag.processors(), "amd64, arm64");
    }
}
