//! Name, topic, slow mode, and what new threads and posts start with.

use super::tags::{self, Emoji};
use crate::{
    bridge::follow,
    i18n::{Lang, Text, Translate, calls as v, manage as t},
    manage::{
        choose::{Choice, Look},
        draft::{self, Draft, Drafted},
        guild::is_official,
        widgets::{field_gap, select},
    },
    overlay, popups,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use turbocord_core::{Change, Key, client::ChannelEdit};
use turbocord_model::{Channel, ChannelFlags, ChannelKind, DefaultReaction, ForumTag};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button, segmented, switch, text_area, text_field},
    icons::{Glyph, icon},
    overlay::MenuEntry,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// The slow modes of Discord, in seconds.
const SLOW_MODES: [u32; 14] = [0, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21_600];
/// In minutes.
const ARCHIVES: [u32; 4] = [60, 1440, 4320, 10_080];
/// How many people a voice channel can hold. 0 is as many as the server takes.
const LIMITS: [u32; 14] = [0, 2, 3, 4, 5, 6, 8, 10, 12, 15, 20, 25, 50, 99];
/// Of the sound, in bits per second. Discord takes more in guilds that pay for it.
const BITRATES: [u32; 7] = [8000, 16_000, 32_000, 48_000, 64_000, 80_000, 96_000];
/// What servers take when nothing was chosen.
const USUAL_ARCHIVE: u32 = 4320;
const MAX_TAGS: usize = 20;

/// "5 seconds", "2 hours", "3 days".
pub fn length(lang: Lang, seconds: u32) -> String {
    const UNITS: [(u32, Text, Text); 4] = [
        (86_400, Text { en: "{} day", fr: "{} jour" }, Text { en: "{} days", fr: "{} jours" }),
        (3600, Text { en: "{} hour", fr: "{} heure" }, Text { en: "{} hours", fr: "{} heures" }),
        (60, Text { en: "{} minute", fr: "{} minute" }, Text { en: "{} minutes", fr: "{} minutes" }),
        (1, Text { en: "{} second", fr: "{} seconde" }, Text { en: "{} seconds", fr: "{} secondes" }),
    ];
    if seconds == 0 {
        return t::OFF.get(lang).to_owned();
    }
    let unit = UNITS.into_iter().find(|(size, ..)| seconds.is_multiple_of(*size));
    let (size, one, many) = unit.unwrap_or(UNITS[3]);
    crate::i18n::plural(lang, u64::from(seconds / size), one, many)
}

pub struct Overview {
    channel: Key,
    known: Channel,
    /// What the fields below say, over what the server has.
    new: Channel,
    name: Entity<InputState>,
    topic: Entity<TextareaState>,
    draft: Draft,
    _subscriptions: Vec<Subscription>,
}

/// One of the durations kept with a channel.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pace {
    Channel,
    Threads,
}

impl Overview {
    pub fn new(channel: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let known = cx.core().read(|s| s.channel(channel).cloned()).unwrap_or_default();
        let value = known.name.clone().unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let topic = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10));
        let text = known.topic.clone().unwrap_or_default();
        topic.update(cx, |f, cx| f.set_value(text, window, cx));
        let subscriptions = vec![
            cx.subscribe(&name, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&topic, |_, _, _: &InputEvent, cx| cx.notify()),
            follow(cx, move |this, batch, cx| {
                if batch.any(|c| matches!(c, Change::Channels(_))) {
                    let new = cx.core().read(|s| s.channel(channel).cloned());
                    if let Some(new) = new.filter(|_| this.edit(cx).is_none()) {
                        (this.known, this.new) = (new.clone(), new);
                    }
                    cx.notify();
                }
            }),
        ];
        Self { channel, new: known.clone(), known, name, topic, draft: Draft::default(), _subscriptions: subscriptions }
    }

    fn edit(&self, cx: &App) -> Option<ChannelEdit> {
        let (old, new) = (&self.known, &self.new);
        let name = self.name.read(cx).value().trim().to_owned();
        let topic = Some(self.topic.read(cx).value().trim().to_owned()).filter(|t| !t.is_empty());
        let was = old.topic.clone().filter(|t| !t.is_empty());
        let edit = ChannelEdit {
            name: (Some(&name) != old.name.as_ref()).then_some(name),
            topic: (topic != was).then_some(topic),
            nsfw: (new.nsfw != old.nsfw).then_some(new.nsfw),
            rate_limit_per_user: (new.rate_limit_per_user != old.rate_limit_per_user)
                .then_some(new.rate_limit_per_user),
            default_auto_archive_duration: new
                .default_auto_archive_duration
                .filter(|d| Some(*d) != old.default_auto_archive_duration),
            default_thread_rate_limit_per_user: (new.default_thread_rate_limit_per_user
                != old.default_thread_rate_limit_per_user)
                .then_some(new.default_thread_rate_limit_per_user),
            available_tags: (new.available_tags != old.available_tags).then(|| new.available_tags.clone()),
            default_sort_order: (new.default_sort_order != old.default_sort_order).then_some(new.default_sort_order),
            default_reaction_emoji: (new.default_reaction_emoji != old.default_reaction_emoji)
                .then(|| new.default_reaction_emoji.as_deref().cloned()),
            flags: (new.flags != old.flags).then_some(new.flags),
            user_limit: new.user_limit.filter(|n| Some(*n) != old.user_limit),
            bitrate: new.bitrate.filter(|n| Some(*n) != old.bitrate),
            ..Default::default()
        };
        let changed = edit.name.is_some()
            || edit.topic.is_some()
            || edit.nsfw.is_some()
            || edit.rate_limit_per_user.is_some()
            || edit.default_auto_archive_duration.is_some()
            || edit.default_thread_rate_limit_per_user.is_some()
            || edit.available_tags.is_some()
            || edit.default_sort_order.is_some()
            || edit.default_reaction_emoji.is_some()
            || edit.flags.is_some()
            || edit.user_limit.is_some()
            || edit.bitrate.is_some();
        changed.then_some(edit)
    }

    fn slow_mode(&self, id: &'static str, which: Pace, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = match which {
            Pace::Channel => self.new.rate_limit_per_user,
            Pace::Threads => self.new.default_thread_rate_limit_per_user,
        };
        let value = Choice::new(0, length(cx.lang(), current), Look::Plain);
        select(id, &value, cx).w(px(180.0)).on_click(cx.listener(move |_, e: &ClickEvent, window, cx| {
            let this = cx.weak_entity();
            overlay::menu(e.position(), window, cx, move |_, cx| {
                let entry = |seconds: u32| {
                    let this = this.clone();
                    MenuEntry::new(length(cx.lang(), seconds), move |_, cx| {
                        let _ = this.update(cx, |this, cx| {
                            match which {
                                Pace::Channel => this.new.rate_limit_per_user = seconds,
                                Pace::Threads => this.new.default_thread_rate_limit_per_user = seconds,
                            }
                            cx.notify();
                        });
                    })
                    .checked(seconds == current)
                };
                SLOW_MODES.into_iter().map(entry).collect()
            });
        }))
    }

    fn archive(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.new.default_auto_archive_duration.unwrap_or(USUAL_ARCHIVE);
        let value = Choice::new(0, length(cx.lang(), current * 60), Look::Plain);
        select("archive", &value, cx).w(px(180.0)).on_click(cx.listener(move |_, e: &ClickEvent, window, cx| {
            let this = cx.weak_entity();
            overlay::menu(e.position(), window, cx, move |_, cx| {
                let entry = |minutes: u32| {
                    let this = this.clone();
                    MenuEntry::new(length(cx.lang(), minutes * 60), move |_, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.new.default_auto_archive_duration = Some(minutes);
                            cx.notify();
                        });
                    })
                    .checked(minutes == current)
                };
                ARCHIVES.into_iter().map(entry).collect()
            });
        }))
    }

    /// Something of a voice channel, among `values`, and the one it already has.
    fn number(
        &self,
        id: &'static str,
        current: u32,
        values: &'static [u32],
        say: fn(Lang, u32) -> String,
        set: fn(&mut Channel, u32),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let value = Choice::new(0, say(cx.lang(), current), Look::Plain);
        select(id, &value, cx).w(px(180.0)).on_click(cx.listener(move |_, e: &ClickEvent, window, cx| {
            let this = cx.weak_entity();
            overlay::menu(e.position(), window, cx, move |_, cx| {
                let entry = |value: u32| {
                    let this = this.clone();
                    MenuEntry::new(say(cx.lang(), value), move |_, cx| {
                        let _ = this.update(cx, |this, cx| {
                            set(&mut this.new, value);
                            cx.notify();
                        });
                    })
                    .checked(value == current)
                };
                let known = values.iter().copied().chain((!values.contains(&current)).then_some(current));
                let mut all: Vec<_> = known.collect();
                all.sort_unstable();
                all.into_iter().map(entry).collect()
            });
        }))
    }

    /// The limit and the sound of a voice channel.
    fn voice(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let limit = |lang, n: u32| if n == 0 { v::NO_LIMIT.get(lang).to_owned() } else { n.to_string() };
        let bits = |lang, n: u32| v::kilobits(lang, n / 1000);
        let (people, rate) = (self.new.user_limit.unwrap_or(0), self.new.bitrate.unwrap_or(64_000));
        let people = self.number("limit", people, &LIMITS, limit, |c, n| c.user_limit = Some(n), cx);
        let rate = self.number("bitrate", rate, &BITRATES, bits, |c, n| c.bitrate = Some(n), cx);
        vec![
            SettingRow::new(cx.t(v::USER_LIMIT)).detail(cx.t(v::USER_LIMIT_D)).control(people).into_any_element(),
            SettingRow::new(cx.t(v::BITRATE)).detail(cx.t(v::BITRATE_D)).control(rate).into_any_element(),
        ]
    }

    fn tags(&self, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let channel = self.channel;
        let chips = self.new.available_tags.iter().enumerate().map(|(i, tag)| {
            let emoji = Emoji { id: tag.emoji_id.filter(|id| id.0 != 0), name: tag.emoji_name.clone() };
            let edited = tag.clone();
            div()
                .id(("tag", i))
                .role(Role::Button)
                .aria_label(tag.name.clone())
                .flex()
                .items_center()
                .gap(px(6.0))
                .pl(px(12.0))
                .pr(px(4.0))
                .h(px(m.list_row.min(36.0)))
                .rounded(cx.ui().radius(10.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
                .children(emoji.draw(channel, 16.0, cx))
                .child(div().type_scale(Type::Label).child(tag.name.clone()))
                .when(tag.moderated, |d| d.child(icon(Glyph::Shield, px(14.0))))
                .child(
                    IconBtn::new(("remove-tag", i), Glyph::Close, cx.t(t::REMOVE)).size(24.0).icon_size(16.0).on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.new.available_tags.remove(i);
                            cx.notify();
                        }),
                    ),
                )
                .on_click(cx.listener(move |_, _, window, cx| {
                    let this = cx.weak_entity();
                    tags::edit(channel, edited.clone(), window, cx, move |tag, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if let Some(old) = this.new.available_tags.get_mut(i) {
                                *old = tag;
                            }
                            cx.notify();
                        });
                    });
                }))
        });
        let chips: Vec<_> = chips.collect();
        let add = button("add-tag", cx.t(t::ADD_TAG), Emphasis::Tonal, cx)
            .disabled(self.new.available_tags.len() >= MAX_TAGS)
            .on_click(cx.listener(move |_, _, window, cx| {
                let this = cx.weak_entity();
                tags::edit(channel, ForumTag::default(), window, cx, move |tag, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.new.available_tags.push(tag);
                        cx.notify();
                    });
                });
            }));
        div().flex().flex_wrap().items_center().gap(px(m.gap)).children(chips).child(add)
    }

    fn reaction(&self, cx: &mut Context<Self>) -> Div {
        let channel = self.channel;
        let emoji = self.new.default_reaction_emoji.as_deref();
        let emoji = emoji.map(|r| Emoji { id: r.emoji_id, name: r.emoji_name.clone() }).unwrap_or_default();
        let choose = button("reaction", cx.t(t::CHOOSE_EMOJI), Emphasis::Tonal, cx).on_click(cx.listener(
            move |_, e: &ClickEvent, window, cx| {
                let this = cx.weak_entity();
                popups::emoji::pick(channel, e.position(), window, cx, move |text, _, cx| {
                    let emoji = Emoji::read(&text);
                    let _ = this.update(cx, |this, cx| {
                        let reaction = DefaultReaction { emoji_id: emoji.id, emoji_name: emoji.name };
                        this.new.default_reaction_emoji = Some(Box::new(reaction));
                        cx.notify();
                    });
                });
            },
        ));
        let clear = (!emoji.is_none()).then(|| {
            IconBtn::new("no-reaction", Glyph::Close, cx.t(t::REMOVE)).on_click(cx.listener(|this, _, _, cx| {
                this.new.default_reaction_emoji = None;
                cx.notify();
            }))
        });
        div().flex().items_center().gap(px(8.0)).children(emoji.draw(channel, 26.0, cx)).children(clear).child(choose)
    }

    fn forum(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let required = self.new.flags.contains(ChannelFlags::REQUIRE_TAG);
        let require = switch(
            "require",
            cx.t(t::REQUIRE_TAG),
            required,
            cx.listener(|this, on: &bool, _, cx| {
                this.new.flags.set(ChannelFlags::REQUIRE_TAG, *on);
                cx.notify();
            }),
        );
        let this = cx.weak_entity();
        let order = segmented(
            "sort",
            cx.t(t::SORT_ORDER),
            [("0".into(), cx.t(t::SORT_ACTIVITY)), ("1".into(), cx.t(t::SORT_CREATION))],
            if self.new.default_sort_order == Some(1) { "1" } else { "0" },
            move |value: &SharedString, _: &mut Window, cx: &mut App| {
                let order = if value.as_ref() == "1" { 1 } else { 0 };
                let _ = this.update(cx, |this, cx| {
                    this.new.default_sort_order = Some(order);
                    cx.notify();
                });
            },
            cx,
        );
        // Nothing about the layout: posts are only drawn as a list, and what was chosen
        // elsewhere stays.
        vec![
            SettingRow::new(cx.t(t::TAGS)).detail(cx.t(t::TAGS_D)).control(self.tags(cx)).below().into_any_element(),
            SettingRow::new(cx.t(t::REQUIRE_TAG)).control(require).into_any_element(),
            SettingRow::new(cx.t(t::DEFAULT_REACTION))
                .detail(cx.t(t::DEFAULT_REACTION_D))
                .control(self.reaction(cx))
                .into_any_element(),
            SettingRow::new(cx.t(t::SORT_ORDER)).control(order).into_any_element(),
        ]
    }
}

impl Drafted for Overview {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(edit), channel) = (self.edit(cx), self.channel) else { return };
        draft::run(
            self,
            window,
            cx,
            |core| async move { core.edit_channel(channel, edit).await },
            |this, new, window, cx| {
                this.known = new;
                this.reset(window, cx);
            },
        );
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new = self.known.clone();
        let (name, topic) = (self.known.name.clone().unwrap_or_default(), self.known.topic.clone().unwrap_or_default());
        self.name.update(cx, |f, cx| f.set_value(name, window, cx));
        self.topic.update(cx, |f, cx| f.set_value(topic, window, cx));
        cx.notify();
    }
}

impl Render for Overview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.edit(cx).is_some();
        let bar = draft::bar(self, dirty, window, cx);
        let kind = self.known.kind;
        let page = div().flex().flex_col().w_full().gap(field_gap(cx)).pb(px(72.0));
        if kind == ChannelKind::Category {
            let name = text_field("name", &self.name, cx.t(t::CATEGORY_NAME), cx).max_length(100);
            return page.child(name).children(bar);
        }
        let forum = kind.is_forum();
        let topic = (!kind.is_voice()).then(|| {
            let label = if forum { t::GUIDELINES } else { t::TOPIC };
            let max = if forum && is_official(self.channel, cx) { 4096 } else { 1024 };
            text_area("topic", &self.topic, cx.t(label), cx).max_length(max)
        });
        let restricted = switch(
            "nsfw",
            cx.t(t::AGE_RESTRICTED),
            self.new.nsfw,
            cx.listener(|this, on: &bool, _, cx| {
                this.new.nsfw = *on;
                cx.notify();
            }),
        );
        let mut rows = vec![
            SettingRow::new(cx.t(t::SLOW_MODE))
                .detail(cx.t(t::SLOW_MODE_D))
                .control(self.slow_mode("slow", Pace::Channel, cx))
                .into_any_element(),
        ];
        if !kind.is_voice() {
            let label = if forum { t::THREAD_SLOW_MODE } else { t::THREAD_SLOW_MODE_THREADS };
            rows.push(
                SettingRow::new(cx.t(label)).control(self.slow_mode("slow-new", Pace::Threads, cx)).into_any_element(),
            );
        }
        rows.push(
            SettingRow::new(cx.t(t::AGE_RESTRICTED))
                .detail(cx.t(t::AGE_RESTRICTED_D))
                .control(restricted)
                .into_any_element(),
        );
        if !kind.is_voice() {
            let label = if forum { t::AUTO_ARCHIVE_POSTS } else { t::AUTO_ARCHIVE };
            rows.push(
                SettingRow::new(cx.t(label))
                    .detail(cx.t(t::AUTO_ARCHIVE_D))
                    .control(self.archive(cx))
                    .into_any_element(),
            );
        }
        let forum = forum.then(|| setting_group(None, self.forum(cx), cx));
        let voice = kind.is_voice().then(|| setting_group(None, self.voice(cx), cx));
        page.child(text_field("name", &self.name, cx.t(t::CHANNEL_NAME), cx).max_length(100))
            .children(topic)
            .children(forum)
            .children(voice)
            .child(setting_group(None, rows, cx))
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::length;
    use crate::i18n::Lang;

    #[test]
    fn lengths_in_words() {
        let words = |seconds| (length(Lang::English, seconds), length(Lang::French, seconds));
        assert_eq!(words(0), ("Off".into(), "Désactivé".into()));
        assert_eq!(words(5), ("5 seconds".into(), "5 secondes".into()));
        assert_eq!(words(3600), ("1 hour".into(), "1 heure".into()));
        assert_eq!(words(90), ("90 seconds".into(), "90 secondes".into()));
        assert_eq!(words(3 * 86_400), ("3 days".into(), "3 jours".into()));
    }
}
