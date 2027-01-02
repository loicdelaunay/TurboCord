//! Ignoring someone, answering strangers, super reactions and our tag.

use super::Core;
use crate::{Error, InstanceId, Key, Result};
use turbocord_model::{Emoji, Event, ReactionKind, Relationship, Snowflake, gateway::ReactionEvent};

impl Core {
    /// Folds what someone writes and silences them, without telling them, or the reverse.
    pub async fn ignore(&self, user: Key, ignored: bool) -> Result<()> {
        self.request(user.instance, move |rest| async move { rest.ignore(user.id, ignored).await }).await?;
        // At once: the event that follows says the same.
        self.0.update(|state, fx| {
            let Some(instance) = state.instance(user.instance) else { return };
            let known = instance.relationships.get(&user.id).cloned();
            let new = Relationship { id: user.id, user_ignored: ignored, ..known.unwrap_or_default() };
            let event = if new.user_ignored || new.kind != Default::default() {
                Event::RelationshipUpdate(Box::new(new))
            } else {
                Event::RelationshipRemove(Box::new(new))
            };
            state.apply(user.instance, event, fx);
        });
        Ok(())
    }

    /// Accepts the conversation that a stranger started, which then is one like the others.
    pub async fn accept_request(&self, channel: Key) -> Result<()> {
        let accepted =
            self.request(channel.instance, move |rest| async move { rest.accept_request(channel.id).await }).await?;
        // Some of its fields may be missing: only what it became matters.
        self.0.update(|state, fx| {
            let known = state.channel(channel).cloned();
            let mut now = known.unwrap_or(accepted);
            (now.is_message_request, now.is_spam) = (false, false);
            state.apply(channel.instance, Event::ChannelUpdate(Box::new(now)), fx);
        });
        Ok(())
    }

    /// Refuses it: it disappears, and they are not told.
    pub async fn refuse_request(&self, channel: Key) -> Result<()> {
        self.request(channel.instance, move |rest| async move { rest.refuse_request(channel.id).await }).await?;
        self.0.update(|state, fx| {
            let Some(known) = state.channel(channel).cloned() else { return };
            state.apply(channel.instance, Event::ChannelDelete(Box::new(known)), fx);
        });
        Ok(())
    }

    /// Gives our super reaction, or takes it back. Shown before the server agrees, as
    /// [`Self::toggle_reaction`]; its colours come with the event.
    pub async fn toggle_super_reaction(&self, channel: Key, message: Snowflake, emoji: Emoji) -> Result<()> {
        let (allowed, mine) = self
            .read(|state| {
                let item = state.message(channel, message)?;
                let mine = item.message.reactions.iter().any(|r| r.me_burst && r.emoji.same(&emoji));
                Some((state.super_reactions(channel, &item.message) == Some(Ok(())), mine))
            })
            .unwrap_or_default();
        // What takes a subscription is never asked for without one.
        if !allowed && !mine {
            return Err(Error::Client(turbocord_client::Error::Unsupported));
        }
        let react = |add: bool| {
            self.0.update(|state, fx| {
                let shown = state.shown(channel.instance);
                let Some(instance) = state.instance_mut(channel.instance) else { return };
                let event = ReactionEvent {
                    user_id: instance.me.id,
                    channel_id: channel.id,
                    message_id: message,
                    emoji: emoji.clone(),
                    kind: ReactionKind::Burst,
                    ..Default::default()
                };
                instance.react(&event, add, &shown, fx);
            });
        };
        react(!mine);
        let copy = emoji.clone();
        let asked = self.request(channel.instance, move |rest| async move {
            if mine {
                rest.super_unreact(channel.id, message, &copy).await
            } else {
                rest.super_react(channel.id, message, &copy).await
            }
        });
        asked.await.inspect_err(|_| react(mine))
    }

    /// Shows the tag of a guild beside our name everywhere, or none.
    pub async fn show_tag_of(&self, instance: InstanceId, guild: Option<Snowflake>) -> Result<()> {
        let user = self.request(instance, move |rest| async move { rest.show_tag_of(guild).await }).await?;
        self.0.update(|state, fx| {
            // The answer may not say what only we know, such as our e-mail address.
            let Some(known) = state.instance(instance).map(|i| i.me.clone()) else { return };
            let now = turbocord_model::User { primary_guild: user.primary_guild, ..known };
            state.apply(instance, Event::UserUpdate(Box::new(now)), fx);
        });
        Ok(())
    }
}
