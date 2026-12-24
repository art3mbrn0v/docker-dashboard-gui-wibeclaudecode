//! The lists of a service: ports, volumes, variables, networks and the services it waits
//! for. Each can be written in several ways, and the way of the file stays.

use serde_norway::{Mapping, Value};

use super::super::source::REFUSED;
use super::super::yaml::{Doc, Node, quote, scalar};
use super::{finish, get, parse, remove};

const HEALTHY: &str = "service_healthy";

/// Parts of a service that hold several entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Ports,
    Volumes,
    Environment,
    Networks,
    DependsOn,
}

impl List {
    fn key(self) -> &'static str {
        match self {
            Self::Ports => "ports",
            Self::Volumes => "volumes",
            Self::Environment => "environment",
            Self::Networks => "networks",
            Self::DependsOn => "depends_on",
        }
    }

    /// An entry of a mapping: its key, its value and its lines.
    fn pair(self, text: &str, indent: usize) -> (String, Value, Vec<String>) {
        let pad = " ".repeat(indent);
        match (self, text.split_once('=')) {
            (Self::Environment, Some((key, value))) => (
                key.to_owned(),
                Value::from(value),
                vec![format!("{pad}{}: {}", quote(key), quote(value))],
            ),
            // "db", or "db=service_healthy"
            (Self::DependsOn, parts) => {
                let (name, condition) = parts.unwrap_or((text, "service_started"));
                let mut map = Mapping::new();
                map.insert("condition".into(), condition.into());
                let lines = vec![
                    format!("{pad}{}:", quote(name)),
                    format!("{pad}  condition: {condition}"),
                ];
                (name.to_owned(), Value::Mapping(map), lines)
            }
            _ => (
                text.to_owned(),
                Value::Null,
                vec![format!("{pad}{}:", quote(text))],
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The short form: "80:80", "data:/data", "NAME=value".
    pub text: String,
    /// Written in the long form; it can be kept or deleted here, but not changed.
    pub complex: bool,
}

/// Entries of a list, or nothing if it is written in an unknown way.
pub fn entries(value: &Value, service: &str, list: List) -> Option<Vec<Entry>> {
    let long = |map: &Mapping| {
        let part = |names: [&str; 2]| names.iter().find_map(|name| scalar(map.get(*name)?));
        let from = part(["published", "source"]);
        let to = part(["target", "path"]);
        let parts: Vec<String> = from.into_iter().chain(to).collect();
        parts.join(":")
    };
    match get(value, &["services", service, list.key()]) {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Sequence(items)) => items
            .iter()
            .map(|item| match item {
                Value::Mapping(map) => Some(Entry {
                    text: long(map),
                    complex: true,
                }),
                _ => scalar(item).map(|text| Entry {
                    complex: text.contains('\n'),
                    text,
                }),
            })
            .collect(),
        Some(Value::Mapping(map)) if !matches!(list, List::Ports | List::Volumes) => map
            .iter()
            .map(|(key, value)| {
                let key = scalar(key)?;
                Some(match (list, value) {
                    (List::Environment, value) if !value.is_null() => match scalar(value) {
                        Some(value) => Entry {
                            complex: value.contains('\n'),
                            text: format!("{key}={value}"),
                        },
                        None => return None,
                    },
                    (_, value) => Entry {
                        text: key,
                        complex: !value.is_null(),
                    },
                })
            })
            .collect(),
        Some(_) => None,
    }
}

/// The short form as the fields of the form, or nothing if it does not fit in them.
/// Ports: this machine, container. Volumes: source, path inside, options.
/// Environment: name, value.
pub fn split(list: List, text: &str) -> Option<Vec<String>> {
    let parts: Vec<&str> = match list {
        // A default inside of a variable, ${PORT:-80}, has colons of its own.
        List::Ports | List::Volumes if text.contains('$') => return None,
        List::Ports => match text.rsplit_once(':') {
            Some((host, container)) => vec![host, container],
            None => vec!["", text],
        },
        List::Volumes => match text.split(':').collect::<Vec<_>>()[..] {
            [target] => vec!["", target, ""],
            [source, target] => vec![source, target, ""],
            [source, target, options] => vec![source, target, options],
            _ => return None,
        },
        List::Environment => match text.split_once('=') {
            Some((name, value)) => vec![name, value],
            None => vec![text, ""],
        },
        List::Networks | List::DependsOn => vec![text],
    };
    Some(parts.into_iter().map(str::to_owned).collect())
}

/// The other way round; nothing while the needed field is still empty.
pub fn join(list: List, cells: &[String]) -> Option<String> {
    let cells: Vec<&str> = cells.iter().map(|cell| cell.trim()).collect();
    match (list, &cells[..]) {
        (List::Ports, ["", container]) => some(container),
        (List::Ports, [host, container]) => Some(format!("{host}:{}", some(container)?)),
        (List::Volumes, ["", target, _]) => some(target),
        (List::Volumes, [source, target, ""]) => Some(format!("{source}:{}", some(target)?)),
        (List::Volumes, [source, target, options]) => {
            Some(format!("{source}:{}:{options}", some(target)?))
        }
        (List::Environment, [name, value]) => Some(format!("{}={value}", some(name)?)),
        (_, [text]) => some(text),
        _ => None,
    }
}

fn some(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

/// What to do with one entry; the number is its place in the old list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Keep(usize),
    Change(usize, String),
    New(String),
}

impl Row {
    /// Its new text, unless it stays as it is.
    fn text(&self) -> Option<&str> {
        match self {
            Self::Keep(_) => None,
            Self::Change(_, text) | Self::New(text) => Some(text),
        }
    }
}

pub fn set_entries(text: &str, service: &str, list: List, rows: &[Row]) -> Result<String, String> {
    let path = ["services", service, list.key()];
    if rows.is_empty() {
        return remove(text, &path);
    }
    let value = parse(text)?;
    let old = entries(&value, service, list).ok_or(REFUSED)?;
    let current = get(&value, &path);
    let pairs = current
        .and_then(Value::as_mapping)
        .filter(|pairs| !pairs.is_empty());
    let expected = match pairs {
        Some(pairs) => Value::Mapping(mapping_of(list, pairs, rows)?),
        None => {
            let items = current.and_then(Value::as_sequence);
            Value::Sequence(sequence_of(items.map_or(&[], Vec::as_slice), rows)?)
        }
    };
    let render = |text: &str, indent: usize| match pairs {
        Some(_) => list.pair(text, indent).2,
        None => vec![format!("{}- {}", " ".repeat(indent), quote(text))],
    };

    let mut doc = Doc::new(text);
    match doc.find(&path) {
        None => {
            let indent = doc.child_indent(&path[..2]) + doc.step();
            let new = rows.iter().filter_map(Row::text);
            let lines = new.flat_map(|text| render(text, indent)).collect();
            doc.insert(&path, "", lines)?;
        }
        Some(node) => {
            let children = doc.children(Some(&node));
            let has_lines = !old.is_empty() && children.len() == old.len();
            if has_lines && doc.opens_block(&node) {
                rewrite_lines(&mut doc, &node, &children, rows, render);
            } else {
                // Written in one line, [a, b]. It becomes a list with a line for each.
                let indent = node.indent + doc.step();
                let mut lines = Vec::new();
                for row in rows {
                    lines.extend(render(text_in(&old, row)?, indent));
                }
                doc.set_value(&node, "", lines);
            }
        }
    }
    finish(&doc, value, &path, Some(expected))
}

/// What a mapping has to mean after the change.
fn mapping_of(list: List, old: &Mapping, rows: &[Row]) -> Result<Mapping, String> {
    let mut result = Mapping::new();
    for row in rows {
        let (key, value) = match row {
            Row::Keep(i) => {
                let (key, value) = old.iter().nth(*i).ok_or(REFUSED)?;
                (key.clone(), value.clone())
            }
            Row::Change(_, text) | Row::New(text) => {
                let (key, value, _) = list.pair(text, 0);
                (Value::from(key), value)
            }
        };
        if let Some(name) = scalar(&key).filter(|_| result.contains_key(&key)) {
            return Err(format!("{name} is there twice"));
        }
        result.insert(key, value);
    }
    Ok(result)
}

/// What a list has to mean after the change.
fn sequence_of(old: &[Value], rows: &[Row]) -> Result<Vec<Value>, String> {
    let item = |row: &Row| match row {
        Row::Keep(i) => old.get(*i).cloned().ok_or(REFUSED.to_owned()),
        Row::Change(_, text) | Row::New(text) => Ok(Value::from(text.as_str())),
    };
    rows.iter().map(item).collect()
}

/// The short form of an entry after the change.
fn text_in<'a>(old: &'a [Entry], row: &'a Row) -> Result<&'a str, String> {
    match row {
        Row::Keep(i) => {
            let entry = old.get(*i).filter(|entry| !entry.complex);
            Ok(&entry.ok_or(REFUSED)?.text)
        }
        Row::Change(_, text) | Row::New(text) => Ok(text),
    }
}

/// Every entry has lines of its own. The comments above an entry stay with it.
fn rewrite_lines(
    doc: &mut Doc,
    node: &Node,
    children: &[Node],
    rows: &[Row],
    render: impl Fn(&str, usize) -> Vec<String>,
) {
    let indent = children[0].indent;
    // Where the lines of an entry begin, with the comments above it.
    let lead = |i: usize| i.checked_sub(1).map_or(node.start + 1, |p| children[p].end);
    let mut body = Vec::new();
    for row in rows {
        match row {
            Row::New(text) => body.extend(render(text, indent)),
            Row::Keep(i) => body.extend_from_slice(&doc.lines[lead(*i)..children[*i].end]),
            Row::Change(i, text) => {
                let child = &children[*i];
                body.extend_from_slice(&doc.lines[lead(*i)..child.start]);
                let mut lines = render(text, indent);
                if child.is_one_line() {
                    lines[0].push_str(doc.comment(child));
                }
                body.extend(lines);
            }
        }
    }
    doc.lines.splice(node.start + 1..node.end, body);
}

/// Lets a service start after another one; `healthy`: only when that one works.
pub fn start_after(
    text: &str,
    service: &str,
    other: &str,
    healthy: bool,
) -> Result<String, String> {
    let path = ["services", service, List::DependsOn.key()];
    let value = parse(text)?;
    let old = entries(&value, service, List::DependsOn).ok_or(REFUSED)?;
    let current = get(&value, &path);
    let is_long = current.is_some_and(Value::is_mapping) && !old.is_empty();
    let mut rows: Vec<Row> = (0..old.len()).map(Row::Keep).collect();
    // Only the long form has a condition.
    if !is_long {
        let doc = Doc::new(text);
        let node = doc.find(&path);
        let has_comment = node.is_some_and(|node| {
            let mut lines = doc.lines[node.start..node.end].iter();
            lines.any(|line| line.contains('#'))
        });
        if !healthy || has_comment {
            rows.push(Row::New(other.to_owned()));
            return set_entries(text, service, List::DependsOn, &rows);
        }
    }
    let new = if healthy {
        format!("{other}={HEALTHY}")
    } else {
        other.to_owned()
    };
    if is_long {
        rows.push(Row::New(new));
        return set_entries(text, service, List::DependsOn, &rows);
    }
    let text = remove(text, &path)?;
    let mut doc = Doc::new(&text);
    let indent = doc.child_indent(&path[..2]) + doc.step();
    let (mut lines, mut expected) = (Vec::new(), Mapping::new());
    for name in old.into_iter().map(|entry| entry.text).chain([new]) {
        let (key, value, new) = List::DependsOn.pair(&name, indent);
        expected.insert(key.into(), value);
        lines.extend(new);
    }
    doc.insert(&path, "", lines)?;
    finish(&doc, value, &path, Some(Value::Mapping(expected)))
}
