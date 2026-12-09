//! User preferences (PRD FR-07).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupBehavior {
    #[default]
    RestoreSession,
    Homepage,
    Blank,
}

/// Every field has a serde default so preferences saved by older versions,
/// with missing fields, still load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub homepage: String,
    /// Search URL; the query is appended as the `q` parameter.
    pub search_url: String,
    pub theme: Theme,
    pub startup: StartupBehavior,
    /// Master switch for discarding background tabs.
    pub memory_saver: bool,
    /// Discard a background tab after this many minutes of inactivity.
    pub discard_after_minutes: u32,
    /// Hosts that are never discarded.
    pub never_discard: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            homepage: "https://servo.org/".into(),
            search_url: "https://www.google.com/search".into(),
            theme: Theme::System,
            startup: StartupBehavior::RestoreSession,
            memory_saver: true,
            discard_after_minutes: 30,
            never_discard: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_fills_defaults() {
        let p: Preferences = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(p.theme, Theme::Dark);
        assert_eq!(p.discard_after_minutes, 30);
    }
}
