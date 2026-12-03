//! FORK: where a recording is written while it is being made.
//!
//! Recordings and imported audio are written to a working folder inside
//! Meetnote's own data folder, so recording never depends on an external or
//! cloud drive. When a meeting is finished the export service moves its files
//! into the meeting's folder (see `fork::export::writer`).

use std::path::{Path, PathBuf};
use std::sync::RwLock;

static WORKING: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Sub-folder of the app data folder that holds recordings in progress and
/// finished ones waiting for the meetings folder to become available.
pub const WORKING_DIR_NAME: &str = "recordings";

fn set_working_folder(folder: &Path) {
    if let Ok(mut working) = WORKING.write() {
        *working = Some(folder.to_path_buf());
    }
}

/// The working folder, once [`init`] has run.
pub fn working_folder() -> Option<PathBuf> {
    WORKING.read().ok().and_then(|w| w.clone())
}

/// Where new recordings and imported audio are written. Falls back to
/// upstream's default folder if the app data folder could not be found.
pub fn base_folder() -> PathBuf {
    working_folder()
        .unwrap_or_else(crate::audio::recording_preferences::get_default_recordings_folder)
}

/// Works out the working folder at startup (the recorder has no app handle).
pub fn init<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    match app.path().app_data_dir() {
        Ok(dir) => {
            let folder = dir.join(WORKING_DIR_NAME);
            if let Err(e) = std::fs::create_dir_all(&folder) {
                log::warn!("Could not create the working folder: {}", e);
            }
            log::info!("Working folder for recordings: {}", folder.display());
            set_working_folder(&folder);
        }
        Err(e) => log::warn!(
            "No app data folder, using the default recordings folder: {}",
            e
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_working_folder_is_used_once_known() {
        set_working_folder(Path::new("/tmp/meetnote-test-working"));
        assert_eq!(base_folder(), PathBuf::from("/tmp/meetnote-test-working"));
        assert_eq!(
            working_folder(),
            Some(PathBuf::from("/tmp/meetnote-test-working"))
        );
    }
}
