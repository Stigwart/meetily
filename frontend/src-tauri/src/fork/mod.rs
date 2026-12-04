//! FORK: code that exists only in the Notewright fork lives under this module so
//! that merges from upstream Meetily stay small. See `docs/fork/`.

pub mod autorecord;
pub mod autosummary;
pub mod calendar;
pub mod commands;
pub mod db_backup;
pub mod export;
pub mod ffmpeg_repair;
pub mod legacy_import;
pub mod notices;
pub mod previous_name;
pub mod recordings;
pub mod retention;
pub mod search;
pub mod speakers;
pub mod sqlite_snapshot;
pub mod templates;
pub mod vocabulary;

use std::path::Path;
use std::sync::OnceLock;

use legacy_import::{ImportOutcome, ImportPaths};

/// Bundle identifier of the official Meetily app, whose data we import once.
pub const UPSTREAM_IDENTIFIER: &str = "com.meetily.ai";

/// Outcome of this launch's import attempt, kept so the UI can show it once.
static IMPORT_OUTCOME: OnceLock<ImportOutcome> = OnceLock::new();

pub fn import_outcome() -> Option<&'static ImportOutcome> {
    IMPORT_OUTCOME.get()
}

/// Runs before the database is opened: one-time import from the official app,
/// then a safety backup if this build is about to apply new migrations.
/// Never panics and never blocks startup on failure.
pub async fn prepare_data_dir(app_data_dir: &Path) {
    // The app's earlier name comes first: its data is newer than Meetily's.
    let mut carry_over_failed = None;
    if let Some(paths) = previous_name::CarryOverPaths::for_app_data_dir(app_data_dir) {
        match previous_name::carry_over(&paths).await {
            Ok(None) => {}
            Ok(Some(warnings)) => {
                log::info!("Carried over data from Meetnote, warnings={:?}", warnings)
            }
            Err(error) => {
                log::error!("Carrying over data from Meetnote failed: {}", error);
                carry_over_failed = Some(error);
            }
        }
    }

    match ImportPaths::for_app_data_dir(app_data_dir) {
        // Never fall back to the older Meetily data when the newer copy failed.
        Some(_) if carry_over_failed.is_some() => {
            let _ = IMPORT_OUTCOME.set(ImportOutcome::Failed {
                error: format!(
                    "Your Meetnote data could not be brought over ({})",
                    carry_over_failed.unwrap_or_default()
                ),
            });
        }
        Some(paths) => {
            let outcome = legacy_import::run_import(&paths).await;
            match &outcome {
                ImportOutcome::NotNeeded { reason } => {
                    log::info!("Legacy import not needed: {}", reason)
                }
                ImportOutcome::Imported(report) => log::info!(
                    "Imported data from the official Meetily app: database={}, settings={:?}, model_files={}, templates={}, warnings={:?}",
                    report.database,
                    report.settings_files,
                    report.model_files,
                    report.templates,
                    report.warnings
                ),
                ImportOutcome::Failed { error } => {
                    log::error!("Import from the official Meetily app failed: {}", error)
                }
            }
            let _ = IMPORT_OUTCOME.set(outcome);
        }
        None => log::warn!("Could not work out legacy import paths; skipping import"),
    }

    let db_path = app_data_dir.join(legacy_import::DB_FILE);
    let latest = db_backup::latest_embedded_migration();
    match db_backup::backup_if_migrations_pending(&db_path, latest).await {
        Ok(Some(path)) => log::info!("Database backed up before migration: {}", path.display()),
        Ok(None) => {}
        Err(e) => log::error!("Database backup before migration failed: {}", e),
    }
}
