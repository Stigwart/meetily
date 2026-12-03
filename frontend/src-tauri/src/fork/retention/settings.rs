//! FORK: audio clean-up settings (Settings -> Storage & Export), stored with
//! the Tauri store.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "retention_settings.json";
const STORE_KEY: &str = "settings";

/// Decision P5-1: audio is removed 30 days after the meeting.
pub const DEFAULT_DAYS: u32 = 30;
pub const MAX_DAYS: u32 = 3650;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct LastRun {
    /// When the clean-up last ran (UTC, RFC 3339).
    pub at: String,
    pub removed: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetentionSettings {
    /// Remove a meeting's audio this many days after it started. `None` = never.
    pub days: Option<u32>,
    /// Nothing is removed until the user has seen how much space will be
    /// freed and started the clean-up once.
    pub started: bool,
    pub last_run: Option<LastRun>,
}

impl Default for RetentionSettings {
    fn default() -> Self {
        Self {
            days: Some(DEFAULT_DAYS),
            started: false,
            last_run: None,
        }
    }
}

impl RetentionSettings {
    pub fn cleaned(mut self) -> Self {
        self.days = self.days.filter(|d| *d > 0).map(|d| d.min(MAX_DAYS));
        self
    }

    /// The number of days to apply now, if the clean-up may run at all.
    pub fn active_days(&self) -> Option<u32> {
        if self.started {
            self.days
        } else {
            None
        }
    }
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> RetentionSettings {
    let Ok(store) = app.store(STORE_FILE) else {
        return RetentionSettings::default();
    };
    store
        .get(STORE_KEY)
        .and_then(|value| serde_json::from_value::<RetentionSettings>(value).ok())
        .unwrap_or_default()
        .cleaned()
}

pub fn save<R: Runtime>(app: &AppHandle<R>, settings: &RetentionSettings) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| format!("Could not open the clean-up settings: {}", e))?;
    let value = serde_json::to_value(settings.clone().cleaned()).map_err(|e| e.to_string())?;
    store.set(STORE_KEY, value);
    store
        .save()
        .map_err(|e| format!("Could not save the clean-up settings: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_thirty_days_but_nothing_runs_until_started() {
        let settings = RetentionSettings::default();
        assert_eq!(settings.days, Some(30));
        assert_eq!(settings.active_days(), None);
        let started = RetentionSettings {
            started: true,
            ..settings
        };
        assert_eq!(started.active_days(), Some(30));
    }

    #[test]
    fn never_and_silly_values_are_handled() {
        let never = RetentionSettings {
            days: None,
            started: true,
            last_run: None,
        };
        assert_eq!(never.active_days(), None);
        let zero = RetentionSettings {
            days: Some(0),
            ..never.clone()
        };
        assert_eq!(zero.cleaned().days, None);
        let huge = RetentionSettings {
            days: Some(999_999),
            ..never
        };
        assert_eq!(huge.cleaned().days, Some(MAX_DAYS));
    }
}
