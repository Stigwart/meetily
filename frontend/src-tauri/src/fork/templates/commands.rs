//! FORK: Tauri commands for Settings -> Templates.

use tauri::{AppHandle, Runtime};

use super::settings::{self, TemplateSettings};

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
