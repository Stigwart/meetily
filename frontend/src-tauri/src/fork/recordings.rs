//! FORK: where a recording is written while it is being made.
//!
//! Recordings and imported audio are written to a working folder inside
//! Notewright's own data folder, so recording never depends on an external or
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
        set_working_folder(Path::new("/tmp/notewright-test-working"));
        assert_eq!(base_folder(), PathBuf::from("/tmp/notewright-test-working"));
        assert_eq!(
            working_folder(),
            Some(PathBuf::from("/tmp/notewright-test-working"))
        );
    }
}

/// Where a meeting's recording files are now. A window opened just after a
/// recording still knows the working folder; by then the meeting has been
/// moved to its own folder, and the database has the new place.
pub async fn current_folder<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    meeting_id: &str,
    passed: String,
) -> String {
    use tauri::Manager;
    let Some(state) = app.try_state::<crate::state::AppState>() else {
        return passed;
    };
    stored_folder(state.db_manager.pool(), meeting_id)
        .await
        .unwrap_or(passed)
}

async fn stored_folder(pool: &sqlx::SqlitePool, meeting_id: &str) -> Option<String> {
    let (folder,): (Option<String>,) =
        sqlx::query_as("SELECT folder_path FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
            .ok()??;
    folder.filter(|f| !f.trim().is_empty() && std::path::Path::new(f).is_dir())
}

#[cfg(test)]
mod folder_tests {
    use super::stored_folder;
    use crate::fork::export::store::test_support::*;

    #[tokio::test]
    async fn the_database_knows_where_a_moved_meeting_is() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().to_string_lossy().to_string();
        let pool = pool().await;
        insert_meeting(
            &pool,
            "moved",
            "A",
            "2026-12-03T14:35:00+00:00",
            Some(&here),
        )
        .await;
        insert_meeting(
            &pool,
            "gone",
            "B",
            "2026-12-03T14:35:00+00:00",
            Some("/no/such/folder"),
        )
        .await;
        insert_meeting(&pool, "none", "C", "2026-12-03T14:35:00+00:00", None).await;
        assert_eq!(stored_folder(&pool, "moved").await, Some(here));
        assert_eq!(
            stored_folder(&pool, "gone").await,
            None,
            "fall back to what the window said"
        );
        assert_eq!(stored_folder(&pool, "none").await, None);
        assert_eq!(stored_folder(&pool, "missing").await, None);
    }
}
