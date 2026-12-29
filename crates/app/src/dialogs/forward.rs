//! Choosing where to forward a message: the search of the core over every place.

use crate::{
    i18n::{Translate, dialogs as t},
    images, overlay,
    popups::panel,
    shared::{AppExt, act_and_say},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Key, Snowflake};
use turbocord_model::Permissions;
use turbocord_ui::{
    UiExt,
    channels::{ChannelIcon, ChannelRow},
    controls::SearchBox,
    media::Source,
    overlay::{dialog, dialog_body},
};

pub fn open(from: Key, message: Snowflake, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Forward::new(from, message, window, cx));
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).query, window);
}

fn send(from: Key, message: Snowflake, to: Key, window: &mut Window, cx: &mut App) {
    overlay::close(window, cx);
    let said = cx.t(t::FORWARDED);
    act_and_say(cx, said, |core| async move { core.forward(from, message, to).await });
}

struct Forward {
    from: Key,
    message: Snowflake,
    query: Entity<InputState>,
    _changed: Subscription,
}

struct Place {
    key: Key,
    name: String,
    private: bool,
    icon: ChannelIcon,
    avatar: Option<Source>,
}

impl Forward {
    fn new(from: Key, message: Snowflake, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::FORWARD_FIND);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let changed =
            cx.subscribe_in(&query, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                // The first one is the best match.
                InputEvent::PressEnter { .. } => {
                    if let Some(place) = this.places(cx).into_iter().next() {
                        let (from, message) = (this.from, this.message);
                        window.defer(cx, move |window, cx| send(from, message, place.key, window, cx));
                    }
                }
                _ => cx.notify(),
            });
        Self { from, message, query, _changed: changed }
    }

    fn places(&self, cx: &App) -> Vec<Place> {
        const SHOWN: usize = 8;
        let query = self.query.read(cx).value();
        cx.core().read(|s| {
            let found: Vec<Key> = if query.trim().is_empty() {
                s.conversations(None).into_iter().map(|c| c.key).collect()
            } else {
                s.quick_switch(&query, 40).iter().filter_map(|f| f.location(s)?.channel()).collect()
            };
            let writable = |key: &Key| {
                s.permissions(*key).contains(Permissions::SEND_MESSAGES)
                    && s.channel(*key).is_some_and(|c| c.kind.has_messages())
            };
            let place = |key: Key| {
                let instance = s.instance(key.instance)?;
                let channel = instance.channel(key.id)?;
                let private = channel.kind.is_dm();
                Some(Place {
                    key,
                    name: s.channel_name(key),
                    private,
                    icon: crate::shell::channel_icon(channel.kind),
                    avatar: private.then(|| images::conversation(instance, channel, 32.0)).flatten(),
                })
            };
            let mut places: Vec<_> = found.into_iter().filter(writable).filter_map(place).collect();
            // Only the text follows to another server: those come after.
            places.sort_by_key(|p| p.key.instance != self.from.instance);
            places.truncate(SHOWN);
            places
        })
    }
}

impl Render for Forward {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (from, message) = (self.from, self.message);
        let rows = self.places(cx).into_iter().enumerate().map(|(i, place)| {
            let to = place.key;
            let name = panel::place(to, cx);
            let row = if place.private {
                ChannelRow::conversation(("place", i), name, place.avatar, None).called(place.name)
            } else {
                ChannelRow::new(("place", i), name, place.icon)
            };
            row.on_click(move |_, window, cx| send(from, message, to, window, cx))
        });
        let rows: Vec<_> = rows.collect();
        let row = cx.ui().metrics().member_row;
        dialog("forward", cx.t(t::FORWARD_TITLE), |window, cx| _ = overlay::close(window, cx)).width(480.0).content(
            dialog_body()
                .child(SearchBox::new("query", &self.query))
                // The dialog keeps its size while the results change.
                .child(div().flex().flex_col().w_full().h(px(row * 8.0)).children(rows)),
        )
    }
}
