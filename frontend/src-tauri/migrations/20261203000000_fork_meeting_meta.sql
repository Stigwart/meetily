-- FORK: per-meeting facts the fork needs that upstream does not store.
-- Purely additive. Deliberately has no foreign key to `meetings`, so the row
-- (and the export paths in it) survives when a meeting is deleted.
CREATE TABLE IF NOT EXISTS fork_meeting_meta (
    meeting_id        TEXT PRIMARY KEY,
    -- zoom | google-meet | slack-huddle | manual | import
    source            TEXT,
    auto_recorded     INTEGER NOT NULL DEFAULT 0,
    -- Real recording start/end (RFC 3339, UTC). meetings.created_at is the
    -- time the row was saved, which is after the recording ended.
    started_at        TEXT,
    ended_at          TEXT,
    duration_seconds  REAL,
    template_id       TEXT,
    summary_model     TEXT,
    language          TEXT,
    -- Export state: none | scheduled | queued | exported | failed
    export_status     TEXT NOT NULL DEFAULT 'none',
    -- "YYYY-MM-DD HHmm - Title", fixed at the first export so paths never change.
    export_base_name  TEXT,
    -- The last line written to meetings.jsonl for this meeting (JSON).
    export_index_line TEXT,
    export_error      TEXT,
    exported_at       TEXT,
    deleted_at        TEXT,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_fork_meeting_meta_export_status ON fork_meeting_meta (export_status);
