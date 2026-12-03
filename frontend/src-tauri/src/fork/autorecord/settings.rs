//! FORK: auto-record settings (Settings -> Auto-record), stored with the Tauri store.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "autorecord_settings.json";
const STORE_KEY: &str = "settings";

pub const MAX_START_COUNTDOWN: u32 = 20;
pub const MIN_STOP_GRACE: u32 = 0;
pub const MAX_STOP_GRACE: u32 = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoRecordSettings {
    /// Master switch. Off by default.
    pub enabled: bool,
    /// Bundle IDs of apps whose microphone use is not a call (dictation
    /// tools...). An entry also covers the app's helper processes.
    pub ignored_apps: Vec<String>,
    /// Seconds between detecting a call and starting to record (0-20).
    pub start_countdown_secs: u32,
    /// Seconds the call app must have stopped using the microphone before
    /// the recording is stopped (0-20).
    pub stop_grace_secs: u32,
    pub show_window_on_start: bool,
    /// Remind me to tell participants when an auto-recording starts.
    pub compliance_reminder: bool,
    /// Also stop recordings started by hand when a call during them ends.
    pub stop_manual_after_call: bool,
}

impl Default for AutoRecordSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            ignored_apps: super::rules::default_ignored_apps(),
            start_countdown_secs: 5,
            stop_grace_secs: 20,
            show_window_on_start: false,
            compliance_reminder: false,
            stop_manual_after_call: false,
        }
    }
}

impl AutoRecordSettings {
    /// Brings out-of-range numbers back into range.
    pub fn clamped(mut self) -> Self {
        self.start_countdown_secs = self.start_countdown_secs.min(MAX_START_COUNTDOWN);
        self.stop_grace_secs = self.stop_grace_secs.clamp(MIN_STOP_GRACE, MAX_STOP_GRACE);
        self.ignored_apps = self
            .ignored_apps
            .iter()
            .map(|entry| entry.trim().to_string())
            .filter(|entry| !entry.is_empty())
            .collect();
        self.ignored_apps.dedup();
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
        assert!(s.ignored_apps.iter().any(|a| a == "com.apple.CoreSpeech"));
        assert!(s.ignored_apps.iter().any(|a| a == "com.pais.handy"));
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
        assert_eq!((s.start_countdown_secs, s.stop_grace_secs), (20, 1));
        assert!(
            !s.ignored_apps.is_empty(),
            "a missing ignore list falls back to the defaults"
        );
        let cleaned = AutoRecordSettings {
            ignored_apps: vec![" a.b ".into(), "".into(), "a.b".into()],
            ..Default::default()
        }
        .clamped();
        assert_eq!(cleaned.ignored_apps, vec!["a.b"]);
        assert_eq!(
            AutoRecordSettings {
                stop_grace_secs: 500,
                ..Default::default()
            }
            .clamped()
            .stop_grace_secs,
            20
        );
    }
}
