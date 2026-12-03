//! FORK: back up the database before a build applies new migrations.

use std::path::{Path, PathBuf};

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use super::sqlite_snapshot;

pub const BACKUP_DIR: &str = "backups";
/// How many pre-migration backups to keep.
pub const KEEP_BACKUPS: usize = 5;

/// Highest migration version compiled into this build.
pub fn latest_embedded_migration() -> i64 {
    sqlx::migrate!("./migrations")
        .iter()
        .map(|m| m.version)
        .max()
        .unwrap_or(0)
}

/// Highest migration version already applied to the database, or `None` if
/// the migrations table does not exist yet.
async fn applied_migration(db_path: &Path) -> Result<Option<i64>, String> {
    let mut conn = SqliteConnectOptions::new()
        .filename(db_path)
        .read_only(true)
        .connect()
        .await
        .map_err(|e| format!("could not open {}: {}", db_path.display(), e))?;
    let has_table: Option<(i64,)> = sqlx::query_as(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations'",
    )
    .fetch_optional(&mut conn)
    .await
    .map_err(|e| e.to_string())?;
    let result = if has_table.is_some() {
        let row: (Option<i64>,) = sqlx::query_as("SELECT MAX(version) FROM _sqlx_migrations")
            .fetch_one(&mut conn)
            .await
            .map_err(|e| e.to_string())?;
        row.0
    } else {
        None
    };
    let _ = conn.close().await;
    Ok(result)
}

/// If the database exists and is behind `latest_migration`, writes a snapshot
/// to `<dir>/backups/` and returns its path. Old backups beyond
/// [`KEEP_BACKUPS`] are removed.
pub async fn backup_if_migrations_pending(
    db_path: &Path,
    latest_migration: i64,
) -> Result<Option<PathBuf>, String> {
    if !db_path.exists() {
        return Ok(None);
    }
    let applied = applied_migration(db_path).await?;
    if applied.is_some_and(|v| v >= latest_migration) {
        return Ok(None);
    }

    let dir = db_path
        .parent()
        .ok_or_else(|| "database has no parent directory".to_string())?
        .join(BACKUP_DIR);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {}", dir.display(), e))?;

    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let dest = dir.join(format!(
        "meeting_minutes-before-{}-{}.sqlite",
        latest_migration, stamp
    ));
    sqlite_snapshot::snapshot(db_path, &dest).await?;
    prune(&dir, KEEP_BACKUPS);
    Ok(Some(dest))
}

/// Keeps the newest `keep` backups (names sort by time within a migration and
/// we order by modified time to be safe across migrations).
fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut backups: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with("meeting_minutes-before-") && name.ends_with(".sqlite")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    backups.sort();
    let excess = backups.len().saturating_sub(keep);
    for (_, path) in backups.into_iter().take(excess) {
        if let Err(e) = std::fs::remove_file(&path) {
            log::warn!("Could not remove old backup {}: {}", path.display(), e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sqlite_snapshot::test_support::*;
    use super::*;
    use sqlx::Connection;

    async fn db_with_migration(path: &Path, version: Option<i64>) {
        let mut conn = create_wal_db(path, &["Kept meeting"]).await;
        if let Some(v) = version {
            sqlx::query("CREATE TABLE _sqlx_migrations (version BIGINT PRIMARY KEY)")
                .execute(&mut conn)
                .await
                .unwrap();
            sqlx::query("INSERT INTO _sqlx_migrations (version) VALUES (?)")
                .bind(v)
                .execute(&mut conn)
                .await
                .unwrap();
        }
        conn.close().await.unwrap();
    }

    #[tokio::test]
    async fn no_backup_when_database_missing_or_up_to_date() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("meeting_minutes.sqlite");
        assert_eq!(backup_if_migrations_pending(&db, 10).await.unwrap(), None);

        db_with_migration(&db, Some(10)).await;
        assert_eq!(backup_if_migrations_pending(&db, 10).await.unwrap(), None);
        assert!(!dir.path().join(BACKUP_DIR).exists());
    }

    #[tokio::test]
    async fn backs_up_when_behind_or_never_migrated() {
        for applied in [Some(9), None] {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("meeting_minutes.sqlite");
            db_with_migration(&db, applied).await;

            let backup = backup_if_migrations_pending(&db, 10)
                .await
                .unwrap()
                .expect("a backup should be written");

            assert!(backup.starts_with(dir.path().join(BACKUP_DIR)));
            assert_eq!(titles(&backup).await, vec!["Kept meeting"]);
            assert_eq!(
                titles(&db).await,
                vec!["Kept meeting"],
                "original untouched"
            );
        }
    }

    #[test]
    fn prune_keeps_only_the_newest_backups() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..7 {
            let path = dir
                .path()
                .join(format!("meeting_minutes-before-1-{}.sqlite", i));
            std::fs::write(&path, b"x").unwrap();
            let mtime =
                std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000 + i);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        }
        std::fs::write(dir.path().join("unrelated.txt"), b"keep").unwrap();

        prune(dir.path(), 5);

        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec![
                "meeting_minutes-before-1-2.sqlite",
                "meeting_minutes-before-1-3.sqlite",
                "meeting_minutes-before-1-4.sqlite",
                "meeting_minutes-before-1-5.sqlite",
                "meeting_minutes-before-1-6.sqlite",
                "unrelated.txt"
            ]
        );
    }

    #[test]
    fn this_build_embeds_migrations() {
        assert!(latest_embedded_migration() > 0);
    }
}
