//! FORK: Tauri commands for the audio clean-up.

use chrono::Utc;
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use super::service::{self, Preview, Removed};
use super::settings::{self, LastRun, RetentionSettings};
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct RetentionView {
    pub settings: RetentionSettings,
    /// What would be removed right now with the chosen number of days.
    pub preview: Preview,
}

async fn view<R: Runtime>(app: &AppHandle<R>) -> Result<RetentionView, String> {
    let settings = settings::load(app);
    let preview = match (settings.days, app.try_state::<AppState>()) {
        (Some(days), Some(state)) => {
            service::preview(state.db_manager.pool(), days, Utc::now()).await?
        }
        _ => Preview::default(),
    };
    Ok(RetentionView { settings, preview })
}

#[tauri::command]
pub async fn fork_retention_get<R: Runtime>(app: AppHandle<R>) -> Result<RetentionView, String> {
    view(&app).await
}

/// Changes the number of days (`None` = never). Does not remove anything.
#[tauri::command]
pub async fn fork_retention_set_days<R: Runtime>(
    app: AppHandle<R>,
    days: Option<u32>,
) -> Result<RetentionView, String> {
    let mut current = settings::load(&app);
    current.days = days;
    settings::save(&app, &current)?;
    view(&app).await
}

/// The user has seen the preview: switch the clean-up on and run it now.
#[tauri::command]
pub async fn fork_retention_start<R: Runtime>(app: AppHandle<R>) -> Result<LastRun, String> {
    let mut current = settings::load(&app);
    if current.days.is_none() {
        return Err("Choose a number of days first.".to_string());
    }
    current.started = true;
    settings::save(&app, &current)?;
    service::run(&app).await
}

/// Whether the clean-up removed this meeting's audio (for the meeting page).
#[tauri::command]
pub async fn fork_retention_for_meeting<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<Option<Removed>, String> {
    let state = app
        .try_state::<AppState>()
        .ok_or("The database is not ready yet.")?;
    service::removed_for(state.db_manager.pool(), &meeting_id).await
}
