//! FORK: the one-line calls placed in upstream code. They return immediately
//! and can never fail the upstream operation they are attached to.

use tauri::{AppHandle, Runtime};

use super::service;

/// An audio file was imported.
pub fn meeting_saved<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    service::meeting_saved(app, meeting_id, |_, _| async {});
}

/// A recording (not an import) was saved. If auto-record started it, the
/// meeting is labelled with the call it came from, then matched to a calendar
/// event, and only then put into its folder.
pub fn recording_saved<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let call = crate::fork::autorecord::service::take_recorded_call();
    let meet_code = call.as_ref().and_then(|call| call.meet_code.clone());
    // F8: who said what, taken now so the next recording cannot overwrite it.
    let heard = crate::fork::speakers::live::take_heard();
    let split = crate::fork::speakers::live::split_active();
    service::meeting_saved(app, meeting_id, move |app, meeting_id| async move {
        crate::fork::speakers::commands::recording_saved(&app, &meeting_id, heard, split).await;
        if let Some(call) = call {
            service::label_auto_recorded(&app, &meeting_id, call.source).await;
        }
        // F3: find the calendar event, now that the label above is stored.
        crate::fork::calendar::service::match_meeting(&app, &meeting_id, meet_code, false).await;
    });
}

/// A summary finished generating.
pub fn summary_completed<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    service::summary_completed(app, meeting_id);
}

/// A meeting was transcribed again: apply the vocabulary's corrections, then
/// update its files.
pub fn retranscribed<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let app = app.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
        crate::fork::vocabulary::service::transcript_written(&app, &meeting_id).await;
        service::meeting_edited(&app, &meeting_id);
    });
}

/// The title, summary or transcript was changed by the user.
pub fn meeting_edited<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    service::meeting_edited(app, meeting_id);
}

/// The meeting's recording folder, read just before the meeting is deleted.
pub async fn folder_before_delete(pool: &sqlx::SqlitePool, meeting_id: &str) -> Option<String> {
    sqlx::query_as::<_, (Option<String>,)>("SELECT folder_path FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .and_then(|row| row.0)
}

/// A meeting was deleted. `folder_path` comes from [`folder_before_delete`].
pub fn meeting_deleted<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    folder_path: Option<String>,
) {
    service::meeting_deleted(app, meeting_id, folder_path);
    crate::fork::calendar::service::meeting_deleted(app, meeting_id);
}
