//! FORK: consistent copies of a SQLite database, safe even if the database is
//! in WAL mode or another process has it open.

use std::path::Path;

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

/// Writes a consistent snapshot of `source` to `dest` using `VACUUM INTO`.
/// `dest` must not exist. The source is opened read-only and is not modified.
pub async fn snapshot(source: &Path, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Err(format!(
            "snapshot target already exists: {}",
            dest.display()
        ));
    }
    // With no write-ahead log on disk the database was closed cleanly, so it
    // can be read as an immutable file: SQLite then creates no -wal/-shm
    // files next to it and the source folder is left byte-for-byte untouched.
    // If a log exists (the owning app is running or crashed) it must be read.
    let mut wal = source.as_os_str().to_owned();
    wal.push("-wal");
    let has_wal = std::fs::metadata(&wal)
        .map(|m| m.len() > 0)
        .unwrap_or(false);
    let mut conn = SqliteConnectOptions::new()
        .filename(source)
        .read_only(true)
        .immutable(!has_wal)
        .connect()
        .await
        .map_err(|e| format!("could not open {}: {}", source.display(), e))?;

    let target = dest.to_string_lossy().replace('\'', "''");
    let result = sqlx::query(&format!("VACUUM INTO '{}'", target))
        .execute(&mut conn)
        .await
        .map(|_| ())
        .map_err(|e| format!("could not snapshot {}: {}", source.display(), e));
    let _ = conn.close().await;

    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::Path;

    use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
    use sqlx::{ConnectOptions, Connection, SqliteConnection};

    /// Creates a WAL-mode database with one `meetings` row per title and
    /// returns the still-open connection (so the WAL is not checkpointed).
    pub async fn create_wal_db(path: &Path, titles: &[&str]) -> SqliteConnection {
        let mut conn = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .connect()
            .await
            .unwrap();
        sqlx::query("CREATE TABLE meetings (id INTEGER PRIMARY KEY, title TEXT NOT NULL)")
            .execute(&mut conn)
            .await
            .unwrap();
        for title in titles {
            sqlx::query("INSERT INTO meetings (title) VALUES (?)")
                .bind(*title)
                .execute(&mut conn)
                .await
                .unwrap();
        }
        conn
    }

    pub async fn titles(path: &Path) -> Vec<String> {
        let mut conn = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let rows: Vec<(String,)> = sqlx::query_as("SELECT title FROM meetings ORDER BY id")
            .fetch_all(&mut conn)
            .await
            .unwrap();
        let _ = conn.close().await;
        rows.into_iter().map(|r| r.0).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use sqlx::Connection;

    #[tokio::test]
    async fn snapshot_includes_rows_still_in_the_wal_of_an_open_database() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.sqlite");
        let dest = dir.path().join("dest.sqlite");
        // Keep the writer open: rows live in the -wal file, not the main file.
        let writer = create_wal_db(&source, &["Weekly sync", "1:1"]).await;
        assert!(dir.path().join("source.sqlite-wal").exists());

        snapshot(&source, &dest).await.unwrap();

        assert_eq!(titles(&dest).await, vec!["Weekly sync", "1:1"]);
        writer.close().await.unwrap();
    }

    #[tokio::test]
    async fn snapshot_refuses_to_overwrite_and_reports_missing_source() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.sqlite");
        let dest = dir.path().join("dest.sqlite");
        create_wal_db(&source, &["a"]).await.close().await.unwrap();
        std::fs::write(&dest, b"existing").unwrap();

        assert!(snapshot(&source, &dest).await.is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"existing");

        let missing = dir.path().join("missing.sqlite");
        let out = dir.path().join("out.sqlite");
        assert!(snapshot(&missing, &out).await.is_err());
        assert!(!out.exists());
        assert!(
            !missing.exists(),
            "a read-only open must not create the source"
        );
    }
}
