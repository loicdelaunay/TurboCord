-- Silence decided by a moderator waits for the return of those who left, like a timeout.
ALTER TABLE past_timeouts RENAME TO past_members;
ALTER TABLE past_members ADD COLUMN mute INTEGER NOT NULL DEFAULT 0;
ALTER TABLE past_members ADD COLUMN deaf INTEGER NOT NULL DEFAULT 0;
