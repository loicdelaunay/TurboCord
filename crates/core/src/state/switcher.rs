//! Finding things by name: the quick switcher, and what the composer suggests.

use super::{Badge, Instance, Item, Locked, State};
use crate::{
    composer::{Query, QueryKind},
    fuzzy::Matcher,
    tabs::Location,
};
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};
use turbocord_model::{Channel, ChannelKind, Emoji, Key, Permissions, RelationshipKind, Snowflake};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FoundKind {
    Guild,
    /// Channel or thread.
    Channel(ChannelKind),
    /// Someone without an open conversation. See [`crate::Core::open_private_channel`].
    User,
}

/// A result of the quick switcher.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    pub key: Key,
    pub kind: FoundKind,
    pub name: String,
    /// The guild of a channel, or its category in a guild that is known.
    pub context: Option<String>,
    pub badge: Badge,
    /// The last thing written there, to sort by.
    pub last: Option<Snowflake>,
}

/// What to look for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sought {
    #[default]
    Everything,
    Channels,
    People,
    Guilds,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Order {
    /// What looks the most like what is typed, and calls us.
    #[default]
    Best,
    /// Where something was written last.
    Recent,
    Name,
}

/// A possible result, whose texts are only copied when it is among the best.
struct Candidate<'a> {
    score: i32,
    key: Key,
    kind: FoundKind,
    name: Cow<'a, str>,
    context: Option<&'a str>,
    badge: Badge,
    last: Option<Snowflake>,
}

/// Something to insert in a message.
#[derive(Clone, PartialEq, Debug)]
pub struct Completion {
    pub id: Option<Snowflake>,
    /// Name to show in the list and in the field.
    pub label: String,
    /// A secondary name, such as the user name of someone with a nickname.
    pub detail: Option<String>,
    /// What to send instead of the label.
    pub wire: String,
    pub emoji: Option<Emoji>,
    /// An emoji that cannot be used here. They come last, unless the settings hide them.
    pub locked: Option<Locked>,
}

impl State {
    /// Searches every instance. A first character restricts the search as in
    /// Discord: `@` people, `#` text channels, `!` voice channels, `*` guilds.
    pub fn quick_switch(&self, input: &str, limit: usize) -> Vec<Found> {
        self.find(input, Sought::Everything, Order::Best, limit)
    }

    /// The same, for one kind of things and in another order.
    pub fn find(&self, input: &str, sought: Sought, order: Order, limit: usize) -> Vec<Found> {
        let input = input.trim();
        let prefix = input.char_indices().next().filter(|(_, c)| "@#!*".contains(*c));
        let query = prefix.map_or(input, |(_, c)| input[c.len_utf8()..].trim_start());
        let wanted = match (prefix, sought) {
            (Some((_, c)), _) => &input[..c.len_utf8()],
            (None, Sought::Everything) if query.is_empty() => {
                let mut found = self.suggestions(if order == Order::Best { limit } else { limit * 4 });
                arrange(&mut found, order);
                found.truncate(limit);
                return found;
            }
            (None, Sought::Everything) => "@#!*",
            (None, Sought::Channels) => "#!",
            (None, Sought::People) => "@",
            (None, Sought::Guilds) => "*",
        };
        let mut matcher = Matcher::new(query);
        let mut found = Vec::new();
        for instance in &self.instances {
            search_instance(instance, wanted, &mut matcher, &mut found);
        }
        found.sort_unstable_by(|a, b| {
            let asked = match order {
                Order::Best => b.score.cmp(&a.score),
                Order::Recent => b.last.cmp(&a.last),
                Order::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            asked.then_with(|| a.name.cmp(&b.name)).then_with(|| a.key.cmp(&b.key))
        });
        found.truncate(limit);
        let copy = |c: Candidate| Found {
            key: c.key,
            kind: c.kind,
            name: c.name.into_owned(),
            context: c.context.map(str::to_owned),
            badge: c.badge,
            last: c.last,
        };
        found.into_iter().map(copy).collect()
    }

    /// Where we were, then what calls us.
    fn suggestions(&self, limit: usize) -> Vec<Found> {
        let shown = self.tabs().active().location.channel();
        let recent = self.saved.last_channels.iter().rev().map(|(guild, channel)| guild.with(*channel));
        let private = self.conversations(None).into_iter().map(|c| c.key).take(limit);
        let mut found: Vec<Found> = Vec::new();
        for key in recent.chain(private) {
            if Some(key) != shown && !found.iter().any(|f| f.key == key) {
                found.extend(self.describe(key));
            }
        }
        found.sort_by_key(|f| std::cmp::Reverse(f.badge.mentions > 0));
        found.truncate(limit);
        found
    }

    fn describe(&self, key: Key) -> Option<Found> {
        let instance = self.instance(key.instance)?;
        let channel = instance.channel(key.id)?;
        if !instance.permissions(key.id).contains(Permissions::VIEW_CHANNEL) {
            return None;
        }
        Some(Found {
            key,
            kind: FoundKind::Channel(channel.kind),
            name: self.channel_name(key),
            context: instance.guild_of(key.id).map(|g| g.info.name.clone()),
            badge: instance.channel_badge(key.id),
            last: channel.last_message_id,
        })
    }

    /// Messages in memory where every word is written, the last ones first. Servers know many more.
    pub fn known_messages(&self, words: &str, limit: usize) -> Vec<(Key, Arc<Item>)> {
        let words: Vec<_> = words.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let windows = self.instances.iter().flat_map(|i| {
            i.windows.iter().flat_map(|(channel, window)| window.iter().map(|item| (i.key(*channel), item)))
        });
        let mut found = BTreeMap::new();
        for (channel, item) in windows.chain(self.recent.iter()) {
            if item.is_pending() || item.deleted_at.is_some() {
                continue;
            }
            let text = item.message.content.to_lowercase();
            if words.iter().all(|word| text.contains(word)) {
                found.insert((item.message.id, channel), item);
            }
        }
        found.into_iter().rev().take(limit).map(|((_, channel), item)| (channel, item.clone())).collect()
    }

    /// Suggests how to finish the word under the cursor. Commands are not in the
    /// state, see [`crate::Core::commands`].
    pub fn complete(&self, channel: Key, query: &Query, limit: usize) -> Vec<Completion> {
        let Some(instance) = self.instance(channel.instance) else { return Vec::new() };
        let mut matcher = Matcher::new(&query.text);
        let mut found = match query.kind {
            QueryKind::Mention => mentions(instance, channel.id, &mut matcher),
            QueryKind::Channel => channels(instance, channel.id, &mut matcher),
            QueryKind::Emoji => self.emojis(channel, &mut matcher),
            QueryKind::Command => Vec::new(),
        };
        found.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.label.cmp(&y.label)));
        found.truncate(limit);
        found.into_iter().map(|(_, completion)| completion).collect()
    }
}

fn arrange(found: &mut [Found], order: Order) {
    match order {
        Order::Best => {}
        Order::Recent => found.sort_by_key(|f| std::cmp::Reverse(f.last)),
        Order::Name => found.sort_by_key(|f| f.name.to_lowercase()),
    }
}

/// `wanted`: people are `@`, text channels `#`, voice channels `!`, guilds `*`.
fn search_instance<'a>(instance: &'a Instance, wanted: &str, m: &mut Matcher, out: &mut Vec<Candidate<'a>>) {
    let any = |kind: char| wanted.contains(kind);
    let mut push = |key: Key, kind, name: Cow<'a, str>, context: Option<&'a str>, badge: Badge, score: i32| {
        let last = match kind {
            FoundKind::Channel(_) => instance.channel(key.id).and_then(|c| c.last_message_id),
            FoundKind::Guild => {
                instance.guilds.get(&key.id).and_then(|g| g.channels.values().filter_map(|c| c.last_message_id).max())
            }
            FoundKind::User => None,
        };
        let bonus = if badge.mentions > 0 { 12 } else { i32::from(badge.unread) * 4 };
        out.push(Candidate { score: score + bonus, key, kind, name, context, badge, last });
    };
    if any('*') {
        // One that is unavailable has no name.
        for guild in instance.guilds.values().filter(|g| !g.info.name.is_empty()) {
            if let Some(score) = m.score(&guild.info.name) {
                push(
                    instance.key(guild.info.id),
                    FoundKind::Guild,
                    guild.info.name.as_str().into(),
                    None,
                    guild.badge,
                    score + 6,
                );
            }
        }
    }
    if any('#') || any('!') {
        for guild in instance.guilds.values() {
            let base = guild.base_permissions(instance.me.id);
            let threads = guild.threads.values().filter(|t| instance.follows(t.id));
            for channel in guild.channels.values().chain(threads) {
                let voice = channel.kind.is_voice();
                let wanted = channel.kind != ChannelKind::Category && any(if voice { '!' } else { '#' });
                let Some(name) = channel.name.as_deref().filter(|_| wanted) else { continue };
                // "chan guild" finds a channel by both names.
                let score = m.score(name).or_else(|| m.score_pair(name, &guild.info.name));
                let Some(score) = score else { continue };
                let allowed = guild.permissions_from(base, channel.id, instance.me.id);
                if allowed.contains(Permissions::VIEW_CHANNEL) {
                    let badge = instance.channel_badge(channel.id);
                    let kind = FoundKind::Channel(channel.kind);
                    push(instance.key(channel.id), kind, name.into(), Some(&guild.info.name), badge, score);
                }
            }
        }
    }
    if any('@') {
        let mut met = Vec::new();
        for channel in instance.private_channels.values() {
            let name = instance.private_channel_name(channel);
            let username = instance.recipients(channel).next().filter(|_| channel.kind == ChannelKind::Dm);
            let score = m.score(&name).max(username.and_then(|u| m.score(&u.username)));
            if channel.kind == ChannelKind::Dm {
                met.extend(channel.recipient_ids.first());
            }
            if let Some(score) = score {
                let badge = instance.channel_badge(channel.id);
                push(instance.key(channel.id), FoundKind::Channel(channel.kind), name.into(), None, badge, score + 6);
            }
        }
        for user in instance.users.values() {
            if user.id == instance.me.id || met.contains(&user.id) {
                continue;
            }
            let name = instance.name_of(None, user);
            if let Some(score) = m.score(name).max(m.score(&user.username)) {
                let friend = instance.relationship(user.id) == RelationshipKind::Friend;
                let score = if friend { score + 3 } else { score - 6 };
                push(
                    instance.key(user.id),
                    FoundKind::User,
                    name.into(),
                    Some(&user.username),
                    Badge::default(),
                    score,
                );
            }
        }
    }
}

type Scored = Vec<(i32, Completion)>;

fn mentions(instance: &Instance, channel: Snowflake, m: &mut Matcher) -> Scored {
    let guild = instance.guild_of(channel);
    let id = guild.map(|g| g.info.id);
    let mut found = Vec::new();
    let mut person = |user: &turbocord_model::User| {
        let name = instance.name_of(id, user);
        if let Some(score) = m.score(name).max(m.score(&user.username)) {
            found.push((
                score,
                Completion {
                    id: Some(user.id),
                    label: format!("@{name}"),
                    detail: (name != user.username).then(|| user.username.clone()),
                    wire: format!("<@{}>", user.id),
                    emoji: None,
                    locked: None,
                },
            ));
        }
    };
    match guild {
        Some(guild) => {
            let others = guild.members.keys().filter(|id| **id != instance.me.id);
            others.filter_map(|id| instance.users.get(id)).for_each(&mut person);
        }
        None => {
            instance.channel(channel).into_iter().flat_map(|c| instance.recipients(c)).for_each(&mut person);
        }
    }
    person(&instance.me);
    let loud = instance.permissions(channel).contains(Permissions::MENTION_EVERYONE);
    let special = ["everyone", "here"].into_iter().filter(|_| loud && guild.is_some());
    for word in special {
        if let Some(score) = m.score(word) {
            let text = format!("@{word}");
            found.push((
                score - 1,
                Completion { id: None, label: text.clone(), detail: None, wire: text, emoji: None, locked: None },
            ));
        }
    }
    let roles = guild.into_iter().flat_map(|g| g.info.roles.iter().filter(move |r| r.id != g.info.id));
    for role in roles.filter(|r| r.mentionable || loud) {
        if let Some(score) = m.score(&role.name) {
            let completion = Completion {
                id: Some(role.id),
                label: format!("@{}", role.name),
                detail: None,
                wire: format!("<@&{}>", role.id),
                emoji: None,
                locked: None,
            };
            found.push((score - 1, completion));
        }
    }
    found
}

fn channels(instance: &Instance, channel: Snowflake, m: &mut Matcher) -> Scored {
    let Some(guild) = instance.guild_of(channel) else { return Vec::new() };
    let base = guild.base_permissions(instance.me.id);
    let all = guild.channels.values().chain(guild.threads.values());
    all.filter(|c| c.kind != ChannelKind::Category)
        .filter_map(|c| {
            let name = c.name.as_deref()?;
            let score = m.score(name)?;
            let visible = guild.permissions_from(base, c.id, instance.me.id).contains(Permissions::VIEW_CHANNEL);
            let category = |c: &Channel| guild.channels.get(&c.parent_id?)?.name.clone();
            visible.then(|| {
                let completion = Completion {
                    id: Some(c.id),
                    label: format!("#{name}"),
                    detail: category(c),
                    wire: format!("<#{}>", c.id),
                    emoji: None,
                    locked: None,
                };
                (score, completion)
            })
        })
        .collect()
}

impl State {
    fn emojis(&self, channel: Key, m: &mut Matcher) -> Scored {
        let Some((instance, rules)) = self.instance(channel.instance).zip(self.expression_rules(channel)) else {
            return Vec::new();
        };
        let here = instance.homes.get(&channel.id);
        let hide = self.settings.features.hide_locked_emojis;
        let mut found = Vec::new();
        for guild in instance.guilds.values() {
            for emoji in &guild.info.emojis {
                let (Some(name), Some(id)) = (&emoji.name, emoji.id) else { continue };
                let Some(score) = m.score(name) else { continue };
                let locked = rules.emoji(guild, emoji);
                if hide && locked.is_some() {
                    continue;
                }
                let own = here == Some(&guild.info.id);
                let completion = Completion {
                    id: Some(id),
                    label: format!(":{name}:"),
                    detail: Some(guild.info.name.clone()),
                    wire: format!("<{}:{name}:{id}>", if emoji.animated { "a" } else { "" }),
                    emoji: Some(emoji.clone()),
                    locked,
                };
                const LAST: i32 = 1_000_000;
                found.push((score + i32::from(own) - if locked.is_some() { LAST } else { 0 }, completion));
            }
        }
        found
    }
}

impl Found {
    /// Where to go, or `None` when a conversation has to be opened first.
    pub fn location(&self, state: &State) -> Option<Location> {
        match self.kind {
            FoundKind::Guild => Some(state.entrance(self.key)),
            FoundKind::Channel(_) => Some(Location::Channel(self.key)),
            FoundKind::User => None,
        }
    }
}
