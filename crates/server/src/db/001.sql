-- Identifiers are snowflakes stored as signed 64-bit integers; dates that are
-- not implied by an identifier are milliseconds since the Unix epoch.

CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    global_name TEXT,
    email TEXT UNIQUE COLLATE NOCASE,
    password TEXT NOT NULL,
    admin INTEGER NOT NULL DEFAULT 0,
    avatar TEXT,
    banner TEXT,
    accent_color INTEGER,
    bio TEXT NOT NULL DEFAULT '',
    pronouns TEXT NOT NULL DEFAULT ''
);

-- Login sessions. Only a hash of the token is kept.
CREATE TABLE sessions (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    token BLOB NOT NULL UNIQUE,
    client TEXT NOT NULL,
    last_used INTEGER NOT NULL
);
CREATE INDEX sessions_user ON sessions(user_id);

CREATE TABLE guilds (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    icon TEXT,
    banner TEXT,
    description TEXT,
    owner_id INTEGER NOT NULL REFERENCES users,
    system_channel_id INTEGER,
    rules_channel_id INTEGER
);
CREATE INDEX guilds_owner ON guilds(owner_id);

-- Invitations to create an account on this server.
CREATE TABLE instance_invites (
    code TEXT PRIMARY KEY,
    guild_id INTEGER REFERENCES guilds ON DELETE SET NULL,
    max_uses INTEGER NOT NULL,
    uses INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    expires_at INTEGER
) WITHOUT ROWID;

CREATE TABLE roles (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    name TEXT NOT NULL,
    color INTEGER NOT NULL DEFAULT 0,
    hoist INTEGER NOT NULL DEFAULT 0,
    position INTEGER NOT NULL DEFAULT 0,
    permissions INTEGER NOT NULL DEFAULT 0,
    mentionable INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX roles_guild ON roles(guild_id);

CREATE TABLE members (
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    nick TEXT,
    joined_at INTEGER NOT NULL,
    timeout_until INTEGER,
    PRIMARY KEY (guild_id, user_id)
) WITHOUT ROWID;
CREATE INDEX members_user ON members(user_id);

CREATE TABLE member_roles (
    guild_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL,
    role_id INTEGER NOT NULL REFERENCES roles ON DELETE CASCADE,
    PRIMARY KEY (guild_id, user_id, role_id),
    FOREIGN KEY (guild_id, user_id) REFERENCES members ON DELETE CASCADE
) WITHOUT ROWID;
CREATE INDEX member_roles_role ON member_roles(role_id);

CREATE TABLE bans (
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    reason TEXT,
    PRIMARY KEY (guild_id, user_id)
) WITHOUT ROWID;

-- Guild channels, threads (their parent is a channel) and conversations.
CREATE TABLE channels (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER REFERENCES guilds ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    name TEXT,
    topic TEXT,
    parent_id INTEGER REFERENCES channels ON DELETE CASCADE,
    position INTEGER NOT NULL DEFAULT 0,
    nsfw INTEGER NOT NULL DEFAULT 0,
    slowmode INTEGER NOT NULL DEFAULT 0,
    last_message_id INTEGER,
    last_pin INTEGER,
    icon TEXT,
    owner_id INTEGER,
    message_count INTEGER NOT NULL DEFAULT 0,
    available_tags TEXT,
    applied_tags TEXT,
    archived INTEGER NOT NULL DEFAULT 0,
    locked INTEGER NOT NULL DEFAULT 0,
    archive_after INTEGER,
    archive_changed INTEGER
);
CREATE INDEX channels_guild ON channels(guild_id);
CREATE INDEX channels_parent ON channels(parent_id);

CREATE TABLE overwrites (
    channel_id INTEGER NOT NULL REFERENCES channels ON DELETE CASCADE,
    target_id INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    allow INTEGER NOT NULL,
    deny INTEGER NOT NULL,
    PRIMARY KEY (channel_id, target_id)
) WITHOUT ROWID;

-- Members of a direct or group conversation. `closed` hides it from the list
-- until the next message.
CREATE TABLE recipients (
    channel_id INTEGER NOT NULL REFERENCES channels ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    closed INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (channel_id, user_id)
) WITHOUT ROWID;
CREATE INDEX recipients_user ON recipients(user_id);

CREATE TABLE thread_members (
    channel_id INTEGER NOT NULL REFERENCES channels ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    joined_at INTEGER NOT NULL,
    PRIMARY KEY (channel_id, user_id)
) WITHOUT ROWID;
CREATE INDEX thread_members_user ON thread_members(user_id);

CREATE TABLE invites (
    code TEXT PRIMARY KEY,
    channel_id INTEGER NOT NULL REFERENCES channels ON DELETE CASCADE,
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    inviter_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    max_age INTEGER NOT NULL,
    max_uses INTEGER NOT NULL,
    uses INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
CREATE INDEX invites_guild ON invites(guild_id);

CREATE TABLE messages (
    id INTEGER PRIMARY KEY,
    channel_id INTEGER NOT NULL REFERENCES channels ON DELETE CASCADE,
    author_id INTEGER NOT NULL REFERENCES users,
    kind INTEGER NOT NULL,
    content TEXT NOT NULL,
    flags INTEGER NOT NULL DEFAULT 0,
    edited_at INTEGER,
    pinned_at INTEGER,
    mention_everyone INTEGER NOT NULL DEFAULT 0,
    mentions TEXT,
    mention_roles TEXT,
    ref_kind INTEGER,
    ref_message INTEGER,
    ref_channel INTEGER,
    ref_guild INTEGER,
    snapshot TEXT,
    poll TEXT
);
CREATE INDEX messages_channel ON messages(channel_id, id);
CREATE INDEX messages_pinned ON messages(channel_id, pinned_at) WHERE pinned_at IS NOT NULL;
CREATE INDEX messages_author ON messages(author_id, channel_id, id);

CREATE VIRTUAL TABLE messages_fts USING fts5(
    content, content='messages', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER messages_insert AFTER INSERT ON messages WHEN new.content <> '' BEGIN
    INSERT INTO messages_fts(rowid, content) VALUES (new.id, new.content);
END;
CREATE TRIGGER messages_delete AFTER DELETE ON messages WHEN old.content <> '' BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, content) VALUES ('delete', old.id, old.content);
END;
-- One trigger: the order between two of them is not defined, and the words the
-- edit keeps would be lost if the old text were removed last.
CREATE TRIGGER messages_edit AFTER UPDATE OF content ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, content) SELECT 'delete', old.id, old.content WHERE old.content <> '';
    INSERT INTO messages_fts(rowid, content) SELECT new.id, new.content WHERE new.content <> '';
END;

-- `id` is random rather than a snowflake: it is what makes a link unguessable.
-- `blob` names the file on disk; a forwarded copy shares it.
CREATE TABLE attachments (
    id INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE,
    channel_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    blob TEXT NOT NULL,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    width INTEGER,
    height INTEGER,
    description TEXT,
    duration REAL,
    waveform TEXT
);
CREATE INDEX attachments_message ON attachments(message_id);
CREATE INDEX attachments_blob ON attachments(blob);
CREATE INDEX attachments_user ON attachments(user_id, size);

-- Files announced or received, not yet part of a message.
CREATE TABLE uploads (
    blob TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    filename TEXT NOT NULL,
    size INTEGER NOT NULL,
    stored INTEGER NOT NULL DEFAULT 0,
    width INTEGER,
    height INTEGER,
    created_at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX uploads_user ON uploads(user_id);

CREATE TABLE reactions (
    message_id INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE,
    emoji TEXT NOT NULL,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    emoji_name TEXT NOT NULL,
    animated INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (message_id, emoji, user_id)
) WITHOUT ROWID;

CREATE TABLE poll_votes (
    message_id INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE,
    answer_id INTEGER NOT NULL,
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    PRIMARY KEY (message_id, answer_id, user_id)
) WITHOUT ROWID;

CREATE TABLE emojis (
    id INTEGER PRIMARY KEY,
    guild_id INTEGER NOT NULL REFERENCES guilds ON DELETE CASCADE,
    name TEXT NOT NULL,
    animated INTEGER NOT NULL
);
CREATE INDEX emojis_guild ON emojis(guild_id);

-- Avatars, icons, banners and emojis: small, so kept here to be saved and
-- replaced together with what refers to them.
CREATE TABLE images (
    owner_id INTEGER NOT NULL,
    hash TEXT NOT NULL,
    mime TEXT NOT NULL,
    data BLOB NOT NULL,
    PRIMARY KEY (owner_id, hash)
);

CREATE TABLE relationships (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    other_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    nickname TEXT,
    since INTEGER NOT NULL,
    PRIMARY KEY (user_id, other_id)
) WITHOUT ROWID;

CREATE TABLE notes (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    other_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    note TEXT NOT NULL,
    PRIMARY KEY (user_id, other_id)
) WITHOUT ROWID;

CREATE TABLE read_states (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    channel_id INTEGER NOT NULL REFERENCES channels ON DELETE CASCADE,
    last_message_id INTEGER NOT NULL,
    mention_count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, channel_id)
) WITHOUT ROWID;
CREATE INDEX read_states_channel ON read_states(channel_id);

-- `guild_id` is 0 for direct messages.
CREATE TABLE notification_settings (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    guild_id INTEGER NOT NULL,
    settings TEXT NOT NULL,
    PRIMARY KEY (user_id, guild_id)
) WITHOUT ROWID;

-- Client preferences, opaque to the server. Kind 0 is JSON, the others protobuf.
CREATE TABLE settings_proto (
    user_id INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    data BLOB NOT NULL,
    PRIMARY KEY (user_id, kind)
) WITHOUT ROWID;
