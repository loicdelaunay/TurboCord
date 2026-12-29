-- The space taken is added up at each upload, each file once however many messages
-- share it: from the indexes alone, without reading the rows or the pictures.
DROP INDEX attachments_blob;
CREATE INDEX attachments_blob ON attachments(blob, size);
DROP INDEX attachments_user;
CREATE INDEX attachments_user ON attachments(user_id, blob, size);
CREATE INDEX images_size ON images(length(data));

-- Timeouts still running when the member left, given back to those who return.
CREATE TABLE past_timeouts (
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    until INTEGER NOT NULL,
    PRIMARY KEY (guild_id, user_id)
) WITHOUT ROWID;

-- When someone last wrote in a channel in slow mode, or opened a post in such a
-- forum. Their messages do not tell: they can be deleted.
CREATE TABLE last_posts (
    channel_id INTEGER NOT NULL REFERENCES channels ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    at INTEGER NOT NULL,
    PRIMARY KEY (channel_id, user_id)
) WITHOUT ROWID;
