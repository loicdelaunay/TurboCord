use super::{Rest, answer, edit, encode, upload::Uploaded};
use crate::{Error, Result};
use serde::{Deserialize, Serialize, ser::SerializeMap};
use std::time::Duration;
use turbocord_model::{Channel, Emoji, Message, MessageFlags, PollMedia, ReactionKind, Snowflake, User};

/// Which messages of a channel to read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Latest,
    Before(Snowflake),
    After(Snowflake),
    Around(Snowflake),
}

/// Who a message may notify. Everything it mentions when not given.
#[derive(Clone, Debug, Serialize)]
pub struct AllowedMentions {
    /// Among `users`, `roles` and `everyone`.
    pub parse: Vec<&'static str>,
    /// Whether to notify the author of the message replied to.
    pub replied_user: bool,
}

#[derive(Clone, Debug, Serialize)]
struct Reference {
    #[serde(rename = "type")]
    kind: u8,
    channel_id: Snowflake,
    message_id: Snowflake,
    #[serde(skip_serializing_if = "Option::is_none")]
    guild_id: Option<Snowflake>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NewPoll {
    #[serde(serialize_with = "question")]
    pub question: String,
    /// Up to 10, each with an optional emoji.
    #[serde(serialize_with = "answers")]
    pub answers: Vec<PollMedia>,
    /// In hours.
    pub duration: u32,
    pub allow_multiselect: bool,
}

fn question<S: serde::Serializer>(text: &str, s: S) -> Result<S::Ok, S::Error> {
    serde_json::json!({ "text": text }).serialize(s)
}

fn answers<S: serde::Serializer>(answers: &[PollMedia], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(answers.iter().map(|answer| {
        let mut media = serde_json::json!({ "text": answer.text });
        if let Some(emoji) = &answer.emoji {
            media["emoji"] = serde_json::json!({ "id": emoji.id, "name": emoji.name });
        }
        serde_json::json!({ "poll_media": media })
    }))
}

fn is_empty(flags: &MessageFlags) -> bool {
    flags.is_empty()
}

/// Without being asked, servers repeat the nonce but keep both messages.
fn enforced<S: serde::Serializer>(nonce: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
    let mut map = s.serialize_map(None)?;
    if let Some(nonce) = nonce {
        map.serialize_entry("nonce", nonce)?;
        map.serialize_entry("enforce_nonce", &true)?;
    }
    map.end()
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct NewMessage {
    pub content: String,
    /// See [`crate::nonce`]. The server is always asked to enforce it.
    #[serde(flatten, serialize_with = "enforced")]
    pub nonce: Option<String>,
    /// Only `SUPPRESS_EMBEDS`, `SUPPRESS_NOTIFICATIONS` and `IS_VOICE_MESSAGE` are accepted.
    #[serde(skip_serializing_if = "is_empty")]
    pub flags: MessageFlags,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_mentions: Option<AllowedMentions>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sticker_ids: Vec<Snowflake>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poll: Option<NewPoll>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_reference: Option<Reference>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) attachments: Vec<Uploaded>,
}

impl NewMessage {
    pub fn text(content: impl Into<String>) -> Self {
        Self { content: content.into(), nonce: Some(super::nonce()), ..Self::default() }
    }

    /// Makes this an answer to `message`, notifying its author only if `ping`.
    pub fn reply_to(mut self, channel: Snowflake, message: Snowflake, ping: bool) -> Self {
        self.message_reference = Some(Reference { kind: 0, channel_id: channel, message_id: message, guild_id: None });
        self.allowed_mentions = Some(AllowedMentions { parse: vec!["users", "roles", "everyone"], replied_user: ping });
        self
    }

    /// A copy of a message of another channel.
    pub fn forward(guild: Option<Snowflake>, channel: Snowflake, message: Snowflake) -> Self {
        let message_reference = Some(Reference { kind: 1, channel_id: channel, message_id: message, guild_id: guild });
        Self { nonce: Some(super::nonce()), message_reference, ..Self::default() }
    }
}

edit! {
    MessageEdit {
        content: String,
        flags: MessageFlags,
        /// Identifiers of the files to keep.
        attachments: Vec<KeptAttachment>,
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct KeptAttachment {
    pub id: Snowflake,
}

/// Filters of a search. Lists match any of their entries.
#[derive(Clone, Debug, Default)]
pub struct SearchQuery {
    pub content: String,
    pub authors: Vec<Snowflake>,
    pub mentions: Vec<Snowflake>,
    /// Ignored when searching a single conversation.
    pub channels: Vec<Snowflake>,
    /// Such as `image`, `video`, `sound`, `file`, `link`, `embed`, `sticker` or `poll`.
    pub has: Vec<String>,
    pub pinned: Option<bool>,
    /// Bounds in time, see [`Snowflake::from_timestamp_ms`].
    pub before: Option<Snowflake>,
    pub after: Option<Snowflake>,
    pub oldest_first: bool,
    pub by_relevance: bool,
    pub include_nsfw: bool,
    /// Results come by 25, up to 9975.
    pub offset: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchResults {
    /// Can exceed what paging reaches.
    pub total: u32,
    /// Without their reactions.
    pub messages: Vec<Message>,
    /// Where the results come from when these are threads.
    pub threads: Vec<Channel>,
}

answer! {
    Found {
        total_results: u32,
        /// Wrapped one by one in lists that used to hold their neighbours.
        messages: Vec<Vec<Message>>,
        threads: Vec<Channel>,
    }
}

impl Rest {
    /// Most recent first, 100 at most.
    pub async fn messages(&self, channel: Snowflake, page: Page, limit: u8) -> Result<Vec<Message>> {
        let call = self.get(format!("/channels/{channel}/messages")).query("limit", limit.clamp(1, 100));
        let call = match page {
            Page::Latest => call,
            Page::Before(id) => call.query("before", id),
            Page::After(id) => call.query("after", id),
            Page::Around(id) => call.query("around", id),
        };
        call.receive("messages").await
    }

    /// Messages of one channel leave in the order of the calls.
    pub async fn send_message(&self, channel: Snowflake, message: &NewMessage) -> Result<Message> {
        self.post(format!("/channels/{channel}/messages")).json(message).ordered().receive("message").await
    }

    pub async fn edit_message(&self, channel: Snowflake, message: Snowflake, edit: &MessageEdit) -> Result<Message> {
        self.patch(format!("/channels/{channel}/messages/{message}")).json(edit).receive("message").await
    }

    pub async fn delete_message(&self, channel: Snowflake, message: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{channel}/messages/{message}")).done().await
    }

    /// Deletes messages of a guild at once, for moderators. Official Discord
    /// keeps this for bots and answers [`Error::Unsupported`] here.
    pub async fn delete_messages(&self, channel: Snowflake, messages: &[Snowflake]) -> Result<()> {
        if self.endpoints().quirks.official {
            return Err(Error::Unsupported);
        }
        for chunk in messages.chunks(100) {
            match chunk {
                // Servers may want two at least.
                [one] => self.delete_message(channel, *one).await?,
                many => {
                    let body = serde_json::json!({ "messages": many });
                    self.post(format!("/channels/{channel}/messages/bulk-delete")).json(&body).done().await?;
                }
            }
        }
        Ok(())
    }

    /// Marks a channel read up to `message`.
    pub async fn ack(&self, channel: Snowflake, message: Snowflake) -> Result<()> {
        let body = serde_json::json!({ "token": null });
        self.post(format!("/channels/{channel}/messages/{message}/ack")).json(&body).done().await
    }

    /// Moves the read marker back, keeping `mentions` as the number of missed ones.
    pub async fn mark_unread(&self, channel: Snowflake, last_read: Snowflake, mentions: u32) -> Result<()> {
        let body = serde_json::json!({ "manual": true, "mention_count": mentions });
        self.post(format!("/channels/{channel}/messages/{last_read}/ack")).json(&body).done().await
    }

    /// Marks several channels read, each up to the given message. One by one on servers
    /// that do not know how to do it at once.
    pub async fn ack_many(&self, channels: &[(Snowflake, Snowflake)]) -> Result<()> {
        // More than this in one request is refused.
        for (i, chunk) in channels.chunks(100).enumerate() {
            let states: Vec<_> = chunk
                .iter()
                .map(|(channel, message)| {
                    serde_json::json!({ "channel_id": channel, "message_id": message, "read_state_type": 0 })
                })
                .collect();
            let body = serde_json::json!({ "read_states": states });
            match self.post("/read-states/ack-bulk").json(&body).done().await {
                Err(Error::Api { status: 404 | 405, .. }) => return self.ack_each(&channels[i * 100..]).await,
                told => told?,
            }
        }
        Ok(())
    }

    async fn ack_each(&self, channels: &[(Snowflake, Snowflake)]) -> Result<()> {
        for (channel, message) in channels {
            match self.ack(*channel, *message).await {
                // One that vanished meanwhile must not keep the others unread.
                Err(Error::Api { status: 403 | 404, .. }) => {}
                told => told?,
            }
        }
        Ok(())
    }

    pub async fn typing(&self, channel: Snowflake) -> Result<()> {
        self.post(format!("/channels/{channel}/typing")).done().await
    }

    /// The last messages that mention the account, 25 at a time.
    pub async fn mentions(&self, before: Option<Snowflake>) -> Result<Vec<Message>> {
        let call = self.get("/users/@me/mentions").query("limit", 25).query("roles", true).query("everyone", true);
        call.query_some("before", before).receive("mentions").await
    }

    // ---- Pins ----

    pub async fn pins(&self, channel: Snowflake) -> Result<Vec<Message>> {
        #[derive(Deserialize)]
        struct Pin {
            message: Message,
        }
        #[derive(Deserialize)]
        struct Pins {
            items: Vec<Pin>,
        }
        match self.get(format!("/channels/{channel}/messages/pins")).receive::<Pins>("pins").await {
            Ok(pins) => Ok(pins.items.into_iter().map(|p| p.message).collect()),
            // Older servers take "pins" for a message identifier, or know no such route.
            Err(Error::Api { status: 400 | 404 | 405, .. }) => {
                self.get(format!("/channels/{channel}/pins")).receive("pins").await
            }
            Err(e) => Err(e),
        }
    }

    pub async fn pin(&self, channel: Snowflake, message: Snowflake) -> Result<()> {
        self.put(format!("/channels/{channel}/pins/{message}")).done().await
    }

    pub async fn unpin(&self, channel: Snowflake, message: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{channel}/pins/{message}")).done().await
    }

    // ---- Reactions ----

    fn reaction(channel: Snowflake, message: Snowflake, emoji: &Emoji, tail: &str) -> String {
        format!("/channels/{channel}/messages/{message}/reactions/{}{tail}", encode(&emoji.reaction_key()))
    }

    pub async fn react(&self, channel: Snowflake, message: Snowflake, emoji: &Emoji) -> Result<()> {
        self.put(Self::reaction(channel, message, emoji, "/@me")).done().await
    }

    /// Removes our own reaction, or someone else's.
    pub async fn unreact(
        &self,
        channel: Snowflake,
        message: Snowflake,
        emoji: &Emoji,
        user: Option<Snowflake>,
    ) -> Result<()> {
        let who = user.map_or_else(|| "/@me".to_owned(), |user| format!("/{user}"));
        self.delete(Self::reaction(channel, message, emoji, &who)).done().await
    }

    /// Gives a super reaction, which takes a subscription on official Discord.
    pub async fn super_react(&self, channel: Snowflake, message: Snowflake, emoji: &Emoji) -> Result<()> {
        let call = self.put(Self::reaction(channel, message, emoji, "/@me"));
        call.query("type", ReactionKind::Burst.code()).done().await
    }

    pub async fn super_unreact(&self, channel: Snowflake, message: Snowflake, emoji: &Emoji) -> Result<()> {
        let tail = format!("/{}/@me", ReactionKind::Burst.code());
        self.delete(Self::reaction(channel, message, emoji, &tail)).done().await
    }

    /// Removes the reactions of everyone, for one emoji or for all of them.
    pub async fn clear_reactions(&self, channel: Snowflake, message: Snowflake, emoji: Option<&Emoji>) -> Result<()> {
        let path = match emoji {
            Some(emoji) => Self::reaction(channel, message, emoji, ""),
            None => format!("/channels/{channel}/messages/{message}/reactions"),
        };
        self.delete(path).done().await
    }

    pub async fn reactors(
        &self,
        channel: Snowflake,
        message: Snowflake,
        emoji: &Emoji,
        after: Option<Snowflake>,
    ) -> Result<Vec<User>> {
        let call = self.get(Self::reaction(channel, message, emoji, ""));
        call.query("limit", 100).query_some("after", after).receive("reactions").await
    }

    // ---- Polls ----

    /// Replaces our vote. An empty list withdraws it.
    pub async fn vote(&self, channel: Snowflake, message: Snowflake, answers: &[u32]) -> Result<()> {
        // Sent as strings by the official client, accepted as such everywhere.
        let answers: Vec<_> = answers.iter().map(u32::to_string).collect();
        let body = serde_json::json!({ "answer_ids": answers });
        self.put(format!("/channels/{channel}/polls/{message}/answers/@me")).json(&body).done().await
    }

    pub async fn voters(
        &self,
        channel: Snowflake,
        message: Snowflake,
        answer: u32,
        after: Option<Snowflake>,
    ) -> Result<Vec<User>> {
        #[derive(Deserialize)]
        struct Voters {
            users: Vec<User>,
        }
        let call = self.get(format!("/channels/{channel}/polls/{message}/answers/{answer}"));
        let voters: Voters = call.query("limit", 100).query_some("after", after).receive("voters").await?;
        Ok(voters.users)
    }

    pub async fn end_poll(&self, channel: Snowflake, message: Snowflake) -> Result<Message> {
        self.post(format!("/channels/{channel}/polls/{message}/expire")).receive("message").await
    }

    // ---- Search ----

    pub async fn search_guild(&self, guild: Snowflake, query: &SearchQuery) -> Result<SearchResults> {
        self.search(&format!("/guilds/{guild}/messages/search"), query, true).await
    }

    /// Searches a private conversation. For a channel of a guild, use the filter of [`Self::search_guild`].
    pub async fn search_channel(&self, channel: Snowflake, query: &SearchQuery) -> Result<SearchResults> {
        self.search(&format!("/channels/{channel}/messages/search"), query, false).await
    }

    async fn search(&self, path: &str, q: &SearchQuery, guild: bool) -> Result<SearchResults> {
        let build = || {
            let mut call = self.get(path.to_owned());
            for (name, list) in [("author_id", &q.authors), ("mentions", &q.mentions), ("channel_id", &q.channels)] {
                if guild || name != "channel_id" {
                    call = list.iter().fold(call, |call, id| call.query(name, id));
                }
            }
            call = q.has.iter().fold(call, |call, has| call.query("has", has));
            call.query_some("content", Some(q.content.trim()).filter(|c| !c.is_empty()))
                .query_some("pinned", q.pinned)
                .query_some("max_id", q.before)
                .query_some("min_id", q.after)
                .query_some("sort_by", q.by_relevance.then_some("relevance"))
                .query_some("sort_order", q.oldest_first.then_some("asc"))
                .query_some("include_nsfw", q.include_nsfw.then_some(true))
                .query_some("offset", Some(q.offset).filter(|o| *o > 0))
        };
        let found: Found = self.indexed("search results", build).await?;
        let messages = found.messages.into_iter().filter_map(|group| group.into_iter().next()).collect();
        Ok(SearchResults { total: found.total_results, messages, threads: found.threads })
    }

    /// Runs a search, waiting a little while the server builds its index.
    pub(super) async fn indexed<'a, T: serde::de::DeserializeOwned>(
        &'a self,
        what: &'static str,
        call: impl Fn() -> super::Call<'a>,
    ) -> Result<T> {
        #[derive(Deserialize, Default)]
        struct Pending {
            #[serde(default)]
            retry_after: f64,
        }
        for _ in 0..4 {
            let (status, body) = call().send().await?;
            if status != reqwest::StatusCode::ACCEPTED {
                return serde_json::from_slice(&body).map_err(|e| Error::decode(what, &e));
            }
            let pending: Pending = serde_json::from_slice(&body).unwrap_or_default();
            // No delay means "shortly", which Discord documents as five seconds.
            let wait = if pending.retry_after > 0.0 { pending.retry_after.min(10.0) } else { 5.0 };
            tokio::time::sleep(Duration::from_secs_f64(wait)).await;
        }
        Err(Error::Indexing)
    }
}
