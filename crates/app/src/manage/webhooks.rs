//! The webhooks of a guild, or of one channel. Each opens on the spot.

use super::{
    choose::{self, Choice, Look},
    draft::{self, Draft, Drafted},
    pictures::{self, Picture},
    widgets::{Loaded, OnClick, PictureField, field_gap, hint, select},
};
use crate::{
    format,
    i18n::{Translate, dialogs as d, manage as t},
    overlay::{self, Confirm},
    shared::{AppExt, act_then, copy},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Key, Location, Snowflake, client::WebhookEdit};
use turbocord_model::{ChannelKind, User, Webhook};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    controls::{Emphasis, button, text_field},
    icons::{Glyph, icon},
    media::Source,
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// The webhook being changed.
struct Open {
    id: Snowflake,
    name: Entity<InputState>,
    channel: Option<Snowflake>,
    avatar: Option<Option<Picture>>,
    _typed: Subscription,
}

pub struct Webhooks {
    guild: Key,
    channel: Option<Key>,
    hooks: Loaded<Vec<Webhook>>,
    open: Option<Open>,
    draft: Draft,
}

fn holds_webhooks(kind: ChannelKind) -> bool {
    matches!(kind, ChannelKind::Text | ChannelKind::Announcement) || kind.is_forum()
}

impl Webhooks {
    pub fn new(guild: Key, channel: Option<Key>, cx: &mut Context<Self>) -> Self {
        let this = Self { guild, channel, hooks: Loaded::Waiting, open: None, draft: Draft::default() };
        this.load(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        let (core, guild, channel) = (cx.core().clone(), self.guild, self.channel);
        cx.spawn(async move |this, cx| {
            let result = match channel {
                Some(channel) => core.channel_webhooks(channel).await,
                None => core.guild_webhooks(guild).await,
            };
            let _ = this.update(cx, |this, cx| {
                this.hooks = Loaded::from(result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn edit(&mut self, hook: &Webhook, window: &mut Window, cx: &mut Context<Self>) {
        let value = hook.name.clone().unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let typed = cx.subscribe(&name, |_, _, _: &InputEvent, cx| cx.notify());
        let channel = hook.channel_id;
        self.open = Some(Open { id: hook.id, name, channel, avatar: None, _typed: typed });
        cx.notify();
    }

    /// Where a new one writes: this channel, or the first of the guild.
    fn place(&self, cx: &App) -> Option<Key> {
        self.channel.or_else(|| {
            let entrance = cx.core().read(|s| s.entrance(self.guild));
            let here = |c: &Key| cx.core().read(|s| s.channel(*c).is_some_and(|c| holds_webhooks(c.kind)));
            match entrance {
                Location::Channel(channel) if here(&channel) => Some(channel),
                _ => choose::channels(self.guild, holds_webhooks, cx).first().map(|c| self.guild.with(Snowflake(c.id))),
            }
        })
    }

    /// Whether changes keep the webhook open. Opening another one would lose them.
    fn keeps(&self, window: &mut Window, cx: &mut App) -> bool {
        self.changes(cx).is_some() && draft::keeps(window, cx)
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keeps(window, cx) {
            return;
        }
        let Some(place) = self.place(cx) else { return };
        // Names everyone would pick: the user changes it right after.
        const NAMES: [&str; 4] = ["Captain Hook", "Spidey Bot", "Messenger", "Courier"];
        let used = self.hooks.ready().map_or(0, Vec::len);
        let name = NAMES[used % NAMES.len()].to_owned();
        let this = cx.weak_entity();
        act_then(
            cx,
            |core| async move { core.create_webhook(place, name, None).await },
            move |hook, cx| {
                crate::shared::with_window(cx, move |window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.edit(&hook, window, cx);
                        if let Some(hooks) = this.hooks.ready_mut() {
                            hooks.insert(0, hook);
                        }
                    });
                });
            },
        );
    }

    fn changes(&self, cx: &App) -> Option<WebhookEdit> {
        let open = self.open.as_ref()?;
        let known = self.hooks.ready()?.iter().find(|h| h.id == open.id)?;
        let name = open.name.read(cx).value().trim().to_owned();
        let edit = WebhookEdit {
            name: (!name.is_empty() && known.name.as_deref() != Some(&name)).then_some(name),
            avatar: match &open.avatar {
                Some(Some(picture)) => picture.data().map(Some),
                Some(None) if known.avatar.is_some() => Some(None),
                _ => None,
            },
            channel_id: open.channel.filter(|c| known.channel_id != Some(*c)),
        };
        (edit.name.is_some() || edit.avatar.is_some() || edit.channel_id.is_some()).then_some(edit)
    }

    fn delete(&mut self, hook: &Webhook, window: &mut Window, cx: &mut Context<Self>) {
        let question = Confirm {
            title: d::delete_title(cx.lang(), hook.name.as_deref().unwrap_or_default()).into(),
            text: cx.t(t::DELETE_WEBHOOK_TEXT),
            action: cx.t(t::DELETE_WEBHOOK),
            danger: true,
        };
        let (key, id, this) = (self.guild.with(hook.id), hook.id, cx.weak_entity());
        overlay::confirm(question, window, cx, move |_, cx| {
            let this = this.clone();
            act_then(
                cx,
                |core| async move { core.delete_webhook(key).await },
                move |(), cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(hooks) = this.hooks.ready_mut() {
                            hooks.retain(|h| h.id != id);
                        }
                        this.open = None;
                        cx.notify();
                    });
                },
            );
        });
    }

    fn pick(&mut self, files: Option<Vec<std::path::PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let done = move |picture: Picture, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = &mut this.open {
                    open.avatar = Some(Some(picture));
                }
                cx.notify();
            });
        };
        match files {
            Some(files) => pictures::read(files.into_iter().take(1).collect(), pictures::AVATAR, window, cx, done),
            None => pictures::pick(pictures::AVATAR, false, window, cx, done),
        }
    }

    fn avatar(&self, hook: &Webhook, cx: &App) -> Option<Source> {
        let user = User { id: hook.id, avatar: Some(hook.avatar.clone()?), ..Default::default() };
        cx.core().read(|s| crate::images::avatar(s.instance(self.guild.instance)?, &user, 64.0))
    }

    fn row(&self, hook: &Webhook, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let open = self.open.as_ref().filter(|o| o.id == hook.id);
        let name: SharedString = hook.name.clone().unwrap_or_default().into();
        let date = format::date(lang, format::local(hook.id.timestamp_ms()).date());
        let detail: SharedString = match (hook.kind, &hook.user) {
            (2, _) => cx.t(t::FOLLOWED_CHANNEL),
            (3, _) => cx.t(t::APP_WEBHOOK),
            (_, Some(user)) => t::created_by(lang, &user.username, date).into(),
            (_, None) => t::created_on(lang, date).into(),
        };
        let channel = hook.channel_id.map(|c| cx.core().read(|s| s.channel_name(self.guild.with(c))));
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let clicked = hook.clone();
        let header = div()
            .id("header")
            .flex()
            .items_center()
            .gap(px(m.gap * 1.25))
            .p(px(m.padding * 0.75))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.06)))
            .child(Avatar::new("avatar", name.clone(), m.avatar_list.max(28.0)).image(self.avatar(hook, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().type_scale(Type::Label).child(name.clone()))
                    .child(div().truncate().type_scale(Type::Small).text_color(muted).child(detail)),
            )
            .children(
                channel.map(|c| div().flex_none().type_scale(Type::Small).text_color(muted).child(format!("#{c}"))),
            )
            .child(icon(if open.is_some() { Glyph::ChevronUp } else { Glyph::ChevronDown }, px(m.icon_small)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.keeps(window, cx) {
                    return;
                }
                if this.open.take().is_none_or(|o| o.id != clicked.id) {
                    this.edit(&clicked, window, cx);
                }
                cx.notify();
            }));
        div()
            .id(("webhook", hook.id.0))
            .flex()
            .flex_col()
            .w_full()
            .rounded(cx.ui().radius(12.0))
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(header)
            .children(open.map(|open| self.editor(hook, open, cx)))
            .into_any_element()
    }

    fn editor(&self, hook: &Webhook, open: &Open, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        const SIDE: f32 = 72.0;
        let source = match &open.avatar {
            Some(new) => new.as_ref().map(|p| p.preview.clone()),
            None => self.avatar(hook, cx),
        };
        let has = source.is_some();
        let (this, dropped, cleared) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let letters = hook.name.clone().unwrap_or_default().into();
        let picture = PictureField { source, letters, width: SIDE, height: SIDE, radius: cx.ui().round(SIDE) }.render(
            "avatar",
            cx.t(t::CHOOSE_PICTURE),
            cx,
            move |_, window, cx| _ = this.update(cx, |this, cx| this.pick(None, window, cx)),
            move |files, window, cx| _ = dropped.update(cx, |this, cx| this.pick(Some(files), window, cx)),
            has.then(|| -> OnClick {
                Box::new(move |_, _, cx| {
                    let _ = cleared.update(cx, |this, cx| {
                        if let Some(open) = &mut this.open {
                            open.avatar = Some(None);
                        }
                        cx.notify();
                    });
                })
            }),
        );
        let guild = self.guild;
        let channel = open
            .channel
            .map(|c| Choice::new(c.0, cx.core().read(|s| s.channel_name(guild.with(c))), Look::Glyph(Glyph::Text)));
        let channel = channel.unwrap_or_else(|| Choice::new(0, cx.t(t::NONE), Look::Plain));
        let place = select("channel", &channel, cx).on_click(cx.listener(move |_, e: &ClickEvent, window, cx| {
            let this = cx.weak_entity();
            let list = move |cx: &App| choose::channels(guild, holds_webhooks, cx);
            choose::open(e.position(), list, window, cx, move |id, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some(open) = &mut this.open {
                        open.channel = Some(Snowflake(id));
                    }
                    cx.notify();
                });
            });
        }));
        let url = hook.url.clone();
        let gone = hook.clone();
        div()
            .flex()
            .flex_col()
            .gap(field_gap(cx))
            .p(px(m.padding))
            .child(
                div().flex().flex_wrap().items_center().gap(field_gap(cx)).child(picture).child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(220.0))
                        .gap(px(m.gap * 1.5))
                        .child(text_field("name", &open.name, cx.t(t::WEBHOOK_NAME), cx).max_length(80))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(m.gap))
                                .child(div().flex_none().type_scale(Type::Label).child(cx.t(t::WEBHOOK_CHANNEL)))
                                .child(div().flex_1().min_w_0().child(place)),
                        ),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(m.gap))
                    .children(url.map(|url| {
                        button("copy", cx.t(t::COPY_WEBHOOK), Emphasis::Tonal, cx)
                            .on_click(move |_, _, cx| copy(url.clone(), cx))
                    }))
                    .child(
                        button("delete", cx.t(t::DELETE_WEBHOOK), Emphasis::Text, cx)
                            .on_click(cx.listener(move |this, _, window, cx| this.delete(&gone, window, cx))),
                    ),
            )
    }
}

impl Drafted for Webhooks {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((edit, open)) = self.changes(cx).zip(self.open.as_ref()) else { return };
        let (key, id) = (self.guild.with(open.id), open.id);
        draft::run(
            self,
            window,
            cx,
            |core| async move { core.edit_webhook(key, edit).await },
            move |this, new, _, _| {
                if let Some(hook) = this.hooks.ready_mut().and_then(|h| h.iter_mut().find(|h| h.id == id)) {
                    // The address does not always come back.
                    let url = new.url.clone().or_else(|| hook.url.clone());
                    let user = new.user.clone().or_else(|| hook.user.clone());
                    *hook = Webhook { url, user, ..new };
                }
                if this.open.as_ref().is_some_and(|o| o.id == id) {
                    this.open = None;
                }
            },
        );
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.take() else { return };
        if let Some(hook) = self.hooks.ready().and_then(|h| h.iter().find(|h| h.id == open.id)).cloned() {
            self.edit(&hook, window, cx);
        }
        cx.notify();
    }
}

impl Render for Webhooks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let bar = draft::bar(self, self.changes(cx).is_some(), window, cx);
        let waiting = self.hooks.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx);
        let rows: Vec<_> = self.hooks.ready().into_iter().flatten().map(|h| self.row(h, cx)).collect();
        let empty = self
            .hooks
            .ready()
            .is_some_and(Vec::is_empty)
            .then(|| EmptyState::new(Glyph::Webhook, cx.t(t::NO_WEBHOOKS)));
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            // Room for the bar of unsaved changes.
            .pb(px(72.0))
            .child(hint(cx.t(t::WEBHOOKS_INTRO)))
            .child(
                div().flex().child(
                    button("new", cx.t(t::NEW_WEBHOOK), Emphasis::Filled, cx)
                        .disabled(self.place(cx).is_none())
                        .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                ),
            )
            .children(waiting)
            .child(div().flex().flex_col().gap(px(m.gap)).children(rows))
            .children(empty)
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::testing;
    use core::prelude::v1::test;
    use turbocord_core::InstanceId;

    #[gpui_kit::test]
    fn changes_are_not_left_without_a_word(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let guild = Key::new(InstanceId(1), Snowflake(2));
        let hook = |id, name: &str| Webhook { id: Snowflake(id), name: Some(name.into()), ..Default::default() };
        let page = cx.update(|window, cx| {
            let page = cx.new(|cx| {
                let hooks = Loaded::Ready(vec![hook(10, "Captain Hook"), hook(11, "Courier")]);
                let mut page = Webhooks { guild, channel: None, hooks, open: None, draft: Draft::default() };
                page.edit(&hook(10, "Captain Hook"), window, cx);
                page
            });
            overlay::cover(page.clone(), window, cx);
            page
        });
        cx.run_until_parked();
        assert!(!cx.update(draft::keeps), "nothing was changed");

        let name = page.read_with(cx, |p, _| p.open.as_ref().expect("it is open").name.clone());
        cx.update(|window, cx| name.update(cx, |name, cx| name.set_value("Smee", window, cx)));
        cx.run_until_parked();
        assert!(cx.update(draft::keeps));
        assert!(page.update_in(cx, |p, window, cx| p.keeps(window, cx)), "nor for another webhook");

        page.update_in(cx, |p, window, cx| p.reset(window, cx));
        cx.run_until_parked();
        assert!(!cx.update(draft::keeps), "the changes are given up");
        let name = page.read_with(cx, |p, cx| p.open.as_ref().expect("still open").name.read(cx).value());
        assert_eq!(name, "Captain Hook");
    }
}
