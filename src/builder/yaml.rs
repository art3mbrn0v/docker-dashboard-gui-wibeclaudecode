//! The text of a YAML file as lines, so that one entry can be changed and everything else,
//! comments included, stays as it was written.
//!
//! This knows only the common way to write YAML, one entry on a line. Its users read the
//! new text again and compare the meaning, so an unusual file is refused, not broken.

use std::ops::Range;

use serde_norway::Value;

use super::source::REFUSED;

/// Text of a simple value; nothing for a list or a mapping.
pub fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(yes) => Some(yes.to_string()),
        _ => None,
    }
}

/// The text as YAML that is certainly read back as this text.
pub fn quote(text: &str) -> String {
    let plain = text.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '.'))
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:=+-@".contains(c))
        && !text.ends_with(':')
        // Some YAML readers take these for something other than text.
        && !["yes", "no", "on", "off", "y", "n", "true", "false", "null"]
            .contains(&text.to_ascii_lowercase().as_str())
        && serde_norway::from_str::<Value>(text).is_ok_and(|value| value == *text);
    if plain {
        text.to_owned()
    } else {
        // A JSON string is also a YAML string.
        Value::from(text)
            .as_str()
            .and_then(|text| serde_json::to_string(text).ok())
            .unwrap_or_default()
    }
}

/// One entry of a mapping or a list, as lines of the text.
#[derive(Debug, Clone)]
pub struct Node {
    pub start: usize,
    pub end: usize,
    pub indent: usize,
}

impl Node {
    pub fn is_one_line(&self) -> bool {
        self.end - self.start == 1
    }
}

/// The text as lines.
pub struct Doc {
    pub lines: Vec<String>,
    line_end: &'static str,
}

impl Doc {
    pub fn new(text: &str) -> Self {
        Self {
            lines: text.lines().map(str::to_owned).collect(),
            line_end: if text.contains("\r\n") { "\r\n" } else { "\n" },
        }
    }

    pub fn text(&self) -> String {
        let mut text = self.lines.join(self.line_end);
        text.push_str(self.line_end);
        text
    }

    pub fn children(&self, parent: Option<&Node>) -> Vec<Node> {
        let range: Range<usize> = parent.map_or(0..self.lines.len(), |p| p.start + 1..p.end);
        let is_mark = |line: &str| {
            parent.is_none() && (line.starts_with("---") || line.starts_with(['%', '.']))
        };
        let content: Vec<usize> = range
            .clone()
            .filter(|i| is_content(&self.lines[*i]) && !is_mark(&self.lines[*i]))
            .collect();
        let Some(first) = content.first().map(|i| &self.lines[*i]) else {
            return Vec::new();
        };
        let (indent, dashes) = (indent_of(first), is_item(first));
        if parent.is_some_and(|p| indent < p.indent || (indent == p.indent && !dashes)) {
            return Vec::new();
        }
        let starts: Vec<usize> = content
            .into_iter()
            .filter(|i| indent_of(&self.lines[*i]) == indent && is_item(&self.lines[*i]) == dashes)
            .collect();
        starts
            .iter()
            .enumerate()
            .map(|(n, start)| {
                let limit = starts.get(n + 1).copied().unwrap_or(range.end);
                // Comments after an entry belong to it only if they are deeper.
                let end = (*start..limit)
                    .rev()
                    .find(|i| {
                        let line = &self.lines[*i];
                        is_content(line) || (!line.trim().is_empty() && indent_of(line) > indent)
                    })
                    .map_or(start + 1, |last| last + 1);
                Node {
                    start: *start,
                    end,
                    indent,
                }
            })
            .collect()
    }

    pub fn find(&self, path: &[&str]) -> Option<Node> {
        let mut found: Option<Node> = None;
        for key in path {
            let next = self
                .children(found.as_ref())
                .into_iter()
                .find(|node| key_of(&self.lines[node.start]).is_some_and(|(k, _)| k == *key));
            found = Some(next?);
        }
        found
    }

    /// Nothing but a comment or an anchor stands after the key.
    pub fn opens_block(&self, node: &Node) -> bool {
        let after = value_of(&self.lines[node.start]);
        let after = after[..after.len() - self.comment(node).len()].trim();
        after.is_empty() || (after.starts_with('&') && !after.contains(' '))
    }

    /// Spaces per level, as the file does it.
    pub fn step(&self) -> usize {
        self.children(None)
            .iter()
            .filter_map(|top| Some(self.children(Some(top)).first()?.indent))
            .find(|indent| *indent > 0)
            .unwrap_or(2)
    }

    /// Where the entries inside `path` start, whether or not there are any.
    pub fn child_indent(&self, path: &[&str]) -> usize {
        let Some((_, parent)) = path.split_last() else {
            return 0;
        };
        match self.find(path) {
            Some(node) => match self.children(Some(&node)).first() {
                Some(child) => child.indent,
                None => node.indent + self.step(),
            },
            None => self.child_indent(parent) + self.step(),
        }
    }

    /// Replaces everything that stands after the key; a comment on its line stays.
    pub fn set_value(&mut self, node: &Node, written: &str, body: Vec<String>) {
        let line = &self.lines[node.start];
        let after = value_of(line);
        let key = &line[..line.len() - after.len()];
        let comment = if node.is_one_line() {
            comment_of(after)
        } else {
            ""
        };
        let space = if written.is_empty() { "" } else { " " };
        let line = format!("{key}{space}{written}{comment}");
        self.lines.splice(node.start..node.end, [line]);
        let at = node.start + 1;
        self.lines.splice(at..at, body);
    }

    /// The comment at the end of the first line of an entry, with the space before it.
    pub fn comment(&self, node: &Node) -> &str {
        comment_of(value_of(&self.lines[node.start]))
    }

    /// Adds a key at the end of its parent, and the parents that are missing.
    pub fn insert(
        &mut self,
        path: &[&str],
        written: &str,
        body: Vec<String>,
    ) -> Result<(), String> {
        let (key, parent) = path.split_last().ok_or(REFUSED)?;
        let indent = self.child_indent(parent);
        let space = if written.is_empty() { "" } else { " " };
        let mut lines = vec![format!(
            "{}{}:{space}{written}",
            " ".repeat(indent),
            quote(key)
        )];
        lines.extend(body);
        if parent.is_empty() {
            let end = self
                .children(None)
                .last()
                .map_or(self.lines.len(), |n| n.end);
            if end > 0 {
                lines.insert(0, String::new());
            }
            self.lines.splice(end..end, lines);
            return Ok(());
        }
        let Some(node) = self.find(parent) else {
            return self.insert(parent, "", lines);
        };
        if !self.opens_block(&node) {
            let inside = value_of(&self.lines[node.start]);
            let inside = inside[..inside.len() - comment_of(inside).len()].trim();
            if !matches!(inside, "{}" | "[]" | "~" | "null") {
                return Err(REFUSED.to_owned());
            }
            self.set_value(&node, "", lines);
            return Ok(());
        }
        self.lines.splice(node.end..node.end, lines);
        Ok(())
    }
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_content(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && !line.starts_with('#')
}

fn is_item(line: &str) -> bool {
    let line = line.trim();
    line == "-" || line.starts_with("- ")
}

/// The key of a line and the place right after its colon.
fn key_of(line: &str) -> Option<(String, usize)> {
    let indent = indent_of(line);
    let text = &line[indent..];
    let colon = if text.starts_with(['"', '\'']) {
        let end = closing_quote(text)?;
        let gap = text[end..].find(':')?;
        text[end..end + gap]
            .trim()
            .is_empty()
            .then_some(end + gap)?
    } else {
        match text.find(": ") {
            Some(colon) => colon,
            None => text.trim_end().strip_suffix(':')?.len(),
        }
    };
    let key = serde_norway::from_str::<Value>(&text[..colon]).ok()?;
    Some((scalar(&key)?, indent + colon + 1))
}

/// Byte after the quote that closes the one at the start.
fn closing_quote(text: &str) -> Option<usize> {
    let quote = text.chars().next()?;
    let mut chars = text.char_indices().skip(1);
    while let Some((at, c)) = chars.next() {
        if c == '\\' && quote == '"' {
            chars.next();
        } else if c == quote {
            return Some(at + 1);
        }
    }
    None
}

/// What stands after the key or the dash, with the space before it.
fn value_of(line: &str) -> &str {
    if is_item(line) {
        let indent = indent_of(line);
        return &line[indent + 1..];
    }
    key_of(line).map_or("", |(_, at)| &line[at..])
}

/// The comment at the end of a value, with the space before it.
fn comment_of(value: &str) -> &str {
    let start = value.len() - value.trim_start().len();
    let rest = &value[start..];
    let skip = if rest.starts_with(['"', '\'']) {
        closing_quote(rest).unwrap_or(rest.len())
    } else {
        0
    };
    // With an empty value the comment starts right in the space after the key.
    let from = (start + skip).saturating_sub(usize::from(start > 0 && skip == 0));
    match value[from..].find(" #") {
        Some(at) => {
            let before = value[..from + at].trim_end().len();
            &value[before..]
        }
        None => "",
    }
}
