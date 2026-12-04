//! FORK: "Me vs Them" settings (Settings -> Recordings), stored with the Tauri store.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "speaker_settings.json";
const STORE_KEY: &str = "settings";
pub const DEFAULT_NAME: &str = "Me";
const MAX_NAME_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeakerSettings {
    /// Off = the old behaviour: one mixed stream, no labels.
    pub enabled: bool,
    /// Shown instead of "Me" (for example "Stuart").
    pub my_name: String,
}

impl Default for SpeakerSettings {
    fn default() -> Self {
        Self {
            enabled: true, // decision P6-2
            my_name: DEFAULT_NAME.to_string(),
        }
    }
}

impl SpeakerSettings {
    pub fn cleaned(mut self) -> Self {
        let name: String = self
            .my_name
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(MAX_NAME_CHARS)
            .collect();
        self.my_name = if name.is_empty() {
            DEFAULT_NAME.to_string()
        } else {
            name
        };
        self
    }
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> SpeakerSettings {
    let Ok(store) = app.store(STORE_FILE) else {
        return SpeakerSettings::default();
    };
    store
        .get(STORE_KEY)
        .and_then(|value| serde_json::from_value::<SpeakerSettings>(value).ok())
        .unwrap_or_default()
        .cleaned()
}

pub fn save<R: Runtime>(app: &AppHandle<R>, settings: &SpeakerSettings) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| format!("Could not open the speaker settings: {}", e))?;
    let value = serde_json::to_value(settings.clone().cleaned()).map_err(|e| e.to_string())?;
    store.set(STORE_KEY, value);
    store
        .save()
        .map_err(|e| format!("Could not save the speaker settings: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_on_by_default_and_the_name_is_tidied() {
        let settings = SpeakerSettings::default();
        assert!(settings.enabled);
        assert_eq!(settings.my_name, "Me");
        let named = SpeakerSettings {
            enabled: true,
            my_name: "  Stuart \n Davis ".into(),
        };
        assert_eq!(named.cleaned().my_name, "Stuart Davis");
        let blank = SpeakerSettings {
            enabled: false,
            my_name: "   ".into(),
        };
        assert_eq!(blank.cleaned().my_name, "Me");
    }
}
