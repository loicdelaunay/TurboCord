-- 0 for an ordinary account, 1 when an administrator disabled it, 2 once it was
-- deleted: its row stays for the messages it wrote.
ALTER TABLE users ADD COLUMN state INTEGER NOT NULL DEFAULT 0;

-- The secret shared with an authenticator application, and the last period of
-- time whose code was used: each one works once.
ALTER TABLE users ADD COLUMN totp BLOB;
ALTER TABLE users ADD COLUMN totp_step INTEGER NOT NULL DEFAULT 0;

CREATE TABLE backup_codes (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    hash BLOB NOT NULL,
    PRIMARY KEY (user_id, hash)
) WITHOUT ROWID;

ALTER TABLE members ADD COLUMN avatar TEXT;
ALTER TABLE recipients ADD COLUMN nick TEXT;

CREATE TABLE audit_log (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    user_id INTEGER,
    action INTEGER NOT NULL,
    target_id INTEGER,
    reason TEXT,
    changes TEXT,
    options TEXT
);
CREATE INDEX audit_log_guild ON audit_log(guild_id, id);

-- Unlike the token of a login, that of a webhook is kept: it is shown again to
-- those who manage it.
CREATE TABLE webhooks (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    channel_id INTEGER NOT NULL REFERENCES channels ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users,
    name TEXT NOT NULL,
    avatar TEXT,
    token TEXT NOT NULL
);
CREATE INDEX webhooks_channel ON webhooks(channel_id);
CREATE INDEX webhooks_guild ON webhooks(guild_id);

-- A message of a webhook has the creator of the webhook as its author, but shows
-- this name instead.
ALTER TABLE messages ADD COLUMN webhook_id INTEGER;
ALTER TABLE messages ADD COLUMN webhook_name TEXT;
ALTER TABLE messages ADD COLUMN embeds TEXT;

CREATE TABLE scheduled_events (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    creator_id INTEGER NOT NULL REFERENCES users,
    name TEXT NOT NULL,
    description TEXT,
    location TEXT NOT NULL,
    start_at INTEGER NOT NULL,
    end_at INTEGER NOT NULL,
    status INTEGER NOT NULL DEFAULT 1,
    image TEXT
);
CREATE INDEX scheduled_events_guild ON scheduled_events(guild_id);

CREATE TABLE event_users (
    event_id INTEGER NOT NULL REFERENCES scheduled_events ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    PRIMARY KEY (event_id, user_id)
) WITHOUT ROWID;
CREATE INDEX event_users_user ON event_users(user_id);
