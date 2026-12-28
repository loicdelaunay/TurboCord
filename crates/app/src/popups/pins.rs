use super::panel;
use crate::{
    chat::{Preview, preview},
    errors,
    i18n::{Translate, popups as t},
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Key;
use turbocord_ui::{
    icons::Glyph,
    page::{EmptyState, message_skeletons, search_result},
};

/// The pinned messages of the channel on screen.
pub fn open(at: Option<Point<Pixels>>, window: &mut Window, cx: &mut App) {
    let Some(channel) = cx.core().read(|s| s.tabs().active().location.channel()) else { return };
    let view = cx.new(|cx| {
        cx.spawn(async move |this: WeakEntity<Pins>, cx| {
            let core = cx.update(|cx| cx.core().clone());
            let found = core.pins(channel).await;
            let _ = this.update(cx, |this, cx| {
                this.found = Some(match found {
                    Ok(messages) => Ok(messages.into_iter().filter_map(|m| preview(channel, m, cx)).collect()),
                    Err(e) => Err(errors::describe(&e, cx.lang())),
                });
                cx.notify();
            });
        })
        .detach();
        Pins { channel, found: None }
    });
    panel::open(view, at, window, cx);
}

struct Pins {
    channel: Key,
    found: Option<Result<Vec<Preview>, SharedString>>,
}

impl Render for Pins {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let channel = self.channel;
        let content = match &self.found {
            None => message_skeletons(3, cx).into_any_element(),
            Some(Err(e)) => EmptyState::new(Glyph::Error, e.clone()).into_any_element(),
            Some(Ok(pins)) if pins.is_empty() => {
                EmptyState::new(Glyph::Pin, cx.t(t::NO_PINS)).detail(cx.t(t::NO_PINS_DETAIL)).into_any_element()
            }
            Some(Ok(pins)) => {
                let name = panel::place(channel, cx);
                let rows = pins.iter().map(|pin| {
                    let id = pin.message.id;
                    search_result(
                        ("pin", id.0),
                        name.clone(),
                        pin.render(cx),
                        move |_, window, cx| {
                            overlay::close(window, cx);
                            crate::shell::jump(channel, id, window, cx);
                        },
                        cx,
                    )
                });
                panel::list("pins").children(rows.collect::<Vec<_>>()).into_any_element()
            }
        };
        panel::frame(cx.t(t::PINS), Glyph::Pin, Vec::new(), content, window, cx)
    }
}
