//! FORK: Tauri commands for Settings -> Storage & Export.

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use super::service::{self, BackfillReport};
use super::settings::{self, ExportSettings};
use super::store::{self, Counts, STATUS_FAILED, STATUS_QUEUED, STATUS_SCHEDULED};
use super::writer;
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct ExportSettingsView {
    pub settings: ExportSettings,
    /// Shown as the placeholder / "use default" value.
    pub default_root: String,
}

#[tauri::command]
pub fn fork_export_get_settings<R: Runtime>(app: AppHandle<R>) -> ExportSettingsView {
    ExportSettingsView {
        settings: settings::load(&app),
        default_root: settings::default_root().to_string_lossy().to_string(),
    }
}

/// Saves the settings. If export is on, anything waiting is exported straight away.
#[tauri::command]
pub async fn fork_export_set_settings<R: Runtime>(
    app: AppHandle<R>,
    settings: ExportSettings,
) -> Result<(), String> {
    settings::save(&app, &settings)?;
    if settings.enabled {
        tauri::async_runtime::spawn(async move {
            service::flush(
                &app,
                &[STATUS_SCHEDULED, STATUS_QUEUED, STATUS_FAILED],
                true,
            )
            .await;
        });
    }
    Ok(())
}

/// Native folder picker. Returns `None` if cancelled.
#[tauri::command]
pub async fn fork_export_pick_folder<R: Runtime>(
    app: AppHandle<R>,
    title: Option<String>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(title.unwrap_or_else(|| "Choose a folder".to_string()))
        .set_can_create_directories(true)
        .pick_folder(move |folder| {
            let _ = tx.send(folder);
        });
    match rx
        .await
        .map_err(|e| format!("Folder picker closed unexpectedly: {}", e))?
    {
        Some(folder) => folder
            .into_path()
            .map(|p| Some(p.to_string_lossy().to_string()))
            .map_err(|e| format!("Unsupported folder: {}", e)),
        None => Ok(None),
    }
}

/// Opens the export folder in Finder, creating it first if only the last part is missing.
#[tauri::command]
pub async fn fork_export_open_folder<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let settings = settings::load(&app);
    tokio::task::spawn_blocking(move || {
        writer::check_destinations(&settings).map_err(|e| e.to_string())?;
        open::that(settings.root_path()).map_err(|e| format!("Could not open the folder: {}", e))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Debug, Serialize)]
pub struct ExportStatus {
    pub counts: Counts,
    /// `None` when every destination folder is usable.
    pub destination_problem: Option<String>,
}

#[tauri::command]
pub async fn fork_export_status<R: Runtime>(app: AppHandle<R>) -> Result<ExportStatus, String> {
    let settings = settings::load(&app);
    let pool = app
        .try_state::<AppState>()
        .map(|state| state.db_manager.pool().clone())
        .ok_or("The database is not ready yet.")?;
    let counts = store::counts(&pool).await.map_err(|e| e.to_string())?;
    let destination_problem = tokio::task::spawn_blocking(move || {
        // Report only; never create folders just because Settings was opened.
        let root = settings.root_path();
        if root.is_dir() || root.parent().map(|p| p.is_dir()).unwrap_or(false) {
            None
        } else {
            Some(format!(
                "The export folder is not available: {}",
                root.display()
            ))
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(ExportStatus {
        counts,
        destination_problem,
    })
}

/// "Export all past meetings". Progress arrives as `fork-export-backfill` events.
#[tauri::command]
pub async fn fork_export_backfill<R: Runtime>(
    app: AppHandle<R>,
    include_exported: bool,
) -> Result<BackfillReport, String> {
    service::backfill(&app, include_exported).await
}
