//! FORK: the app was called Meetnote before its first release. On the first
//! launch under the new name its data is carried over once. Like the Meetily
//! import this only ever *copies*; the old folders are left as they are.

use std::path::{Path, PathBuf};

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use super::legacy_import::{copy_dir, DB_FILE};
use super::sqlite_snapshot;

/// Bundle identifier the app had while it was called Meetnote.
pub const PREVIOUS_IDENTIFIER: &str = "com.stigwart.meetnote";
/// Keychain service the calendar secrets were stored under.
pub const PREVIOUS_CALENDAR_SERVICE: &str = "com.stigwart.meetnote.calendar";
/// Written into the new data folder once the carry-over has been done.
pub const MARKER_FILE: &str = "carried-over-from-meetnote.json";

/// Left behind: logs, and analytics settings the fork does not use.
const SKIPPED: [&str; 3] = ["logs", "logs-dev", "analytics.json"];

#[derive(Debug, Clone)]
pub struct CarryOverPaths {
    pub old_app_dir: PathBuf,
    pub new_app_dir: PathBuf,
    pub old_notifications: PathBuf,
    pub new_notifications: PathBuf,
}

impl CarryOverPaths {
    pub fn for_app_data_dir(new_app_dir: &Path) -> Option<Self> {
        let support_dir = new_app_dir.parent()?;
        let config_dir = dirs::config_dir()?;
        Some(Self {
            old_app_dir: support_dir.join(PREVIOUS_IDENTIFIER),
            new_app_dir: new_app_dir.to_path_buf(),
            old_notifications: config_dir.join("meetnote").join("notifications.json"),
            new_notifications: config_dir.join("notewright").join("notifications.json"),
        })
    }
}

/// `Ok(None)`: nothing to do. `Ok(Some(warnings))`: data was carried over.
/// `Err`: the database could not be copied; nothing usable was created.
pub async fn carry_over(paths: &CarryOverPaths) -> Result<Option<Vec<String>>, String> {
    if paths.new_app_dir.join(MARKER_FILE).exists()
        || paths.new_app_dir.join(DB_FILE).exists()
        || !paths.old_app_dir.join(DB_FILE).exists()
    {
        return Ok(None);
    }

    std::fs::create_dir_all(&paths.new_app_dir)
        .map_err(|e| format!("could not create {}: {}", paths.new_app_dir.display(), e))?;
    let partial = paths.new_app_dir.join(format!("{}.importing", DB_FILE));
    if partial.exists() {
        std::fs::remove_file(&partial)
            .map_err(|e| format!("could not clear {}: {}", partial.display(), e))?;
    }
    sqlite_snapshot::snapshot(&paths.old_app_dir.join(DB_FILE), &partial).await?;

    let old = paths.old_app_dir.to_string_lossy().to_string();
    let new = paths.new_app_dir.to_string_lossy().to_string();
    let mut warnings = Vec::new();
    if let Err(e) = repoint_database(&partial, &old, &new).await {
        warnings.push(format!("meeting folders: {}", e));
    }
    std::fs::rename(&partial, paths.new_app_dir.join(DB_FILE)).map_err(|e| {
        let _ = std::fs::remove_file(&partial);
        format!("could not move the database into place: {}", e)
    })?;

    for entry in std::fs::read_dir(&paths.old_app_dir)
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(DB_FILE) || SKIPPED.contains(&name.as_str()) {
            continue;
        }
        let source = entry.path();
        let target = paths.new_app_dir.join(&name);
        if source.is_dir() {
            copy_dir(&source, &target, &mut warnings);
        } else if source.is_file() && !target.exists() {
            // Settings that hold a path inside the old folder are repointed.
            let copied = match std::fs::read_to_string(&source) {
                Ok(text) if name.ends_with(".json") && text.contains(&old) => {
                    std::fs::write(&target, text.replace(&old, &new))
                }
                _ => std::fs::copy(&source, &target).map(|_| ()),
            };
            if let Err(e) = copied {
                warnings.push(format!("{}: {}", name, e));
            }
        }
    }

    if paths.old_notifications.is_file() && !paths.new_notifications.exists() {
        let copied = paths
            .new_notifications
            .parent()
            .map(std::fs::create_dir_all)
            .unwrap_or(Ok(()))
            .and_then(|_| std::fs::copy(&paths.old_notifications, &paths.new_notifications));
        if let Err(e) = copied {
            warnings.push(format!("notifications.json: {}", e));
        }
    }

    let marker = serde_json::json!({
        "carried_over_at": chrono::Local::now().to_rfc3339(),
        "source": old,
        "warnings": warnings,
    });
    if let Err(e) = std::fs::write(paths.new_app_dir.join(MARKER_FILE), marker.to_string()) {
        log::error!("Could not write the carry-over marker: {}", e);
    }
    Ok(Some(warnings))
}

/// Meetings still waiting in the old working folder are pointed at the copy.
async fn repoint_database(db: &Path, old: &str, new: &str) -> Result<(), String> {
    let mut conn = SqliteConnectOptions::new()
        .filename(db)
        .connect()
        .await
        .map_err(|e| e.to_string())?;
    let result = sqlx::query(
        "UPDATE meetings SET folder_path = ?2 || substr(folder_path, length(?1) + 1) \
         WHERE substr(folder_path, 1, length(?1)) = ?1",
    )
    .bind(old)
    .bind(new)
    .execute(&mut conn)
    .await
    .map(|_| ())
    .map_err(|e| e.to_string());
    let _ = conn.close().await;
    result
}

#[cfg(test)]
mod tests {
    use super::super::sqlite_snapshot::test_support::*;
    use super::*;

    fn paths(root: &Path) -> CarryOverPaths {
        CarryOverPaths {
            old_app_dir: root.join("support/com.stigwart.meetnote"),
            new_app_dir: root.join("support/com.stigwart.notewright"),
            old_notifications: root.join("config/meetnote/notifications.json"),
            new_notifications: root.join("config/notewright/notifications.json"),
        }
    }

    fn write(path: &Path, contents: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    async fn seed(p: &CarryOverPaths) {
        std::fs::create_dir_all(&p.old_app_dir).unwrap();
        let mut conn = create_wal_db(
            &p.old_app_dir.join(DB_FILE),
            &["Weekly sync", "Client call"],
        )
        .await;
        sqlx::query("ALTER TABLE meetings ADD COLUMN folder_path TEXT")
            .execute(&mut conn)
            .await
            .unwrap();
        sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = 1")
            .bind(format!(
                "{}/recordings/Weekly sync",
                p.old_app_dir.display()
            ))
            .execute(&mut conn)
            .await
            .unwrap();
        sqlx::query("UPDATE meetings SET folder_path = '/Users/me/Documents/Meetings/Client call' WHERE id = 2")
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
        write(
            &p.old_app_dir.join("export_settings.json"),
            &format!("{{\"working\":\"{}/recordings\"}}", p.old_app_dir.display()),
        );
        write(
            &p.old_app_dir.join("vocabulary.json"),
            "{\"terms\":[\"Stigwart\"]}",
        );
        write(&p.old_app_dir.join("models/parakeet/model.onnx"), "model");
        write(
            &p.old_app_dir.join("recordings/Weekly sync/audio.mp4"),
            "audio",
        );
        write(&p.old_app_dir.join("logs/app.log"), "log");
        write(&p.old_app_dir.join("analytics.json"), "{}");
        write(&p.old_notifications, "{\"on\":true}");
    }

    async fn folder_paths(db: &Path) -> Vec<String> {
        let mut conn = SqliteConnectOptions::new()
            .filename(db)
            .connect()
            .await
            .unwrap();
        let rows: Vec<(String,)> = sqlx::query_as("SELECT folder_path FROM meetings ORDER BY id")
            .fetch_all(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
        rows.into_iter().map(|r| r.0).collect()
    }

    #[tokio::test]
    async fn nothing_happens_without_a_meetnote_database() {
        let tmp = tempfile::tempdir().unwrap();
        let p = paths(tmp.path());
        assert_eq!(carry_over(&p).await, Ok(None));
        assert!(!p.new_app_dir.exists());
    }

    #[tokio::test]
    async fn carries_over_database_settings_models_and_waiting_recordings() {
        let tmp = tempfile::tempdir().unwrap();
        let p = paths(tmp.path());
        seed(&p).await;

        assert_eq!(carry_over(&p).await, Ok(Some(vec![])));

        let new = &p.new_app_dir;
        assert_eq!(
            titles(&new.join(DB_FILE)).await,
            vec!["Weekly sync", "Client call"]
        );
        assert_eq!(
            folder_paths(&new.join(DB_FILE)).await,
            vec![
                format!("{}/recordings/Weekly sync", new.display()),
                "/Users/me/Documents/Meetings/Client call".to_string(),
            ]
        );
        assert_eq!(
            std::fs::read_to_string(new.join("export_settings.json")).unwrap(),
            format!("{{\"working\":\"{}/recordings\"}}", new.display())
        );
        assert!(new.join("vocabulary.json").is_file());
        assert!(new.join("models/parakeet/model.onnx").is_file());
        assert!(new.join("recordings/Weekly sync/audio.mp4").is_file());
        assert!(p.new_notifications.is_file());
        assert!(!new.join("logs").exists());
        assert!(!new.join("analytics.json").exists());
        assert!(new.join(MARKER_FILE).is_file());

        // The old folder is untouched.
        assert_eq!(
            folder_paths(&p.old_app_dir.join(DB_FILE)).await[0],
            format!("{}/recordings/Weekly sync", p.old_app_dir.display())
        );
        assert!(p
            .old_app_dir
            .join("recordings/Weekly sync/audio.mp4")
            .is_file());
    }

    #[tokio::test]
    async fn never_runs_twice_and_never_replaces_an_existing_database() {
        let tmp = tempfile::tempdir().unwrap();
        let p = paths(tmp.path());
        seed(&p).await;
        assert!(carry_over(&p).await.unwrap().is_some());
        assert_eq!(carry_over(&p).await, Ok(None));

        let other = paths(&tmp.path().join("second"));
        seed(&other).await;
        std::fs::create_dir_all(&other.new_app_dir).unwrap();
        create_wal_db(&other.new_app_dir.join(DB_FILE), &["Mine"])
            .await
            .close()
            .await
            .unwrap();
        assert_eq!(carry_over(&other).await, Ok(None));
        assert_eq!(titles(&other.new_app_dir.join(DB_FILE)).await, vec!["Mine"]);
    }

    #[tokio::test]
    async fn an_unreadable_database_fails_without_leaving_one_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let p = paths(tmp.path());
        write(&p.old_app_dir.join(DB_FILE), "not a database");
        assert!(carry_over(&p).await.is_err());
        assert!(!p.new_app_dir.join(DB_FILE).exists());
    }
}
