//! Members: joining, leaving, moderation.

use super::{In, MAX_PICTURE_BODY, P, Q, audit, text};
use crate::{
    app::{App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    gateway::search_members,
    guild::GuildState,
    hub::Audience,
    id::{now_ms, parse_iso},
    limit,
    messages::Draft,
    store::{self, RowExt, Sql, ToDb},
    voice::states::{Change, Moderation},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::{delete, get, patch, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::{audit as action, double_option, *};

const MAX_TIMEOUT_MS: u64 = 28 * 86_400_000;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/users/@me/guilds/{id}", delete(leave))
        .route("/guilds/{id}/members", get(list))
        .route("/guilds/{id}/members/search", get(search))
        .route("/guilds/{id}/members-search", post(browse))
        .route(
            "/guilds/{id}/members/@me",
            patch(edit_own).put(join_listed).layer(DefaultBodyLimit::max(MAX_PICTURE_BODY)),
        )
        .route("/guilds/{id}/members/{user}", get(read).patch(edit).delete(kick))
        .route("/guilds/{id}/members/{user}/roles/{role}", put(add_role).delete(remove_role))
        .route("/guilds/{id}/bans", get(bans))
        .route("/guilds/{id}/bans/search", get(search_bans))
        .route("/guilds/{id}/bans/{user}", get(ban_of).put(ban).delete(unban))
}

impl Tx<'_> {
    /// Returns false if the user already was a member.
    pub fn join_guild(&mut self, id: Snowflake, user: Snowflake) -> Result<bool> {
        if self.exists("SELECT 1 FROM bans WHERE guild_id = ? AND user_id = ?", [id.db(), user.db()])? {
            return Err(Error::BANNED);
        }
        let joined = self.run(
            "INSERT OR IGNORE INTO members (guild_id, user_id, joined_at) VALUES (?, ?, ?)",
            [id.db(), user.db(), now_ms().db()],
        )?;
        if joined == 0 {
            return Ok(false);
        }
        // Leaving and coming back ends neither a timeout nor the silence of voice channels.
        let sql = "UPDATE members SET (timeout_until, mute, deaf) = (nullif(p.until, 0), p.mute, p.deaf)
                   FROM past_members p WHERE p.guild_id = ?1 AND p.user_id = ?2
                   AND members.guild_id = ?1 AND members.user_id = ?2";
        self.run(sql, [id.db(), user.db()])?;
        self.run("DELETE FROM past_members WHERE guild_id = ? AND user_id = ?", [id.db(), user.db()])?;
        self.touch(id);
        super::settings::restrict_joined(self, user, id)?;
        let state = GuildState::load(self, id)?.map(Arc::new).ok_or(Error::UNKNOWN_GUILD)?;
        // What was said before is not news.
        for (channel, _) in state.channels.iter().filter(|(c, _)| state.can_see(user, **c)) {
            self.run(
                "INSERT OR IGNORE INTO read_states (user_id, channel_id, last_message_id)
                 SELECT ?1, id, last_message_id FROM channels WHERE id = ?2 AND last_message_id IS NOT NULL",
                [user.db(), channel.db()],
            )?;
        }
        let created = super::guilds::guild_create(self, &state, user)?;
        self.emit(Audience::user(user), "GUILD_CREATE", &created)?;
        let member = store::member(self, id, user)?.ok_or(Error::UNKNOWN_MEMBER)?;
        self.emit(Audience::Guild(id), "GUILD_MEMBER_ADD", &gateway::GuildMember { guild_id: id, member })?;
        if let Some(channel) = state.system_channel.filter(|c| state.channels.contains_key(c)) {
            let channel = store::channel(self, channel)?.ok_or(Error::UNKNOWN_CHANNEL)?;
            let access =
                crate::app::Access { channel, perms: Permissions::empty(), guild: Some(state), people: Vec::new() };
            self.post(user, &access, Draft { kind: MessageKind::UserJoin, ..Default::default() })?;
        }
        Ok(true)
    }

    pub fn remove_member(&mut self, guild: &GuildState, user: Snowflake) -> Result<()> {
        self.run("DELETE FROM past_members WHERE until <= ? AND NOT (mute OR deaf)", [now_ms().db()])?;
        self.run(
            "INSERT OR REPLACE INTO past_members (guild_id, user_id, until, mute, deaf)
             SELECT guild_id, user_id, coalesce(timeout_until, 0), mute, deaf FROM members
             WHERE guild_id = ? AND user_id = ? AND (timeout_until > ? OR mute OR deaf)",
            [guild.id.db(), user.db(), now_ms().db()],
        )?;
        self.run("DELETE FROM members WHERE guild_id = ? AND user_id = ?", [guild.id.db(), user.db()])?;
        for table in ["thread_members", "read_states"] {
            self.run(
                &format!(
                    "DELETE FROM {table} WHERE user_id = ? AND channel_id IN (SELECT id FROM channels WHERE guild_id = ?)"
                ),
                [user.db(), guild.id.db()],
            )?;
        }
        // What was given to them ends; what was denied waits for their return.
        for sql in ["DELETE FROM overwrites WHERE deny = 0", "UPDATE overwrites SET allow = 0 WHERE deny <> 0"] {
            self.run(
                &format!("{sql} AND kind = 1 AND target_id = ? AND channel_id IN (SELECT id FROM channels WHERE guild_id = ?)"),
                [user.db(), guild.id.db()],
            )?;
        }
        self.tidy_pictures(user)?;
        self.touch(guild.id);
        let gone = gateway::GuildDelete { id: guild.id, unavailable: false };
        self.emit(Audience::user(user), "GUILD_DELETE", &gone)?;
        let user = store::user(self, user)?.unwrap_or_default();
        let event = gateway::GuildMemberRemove { guild_id: guild.id, user };
        self.emit(Audience::Guild(guild.id), "GUILD_MEMBER_REMOVE", &event)
    }

    fn member_changed(&mut self, guild_id: Snowflake, user: Snowflake) -> Result<Member> {
        self.touch(guild_id);
        let member = store::member(self, guild_id, user)?.ok_or(Error::UNKNOWN_MEMBER)?;
        let event = gateway::GuildMember { guild_id, member: member.clone() };
        self.emit(Audience::Guild(guild_id), "GUILD_MEMBER_UPDATE", &event)?;
        Ok(member)
    }

    fn audit_member(&mut self, me: &Login, guild: Snowflake, old: Option<&Member>, new: &Member) -> Result<()> {
        let user = new.id().unwrap_or_default();
        self.audit_change(me, guild, (action::MEMBER_UPDATE, audit::MEMBER), user, old, Some(new))?;
        let before = old.map_or(&[][..], |m| &m.roles);
        let named = |ids: Vec<&Snowflake>, roles: &[Role]| -> Vec<Value> {
            let name = |id: &Snowflake| roles.iter().find(|r| r.id == *id).map(|r| r.name.clone());
            ids.into_iter().map(|id| json!({"id": id, "name": name(id)})).collect()
        };
        let roles = store::roles(self, guild)?;
        let added = named(new.roles.iter().filter(|r| !before.contains(r)).collect(), &roles);
        let removed = named(before.iter().filter(|r| !new.roles.contains(r)).collect(), &roles);
        let lists = [("$add", added), ("$remove", removed)].into_iter().filter(|(_, list)| !list.is_empty());
        let changes: Vec<_> = lists.map(|(key, list)| json!({"key": key, "new_value": list})).collect();
        if changes.is_empty() {
            return Ok(());
        }
        self.audit(me, guild, action::MEMBER_ROLES, user, changes, Value::Null)
    }
}

async fn leave(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<StatusCode> {
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        if guild.owner == me.user {
            return Err(Error::CANNOT_LEAVE_OWNED);
        }
        tx.remove_member(&guild, me.user)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    after: Snowflake,
    limit: Option<u32>,
}

async fn list(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    Q(page): Q<Page>,
) -> Result<Json<Vec<Member>>> {
    app.limits.check(limit::EXPENSIVE, me.user)?;
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        let limit = page.limit.unwrap_or(100).clamp(1, 1000);
        let filter = "m.guild_id = ? AND m.user_id > ? ORDER BY m.user_id LIMIT ?";
        Ok(Json(store::members(cx, filter, (id.db(), page.after.db(), limit))?))
    })
    .await
}

#[derive(Deserialize)]
struct Search {
    query: String,
    limit: Option<u32>,
}

async fn search(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    Q(q): Q<Search>,
) -> Result<Json<Vec<Member>>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        Ok(Json(search_members(cx, id, &q.query, q.limit.unwrap_or(25).clamp(1, 100))?))
    })
    .await
}

/// Conditions that must all be met, each with the values that satisfy it.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Conditions {
    usernames: AnyOf<String>,
    roles: AllOf<Snowflake>,
}

#[derive(Deserialize)]
struct AnyOf<T> {
    or_query: Vec<T>,
}

#[derive(Deserialize)]
struct AllOf<T> {
    and_query: Vec<T>,
}

impl<T> Default for AnyOf<T> {
    fn default() -> Self {
        Self { or_query: Vec::new() }
    }
}

impl<T> Default for AllOf<T> {
    fn default() -> Self {
        Self { and_query: Vec::new() }
    }
}

/// Where the former page stopped.
#[derive(Deserialize)]
struct Cursor {
    guild_joined_at: u64,
    user_id: Snowflake,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Browse {
    limit: Option<u32>,
    sort: Option<u8>,
    and_query: Conditions,
    after: Option<Cursor>,
}

/// Every member, page by page, for those who manage them. `sort` is that of
/// Discord: 1 and 2 by arrival, 3 and 4 by age of the account, the most recent
/// first for the odd ones.
async fn browse(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>, In(q): In<Browse>) -> Result<Json<Value>> {
    app.read(move |cx| {
        let guild = cx.guild_of(me.user, id)?;
        const MANAGERS: Permissions = Permissions::MANAGE_GUILD
            .union(Permissions::MANAGE_ROLES)
            .union(Permissions::MANAGE_NICKNAMES)
            .union(Permissions::KICK_MEMBERS)
            .union(Permissions::BAN_MEMBERS)
            .union(Permissions::MODERATE_MEMBERS);
        if !guild.permissions(me.user).intersects(MANAGERS) {
            return Err(Error::MISSING_PERMISSIONS);
        }
        let (by_arrival, recent_first) = match q.sort.unwrap_or(1) {
            1 => (true, true),
            2 => (true, false),
            3 => (false, true),
            4 => (false, false),
            _ => return Err(Error::field("sort", "BASE_TYPE_CHOICES", "Must be between 1 and 4.")),
        };
        let mut params: Vec<rusqlite::types::Value> = vec![id.db().into()];
        let mut filter = String::from("m.guild_id = ?1");
        if !q.and_query.usernames.or_query.is_empty() {
            let mut names = Vec::new();
            for name in q.and_query.usernames.or_query.iter().take(5) {
                params.push(text::folded(name.trim()).into());
                let n = params.len();
                names.push(format!(
                    "instr(fold(coalesce(m.nick, '') || ' ' || coalesce(u.global_name, '') || ' ' || u.username), ?{n})"
                ));
                if let Ok(id) = name.trim().parse::<Snowflake>() {
                    names.push(format!("u.id = {}", id.db()));
                }
            }
            filter += &format!(" AND ({})", names.join(" OR "));
        }
        for role in q.and_query.roles.and_query.iter().take(10) {
            params.push(role.db().into());
            filter += &format!(
                " AND EXISTS (SELECT 1 FROM member_roles r WHERE r.guild_id = m.guild_id AND r.user_id = m.user_id
                  AND r.role_id = ?{})",
                params.len()
            );
        }
        let from = "FROM members m JOIN users u ON u.id = m.user_id WHERE";
        let total: u32 = cx.value(&format!("SELECT count(*) {from} {filter}"), rusqlite::params_from_iter(&params))?;
        let (order, comparison) = if recent_first { ("DESC", "<") } else { ("ASC", ">") };
        if let Some(after) = q.after {
            params.push(after.guild_joined_at.db().into());
            params.push(after.user_id.db().into());
            let (joined, user) = (params.len() - 1, params.len());
            filter += &if by_arrival {
                format!(" AND (m.joined_at, m.user_id) {comparison} (?{joined}, ?{user})")
            } else {
                // Bound for the numbers of the parameters to follow each other.
                format!(" AND ?{joined} IS NOT NULL AND m.user_id {comparison} ?{user}")
            };
        }
        let column = if by_arrival { "m.joined_at" } else { "m.user_id" };
        let limit = q.limit.unwrap_or(100).clamp(1, 1000);
        filter += &format!(" ORDER BY {column} {order}, m.user_id {order} LIMIT {limit}");
        let members = store::members(cx, &filter, rusqlite::params_from_iter(&params))?;
        let page: Vec<_> = members.into_iter().map(|member| json!({ "member": member })).collect();
        Ok(Json(json!({
            "guild_id": id, "page_result_count": page.len(), "total_result_count": total, "members": page,
        })))
    })
    .await
}

/// Joins a guild shown in the directory, without an invitation.
async fn join_listed(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Guild>> {
    app.write(move |tx| {
        if !tx.exists("SELECT 1 FROM guilds WHERE id = ? AND listed = 1", [id.db()])? {
            return Err(Error::UNKNOWN_GUILD);
        }
        tx.join_guild(id, me.user)?;
        store::guild(tx, id)?.map(Json).ok_or(Error::UNKNOWN_GUILD)
    })
    .await
}

async fn read(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, user)): P<(Snowflake, Snowflake)>,
) -> Result<Json<Member>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        store::member(cx, id, user)?.map(Json).ok_or(Error::UNKNOWN_MEMBER)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EditOwn {
    #[serde(deserialize_with = "double_option")]
    nick: Option<Option<String>>,
    #[serde(deserialize_with = "double_option")]
    avatar: Option<Option<String>>,
}

async fn edit_own(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(e): In<EditOwn>,
) -> Result<Json<Member>> {
    let nick = e.nick.map(|n| text("nick", n, 32)).transpose()?;
    let user = me.user;
    app.read(move |cx| cx.guild_of(user, id).map(|_| ())).await?;
    let avatar = app.read_picture_change("avatar", e.avatar).await?;
    app.write(move |tx| {
        let perms = tx.guild_of(me.user, id)?.permissions(me.user);
        let old = store::member(tx, id, me.user)?;
        if let Some(nick) = nick {
            if !perms.intersects(Permissions::CHANGE_NICKNAME | Permissions::MANAGE_NICKNAMES) {
                return Err(Error::MISSING_PERMISSIONS);
            }
            let sql = "UPDATE members SET nick = ? WHERE guild_id = ? AND user_id = ?";
            tx.run(sql, (nick, id.db(), me.user.db()))?;
        }
        if let Some(picture) = avatar {
            if let Some(picture) = &picture {
                tx.store_picture(me.user, &picture.hash, picture)?;
            }
            let sql = "UPDATE members SET avatar = ? WHERE guild_id = ? AND user_id = ?";
            tx.run(sql, (picture.map(|p| p.hash), id.db(), me.user.db()))?;
            tx.tidy_pictures(me.user)?;
        }
        let new = tx.member_changed(id, me.user)?;
        tx.audit_member(&me, id, old.as_ref(), &new)?;
        Ok(Json(new))
    })
    .await
}

/// `target` must be a member ranking below `me`.
fn require_authority(guild: &GuildState, me: Snowflake, target: Snowflake, perms: Permissions) -> Result<()> {
    if !guild.members.contains_key(&target) {
        return Err(Error::UNKNOWN_MEMBER);
    }
    if !guild.permissions(me).contains(perms) || guild.rank(me) <= guild.rank(target) {
        return Err(Error::MISSING_PERMISSIONS);
    }
    Ok(())
}

/// One can only hand out or take away roles below one's own.
fn require_grantable(guild: &GuildState, me: Snowflake, role: Snowflake) -> Result<()> {
    let role = guild.roles.iter().find(|r| r.id == role && r.id != guild.id).ok_or(Error::UNKNOWN_ROLE)?;
    if !guild.permissions(me).contains(Permissions::MANAGE_ROLES) || role.position >= guild.rank(me) {
        return Err(Error::MISSING_PERMISSIONS);
    }
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EditMember {
    #[serde(deserialize_with = "double_option")]
    nick: Option<Option<String>>,
    roles: Option<Vec<Snowflake>>,
    #[serde(deserialize_with = "double_option")]
    communication_disabled_until: Option<Option<String>>,
    // Only for someone who is in a voice channel.
    mute: Option<bool>,
    deaf: Option<bool>,
    #[serde(deserialize_with = "double_option")]
    channel_id: Option<Option<Snowflake>>,
}

/// Mutes, deafens, moves or disconnects someone who is in a voice channel.
fn moderate(tx: &mut Tx, me: &Login, guild: &GuildState, user: Snowflake, asked: &Moderation) -> Result<()> {
    let there = asked.check(tx, guild, me.user, user)?;
    let mut changes = Vec::new();
    for (key, old, new) in [("mute", there.mute, asked.mute), ("deaf", there.deaf, asked.deaf)] {
        let Some(new) = new.filter(|new| *new != old) else { continue };
        let sql = format!("UPDATE members SET {key} = ? WHERE guild_id = ? AND user_id = ?");
        tx.run(&sql, (new, guild.id.db(), user.db()))?;
        changes.push(json!({"key": key, "old_value": old, "new_value": new}));
    }
    if !changes.is_empty() {
        tx.audit(me, guild.id, action::MEMBER_UPDATE, user, changes, Value::Null)?;
    }
    match asked.channel {
        Some(Some(channel)) if there.channel_id != Some(channel) => {
            tx.voice(Change::Move { user, channel });
            let options = json!({"channel_id": channel, "count": "1"});
            tx.audit(me, guild.id, action::MEMBER_MOVE, user, Vec::new(), options)
        }
        Some(None) => {
            tx.voice(Change::Leave { user });
            tx.audit(me, guild.id, action::MEMBER_DISCONNECT, user, Vec::new(), json!({"count": "1"}))
        }
        _ => Ok(()),
    }
}

async fn edit(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, user)): P<(Snowflake, Snowflake)>,
    In(e): In<EditMember>,
) -> Result<Json<Member>> {
    let nick = e.nick.map(|n| text("nick", n, 32)).transpose()?;
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        let member = guild.members.get(&user).ok_or(Error::UNKNOWN_MEMBER)?;
        let old = store::member(tx, id, user)?;
        if let Some(nick) = nick {
            if user != me.user || !guild.permissions(me.user).contains(Permissions::CHANGE_NICKNAME) {
                require_authority(&guild, me.user, user, Permissions::MANAGE_NICKNAMES)?;
            }
            let sql = "UPDATE members SET nick = ? WHERE guild_id = ? AND user_id = ?";
            tx.run(sql, (nick, id.db(), user.db()))?;
        }
        if let Some(until) = e.communication_disabled_until {
            require_authority(&guild, me.user, user, Permissions::MODERATE_MEMBERS)?;
            let invalid =
                || Error::field("communication_disabled_until", "DATETIME_INVALID", "Must be a date within 28 days.");
            let until = until.map(|d| parse_iso(&d).ok_or_else(invalid)).transpose()?;
            if until.is_some_and(|t| t > now_ms() + MAX_TIMEOUT_MS) {
                return Err(invalid());
            }
            let sql = "UPDATE members SET timeout_until = ? WHERE guild_id = ? AND user_id = ?";
            tx.run(sql, (until.map(ToDb::db), id.db(), user.db()))?;
        }
        if let Some(roles) = e.roles {
            let added = roles.iter().filter(|r| !member.roles.contains(r));
            let removed = member.roles.iter().filter(|r| !roles.contains(r));
            for role in added.chain(removed) {
                require_grantable(&guild, me.user, *role)?;
            }
            tx.run("DELETE FROM member_roles WHERE guild_id = ? AND user_id = ?", [id.db(), user.db()])?;
            for role in &roles {
                tx.run("INSERT OR IGNORE INTO member_roles VALUES (?, ?, ?)", [id.db(), user.db(), role.db()])?;
            }
        }
        let asked = Moderation { mute: e.mute, deaf: e.deaf, channel: e.channel_id };
        if !asked.is_empty() {
            moderate(tx, &me, &guild, user, &asked)?;
        }
        let new = tx.member_changed(id, user)?;
        tx.audit_member(&me, id, old.as_ref(), &new)?;
        Ok(Json(new))
    })
    .await
}

async fn add_role(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, user, role)): P<(Snowflake, Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    set_role(app, me, id, user, role, "INSERT OR IGNORE INTO member_roles VALUES (?, ?, ?)").await
}

async fn remove_role(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, user, role)): P<(Snowflake, Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    let sql = "DELETE FROM member_roles WHERE guild_id = ? AND user_id = ? AND role_id = ?";
    set_role(app, me, id, user, role, sql).await
}

async fn set_role(
    app: Arc<App>,
    me: Login,
    id: Snowflake,
    user: Snowflake,
    role: Snowflake,
    sql: &'static str,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        if !guild.members.contains_key(&user) {
            return Err(Error::UNKNOWN_MEMBER);
        }
        require_grantable(&guild, me.user, role)?;
        let old = store::member(tx, id, user)?;
        if tx.run(sql, [id.db(), user.db(), role.db()])? > 0 {
            let new = tx.member_changed(id, user)?;
            tx.audit_member(&me, id, old.as_ref(), &new)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn kick(State(app): State<Arc<App>>, me: Login, P((id, user)): P<(Snowflake, Snowflake)>) -> Result<StatusCode> {
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        require_authority(&guild, me.user, user, Permissions::KICK_MEMBERS)?;
        tx.remove_member(&guild, user)?;
        tx.audit(&me, id, action::MEMBER_KICK, user, Vec::new(), Value::Null)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

// ---- Bans -----------------------------------------------------------------

fn moderators(guild: Snowflake) -> Audience {
    Audience::Holders { guild, channel: None, perms: Permissions::BAN_MEMBERS }
}

/// Ordered by user.
async fn bans(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>, Q(page): Q<Page>) -> Result<Json<Vec<Ban>>> {
    app.read(move |cx| {
        cx.guild_with(me.user, id, Permissions::BAN_MEMBERS)?;
        let limit = page.limit.unwrap_or(1000).clamp(1, 1000);
        let sql = "SELECT user_id, reason FROM bans WHERE guild_id = ? AND user_id > ? ORDER BY user_id LIMIT ?";
        let all = cx.all(sql, (id.db(), page.after.db(), limit), |r| Ok((r.id(0)?, r.get(1)?)))?;
        read_bans(cx, all)
    })
    .await
}

fn read_bans(cx: &Ctx, bans: Vec<(Snowflake, Option<String>)>) -> Result<Json<Vec<Ban>>> {
    let read = |(user, reason)| Ok(Ban { user: store::user(cx, user)?.unwrap_or_default(), reason });
    bans.into_iter().map(read).collect::<Result<_>>().map(Json)
}

/// By name, or by identifier.
async fn search_bans(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    Q(q): Q<Search>,
) -> Result<Json<Vec<Ban>>> {
    app.read(move |cx| {
        cx.guild_with(me.user, id, Permissions::BAN_MEMBERS)?;
        let sql = "SELECT b.user_id, b.reason FROM bans b JOIN users u ON u.id = b.user_id
                   WHERE b.guild_id = ?1 AND (instr(fold(u.username || ' ' || coalesce(u.global_name, '')), ?2)
                      OR CAST(u.id AS TEXT) = ?2) ORDER BY u.username LIMIT ?3";
        let limit = q.limit.unwrap_or(100).clamp(1, 1000);
        let query = text::folded(q.query.trim());
        let found = cx.all(sql, (id.db(), query, limit), |r| Ok((r.id(0)?, r.get(1)?)))?;
        read_bans(cx, found)
    })
    .await
}

async fn ban_of(State(app): State<Arc<App>>, me: Login, P((id, user)): P<(Snowflake, Snowflake)>) -> Result<Json<Ban>> {
    app.read(move |cx| {
        cx.guild_with(me.user, id, Permissions::BAN_MEMBERS)?;
        let sql = "SELECT reason FROM bans WHERE guild_id = ? AND user_id = ?";
        let reason = cx.one(sql, [id.db(), user.db()], |r| r.get(0))?.ok_or(Error::UNKNOWN_BAN)?;
        Ok(Json(Ban { user: store::user(cx, user)?.unwrap_or_default(), reason }))
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct NewBan {
    reason: Option<String>,
    delete_message_seconds: u64,
    delete_message_days: u64,
}

async fn ban(
    State(app): State<Arc<App>>,
    mut me: Login,
    P((id, user)): P<(Snowflake, Snowflake)>,
    In(b): In<NewBan>,
) -> Result<StatusCode> {
    // Given either way.
    if let Some(reason) = text("reason", b.reason, 512)? {
        me.reason = Some(reason.into());
    }
    let erase = b.delete_message_seconds.max(b.delete_message_days.saturating_mul(86_400)).min(7 * 86_400);
    app.write(move |tx| {
        let guild = tx.guild_with(me.user, id, Permissions::BAN_MEMBERS)?;
        let target = store::user(tx, user)?.ok_or(Error::UNKNOWN_USER)?;
        if guild.members.contains_key(&user) {
            require_authority(&guild, me.user, user, Permissions::BAN_MEMBERS)?;
            tx.remove_member(&guild, user)?;
        }
        tx.run(
            "INSERT INTO bans (guild_id, user_id, reason) VALUES (?, ?, ?)
             ON CONFLICT DO UPDATE SET reason = excluded.reason",
            (id.db(), user.db(), me.reason.as_deref()),
        )?;
        let event = gateway::GuildBan { guild_id: id, user: target };
        tx.emit(moderators(id), "GUILD_BAN_ADD", &event)?;
        tx.audit(&me, id, action::MEMBER_BAN, user, Vec::new(), Value::Null)?;
        if erase > 0 {
            let since = Snowflake::from_timestamp_ms(now_ms() - erase * 1000);
            let sql = "SELECT m.id, m.channel_id FROM messages m JOIN channels c ON c.id = m.channel_id
                       WHERE m.author_id = ? AND m.webhook_id IS NULL AND c.guild_id = ? AND m.id > ? ORDER BY m.channel_id";
            let recent = tx.all(sql, [user.db(), id.db(), since.db()], |r| Ok((r.id(1)?, r.id(0)?)))?;
            for batch in recent.chunk_by(|a, b| a.0 == b.0) {
                let ids = batch.iter().map(|(_, m)| *m).collect::<Vec<_>>();
                super::messages::delete_many(tx, batch[0].0, &ids)?;
            }
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn unban(State(app): State<Arc<App>>, me: Login, P((id, user)): P<(Snowflake, Snowflake)>) -> Result<StatusCode> {
    app.write(move |tx| {
        tx.guild_with(me.user, id, Permissions::BAN_MEMBERS)?;
        if tx.run("DELETE FROM bans WHERE guild_id = ? AND user_id = ?", [id.db(), user.db()])? == 0 {
            return Err(Error::UNKNOWN_BAN);
        }
        let event = gateway::GuildBan { guild_id: id, user: store::user(tx, user)?.unwrap_or_default() };
        tx.emit(moderators(id), "GUILD_BAN_REMOVE", &event)?;
        tx.audit(&me, id, action::MEMBER_UNBAN, user, Vec::new(), Value::Null)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}
