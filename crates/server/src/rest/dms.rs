//! Direct and group conversations.

use super::{In, P, settings, text};
use crate::{
    app::{Access, App, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    limit,
    messages::Draft,
    store::{self, RowExt, Sql, ToDb},
    voice::states::Change,
};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, put},
};
use serde::Deserialize;
use std::sync::Arc;
use turbocord_model::{double_option, *};

const MAX_GROUP: usize = 10;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/users/@me/channels", get(list).post(open))
        .route("/channels/{id}/recipients/{user}", put(add).delete(remove))
}

async fn list(State(app): State<Arc<App>>, me: Login) -> Result<Json<Vec<Channel>>> {
    app.read(move |cx| {
        let sql = "SELECT channel_id FROM recipients WHERE user_id = ? AND closed = 0";
        let ids = cx.all(sql, [me.user.db()], |r| r.id(0))?;
        ids.into_iter().map(|id| cx.conversation(id, me.user)).collect::<Result<_>>().map(Json)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Open {
    recipients: Vec<Snowflake>,
    recipient_id: Option<Snowflake>,
}

async fn open(State(app): State<Arc<App>>, me: Login, In(o): In<Open>) -> Result<Json<Channel>> {
    let mut people = o.recipients;
    people.extend(o.recipient_id);
    people.sort_unstable();
    people.dedup();
    people.retain(|u| *u != me.user);
    app.limits.check(limit::CREATE_DM, me.user)?;
    app.write(move |tx| {
        let [other] = people[..] else { return create_group(tx, me.user, people).map(Json) };
        if let Some(id) = store::conversation_of(tx, me.user, other)? {
            let reopened = tx.run(
                "UPDATE recipients SET closed = 0 WHERE channel_id = ? AND user_id = ? AND closed = 1",
                [id.db(), me.user.db()],
            )?;
            let channel = tx.conversation(id, me.user)?;
            if reopened > 0 {
                tx.emit(Audience::user(me.user), "CHANNEL_CREATE", &channel)?;
            }
            return Ok(Json(channel));
        }
        if !tx.knows(me.user, other)? {
            return Err(Error::UNKNOWN_USER);
        }
        if store::blocked(tx, me.user, other)? || !settings::accepts_messages(tx, me.user, other)? {
            return Err(Error::CANNOT_MESSAGE_USER);
        }
        // The other person sees it from the first message on.
        let id = create(tx, ChannelKind::Dm, me.user, &[(me.user, false), (other, true)])?;
        let channel = tx.conversation(id, me.user)?;
        tx.emit(Audience::user(me.user), "CHANNEL_CREATE", &channel)?;
        Ok(Json(channel))
    })
    .await
}

fn create(tx: &Tx, kind: ChannelKind, owner: Snowflake, people: &[(Snowflake, bool)]) -> Result<Snowflake> {
    let id = tx.app.ids.next();
    let owner = (kind == ChannelKind::GroupDm).then(|| owner.db());
    tx.run("INSERT INTO channels (id, kind, owner_id) VALUES (?, ?, ?)", (id.db(), kind.code(), owner))?;
    for (user, closed) in people {
        tx.run("INSERT INTO recipients (channel_id, user_id, closed) VALUES (?, ?, ?)", (id.db(), user.db(), closed))?;
    }
    Ok(id)
}

fn require_friend(tx: &Tx, me: Snowflake, user: Snowflake) -> Result<()> {
    match store::relationship(tx, me, user)? {
        Some(Relationship { kind: RelationshipKind::Friend, .. }) => Ok(()),
        _ => Err(Error::CANNOT_MESSAGE_USER),
    }
}

fn create_group(tx: &mut Tx, me: Snowflake, people: Vec<Snowflake>) -> Result<Channel> {
    if people.len() >= MAX_GROUP {
        return Err(Error::TOO_MANY_RECIPIENTS);
    }
    people.iter().try_for_each(|u| require_friend(tx, me, *u))?;
    let all: Vec<_> = std::iter::once(me).chain(people).map(|u| (u, false)).collect();
    let id = create(tx, ChannelKind::GroupDm, me, &all)?;
    for (user, _) in &all {
        let channel = tx.conversation(id, *user)?;
        tx.emit(Audience::user(*user), "CHANNEL_CREATE", &channel)?;
    }
    tx.conversation(id, me)
}

/// Hides a direct conversation until the next message, or leaves a group.
pub fn close(tx: &mut Tx, me: Snowflake, access: &Access) -> Result<Channel> {
    let channel = tx.conversation(access.channel.id, me)?;
    if channel.kind == ChannelKind::Dm {
        let sql = "UPDATE recipients SET closed = 1 WHERE channel_id = ? AND user_id = ?";
        tx.run(sql, [channel.id.db(), me.db()])?;
        tx.emit(Audience::user(me), "CHANNEL_DELETE", &channel)?;
        tx.voice(Change::Quit { user: me, channel: channel.id });
    } else {
        leave_group(tx, me, me, access)?;
    }
    Ok(channel)
}

fn group(access: &Access) -> Result<()> {
    if access.channel.kind == ChannelKind::GroupDm { Ok(()) } else { Err(Error::CANNOT_RUN_ON_DM) }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AddRecipient {
    /// How to call them in this group, `null` to go back to their own name.
    #[serde(deserialize_with = "double_option")]
    nick: Option<Option<String>>,
}

/// Adds someone, or renames someone who is there already.
async fn add(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, user)): P<(Snowflake, Snowflake)>,
    In(r): In<AddRecipient>,
) -> Result<StatusCode> {
    let nick = r.nick.map(|n| text("nick", n, 32)).transpose()?;
    app.write(move |tx| {
        let mut access = tx.access(me.user, id)?;
        group(&access)?;
        if access.people.contains(&user) {
            let Some(nick) = nick else { return Ok(StatusCode::NO_CONTENT) };
            if user != me.user && access.channel.owner_id != Some(me.user) {
                return Err(Error::MISSING_PERMISSIONS);
            }
            let sql = "UPDATE recipients SET nick = ? WHERE channel_id = ? AND user_id = ?";
            tx.run(sql, (nick, id.db(), user.db()))?;
            for user in &access.people {
                let channel = tx.conversation(id, *user)?;
                tx.emit(Audience::user(*user), "CHANNEL_UPDATE", &channel)?;
            }
            return Ok(StatusCode::NO_CONTENT);
        }
        if access.people.len() >= MAX_GROUP {
            return Err(Error::TOO_MANY_RECIPIENTS);
        }
        require_friend(tx, me.user, user)?;
        let sql = "INSERT INTO recipients (channel_id, user_id, nick) VALUES (?, ?, ?)";
        tx.run(sql, (id.db(), user.db(), nick.flatten()))?;
        let event = gateway::ChannelRecipient { channel_id: id, user: store::user(tx, user)?.unwrap_or_default() };
        tx.emit(access.audience(), "CHANNEL_RECIPIENT_ADD", &event)?;
        let channel = tx.conversation(id, user)?;
        tx.emit(Audience::user(user), "CHANNEL_CREATE", &channel)?;
        // There may be a call. It does not ring at them: somebody has to ask.
        tx.voice(Change::Reveal { user, channel: id });
        access.people.push(user);
        let draft = Draft { kind: MessageKind::RecipientAdd, about: vec![user], ..Default::default() };
        tx.post(me.user, &access, draft)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn remove(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, user)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        group(&access)?;
        if user != me.user && access.channel.owner_id != Some(me.user) {
            return Err(Error::MISSING_PERMISSIONS);
        }
        if !access.people.contains(&user) {
            return Err(Error::UNKNOWN_USER);
        }
        leave_group(tx, me.user, user, &access)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

pub fn leave_group(tx: &mut Tx, me: Snowflake, user: Snowflake, access: &Access) -> Result<()> {
    let id = access.channel.id;
    let seen = tx.conversation(id, user)?;
    tx.run("DELETE FROM recipients WHERE channel_id = ? AND user_id = ?", [id.db(), user.db()])?;
    tx.run("DELETE FROM read_states WHERE channel_id = ? AND user_id = ?", [id.db(), user.db()])?;
    tx.emit(Audience::user(user), "CHANNEL_DELETE", &seen)?;
    tx.voice(Change::Quit { user, channel: id });
    let people: Vec<_> = access.people.iter().copied().filter(|u| *u != user).collect();
    let Some(heir) = people.first().copied() else {
        let blobs = tx.blobs("m.channel_id = ?", [id.db()])?;
        tx.run("DELETE FROM images WHERE owner_id = ?", [id.db()])?;
        tx.run("DELETE FROM channels WHERE id = ?", [id.db()])?;
        return tx.release(blobs);
    };
    let event = gateway::ChannelRecipient { channel_id: id, user: store::user(tx, user)?.unwrap_or_default() };
    tx.emit(Audience::Users(people.clone()), "CHANNEL_RECIPIENT_REMOVE", &event)?;
    if access.channel.owner_id == Some(user) {
        tx.run("UPDATE channels SET owner_id = ? WHERE id = ?", [heir.db(), id.db()])?;
        for user in &people {
            let channel = tx.conversation(id, *user)?;
            tx.emit(Audience::user(*user), "CHANNEL_UPDATE", &channel)?;
        }
    }
    let access = Access { channel: access.channel.clone(), perms: access.perms, guild: None, people };
    tx.post(me, &access, Draft { kind: MessageKind::RecipientRemove, about: vec![user], ..Default::default() })?;
    Ok(())
}
