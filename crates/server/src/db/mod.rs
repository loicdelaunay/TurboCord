//! SQLite access: one writer, a few readers, schema migrations.

use anyhow::{Context, Result, bail};
use parking_lot::{Condvar, Mutex, MutexGuard};
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
    functions::FunctionFlags,
};
use std::{
    ops::Deref,
    path::{Path, PathBuf},
    time::Duration,
};

/// Applied in order; `user_version` counts those already applied.
const MIGRATIONS: &[&str] = &[
    include_str!("001.sql"),
    include_str!("002.sql"),
    include_str!("003.sql"),
    include_str!("004.sql"),
    include_str!("005.sql"),
    include_str!("006.sql"),
    include_str!("007.sql"),
    include_str!("008.sql"),
];
const READERS: usize = 3;

pub struct Db {
    path: PathBuf,
    writer: Mutex<Connection>,
    idle: Mutex<Vec<Connection>>,
    returned: Condvar,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let mut writer = connect(path, OpenFlags::default())?;
        migrate(&mut writer)?;
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let idle = (0..READERS).map(|_| connect(path, flags)).collect::<Result<_>>()?;
        Ok(Self { path: path.to_owned(), writer: Mutex::new(writer), idle: Mutex::new(idle), returned: Condvar::new() })
    }

    /// The only connection that writes. Holding it orders everything that
    /// follows from a change, events included.
    pub fn writer(&self) -> MutexGuard<'_, Connection> {
        self.writer.lock()
    }

    /// Blocks while every reader is taken: only call it off the async threads.
    pub fn reader(&self) -> Reader<'_> {
        let mut idle = self.idle.lock();
        loop {
            if let Some(conn) = idle.pop() {
                return Reader { db: self, conn: Some(conn) };
            }
            self.returned.wait(&mut idle);
        }
    }

    /// Writes a consistent copy of the database while the server may be running.
    pub fn snapshot(&self, dest: &Path) -> Result<()> {
        let mut out = Connection::open(dest)?;
        let source = self.reader();
        let context = || format!("cannot copy {}", self.path.display());
        // All in one step: between two, a change made by the server would start the
        // copy over, for ever on a busy one. Nobody waits for it meanwhile.
        match Backup::new(&source, &mut out)?.step(-1).with_context(context)? {
            StepResult::Done => Ok(()),
            unfinished => bail!("{}: {unfinished:?}", context()),
        }
    }
}

pub struct Reader<'a> {
    db: &'a Db,
    conn: Option<Connection>,
}

impl Deref for Reader<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn.as_ref().expect("held until dropped")
    }
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        self.db.idle.lock().extend(self.conn.take());
        self.db.returned.notify_one();
    }
}

fn connect(path: &Path, flags: OpenFlags) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, flags)
        .with_context(|| format!("cannot open the database {}", path.display()))?;
    conn.busy_timeout(Duration::from_secs(10))?;
    // NORMAL is safe in WAL mode: a power cut can lose the last instants, never corrupt.
    conn.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;
         PRAGMA cache_size = -1024; PRAGMA temp_store = MEMORY; PRAGMA trusted_schema = OFF;",
    )?;
    // The `lower` of SQLite only knows ASCII. For queries only: the schema must remain
    // readable without it.
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_DIRECTONLY;
    conn.create_scalar_function("fold", 1, flags, |cx| {
        Ok(cx.get::<Option<String>>(0)?.map(|text| turbocord_model::text::folded(&text)))
    })?;
    conn.set_prepared_statement_cache_capacity(128);
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let done = version as usize;
    if done > MIGRATIONS.len() {
        bail!("the database was written by a newer version of turbocord-server (schema {version})");
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(done) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql).with_context(|| format!("migration {} failed", i + 1))?;
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_survives_the_second_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(MIGRATIONS[0]).unwrap();
        old.execute_batch(
            "PRAGMA user_version = 1; INSERT INTO users (id, username, password) VALUES (1, 'ana', 'x');
             INSERT INTO channels (id, kind) VALUES (2, 1);
             INSERT INTO messages (id, channel_id, author_id, kind, content) VALUES (3, 2, 1, 0, 'hello');",
        )
        .unwrap();
        drop(old);
        let db = Db::open(&path).unwrap();
        let (state, webhook): (u8, Option<i64>) = db
            .reader()
            .query_row("SELECT u.state, m.webhook_id FROM messages m JOIN users u ON u.id = author_id", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((state, webhook), (0, None));
    }

    #[test]
    fn a_copy_ends_however_busy_the_server_is() {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("t.db")).unwrap();
        let fill = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
                    INSERT INTO images (owner_id, hash, mime, data) SELECT i, '', '', randomblob(4000) FROM n";
        db.writer().execute(fill, []).unwrap();
        let copied = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !copied.load(Relaxed) {
                    // Another process: the command and the server are two.
                    let server = connect(&dir.path().join("t.db"), OpenFlags::default()).unwrap();
                    server.execute("UPDATE images SET mime = mime || 'x' WHERE owner_id < 3", []).unwrap();
                }
            });
            let copy = dir.path().join("copy.db");
            let (done, ended) = std::sync::mpsc::channel();
            let db = &db;
            scope.spawn({
                let copy = copy.clone();
                move || done.send(db.snapshot(&copy))
            });
            let end = ended.recv_timeout(Duration::from_secs(20));
            // Before anything can fail: the other thread waits for it.
            copied.store(true, Relaxed);
            end.expect("still copying").unwrap();
            // Whole, and of a single moment.
            let copy = Connection::open(copy).unwrap();
            let sql = "SELECT count(*), count(DISTINCT mime) FROM images WHERE owner_id < 3 OR owner_id = 3000";
            let (rows, states): (u32, u32) = copy.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            assert!(rows == 3 && states <= 2, "{rows} {states}");
        });
    }

    #[test]
    fn data_survives_the_fourth_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let old = connect(&path, OpenFlags::default()).unwrap();
        MIGRATIONS[..3].iter().for_each(|sql| old.execute_batch(sql).unwrap());
        old.execute_batch(
            "PRAGMA user_version = 3; INSERT INTO users (id, username, password) VALUES (1, 'ana', 'x');
             INSERT INTO channels (id, kind) VALUES (2, 1);
             INSERT INTO messages (id, channel_id, author_id, kind, content) VALUES (3, 2, 1, 0, 'hello');
             INSERT INTO attachments (id, message_id, channel_id, user_id, position, blob, filename, content_type, size)
             VALUES (4, 3, 2, 1, 0, 'b', 'f', 't', 10), (5, 3, 2, 1, 1, 'b', 'f', 't', 10);
             INSERT INTO images VALUES (1, 'h', 'image/png', x'010203');",
        )
        .unwrap();
        drop(old);
        let db = Db::open(&path).unwrap();
        let taken = "SELECT (SELECT sum(size) FROM (SELECT DISTINCT blob, size FROM attachments)),
                            (SELECT sum(length(data)) FROM images)";
        let reader = db.reader();
        let sums: (u32, u32) = reader.query_row(taken, [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(sums, (10, 3));
        // Neither the rows nor the pictures are read for that.
        let mut plan = reader.prepare(&format!("EXPLAIN QUERY PLAN {taken}")).unwrap();
        let steps = plan.query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect::<Vec<_>>();
        for index in ["attachments_blob", "images_size"] {
            assert!(steps.iter().any(|s| s.contains(&format!("COVERING INDEX {index}"))), "{steps:?}");
        }
    }

    #[test]
    fn everyone_may_show_and_talk_in_the_guilds_that_existed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let old = connect(&path, OpenFlags::default()).unwrap();
        MIGRATIONS[..4].iter().for_each(|sql| old.execute_batch(sql).unwrap());
        old.execute_batch(
            "PRAGMA user_version = 4; INSERT INTO users (id, username, password) VALUES (1, 'ana', 'x');
             INSERT INTO guilds (id, name, owner_id) VALUES (2, 'Home', 1);
             INSERT INTO roles (id, guild_id, name, permissions) VALUES (2, 2, '@everyone', 1024), (3, 2, 'x', 1024);",
        )
        .unwrap();
        drop(old);
        let db = Db::open(&path).unwrap();
        let sql = "SELECT sum(permissions * (id = 2)), sum(permissions * (id = 3)) FROM roles";
        let found: (u32, u32) = db.reader().query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        let added = turbocord_model::Permissions::STREAM | turbocord_model::Permissions::USE_VAD;
        assert_eq!(found, (1024 | added.bits() as u32, 1024));
    }

    #[test]
    fn timeouts_of_those_who_left_are_kept_with_their_silence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let old = connect(&path, OpenFlags::default()).unwrap();
        MIGRATIONS[..5].iter().for_each(|sql| old.execute_batch(sql).unwrap());
        old.execute_batch(
            "PRAGMA user_version = 5; INSERT INTO users (id, username, password) VALUES (1, 'ana', 'x');
             INSERT INTO guilds (id, name, owner_id) VALUES (2, 'Home', 1);
             INSERT INTO past_timeouts VALUES (2, 1, 99);",
        )
        .unwrap();
        drop(old);
        let db = Db::open(&path).unwrap();
        let sql = "SELECT guild_id, user_id, until, mute, deaf FROM past_members";
        let read = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?));
        let kept: (u32, u32, u32, u32, u32) = db.reader().query_row(sql, [], read).unwrap();
        assert_eq!(kept, (2, 1, 99, 0, 0));
    }

    #[test]
    fn migrates_from_empty_then_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        for _ in 0..2 {
            let db = Db::open(&path).unwrap();
            let version: u32 = db.reader().pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
            assert_eq!(version as usize, MIGRATIONS.len());
            assert!(db.reader().execute("DELETE FROM users", []).is_err(), "readers must not write");
        }
        Connection::open(&path).unwrap().pragma_update(None, "user_version", 99).unwrap();
        assert!(Db::open(&path).is_err(), "a newer schema must be refused");
    }
}
