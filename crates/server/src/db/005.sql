-- Voice channels. NULL is the usual bitrate, 0 no limit of people.
ALTER TABLE channels ADD COLUMN bitrate INTEGER;
ALTER TABLE channels ADD COLUMN user_limit INTEGER NOT NULL DEFAULT 0;

-- Decided by a moderator, until another one undoes it.
ALTER TABLE members ADD COLUMN mute INTEGER NOT NULL DEFAULT 0;
ALTER TABLE members ADD COLUMN deaf INTEGER NOT NULL DEFAULT 0;

-- Video (1 << 9) and voice activity (1 << 25) are for everyone in new guilds. They meant
-- nothing until now: nobody took them away on purpose.
UPDATE roles SET permissions = permissions | 512 | 33554432 WHERE id = guild_id;
