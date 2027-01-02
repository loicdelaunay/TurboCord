//! A question for newcomers, and each of its answers, in two dialogs one over the other.

use super::onboarding::{is_sound, new_id};
use crate::{
    i18n::{Text, Translate, admin as t, common, manage as mt},
    images,
    manage::{
        picks::{Changed, What, picks, problem, title},
        widgets::{card, hint},
    },
    overlay, popups,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::rc::Rc;
use turbocord_core::{Key, Location};
use turbocord_model::{Emoji, OnboardingOption, OnboardingPrompt};
use turbocord_ui::{
    Label, UiExt,
    base::{IconBtn, Tone, emoji_glyph},
    controls::{Emphasis, button, segmented, switch, text_field},
    icons::{Glyph, icon},
    media::{Fit, Picture},
    overlay::{dialog, dialog_body},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// A guild has fewer roles and channels than that.
const MANY: usize = 500;

type Finish<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// What a picker writes: the emoji, or `<a:name:number>`.
fn read(text: &str) -> Emoji {
    let inside = text.strip_prefix('<').and_then(|t| t.strip_suffix('>'));
    let parts: Vec<_> = inside.map(|t| t.split(':').collect()).unwrap_or_default();
    match parts[..] {
        [animated, name, id] => {
            Emoji { id: id.parse().ok(), name: Some(name.to_owned()), animated: animated == "a", ..Default::default() }
        }
        _ => Emoji { name: Some(text.to_owned()), ..Default::default() },
    }
}

/// The emoji of an answer. Servers send one without anything in it for none.
pub fn draw_emoji(guild: Key, emoji: Option<&Emoji>, side: f32, cx: &App) -> Option<AnyElement> {
    let emoji = emoji?;
    if let Some(id) = emoji.id.filter(|id| id.0 != 0) {
        let source = cx.core().read(|s| images::emoji(s, guild.instance, id, emoji.animated, side));
        return Some(Picture::square(("emoji", id.0), source, side).fit(Fit::Contain).into_any_element());
    }
    let name = emoji.name.clone().filter(|n| !n.is_empty())?;
    Some(emoji_glyph(name, side, cx).into_any_element())
}

pub fn blank(arrival: bool) -> OnboardingPrompt {
    OnboardingPrompt { id: new_id(std::iter::empty()), in_onboarding: arrival, ..Default::default() }
}

struct Question {
    guild: Key,
    prompt: OnboardingPrompt,
    new: bool,
    title: Entity<InputState>,
    done: Finish<OnboardingPrompt>,
    _typed: Subscription,
}

pub fn open(
    guild: Key,
    prompt: OnboardingPrompt,
    new: bool,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(OnboardingPrompt, &mut Window, &mut App) + 'static,
) {
    let view = cx.new(|cx| {
        let title = cx.new(|cx| InputState::new(window, cx).default_value(prompt.title.clone()));
        let typed = cx.subscribe(&title, |this: &mut Question, title, _: &InputEvent, cx| {
            this.prompt.title = title.read(cx).value().to_string();
            cx.notify();
        });
        Question { guild, prompt, new, title, done: Rc::new(done), _typed: typed }
    });
    overlay::dialog(view.clone(), window, cx);
    if new {
        overlay::focus_field(&view.read(cx).title, window);
    }
}

fn finish<T: 'static>(value: T, done: &Finish<T>, window: &mut Window, cx: &mut App) {
    let done = done.clone();
    window.defer(cx, move |window, cx| {
        overlay::close(window, cx);
        done(value, window, cx);
    });
}

impl Question {
    fn open(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let option = match index {
            Some(i) => self.prompt.options[i].clone(),
            None => {
                let used = self.prompt.options.iter().map(|o| o.id.0).chain([self.prompt.id.0]);
                OnboardingOption { id: new_id(used), ..Default::default() }
            }
        };
        let this = cx.weak_entity();
        let done = move |option: OnboardingOption, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                match index.and_then(|i| this.prompt.options.get_mut(i)) {
                    Some(known) => *known = option,
                    None => this.prompt.options.push(option),
                }
                cx.notify();
            });
        };
        let (guild, new) = (self.guild, index.is_none());
        open_answer(guild, option, new, window, cx, done);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let option = &self.prompt.options[index];
        let name: SharedString = option.title.clone().into();
        let gives = t::roles_and_channels(cx.lang(), option.role_ids.len(), option.channel_ids.len());
        let last = self.prompt.options.len() - 1;
        let step = |id: &'static str, glyph, label: Text, other: Option<usize>, cx: &mut Context<Self>| {
            IconBtn::new(id, glyph, cx.t(label)).disabled(other.is_none()).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(other) = other {
                        this.prompt.options.swap(index, other);
                    }
                    cx.notify();
                },
            ))
        };
        let up = step("up", Glyph::ChevronUp, t::MOVE_UP, index.checked_sub(1), cx);
        let down = step("down", Glyph::ChevronDown, t::MOVE_DOWN, Some(index + 1).filter(|i| *i <= last), cx);
        let emoji = draw_emoji(self.guild, option.emoji.as_ref(), 24.0, cx)
            .unwrap_or_else(|| icon(Glyph::Check, px(18.0)).into_any_element());
        card(cx)
            .id(("answer", index))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .child(div().flex().flex_none().justify_center().w(px(28.0)).child(emoji))
            .child(
                div()
                    .id("open")
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .tab_index(0)
                    .cursor_pointer()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().type_scale(Type::Label).child(name))
                    .child(
                        div()
                            .truncate()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(gives),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.open(Some(index), window, cx))),
            )
            .child(up)
            .child(down)
            .child(IconBtn::new("remove", Glyph::Delete, cx.t(mt::REMOVE)).tone(Tone::Danger).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.prompt.options.remove(index);
                    cx.notify();
                },
            )))
            .into_any_element()
    }
}

impl Render for Question {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prompt = &self.prompt;
        let ready = is_sound(prompt);
        let toggle = |id,
                      label: Text,
                      detail: Option<Text>,
                      on,
                      set: fn(&mut OnboardingPrompt, bool),
                      cx: &mut Context<Self>| {
            let control = switch(
                id,
                cx.t(label),
                on,
                cx.listener(move |this, on: &bool, _, cx| {
                    set(&mut this.prompt, *on);
                    cx.notify();
                }),
            );
            let row = SettingRow::new(cx.t(label)).control(control);
            match detail {
                Some(detail) => row.detail(cx.t(detail)),
                None => row,
            }
            .into_any_element()
        };
        let this = cx.weak_entity();
        let look = segmented(
            "look",
            cx.t(t::LOOK),
            [("0".into(), cx.t(t::LOOK_BUTTONS)), ("1".into(), cx.t(t::LOOK_LIST))],
            prompt.kind.to_string(),
            move |kind: &SharedString, _: &mut Window, cx: &mut App| {
                let kind = kind.parse().unwrap_or(0);
                let _ = this.update(cx, |this, cx| {
                    this.prompt.kind = kind;
                    cx.notify();
                });
            },
            cx,
        );
        let rows = [
            toggle("required", t::REQUIRED, None, prompt.required, |p, on| p.required = on, cx),
            toggle("single", t::SINGLE, None, prompt.single_select, |p, on| p.single_select = on, cx),
            toggle("arrival", t::ARRIVAL, Some(t::ARRIVAL_D), prompt.in_onboarding, |p, on| p.in_onboarding = on, cx),
            SettingRow::new(cx.t(t::LOOK)).control(look).into_any_element(),
        ];
        let answers: Vec<_> = (0..self.prompt.options.len()).map(|i| self.row(i, cx)).collect();
        let none = answers.is_empty().then(|| hint(cx.t(t::GIVES_SOMETHING)));
        let add = button("add", cx.t(t::ADD_ANSWER), Emphasis::Tonal, cx)
            .on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx)));
        let head = if self.new { t::ADD_QUESTION } else { t::EDIT_QUESTION };
        dialog("question", cx.t(head), |window, cx| _ = overlay::close(window, cx))
            .width(620.0)
            .content(
                dialog_body()
                    .child(text_field("title", &self.title, cx.t(t::QUESTION), cx).max_length(100))
                    .child(setting_group(None, rows, cx))
                    .child(title(t::ANSWERS, cx))
                    .children(answers)
                    .children(none)
                    .child(div().flex().child(add)),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(button("ok", cx.t(common::OK), Emphasis::Filled, cx).disabled(!ready).on_click(cx.listener(
                |this, _, window, cx| {
                    let mut prompt = this.prompt.clone();
                    prompt.title = prompt.title.trim().to_owned();
                    finish(prompt, &this.done, window, cx);
                },
            )))
    }
}

struct Answer {
    guild: Key,
    option: OnboardingOption,
    new: bool,
    title: Entity<InputState>,
    description: Entity<InputState>,
    done: Finish<OnboardingOption>,
    _typed: [Subscription; 2],
}

fn open_answer(
    guild: Key,
    option: OnboardingOption,
    new: bool,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(OnboardingOption, &mut Window, &mut App) + 'static,
) {
    let view = cx.new(|cx| {
        let field = |text: String, cx: &mut Context<Answer>, window: &mut Window| {
            cx.new(|cx| InputState::new(window, cx).default_value(text))
        };
        let title = field(option.title.clone(), cx, window);
        let description = field(option.description.clone().unwrap_or_default(), cx, window);
        let typed = [&title, &description].map(|f| {
            cx.subscribe(f, |this: &mut Answer, _, _: &InputEvent, cx| {
                this.option.title = this.title.read(cx).value().to_string();
                let text = this.description.read(cx).value().trim().to_owned();
                this.option.description = Some(text).filter(|t| !t.is_empty());
                cx.notify();
            })
        });
        Answer { guild, option, new, title, description, done: Rc::new(done), _typed: typed }
    });
    overlay::dialog(view.clone(), window, cx);
    if new {
        overlay::focus_field(&view.read(cx).title, window);
    }
}

impl Answer {
    fn emoji(&self, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        // The picker shows the emoji of the guild of a channel.
        let channel = match cx.core().read(|s| s.entrance(self.guild)) {
            Location::Channel(channel) => channel,
            _ => self.guild,
        };
        let drawn = draw_emoji(self.guild, self.option.emoji.as_ref(), 26.0, cx);
        let clear = drawn.is_some().then(|| {
            IconBtn::new("clear", Glyph::Close, cx.t(mt::REMOVE)).on_click(cx.listener(|this, _, _, cx| {
                this.option.emoji = None;
                cx.notify();
            }))
        });
        let choose = button("choose", cx.t(mt::CHOOSE_EMOJI), Emphasis::Tonal, cx).on_click(cx.listener(
            move |_, e: &ClickEvent, window, cx| {
                let this = cx.weak_entity();
                popups::emoji::pick(channel, e.position(), window, cx, move |emoji, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.option.emoji = Some(read(&emoji));
                        cx.notify();
                    });
                });
            },
        ));
        div().flex().items_center().gap(px(m.gap)).children(drawn).children(clear).child(choose)
    }
}

impl Render for Answer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = |what: What, cx: &mut Context<Self>| {
            let (id, chosen) = match what {
                What::Channels => ("channels", &self.option.channel_ids),
                _ => ("roles", &self.option.role_ids),
            };
            let this = cx.weak_entity();
            let changed: Changed = Rc::new(move |new, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    match what {
                        What::Channels => this.option.channel_ids = new,
                        _ => this.option.role_ids = new,
                    }
                    cx.notify();
                });
            });
            picks(id, self.guild, what, chosen, MANY, Some(changed), cx)
        };
        let gives = !(self.option.role_ids.is_empty() && self.option.channel_ids.is_empty());
        let ready = gives && !self.option.title.trim().is_empty();
        let rows = [
            SettingRow::new(cx.t(t::ANSWER_EMOJI)).control(self.emoji(cx)).into_any_element(),
            SettingRow::new(cx.t(t::GIVES_ROLES)).control(list(What::RolesToGive, cx)).below().into_any_element(),
            SettingRow::new(cx.t(t::GIVES_CHANNELS)).control(list(What::Channels, cx)).below().into_any_element(),
        ];
        let head = if self.new { t::ADD_ANSWER } else { t::EDIT_ANSWER };
        dialog("answer", cx.t(head), |window, cx| _ = overlay::close(window, cx))
            .width(560.0)
            .content(
                dialog_body()
                    .child(text_field("title", &self.title, cx.t(t::ANSWER_TITLE), cx).max_length(100))
                    .child(
                        text_field("description", &self.description, cx.t(t::ANSWER_DESCRIPTION), cx).max_length(100),
                    )
                    .child(setting_group(None, rows, cx))
                    .when(!gives, |d| d.child(problem(cx.t(t::GIVES_SOMETHING)))),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(button("ok", cx.t(common::OK), Emphasis::Filled, cx).disabled(!ready).on_click(cx.listener(
                |this, _, window, cx| {
                    let mut option = this.option.clone();
                    option.title = option.title.trim().to_owned();
                    finish(option, &this.done, window, cx);
                },
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::read;
    use turbocord_core::Snowflake;

    #[test]
    fn emoji_of_the_picker() {
        let custom = read("<a:party:42>");
        assert_eq!((custom.id, custom.name.as_deref(), custom.animated), (Some(Snowflake(42)), Some("party"), true));
        assert!(!read("<:hills:81>").animated);
        assert_eq!((read("🎉").id, read("🎉").name.as_deref()), (None, Some("🎉")));
    }
}
