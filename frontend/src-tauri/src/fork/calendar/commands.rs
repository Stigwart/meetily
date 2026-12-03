//! FORK: Tauri commands for Settings -> Calendar and the meeting page.

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use super::model::Event;
use super::service::{self, Account};
use super::store;
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct CalendarStatus {
    /// The Google client ID and secret have been entered.
    pub client_saved: bool,
    /// Shown so the user can tell which client is saved. Never the secret.
    pub client_id: Option<String>,
    pub accounts: Vec<Account>,
}

#[tauri::command]
pub async fn fork_calendar_status<R: Runtime>(app: AppHandle<R>) -> Result<CalendarStatus, String> {
    let client = service::client().await?;
    Ok(CalendarStatus {
        client_saved: client.is_some(),
        client_id: client.map(|c| c.client_id),
        accounts: service::accounts(&app),
    })
}

#[tauri::command]
pub async fn fork_calendar_set_client(
    client_id: String,
    client_secret: String,
) -> Result<(), String> {
    service::set_client(&client_id, &client_secret).await
}

#[tauri::command]
pub async fn fork_calendar_connect<R: Runtime>(app: AppHandle<R>) -> Result<Account, String> {
    service::connect(&app).await
}

#[tauri::command]
pub async fn fork_calendar_disconnect<R: Runtime>(
    app: AppHandle<R>,
    email: String,
) -> Result<(), String> {
    service::disconnect(&app, &email).await
}

/// The calendar details shown on a meeting's page.
#[derive(Debug, Serialize)]
pub struct MeetingCalendar {
    /// pending | matched | none | cleared; `None` if never looked at.
    pub status: Option<String>,
    pub matched_by: Option<String>,
    pub event: Option<Event>,
    pub conference_url: Option<String>,
    pub connected: bool,
}

#[tauri::command]
pub async fn fork_calendar_for_meeting<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<MeetingCalendar, String> {
    let pool = app
        .try_state::<AppState>()
        .map(|s| s.db_manager.pool().clone())
        .ok_or("The database is not ready")?;
    let row = store::get(&pool, &meeting_id)
        .await
        .map_err(|e| e.to_string())?;
    let connected = !service::accounts(&app).is_empty();
    Ok(match row {
        Some(row) => MeetingCalendar {
            status: Some(row.status),
            matched_by: row.matched_by,
            conference_url: row
                .event
                .as_ref()
                .and_then(|e| e.conference_url().map(str::to_string)),
            event: row.event,
            connected,
        },
        None => MeetingCalendar {
            status: None,
            matched_by: None,
            event: None,
            conference_url: None,
            connected,
        },
    })
}

#[tauri::command]
pub async fn fork_calendar_day_events<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<Vec<Event>, String> {
    service::events_for_day(&app, &meeting_id).await
}

#[tauri::command]
pub async fn fork_calendar_pick_event<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    event: Event,
) -> Result<(), String> {
    service::pick_event(&app, &meeting_id, &event).await
}

#[tauri::command]
pub async fn fork_calendar_clear_event<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<(), String> {
    service::clear_event(&app, &meeting_id).await
}

/// "Find event again" on the meeting page.
#[tauri::command]
pub async fn fork_calendar_rematch<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<(), String> {
    let pool = app
        .try_state::<AppState>()
        .map(|s| s.db_manager.pool().clone())
        .ok_or("The database is not ready")?;
    // Asking by hand also undoes an earlier "clear".
    store::delete(&pool, &meeting_id)
        .await
        .map_err(|e| e.to_string())?;
    service::match_meeting(&app, &meeting_id, None, true).await;
    Ok(())
}
