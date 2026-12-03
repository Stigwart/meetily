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
    /// Master switch for automatic exports.
    pub enabled: bool,
    /// Export folder (root). `meetings.jsonl` always lives here.
    pub root: String,
    /// Use different folders for summaries, transcripts and audio.
    pub separate_folders: bool,
    /// Only used when `separate_folders` is on. Empty means "use the root".
    pub summaries_folder: String,
    pub transcripts_folder: String,
    pub audio_folder: String,
    /// Only used when `separate_folders` is off.
    pub structure: FolderStructure,
    pub export_summary: bool,
    pub export_transcript: bool,
    pub export_metadata: bool,
    pub export_audio: bool,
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
            separate_folders: false,
            summaries_folder: String::new(),
            transcripts_folder: String::new(),
            audio_folder: String::new(),
            structure: FolderStructure::Flat,
            export_summary: true,
            export_transcript: true,
            export_metadata: true,
            export_audio: false,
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

    /// Folder for one file type in "separate folders" mode.
    pub fn folder_or_root(&self, folder: &str) -> PathBuf {
        if folder.trim().is_empty() {
            self.root_path()
        } else {
            expand(folder)
        }
    }

    /// Returns a description of the first problem, if any.
    pub fn validate(&self) -> Result<(), String> {
        let mut folders = vec![("Export folder", self.root.as_str())];
        if self.separate_folders {
            folders.push(("Summaries folder", self.summaries_folder.as_str()));
            folders.push(("Transcripts folder", self.transcripts_folder.as_str()));
            folders.push(("Audio folder", self.audio_folder.as_str()));
        }
        for (label, value) in folders {
            let optional = label != "Export folder";
            if value.trim().is_empty() {
                if optional {
                    continue;
                }
                return Err(format!("{} is not set", label));
            }
            if !expand(value).is_absolute() {
                return Err(format!(
                    "{} must be a full path (it is \"{}\")",
                    label, value
                ));
            }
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
        assert!(!s.export_audio, "audio copy is off by default");
        assert!(s.re_export_on_edit);
        assert!(!s.run_after_enabled && !s.separate_folders);
        assert_eq!(s.structure, FolderStructure::Flat);
        assert!(s.root.ends_with("Documents/Meetings"), "{}", s.root);
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn missing_fields_in_a_saved_file_fall_back_to_defaults() {
        let s: ExportSettings =
            serde_json::from_str(r#"{"root":"/Volumes/Big/Meetings","structure":"year_month"}"#)
                .unwrap();
        assert_eq!(s.root, "/Volumes/Big/Meetings");
        assert_eq!(s.structure, FolderStructure::YearMonth);
        assert!(s.enabled && s.export_metadata && !s.export_audio);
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
            .contains("Export folder is not set"));
        s.root = "relative/folder".into();
        assert!(s.validate().unwrap_err().contains("full path"));
        s.root = "~/Meetings".into();
        assert_eq!(s.validate(), Ok(()));
        s.separate_folders = true;
        s.audio_folder = "nope".into();
        assert!(s.validate().unwrap_err().contains("Audio folder"));
        s.audio_folder.clear();
        s.run_after_enabled = true;
        assert!(s.validate().unwrap_err().contains("Run after export"));
    }

    #[test]
    fn tilde_expands_to_home_and_empty_type_folder_means_root() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand("~/Meetings"), home.join("Meetings"));
        assert_eq!(expand(" /a/b "), PathBuf::from("/a/b"));
        let s = ExportSettings {
            root: "/r".into(),
            ..Default::default()
        };
        assert_eq!(s.folder_or_root(""), PathBuf::from("/r"));
        assert_eq!(s.folder_or_root("/x"), PathBuf::from("/x"));
    }
}
