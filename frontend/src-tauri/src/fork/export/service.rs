//! FORK: decides when a meeting's folder is written or updated, does it, and
//! looks after the retry queue, the "run after export" command, moving older
//! meetings into the current layout, and the Trash on delete.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Local;
use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_notification::NotificationExt;

use super::gather;
use super::settings::{self, ExportSettings};
use super::store::{self, STATUS_FAILED, STATUS_QUEUED, STATUS_SCHEDULED};
use super::writer::{self, Existing, ExportError, Written};
use crate::state::AppState;

/// Frontend event sent after every export attempt.
pub const EVENT_EXPORT: &str = "fork-export";
/// Frontend event sent while "Export all past meetings" runs.
pub const EVENT_BACKFILL: &str = "fork-export-backfill";

/// Several quick edits become one re-export.
const EDIT_DEBOUNCE: Duration = Duration::from_secs(5);
const WATCH_INTERVAL: Duration = Duration::from_secs(30);
const UNAVAILABLE_NOTICE_EVERY: Duration = Duration::from_secs(30 * 60);
const RUN_AFTER_TIMEOUT: Duration = Duration::from_secs(120);

/// Only one export writes at a time, so two triggers for the same meeting can
/// never interleave.
static EXPORT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static BACKFILL_RUNNING: AtomicBool = AtomicBool::new(false);
static LAST_UNAVAILABLE_NOTICE: Mutex<Option<Instant>> = Mutex::new(None);
static EDIT_GENERATION: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Exported {
        written: Written,
        title: String,
    },
    /// Nothing to do (the meeting no longer exists).
    Skipped(String),
    /// Destination unavailable: kept in the queue and retried.
    Queued(String),
    Failed(String),
}

#[derive(Debug, Clone, Serialize)]
struct ExportEvent {
    meeting_id: String,
    /// exported | queued | failed
    status: &'static str,
    message: Option<String>,
    path: Option<String>,
}

/// The folder a meeting was put in by its last export, from its index line.
fn previous_dir(meta: &store::Meta, root: &Path) -> Option<PathBuf> {
    meta.exported_at.as_ref()?;
    let line = serde_json::from_str::<Value>(meta.export_index_line.as_deref()?).ok()?;
    let dir = line["paths"]["dir"].as_str()?;
    Some(root.join(dir))
}

/// Writes or updates one meeting's folder with the given settings and records
/// the result. `working_dir` is Notewright's own recordings folder: a recording
/// in it is moved into the meeting folder. Has no UI side effects, so it can
/// be tested without the app.
pub async fn export_core(
    pool: &SqlitePool,
    settings: &ExportSettings,
    working_dir: Option<&Path>,
    meeting_id: &str,
) -> Outcome {
    if crate::fork::templates::preview::is_preview(meeting_id) {
        return Outcome::Skipped("it is a template preview".to_string());
    }
    let _guard = EXPORT_LOCK.lock().await;

    let (doc, meta) = match gather::load(pool, meeting_id).await {
        Ok(Some(loaded)) => loaded,
        Ok(None) => return Outcome::Skipped("the meeting no longer exists".to_string()),
        Err(e) => {
            let _ = store::set_status(pool, meeting_id, STATUS_FAILED, Some(&e)).await;
            return Outcome::Failed(e);
        }
    };
    let title = doc.title.clone();
    let task_settings = settings.clone();
    let had_recording = doc.recording_dir.is_some();
    let existing = Existing {
        previous_dir: previous_dir(&meta, &settings.root_path()),
        working_dir: working_dir.map(Path::to_path_buf),
    };
    let result = tokio::task::spawn_blocking(move || {
        writer::check_destinations(&task_settings)?;
        // The folder is named after the title and follows it when it changes.
        let base_name =
            writer::choose_base_name(&doc, &task_settings, existing.previous_dir.as_deref());
        let written = writer::write_export(&doc, &task_settings, &base_name, &existing)?;
        writer::append_index(&task_settings.root_path(), &written.index_line)?;
        Ok::<Written, ExportError>(written)
    })
    .await
    .unwrap_or_else(|e| {
        Err(ExportError::Failed(format!(
            "The export task stopped unexpectedly: {}",
            e
        )))
    });

    match result {
        Ok(written) => {
            let line = written.index_line.to_string();
            // The app plays audio and re-transcribes from here from now on.
            if had_recording || written.audio.is_some() {
                let raw = written.raw_dir.to_string_lossy().to_string();
                if let Err(e) = store::set_folder_path(pool, meeting_id, &raw).await {
                    log::error!(
                        "Moved meeting {} but could not record where: {}",
                        meeting_id,
                        e
                    );
                }
            }
            if let Err(e) = store::set_exported(pool, meeting_id, &written.base_name, &line).await {
                log::error!(
                    "Exported meeting {} but could not record it: {}",
                    meeting_id,
                    e
                );
            }
            Outcome::Exported { written, title }
        }
        Err(ExportError::Unavailable(message)) => {
            let _ = store::set_status(pool, meeting_id, STATUS_QUEUED, Some(&message)).await;
            Outcome::Queued(message)
        }
        Err(ExportError::Failed(message)) => {
            let _ = store::set_status(pool, meeting_id, STATUS_FAILED, Some(&message)).await;
            Outcome::Failed(message)
        }
    }
}

fn app_pool<R: Runtime>(app: &AppHandle<R>) -> Option<SqlitePool> {
    app.try_state::<AppState>()
        .map(|state| state.db_manager.pool().clone())
}

fn notify<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        log::warn!("Could not show export notification: {}", e);
    }
}

/// True when enough time has passed to tell the user again that the export folder is unavailable.
fn unavailable_notice_due(last: &mut Option<Instant>, now: Instant) -> bool {
    let due = last.map_or(true, |at| {
        now.duration_since(at) >= UNAVAILABLE_NOTICE_EVERY
    });
    if due {
        *last = Some(now);
    }
    due
}

/// Exports one meeting if export is switched on, then tells the user and the
/// frontend what happened. `quiet` suppresses notifications (used by backfill).
pub async fn export_now<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    quiet: bool,
) -> Option<Outcome> {
    let settings = settings::load(app);
    if !settings.enabled {
        return None;
    }
    let pool = app_pool(app)?;
    let working = crate::fork::recordings::working_folder();
    let outcome = export_core(&pool, &settings, working.as_deref(), meeting_id).await;
    let event = match &outcome {
        Outcome::Exported { written, title } => {
            log::info!(
                "Exported meeting {} to {}",
                meeting_id,
                written.meeting_dir.display()
            );
            if settings.run_after_enabled {
                run_after(&settings.run_after_command, meeting_id, title, written).await;
            }
            Some(ExportEvent {
                meeting_id: meeting_id.to_string(),
                status: "exported",
                message: None,
                path: Some(written.meeting_dir.to_string_lossy().to_string()),
            })
        }
        Outcome::Queued(message) => {
            log::warn!("Export of meeting {} queued: {}", meeting_id, message);
            let due = LAST_UNAVAILABLE_NOTICE
                .lock()
                .map(|mut last| unavailable_notice_due(&mut last, Instant::now()))
                .unwrap_or(true);
            if !quiet && due {
                notify(
                    app,
                    "Meetings folder unavailable",
                    &format!("{} The meeting is safe in Notewright and will be moved there when the folder is back.", message),
                );
            }
            Some(ExportEvent {
                meeting_id: meeting_id.to_string(),
                status: "queued",
                message: Some(message.clone()),
                path: None,
            })
        }
        Outcome::Failed(message) => {
            log::error!("Export of meeting {} failed: {}", meeting_id, message);
            if !quiet {
                notify(
                    app,
                    "Meeting export failed",
                    &format!("{} The meeting is safe in Notewright; the export is retried at the next launch.", message),
                );
            }
            Some(ExportEvent {
                meeting_id: meeting_id.to_string(),
                status: "failed",
                message: Some(message.clone()),
                path: None,
            })
        }
        Outcome::Skipped(reason) => {
            log::info!("Export of meeting {} skipped: {}", meeting_id, reason);
            None
        }
    };
    // Quiet runs (backfill, queue delivery) report in bulk instead.
    if let (false, Some(event)) = (quiet, event) {
        let _ = app.emit(EVENT_EXPORT, event);
    }
    Some(outcome)
}

fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim();
    let count = text.chars().count();
    if count > 2000 {
        format!("...{}", text.chars().skip(count - 2000).collect::<String>())
    } else {
        text.to_string()
    }
}

/// Runs the user's "run after export" command. Returns the exit code, or an
/// error text if it could not run or timed out.
async fn run_command(
    command: &str,
    meeting_id: &str,
    title: &str,
    written: &Written,
    timeout: Duration,
) -> Result<(Option<i32>, String, String), String> {
    let metadata = written
        .metadata
        .as_ref()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let child = tokio::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(command)
        .env("MEETING_DIR", &written.meeting_dir)
        .env("MEETING_JSON", metadata)
        .env("MEETING_ID", meeting_id)
        .env("MEETING_TITLE", title)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(timeout, child).await {
        Ok(Ok(output)) => Ok((
            output.status.code(),
            tail(&output.stdout),
            tail(&output.stderr),
        )),
        Ok(Err(e)) => Err(format!("could not start: {}", e)),
        Err(_) => Err(format!("stopped after {} seconds", timeout.as_secs())),
    }
}

async fn run_after(command: &str, meeting_id: &str, title: &str, written: &Written) {
    match run_command(command, meeting_id, title, written, RUN_AFTER_TIMEOUT).await {
        Ok((code, stdout, stderr)) => {
            log::info!(
                "Run-after-export command for meeting {} finished with exit code {:?}",
                meeting_id,
                code
            );
            if !stdout.is_empty() {
                log::info!("Run-after-export output: {}", stdout);
            }
            if !stderr.is_empty() {
                log::warn!("Run-after-export errors: {}", stderr);
            }
        }
        Err(e) => log::error!("Run-after-export command for meeting {} {}", meeting_id, e),
    }
}

/// Remembers that auto-record made this meeting, and from which kind of call.
pub async fn label_auto_recorded<R: Runtime>(app: &AppHandle<R>, meeting_id: &str, source: String) {
    {
        let Some(pool) = app_pool(app) else { return };
        let facts = store::Facts {
            source: Some(source),
            auto_recorded: Some(true),
            ..Default::default()
        };
        if let Err(e) = store::set_facts(&pool, meeting_id, &facts).await {
            log::error!(
                "Could not label auto-recorded meeting {}: {}",
                meeting_id,
                e
            );
        }
    }
}

/// A meeting was saved (recording finished or audio imported): its folder is
/// written straight away. `before` runs first (labelling, calendar match) so
/// the folder gets its final name where possible. The summary is added to the
/// folder when it completes.
pub fn meeting_saved<R, F, Fut>(app: &AppHandle<R>, meeting_id: &str, before: F)
where
    R: Runtime,
    F: FnOnce(AppHandle<R>, String) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send,
{
    let app = app.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
        let Some(pool) = app_pool(&app) else { return };
        if let Err(e) = store::schedule_if_new(&pool, &meeting_id).await {
            log::error!("Could not schedule export of meeting {}: {}", meeting_id, e);
        }
        before(app.clone(), meeting_id.clone()).await;
        // F5: fix known mis-hearings before anything reads the transcript.
        crate::fork::vocabulary::service::transcript_written(&app, &meeting_id).await;
        export_now(&app, &meeting_id, false).await;
        crate::fork::autosummary::meeting_saved(&app, &meeting_id).await;
    });
}

/// A summary finished generating. First summary: always export. A regenerated
/// summary counts as an edit and follows the "re-export on edit" switch.
pub fn summary_completed<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let app = app.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
        let Some(pool) = app_pool(&app) else { return };
        let meta = store::get(&pool, &meeting_id).await.ok().flatten();
        if had_summary_export(meta.as_ref()) && !settings::load(&app).re_export_on_edit {
            return;
        }
        export_now(&app, &meeting_id, false).await;
    });
}

/// True if the meeting's last successful export already included a summary.
fn had_summary_export(meta: Option<&store::Meta>) -> bool {
    meta.filter(|m| m.exported_at.is_some())
        .and_then(|m| m.export_index_line.as_deref())
        .and_then(|line| serde_json::from_str::<Value>(line).ok())
        .map(|line| line["summary_status"] == "generated")
        .unwrap_or(false)
}

fn bump_edit_generation(meeting_id: &str) -> u64 {
    let mut guard = EDIT_GENERATION.lock().unwrap_or_else(|e| e.into_inner());
    let generation = guard
        .get_or_insert_with(HashMap::new)
        .entry(meeting_id.to_string())
        .or_insert(0);
    *generation += 1;
    *generation
}

fn is_latest_edit(meeting_id: &str, generation: u64) -> bool {
    let mut guard = EDIT_GENERATION.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if map.get(meeting_id) == Some(&generation) {
        map.remove(meeting_id);
        true
    } else {
        false
    }
}

/// The title, summary or transcript of a meeting was edited. Re-exports an
/// already exported meeting in place, if "re-export on edit" is on.
pub fn meeting_edited<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let app = app.clone();
    let meeting_id = meeting_id.to_string();
    let generation = bump_edit_generation(&meeting_id);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(EDIT_DEBOUNCE).await;
        if !is_latest_edit(&meeting_id, generation) {
            return;
        }
        if !settings::load(&app).re_export_on_edit {
            return;
        }
        let Some(pool) = app_pool(&app) else { return };
        match store::get(&pool, &meeting_id).await {
            Ok(Some(meta)) if meta.exported_at.is_some() => {}
            _ => return, // not exported yet: the first export will pick the edit up
        }
        export_now(&app, &meeting_id, false).await;
    });
}

/// The index line that marks an exported meeting as deleted in the app.
fn deleted_line(last_line: &str) -> Option<Value> {
    let mut line = serde_json::from_str::<Value>(last_line).ok()?;
    let object = line.as_object_mut()?;
    object.insert("deleted".to_string(), Value::Bool(true));
    object.insert(
        "updated".to_string(),
        Value::String(Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string()),
    );
    Some(line)
}

/// Which folder to put in the Trash when a meeting is deleted: its meeting
/// folder, or its recording if that is still in the working folder. Folders
/// made by older versions (outside both) are left alone.
fn folder_to_trash(folder_path: Option<&str>, working_dir: Option<&Path>) -> Option<PathBuf> {
    let folder = PathBuf::from(folder_path.filter(|p| !p.trim().is_empty())?);
    if folder
        .file_name()
        .map(|n| n == writer::RAW_DIR)
        .unwrap_or(false)
    {
        return folder.parent().map(Path::to_path_buf);
    }
    let inside_working = working_dir
        .map(|w| folder.starts_with(w) && folder != w)
        .unwrap_or(false);
    inside_working.then_some(folder)
}

pub(crate) fn move_to_trash(folder: &Path) -> Result<(), String> {
    if !folder.exists() {
        return Ok(());
    }
    #[allow(unused_mut)]
    let mut context = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        // The default asks Finder, which needs an Automation permission.
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context.delete(folder).map_err(|e| e.to_string())
}

/// A meeting was deleted in the app. Its folder goes to the Trash and the
/// index gets a line saying it was deleted. `folder_path` is the meeting's
/// recording folder as it was just before the deletion.
pub fn meeting_deleted<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    folder_path: Option<String>,
) {
    let app = app.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
        let Some(pool) = app_pool(&app) else { return };
        let _guard = EXPORT_LOCK.lock().await;
        let working = crate::fork::recordings::working_folder();
        if let Some(folder) = folder_to_trash(folder_path.as_deref(), working.as_deref()) {
            let shown = folder.clone();
            let result = tokio::task::spawn_blocking(move || move_to_trash(&folder))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            match result {
                Ok(()) => log::info!("Moved the folder of meeting {} to the Trash", meeting_id),
                Err(e) => {
                    log::error!("Could not move {} to the Trash: {}", shown.display(), e);
                    notify(
                        &app,
                        "Meeting folder not removed",
                        &format!(
                            "The meeting was deleted, but its folder could not be moved to the Trash: {}",
                            shown.display()
                        ),
                    );
                }
            }
        }
        let Ok(Some(meta)) = store::get(&pool, &meeting_id).await else {
            return;
        };
        if let Err(e) = store::mark_deleted(&pool, &meeting_id).await {
            log::error!("Could not record deletion of meeting {}: {}", meeting_id, e);
        }
        let settings = settings::load(&app);
        let line = meta
            .exported_at
            .and(meta.export_index_line.as_deref())
            .and_then(deleted_line);
        if let (true, Some(line)) = (settings.enabled, line) {
            let root = settings.root_path();
            let result = tokio::task::spawn_blocking(move || {
                if root.is_dir() {
                    writer::append_index(&root, &line)
                } else {
                    Err(ExportError::Unavailable(
                        "meetings folder not available".to_string(),
                    ))
                }
            })
            .await;
            if !matches!(result, Ok(Ok(()))) {
                log::warn!(
                    "Could not note the deletion of meeting {} in the index",
                    meeting_id
                );
            }
        }
    });
}

/// Exports every meeting whose export is in one of the given states. Stops at
/// the first "destination unavailable". Returns how many were exported.
pub async fn flush<R: Runtime>(app: &AppHandle<R>, statuses: &[&str], quiet: bool) -> usize {
    let Some(pool) = app_pool(app) else { return 0 };
    let ids = match store::ids_with_status(&pool, statuses).await {
        Ok(ids) => ids,
        Err(e) => {
            log::error!("Could not read the export queue: {}", e);
            return 0;
        }
    };
    let mut exported = 0;
    for id in ids {
        match export_now(app, &id, quiet).await {
            Some(Outcome::Exported { .. }) => exported += 1,
            Some(Outcome::Queued(_)) | None => break,
            _ => {}
        }
    }
    exported
}

/// Background task: delivers anything left over from the last run shortly
/// after launch, then delivers queued exports when the folder comes back.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        let mut startup_done = false;
        loop {
            if let Some(pool) = app_pool(&app) {
                let settings = settings::load(&app);
                if !startup_done {
                    startup_done = true;
                    crate::fork::templates::preview::clear(&pool).await;
                    let n = flush(
                        &app,
                        &[STATUS_SCHEDULED, STATUS_QUEUED, STATUS_FAILED],
                        false,
                    )
                    .await;
                    if n > 0 {
                        log::info!("Exported {} meeting(s) left over from the last run", n);
                    }
                    let moved = migrate_old_layout(&app).await;
                    if moved > 0 {
                        log::info!("Moved {} meeting(s) into the one-folder layout", moved);
                    }
                    // F6: index anything the search does not know about yet.
                    match crate::fork::search::index::sync(&pool).await {
                        Ok(0) => {}
                        Ok(n) => log::info!("Search: indexed {} meeting(s)", n),
                        Err(e) => log::error!("Search: startup indexing failed: {}", e),
                    }
                } else if settings.enabled {
                    let queued = store::ids_with_status(&pool, &[STATUS_QUEUED])
                        .await
                        .unwrap_or_default();
                    let check = settings.clone();
                    let available = !queued.is_empty()
                        && tokio::task::spawn_blocking(move || {
                            writer::check_destinations(&check).is_ok()
                        })
                        .await
                        .unwrap_or(false);
                    if available {
                        let n = flush(&app, &[STATUS_QUEUED], true).await;
                        if n > 0 {
                            notify(
                                &app,
                                "Export folder is back",
                                &format!(
                                    "{} queued meeting{} exported.",
                                    n,
                                    if n == 1 { "" } else { "s" }
                                ),
                            );
                        }
                    }
                }
            }
            tokio::time::sleep(WATCH_INTERVAL).await;
        }
    });
}

/// Brings meetings saved by older versions into the one-folder-per-meeting
/// layout. Their old recording folders are copied, not removed. Stops at the
/// first "destination unavailable"; whatever is left is tried at next launch.
pub async fn migrate_old_layout<R: Runtime>(app: &AppHandle<R>) -> usize {
    let Some(pool) = app_pool(app) else { return 0 };
    let ids = store::ids_in_old_layout(&pool).await.unwrap_or_default();
    let mut moved = 0;
    for id in ids {
        match export_now(app, &id, true).await {
            Some(Outcome::Exported { .. }) => moved += 1,
            Some(Outcome::Queued(_)) | None => break,
            _ => {}
        }
    }
    moved
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct BackfillReport {
    pub total: usize,
    pub done: usize,
    pub exported: usize,
    pub failed: usize,
    /// Set if the run stopped early (export folder became unavailable).
    pub stopped: Option<String>,
}

/// "Export all past meetings". With `include_exported` false, meetings that
/// are already exported are left as they are.
pub async fn backfill<R: Runtime>(
    app: &AppHandle<R>,
    include_exported: bool,
) -> Result<BackfillReport, String> {
    let settings = settings::load(app);
    if !settings.enabled {
        return Err("Turn on export first.".to_string());
    }
    let pool = app_pool(app).ok_or("The database is not ready yet.")?;
    if BACKFILL_RUNNING.swap(true, Ordering::SeqCst) {
        return Err("An export of past meetings is already running.".to_string());
    }
    let result = async {
        let check = settings.clone();
        tokio::task::spawn_blocking(move || writer::check_destinations(&check))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let mut ids = store::all_meeting_ids(&pool)
            .await
            .map_err(|e| e.to_string())?;
        if !include_exported {
            let mut remaining = Vec::new();
            for id in ids {
                let exported = matches!(
                    store::get(&pool, &id).await,
                    Ok(Some(meta)) if meta.export_status == store::STATUS_EXPORTED
                );
                if !exported {
                    remaining.push(id);
                }
            }
            ids = remaining;
        }
        let mut report = BackfillReport {
            total: ids.len(),
            ..Default::default()
        };
        let _ = app.emit(EVENT_BACKFILL, report.clone());
        for id in ids {
            match export_now(app, &id, true).await {
                Some(Outcome::Exported { .. }) => report.exported += 1,
                Some(Outcome::Failed(_)) => report.failed += 1,
                Some(Outcome::Queued(message)) => {
                    report.stopped = Some(message);
                    break;
                }
                Some(Outcome::Skipped(_)) => {}
                None => {
                    report.stopped = Some("Export was turned off.".to_string());
                    break;
                }
            }
            report.done += 1;
            let _ = app.emit(EVENT_BACKFILL, report.clone());
        }
        Ok(report)
    }
    .await;
    BACKFILL_RUNNING.store(false, Ordering::SeqCst);
    result
}

#[cfg(test)]
mod tests {
    use super::super::store::test_support::*;
    use super::super::writer::INDEX_FILE;
    use super::*;

    fn settings_for(root: &std::path::Path) -> ExportSettings {
        ExportSettings {
            enabled: true,
            root: root.to_string_lossy().to_string(),
            ..Default::default()
        }
    }

    async fn meeting(pool: &SqlitePool, id: &str, title: &str) {
        insert_meeting(pool, id, title, "2026-12-03T14:35:00+00:00", None).await;
        insert_segment(pool, id, 1, "Hello there", Some(0.0), Some(1800.0)).await;
    }

    fn index_lines(root: &std::path::Path) -> Vec<Value> {
        std::fs::read_to_string(root.join(INDEX_FILE))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn exported(outcome: Outcome) -> Written {
        match outcome {
            Outcome::Exported { written, .. } => written,
            other => panic!("expected an export, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn the_folder_follows_the_title_and_the_recording_moves_in() {
        let pool = pool().await;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let working = tmp.path().join("working");
        let recording = working.join("Meeting 1");
        std::fs::create_dir_all(&recording).unwrap();
        std::fs::write(recording.join("audio.mp4"), b"audio").unwrap();
        let settings = settings_for(&root);
        insert_meeting(
            &pool,
            "m1",
            "Weekly sync",
            "2026-12-03T14:35:00+00:00",
            Some(recording.to_string_lossy().as_ref()),
        )
        .await;
        insert_segment(&pool, "m1", 1, "Hello there", Some(0.0), Some(1800.0)).await;

        let first = exported(export_core(&pool, &settings, Some(&working), "m1").await);
        assert!(
            first.base_name.ends_with(" Weekly sync"),
            "{}",
            first.base_name
        );
        assert!(first.meeting_dir.ends_with(&first.base_name));
        assert!(first.summary.is_none(), "no summary yet");
        assert!(first.raw_dir.join("audio.mp4").is_file());
        assert!(!recording.exists(), "moved out of the working folder");
        let folder: (Option<String>,) =
            sqlx::query_as("SELECT folder_path FROM meetings WHERE id = 'm1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            folder.0.as_deref(),
            Some(first.raw_dir.to_string_lossy().as_ref()),
            "the app now reads the recording from raw/"
        );
        let meta = store::get(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(meta.export_status, store::STATUS_EXPORTED);
        assert!(!had_summary_export(Some(&meta)));
        assert!(store::ids_in_old_layout(&pool).await.unwrap().is_empty());

        // The summary arrives and the title changes.
        insert_summary(
            &pool,
            "m1",
            "completed",
            Some(r#"{"markdown":"Decisions made"}"#),
        )
        .await;
        sqlx::query("UPDATE meetings SET title = 'Renamed' WHERE id = 'm1'")
            .execute(&pool)
            .await
            .unwrap();
        let second = exported(export_core(&pool, &settings, Some(&working), "m1").await);

        assert!(second.base_name.ends_with(" Renamed"));
        assert!(!first.meeting_dir.exists(), "the folder was renamed");
        assert!(second.raw_dir.join("audio.mp4").is_file());
        let summary = std::fs::read_to_string(second.summary.unwrap()).unwrap();
        assert!(summary.contains("Decisions made"));
        assert!(summary.contains("Renamed"));
        let folder: (Option<String>,) =
            sqlx::query_as("SELECT folder_path FROM meetings WHERE id = 'm1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            folder.0.as_deref(),
            Some(second.raw_dir.to_string_lossy().as_ref())
        );
        let lines = index_lines(&root);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1]["title"], "Renamed");
        assert_ne!(lines[1]["paths"]["dir"], lines[0]["paths"]["dir"]);
        let meta = store::get(&pool, "m1").await.unwrap().unwrap();
        assert!(had_summary_export(Some(&meta)));
        // Only one meeting folder (plus the index) exists.
        let entries: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().collect();
        assert_eq!(entries.len(), 2);
    }

    #[tokio::test]
    async fn meetings_from_older_versions_are_listed_for_the_move() {
        let pool = pool().await;
        let root = tempfile::tempdir().unwrap();
        meeting(&pool, "old", "Old one").await;
        assert_eq!(store::ids_in_old_layout(&pool).await.unwrap(), vec!["old"]);
        exported(export_core(&pool, &settings_for(root.path()), None, "old").await);
        assert!(store::ids_in_old_layout(&pool).await.unwrap().is_empty());
    }

    #[test]
    fn only_notewrights_own_folders_go_to_the_trash() {
        let working = Path::new("/data/recordings");
        assert_eq!(
            folder_to_trash(Some("/Meetings/031226 1405 Sync/raw"), Some(working)),
            Some(PathBuf::from("/Meetings/031226 1405 Sync"))
        );
        assert_eq!(
            folder_to_trash(Some("/data/recordings/Meeting 1"), Some(working)),
            Some(PathBuf::from("/data/recordings/Meeting 1"))
        );
        assert_eq!(
            folder_to_trash(Some("/data/recordings"), Some(working)),
            None
        );
        assert_eq!(
            folder_to_trash(Some("/Users/me/Movies/Notewright/Meeting 1"), Some(working)),
            None,
            "older versions' folders are left alone"
        );
        assert_eq!(folder_to_trash(Some(" "), Some(working)), None);
        assert_eq!(folder_to_trash(None, Some(working)), None);
    }

    #[tokio::test]
    async fn unavailable_destination_queues_and_delivers_when_it_returns() {
        let pool = pool().await;
        let parent = tempfile::tempdir().unwrap();
        // Like an unplugged drive: neither the folder nor its parent exists.
        let root = parent.path().join("Drive").join("Meetings");
        let settings = settings_for(&root);
        meeting(&pool, "m1", "Weekly sync").await;

        let outcome = export_core(&pool, &settings, None, "m1").await;
        assert!(matches!(outcome, Outcome::Queued(_)), "got {:?}", outcome);
        assert_eq!(
            store::ids_with_status(&pool, &[STATUS_QUEUED])
                .await
                .unwrap(),
            vec!["m1"]
        );
        assert!(
            !parent.path().join("Drive").exists(),
            "must not create phantom folders"
        );

        std::fs::create_dir_all(&root).unwrap();
        let written = exported(export_core(&pool, &settings, None, "m1").await);
        assert!(written.transcript.unwrap().is_file());
        assert!(store::ids_with_status(&pool, &[STATUS_QUEUED])
            .await
            .unwrap()
            .is_empty());
        assert_eq!(index_lines(&root).len(), 1);
    }

    #[tokio::test]
    async fn two_meetings_with_the_same_name_get_separate_folders() {
        let pool = pool().await;
        let root = tempfile::tempdir().unwrap();
        let settings = settings_for(root.path());
        meeting(&pool, "m1", "Standup").await;
        meeting(&pool, "m2", "Standup").await;

        let a = exported(export_core(&pool, &settings, None, "m1").await);
        let b = exported(export_core(&pool, &settings, None, "m2").await);
        assert_ne!(a.meeting_dir, b.meeting_dir);
        assert!(b.base_name.ends_with("(2)"));
        // Re-exporting the first keeps its own folder.
        let again = exported(export_core(&pool, &settings, None, "m1").await);
        assert_eq!(again.meeting_dir, a.meeting_dir);
    }

    #[tokio::test]
    async fn missing_meeting_is_skipped() {
        let pool = pool().await;
        let root = tempfile::tempdir().unwrap();
        let outcome = export_core(&pool, &settings_for(root.path()), None, "gone").await;
        assert!(matches!(outcome, Outcome::Skipped(_)));
        assert!(index_lines(root.path()).is_empty());
    }

    #[test]
    fn deleted_line_keeps_paths_and_adds_the_flag() {
        let line = deleted_line(r#"{"id":"m1","paths":{"dir":"2026-12-03 1435 - A"},"updated":"2026-12-03T15:00:00+00:00"}"#).unwrap();
        assert_eq!(line["deleted"], true);
        assert_eq!(line["id"], "m1");
        assert_eq!(line["paths"]["dir"], "2026-12-03 1435 - A");
        assert_ne!(line["updated"], "2026-12-03T15:00:00+00:00");
        assert_eq!(deleted_line("not json"), None);
    }

    #[test]
    fn rapid_edits_collapse_into_the_last_one() {
        let first = bump_edit_generation("edit-test");
        let second = bump_edit_generation("edit-test");
        assert!(!is_latest_edit("edit-test", first));
        assert!(is_latest_edit("edit-test", second));
        assert!(
            !is_latest_edit("edit-test", second),
            "an edit is only acted on once"
        );
    }

    #[test]
    fn unavailable_notice_is_throttled() {
        let mut last = None;
        let t0 = Instant::now();
        assert!(unavailable_notice_due(&mut last, t0));
        assert!(!unavailable_notice_due(
            &mut last,
            t0 + Duration::from_secs(60)
        ));
        assert!(unavailable_notice_due(
            &mut last,
            t0 + UNAVAILABLE_NOTICE_EVERY
        ));
    }

    #[tokio::test]
    async fn run_after_command_gets_the_meeting_variables() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("ran.log");
        let written = Written {
            base_name: "2026-12-03 1435 - A".to_string(),
            meeting_dir: dir.path().join("2026-12-03 1435 - A"),
            raw_dir: dir.path().join("2026-12-03 1435 - A").join("raw"),
            summary: None,
            transcript: None,
            metadata: Some(dir.path().join("2026-12-03 1435 - A").join("meeting.json")),
            audio: None,
            index_line: Value::Null,
        };
        let command = format!(
            "echo \"$MEETING_ID|$MEETING_TITLE|$MEETING_DIR|$MEETING_JSON\" >> '{}'; echo out; echo err >&2; exit 3",
            log.display()
        );
        let (code, stdout, stderr) = run_command(
            &command,
            "m1",
            "Quote \" & $HOME",
            &written,
            Duration::from_secs(10),
        )
        .await
        .unwrap();
        assert_eq!(
            (code, stdout.as_str(), stderr.as_str()),
            (Some(3), "out", "err")
        );
        let line = std::fs::read_to_string(&log).unwrap();
        assert_eq!(
            line.trim(),
            format!(
                "m1|Quote \" & $HOME|{}|{}",
                written.meeting_dir.display(),
                written.metadata.as_ref().unwrap().display()
            )
        );
    }

    #[tokio::test]
    async fn run_after_command_is_stopped_at_the_timeout() {
        let written = Written {
            base_name: String::new(),
            meeting_dir: std::env::temp_dir(),
            raw_dir: std::env::temp_dir(),
            summary: None,
            transcript: None,
            metadata: None,
            audio: None,
            index_line: Value::Null,
        };
        let result = run_command("sleep 30", "m1", "A", &written, Duration::from_millis(200)).await;
        assert!(result.unwrap_err().contains("stopped after"));
    }
}
