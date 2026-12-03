-- FORK: F6 full-text search and F7 audio clean-up.

-- Finding one meeting's transcript lines should not scan the whole table.
CREATE INDEX IF NOT EXISTS idx_fork_transcripts_meeting ON transcripts (meeting_id);

-- One searchable document per meeting. fork_search.rowid = fork_search_docs.id.
CREATE TABLE fork_search_docs (
    id          INTEGER PRIMARY KEY,
    meeting_id  TEXT NOT NULL UNIQUE,
    -- Recording start, UTC, "YYYY-MM-DDTHH:MM:SSZ" (sorts and compares as text).
    started_at  TEXT NOT NULL,
    -- zoom | google-meet | slack-huddle | manual | import
    source      TEXT NOT NULL,
    has_summary INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_fork_search_docs_started ON fork_search_docs (started_at);

CREATE VIRTUAL TABLE fork_search USING fts5(
    title, attendees, summary, transcript,
    tokenize = 'unicode61 remove_diacritics 2',
    prefix = '2 3'
);

-- Meetings whose document is out of date. The triggers below only add a row
-- here (cheap); the app rebuilds those documents before it searches.
CREATE TABLE fork_search_dirty (meeting_id TEXT PRIMARY KEY);
INSERT INTO fork_search_dirty (meeting_id) SELECT id FROM meetings;

CREATE TRIGGER fork_search_meeting_ai AFTER INSERT ON meetings BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.id);
END;
CREATE TRIGGER fork_search_meeting_au AFTER UPDATE OF title ON meetings BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.id);
END;
CREATE TRIGGER fork_search_meeting_ad AFTER DELETE ON meetings BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (old.id);
END;

CREATE TRIGGER fork_search_transcript_ai AFTER INSERT ON transcripts BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.meeting_id);
END;
CREATE TRIGGER fork_search_transcript_au AFTER UPDATE OF transcript, meeting_id ON transcripts BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.meeting_id);
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (old.meeting_id);
END;
CREATE TRIGGER fork_search_transcript_ad AFTER DELETE ON transcripts BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (old.meeting_id);
END;

CREATE TRIGGER fork_search_summary_ai AFTER INSERT ON summary_processes BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.meeting_id);
END;
CREATE TRIGGER fork_search_summary_au AFTER UPDATE OF result, status ON summary_processes BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.meeting_id);
END;
CREATE TRIGGER fork_search_summary_ad AFTER DELETE ON summary_processes BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (old.meeting_id);
END;

CREATE TRIGGER fork_search_calendar_ai AFTER INSERT ON fork_meeting_calendar BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.meeting_id);
END;
CREATE TRIGGER fork_search_calendar_au AFTER UPDATE OF status, event_json ON fork_meeting_calendar BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.meeting_id);
END;
CREATE TRIGGER fork_search_calendar_ad AFTER DELETE ON fork_meeting_calendar BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (old.meeting_id);
END;

-- Only when the value really changes: the app re-saves these facts often.
CREATE TRIGGER fork_search_meta_au AFTER UPDATE OF source, started_at ON fork_meeting_meta
WHEN old.source IS NOT new.source OR old.started_at IS NOT new.started_at BEGIN
    INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (new.meeting_id);
END;

-- F7: when the audio file was removed by the clean-up, and the setting then.
ALTER TABLE fork_meeting_meta ADD COLUMN audio_removed_at TEXT;
ALTER TABLE fork_meeting_meta ADD COLUMN audio_removed_days INTEGER;
