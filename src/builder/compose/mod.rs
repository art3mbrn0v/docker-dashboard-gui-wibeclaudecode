//! Changes to a compose file made by the form, which leave the rest of its text alone.
//!
//! The text is changed line by line, so comments and the order stay. Then the new text is
//! read again and compared with what the change should have given. If anything else
//! differs, the change is refused: such a place has to be edited in the text.

mod entries;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use serde_norway::{Mapping, Value};

use super::source::REFUSED;
use super::yaml::{Doc, quote};

pub use super::yaml::scalar;
pub use entries::{Entry, List, Row, entries, join, set_entries, split, start_after};

pub const EMPTY: &str = "services:\n";

/// Reads the text. An empty file is an empty mapping.
pub fn parse(text: &str) -> Result<Value, String> {
    match serde_norway::from_str(text).map_err(|e| e.to_string())? {
        Value::Null => Ok(Value::Mapping(Mapping::new())),
        value @ Value::Mapping(_) => Ok(value),
        _ => Err("This is not a compose file: there are no keys in it".to_owned()),
    }
}

pub fn get<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter()
        .try_fold(value, |value, key| value.as_mapping()?.get(*key))
}

fn keys(value: &Value, path: &[&str]) -> Vec<String> {
    get(value, path)
        .and_then(Value::as_mapping)
        .map(|map| map.keys().filter_map(scalar).collect())
        .unwrap_or_default()
}

pub fn services(value: &Value) -> Vec<String> {
    keys(value, &["services"])
}

/// One value as a form can show it.
#[derive(Debug, PartialEq, Eq)]
pub enum Field {
    Text(String),
    /// Written in a way that only the text can show.
    Complex,
}

pub fn field(value: &Value, path: &[&str]) -> Field {
    match get(value, path) {
        None | Some(Value::Null) => Field::Text(String::new()),
        Some(value) => match scalar(value) {
            Some(text) if !text.contains('\n') => Field::Text(text),
            _ => Field::Complex,
        },
    }
}

/// Like [`set_text`], and knows both forms of "build": the short one is only a folder and
/// cannot say which image of the Dockerfile is meant, so it becomes a long one for that.
pub fn set_field(text: &str, path: &[&str], new: &str) -> Result<String, String> {
    let ["services", service, "build", rest @ ..] = path else {
        return set_text(text, path, new);
    };
    let build = ["services", service, "build"];
    let folder = ["services", service, "build", "context"];
    let value = parse(text)?;
    match (get(&value, &build), rest) {
        (Some(Value::Mapping(_)), []) => set_text(text, &folder, new),
        (Some(short), [_, ..]) if !short.is_mapping() => {
            let short = scalar(short).ok_or(REFUSED)?;
            let text = set_text(&remove(text, &build)?, &folder, &short)?;
            set_text(&text, path, new)
        }
        _ => set_text(text, path, new),
    }
}

/// Writes one value. An empty one removes the key.
pub fn set_text(text: &str, path: &[&str], new: &str) -> Result<String, String> {
    if new.is_empty() {
        return remove(text, path);
    }
    set_value(text, path, &quote(new), Value::from(new))
}

fn set_value(text: &str, path: &[&str], written: &str, new: Value) -> Result<String, String> {
    let value = parse(text)?;
    let mut doc = Doc::new(text);
    match doc.find(path) {
        None => doc.insert(path, written, Vec::new())?,
        Some(node) => {
            if field(&value, path) == Field::Complex {
                return Err(REFUSED.to_owned());
            }
            doc.set_value(&node, written, Vec::new());
        }
    }
    finish(&doc, value, path, Some(new))
}

pub fn remove(text: &str, path: &[&str]) -> Result<String, String> {
    let value = parse(text)?;
    let mut doc = Doc::new(text);
    let Some(node) = doc.find(path) else {
        return if get(&value, path).is_none() {
            Ok(text.to_owned())
        } else {
            Err(REFUSED.to_owned())
        };
    };
    // A health check without its command would be an empty heading.
    if path.len() == 4 && keys(&value, &path[..3]).len() == 1 {
        return remove(text, &path[..3]);
    }
    doc.lines.drain(node.start..node.end);
    finish(&doc, value, path, None)
}

pub fn add_service(text: &str, name: &str, image: &str) -> Result<String, String> {
    if services(&parse(text)?).iter().any(|s| s == name) {
        return Err(format!("There is already a service {name}"));
    }
    set_text(text, &["services", name, "image"], image)
}

/// Volumes and networks that the file itself lists at the top level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub section: &'static str,
    pub name: String,
    /// Made outside of this file; Compose will not create it.
    pub external: bool,
}

pub fn declared(value: &Value) -> Vec<Declared> {
    ["volumes", "networks"]
        .into_iter()
        .flat_map(|section| {
            keys(value, &[section])
                .into_iter()
                .map(move |name| Declared {
                    external: get(value, &[section, &name, "external"]).is_some_and(|e| *e == true),
                    section,
                    name,
                })
        })
        .collect()
}

pub fn set_external(text: &str, section: &str, name: &str, on: bool) -> Result<String, String> {
    let path = [section, name, "external"];
    if on {
        set_value(text, &path, "true", Value::Bool(true))
    } else {
        remove(text, &path)
    }
}

/// Compose refuses a volume or a network that is used but not listed at the top level.
/// Adds the missing ones. `mine` remembers them, and the ones no longer used are removed;
/// what the user has written is never removed.
pub fn declare_used(
    text: &str,
    mine: &mut BTreeSet<(&'static str, String)>,
) -> Result<String, String> {
    let value = parse(text)?;
    let mut used = BTreeSet::new();
    for service in services(&value) {
        for entry in entries(&value, &service, List::Volumes).unwrap_or_default() {
            if let Some(name) = volume_name(&entry.text).filter(|_| !entry.complex) {
                used.insert(("volumes", name.to_owned()));
            }
        }
        for entry in entries(&value, &service, List::Networks).unwrap_or_default() {
            if entry.text != "default" {
                used.insert(("networks", entry.text));
            }
        }
    }
    let mut text = text.to_owned();
    for (section, name) in &used {
        if !keys(&value, &[section]).contains(name) {
            let path = [*section, name.as_str()];
            text = set_value(&text, &path, "", Value::Null)?;
            mine.insert((section, name.clone()));
        }
    }
    let unused: Vec<_> = mine.difference(&used).cloned().collect();
    for (section, name) in unused {
        if get(&value, &[section, &name]).is_some_and(Value::is_null) {
            text = remove(&text, &[section, &name])?;
            if keys(&parse(&text)?, &[section]).is_empty() {
                text = remove(&text, &[section])?;
            }
        }
        mine.remove(&(section, name));
    }
    Ok(text)
}

/// The name in "data:/data". A path on this machine is not a name.
fn volume_name(text: &str) -> Option<&str> {
    let (source, _) = text.split_once(':')?;
    (!source.is_empty() && !source.starts_with(['.', '/', '~', '$'])).then_some(source)
}

/// Checks that the new text means exactly the old one with one change.
fn finish(
    doc: &Doc,
    mut value: Value,
    path: &[&str],
    new: Option<Value>,
) -> Result<String, String> {
    put(&mut value, path, new);
    let text = doc.text();
    let result = parse(&text).map_err(|_| REFUSED)?;
    if normal(result) == normal(value) {
        Ok(text)
    } else {
        Err(REFUSED.to_owned())
    }
}

fn put(value: &mut Value, path: &[&str], new: Option<Value>) {
    if !value.is_mapping() {
        *value = Value::Mapping(Mapping::new());
    }
    let map = value.as_mapping_mut().expect("just made");
    match (path, new) {
        ([key], Some(new)) => {
            map.insert((*key).into(), new);
        }
        ([key], None) => {
            map.remove(*key);
        }
        ([key, rest @ ..], new) => {
            let child = map.entry((*key).into()).or_insert(Value::Null);
            put(child, rest, new);
        }
        ([], _) => {}
    }
}

/// "key:" and "key: {}" mean the same to Compose.
fn normal(value: Value) -> Value {
    match value {
        Value::Mapping(map) if map.is_empty() => Value::Null,
        Value::Mapping(map) => {
            Value::Mapping(map.into_iter().map(|(k, v)| (k, normal(v))).collect())
        }
        other => other,
    }
}
