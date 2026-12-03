-- FORK: which on-disk layout a meeting's files use.
-- 1 = recording folder plus a separate export (Phases 1-3).
-- 2 = one folder per meeting: "<ddmmyy hhmm Title>/{raw/, transcript.md, summary.md}".
ALTER TABLE fork_meeting_meta ADD COLUMN layout INTEGER NOT NULL DEFAULT 1;
