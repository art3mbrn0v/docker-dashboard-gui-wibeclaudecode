//! What the user can change, and the page for it. Passwords are never here.

mod page;
pub mod protection;
mod registry_dialog;
pub mod store;

use std::cell::Ref;
use std::path::Path;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

pub use page::SettingsPage;
use store::Store;

use crate::docker::command;
use crate::docker::registry::SavedRegistry;

const FILE: &str = "settings.json";

/// Colours of the window. A name from a newer version counts as "system".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
    #[serde(other)]
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Values {
    pub theme: Theme,
    pub notifications: bool,
    /// Seconds to wait for lists.
    pub quick_limit: u32,
    /// Seconds to wait for measuring the disk and for stopping a container.
    pub slow_limit: u32,
    pub registries: Vec<SavedRegistry>,
    /// Empty if there is none.
    pub shared_folder: String,
    /// Gigabytes that the user wants to spend on it.
    pub shared_limit: u32,
}

impl Default for Values {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            notifications: true,
            quick_limit: 15,
            slow_limit: 120,
            registries: Vec::new(),
            shared_folder: String::new(),
            shared_limit: 10,
        }
    }
}

pub struct Settings {
    store: Store<Values>,
}

impl Settings {
    pub fn load(config_dir: &Path) -> Rc<Self> {
        let settings = Self {
            store: Store::load(config_dir, FILE),
        };
        settings.apply();
        Rc::new(settings)
    }

    pub fn get(&self) -> Ref<'_, Values> {
        self.store.get()
    }

    /// Why the file could not be read. The defaults are used then.
    pub fn problem(&self) -> Option<&str> {
        self.store.problem.as_deref()
    }

    pub fn update(&self, change: impl FnOnce(&mut Values)) -> Result<(), String> {
        self.store.update(change)?;
        self.apply();
        Ok(())
    }

    fn apply(&self) {
        let values = self.store.get();
        command::set_limits(values.quick_limit, values.slow_limit);
        adw::StyleManager::default().set_color_scheme(match values.theme {
            Theme::System => adw::ColorScheme::Default,
            Theme::Light => adw::ColorScheme::ForceLight,
            Theme::Dark => adw::ColorScheme::ForceDark,
        });
    }
}

/// For the part of the program that runs without a window.
pub fn notifications_wanted(config_dir: &Path) -> bool {
    Store::<Values>::load(config_dir, FILE).get().notifications
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_get_their_defaults() {
        let values: Values = serde_json::from_str(r#"{"notifications":false}"#).unwrap();
        assert!(!values.notifications);
        assert_eq!((values.quick_limit, values.slow_limit), (15, 120));
        assert!(values.registries.is_empty());
        assert_eq!(values.theme, Theme::System);
        let theme = |name| serde_json::from_str::<Theme>(name).unwrap();
        assert_eq!(theme(r#""dark""#), Theme::Dark);
        assert_eq!(theme(r#""sepia""#), Theme::System);
    }
}
