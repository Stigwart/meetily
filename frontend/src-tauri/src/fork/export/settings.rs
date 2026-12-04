//! FORK: export settings, persisted in `export_settings.json` in the app data folder.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "export_settings.json";
const STORE_KEY: &str = "settings";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FolderStructure {
    #[default]
    Flat,
    Year,
    YearMonth,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    /// Master switch. Off: meetings stay in Notewright's own data folder.
    pub enabled: bool,
    /// Meetings folder (root). Every meeting gets one folder in here;
    /// `meetings.jsonl` always lives here.
    pub root: String,
    /// Optional year / year-month folders above the meeting folders.
    pub structure: FolderStructure,
    pub export_summary: bool,
    pub export_transcript: bool,
    pub export_metadata: bool,
    /// Update exported files when the title or summary changes.
    pub re_export_on_edit: bool,
    pub run_after_enabled: bool,
    pub run_after_command: String,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            root: default_root().to_string_lossy().to_string(),
            structure: FolderStructure::Flat,
            export_summary: true,
            export_transcript: true,
            export_metadata: true,
            re_export_on_edit: true,
            run_after_enabled: false,
            run_after_command: String::new(),
        }
    }
}

pub fn default_root() -> PathBuf {
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Meetings")
}

/// Expands a leading `~/` and trims whitespace.
pub fn expand(path: &str) -> PathBuf {
    let path = path.trim();
    if path == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from(path));
    }
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(path)
}

impl ExportSettings {
    pub fn root_path(&self) -> PathBuf {
        expand(&self.root)
    }

    /// Returns a description of the first problem, if any.
    pub fn validate(&self) -> Result<(), String> {
        if self.root.trim().is_empty() {
            return Err("Meetings folder is not set".to_string());
        }
        if !expand(&self.root).is_absolute() {
            return Err(format!(
                "Meetings folder must be a full path (it is \"{}\")",
                self.root
            ));
        }
        if self.run_after_enabled && self.run_after_command.trim().is_empty() {
            return Err("\"Run after export\" is on but no command is set".to_string());
        }
        Ok(())
    }
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> ExportSettings {
    let store = match app.store(STORE_FILE) {
        Ok(store) => store,
        Err(e) => {
            log::warn!("Could not open export settings, using defaults: {}", e);
            return ExportSettings::default();
        }
    };
    match store.get(STORE_KEY) {
        Some(value) => serde_json::from_value(value).unwrap_or_else(|e| {
            log::warn!("Export settings are unreadable, using defaults: {}", e);
            ExportSettings::default()
        }),
        None => ExportSettings::default(),
    }
}

pub fn save<R: Runtime>(app: &AppHandle<R>, settings: &ExportSettings) -> Result<(), String> {
    settings.validate()?;
    let store = app
        .store(STORE_FILE)
        .map_err(|e| format!("Could not open export settings: {}", e))?;
    let value = serde_json::to_value(settings).map_err(|e| e.to_string())?;
    let previous = store.get(STORE_KEY);
    store.set(STORE_KEY, value);
    if let Err(e) = store.save() {
        match previous {
            Some(previous) => store.set(STORE_KEY, previous),
            None => {
                store.delete(STORE_KEY);
            }
        }
        return Err(format!("Could not save export settings: {}", e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_spec() {
        let s = ExportSettings::default();
        assert!(s.enabled && s.export_summary && s.export_transcript && s.export_metadata);
        assert!(s.re_export_on_edit);
        assert!(!s.run_after_enabled);
        assert_eq!(s.structure, FolderStructure::Flat);
        assert!(s.root.ends_with("Documents/Meetings"), "{}", s.root);
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn missing_fields_in_a_saved_file_fall_back_to_defaults() {
        let s: ExportSettings =
            serde_json::from_str(r#"{"root":"/Volumes/Big/Meetings","structure":"year_month","separate_folders":true,"export_audio":true}"#)
                .unwrap();
        assert_eq!(s.root, "/Volumes/Big/Meetings");
        assert_eq!(s.structure, FolderStructure::YearMonth);
        assert!(
            s.enabled && s.export_metadata,
            "old removed fields are ignored"
        );
    }

    #[test]
    fn validation_catches_bad_folders_and_empty_command() {
        let mut s = ExportSettings {
            root: "  ".into(),
            ..Default::default()
        };
        assert!(s
            .validate()
            .unwrap_err()
            .contains("Meetings folder is not set"));
        s.root = "relative/folder".into();
        assert!(s.validate().unwrap_err().contains("full path"));
        s.root = "~/Meetings".into();
        assert_eq!(s.validate(), Ok(()));
        s.run_after_enabled = true;
        assert!(s.validate().unwrap_err().contains("Run after export"));
    }

    #[test]
    fn tilde_expands_to_home() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand("~/Meetings"), home.join("Meetings"));
        assert_eq!(expand(" /a/b "), PathBuf::from("/a/b"));
    }
}
