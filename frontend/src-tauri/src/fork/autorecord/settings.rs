//! FORK: auto-record settings (Settings -> Auto-record), stored with the Tauri store.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "autorecord_settings.json";
const STORE_KEY: &str = "settings";

pub const MAX_START_COUNTDOWN: u32 = 10;
pub const MIN_STOP_GRACE: u32 = 10;
pub const MAX_STOP_GRACE: u32 = 120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoRecordSettings {
    /// Master switch. Off by default.
    pub enabled: bool,
    pub zoom: bool,
    pub google_meet: bool,
    pub slack: bool,
    /// Seconds between detecting a call and starting to record (0-10).
    pub start_countdown_secs: u32,
    /// Seconds the call app must have stopped using the microphone before
    /// the recording is stopped (10-120).
    pub stop_grace_secs: u32,
    pub show_window_on_start: bool,
    /// Remind me to tell participants when an auto-recording starts.
    pub compliance_reminder: bool,
}

impl Default for AutoRecordSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            zoom: true,
            google_meet: true,
            slack: true,
            start_countdown_secs: 5,
            stop_grace_secs: 20,
            show_window_on_start: false,
            compliance_reminder: false,
        }
    }
}

impl AutoRecordSettings {
    /// Brings out-of-range numbers back into range.
    pub fn clamped(mut self) -> Self {
        self.start_countdown_secs = self.start_countdown_secs.min(MAX_START_COUNTDOWN);
        self.stop_grace_secs = self.stop_grace_secs.clamp(MIN_STOP_GRACE, MAX_STOP_GRACE);
        self
    }
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> AutoRecordSettings {
    let Ok(store) = app.store(STORE_FILE) else {
        return AutoRecordSettings::default();
    };
    store
        .get(STORE_KEY)
        .and_then(|value| serde_json::from_value::<AutoRecordSettings>(value).ok())
        .unwrap_or_default()
        .clamped()
}

pub fn save<R: Runtime>(app: &AppHandle<R>, settings: &AutoRecordSettings) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| format!("Could not open auto-record settings: {}", e))?;
    let value = serde_json::to_value(settings.clone().clamped()).map_err(|e| e.to_string())?;
    store.set(STORE_KEY, value);
    store
        .save()
        .map_err(|e| format!("Could not save auto-record settings: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_spec() {
        let s = AutoRecordSettings::default();
        assert!(!s.enabled, "master switch is off by default");
        assert!(s.zoom && s.google_meet && s.slack);
        assert_eq!((s.start_countdown_secs, s.stop_grace_secs), (5, 20));
        assert!(!s.show_window_on_start && !s.compliance_reminder);
    }

    #[test]
    fn numbers_are_kept_in_range_and_unknown_fields_are_tolerated() {
        let s: AutoRecordSettings = serde_json::from_str(
            r#"{"enabled":true,"start_countdown_secs":99,"stop_grace_secs":1,"future":1}"#,
        )
        .unwrap();
        let s = s.clamped();
        assert!(s.enabled);
        assert_eq!((s.start_countdown_secs, s.stop_grace_secs), (10, 10));
        assert_eq!(
            AutoRecordSettings {
                stop_grace_secs: 500,
                ..Default::default()
            }
            .clamped()
            .stop_grace_secs,
            120
        );
    }
}
