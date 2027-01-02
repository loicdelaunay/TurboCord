//! What the user can ask a server. Each method goes to the instance of its
//! [`Key`], and to no other: identifiers next to it are on the same server.

use super::{Core, Inner};
use crate::state::Work;
use crate::{Change, Error, Form, InstanceId, Key, Location, Result, clock};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};
use turbocord_client::*;
use turbocord_model::*;

/// Methods that only forward a request.
macro_rules! forward {
    ($($(#[$m:meta])* $name:ident($at:ident $(, $arg:ident: $t:ty)*) -> $out:ty = |$rest:ident, $id:ident| $call:expr;)+) => {
        impl Core { $(
            $(#[$m])*
            #[allow(clippy::too_many_arguments)]
            pub async fn $name(&self, $at: Key $(, $arg: $t)*) -> Result<$out> {
                let $id = $at.id;
                self.request($at.instance, move |$rest| async move { $call.await }).await
            }
        )+ }
    };
}
pub(super) use forward;

forward! {
    // ---- Messages ----
    delete_message(channel, message: Snowflake) -> () = |rest, id| rest.delete_message(id, message);
    /// Hides or shows the previews of the links of a message.
    suppress_embeds(channel, message: Snowflake, flags: MessageFlags) -> Message = |rest, id| {
        let edit = MessageEdit { flags: Some(flags), ..Default::default() };
        async move { rest.edit_message(id, message, &edit).await }
    };
    /// Removes files of a message, given those to keep.
    keep_attachments(channel, message: Snowflake, kept: Vec<Snowflake>) -> Message = |rest, id| {
        let attachments = Some(kept.into_iter().map(|id| KeptAttachment { id }).collect());
        async move { rest.edit_message(id, message, &MessageEdit { attachments, ..Default::default() }).await }
    };
    /// For moderators, on self-hosted servers only.
    delete_messages(channel, messages: Vec<Snowflake>) -> () = |rest, id| rest.delete_messages(id, &messages);
    pins(channel) -> Vec<Message> = |rest, id| rest.pins(id);
    pin(channel, message: Snowflake) -> () = |rest, id| rest.pin(id, message);
    unpin(channel, message: Snowflake) -> () = |rest, id| rest.unpin(id, message);
    /// Removes someone else's reaction.
    remove_reaction(channel, message: Snowflake, emoji: Emoji, user: Snowflake) -> () =
        |rest, id| rest.unreact(id, message, &emoji, Some(user));
    /// Removes the reactions of everyone, for one emoji or for all.
    clear_reactions(channel, message: Snowflake, emoji: Option<Emoji>) -> () =
        |rest, id| rest.clear_reactions(id, message, emoji.as_ref());
    /// 100 at a time, `after` being the last one known.
    reactors(channel, message: Snowflake, emoji: Emoji, after: Option<Snowflake>) -> Vec<User> =
        |rest, id| rest.reactors(id, message, &emoji, after);
    /// Replaces our vote; an empty list withdraws it.
    vote(channel, message: Snowflake, answers: Vec<u32>) -> () = |rest, id| rest.vote(id, message, &answers);
    voters(channel, message: Snowflake, answer: u32, after: Option<Snowflake>) -> Vec<User> =
        |rest, id| rest.voters(id, message, answer, after);
    end_poll(channel, message: Snowflake) -> Message = |rest, id| rest.end_poll(id, message);

    // ---- Channels ----
    create_channel(guild, channel: ChannelEdit) -> Channel = |rest, id| rest.create_channel(id, &channel);
    /// Channels, threads and groups.
    edit_channel(channel, edit: ChannelEdit) -> Channel = |rest, id| rest.edit_channel(id, &edit);
    move_channels(guild, positions: Vec<ChannelPosition>) -> () = |rest, id| rest.move_channels(id, &positions);
    /// Also closes a private conversation, or leaves a group.
    delete_channel(channel) -> () = |rest, id| rest.delete_channel(id);
    leave_group_silently(channel) -> () = |rest, id| rest.leave_group_silently(id);
    set_overwrite(channel, overwrite: Overwrite) -> () = |rest, id| rest.set_overwrite(id, &overwrite);
    delete_overwrite(channel, target: Snowflake) -> () = |rest, id| rest.delete_overwrite(id, target);
    add_recipient(channel, user: Snowflake) -> () = |rest, id| rest.add_recipient(id, user);
    remove_recipient(channel, user: Snowflake) -> () = |rest, id| rest.remove_recipient(id, user);
    /// Names someone within a group, on self-hosted servers only.
    set_group_nick(channel, user: Snowflake, nick: Option<String>) -> () =
        |rest, id| rest.set_group_nick(id, user, nick.as_deref());
    thread_members(thread) -> Vec<ThreadMember> = |rest, id| rest.thread_members(id);
    add_thread_member(thread, user: Snowflake) -> () = |rest, id| rest.add_thread_member(id, user);
    remove_thread_member(thread, user: Snowflake) -> () = |rest, id| rest.remove_thread_member(id, user);
    create_thread(channel, thread: NewThread) -> Channel = |rest, id| rest.create_thread(id, &thread);
    create_thread_from(channel, message: Snowflake, name: String, auto_archive: Option<u32>) -> Channel =
        |rest, id| rest.create_thread_from(id, message, &name, auto_archive);
    create_post(forum, post: ForumPost, files: Vec<Upload>, progress: Option<Progress>) -> Channel =
        |rest, id| rest.create_post(id, &post, &files, progress);

    // ---- Guilds ----
    edit_guild(guild, edit: GuildEdit) -> Guild = |rest, id| rest.edit_guild(id, &edit);
    /// Joins a guild of the directory, without an invitation.
    join_guild(guild) -> () = |rest, id| rest.join_guild(id);
    leave_guild(guild) -> () = |rest, id| rest.leave_guild(id);
    delete_guild(guild) -> () = |rest, id| rest.delete_guild(id);
    audit_log(guild, query: AuditQuery) -> AuditLog = |rest, id| rest.audit_log(id, &query);
    scheduled_events(guild) -> Vec<ScheduledEvent> = |rest, id| rest.scheduled_events(id);
    create_scheduled_event(guild, event: ScheduledEventEdit) -> ScheduledEvent =
        |rest, id| rest.create_scheduled_event(id, &event);
    /// Also starts it, ends it or cancels it, with `status`.
    edit_scheduled_event(guild, event: Snowflake, edit: ScheduledEventEdit) -> ScheduledEvent =
        |rest, id| rest.edit_scheduled_event(id, event, &edit);
    delete_scheduled_event(guild, event: Snowflake) -> () = |rest, id| rest.delete_scheduled_event(id, event);
    /// Tells whether we are interested.
    follow_scheduled_event(guild, event: Snowflake, interested: bool) -> () =
        |rest, id| rest.follow_scheduled_event(id, event, interested);
    scheduled_event_users(guild, event: Snowflake, after: Option<Snowflake>) -> Vec<User> =
        |rest, id| rest.scheduled_event_users(id, event, after);
    /// The events we are interested in.
    followed_scheduled_events(guild) -> Vec<Snowflake> = |rest, id| rest.followed_scheduled_events(id);
    /// How many members have each role.
    role_counts(guild) -> HashMap<Snowflake, u32> = |rest, id| rest.role_counts(id);
    create_role(guild, role: RoleEdit) -> Role = |rest, id| rest.create_role(id, &role);
    edit_role(guild, role: Snowflake, edit: RoleEdit) -> Role = |rest, id| rest.edit_role(id, role, &edit);
    move_roles(guild, positions: Vec<(Snowflake, i32)>) -> () = |rest, id| rest.move_roles(id, &positions);
    delete_role(guild, role: Snowflake) -> () = |rest, id| rest.delete_role(id, role);
    create_invite(channel, invite: NewInvite) -> Invite = |rest, id| rest.create_invite(id, &invite);
    guild_invites(guild) -> Vec<Invite> = |rest, id| rest.guild_invites(id);
    channel_invites(channel) -> Vec<Invite> = |rest, id| rest.channel_invites(id);
    create_emoji(guild, name: String, image: ImageData) -> Emoji = |rest, id| rest.create_emoji(id, &name, &image);
    edit_emoji(guild, emoji: Snowflake, edit: EmojiEdit) -> Emoji = |rest, id| rest.edit_emoji(id, emoji, &edit);
    delete_emoji(guild, emoji: Snowflake) -> () = |rest, id| rest.delete_emoji(id, emoji);
    /// `tags` is the emoji it is suggested for.
    create_sticker(guild, name: String, description: String, tags: String, file: Upload) -> Sticker =
        |rest, id| rest.create_sticker(id, &name, &description, &tags, &file);
    edit_sticker(guild, sticker: Snowflake, edit: StickerEdit) -> Sticker =
        |rest, id| rest.edit_sticker(id, sticker, &edit);
    delete_sticker(guild, sticker: Snowflake) -> () = |rest, id| rest.delete_sticker(id, sticker);
    guild_webhooks(guild) -> Vec<Webhook> = |rest, id| rest.guild_webhooks(id);
    channel_webhooks(channel) -> Vec<Webhook> = |rest, id| rest.channel_webhooks(id);
    create_webhook(channel, name: String, avatar: Option<ImageData>) -> Webhook =
        |rest, id| rest.create_webhook(id, &name, avatar);
    edit_webhook(webhook, edit: WebhookEdit) -> Webhook = |rest, id| rest.edit_webhook(id, &edit);
    delete_webhook(webhook) -> () = |rest, id| rest.delete_webhook(id);

    // ---- Members. `reason` goes to the audit log, and may be empty ----
    /// Everyone, page by page, for those who manage members.
    browse_members(guild, query: MemberQuery) -> MemberPage = |rest, id| rest.browse_members(id, &query);
    member(guild, user: Snowflake) -> Member = |rest, id| rest.member(id, user);
    edit_member(guild, user: Snowflake, edit: MemberEdit, reason: String) -> Member =
        |rest, id| rest.because(&reason).edit_member(id, user, &edit);
    /// `None` goes back to the name of the account.
    set_own_nick(guild, nick: Option<String>) -> () = |rest, id| {
        let edit = OwnMemberEdit { nick: Some(nick), ..Default::default() };
        async move { rest.edit_own_member(id, &edit).await.map(drop) }
    };
    /// Our nickname and avatar in one guild.
    edit_own_member(guild, edit: OwnMemberEdit) -> Member = |rest, id| rest.edit_own_member(id, &edit);
    add_role(guild, user: Snowflake, role: Snowflake) -> () = |rest, id| rest.add_role(id, user, role);
    remove_role(guild, user: Snowflake, role: Snowflake) -> () = |rest, id| rest.remove_role(id, user, role);
    kick(guild, user: Snowflake, reason: String) -> () = |rest, id| rest.because(&reason).kick(id, user);
    /// Also deletes what they wrote in the last `delete_seconds`, up to 7 days.
    ban(guild, user: Snowflake, delete_seconds: u32, reason: String) -> () =
        |rest, id| rest.because(&reason).ban(id, user, delete_seconds);
    unban(guild, user: Snowflake) -> () = |rest, id| rest.unban(id, user);
    /// 1000 at a time, by identifier.
    bans(guild, after: Option<Snowflake>) -> Vec<Ban> = |rest, id| rest.bans(id, after);
    search_bans(guild, query: String) -> Vec<Ban> = |rest, id| rest.search_bans(id, &query);

    // ---- People ----
    /// With what is specific to a guild we share.
    profile(user, guild: Option<Snowflake>) -> Profile = |rest, id| rest.profile(id, guild);
    note(user) -> String = |rest, id| rest.note(id);
    set_note(user, note: String) -> () = |rest, id| rest.set_note(id, &note);
    /// Asks someone to be a friend, or accepts what they asked.
    add_friend(user) -> () = |rest, id| rest.add_friend(id);
    block(user) -> () = |rest, id| rest.block(id);
    /// Ends a friendship, a request in either direction, or a block.
    remove_relationship(user) -> () = |rest, id| rest.remove_relationship(id);
    set_friend_nickname(user, nickname: Option<String>) -> () =
        |rest, id| rest.set_friend_nickname(id, nickname.as_deref());
}

/// Methods about the account of an instance.
impl Core {
    pub async fn create_guild(&self, instance: InstanceId, name: String, icon: Option<ImageData>) -> Result<Guild> {
        self.request(instance, move |rest| async move { rest.create_guild(&name, icon).await }).await
    }

    /// Looks at an invitation without accepting it.
    pub async fn invite(&self, instance: InstanceId, code: String) -> Result<Invite> {
        self.request(instance, move |rest| async move { rest.invite(&code).await }).await
    }

    pub async fn accept_invite(&self, instance: InstanceId, code: String) -> Result<Invite> {
        let session = self.session(instance).ok();
        self.request(instance, move |rest| async move { rest.accept_invite(&code, session.as_deref()).await }).await
    }

    /// Looks at an invitation of a server where we have no account.
    pub async fn invite_at(&self, endpoints: Endpoints, code: String) -> Result<Invite> {
        let rest = Rest::new(endpoints, None, RestOptions { locale: Some(self.0.locale()), inspector: None })?;
        Ok(self.run(async move { rest.invite(&code).await }).await??)
    }

    /// The guilds that chose to be found on a server.
    pub async fn discover_guilds(&self, instance: InstanceId, query: String, offset: u32) -> Result<Directory> {
        self.request(instance, move |rest| async move { rest.discover_guilds(&query, offset).await }).await
    }

    pub async fn instance_info(&self, instance: InstanceId) -> Result<InstanceInfo> {
        self.request(instance, |rest| async move { rest.instance_info().await }).await
    }

    /// The invitations to create an account, for the administrators of a server.
    pub async fn instance_invites(&self, instance: InstanceId) -> Result<Vec<InstanceInvite>> {
        self.request(instance, |rest| async move { rest.instance_invites().await }).await
    }

    pub async fn create_instance_invite(
        &self,
        instance: InstanceId,
        invite: NewInstanceInvite,
    ) -> Result<InstanceInvite> {
        self.request(instance, move |rest| async move { rest.create_instance_invite(&invite).await }).await
    }

    pub async fn delete_instance_invite(&self, instance: InstanceId, code: String) -> Result<()> {
        self.request(instance, move |rest| async move { rest.delete_instance_invite(&code).await }).await
    }

    pub async fn revoke_invite(&self, instance: InstanceId, code: String) -> Result<()> {
        self.request(instance, move |rest| async move { rest.revoke_invite(&code).await }).await
    }

    /// By user name.
    pub async fn request_friend(&self, instance: InstanceId, name: String) -> Result<()> {
        self.request(instance, move |rest| async move { rest.request_friend(&name).await }).await
    }

    /// Keeps the token that replaces the current one, already in use for requests,
    /// and stays connected.
    async fn renew_token(&self, instance: InstanceId, token: Token) -> Result<()> {
        let Some(name) = self.read(|s| s.instance(instance).map(|i| i.config.secret_name())) else { return Ok(()) };
        let inner = self.0.clone();
        self.run(async move {
            let (secrets, copy) = (inner.secrets.clone(), token.clone());
            let _ = tokio::task::spawn_blocking(move || secrets.set(&name, &copy)).await;
            inner.check_secrets();
            let connected = inner.links.lock().get(&instance).map(|link| link.gateway.set_token(token)).is_some();
            if !connected {
                // The server was quicker to close the connection of the former token.
                Inner::connect(inner, instance).await;
            }
        })
        .await
    }

    pub async fn edit_account(&self, instance: InstanceId, edit: AccountEdit) -> Result<User> {
        let (user, token) = self.request(instance, move |rest| async move { rest.edit_account(&edit).await }).await?;
        if let Some(token) = token {
            // Changing the password ends every session but this one.
            self.renew_token(instance, token).await?;
        }
        self.0.update(|state, fx| {
            state.apply(instance, Event::UserUpdate(Box::new(user.clone())), fx);
        });
        Ok(user)
    }

    pub async fn edit_profile(&self, instance: InstanceId, edit: ProfileEdit) -> Result<()> {
        self.request(instance, move |rest| async move { rest.edit_profile(&edit).await }).await
    }

    /// Who may write to us and ask to be our friend, and whether they see what we play.
    pub async fn edit_privacy(&self, instance: InstanceId, edit: SettingsEdit) -> Result<()> {
        let sent = edit.clone();
        self.request(instance, move |rest| async move { rest.edit_settings(&sent).await }).await?;
        if let Some(instance) = self.0.state.write().instance_mut(instance) {
            let patch = UserSettingsPatch {
                restricted_guilds: edit.restricted_guilds,
                default_guilds_restricted: edit.default_guilds_restricted,
                friend_source_flags: edit.friend_source_flags,
                show_current_game: edit.show_current_game,
                ..Default::default()
            };
            patch.apply(&mut instance.account);
        }
        // What we play may be hidden from now on, or shown again.
        self.0.show_status(instance);
        self.0.changes.send([Change::Instances], []);
        Ok(())
    }

    /// Everywhere the account is logged in, connected or not.
    pub async fn login_sessions(&self, instance: InstanceId) -> Result<Vec<AccountSession>> {
        self.request(instance, |rest| async move { rest.sessions().await }).await
    }

    pub async fn end_login_sessions(
        &self,
        instance: InstanceId,
        sessions: Vec<String>,
        password: Password,
    ) -> Result<()> {
        self.request(instance, move |rest| async move { rest.end_sessions(&sessions, &password).await }).await
    }

    /// Answers [`turbocord_client::Error::MfaRequired`]. The action can then be tried again.
    pub async fn verify_mfa(
        &self,
        instance: InstanceId,
        challenge: MfaChallenge,
        method: MfaMethod,
        code: String,
    ) -> Result<()> {
        self.request(instance, move |rest| async move { rest.verify_mfa(&challenge, method, &code).await }).await
    }

    /// Asks for a second factor at each login from now on, see
    /// [`turbocord_client::auth::totp_secret`]. Not for official Discord.
    pub async fn enable_totp(
        &self,
        instance: InstanceId,
        password: Password,
        secret: String,
        code: String,
    ) -> Result<Vec<BackupCode>> {
        let work = move |rest: Rest| async move { rest.enable_totp(&password, &secret, &code).await };
        let (token, codes) = self.request(instance, work).await?;
        self.renew_token(instance, token).await?;
        Ok(codes)
    }

    /// Answers [`turbocord_client::Error::MfaRequired`] first, as the two following ones.
    pub async fn disable_totp(&self, instance: InstanceId) -> Result<()> {
        let token = self.request(instance, |rest| async move { rest.disable_totp().await }).await?;
        self.renew_token(instance, token).await
    }

    pub async fn renew_backup_codes(&self, instance: InstanceId, password: Password) -> Result<Vec<BackupCode>> {
        self.request(instance, move |rest| async move { rest.renew_backup_codes(&password).await }).await
    }

    /// Deletes the account from its server for good, then forgets it here.
    pub async fn delete_account(&self, instance: InstanceId, password: Password) -> Result<()> {
        self.request(instance, move |rest| async move { rest.delete_account(&password).await }).await?;
        self.remove_instance(instance).await
    }

    /// Renews expired addresses of attachments.
    pub async fn refresh_urls(&self, instance: InstanceId, urls: Vec<String>) -> Result<Vec<(String, String)>> {
        self.request(instance, move |rest| async move { rest.refresh_urls(&urls).await }).await
    }

    /// The last messages that call us, on every guild. Most recent first.
    pub async fn mentions(&self, instance: InstanceId, before: Option<Snowflake>) -> Result<Vec<Message>> {
        self.request(instance, move |rest| async move { rest.mentions(before).await }).await
    }

    /// The conversation with someone, or a new group with several.
    pub async fn private_channel(&self, instance: InstanceId, users: Vec<Snowflake>) -> Result<Key> {
        let channel = self.request(instance, move |rest| async move { rest.open_dm(&users).await }).await?;
        let key = Key::new(instance, channel.id);
        self.0.update(|state, fx| {
            state.apply(instance, Event::ChannelCreate(Box::new(channel)), fx);
        });
        Ok(key)
    }

    /// Same, and goes there.
    pub async fn open_private_channel(&self, instance: InstanceId, users: Vec<Snowflake>) -> Result<Key> {
        let key = self.private_channel(instance, users).await?;
        self.go(Location::Channel(key));
        Ok(key)
    }

    /// Searches a guild, or a private conversation. The threads found can be opened.
    pub async fn search(&self, place: Key, query: SearchQuery) -> Result<SearchResults> {
        let guild = self.read(|s| s.guild(place).is_some());
        let found = self.request(place.instance, move |rest| async move {
            if guild { rest.search_guild(place.id, &query).await } else { rest.search_channel(place.id, &query).await }
        });
        let found = found.await?;
        let mut state = self.0.state.write();
        for thread in &found.threads {
            state.learn_thread(place.instance, thread.clone());
        }
        Ok(found)
    }

    pub async fn join_thread(&self, thread: Key) -> Result<()> {
        self.request(thread.instance, move |rest| async move { rest.join_thread(thread.id).await }).await?;
        self.follow(thread, true);
        Ok(())
    }

    pub async fn leave_thread(&self, thread: Key) -> Result<()> {
        self.request(thread.instance, move |rest| async move { rest.leave_thread(thread.id).await }).await?;
        self.follow(thread, false);
        Ok(())
    }

    fn follow(&self, thread: Key, follow: bool) {
        self.0.update(|state, fx| {
            let Some(guild) = state.guild_of(thread) else { return };
            let shown = state.shown(thread.instance);
            if let Some(instance) = state.instance_mut(thread.instance) {
                instance.membership_changed(guild.id, thread.id, follow.then(ThreadMember::default), &shown, fx);
            }
            state.settle(thread.instance, fx);
        });
    }

    // ---- Notifications ----

    /// Mutes a channel, a category, a guild or a private conversation, for a
    /// while or until told otherwise.
    pub async fn mute(&self, target: Key, duration: Option<Duration>) -> Result<()> {
        let until = duration.map(|d| clock::now_ms() + d.as_millis() as u64);
        let config = until.zip(duration).map(|(until, duration)| MuteConfig {
            end_time: clock::to_iso(until),
            selected_time_window: duration.as_secs() as u32,
        });
        self.set_muted(target, true, config).await
    }

    pub async fn unmute(&self, target: Key) -> Result<()> {
        self.set_muted(target, false, None).await
    }

    async fn set_muted(&self, target: Key, muted: bool, config: Option<MuteConfig>) -> Result<()> {
        if self.read(|s| s.guild(target).is_some()) {
            let edit = NotificationEdit { muted: Some(muted), mute_config: Some(config), ..Default::default() };
            return self.edit_notifications(target.instance, Some(target.id), edit).await;
        }
        let edit = ChannelNotificationEdit { muted: Some(muted), mute_config: Some(config), ..Default::default() };
        self.edit_channel_notifications(target, edit).await
    }

    /// What a guild notifies of, or private conversations with `None`.
    pub async fn edit_notifications(
        &self,
        instance: InstanceId,
        guild: Option<Snowflake>,
        edit: NotificationEdit,
    ) -> Result<()> {
        let answer =
            self.request(instance, move |rest| async move { rest.edit_notifications(guild, &edit).await }).await?;
        self.0.update(|state, fx| {
            if let Some(instance) = state.instance_mut(instance) {
                instance.set_guild_settings(GuildNotificationSettings { guild_id: guild, ..answer });
            }
            fx.work.push(Work::Mutes);
            state.recount(instance, guild, fx);
        });
        Ok(())
    }

    pub async fn edit_channel_notifications(&self, channel: Key, edit: ChannelNotificationEdit) -> Result<()> {
        let guild = self.read(|s| s.guild_of(channel)).map(|g| g.id);
        let channel_overrides = Some(BTreeMap::from([(channel.id, edit)]));
        let edit = NotificationEdit { channel_overrides, ..Default::default() };
        self.edit_notifications(channel.instance, guild, edit).await
    }

    // ---- Applications ----

    fn session(&self, instance: InstanceId) -> Result<String> {
        self.0.links.lock().get(&instance).and_then(|l| l.gateway.session_id()).ok_or(Error::LoggedOut)
    }

    fn context(&self, channel: Key, application: Snowflake) -> Result<InteractionContext> {
        Ok(InteractionContext {
            application_id: application,
            channel_id: channel.id,
            guild_id: self.read(|s| s.guild_of(channel)).map(|g| g.id),
            session_id: self.session(channel.instance)?,
            nonce: nonce(),
        })
    }

    /// The commands usable in a channel, remembered until they change.
    pub async fn commands(&self, channel: Key) -> Result<Arc<AppCommandIndex>> {
        let guild = self.read(|s| s.guild_of(channel));
        let place = guild.unwrap_or(channel).id;
        let known = self.0.links.lock().get(&channel.instance).and_then(|l| l.commands.get(&place).cloned());
        if let Some(known) = known {
            return Ok(known);
        }
        let index = self.request(channel.instance, move |rest| async move {
            if guild.is_some() { rest.guild_commands(place).await } else { rest.channel_commands(place).await }
        });
        let index = Arc::new(index.await?);
        if let Some(link) = self.0.links.lock().get_mut(&channel.instance) {
            const MAX_INDEXES: usize = 8;
            if link.commands.len() >= MAX_INDEXES {
                link.commands.clear();
            }
            link.commands.insert(place, index.clone());
        }
        Ok(index)
    }

    /// Those already received, see [`Self::commands`].
    pub fn known_commands(&self, channel: Key) -> Option<Arc<AppCommandIndex>> {
        let place = self.read(|s| s.guild_of(channel)).unwrap_or(channel).id;
        self.0.links.lock().get(&channel.instance)?.commands.get(&place).cloned()
    }

    /// Returns a nonce, repeated in [`crate::Notice::InteractionFailed`]. The answer is
    /// a message.
    pub async fn run_command(
        &self,
        channel: Key,
        command: AppCommand,
        options: Vec<OptionValue>,
        target: Option<Snowflake>,
    ) -> Result<String> {
        let context = self.context(channel, command.application_id)?;
        let nonce = context.nonce.clone();
        self.request(channel.instance, move |rest| async move {
            rest.run_command(&context, &command, &options, target).await
        })
        .await?;
        Ok(nonce)
    }

    /// Returns a nonce, repeated in [`crate::Notice::Autocomplete`].
    pub async fn autocomplete(&self, channel: Key, command: AppCommand, options: Vec<OptionValue>) -> Result<String> {
        let context = self.context(channel, command.application_id)?;
        let nonce = context.nonce.clone();
        self.request(
            channel.instance,
            move |rest| async move { rest.autocomplete(&context, &command, &options).await },
        )
        .await?;
        Ok(nonce)
    }

    /// The same with files, to which the options of kind 11 refer by position,
    /// their value being 0 for the first one.
    pub async fn run_command_with_files(
        &self,
        channel: Key,
        command: AppCommand,
        options: Vec<OptionValue>,
        files: Vec<Upload>,
        progress: Option<Progress>,
    ) -> Result<String> {
        let context = self.context(channel, command.application_id)?;
        let nonce = context.nonce.clone();
        self.request(channel.instance, move |rest| async move {
            rest.run_command_with_files(&context, &command, &options, &files, progress).await
        })
        .await?;
        Ok(nonce)
    }

    /// Presses the button or chooses in the menu named `custom_id` of a message in memory.
    pub async fn interact(
        &self,
        channel: Key,
        message: Snowflake,
        custom_id: String,
        values: Vec<String>,
    ) -> Result<String> {
        let found = self.read(|state| {
            let message = &state.message(channel, message)?.message;
            let kind = message.components.iter().find_map(|c| c.find(&custom_id))?.kind();
            // A bot and its application share their identifier.
            Some((message.application_id.unwrap_or(message.author.id), message.flags, kind))
        });
        let (application, flags, kind) = found.ok_or(Error::NotFound)?;
        self.use_component(channel, application, (message, flags), kind, custom_id, values).await
    }

    /// Presses a button (`kind` 2) or chooses in a menu of a message.
    pub async fn use_component(
        &self,
        channel: Key,
        application: Snowflake,
        message: (Snowflake, MessageFlags),
        kind: u8,
        custom_id: String,
        values: Vec<String>,
    ) -> Result<String> {
        let context = self.context(channel, application)?;
        let nonce = context.nonce.clone();
        self.request(channel.instance, move |rest| async move {
            rest.use_component(&context, message, kind, &custom_id, &values).await
        })
        .await?;
        Ok(nonce)
    }

    /// Answers a [`Form`]. `components` mirrors its own, with the value of each field.
    pub async fn submit_form(&self, form: &Form, components: serde_json::Value) -> Result<()> {
        let context = self.context(form.channel, form.application)?;
        let (modal, custom_id) = (form.id, form.custom_id.clone());
        self.request(form.channel.instance, move |rest| async move {
            rest.submit_modal(&context, modal, &custom_id, components).await
        })
        .await
    }

    /// Tells the interface to draw a channel again, after something it alone knows changed.
    pub fn redraw(&self, channel: Key) {
        self.0.changes.send([Change::Messages(channel)], []);
    }
}
