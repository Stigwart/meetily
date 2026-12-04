//! FORK: Tauri commands for Settings -> Templates.

use sqlx::SqlitePool;
use tauri::{AppHandle, Manager, Runtime};

use super::library::{self, Entry};
use super::preview::{self, Started};
use super::settings::{self, TemplateSettings};
use crate::state::AppState;
use crate::summary::templates::Template;

fn pool<R: Runtime>(app: &AppHandle<R>) -> Result<SqlitePool, String> {
    app.try_state::<AppState>()
        .map(|state| state.db_manager.pool().clone())
        .ok_or_else(|| "The database is not ready yet.".to_string())
}

#[tauri::command]
pub fn fork_templates_get_settings<R: Runtime>(app: AppHandle<R>) -> TemplateSettings {
    settings::load(&app)
}

#[tauri::command]
pub fn fork_templates_set_settings<R: Runtime>(
    app: AppHandle<R>,
    settings: TemplateSettings,
) -> Result<TemplateSettings, String> {
    settings::save(&app, &settings)?;
    Ok(settings::load(&app))
}

/// Built-in templates first, then the user's own.
#[tauri::command]
pub fn fork_templates_list() -> Vec<Entry> {
    library::list()
}

#[tauri::command]
pub fn fork_templates_get(id: String) -> Result<Template, String> {
    library::read(&id)
}

/// Saves a custom template; `id` is null for a new one. Returns its id.
#[tauri::command]
pub fn fork_templates_save(id: Option<String>, template: Template) -> Result<String, String> {
    library::save(id.as_deref(), &template)
}

#[tauri::command]
pub fn fork_templates_duplicate(id: String, name: String) -> Result<String, String> {
    library::duplicate(&id, &name)
}

#[tauri::command]
pub fn fork_templates_delete(id: String) -> Result<(), String> {
    library::delete(&id)
}

/// Lets the user pick a template JSON file and adds it. Returns the new
/// template's id, or null if cancelled.
#[tauri::command]
pub async fn fork_templates_import<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Import a template")
        .add_filter("Template (JSON)", &["json"])
        .pick_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx.await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|e| format!("Unsupported file: {}", e))?;
    let json = std::fs::read_to_string(&path)
        .map_err(|e| format!("Could not read {}: {}", path.display(), e))?;
    library::import(&json).map(Some)
}

/// Lets the user choose where to save the template as a JSON file. Returns
/// the path written, or null if cancelled.
#[tauri::command]
pub async fn fork_templates_export<R: Runtime>(
    app: AppHandle<R>,
    id: String,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let json = library::export(&id)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Export template")
        .set_file_name(format!("{}.json", id))
        .add_filter("Template (JSON)", &["json"])
        .save_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx.await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|e| format!("Unsupported location: {}", e))?;
    std::fs::write(&path, json)
        .map_err(|e| format!("Could not write {}: {}", path.display(), e))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// The template a meeting should be (re)summarised with by default: the one
/// its summary used last, otherwise the default for its kind of meeting.
#[tauri::command]
pub async fn fork_templates_for_meeting<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<String, String> {
    let pool = pool(&app)?;
    let meta = crate::fork::export::store::get(&pool, &meeting_id)
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    if let Some(used) = meta.template_id.filter(|id| library::exists(id)) {
        return Ok(used);
    }
    let source = meta.source.unwrap_or_else(|| "manual".to_string());
    Ok(settings::load(&app).template_for(&source, library::exists))
}

/// Runs a template (saved or not) on a past meeting without changing it.
#[tauri::command]
pub async fn fork_templates_preview_start<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    template: Template,
) -> Result<Started, String> {
    let pool = pool(&app)?;
    preview::start(&app, &pool, &meeting_id, &template).await
}

/// Stops and removes the preview.
#[tauri::command]
pub async fn fork_templates_preview_finish<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let pool = pool(&app)?;
    preview::clear(&pool).await;
    Ok(())
}
