//! FORK: one-time import of the official Meetily app's data.
//!
//! Runs at startup before the database is opened. It only ever *copies*; the
//! official app's folders are never modified or deleted.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::sqlite_snapshot;

pub const DB_FILE: &str = "meeting_minutes.sqlite";
/// Written into the new data folder once an import has been attempted.
pub const MARKER_FILE: &str = "legacy-import.json";
/// Settings files copied as they are. `analytics.json` is deliberately left
/// behind: the fork has no analytics.
const SETTINGS_FILES: [&str; 4] = [
    "onboarding-status.json",
    "preferences.json",
    "recording_preferences.json",
    "store.json",
];

#[derive(Debug, Clone)]
pub struct ImportPaths {
    /// `~/Library/Application Support/com.meetily.ai`
    pub old_app_dir: PathBuf,
    /// `~/Library/Application Support/com.stigwart.notewright`
    pub new_app_dir: PathBuf,
    /// Upstream keeps notification settings in `<config>/meetily/`.
    pub old_notifications: PathBuf,
    pub new_notifications: PathBuf,
    /// Upstream keeps custom templates in `<data>/Meetily/templates/`.
    pub old_templates_dir: PathBuf,
    pub new_templates_dir: PathBuf,
    /// Upstream's default recordings folder and ours, used to repoint a saved
    /// "default" preference at the new default.
    pub old_default_recordings: PathBuf,
    pub new_default_recordings: PathBuf,
}

impl ImportPaths {
    pub fn for_app_data_dir(new_app_dir: &Path) -> Option<Self> {
        let support_dir = new_app_dir.parent()?;
        let config_dir = dirs::config_dir()?;
        let data_dir = dirs::data_dir()?;
        let new_default_recordings =
            crate::audio::recording_preferences::get_default_recordings_folder();
        let old_default_recordings = new_default_recordings.parent()?.join("meetily-recordings");
        Some(Self {
            old_app_dir: support_dir.join(super::UPSTREAM_IDENTIFIER),
            new_app_dir: new_app_dir.to_path_buf(),
            old_notifications: config_dir.join("meetily").join("notifications.json"),
            new_notifications: config_dir.join("notewright").join("notifications.json"),
            old_templates_dir: data_dir.join("Meetily").join("templates"),
            new_templates_dir: data_dir.join("Notewright").join("templates"),
            old_default_recordings,
            new_default_recordings,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub imported_at: String,
    pub source: String,
    pub database: bool,
    pub settings_files: Vec<String>,
    pub model_files: usize,
    pub notifications: bool,
    pub templates: usize,
    /// Things that could not be copied. The import still counts as done.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ImportOutcome {
    NotNeeded { reason: String },
    Imported(ImportReport),
    Failed { error: String },
}

/// Why an import should not run, or `None` if it should.
pub fn skip_reason(paths: &ImportPaths) -> Option<&'static str> {
    if paths.new_app_dir.join(MARKER_FILE).exists() {
        Some("an import was already attempted")
    } else if paths.new_app_dir.join(DB_FILE).exists() {
        Some("this app already has its own database")
    } else if !paths.old_app_dir.join(DB_FILE).exists() {
        Some("no official Meetily database found")
    } else {
        None
    }
}

pub async fn run_import(paths: &ImportPaths) -> ImportOutcome {
    if let Some(reason) = skip_reason(paths) {
        return ImportOutcome::NotNeeded {
            reason: reason.to_string(),
        };
    }

    let outcome = match import_database(paths).await {
        Ok(()) => ImportOutcome::Imported(import_everything_else(paths)),
        Err(error) => ImportOutcome::Failed { error },
    };

    // Record the attempt so it is never repeated, even after a failure: once
    // the app creates its own database a retry could not safely merge.
    match serde_json::to_string_pretty(&outcome) {
        Ok(json) => {
            if let Err(e) = std::fs::write(paths.new_app_dir.join(MARKER_FILE), json) {
                log::error!("Could not write import marker: {}", e);
            }
        }
        Err(e) => log::error!("Could not serialise import outcome: {}", e),
    }
    outcome
}

/// Snapshots the old database into the new folder. The database only appears
/// under its final name once the snapshot is complete.
async fn import_database(paths: &ImportPaths) -> Result<(), String> {
    std::fs::create_dir_all(&paths.new_app_dir)
        .map_err(|e| format!("could not create {}: {}", paths.new_app_dir.display(), e))?;
    let partial = paths.new_app_dir.join(format!("{}.importing", DB_FILE));
    if partial.exists() {
        std::fs::remove_file(&partial)
            .map_err(|e| format!("could not clear {}: {}", partial.display(), e))?;
    }
    sqlite_snapshot::snapshot(&paths.old_app_dir.join(DB_FILE), &partial).await?;
    std::fs::rename(&partial, paths.new_app_dir.join(DB_FILE)).map_err(|e| {
        let _ = std::fs::remove_file(&partial);
        format!("could not move the imported database into place: {}", e)
    })
}

fn import_everything_else(paths: &ImportPaths) -> ImportReport {
    let mut report = ImportReport {
        imported_at: chrono::Local::now().to_rfc3339(),
        source: paths.old_app_dir.to_string_lossy().to_string(),
        database: true,
        ..Default::default()
    };

    for name in SETTINGS_FILES {
        let from = paths.old_app_dir.join(name);
        if !from.is_file() {
            continue;
        }
        match std::fs::copy(&from, paths.new_app_dir.join(name)) {
            Ok(_) => report.settings_files.push(name.to_string()),
            Err(e) => report.warnings.push(format!("{}: {}", name, e)),
        }
    }

    let prefs = paths.new_app_dir.join("recording_preferences.json");
    if prefs.is_file() {
        if let Err(e) = repoint_default_recordings_folder(
            &prefs,
            &paths.old_default_recordings,
            &paths.new_default_recordings,
        ) {
            report
                .warnings
                .push(format!("recording_preferences.json: {}", e));
        }
    }

    let old_models = paths.old_app_dir.join("models");
    if old_models.is_dir() {
        report.model_files = copy_dir(
            &old_models,
            &paths.new_app_dir.join("models"),
            &mut report.warnings,
        );
    }

    if paths.old_notifications.is_file() && !paths.new_notifications.exists() {
        let copied = paths
            .new_notifications
            .parent()
            .map(std::fs::create_dir_all)
            .unwrap_or(Ok(()))
            .and_then(|_| std::fs::copy(&paths.old_notifications, &paths.new_notifications));
        match copied {
            Ok(_) => report.notifications = true,
            Err(e) => report.warnings.push(format!("notifications.json: {}", e)),
        }
    }

    if paths.old_templates_dir.is_dir() {
        report.templates = copy_dir(
            &paths.old_templates_dir,
            &paths.new_templates_dir,
            &mut report.warnings,
        );
    }

    report
}

/// Recursively copies regular files, never overwriting. Returns how many
/// files were copied; problems are appended to `warnings`. On APFS
/// `std::fs::copy` clones, so multi-gigabyte model files copy instantly and
/// take no extra disk space.
pub(super) fn copy_dir(from: &Path, to: &Path, warnings: &mut Vec<String>) -> usize {
    let mut copied = 0;
    if let Err(e) = std::fs::create_dir_all(to) {
        warnings.push(format!("{}: {}", to.display(), e));
        return 0;
    }
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(e) => {
            warnings.push(format!("{}: {}", from.display(), e));
            return 0;
        }
    };
    for entry in entries.flatten() {
        let source = entry.path();
        let target = to.join(entry.file_name());
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            copied += copy_dir(&source, &target, warnings);
        } else if file_type.is_file() && !target.exists() {
            match std::fs::copy(&source, &target) {
                Ok(_) => copied += 1,
                Err(e) => warnings.push(format!("{}: {}", source.display(), e)),
            }
        }
    }
    copied
}

/// A saved preference that points at upstream's default recordings folder was
/// never a deliberate choice, so move it to our default. Any other (custom)
/// folder is left exactly as it is. Existing recordings are not moved.
fn repoint_default_recordings_folder(
    prefs_file: &Path,
    old_default: &Path,
    new_default: &Path,
) -> Result<bool, String> {
    let text = std::fs::read_to_string(prefs_file).map_err(|e| e.to_string())?;
    let mut json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let old = old_default.to_string_lossy();
    let new = new_default.to_string_lossy();
    if !replace_exact_string(&mut json, &old, &new) {
        return Ok(false);
    }
    let text = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
    std::fs::write(prefs_file, text).map_err(|e| e.to_string())?;
    Ok(true)
}

fn replace_exact_string(value: &mut serde_json::Value, old: &str, new: &str) -> bool {
    let mut changed = false;
    match value {
        serde_json::Value::String(s) if s.trim_end_matches('/') == old => {
            *s = new.to_string();
            changed = true;
        }
        // Every element is visited (no short-circuit) so all matches are replaced.
        serde_json::Value::Array(items) => {
            for item in items {
                changed |= replace_exact_string(item, old, new);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values_mut() {
                changed |= replace_exact_string(item, old, new);
            }
        }
        _ => {}
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::super::sqlite_snapshot::test_support::*;
    use super::*;
    use sqlx::Connection;

    fn paths(root: &Path) -> ImportPaths {
        ImportPaths {
            old_app_dir: root.join("support/com.meetily.ai"),
            new_app_dir: root.join("support/com.stigwart.notewright"),
            old_notifications: root.join("support/meetily-shared/notifications.json"),
            new_notifications: root.join("support/notewright-shared/notifications.json"),
            old_templates_dir: root.join("support/meetily-shared/templates"),
            new_templates_dir: root.join("support/notewright-shared/templates"),
            old_default_recordings: root.join("Movies/meetily-recordings"),
            new_default_recordings: root.join("Movies/Notewright"),
        }
    }

    fn write(path: &Path, contents: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    /// Lists every file under `dir` with its contents, for before/after checks.
    fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    out.extend(tree(&entry.path()));
                } else {
                    out.push((entry.path(), std::fs::read(entry.path()).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    async fn seed_old_install(p: &ImportPaths) {
        std::fs::create_dir_all(&p.old_app_dir).unwrap();
        create_wal_db(
            &p.old_app_dir.join(DB_FILE),
            &["Weekly sync", "Client call"],
        )
        .await
        .close()
        .await
        .unwrap();
        write(
            &p.old_app_dir.join("onboarding-status.json"),
            r#"{"done":true}"#,
        );
        write(
            &p.old_app_dir.join("analytics.json"),
            r#"{"analyticsOptedIn":true}"#,
        );
        write(
            &p.old_app_dir.join("recording_preferences.json"),
            &serde_json::json!({"preferences": {
                "save_folder": p.old_default_recordings.to_string_lossy(),
                "auto_save": true
            }})
            .to_string(),
        );
        write(
            &p.old_app_dir.join("models/parakeet/model.onnx"),
            "parakeet-weights",
        );
        write(
            &p.old_app_dir.join("models/summary/model.gguf"),
            "summary-weights",
        );
        write(&p.old_app_dir.join("logs/app.log"), "old log");
        write(&p.old_notifications, r#"{"enabled":true}"#);
        write(&p.old_templates_dir.join("mine.json"), r#"{"name":"Mine"}"#);
    }

    #[tokio::test]
    async fn fresh_install_without_official_app_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());

        let outcome = run_import(&p).await;

        assert!(matches!(outcome, ImportOutcome::NotNeeded { .. }));
        assert!(!p.new_app_dir.exists(), "nothing should be created");
    }

    #[tokio::test]
    async fn imports_database_settings_models_notifications_and_templates() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        seed_old_install(&p).await;
        let old_before = (
            tree(&p.old_app_dir),
            tree(p.old_notifications.parent().unwrap()),
        );

        let ImportOutcome::Imported(report) = run_import(&p).await else {
            panic!("expected an import");
        };

        assert_eq!(report.warnings, Vec::<String>::new());
        assert_eq!(
            titles(&p.new_app_dir.join(DB_FILE)).await,
            vec!["Weekly sync", "Client call"]
        );
        assert_eq!(
            report.settings_files,
            vec!["onboarding-status.json", "recording_preferences.json"]
        );
        assert_eq!(report.model_files, 2);
        assert_eq!(
            std::fs::read_to_string(p.new_app_dir.join("models/summary/model.gguf")).unwrap(),
            "summary-weights"
        );
        assert!(report.notifications && p.new_notifications.is_file());
        assert_eq!(report.templates, 1);
        assert!(p.new_templates_dir.join("mine.json").is_file());
        // Analytics settings and logs are not carried over.
        assert!(!p.new_app_dir.join("analytics.json").exists());
        assert!(!p.new_app_dir.join("logs").exists());
        assert!(p.new_app_dir.join(MARKER_FILE).is_file());
        // The official app's data is byte-for-byte unchanged.
        assert_eq!(
            old_before,
            (
                tree(&p.old_app_dir),
                tree(p.old_notifications.parent().unwrap())
            )
        );
    }

    #[tokio::test]
    async fn default_recordings_folder_is_repointed_but_a_custom_one_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        seed_old_install(&p).await;
        run_import(&p).await;
        let prefs: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(p.new_app_dir.join("recording_preferences.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            prefs["preferences"]["save_folder"],
            p.new_default_recordings.to_string_lossy().as_ref()
        );
        assert_eq!(prefs["preferences"]["auto_save"], true);

        let custom = dir.path().join("custom.json");
        write(
            &custom,
            r#"{"preferences":{"save_folder":"/Volumes/Big/Calls"}}"#,
        );
        let changed = repoint_default_recordings_folder(
            &custom,
            &p.old_default_recordings,
            &p.new_default_recordings,
        )
        .unwrap();
        assert!(!changed);
        assert_eq!(
            std::fs::read_to_string(&custom).unwrap(),
            r#"{"preferences":{"save_folder":"/Volumes/Big/Calls"}}"#
        );
    }

    #[tokio::test]
    async fn never_runs_twice_and_never_overwrites_an_existing_database() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        seed_old_install(&p).await;
        assert!(matches!(run_import(&p).await, ImportOutcome::Imported(_)));

        // Second launch: marker present.
        assert_eq!(skip_reason(&p), Some("an import was already attempted"));
        assert!(matches!(
            run_import(&p).await,
            ImportOutcome::NotNeeded { .. }
        ));

        // An app that already has its own database (no marker) is left alone.
        let dir2 = tempfile::tempdir().unwrap();
        let p2 = paths(dir2.path());
        seed_old_install(&p2).await;
        std::fs::create_dir_all(&p2.new_app_dir).unwrap();
        create_wal_db(&p2.new_app_dir.join(DB_FILE), &["Mine"])
            .await
            .close()
            .await
            .unwrap();
        assert!(matches!(
            run_import(&p2).await,
            ImportOutcome::NotNeeded { .. }
        ));
        assert_eq!(titles(&p2.new_app_dir.join(DB_FILE)).await, vec!["Mine"]);
    }

    #[tokio::test]
    async fn unreadable_database_fails_cleanly_and_is_not_retried() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        write(
            &p.old_app_dir.join(DB_FILE),
            "this is not a sqlite database",
        );
        write(&p.old_app_dir.join("models/summary/model.gguf"), "weights");

        let outcome = run_import(&p).await;

        assert!(
            matches!(outcome, ImportOutcome::Failed { .. }),
            "{:?}",
            outcome
        );
        assert!(!p.new_app_dir.join(DB_FILE).exists());
        assert!(!p
            .new_app_dir
            .join(format!("{}.importing", DB_FILE))
            .exists());
        assert!(
            !p.new_app_dir.join("models").exists(),
            "nothing else is copied"
        );
        assert!(matches!(
            run_import(&p).await,
            ImportOutcome::NotNeeded { .. }
        ));
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_copied_becomes_a_warning_not_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        seed_old_install(&p).await;
        // A directory where a settings file is expected cannot be copied over.
        std::fs::create_dir_all(p.new_app_dir.join("models")).unwrap();
        write(
            &p.new_app_dir.join("models/parakeet"),
            "a file blocking the folder",
        );

        let ImportOutcome::Imported(report) = run_import(&p).await else {
            panic!("expected an import");
        };

        assert!(report.database);
        assert_eq!(report.model_files, 1, "the summary model still copies");
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    }
}
