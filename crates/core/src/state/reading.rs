//! Marking everything read, and back.

use super::{Connection, Fx, Instance, State};
use crate::Change;
use std::collections::{HashMap, HashSet};
use turbocord_model::{Key, Permissions, ReadState, Snowflake};

/// A channel marked read here.
#[derive(Debug)]
pub(crate) struct Reading {
    /// Up to this message.
    pub to: Snowflake,
    /// What it was before.
    pub former: ReadState,
    divider: Option<Snowflake>,
}

impl State {
    /// Whether [`crate::Core::read_everything`] would change something that shows.
    pub fn has_unread(&self) -> bool {
        self.online().any(|i| {
            i.guilds.values().any(|g| g.badge != Default::default())
                || i.private_channels.keys().any(|id| {
                    let badge = i.channel_badge(*id);
                    badge.mentions > 0 || (badge.unread && !i.channel_settings(*id).muted)
                })
        })
    }

    fn online(&self) -> impl Iterator<Item = &Instance> {
        self.instances.iter().filter(|i| i.ready && i.connection == Connection::Online)
    }

    /// Every channel that has something new, the muted ones too.
    pub(crate) fn unread_channels(&self) -> Vec<Key> {
        let mut found = Vec::new();
        for instance in self.online() {
            let unread = |id: &&Snowflake| instance.channel_badge(**id) != Default::default();
            found.extend(instance.private_channels.keys().filter(unread).map(|id| instance.key(*id)));
            for guild in instance.guilds.values() {
                let base = guild.base_permissions(instance.me.id);
                let visible = |id: &&Snowflake| {
                    guild.permissions_from(base, **id, instance.me.id).contains(Permissions::VIEW_CHANNEL)
                };
                let all = guild.channels.keys().chain(guild.threads.keys());
                found.extend(all.filter(unread).filter(visible).map(|id| instance.key(*id)));
            }
        }
        found
    }

    pub(crate) fn read_many(&mut self, mut channels: Vec<Key>, fx: &mut Fx) -> HashMap<Key, Reading> {
        let mut read = HashMap::new();
        // Badges are counted again once for each instance, not for each channel.
        channels.sort_unstable();
        for channels in channels.chunk_by(|a, b| a.instance == b.instance) {
            for channel in channels {
                let Some(instance) = self.instance_mut(channel.instance) else { continue };
                let former = ReadState {
                    id: channel.id,
                    last_message_id: instance.read_state(channel.id),
                    mention_count: instance.mentions(channel.id),
                    ..Default::default()
                };
                let divider = instance.window_mut(channel.id).and_then(|w| w.divider.take());
                if divider.is_some() {
                    fx.change(Change::Messages(*channel));
                }
                if let Some(to) = self.read_one(*channel, fx) {
                    read.insert(*channel, Reading { to, former, divider });
                }
            }
            self.settle(channels[0].instance, fx);
        }
        read
    }

    /// A server told its whole state again, which knows nothing of what was read here. What
    /// was written since stays unread. Returns those it did not know.
    pub(crate) fn read_as_before(&mut self, read: HashMap<Key, Reading>, fx: &mut Fx) -> HashMap<Key, Reading> {
        let visible = self.view.visible;
        let mut kept = HashMap::new();
        for (channel, mut reading) in read {
            let Some(instance) = self.instance_mut(channel.instance) else { continue };
            let Some(last) = instance.channel(channel.id).map(|c| c.last_message_id) else { continue };
            let before = instance.channel_badge(channel.id);
            let known = instance.read_state(channel.id);
            // Another device went as far, or further.
            if known > reading.to || known == reading.to && before.mentions == 0 {
                continue;
            }
            let since =
                if last > Some(reading.to) { before.mentions.saturating_sub(reading.former.mention_count) } else { 0 };
            reading.former.last_message_id = known;
            reading.former.mention_count = before.mentions - since;
            let state =
                ReadState { id: channel.id, last_message_id: reading.to, mention_count: since, ..Default::default() };
            instance.read_states.insert(channel.id, state);
            instance.unread_changed(channel.id, before, visible, fx);
            kept.insert(channel, reading);
        }
        let instances: HashSet<_> = kept.keys().map(|c| c.instance).collect();
        instances.into_iter().for_each(|id| self.settle(id, fx));
        kept
    }

    /// Back to what it was. Returns the channels that are being read, and stay so.
    pub(crate) fn unread_again(&mut self, read: HashMap<Key, Reading>, fx: &mut Fx) -> Vec<(Key, Snowflake)> {
        let mut attended = Vec::new();
        let mut read: Vec<_> = read.into_iter().collect();
        read.sort_unstable_by_key(|(channel, _)| *channel);
        for read in read.chunk_by(|(a, _), (b, _)| a.instance == b.instance) {
            let id = read[0].0.instance;
            let visible = self.view.visible;
            for (channel, Reading { to, former, divider }) in read {
                if self.is_attended(*channel) {
                    attended.push((*channel, *to));
                    continue;
                }
                // Written there since, for instance.
                let Some(instance) = self.instance_mut(id).filter(|i| i.read_state(channel.id) <= *to) else {
                    continue;
                };
                let before = instance.channel_badge(channel.id);
                // With those that came since.
                let mention_count = former.mention_count + before.mentions;
                instance.read_states.insert(channel.id, ReadState { mention_count, ..former.clone() });
                instance.unread_changed(channel.id, before, visible, fx);
                if let Some(window) = instance.window_mut(channel.id).filter(|_| divider.is_some()) {
                    window.divider = *divider;
                    fx.change(Change::Messages(*channel));
                }
            }
            self.settle(id, fx);
        }
        attended
    }
}
