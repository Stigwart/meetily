//! FORK: Tauri commands that exist only in the fork.

use super::legacy_import::ImportOutcome;

/// What happened to the one-time import on this launch, for the UI to show.
/// `None` when no import was attempted this launch.
#[tauri::command]
pub fn fork_import_outcome() -> Option<ImportOutcome> {
    match super::import_outcome() {
        Some(ImportOutcome::NotNeeded { .. }) | None => None,
        Some(outcome) => Some(outcome.clone()),
    }
}
