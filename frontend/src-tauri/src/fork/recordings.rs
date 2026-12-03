//! FORK: makes the "recordings folder" setting actually take effect.
//!
//! Upstream stores `save_folder` in the recording preferences but the recorder
//! and the audio importer always wrote to the built-in default. The chosen
//! folder is cached here (the recorder has no app handle to read settings
//! with) and both call sites ask [`base_folder`] instead.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

static CHOSEN: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Remembers the folder chosen in Settings. Call at startup and on every save.
pub fn set_base_folder(folder: &Path) {
    let folder = if folder.as_os_str().is_empty() {
        None
    } else {
        Some(folder.to_path_buf())
    };
    if let Ok(mut chosen) = CHOSEN.write() {
        *chosen = folder;
    }
}

/// Where new recordings and imported audio are stored: the chosen folder, or
/// the built-in default if none has been chosen.
pub fn base_folder() -> PathBuf {
    resolve(CHOSEN.read().ok().and_then(|c| c.clone()))
}

fn resolve(chosen: Option<PathBuf>) -> PathBuf {
    chosen.unwrap_or_else(crate::audio::recording_preferences::get_default_recordings_folder)
}

/// Loads the saved preference into the cache at startup.
pub async fn init<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    match crate::audio::recording_preferences::load_recording_preferences(app).await {
        Ok(prefs) => {
            log::info!("Recordings folder: {}", prefs.save_folder.display());
            set_base_folder(&prefs.save_folder);
        }
        Err(e) => log::warn!("Could not load recordings folder, using the default: {}", e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_folder_wins_and_default_is_the_fallback() {
        let default = crate::audio::recording_preferences::get_default_recordings_folder();
        assert_eq!(resolve(None), default);
        assert_eq!(
            resolve(Some(PathBuf::from("/Volumes/Big/Calls"))),
            PathBuf::from("/Volumes/Big/Calls")
        );
    }

    #[test]
    fn set_and_clear_round_trip() {
        set_base_folder(Path::new("/tmp/meetnote-test-recordings"));
        assert_eq!(
            base_folder(),
            PathBuf::from("/tmp/meetnote-test-recordings")
        );
        set_base_folder(Path::new(""));
        assert_eq!(
            base_folder(),
            crate::audio::recording_preferences::get_default_recordings_folder()
        );
    }
}
