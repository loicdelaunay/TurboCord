//! Full-text search, limited to what the author of the request can read.

use super::{P, query_pairs};
use crate::{
    app::{App, Ctx},
    auth::Login,
    error::Result,
    limit,
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::{RawQuery, State},
    routing::get,
};
use rusqlite::types::Value as SqlValue;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::*;

const PAGE: u32 = 25;
const MAX_OFFSET: u32 = 9975;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/guilds/{id}/messages/search", get(in_guild))
        .route("/channels/{id}/messages/search", get(in_channel))
}

/// Repeated keys mean "any of these", which rules out a derived structure.
#[derive(Default)]
struct Query {
    content: String,
    authors: Vec<Snowflake>,
    mentions: Vec<Snowflake>,
    channels: Vec<Snowflake>,
    has: Vec<String>,
    pinned: Option<bool>,
    min: Option<Snowflake>,
    max: Option<Snowflake>,
    offset: u32,
    oldest_first: bool,
}

impl Query {
    fn parse(raw: Option<String>) -> Self {
        let mut q = Self::default();
        let raw = raw.unwrap_or_default();
        for (key, value) in query_pairs(&raw) {
            let id = value.parse().ok();
            match key.as_str() {
                "content" => q.content = value,
                "author_id" => q.authors.extend(id),
                "mentions" => q.mentions.extend(id),
                "channel_id" => q.channels.extend(id),
                "has" => q.has.push(value),
                "pinned" => q.pinned = Some(value == "true"),
                "min_id" => q.min = id,
                "max_id" => q.max = id,
                "offset" => q.offset = value.parse().unwrap_or(0).min(MAX_OFFSET),
                "sort_order" => q.oldest_first = value == "asc",
                _ => {}
            }
        }
        q
    }
}

/// Every word must be there, the last one possibly unfinished. Quoting makes
/// the operators of the search engine plain text.
fn match_expression(content: &str) -> Option<String> {
    let words: Vec<_> = content
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(32)
        .map(|w| format!("\"{w}\""))
        .collect();
    if words.is_empty() { None } else { Some(format!("{}*", words.join(" "))) }
}

async fn in_guild(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>> {
    app.limits.check(limit::SEARCH, me.user)?;
    app.read(move |cx| {
        let guild = cx.guild_of(me.user, id)?;
        let query = Query::parse(raw);
        let readable = |c: &Snowflake, more| {
            guild.channel_permissions(me.user, *c).contains(Permissions::READ_MESSAGE_HISTORY | more)
        };
        let channels: Vec<_> = guild.channels.keys().copied().filter(|c| readable(c, Permissions::empty())).collect();
        let managed: Vec<_> = channels.iter().copied().filter(|c| readable(c, Permissions::MANAGE_THREADS)).collect();
        // Threads are found through their parent; private ones only by those in them.
        let scope = "(m.channel_id IN (SELECT value FROM json_each(?1)) OR m.channel_id IN
            (SELECT c.id FROM channels c WHERE c.guild_id = ?2 AND c.parent_id IN (SELECT value FROM json_each(?1))
             AND (c.kind IN (10, 11) OR c.kind = 12 AND (c.parent_id IN (SELECT value FROM json_each(?3))
                  OR EXISTS (SELECT 1 FROM thread_members WHERE channel_id = c.id AND user_id = ?4)))))";
        let ids = |v: &[Snowflake]| serde_json::to_string(&v.iter().map(|c| c.db()).collect::<Vec<_>>());
        let params: Vec<SqlValue> =
            vec![ids(&channels)?.into(), id.db().into(), ids(&managed)?.into(), me.user.db().into()];
        run(cx, me.user, scope, params, &query)
    })
    .await
}

async fn in_channel(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>> {
    app.limits.check(limit::SEARCH, me.user)?;
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY)?;
        let query = Query { channels: Vec::new(), ..Query::parse(raw) };
        run(cx, me.user, "m.channel_id = ?1", vec![id.db().into()], &query)
    })
    .await
}

fn run(cx: &Ctx, me: Snowflake, scope: &str, mut params: Vec<SqlValue>, q: &Query) -> Result<Json<Value>> {
    let mut filter = scope.to_owned();
    let mut bind = |value: SqlValue| {
        params.push(value);
        params.len()
    };
    if let Some(words) = match_expression(&q.content) {
        let n = bind(words.into());
        filter += &format!(" AND m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?{n})");
    } else if !q.content.trim().is_empty() {
        // Nothing the index knows, such as an emoji.
        let n = bind(q.content.trim().to_owned().into());
        filter += &format!(" AND instr(m.content, ?{n}) > 0");
    }
    for (column, ids) in [("m.author_id", &q.authors), ("m.channel_id", &q.channels)] {
        if !ids.is_empty() {
            let list: Vec<_> = ids.iter().map(|id| format!("?{}", bind(id.db().into()))).collect();
            filter += &format!(" AND {column} IN ({})", list.join(", "));
            if column == "m.author_id" {
                filter += " AND m.webhook_id IS NULL";
            }
        }
    }
    for id in &q.mentions {
        let n = bind(id.to_string().into());
        filter +=
            &format!(" AND m.mentions IS NOT NULL AND EXISTS (SELECT 1 FROM json_each(m.mentions) WHERE value = ?{n})");
    }
    for has in &q.has {
        let attached = |kind: &str| {
            format!("EXISTS (SELECT 1 FROM attachments a WHERE a.message_id = m.id AND a.content_type LIKE '{kind}%')")
        };
        filter += " AND ";
        filter += &match has.as_str() {
            "link" => "(m.content LIKE '%http://%' OR m.content LIKE '%https://%')".into(),
            "image" => attached("image/"),
            "video" => attached("video/"),
            "sound" => attached("audio/"),
            "file" => attached(""),
            "poll" => "m.poll IS NOT NULL".into(),
            "snapshot" => "m.snapshot IS NOT NULL".into(),
            "sticker" => "m.stickers IS NOT NULL".into(),
            // Links have no preview here.
            _ => "0".into(),
        };
    }
    if let Some(pinned) = q.pinned {
        filter += if pinned { " AND m.pinned_at > 0" } else { " AND m.pinned_at IS NULL" };
    }
    for (id, comparison) in [(q.min, ">"), (q.max, "<")] {
        if let Some(id) = id {
            filter += &format!(" AND m.id {comparison} ?{}", bind(id.db().into()));
        }
    }
    let count = format!("SELECT count(*) FROM messages m WHERE {filter}");
    let total: u32 = cx.value(&count, rusqlite::params_from_iter(&params))?;
    let order = if q.oldest_first { "ASC" } else { "DESC" };
    filter += &format!(" ORDER BY m.id {order} LIMIT {PAGE} OFFSET {}", q.offset);
    let found = cx.messages(me, &filter, rusqlite::params_from_iter(&params))?;

    let mut threads: Vec<Snowflake> = Vec::new();
    let mut hits = Vec::with_capacity(found.len());
    for message in found {
        let is_thread = "SELECT id FROM channels WHERE id = ? AND kind IN (10, 11, 12)";
        threads.extend(cx.one(is_thread, [message.channel_id.db()], |r| r.id(0))?);
        let mut hit = serde_json::to_value(message)?;
        hit["hit"] = true.into();
        hits.push([hit]);
    }
    threads.sort_unstable();
    threads.dedup();
    let threads: Vec<_> =
        threads.into_iter().filter_map(|t| store::channel(cx, t).transpose()).collect::<anyhow::Result<_>>()?;
    Ok(Json(
        json!({"total_results": total, "messages": hits, "threads": threads, "doing_deep_historical_index": false}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_operators_are_plain_text() {
        assert_eq!(match_expression("hello wor").as_deref(), Some("\"hello\" \"wor\"*"));
        assert_eq!(
            match_expression("a\" OR content:x NEAR(").as_deref(),
            Some("\"a\" \"OR\" \"content\" \"x\" \"NEAR\"*")
        );
        assert_eq!(match_expression(" 🎉 "), None);
    }

    #[test]
    fn query_strings_are_decoded() {
        let q = Query::parse(Some("content=caf%C3%A9+noir%&author_id=1&author_id=2&has=link&offset=99999".into()));
        assert_eq!(q.content, "café noir%");
        assert_eq!(q.authors, [Snowflake(1), Snowflake(2)]);
        assert_eq!((q.has.len(), q.offset), (1, MAX_OFFSET));
    }
}
