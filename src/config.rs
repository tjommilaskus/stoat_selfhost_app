//! Instance URLs (editable, never hardcoded at call sites) plus session-token storage
//! in the OS secret store.

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const KEYRING_SERVICE: &str = "stoatapp";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub api_url: String,
    pub ws_url: String,
    pub autumn_url: String,
    pub january_url: String,
    pub gifbox_url: String,
}

impl Default for Settings {
    /// Confirmed against `GET https://chat.vjd.no/api/` on 2026-08-03, which advertises
    /// these same URLs in its own response. Overridable from the settings screen.
    fn default() -> Self {
        Self {
            api_url: "https://chat.vjd.no/api".into(),
            ws_url: "wss://chat.vjd.no/ws".into(),
            autumn_url: "https://chat.vjd.no/autumn".into(),
            january_url: "https://chat.vjd.no/january".into(),
            gifbox_url: "https://chat.vjd.no/gifbox".into(),
        }
    }
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        Some(
            ProjectDirs::from("", "", "stoatapp")?
                .config_dir()
                .join("config.toml"),
        )
    }

    /// Missing or unreadable config falls back to defaults rather than failing to start —
    /// a broken file should not lock you out of the settings screen that fixes it.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
                eprintln!("config: {} is malformed ({e}), using defaults", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path()
            .ok_or_else(|| std::io::Error::other("no config directory for this platform"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, toml::to_string_pretty(self).expect("Settings is serializable"))
    }

    /// Keyed by API URL so pointing the client at a different instance does not hand it
    /// the previous instance's token.
    fn entry(&self) -> Result<keyring::Entry, keyring::Error> {
        keyring::Entry::new(KEYRING_SERVICE, &self.api_url)
    }

    pub fn token(&self) -> Option<String> {
        // Debug builds only: a token from the environment skips the keychain, whose
        // prompt reappears on every rebuild because each build is signed afresh.
        #[cfg(debug_assertions)]
        if let Ok(token) = std::env::var("STOATAPP_DEV_TOKEN") {
            return Some(token);
        }
        self.entry().ok()?.get_password().ok()
    }

    pub fn set_token(&self, token: &str) -> Result<(), keyring::Error> {
        self.entry()?.set_password(token)
    }

    pub fn clear_token(&self) {
        // Absent credential is the desired end state either way.
        if let Ok(entry) = self.entry() {
            let _ = entry.delete_credential();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_fills_missing_keys_from_defaults() {
        let custom = Settings {
            api_url: "https://example.test/api".into(),
            ..Settings::default()
        };
        let text = toml::to_string_pretty(&custom).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), custom);

        // A config written by an older build that lacked a field must still load.
        let partial: Settings = toml::from_str(r#"api_url = "https://example.test/api""#).unwrap();
        assert_eq!(partial.api_url, "https://example.test/api");
        assert_eq!(partial.ws_url, Settings::default().ws_url);
    }
}
