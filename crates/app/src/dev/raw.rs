//! Objects as they are held in memory, and why someone may do something.

use crate::{
    format,
    i18n::{Lang, Translate, dev as t},
    overlay as over,
    shared::{AppExt, copy},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{
    Key, Snowflake, clock,
    devtools::{Explained, Reason, channel_json, explain_permissions, guild_json, message_json},
};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, SearchBox, button, switch},
    icons::{Glyph, icon},
    overlay::{MenuEntry, dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

/// What a menu is about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Object {
    Message {
        channel: Key,
        id: Snowflake,
    },
    Channel(Key),
    Guild(Key),
    /// Someone, as seen from a channel.
    User {
        channel: Key,
        id: Snowflake,
    },
}

fn json(object: Object, cx: &App) -> Option<String> {
    cx.core().read(|s| match object {
        Object::Message { channel, id } => message_json(s, channel, id),
        Object::Channel(channel) => channel_json(s, channel),
        Object::Guild(guild) => guild_json(s, guild),
        Object::User { channel, id } => serde_json::to_string_pretty(s.user(channel.with(id))?).ok(),
    })
}

/// To the millisecond, in the user's time and in the one of servers.
pub fn precise(ms: u64) -> String {
    format!("{} · {}", format::local(ms).strftime("%Y-%m-%d %H:%M:%S%.3f %:z"), clock::to_iso(ms))
}

/// Below the identifier of a menu, in developer mode only.
pub fn entry(object: Object, cx: &App) -> Option<MenuEntry> {
    if !super::is_on(cx) {
        return None;
    }
    let lang = cx.lang();
    let id = match object {
        Object::Message { id, .. } | Object::User { id, .. } => id,
        Object::Channel(key) | Object::Guild(key) => key.id,
    };
    let at = id.timestamp_ms();
    let when = format::local(at).strftime("%Y-%m-%d %H:%M:%S%.3f").to_string();
    let mut entries = vec![
        MenuEntry::new(cx.t(t::COPY_JSON), move |_, cx| {
            if let Some(json) = json(object, cx) {
                copy(json, cx);
            }
        })
        .icon(Glyph::Code),
        MenuEntry::new(t::created(lang, when), move |_, cx| copy(precise(at), cx)).icon(Glyph::Schedule),
    ];
    let subject = match object {
        Object::Channel(channel) => {
            cx.core().read(|s| s.instance(channel.instance).map(|i| i.me.id)).map(|me| (channel, me))
        }
        Object::User { channel, id } => Some((channel, id)),
        Object::Message { .. } | Object::Guild(_) => None,
    };
    if let Some((channel, user)) = subject {
        let open = MenuEntry::new(cx.t(t::PERMISSIONS), move |window, cx| permissions(channel, user, window, cx));
        entries.push(open.icon(Glyph::Shield));
    }
    Some(MenuEntry::submenu(cx.t(t::RAW), entries).icon(Glyph::Terminal))
}

struct Permissions {
    name: String,
    all: Vec<Explained>,
    held: bool,
    filter: Entity<InputState>,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

pub fn permissions(channel: Key, user: Snowflake, window: &mut Window, cx: &mut App) {
    let (name, all) = cx.core().read(|s| {
        let name = s.user(channel.with(user)).map(|u| s.display_name(channel, u).to_owned());
        let place = s.channel_name(channel);
        (format!("{} · #{place}", name.unwrap_or_default()), explain_permissions(s, channel, user))
    });
    let view = cx.new(|cx| {
        let placeholder = cx.t(t::SEARCH);
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let typed = cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Permissions { name, all, held: false, filter, scroll: UniformListScrollHandle::new(), _typed: typed }
    });
    over::dialog(view, window, cx);
}

fn why(reason: &Reason, lang: Lang) -> String {
    match reason {
        Reason::Owner => t::BY_OWNER.get(lang).into(),
        Reason::Administrator(role) => t::by_admin(lang, role),
        Reason::Roles(roles) => t::by_roles(lang, roles.join(", ")),
        Reason::Everyone => t::CHANNEL_EVERYONE.get(lang).into(),
        Reason::ChannelRoles(roles) => t::channel_roles(lang, roles.join(", ")),
        Reason::Member => t::CHANNEL_MEMBER.get(lang).into(),
        Reason::Private => t::BY_PRIVATE.get(lang).into(),
        Reason::Timeout => t::BY_TIMEOUT.get(lang).into(),
        Reason::Pending => t::BY_PENDING.get(lang).into(),
        Reason::Nowhere => t::BY_NOTHING.get(lang).into(),
    }
}

impl Render for Permissions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let wanted = self.filter.read(cx).value().trim().to_uppercase().replace(' ', "_");
        let shown: Vec<_> =
            self.all.iter().filter(|p| (p.held || !self.held) && p.name.contains(&wanted)).cloned().collect();
        let height = (window.bounds().size.height - px(300.0)).clamp(px(120.0), px(420.0));
        let rows = uniform_list("permissions", shown.len(), move |range, _, cx| {
            let mono = cx.ui().mono_family();
            range
                .map(|i| {
                    let p = &shown[i];
                    let (glyph, ink) =
                        if p.held { (Glyph::Check, ColorRole::SUCCESS) } else { (Glyph::Close, ColorRole::ERROR) };
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .h(px(24.0))
                        .gap(px(8.0))
                        .type_scale(Type::Small)
                        .child(icon(glyph, px(16.0)).text_color(color(ink)))
                        .child(div().flex_none().w(relative(0.5)).truncate().font_family(mono.clone()).child(p.name))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(why(&p.reason, lang)),
                        )
                })
                .collect::<Vec<_>>()
        });
        let this = cx.weak_entity();
        let held = switch("held", cx.t(t::ONLY_HELD), self.held, move |on, _, cx| {
            let on = *on;
            let _ = this.update(cx, |this, cx| {
                this.held = on;
                cx.notify();
            });
        });
        dialog("permissions", t::permissions_of(lang, &self.name), |window, cx| _ = over::close(window, cx))
            .width(560.0)
            .content(
                dialog_body()
                    .child(SearchBox::new("filter", &self.filter))
                    .child(div().flex().items_center().justify_between().child(cx.t(t::ONLY_HELD)).child(held))
                    .child(div().w_full().h(height).child(rows.track_scroll(&self.scroll).size_full())),
            )
            .action(
                button("close", cx.t(t::CLOSE), Emphasis::Filled, cx)
                    .on_click(|_, window, cx| _ = over::close(window, cx)),
            )
    }
}
