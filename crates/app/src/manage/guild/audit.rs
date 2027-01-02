//! Who did what: each action in a sentence, its changes below on a click.

use super::super::choose::{self, Choice, Look};
use crate::{
    errors, format,
    i18n::{Lang, Text, Translate, audit as a, manage as t},
    manage::{
        permissions::names,
        widgets::{Loaded, select},
    },
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use turbocord_core::{
    Key, Snowflake, State,
    client::{AuditEntry, AuditQuery},
    clock,
};
use turbocord_model::{ChannelKind, Permissions, User, Webhook, audit::*};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    icons::{Glyph, icon},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// As many as the server gives at once.
const PAGE: usize = 50;
/// Beyond, the filters are there to find older ones.
const MAX_ENTRIES: usize = 2000;

const ACTIONS: &[(u32, Text)] = &[
    (GUILD_UPDATE, a::F_GUILD),
    (CHANNEL_CREATE, a::F_CHANNEL_CREATE),
    (CHANNEL_UPDATE, a::F_CHANNEL_UPDATE),
    (CHANNEL_DELETE, a::F_CHANNEL_DELETE),
    (OVERWRITE_CREATE, a::F_OVERWRITE_CREATE),
    (OVERWRITE_UPDATE, a::F_OVERWRITE_UPDATE),
    (OVERWRITE_DELETE, a::F_OVERWRITE_DELETE),
    (MEMBER_KICK, a::F_KICK),
    (21, a::F_PRUNE),
    (MEMBER_BAN, a::F_BAN),
    (MEMBER_UNBAN, a::F_UNBAN),
    (MEMBER_UPDATE, a::F_MEMBER),
    (MEMBER_ROLES, a::F_MEMBER_ROLES),
    (28, a::F_BOT),
    (ROLE_CREATE, a::F_ROLE_CREATE),
    (ROLE_UPDATE, a::F_ROLE_UPDATE),
    (ROLE_DELETE, a::F_ROLE_DELETE),
    (INVITE_CREATE, a::F_INVITE_CREATE),
    (INVITE_DELETE, a::F_INVITE_DELETE),
    (WEBHOOK_CREATE, a::F_WEBHOOK_CREATE),
    (WEBHOOK_UPDATE, a::F_WEBHOOK_UPDATE),
    (WEBHOOK_DELETE, a::F_WEBHOOK_DELETE),
    (EMOJI_CREATE, a::F_EMOJI_CREATE),
    (EMOJI_UPDATE, a::F_EMOJI_UPDATE),
    (EMOJI_DELETE, a::F_EMOJI_DELETE),
    (STICKER_CREATE, a::F_STICKER_CREATE),
    (STICKER_UPDATE, a::F_STICKER_UPDATE),
    (STICKER_DELETE, a::F_STICKER_DELETE),
    (MESSAGE_DELETE, a::F_MESSAGE_DELETE),
    (MESSAGE_BULK_DELETE, a::F_MESSAGE_BULK),
    (MESSAGE_PIN, a::F_MESSAGE_PIN),
    (MESSAGE_UNPIN, a::F_MESSAGE_UNPIN),
    (EVENT_CREATE, a::F_EVENT_CREATE),
    (EVENT_UPDATE, a::F_EVENT_UPDATE),
    (EVENT_DELETE, a::F_EVENT_DELETE),
    (THREAD_CREATE, a::F_THREAD_CREATE),
    (THREAD_UPDATE, a::F_THREAD_UPDATE),
    (THREAD_DELETE, a::F_THREAD_DELETE),
];

/// What the log refers to, sent with it.
#[derive(Default)]
struct Known {
    users: HashMap<Snowflake, User>,
    webhooks: HashMap<Snowflake, Webhook>,
    /// The last name of what the entries loaded are about, for what is not there any more.
    names: HashMap<String, String>,
}

impl Known {
    /// `entries` go from the latest to the oldest, as the pages do.
    fn learn_names(&mut self, entries: &[AuditEntry]) {
        for entry in entries {
            if let Some((target, name)) = entry.target_id.as_ref().zip(changed(entry, "name")) {
                self.names.entry(target.clone()).or_insert(name);
            }
        }
    }
}

/// What an entry says of a property, once it is changed or before it was gone.
fn changed(entry: &AuditEntry, key: &str) -> Option<String> {
    let change = entry.changes.iter().find(|c| c["key"] == key)?;
    let filled = |side| change.get(side).filter(|v| !v.is_null());
    Some(filled("new_value").or_else(|| filled("old_value"))?.as_str()?.to_owned())
}

/// An entry in words.
struct Line {
    id: Snowflake,
    who: SharedString,
    user: Option<Snowflake>,
    sentence: SharedString,
    glyph: Glyph,
    changes: Vec<SharedString>,
}

pub struct Audit {
    guild: Key,
    person: Option<Snowflake>,
    action: Option<u32>,
    entries: Loaded<Vec<AuditEntry>>,
    known: Known,
    has_more: bool,
    asking: Option<Task<()>>,
    open: HashSet<Snowflake>,
    list: ListState,
}

/// Names things of the guild for a log entry.
struct Namer<'a> {
    state: &'a State,
    guild: Key,
    known: &'a Known,
    lang: Lang,
}

impl Namer<'_> {
    fn user(&self, id: Snowflake) -> String {
        let user = self.known.users.get(&id).or_else(|| self.state.user(self.guild.with(id)));
        user.map_or_else(|| id.to_string(), |u| u.username.clone())
    }

    fn channel(&self, id: Snowflake) -> String {
        match self.state.channel(self.guild.with(id)) {
            Some(c) if c.kind == ChannelKind::Category => c.name.clone().unwrap_or_default(),
            Some(c) => format!("#{}", c.name.as_deref().unwrap_or_default()),
            None => format!("#{id}"),
        }
    }

    fn role(&self, id: Snowflake) -> Option<String> {
        let role = self.state.guild(self.guild)?.role(id)?;
        Some(format!("@{}", role.name.trim_start_matches('@')))
    }

    /// The sentence of an entry and its icon.
    fn sentence(&self, e: &AuditEntry) -> (String, Glyph) {
        let lang = self.lang;
        let who = e.user_id.map_or_else(|| a::SOMEONE.get(lang).to_owned(), |id| self.user(id));
        let target = e.target_id.as_deref().and_then(|t| t.parse::<Snowflake>().ok());
        let person = || target.map_or_else(|| a::SOMEONE.get(lang).to_owned(), |id| self.user(id));
        // The name a thing had is among the changes, even once it is gone.
        let changed = |key: &str| changed(e, key);
        // Another entry may name it: the one that made it, or removed it.
        let elsewhere = || self.known.names.get(e.target_id.as_ref()?).cloned();
        // The sentence already says what kind of thing it is.
        let or_id = |name: Option<String>| {
            name.or_else(|| changed("name"))
                .or_else(elsewhere)
                .unwrap_or_else(|| format!("({})", e.target_id.as_deref().unwrap_or("?")))
        };
        let option = |key: &str| e.options.as_ref().and_then(|o| o.get(key)).cloned().unwrap_or_default();
        let text = |v: &Value| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string());
        let count = || Some(option("count")).filter(|v| !v.is_null()).map_or_else(|| "1".to_owned(), |v| text(&v));
        let place = || {
            let id = option("channel_id").as_str().and_then(|c| c.parse().ok());
            id.or(target.filter(|_| e.action_type == MESSAGE_BULK_DELETE))
                .map_or_else(|| "?".to_owned(), |c| self.channel(c))
        };
        let channel = || {
            let known = target.filter(|id| self.state.channel(self.guild.with(*id)).is_some());
            known.map(|id| self.channel(id)).unwrap_or_else(|| or_id(None))
        };
        let is_category = target
            .and_then(|id| self.state.channel(self.guild.with(id)))
            .is_some_and(|c| c.kind == ChannelKind::Category)
            || e.changes.iter().any(|c| c["key"] == "type" && (c["new_value"] == 4 || c["old_value"] == 4));
        let whom = || {
            let id = option("id").as_str().and_then(|i| i.parse::<Snowflake>().ok());
            let named = option("role_name").as_str().map(|n| format!("@{}", n.trim_start_matches('@')));
            let role = id.and_then(|id| self.role(id));
            named.or(role).or_else(|| id.map(|id| self.user(id))).unwrap_or_else(|| "?".to_owned())
        };
        let role = || or_id(target.and_then(|id| self.role(id)));
        let hook = || {
            let known = target.and_then(|id| self.known.webhooks.get(&id)?.name.clone());
            or_id(changed("name").or(known))
        };
        let emoji = || {
            let state = self.state.guild(self.guild);
            let found = state.and_then(|g| g.info.emojis.iter().find(|x| x.id == target)?.name.clone());
            format!(":{}:", or_id(changed("name").or(found)))
        };
        let sticker = || {
            let state = self.state.guild(self.guild);
            let found = state.and_then(|g| g.info.stickers.iter().find(|s| Some(s.id) == target));
            or_id(changed("name").or(found.map(|s| s.name.clone())))
        };
        let sound = || {
            let found = target.and_then(|id| self.state.sound(self.guild.with(id)));
            or_id(changed("name").or(found.map(|s| s.name.clone())))
        };
        let event = || {
            let state = self.state.guild(self.guild);
            let events = state.map(|g| &g.info.guild_scheduled_events[..]).unwrap_or_default();
            let found = events.iter().find(|x| Some(x.id) == target).map(|x| x.name.clone());
            or_id(changed("name").or(found))
        };
        let code = || changed("code").unwrap_or_else(|| "?".to_owned());
        let (new, edit, gone) = (Glyph::Add, Glyph::Edit, Glyph::Delete);
        match e.action_type {
            GUILD_UPDATE => (a::guild_update(lang, who), edit),
            CHANNEL_CREATE if is_category => (a::category_create(lang, who, channel()), new),
            CHANNEL_UPDATE if is_category => (a::category_update(lang, who, channel()), edit),
            CHANNEL_DELETE if is_category => (a::category_delete(lang, who, channel()), gone),
            CHANNEL_CREATE => (a::channel_create(lang, who, channel()), new),
            CHANNEL_UPDATE => (a::channel_update(lang, who, channel()), edit),
            CHANNEL_DELETE => (a::channel_delete(lang, who, channel()), gone),
            OVERWRITE_CREATE => (a::overwrite_create(lang, who, channel(), whom()), new),
            OVERWRITE_UPDATE => (a::overwrite_update(lang, who, channel(), whom()), edit),
            OVERWRITE_DELETE => (a::overwrite_delete(lang, who, channel(), whom()), gone),
            MEMBER_KICK => (a::member_kick(lang, who, person()), Glyph::PersonRemove),
            21 => (a::member_prune(lang, who, text(&option("members_removed"))), Glyph::PersonRemove),
            MEMBER_BAN => (a::member_ban(lang, who, person()), Glyph::Gavel),
            MEMBER_UNBAN => (a::member_unban(lang, who, person()), Glyph::Undo),
            MEMBER_UPDATE => {
                let silence = e.changes.iter().find(|c| c["key"] == "communication_disabled_until");
                match silence {
                    Some(change) if change.get("new_value").is_some_and(|v| !v.is_null()) => {
                        (a::member_timeout(lang, who, person()), Glyph::Timer)
                    }
                    Some(_) => (a::member_timeout_end(lang, who, person()), Glyph::Timer),
                    None if e.user_id == target => (a::self_update(lang, who), edit),
                    None => (a::member_update(lang, who, person()), edit),
                }
            }
            MEMBER_ROLES => (a::member_roles(lang, who, person()), Glyph::Badge),
            26 => (a::member_move(lang, who, count()), edit),
            27 => (a::member_disconnect(lang, who, count()), Glyph::PersonRemove),
            28 => (a::bot_add(lang, who, person()), new),
            ROLE_CREATE => (a::role_create(lang, who, role()), new),
            ROLE_UPDATE => (a::role_update(lang, who, role()), edit),
            ROLE_DELETE => (a::role_delete(lang, who, role()), gone),
            INVITE_CREATE => (a::invite_create(lang, who, code()), new),
            41 => (a::invite_update(lang, who, code()), edit),
            INVITE_DELETE => (a::invite_delete(lang, who, code()), gone),
            WEBHOOK_CREATE => (a::webhook_create(lang, who, hook()), new),
            WEBHOOK_UPDATE => (a::webhook_update(lang, who, hook()), edit),
            WEBHOOK_DELETE => (a::webhook_delete(lang, who, hook()), gone),
            EMOJI_CREATE => (a::emoji_create(lang, who, emoji()), new),
            EMOJI_UPDATE => (a::emoji_update(lang, who, emoji()), edit),
            EMOJI_DELETE => (a::emoji_delete(lang, who, emoji()), gone),
            MESSAGE_DELETE if count() == "1" => (a::message_delete_one(lang, who, person(), place()), gone),
            MESSAGE_DELETE => (a::message_delete(lang, who, count(), person(), place()), gone),
            MESSAGE_BULK_DELETE => (a::message_bulk(lang, who, count(), place()), gone),
            MESSAGE_PIN => (a::message_pin(lang, who, person(), place()), Glyph::Pin),
            MESSAGE_UNPIN => (a::message_unpin(lang, who, person(), place()), Glyph::Pin),
            80 => (a::integration_create(lang, who, or_id(None)), new),
            81 => (a::integration_update(lang, who, or_id(None)), edit),
            82 => (a::integration_delete(lang, who, or_id(None)), gone),
            83 => (a::stage_create(lang, who, place()), new),
            84 => (a::stage_update(lang, who, place()), edit),
            85 => (a::stage_delete(lang, who, place()), gone),
            STICKER_CREATE => (a::sticker_create(lang, who, sticker()), new),
            STICKER_UPDATE => (a::sticker_update(lang, who, sticker()), edit),
            STICKER_DELETE => (a::sticker_delete(lang, who, sticker()), gone),
            EVENT_CREATE => (a::event_create(lang, who, event()), Glyph::Event),
            EVENT_UPDATE => (a::event_update(lang, who, event()), Glyph::Event),
            EVENT_DELETE => (a::event_delete(lang, who, event()), Glyph::Event),
            THREAD_CREATE => (a::thread_create(lang, who, channel()), new),
            THREAD_UPDATE => (a::thread_update(lang, who, channel()), edit),
            THREAD_DELETE => (a::thread_delete(lang, who, channel()), gone),
            121 => (a::command_permissions(lang, who), edit),
            140 => (a::automod_create(lang, who, or_id(None)), new),
            141 => (a::automod_update(lang, who, or_id(None)), edit),
            142 => (a::automod_delete(lang, who, or_id(None)), gone),
            143 => (a::automod_block(lang, person()), Glyph::Shield),
            144 => (a::automod_flag(lang, person()), Glyph::Shield),
            SOUND_CREATE => (a::sound_create(lang, who, sound()), new),
            SOUND_UPDATE => (a::sound_update(lang, who, sound()), edit),
            SOUND_DELETE => (a::sound_delete(lang, who, sound()), gone),
            VOICE_STATUS_UPDATE => (a::voice_status(lang, who, channel(), text(&option("status"))), edit),
            VOICE_STATUS_DELETE => (a::voice_status_gone(lang, who, channel()), gone),
            145 => (a::automod_timeout(lang, person()), Glyph::Timer),
            number => (a::other(lang, who, number), Glyph::Info),
        }
    }

    /// One line for each thing that changed.
    fn changes(&self, e: &AuditEntry) -> Vec<String> {
        let lang = self.lang;
        let mut lines: Vec<String> = e.changes.iter().flat_map(|c| self.change(c)).collect();
        if let Some(reason) = e.reason.as_ref().filter(|r| !r.is_empty()) {
            lines.push(a::set(lang, a::REASON.get(lang), reason));
        }
        lines
    }

    fn change(&self, change: &Value) -> Vec<String> {
        let lang = self.lang;
        let key = change["key"].as_str().unwrap_or_default();
        let (old, new) = (change.get("old_value"), change.get("new_value"));
        let (old, new) = (old.filter(|v| !v.is_null()), new.filter(|v| !v.is_null()));
        let bits = |v: Option<&Value>| -> Permissions {
            v.and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
        };
        let list = |title: Text, set: Permissions| {
            let names = names(set, lang);
            (!names.is_empty()).then(|| a::set(lang, title.get(lang), names.join(", ")))
        };
        match key {
            "permissions" | "allow" | "deny" => {
                let (old, new) = (bits(old), bits(new));
                let (more, less) = match key {
                    "permissions" => (a::GRANTED, a::TAKEN),
                    "allow" => (a::ALLOWED, a::RESET),
                    _ => (a::DENIED, a::RESET),
                };
                return [list(more, new - old), list(less, old - new)].into_iter().flatten().collect();
            }
            "$add" | "$remove" => {
                let title = if key == "$add" { a::ROLES_ADDED } else { a::ROLES_REMOVED };
                let roles = new.and_then(Value::as_array).into_iter().flatten();
                let names: Vec<_> = roles.filter_map(|r| Some(format!("@{}", r["name"].as_str()?))).collect();
                return vec![a::set(lang, title.get(lang), names.join(", "))];
            }
            // Said by the sentence itself, or by the lines about permissions.
            "id" | "type" => return Vec::new(),
            _ => {}
        }
        let title = label(key).map_or_else(|| key.replace('_', " "), |t| t.get(lang).to_owned());
        // Pictures are only known by a number that says nothing.
        if key.ends_with("_hash") || matches!(key, "permission_overwrites" | "available_tags" | "features") {
            return vec![a::set(lang, title, a::CHANGED.get(lang))];
        }
        let (old, new) = (old.map(|v| self.value(key, v)), new.map(|v| self.value(key, v)));
        vec![match (old, new) {
            (Some(old), Some(new)) => a::changed(lang, title, old, new),
            (None, Some(new)) => a::set(lang, title, new),
            (Some(old), None) => a::removed(lang, title, old),
            (None, None) => a::set(lang, title, a::CHANGED.get(lang)),
        }]
    }

    fn value(&self, key: &str, value: &Value) -> String {
        const LONGEST: usize = 200;
        let lang = self.lang;
        let id = || value.as_str().and_then(|v| v.parse::<Snowflake>().ok());
        let number = value.as_u64().or_else(|| value.as_str().and_then(|v| v.parse().ok()));
        let named = match key {
            "owner_id" | "inviter_id" => id().map(|id| self.user(id)),
            k if k.ends_with("channel_id") || k == "parent_id" => id().map(|id| self.channel(id)),
            "color" => number.map(|n| if n == 0 { t::NONE.get(lang).to_owned() } else { format!("#{n:06X}") }),
            "max_age" if number == Some(0) => Some(t::NEVER.get(lang).to_owned()),
            "max_uses" if number == Some(0) => Some(a::UNLIMITED.get(lang).to_owned()),
            "max_age" | "rate_limit_per_user" | "default_thread_rate_limit_per_user" => number.map(format::duration),
            "auto_archive_duration" | "default_auto_archive_duration" => number.map(|n| format::duration(n * 60)),
            "default_message_notifications" => {
                Some(if number == Some(1) { t::ONLY_MENTIONS } else { t::ALL_MESSAGES }.get(lang).to_owned())
            }
            "verification_level" => {
                let levels = [t::LEVEL_0, t::LEVEL_1, t::LEVEL_2, t::LEVEL_3, t::LEVEL_4];
                number.and_then(|n| levels.get(n as usize)).map(|t| t.get(lang).to_owned())
            }
            "communication_disabled_until" | "scheduled_start_time" | "scheduled_end_time" => {
                value.as_str().and_then(clock::parse_iso).map(|ms| format::full(lang, &format::local(ms)))
            }
            "entity_metadata" => value["location"].as_str().map(str::to_owned),
            "default_reaction_emoji" => value["emoji_name"].as_str().map(str::to_owned),
            _ => None,
        };
        let text = named.unwrap_or_else(|| match value {
            Value::Bool(on) => if *on { a::YES } else { a::NO }.get(lang).to_owned(),
            Value::String(text) if lang == Lang::French => format!("«\u{a0}{text}\u{a0}»"),
            Value::String(text) => format!("“{text}”"),
            other => other.to_string(),
        });
        if text.chars().count() > LONGEST { text.chars().take(LONGEST).chain(['…']).collect() } else { text }
    }
}

fn label(key: &str) -> Option<Text> {
    Some(match key {
        "name" => a::K_NAME,
        "description" => a::K_DESCRIPTION,
        "icon_hash" => a::K_ICON,
        "banner_hash" | "splash_hash" => a::K_BANNER,
        "avatar_hash" => a::K_AVATAR,
        "image_hash" => a::K_IMAGE,
        "owner_id" => a::K_OWNER,
        "system_channel_id" => a::K_SYSTEM_CHANNEL,
        "rules_channel_id" => a::K_RULES_CHANNEL,
        "afk_channel_id" => a::K_AFK_CHANNEL,
        "default_message_notifications" => a::K_NOTIFICATIONS,
        "verification_level" => a::K_VERIFICATION,
        "features" => a::K_FEATURES,
        "type" => a::K_TYPE,
        "topic" => a::K_TOPIC,
        "nsfw" => a::K_NSFW,
        "parent_id" => a::K_PARENT,
        "position" => a::K_POSITION,
        "rate_limit_per_user" | "default_thread_rate_limit_per_user" => a::K_SLOW_MODE,
        "permission_overwrites" => a::K_OVERWRITES,
        "available_tags" | "applied_tags" | "tags" => a::K_TAGS,
        "auto_archive_duration" | "default_auto_archive_duration" => a::K_AUTO_ARCHIVE,
        "archived" => a::K_ARCHIVED,
        "locked" => a::K_LOCKED,
        "nick" => a::K_NICK,
        "communication_disabled_until" => a::K_TIMEOUT,
        "color" => a::K_COLOR,
        "hoist" => a::K_HOIST,
        "mentionable" => a::K_MENTIONABLE,
        "unicode_emoji" | "default_reaction_emoji" => a::K_EMOJI,
        "code" => a::K_CODE,
        "channel_id" => a::K_CHANNEL,
        "inviter_id" => a::K_INVITER,
        "max_age" => a::K_MAX_AGE,
        "max_uses" => a::K_MAX_USES,
        "uses" => a::K_USES,
        "scheduled_start_time" => a::K_START,
        "scheduled_end_time" => a::K_END,
        "status" => a::K_STATUS,
        "entity_metadata" => a::K_LOCATION,
        _ => return None,
    })
}

impl Audit {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            guild,
            person: None,
            action: None,
            entries: Loaded::Waiting,
            known: Known::default(),
            has_more: false,
            asking: None,
            open: HashSet::new(),
            list: ListState::new(0, ListAlignment::Top, px(400.0)),
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.entries = Loaded::Waiting;
        self.open.clear();
        self.asking = None;
        self.list.reset(0);
        self.ask(None, cx);
        cx.notify();
    }

    fn ask(&mut self, before: Option<Snowflake>, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        let query = AuditQuery { user: self.person, action: self.action, before };
        self.asking = Some(cx.spawn(async move |this, cx| {
            let result = core.audit_log(guild, query).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                match result {
                    Ok(log) => {
                        this.known.users.extend(log.users.into_iter().map(|u| (u.id, u)));
                        this.known.webhooks.extend(log.webhooks.into_iter().map(|w| (w.id, w)));
                        let new = log.audit_log_entries;
                        if before.is_none() {
                            this.known.names.clear();
                        }
                        this.known.learn_names(&new);
                        let mut all = match std::mem::replace(&mut this.entries, Loaded::Waiting) {
                            Loaded::Ready(all) if before.is_some() => all,
                            _ => Vec::new(),
                        };
                        let from = all.len();
                        all.extend(new);
                        let added = all.len() - from;
                        this.has_more = added >= PAGE && all.len() < MAX_ENTRIES;
                        this.list.splice(from..from, added);
                        this.entries = Loaded::Ready(all);
                    }
                    Err(e) if before.is_some() => {
                        this.has_more = false;
                        let text = errors::describe(&e, cx.lang());
                        overlay::toast(text, cx);
                    }
                    Err(e) => this.entries = Loaded::Failed(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        }));
    }

    fn line(&self, index: usize, cx: &App) -> Option<Line> {
        let entry = self.entries.ready()?.get(index)?;
        let lang = cx.lang();
        cx.core().read(|state| {
            let namer = Namer { state, guild: self.guild, known: &self.known, lang };
            let (sentence, glyph) = namer.sentence(entry);
            Some(Line {
                id: entry.id,
                who: entry.user_id.map(|id| namer.user(id)).unwrap_or_default().into(),
                user: entry.user_id,
                sentence: sentence.into(),
                glyph,
                changes: namer.changes(entry).into_iter().map(Into::into).collect(),
            })
        })
    }

    fn row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let count = self.entries.ready().map_or(0, Vec::len);
        if index + 10 >= count && self.has_more && self.asking.is_none() {
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, cx| {
                    let last = this.entries.ready().and_then(|e| e.last()).map(|e| e.id);
                    if this.asking.is_none() && last.is_some() {
                        this.ask(last, cx);
                    }
                });
            });
        }
        let Some(line) = self.line(index, cx) else { return div().into_any_element() };
        let m = *cx.ui().metrics();
        let id = line.id;
        let open = self.open.contains(&id);
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let when = format::message_time(cx.lang(), &format::local(id.timestamp_ms()), format::now().date());
        let avatar = line.user.and_then(|user| {
            cx.core().read(|s| {
                let instance = s.instance(self.guild.instance)?;
                let user = self.known.users.get(&user).or_else(|| instance.users.get(&user))?;
                crate::images::avatar(instance, user, m.avatar_list)
            })
        });
        let ink = match line.glyph {
            Glyph::Add | Glyph::Undo => ColorRole::SUCCESS,
            Glyph::Delete | Glyph::Gavel | Glyph::PersonRemove => ColorRole::ERROR,
            _ => ColorRole::PRIMARY,
        };
        let expandable = !line.changes.is_empty();
        let details = (open && expandable).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .pt(px(m.gap))
                .pl(px(m.icon + m.avatar_list + m.gap * 3.0))
                .type_scale(Type::Body)
                .text_color(muted)
                .children(line.changes.into_iter().enumerate().map(|(i, change)| {
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(format!("{:02}", i + 1))
                        .child(div().flex_1().min_w_0().child(change))
                }))
        });
        let row = div()
            .id(("entry", id.0))
            .flex()
            .flex_col()
            .w_full()
            .px(px(m.padding * 0.75))
            .py(px(m.gap))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .when(expandable, |d| {
                d.cursor_pointer().hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08))).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if !this.open.remove(&id) {
                            this.open.insert(id);
                        }
                        // Its height changes.
                        this.list.splice(index..index + 1, 1);
                        cx.notify();
                    },
                ))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap * 1.25))
                    .child(icon(line.glyph, px(m.icon_small)).text_color(color(ink)))
                    .child(Avatar::new("avatar", line.who, m.avatar_list).image(avatar))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().type_scale(Type::Label).child(line.sentence))
                            .child(div().type_scale(Type::Small).text_color(muted).child(when)),
                    )
                    .when(expandable, |d| {
                        d.child(icon(if open { Glyph::ChevronUp } else { Glyph::ChevronDown }, px(m.icon_small)))
                    }),
            )
            .children(details);
        div().w_full().pb(px(m.gap * 0.75)).child(row).into_any_element()
    }

    fn choose_person(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        // Those who appear in the log, moderators rather than everyone.
        let mut people: Vec<_> = self.known.users.values().cloned().collect();
        people.sort_by_cached_key(|u| u.username.to_lowercase());
        let instance = self.guild.instance;
        let list = move |cx: &App| {
            let all = Choice::new(0, cx.t(t::ALL_PEOPLE), Look::Glyph(Glyph::Members));
            let one = |user: &User| {
                let avatar =
                    cx.core().read(|s| s.instance(instance).and_then(|i| crate::images::avatar(i, user, 24.0)));
                Choice::new(user.id.0, user.username.clone(), Look::Person(avatar))
            };
            std::iter::once(all).chain(people.iter().map(one)).collect()
        };
        choose::open(at, list, window, cx, move |id, _, cx| {
            let _ = this.update(cx, |this, cx| {
                this.person = Some(Snowflake(id)).filter(|id| id.0 != 0);
                this.reload(cx);
            });
        });
    }

    fn choose_action(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let list = |cx: &App| {
            let all = Choice::new(0, cx.t(t::ALL_ACTIONS), Look::Glyph(Glyph::History));
            let one = |(id, label): &(u32, Text)| Choice::new(u64::from(*id), cx.t(*label), Look::Plain);
            std::iter::once(all).chain(ACTIONS.iter().map(one)).collect()
        };
        choose::open(at, list, window, cx, move |id, _, cx| {
            let _ = this.update(cx, |this, cx| {
                this.action = u32::try_from(id).ok().filter(|id| *id != 0);
                this.reload(cx);
            });
        });
    }
}

impl Render for Audit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let person = self.person.map(|id| {
            let name = self.known.users.get(&id).map_or_else(|| id.to_string(), |u| u.username.clone());
            Choice::new(id.0, name, Look::Glyph(Glyph::Person))
        });
        let person = person.unwrap_or_else(|| Choice::new(0, cx.t(t::ALL_PEOPLE), Look::Glyph(Glyph::Members)));
        let action = self.action.and_then(|id| ACTIONS.iter().find(|(a, _)| *a == id));
        let action = action.map_or(t::ALL_ACTIONS, |(_, label)| *label);
        let action = Choice::new(0, cx.t(action), Look::Glyph(Glyph::History));
        let filter = |title: Text, field: Stateful<Div>| {
            div()
                .flex_1()
                .min_w(px(200.0))
                .child(
                    div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(title)),
                )
                .child(field)
        };
        let by_person = filter(t::BY_PERSON, select("person", &person, cx)).on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e: &MouseDownEvent, window, cx| this.choose_person(e.position, window, cx)),
        );
        let by_action = filter(t::BY_ACTION, select("action", &action, cx)).on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e: &MouseDownEvent, window, cx| this.choose_action(e.position, window, cx)),
        );
        let count = self.entries.ready().map_or(0, Vec::len);
        let content = match self.entries.placeholder(cx.listener(|this, _, _, cx| this.reload(cx)), cx) {
            Some(waiting) => waiting,
            None if count == 0 => {
                EmptyState::new(Glyph::History, cx.t(t::NO_ENTRIES)).detail(cx.t(t::NO_ENTRIES_D)).into_any_element()
            }
            None => list(self.list.clone(), cx.processor(|this, i: usize, _, cx| this.row(i, cx)))
                .size_full()
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap(px(m.padding))
            .child(div().flex().flex_none().flex_wrap().gap(px(m.padding)).child(by_person).child(by_action))
            .child(div().flex_1().min_h_0().child(content))
    }
}

#[cfg(test)]
mod tests {
    use super::{ACTIONS, AuditEntry, Known, Namer};
    use crate::i18n::Lang;
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use turbocord_core::{InstanceId, Key, Snowflake, State};
    use turbocord_model::User;

    fn read(entry: Value) -> (String, Vec<String>) {
        let known = Known {
            users: HashMap::from([
                (Snowflake(1), User { id: Snowflake(1), username: "alice".into(), ..Default::default() }),
                (Snowflake(2), User { id: Snowflake(2), username: "bob".into(), ..Default::default() }),
            ]),
            ..Default::default()
        };
        read_among(entry, known)
    }

    fn read_among(entry: Value, known: Known) -> (String, Vec<String>) {
        let state = State::default();
        let namer =
            Namer { state: &state, guild: Key::new(InstanceId(1), Snowflake(9)), known: &known, lang: Lang::French };
        let entry: AuditEntry = serde_json::from_value(entry).unwrap();
        (namer.sentence(&entry).0, namer.changes(&entry))
    }

    #[test]
    fn what_is_gone_is_named_by_other_entries() {
        let colour = json!({ "id": "6", "action_type": 31, "user_id": "1", "target_id": "77",
            "changes": [{ "key": "color", "new_value": 255 }] });
        assert_eq!(read(colour.clone()).0, "alice a modifié le rôle (77)");
        let entries = json!([
            { "id": "9", "action_type": 32, "target_id": "77", "changes": [{ "key": "name", "old_value": "Crew" }] },
            { "id": "8", "action_type": 31, "target_id": "77",
                "changes": [{ "key": "name", "old_value": "Équipe", "new_value": "Crew" }] },
            { "id": "5", "action_type": 30, "target_id": "77", "changes": [{ "key": "name", "new_value": "Équipe" }] },
        ]);
        let entries: Vec<AuditEntry> = serde_json::from_value(entries).unwrap();
        let mut known = Known::default();
        known.learn_names(&entries);
        assert_eq!(known.names["77"], "Crew", "the last one");
        assert!(read_among(colour, known).0.ends_with("a modifié le rôle Crew"));
    }

    #[test]
    fn actions_read_as_sentences() {
        let ban = json!({ "id": "5", "action_type": 22, "user_id": "1", "target_id": "2", "reason": "spam" });
        assert_eq!(read(ban), ("alice a banni bob".into(), vec!["Raison : spam".into()]));
        let role = json!({
            "id": "5", "action_type": 31, "user_id": "1", "target_id": "77", "changes": [
                { "key": "name", "old_value": "Équipe", "new_value": "Crew" },
                { "key": "permissions", "old_value": "2", "new_value": "4" },
                { "key": "color", "new_value": 255 },
            ],
        });
        let (sentence, changes) = read(role);
        assert_eq!(sentence, "alice a modifié le rôle Crew");
        assert_eq!(
            changes,
            [
                "Nom : «\u{a0}Équipe\u{a0}» → «\u{a0}Crew\u{a0}»",
                "Accordé : Bannir des membres",
                "Retiré : Expulser des membres",
                "Couleur : #0000FF",
            ]
        );
        let silence = |value| {
            json!({ "id": "5", "action_type": 24, "user_id": "1", "target_id": "2",
                "changes": [{ "key": "communication_disabled_until", "new_value": value }] })
        };
        assert_eq!(read(silence(json!("2026-12-28T10:00:00Z"))).0, "alice a exclu bob temporairement");
        assert_eq!(read(silence(json!(null))).0, "alice a levé l’exclusion de bob");
        let unknown = json!({ "id": "5", "action_type": 999, "user_id": null });
        assert!(read(unknown).0.contains("999"));
    }

    #[test]
    fn every_filter_has_its_sentence() {
        for (action, label) in ACTIONS {
            let (sentence, _) = read(json!({ "id": "5", "action_type": action, "user_id": "1", "target_id": "2" }));
            assert!(!sentence.contains("TurboCord"), "{}: {sentence}", label.en);
        }
    }
}
