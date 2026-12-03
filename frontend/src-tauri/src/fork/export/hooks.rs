//! FORK: the one-line calls placed in upstream code. They return immediately
//! and can never fail the upstream operation they are attached to.

use tauri::{AppHandle, Runtime};

use super::service;

/// A recording was saved or an audio file was imported.
pub fn meeting_saved<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    service::meeting_saved(app, meeting_id);
}

/// A recording (not an import) was saved. If auto-record started it, the
/// meeting is labelled with the call it came from before it is exported.
pub fn recording_saved<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let call = crate::fork::autorecord::service::take_recorded_call();
    let meet_code = call.as_ref().and_then(|call| call.meet_code.clone());
    service::meeting_saved(app, meeting_id);
    let app = app.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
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

/// The title, summary or transcript was changed by the user.
pub fn meeting_edited<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    service::meeting_edited(app, meeting_id);
}

/// A meeting was deleted.
pub fn meeting_deleted<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    service::meeting_deleted(app, meeting_id);
    crate::fork::calendar::service::meeting_deleted(app, meeting_id);
}
