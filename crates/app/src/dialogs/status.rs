//! A few words next to our name, with an emoji, for as long as wanted.

use crate::manage::widgets::field_gap;
use crate::{
    format,
    i18n::{Text, Translate, account as t, common},
    overlay, popups,
    shared::{AppExt, act},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use jiff::ZonedDateTime;
use turbocord_core::{InstanceId, client::CustomStatus, clock};
use turbocord_model::Status;
use turbocord_ui::{
    Label, UiExt,
    base::{IconBtn, emoji_glyph},
    controls::{Emphasis, button, chip, text_field},
    icons::Glyph,
    overlay::{dialog, dialog_body},
    theme::{Type, TypeExt},
};

/// How long it stays, in minutes; `None` ends with the day.
const DELAYS: [(Text, Option<u64>); 5] = [
    (t::DONT_CLEAR, Some(0)),
    (t::TODAY, None),
    (t::FOUR_HOURS, Some(240)),
    (t::ONE_HOUR, Some(60)),
    (t::THIRTY_MINUTES, Some(30)),
];

/// When a status set at `now` ends.
fn end(delay: Option<u64>, now: &ZonedDateTime) -> Option<u64> {
    let ms = |t: &ZonedDateTime| u64::try_from(t.timestamp().as_millisecond()).ok();
    match delay {
        Some(0) => None,
        Some(minutes) => Some(ms(now)? + minutes * 60_000),
        None => ms(&now.tomorrow().ok()?.start_of_day().ok()?),
    }
}

pub fn open(instance: InstanceId, window: &mut Window, cx: &mut App) {
    let (status, custom) = cx.core().read(|s| {
        let account = s.instance(instance).map(|i| &i.account);
        let custom = account.and_then(|a| a.custom_status.clone()).unwrap_or_default();
        (account.and_then(|a| a.status).unwrap_or(Status::Online), custom)
    });
    let view = cx.new(|cx| {
        let text = cx.new(|cx| InputState::new(window, cx).default_value(custom.text.clone().unwrap_or_default()));
        let typed =
            cx.subscribe_in(&text, window, |this: &mut Editor, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => cx.notify(),
            });
        // A custom emoji belongs to one server, which would have to draw it here.
        let emoji = custom.emoji_name.filter(|_| custom.emoji_id.is_none());
        Editor { instance, status, text, emoji, delay: 0, _typed: typed }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).text, window);
}

struct Editor {
    instance: InstanceId,
    status: Status,
    text: Entity<InputState>,
    emoji: Option<String>,
    /// Among [`DELAYS`].
    delay: usize,
    _typed: Subscription,
}

impl Editor {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = Some(self.text.read(cx).value().trim().to_owned()).filter(|t| !t.is_empty());
        let emoji_name = self.emoji.clone();
        let custom = (text.is_some() || emoji_name.is_some()).then(|| CustomStatus {
            text,
            emoji_name,
            emoji_id: None,
            expires_at: end(DELAYS[self.delay].1, &format::now()).map(clock::to_iso),
        });
        let (instance, status) = (self.instance, self.status);
        act(cx, |core| async move { core.set_status(instance, status, custom).await });
        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let choose = |this: &mut Self, e: &ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
            let _ = this;
            let view = cx.weak_entity();
            popups::emoji::pick_standard(e.position(), window, cx, move |emoji, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.emoji = Some(emoji);
                    // The button that had the keyboard gives way to the emoji.
                    this.text.update(cx, |text, cx| text.focus(window, cx));
                    cx.notify();
                });
            });
        };
        let emoji = match self.emoji.clone() {
            Some(emoji) => div()
                .id("emoji")
                .role(Role::Button)
                .aria_label(cx.t(t::STATUS_EMOJI))
                .cursor_pointer()
                .child(emoji_glyph(emoji, 28.0, cx))
                .on_click(cx.listener(choose))
                .into_any_element(),
            None => IconBtn::new("emoji", Glyph::Emoji, cx.t(t::STATUS_EMOJI))
                .on_click(cx.listener(choose))
                .into_any_element(),
        };
        let filled = self.emoji.is_some() || !self.text.read(cx).value().is_empty();
        let clear = filled.then(|| {
            IconBtn::new("clear", Glyph::Close, cx.tr(Label::Clear)).on_click(cx.listener(|this, _, window, cx| {
                this.emoji = None;
                this.text.update(cx, |t, cx| t.set_value("", window, cx));
                cx.notify();
            }))
        });
        let delays = DELAYS.iter().enumerate().map(|(i, (label, _))| {
            chip(
                ("delay", i),
                cx.t(*label),
                i == self.delay,
                cx.listener(move |this, _, _, cx| {
                    this.delay = i;
                    cx.notify();
                }),
            )
        });
        let delays: Vec<_> = delays.collect();
        dialog("status", cx.t(t::STATUS_TITLE), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .gap(field_gap(cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(m.gap))
                            .child(emoji)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(text_field("text", &self.text, cx.t(t::STATUS_FIELD), cx).max_length(128)),
                            )
                            .children(clear),
                    )
                    .child(div().type_scale(Type::Label).child(cx.t(t::CLEAR_AFTER)))
                    .child(div().flex().flex_wrap().gap(px(8.0)).children(delays)),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("save", cx.t(common::SAVE), Emphasis::Filled, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::end;
    use jiff::{civil::date, tz::TimeZone};

    #[test]
    fn a_status_ends_when_said() {
        let now = date(2026, 12, 28).at(22, 10, 0, 0).to_zoned_datetime(TimeZone::system()).unwrap();
        let after = |delay| end(delay, &now).map(|t| (t - now.timestamp().as_millisecond() as u64) / 60_000);
        assert_eq!((after(Some(0)), after(Some(30)), after(None)), (None, Some(30), Some(110)));
    }
}
