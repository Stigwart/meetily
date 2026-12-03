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
    if let Some(call) = crate::fork::autorecord::service::take_recorded_call() {
        service::label_auto_recorded(app, meeting_id, call.source);
    }
    service::meeting_saved(app, meeting_id);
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
}
