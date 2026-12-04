//! FORK: the user's own summary templates (F4).
//!
//! Custom templates are JSON files in `<app data>/templates/`. Upstream's
//! loader reads the same folder (one small edit there), so a custom template
//! works everywhere a built-in one does. Built-in templates are read-only.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::Serialize;

use crate::summary::templates::{self, Template};

static CUSTOM_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Sub-folder of the app data folder that holds custom templates.
pub const DIR_NAME: &str = "templates";
/// Templates saved only to preview an unsaved edit; never listed.
pub const PREVIEW_PREFIX: &str = "_preview_";
const STARTERS_MARKER: &str = ".starters-installed";
const MAX_ID_CHARS: usize = 60;

/// The starter templates installed once as ordinary custom templates.
const STARTERS: [(&str, &str); 4] = [
    (
        "client_discovery_call",
        include_str!("starters/client_discovery_call.json"),
    ),
    ("one_to_one", include_str!("starters/one_to_one.json")),
    ("interview", include_str!("starters/interview.json")),
    (
        "workshop_training_session",
        include_str!("starters/workshop_training_session.json"),
    ),
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub description: String,
    /// True for the user's own templates (editable); false for built-in ones.
    pub custom: bool,
}

/// The custom templates folder, once [`init`] has run.
pub fn custom_dir() -> Option<PathBuf> {
    CUSTOM_DIR.read().ok().and_then(|dir| dir.clone())
}

fn set_custom_dir(dir: &Path) {
    if let Ok(mut current) = CUSTOM_DIR.write() {
        *current = Some(dir.to_path_buf());
    }
}

/// Sets the custom templates folder, brings over templates from the folder
/// earlier versions used, and installs the starter templates once.
pub fn init<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    let Ok(data) = app.path().app_data_dir() else {
        log::warn!("No app data folder; custom templates are unavailable");
        return;
    };
    let dir = data.join(DIR_NAME);
    let old = dirs::data_dir().map(|d| d.join("Notewright").join(DIR_NAME));
    prepare(&dir, old.as_deref());
    set_custom_dir(&dir);
}

fn prepare(dir: &Path, old_dir: Option<&Path>) {
    if let Err(e) = std::fs::create_dir_all(dir) {
        log::warn!("Could not create the templates folder: {}", e);
        return;
    }
    if let Some(old) = old_dir.filter(|old| old.is_dir() && *old != dir) {
        for entry in std::fs::read_dir(old).into_iter().flatten().flatten() {
            let target = dir.join(entry.file_name());
            let is_json = entry
                .path()
                .extension()
                .map(|e| e == "json")
                .unwrap_or(false);
            if is_json && !target.exists() {
                let _ = std::fs::copy(entry.path(), target);
            }
        }
    }
    let marker = dir.join(STARTERS_MARKER);
    if !marker.exists() {
        for (id, json) in STARTERS {
            let path = dir.join(format!("{}.json", id));
            if !path.exists() {
                let _ = std::fs::write(path, json);
            }
        }
        let _ = std::fs::write(marker, "");
    }
}

fn path_in(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{}.json", id))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= MAX_ID_CHARS + 8
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// A file-name-safe id made from a template's name.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let out: String = out
        .trim_end_matches('_')
        .chars()
        .take(MAX_ID_CHARS)
        .collect();
    let out = out.trim_end_matches('_').to_string();
    if out.is_empty() {
        "template".to_string()
    } else {
        out
    }
}

fn unique_id(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|id| id == base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{}_{}", base, n))
        .find(|candidate| !taken.iter().any(|id| id == candidate))
        .unwrap_or_else(|| base.to_string())
}

fn is_custom_in(dir: &Path, id: &str) -> bool {
    valid_id(id) && path_in(dir, id).is_file()
}

fn dir() -> Result<PathBuf, String> {
    custom_dir().ok_or_else(|| "The templates folder is not available.".to_string())
}

/// True if the id can be loaded (custom, bundled or built-in).
pub fn exists(id: &str) -> bool {
    templates::get_template(id).is_ok()
}

/// Every template, built-in ones first, each group sorted by name.
pub fn list() -> Vec<Entry> {
    let custom = custom_dir();
    let mut entries: Vec<Entry> = templates::list_templates()
        .into_iter()
        .filter(|(id, _, _)| !id.starts_with(PREVIEW_PREFIX))
        .map(|(id, name, description)| Entry {
            custom: custom
                .as_deref()
                .map(|dir| is_custom_in(dir, &id))
                .unwrap_or(false),
            id,
            name,
            description,
        })
        .collect();
    entries.sort_by_key(|e| (e.custom, e.name.to_lowercase()));
    entries
}

pub fn read(id: &str) -> Result<Template, String> {
    templates::get_template(id)
}

fn write_in(dir: &Path, id: &str, template: &Template) -> Result<(), String> {
    template.validate()?;
    let mut json = serde_json::to_string_pretty(template).map_err(|e| e.to_string())?;
    json.push('\n');
    let path = path_in(dir, id);
    let tmp = dir.join(format!(".{}.json.tmp", id));
    std::fs::write(&tmp, json).map_err(|e| format!("Could not save the template: {}", e))?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Could not save the template: {}", e)
    })
}

fn save_in(
    dir: &Path,
    id: Option<&str>,
    template: &Template,
    taken: &[String],
) -> Result<String, String> {
    template.validate()?;
    let id = match id {
        Some(id) => {
            if !is_custom_in(dir, id) {
                return Err("Built-in templates cannot be changed. Duplicate it first.".to_string());
            }
            id.to_string()
        }
        None => unique_id(&slug(&template.name), taken),
    };
    write_in(dir, &id, template)?;
    Ok(id)
}

/// Saves a custom template. `id` is `None` for a new one. Returns its id.
pub fn save(id: Option<&str>, template: &Template) -> Result<String, String> {
    save_in(&dir()?, id, template, &templates::list_template_ids())
}

/// Copies any template into a new custom one called `name`.
pub fn duplicate(id: &str, name: &str) -> Result<String, String> {
    let mut template = read(id)?;
    template.name = name.trim().to_string();
    save(None, &template)
}

pub fn delete(id: &str) -> Result<(), String> {
    let dir = dir()?;
    if !is_custom_in(&dir, id) {
        return Err("Built-in templates cannot be deleted.".to_string());
    }
    std::fs::remove_file(path_in(&dir, id))
        .map_err(|e| format!("Could not delete the template: {}", e))
}

/// Adds a template from the text of a JSON file. Returns its id.
pub fn import(json: &str) -> Result<String, String> {
    let template = templates::validate_and_parse_template(json)?;
    save(None, &template)
}

/// The template as the text of a JSON file.
pub fn export(id: &str) -> Result<String, String> {
    let mut json = serde_json::to_string_pretty(&read(id)?).map_err(|e| e.to_string())?;
    json.push('\n');
    Ok(json)
}

/// Saves an unsaved edit under a hidden id so it can be previewed.
pub fn save_preview(token: &str, template: &Template) -> Result<String, String> {
    let id = format!("{}{}", PREVIEW_PREFIX, slug(token));
    write_in(&dir()?, &id, template)?;
    Ok(id)
}

pub fn remove_preview(id: &str) {
    if let (true, Ok(dir)) = (id.starts_with(PREVIEW_PREFIX), dir()) {
        let _ = std::fs::remove_file(path_in(&dir, id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::summary::templates::TemplateSection;

    fn template(name: &str) -> Template {
        Template {
            name: name.to_string(),
            description: "For tests".to_string(),
            sections: vec![TemplateSection {
                title: "Summary".to_string(),
                instruction: "Summarise.".to_string(),
                format: "paragraph".to_string(),
                item_format: None,
                example_item_format: None,
            }],
        }
    }

    #[test]
    fn ids_come_from_names_and_stay_unique() {
        assert_eq!(slug("Client discovery call"), "client_discovery_call");
        assert_eq!(slug("  1:1 — weekly!  "), "1_1_weekly");
        assert_eq!(slug("日本"), "template");
        assert_eq!(slug(&"x".repeat(200)).len(), 60);
        let taken = vec!["interview".to_string(), "interview_2".to_string()];
        assert_eq!(unique_id("interview", &taken), "interview_3");
        assert_eq!(unique_id("new", &taken), "new");
    }

    #[test]
    fn starter_templates_are_valid_and_installed_only_once() {
        for (id, json) in STARTERS {
            let parsed = templates::validate_and_parse_template(json)
                .unwrap_or_else(|e| panic!("{}: {}", id, e));
            assert!(valid_id(id));
            assert!(parsed.sections.len() >= 5, "{}", id);
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("templates");
        let old = tmp.path().join("old");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("mine.json"), "{}").unwrap();
        std::fs::write(old.join("notes.txt"), "x").unwrap();

        prepare(&dir, Some(&old));
        assert!(is_custom_in(&dir, "one_to_one"));
        assert!(
            is_custom_in(&dir, "mine"),
            "older templates are brought over"
        );
        assert!(!dir.join("notes.txt").exists());

        // A starter the user deleted does not come back.
        std::fs::remove_file(path_in(&dir, "interview")).unwrap();
        prepare(&dir, Some(&old));
        assert!(!is_custom_in(&dir, "interview"));
    }

    #[test]
    fn custom_templates_can_be_saved_and_edited_but_built_ins_cannot() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let taken = vec!["standard_meeting".to_string()];

        let id = save_in(dir, None, &template("Board meeting"), &taken).unwrap();
        assert_eq!(id, "board_meeting");
        let mut edited = template("Board meeting (short)");
        edited.sections[0].format = "list".to_string();
        assert_eq!(save_in(dir, Some(&id), &edited, &taken).unwrap(), id);
        let saved: Template =
            serde_json::from_str(&std::fs::read_to_string(path_in(dir, &id)).unwrap()).unwrap();
        assert_eq!(saved.name, "Board meeting (short)");
        assert_eq!(saved.sections[0].format, "list");

        let err = save_in(dir, Some("standard_meeting"), &edited, &taken).unwrap_err();
        assert!(err.contains("Built-in"), "{}", err);
        assert!(save_in(dir, Some("../evil"), &edited, &taken).is_err());

        let mut invalid = template("Bad");
        invalid.sections[0].format = "table".to_string();
        assert!(save_in(dir, None, &invalid, &taken).is_err());
        assert!(
            !path_in(dir, "bad").exists(),
            "invalid templates are not written"
        );
    }
}
