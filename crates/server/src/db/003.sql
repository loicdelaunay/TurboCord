ALTER TABLE guilds ADD COLUMN notifications INTEGER NOT NULL DEFAULT 0;
ALTER TABLE guilds ADD COLUMN verification INTEGER NOT NULL DEFAULT 0;
-- Whether anyone with an account on this server may find it and join.
ALTER TABLE guilds ADD COLUMN listed INTEGER NOT NULL DEFAULT 0;

ALTER TABLE roles ADD COLUMN icon TEXT;
ALTER TABLE roles ADD COLUMN unicode_emoji TEXT;

-- What new threads start with, then what only forums have.
ALTER TABLE channels ADD COLUMN thread_archive_after INTEGER;
ALTER TABLE channels ADD COLUMN thread_slowmode INTEGER NOT NULL DEFAULT 0;
ALTER TABLE channels ADD COLUMN sort_order INTEGER;
ALTER TABLE channels ADD COLUMN layout INTEGER;
ALTER TABLE channels ADD COLUMN default_reaction TEXT;
ALTER TABLE channels ADD COLUMN flags INTEGER NOT NULL DEFAULT 0;

CREATE TABLE stickers (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    tags TEXT NOT NULL,
    format INTEGER NOT NULL
);
CREATE INDEX stickers_guild ON stickers(guild_id);

-- As the message shows them, even once they are deleted.
ALTER TABLE messages ADD COLUMN stickers TEXT;
