//! Channels, threads, forums and private conversations.

use super::{NewMessage, Progress, Rest, Upload, answer, edit, upload};
use crate::{Error, Result};
use serde::Serialize;
use turbocord_model::{
    CallInfo, Channel, ChannelFlags, ChannelKind, DefaultReaction, ForumTag, Message, Overwrite, Snowflake,
    ThreadMember,
};

edit! {
    /// Creates or changes a channel, a thread or a group conversation.
    ChannelEdit {
        name: String,
        #[serde(rename = "type")]
        kind: ChannelKind,
        topic: Option<String>,
        nsfw: bool,
        parent_id: Option<Snowflake>,
        position: i32,
        rate_limit_per_user: u32,
        permission_overwrites: Vec<Overwrite>,
        bitrate: u32,
        user_limit: u32,
        /// Forums only. A tag whose identifier is zero is created.
        #[serde(serialize_with = "tags")]
        available_tags: Vec<ForumTag>,
        /// For new threads, in minutes.
        default_auto_archive_duration: u32,
        /// Slow mode of new threads, in seconds.
        default_thread_rate_limit_per_user: u32,
        /// Forums only, as is what follows: 0 by last message, 1 by creation date.
        default_sort_order: Option<u8>,
        /// 0 not set, 1 a list, 2 a gallery.
        default_forum_layout: u8,
        default_reaction_emoji: Option<DefaultReaction>,
        flags: ChannelFlags,
        // Threads.
        archived: bool,
        locked: bool,
        invitable: bool,
        auto_archive_duration: u32,
        applied_tags: Vec<Snowflake>,
        // Group conversations.
        owner: Snowflake,
        icon: Option<super::ImageData>,
    }
}

fn tags<S: serde::Serializer>(tags: &Option<Vec<ForumTag>>, s: S) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Tag<'a> {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<Snowflake>,
        name: &'a str,
        moderated: bool,
        emoji_id: Option<Snowflake>,
        emoji_name: Option<&'a str>,
    }
    s.collect_seq(tags.iter().flatten().map(|tag| Tag {
        id: Some(tag.id).filter(|id| id.0 != 0),
        name: &tag.name,
        moderated: tag.moderated,
        emoji_id: tag.emoji_id,
        emoji_name: tag.emoji_name.as_deref(),
    }))
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ChannelPosition {
    pub id: Snowflake,
    pub position: i32,
    /// `Some(None)` takes the channel out of its category.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Option<Snowflake>>,
    /// Copies the permissions of the new category.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lock_permissions: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct NewThread {
    pub name: String,
    /// Minutes without activity before it leaves the list: 60, 1440, 4320 or 10080.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_archive_duration: Option<u32>,
    #[serde(rename = "type")]
    pub kind: ChannelKind,
    /// Private threads: whether everyone may add people.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitable: Option<bool>,
}

/// A thread of a forum, with its first message.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ForumPost {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_archive_duration: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub applied_tags: Vec<Snowflake>,
    pub message: NewMessage,
}

/// Which threads of a channel or forum to list.
#[derive(Clone, Debug, Default)]
pub struct ThreadQuery {
    pub name: Option<String>,
    pub tags: Vec<Snowflake>,
    /// Keep threads having every tag, rather than at least one.
    pub all_tags: bool,
    pub archived: Option<bool>,
    /// By creation date, instead of by last message.
    pub by_creation: bool,
    pub oldest_first: bool,
    /// Results come by 25, up to 9975.
    pub offset: u32,
}

answer! {
    ThreadList {
        threads: Vec<Channel>,
        /// Ours, in those we joined.
        members: Vec<ThreadMember>,
        /// First message of each thread, in forums only.
        first_messages: Vec<Message>,
        total_results: u32,
        has_more: bool,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArchivedThreads {
    Public,
    /// Every private one, for moderators.
    Private,
    /// The private ones we are in.
    JoinedPrivate,
}

impl Rest {
    pub async fn channel(&self, channel: Snowflake) -> Result<Channel> {
        self.get(format!("/channels/{channel}")).receive("channel").await
    }

    /// Those we can see. Not needed with the gateway, which gives them with the guild.
    pub async fn channels(&self, guild: Snowflake) -> Result<Vec<Channel>> {
        self.get(format!("/guilds/{guild}/channels")).receive("channels").await
    }

    pub async fn create_channel(&self, guild: Snowflake, channel: &ChannelEdit) -> Result<Channel> {
        self.post(format!("/guilds/{guild}/channels")).json(channel).receive("channel").await
    }

    /// Also for threads and group conversations.
    pub async fn edit_channel(&self, channel: Snowflake, edit: &ChannelEdit) -> Result<Channel> {
        self.patch(format!("/channels/{channel}")).json(edit).receive("channel").await
    }

    pub async fn move_channels(&self, guild: Snowflake, positions: &[ChannelPosition]) -> Result<()> {
        self.patch(format!("/guilds/{guild}/channels")).json(&positions).done().await
    }

    /// Deletes a channel or thread; closes a private conversation; leaves a group.
    pub async fn delete_channel(&self, channel: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{channel}")).done().await
    }

    /// Leaves a group without telling the others.
    pub async fn leave_group_silently(&self, channel: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{channel}")).query("silent", true).done().await
    }

    pub async fn set_overwrite(&self, channel: Snowflake, overwrite: &Overwrite) -> Result<()> {
        self.put(format!("/channels/{channel}/permissions/{}", overwrite.id)).json(overwrite).done().await
    }

    pub async fn delete_overwrite(&self, channel: Snowflake, target: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{channel}/permissions/{target}")).done().await
    }

    // ---- Private conversations ----

    /// Opens the conversation with one person, or creates a group with several.
    pub async fn open_dm(&self, users: &[Snowflake]) -> Result<Channel> {
        self.post("/users/@me/channels").json(&serde_json::json!({ "recipients": users })).receive("channel").await
    }

    /// Adding someone to a conversation between two people creates a new group.
    pub async fn add_recipient(&self, channel: Snowflake, user: Snowflake) -> Result<()> {
        self.put(format!("/channels/{channel}/recipients/{user}")).json(&serde_json::json!({})).done().await
    }

    /// Accepts the conversation that a stranger started, which then joins the others.
    pub async fn accept_request(&self, channel: Snowflake) -> Result<Channel> {
        const ACCEPTED: u8 = 2;
        let body = serde_json::json!({ "consent_status": ACCEPTED });
        self.put(format!("/channels/{channel}/recipients/@me")).json(&body).receive("channel").await
    }

    /// Refuses it: the conversation disappears. They are not told.
    pub async fn refuse_request(&self, channel: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{channel}/recipients/@me")).done().await
    }

    /// Names someone within a group, or goes back to their own name. Official
    /// Discord has no request for this: [`Error::Unsupported`].
    pub async fn set_group_nick(&self, channel: Snowflake, user: Snowflake, nick: Option<&str>) -> Result<()> {
        if self.endpoints().quirks.official {
            return Err(Error::Unsupported);
        }
        let body = serde_json::json!({ "nick": nick });
        self.put(format!("/channels/{channel}/recipients/{user}")).json(&body).done().await
    }

    pub async fn remove_recipient(&self, channel: Snowflake, user: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{channel}/recipients/{user}")).done().await
    }

    // ---- Calls ----

    /// Whether we may call there (U). Being in the call is a matter of the gateway.
    pub async fn call_info(&self, channel: Snowflake) -> Result<CallInfo> {
        self.get(format!("/channels/{channel}/call")).receive("call").await
    }

    /// Calls everybody of a conversation, or only some of them (U). We have to be in the call.
    pub async fn ring(&self, channel: Snowflake, people: Option<&[Snowflake]>) -> Result<()> {
        let body = serde_json::json!({ "recipients": people });
        self.post(format!("/channels/{channel}/call/ring")).json(&body).done().await
    }

    /// Stops calling some people. We only refuse for ourselves outside of the call (U).
    pub async fn stop_ringing(&self, channel: Snowflake, people: &[Snowflake]) -> Result<()> {
        let body = serde_json::json!({ "recipients": people });
        self.post(format!("/channels/{channel}/call/stop-ringing")).json(&body).done().await
    }

    // ---- Threads ----

    pub async fn create_thread(&self, channel: Snowflake, thread: &NewThread) -> Result<Channel> {
        self.post(format!("/channels/{channel}/threads")).json(thread).receive("thread").await
    }

    pub async fn create_thread_from(
        &self,
        channel: Snowflake,
        message: Snowflake,
        name: &str,
        auto_archive_duration: Option<u32>,
    ) -> Result<Channel> {
        let mut body = serde_json::json!({ "name": name });
        if let Some(minutes) = auto_archive_duration {
            body["auto_archive_duration"] = minutes.into();
        }
        self.post(format!("/channels/{channel}/messages/{message}/threads")).json(&body).receive("thread").await
    }

    pub async fn create_post(
        &self,
        forum: Snowflake,
        post: &ForumPost,
        files: &[Upload],
        progress: Option<Progress>,
    ) -> Result<Channel> {
        let path = format!("/channels/{forum}/threads");
        let mut post = post.clone();
        // Only plain messages have one.
        post.message.nonce = None;
        if files.is_empty() {
            return self.post(path).json(&post).receive("thread").await;
        }
        if let Some(sent) = self.upload(forum, files, progress.clone()).await? {
            post.message.attachments = sent.files();
            let thread = self.post(path).json(&post).receive("thread").await?;
            sent.used();
            return Ok(thread);
        }
        post.message.attachments = upload::inline(files);
        let form = upload::with_files(&post, files, progress).await?;
        self.post(path).form(form).receive("thread").await
    }

    pub async fn join_thread(&self, thread: Snowflake) -> Result<()> {
        self.put(format!("/channels/{thread}/thread-members/@me")).done().await
    }

    pub async fn thread_members(&self, thread: Snowflake) -> Result<Vec<ThreadMember>> {
        self.get(format!("/channels/{thread}/thread-members")).receive("thread members").await
    }

    pub async fn add_thread_member(&self, thread: Snowflake, user: Snowflake) -> Result<()> {
        self.put(format!("/channels/{thread}/thread-members/{user}")).done().await
    }

    pub async fn remove_thread_member(&self, thread: Snowflake, user: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{thread}/thread-members/{user}")).done().await
    }

    pub async fn leave_thread(&self, thread: Snowflake) -> Result<()> {
        self.delete(format!("/channels/{thread}/thread-members/@me")).done().await
    }

    /// `before` is the archive date of the last known thread, or its identifier
    /// for [`ArchivedThreads::JoinedPrivate`].
    pub async fn archived_threads(
        &self,
        channel: Snowflake,
        which: ArchivedThreads,
        before: Option<&str>,
    ) -> Result<ThreadList> {
        let tail = match which {
            ArchivedThreads::Public => "threads/archived/public",
            ArchivedThreads::Private => "threads/archived/private",
            ArchivedThreads::JoinedPrivate => "users/@me/threads/archived/private",
        };
        let call = self.get(format!("/channels/{channel}/{tail}"));
        call.query("limit", 50).query_some("before", before).receive("threads").await
    }

    /// Lists or searches the posts of a forum, or the threads of a channel.
    pub async fn search_threads(&self, channel: Snowflake, q: &ThreadQuery) -> Result<ThreadList> {
        let found = self
            .indexed("threads", || {
                let call = self.get(format!("/channels/{channel}/threads/search"));
                q.tags
                    .iter()
                    .fold(call, |call, tag| call.query("tag", tag))
                    .query_some("tag_setting", (q.all_tags && !q.tags.is_empty()).then_some("match_all"))
                    .query_some("name", q.name.as_deref().map(str::trim).filter(|n| !n.is_empty()))
                    .query_some("archived", q.archived)
                    .query("sort_by", if q.by_creation { "creation_time" } else { "last_message_time" })
                    .query("sort_order", if q.oldest_first { "asc" } else { "desc" })
                    .query("limit", 25)
                    .query_some("offset", Some(q.offset).filter(|o| *o > 0))
            })
            .await;
        match found {
            // Self-hosted servers often have archived threads but no search.
            Err(Error::Api { status: 404 | 405, .. }) if !self.endpoints().quirks.official && q.offset == 0 => {
                self.archived_threads(channel, ArchivedThreads::Public, None).await
            }
            found => found,
        }
    }
}
