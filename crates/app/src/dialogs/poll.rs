use crate::{
    chat::Composer,
    i18n::{Text, Translate, compose as t},
    overlay, popups,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Key, client::NewPoll};
use turbocord_model::{Emoji, PollMedia};
use turbocord_ui::{
    Label, UiExt,
    base::{IconBtn, emoji_glyph},
    controls::{Emphasis, button, segmented, switch, text_field},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// What servers accept.
const MAX_ANSWERS: usize = 10;
const MAX_QUESTION: usize = 300;
const MAX_ANSWER: usize = 55;
/// In hours.
const DURATIONS: [(u32, Text); 7] = [
    (1, t::HOURS_1),
    (4, t::HOURS_4),
    (8, t::HOURS_8),
    (24, t::HOURS_24),
    (72, t::DAYS_3),
    (168, t::WEEK_1),
    (336, t::WEEK_2),
];

/// For a channel, from its message field.
pub fn open(channel: Key, field: WeakEntity<Composer>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Poll::new(channel, field, window, cx));
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).question, window);
}

struct Answer {
    text: Entity<InputState>,
    emoji: Option<SharedString>,
    _changed: Subscription,
}

struct Poll {
    channel: Key,
    field: WeakEntity<Composer>,
    question: Entity<InputState>,
    answers: Vec<Answer>,
    hours: u32,
    several: bool,
    _changed: Subscription,
}

fn answer(window: &mut Window, cx: &mut Context<Poll>) -> Answer {
    let text = cx.new(|cx| InputState::new(window, cx));
    let changed = cx.subscribe(&text, |_, _, _: &InputEvent, cx| cx.notify());
    Answer { text, emoji: None, _changed: changed }
}

impl Poll {
    fn new(channel: Key, field: WeakEntity<Composer>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let question = cx.new(|cx| InputState::new(window, cx));
        let changed = cx.subscribe(&question, |_, _, _: &InputEvent, cx| cx.notify());
        let answers = vec![answer(window, cx), answer(window, cx)];
        Self { channel, field, question, answers, hours: 24, several: false, _changed: changed }
    }

    /// `None` as long as something is missing or too long.
    fn poll(&self, cx: &App) -> Option<NewPoll> {
        let question = self.question.read(cx).value().trim().to_owned();
        let answers: Vec<_> = self
            .answers
            .iter()
            .filter_map(|a| {
                let text = a.text.read(cx).value().trim().to_owned();
                let emoji = a.emoji.as_ref().map(|e| Emoji { name: Some(e.to_string()), ..Default::default() });
                (!text.is_empty()).then_some(PollMedia { text: Some(text), emoji })
            })
            .collect();
        let fits = |text: &str, max| text.chars().count() <= max;
        let sound = !question.is_empty()
            && fits(&question, MAX_QUESTION)
            && !answers.is_empty()
            && answers.iter().all(|a| a.text.as_deref().is_some_and(|t| fits(t, MAX_ANSWER)));
        sound.then_some(NewPoll { question, answers, duration: self.hours, allow_multiselect: self.several })
    }

    fn row(&self, index: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let answer = &self.answers[index];
        let side = m.list_row.min(44.0);
        let this = cx.weak_entity();
        let emoji = div()
            .id("emoji")
            .role(Role::Button)
            .aria_label(cx.t(t::ANSWER_EMOJI))
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(side))
            .rounded_full()
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .map(|d| match &answer.emoji {
                Some(emoji) => d.child(emoji_glyph(emoji.clone(), side * 0.6, cx)),
                None => d.child(icon(Glyph::AddReaction, px(m.icon))),
            })
            .on_click(move |e, window, cx| {
                let this = this.clone();
                popups::emoji::pick_standard(e.position(), window, cx, move |emoji, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(answer) = this.answers.get_mut(index) {
                            answer.emoji = Some(emoji.into());
                        }
                        cx.notify();
                    });
                });
            });
        let remove = (self.answers.len() > 1).then(|| {
            IconBtn::new("remove", Glyph::Delete, cx.t(t::REMOVE_ANSWER)).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.answers.remove(index);
                    cx.notify();
                },
            ))
        });
        let too_long = answer.text.read(cx).value().chars().count() > MAX_ANSWER;
        let label = t::answer(cx.lang(), index + 1);
        div()
            .id(("answer", index))
            .flex()
            .items_center()
            .gap(px(m.gap))
            .child(emoji)
            .child(div().flex_1().min_w_0().child(text_field("text", &answer.text, label, cx).error(too_long)))
            .children(remove)
    }
}

impl Render for Poll {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let ready = self.poll(cx).is_some();
        let rows: Vec<_> = (0..self.answers.len()).map(|i| self.row(i, cx)).collect();
        let title =
            |text| div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(text));
        let durations = DURATIONS.map(|(hours, label)| (hours.to_string().into(), cx.t(label)));
        let this = cx.weak_entity();
        let duration = segmented(
            "duration",
            cx.t(t::DURATION),
            durations,
            self.hours.to_string(),
            move |hours, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.hours = hours.parse().unwrap_or(24);
                    cx.notify();
                });
            },
            cx,
        );
        let this = cx.weak_entity();
        let several = switch("several", cx.t(t::SEVERAL), self.several, move |on, _, cx| {
            let on = *on;
            let _ = this.update(cx, |this, cx| {
                this.several = on;
                cx.notify();
            });
        });
        dialog("poll", cx.t(t::POLL), |window, cx| _ = overlay::close(window, cx))
            .width(560.0)
            .content(
                dialog_body()
                    .child(text_field("question", &self.question, cx.t(t::QUESTION), cx).max_length(MAX_QUESTION))
                    .child(title(t::ANSWERS))
                    .children(rows)
                    .when(self.answers.len() < MAX_ANSWERS, |d| {
                        let add = button("add", cx.t(t::ADD_ANSWER), Emphasis::Tonal, cx).on_click(cx.listener(
                            |this, _, window, cx| {
                                let added = answer(window, cx);
                                added.text.update(cx, |text, cx| text.focus(window, cx));
                                this.answers.push(added);
                                cx.notify();
                            },
                        ));
                        d.child(div().flex().child(add))
                    })
                    .child(title(t::DURATION))
                    .child(div().flex().flex_wrap().child(duration))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(m.gap))
                            .child(cx.t(t::SEVERAL))
                            .child(several),
                    ),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(button("post", cx.t(t::POST), Emphasis::Filled, cx).disabled(!ready).on_click(cx.listener(
                |this, _, window, cx| {
                    let Some(poll) = this.poll(cx) else { return };
                    let (channel, field) = (this.channel, this.field.clone());
                    // Not from inside this view, which closing gives up.
                    window.defer(cx, move |window, cx| {
                        overlay::close(window, cx);
                        _ = field.update(cx, |c, cx| c.send_poll(channel, poll, cx));
                    });
                },
            )))
    }
}
