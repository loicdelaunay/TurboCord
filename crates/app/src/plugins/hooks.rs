//! From the core to the plugins, on the network side.

use std::sync::{Arc, OnceLock};
use turbocord_core::{DeleteDecision, Hooks, InstanceId, Key, Snowflake, State, WeakCore, clock};
use turbocord_model as model;
use turbocord_plugin_host::{self as api, Event, Permission, PluginHost};

/// Builds an event only when a running plugin wants it.
pub struct Bridge {
    host: Option<Arc<PluginHost>>,
    core: OnceLock<WeakCore>,
}

impl Bridge {
    pub(super) fn new(host: Option<Arc<PluginHost>>) -> Self {
        Self { host, core: OnceLock::new() }
    }

    pub(super) fn host(&self) -> Option<&Arc<PluginHost>> {
        self.host.as_ref()
    }

    /// Until then, nothing is told: no name could be read.
    pub(super) fn attach(&self, core: WeakCore) {
        let _ = self.core.set(core);
    }

    /// The host, when it wants `permission`, and what `f` reads in the state.
    fn tell<T>(&self, permission: &Permission, f: impl FnOnce(&State) -> Option<T>) -> Option<(&PluginHost, T)> {
        let host = self.host.as_deref().filter(|h| h.wants(permission))?;
        let core = self.core.get()?.upgrade()?;
        Some((host, core.read(f)?))
    }

    fn dispatch(&self, permission: &Permission, event: impl FnOnce(&State) -> Option<Event>) {
        if let Some((host, event)) = self.tell(permission, event) {
            host.dispatch(event);
        }
    }

    fn gone(&self, channel: Key, message: Snowflake) {
        self.dispatch(&Permission::MessagesRead, |s| {
            Some(Event::MessageDelete { message: channel.with(message), channel, guild: s.guild_of(channel) })
        });
    }
}

fn user(state: &State, channel: Key, user: &model::User) -> api::User {
    api::User {
        id: channel.with(user.id),
        name: state.display_name(channel, user).to_owned(),
        bot: user.bot,
        me: state.instance(channel.instance).is_some_and(|i| i.me.id == user.id),
    }
}

fn message(state: &State, channel: Key, message: &model::Message) -> api::Message {
    api::Message {
        id: channel.with(message.id),
        channel,
        guild: state.guild_of(channel),
        author: user(state, channel, &message.author),
        content: message.content.clone(),
        sent_at: clock::parse_iso(&message.timestamp).unwrap_or_else(|| message.id.timestamp_ms()),
    }
}

const fn status(status: model::Status) -> api::Status {
    match status {
        model::Status::Online => api::Status::Online,
        model::Status::Idle => api::Status::Idle,
        model::Status::Dnd => api::Status::Dnd,
        model::Status::Invisible | model::Status::Offline => api::Status::Offline,
    }
}

impl Hooks for Bridge {
    fn on_event(&self, instance: InstanceId, event: &model::Event) {
        match event {
            model::Event::MessageCreate(m) => {
                let channel = Key::new(instance, m.channel_id);
                self.dispatch(&Permission::MessagesRead, |s| Some(Event::MessageCreate(message(s, channel, m))));
            }
            // Those in memory go through `on_delete`, whose answer comes first.
            model::Event::MessageDelete(m) => {
                let channel = Key::new(instance, m.channel_id);
                self.unknown_gone(channel, &[m.id]);
            }
            model::Event::MessageDeleteBulk(m) => {
                let channel = Key::new(instance, m.channel_id);
                self.unknown_gone(channel, &m.ids);
            }
            model::Event::TypingStart(t) => {
                let channel = Key::new(instance, t.channel_id);
                self.dispatch(&Permission::Typing, |s| {
                    let given = t.member.as_ref().and_then(|m| m.user.as_ref());
                    let who = s.user(channel.with(t.user_id)).or(given)?;
                    let nick = t.member.as_ref().and_then(|m| m.nick.clone());
                    let mut user = user(s, channel, who);
                    user.name = nick.unwrap_or(user.name);
                    let guild = s.guild_of(channel).or_else(|| t.guild_id.map(|g| channel.with(g)));
                    Some(Event::TypingStart(api::Typing { user, channel, guild }))
                });
            }
            model::Event::PresenceUpdate(p) => {
                if let Some(id) = p.user_id.or_else(|| p.user.as_ref().map(|u| u.id)) {
                    let (user, status) = (Key::new(instance, id), status(p.status));
                    self.dispatch(&Permission::Presence, |_| Some(Event::Presence { user, status }));
                }
            }
            _ => {}
        }
    }

    fn on_edited(&self, before: &model::Message, after: &model::Message, channel: Key) {
        self.dispatch(&Permission::MessagesRead, |s| {
            Some(Event::MessageUpdate {
                message: message(s, channel, after),
                previous: Some(before.content.clone()),
                edited_at: clock::now_ms(),
            })
        });
    }

    fn on_delete(&self, deleted: &model::Message, channel: Key) -> DeleteDecision {
        let asked = self.tell(&Permission::MessagesDeleted, |s| Some(message(s, channel, deleted)));
        let decision = asked.map(|(host, message)| host.decide_delete(message, clock::now_ms()));
        self.gone(channel, deleted.id);
        match decision {
            Some(api::DeleteDecision::Keep) => DeleteDecision::Keep,
            _ => DeleteDecision::Remove,
        }
    }

    fn on_typing_stop(&self, channel: Key, id: Snowflake) {
        self.dispatch(&Permission::Typing, |s| {
            let user = user(s, channel, s.user(channel.with(id))?);
            Some(Event::TypingStop(api::Typing { user, channel, guild: s.guild_of(channel) }))
        });
    }

    fn wants_recent_messages(&self) -> bool {
        self.host.as_ref().is_some_and(|h| h.wants(&Permission::MessagesDeleted))
    }
}

impl Bridge {
    fn unknown_gone(&self, channel: Key, ids: &[Snowflake]) {
        for id in ids {
            let unknown = self.tell(&Permission::MessagesRead, |s| s.message(channel, *id).is_none().then_some(()));
            if unknown.is_some() {
                self.gone(channel, *id);
            }
        }
    }
}
