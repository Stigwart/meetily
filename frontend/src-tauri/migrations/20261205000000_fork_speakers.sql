-- FORK: F8 "Me vs Them". 1 when the meeting's audio file has the microphone
-- on the left channel and system audio on the right (so it can be
-- re-transcribed with speaker labels).
ALTER TABLE fork_meeting_meta ADD COLUMN split_channels INTEGER NOT NULL DEFAULT 0;
