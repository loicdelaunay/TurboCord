//! What the owner of the machine can do, without an account.

use crate::{
    app::{App, restrict},
    auth::{self, NewUser},
    config::Config,
    error::Error,
    id::now_ms,
    rest::{NewInvite, create_guild, forget_second_factor, insert_invite},
    store::{RowExt, Sql},
};
use anyhow::{Context, Result, anyhow, bail};
use std::{fs, io, path::Path, sync::Arc};
use turbocord_model::Snowflake;

/// Direct access to the data. Works beside a running server, which notices
/// accounts signed out from here within a minute.
pub struct Admin(pub(crate) Arc<App>);

impl Admin {
    pub fn open(config: Config) -> Result<Self> {
        let urls = config.urls(config.bind_address());
        Ok(Self(Arc::new(App::open(config, urls, 1, Default::default())?)))
    }

    pub fn has_users(&self) -> Result<bool> {
        Ok(self.0.db.reader().exists("SELECT 1 FROM users", [])?)
    }

    pub fn add_user(&self, username: &str, password: &str, admin: bool) -> Result<Snowflake> {
        auth::check_password_strength("password", password).map_err(explain)?;
        let username = username.to_lowercase();
        let password_hash = auth::hash(password).map_err(explain)?;
        let new = NewUser { username, global_name: None, email: None, password_hash, admin };
        self.0.write_now(|tx| auth::create_user(tx, &new)).map_err(explain)
    }

    pub fn create_guild(&self, owner: Snowflake, name: &str) -> Result<Snowflake> {
        self.0.write_now(|tx| create_guild(tx, owner, name)).map_err(explain)
    }

    /// Also ends every session of the account.
    pub fn reset_password(&self, username: &str, password: &str) -> Result<()> {
        auth::check_password_strength("password", password).map_err(explain)?;
        let hash = auth::hash(password).map_err(explain)?;
        let changed = self.0.write_now(|tx| {
            let changed =
                tx.run("UPDATE users SET password = ? WHERE username = ? AND state <> 2", (&hash, username))?;
            tx.run("DELETE FROM sessions WHERE user_id = (SELECT id FROM users WHERE username = ?)", [username])?;
            Ok(changed)
        });
        found(changed, username)
    }

    /// Keeps someone out without touching what they wrote, or lets them in again.
    /// Connected devices are signed out within a minute.
    pub fn set_disabled(&self, username: &str, disabled: bool) -> Result<()> {
        let changed = self.0.write_now(|tx| {
            let sql = "UPDATE users SET state = ? WHERE username = ? AND state <> 2";
            let changed = tx.run(sql, (u8::from(disabled), username))?;
            if disabled {
                tx.run("DELETE FROM sessions WHERE user_id = (SELECT id FROM users WHERE username = ?)", [username])?;
            }
            Ok(changed)
        });
        found(changed, username)
    }

    /// For someone who lost both their authenticator application and their backup codes.
    pub fn reset_second_factor(&self, username: &str) -> Result<()> {
        let changed = self.0.write_now(|tx| {
            let user = tx.one("SELECT id FROM users WHERE username = ?", [username], |r| r.id(0))?;
            user.map(|user| forget_second_factor(tx, user)).transpose()?;
            Ok(usize::from(user.is_some()))
        });
        found(changed, username)
    }

    /// `max_age` is in seconds; 0 means no limit, for `max_uses` too.
    pub fn invite(&self, max_uses: u32, max_age: u64, guild_id: Option<Snowflake>) -> Result<String> {
        let new = NewInvite { max_uses, max_age, guild_id };
        self.0.write_now(|tx| insert_invite(tx, &new)).map_err(explain)
    }

    pub fn public_url(&self) -> &str {
        &self.0.urls.http
    }

    /// Whether something written into `dest`, which exists, would take the place of
    /// what the server is using. A directory of its own beside is fine.
    fn keeps_data_in(&self, dest: &Path) -> Result<bool> {
        let (config, dest) = (&self.0.config, dest.canonicalize()?);
        Ok(dest == config.data_dir.canonicalize()?
            || dest.starts_with(config.files().canonicalize()?)
            || dest.starts_with(config.cache().canonicalize()?))
    }

    /// Copies everything needed to restore the server into `dest`. Files already
    /// there from an earlier backup are not copied again: they never change.
    pub fn backup(&self, dest: &Path) -> Result<()> {
        let files = dest.join("files");
        let new = !dest.exists();
        fs::create_dir_all(dest).with_context(|| format!("cannot create {}", dest.display()))?;
        if self.keeps_data_in(dest)? {
            if new {
                let _ = fs::remove_dir(dest);
            }
            bail!("{} is where the server keeps its data: choose another directory", dest.display());
        }
        fs::create_dir_all(&files).with_context(|| format!("cannot create {}", files.display()))?;
        if new {
            restrict(dest)?;
        }
        forget_interrupted(dest)?;
        // The database first: it must not mention a file that is not copied.
        let partial = dest.join(format!("{PARTIAL_DB}{}", now_ms()));
        let copied = self.0.db.snapshot(&partial).and_then(|()| Ok(fs::rename(&partial, dest.join("turbocord.db"))?));
        if copied.is_err() {
            let _ = fs::remove_file(&partial);
        }
        copied?;
        for dir in fs::read_dir(self.0.config.files())?.flatten() {
            let target = files.join(dir.file_name());
            fs::create_dir_all(&target)?;
            for file in fs::read_dir(dir.path())?.flatten() {
                let to = target.join(file.file_name());
                // Files with an extension are uploads in progress.
                if Path::new(&file.file_name()).extension().is_some() {
                    continue;
                }
                match copy_whole(&file.path(), &to) {
                    // Deleted since it was listed.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    copied => copied.with_context(|| format!("cannot copy {}", file.path().display()))?,
                }
            }
        }
        // Files deleted since the previous backup, so that it does not only grow, and
        // what remains of an interrupted one.
        let reader = self.0.db.reader();
        for file in fs::read_dir(&files)?.flatten().filter_map(|d| fs::read_dir(d.path()).ok()).flatten().flatten() {
            let blob = file.file_name().to_string_lossy().into_owned();
            let sql = "SELECT 1 FROM attachments WHERE blob = ?1 UNION SELECT 1 FROM uploads WHERE blob = ?1";
            if !reader.exists(sql, [blob])? {
                fs::remove_file(file.path())?;
            }
        }
        Ok(())
    }
}

/// Starts the name of a copy of the database until it is whole; its date follows.
const PARTIAL_DB: &str = "turbocord.db.";

/// Deletes the copies of the database left by backups that were stopped.
fn forget_interrupted(dest: &Path) -> Result<()> {
    // Another one may be at work.
    let old = now_ms().saturating_sub(24 * 3_600_000);
    for file in fs::read_dir(dest)?.flatten() {
        let name = file.file_name();
        let date = name.to_str().and_then(|n| n.strip_prefix(PARTIAL_DB));
        // SQLite keeps a journal beside the copy.
        let date = date.and_then(|d| d.strip_suffix("-journal").unwrap_or(d).parse::<u64>().ok());
        if date.is_some_and(|d| d < old) {
            fs::remove_file(file.path())?;
        }
    }
    Ok(())
}

/// Copies a file that never changes, unless it is there already. It only takes its
/// name once whole: a copy cut short must not pass for a good one the next time.
fn copy_whole(from: &Path, to: &Path) -> io::Result<()> {
    let length = fs::metadata(from)?.len();
    if fs::metadata(to).is_ok_and(|m| m.len() == length) {
        return Ok(());
    }
    let partial = to.with_extension("partial");
    let copied = fs::copy(from, &partial).and_then(|_| fs::rename(&partial, to));
    if copied.is_err() {
        let _ = fs::remove_file(&partial);
    }
    copied
}

fn found(changed: crate::error::Result<usize>, username: &str) -> Result<()> {
    match changed.map_err(explain)? {
        0 => bail!("no user named {username:?}"),
        _ => Ok(()),
    }
}

fn explain(e: Error) -> anyhow::Error {
    match e {
        Error::Known(_, _, message) => anyhow!(message),
        Error::Field(field, _, message) => anyhow!("{field}: {message}"),
        Error::RateLimited(_) => anyhow!("too many attempts"),
        Error::Mfa(_) => anyhow!("a second factor is needed"),
        Error::Internal(e) => e,
    }
}
