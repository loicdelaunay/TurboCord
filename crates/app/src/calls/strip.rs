//! That we show something, where the panel of the call is not seen: over a page, in a window too narrow
//! for the list of channels, under a video that fills the window.

use super::video;
use crate::{
    bridge::follow,
    i18n::{Lang, Translate, video as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, State};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, Tone},
    icons::{Glyph, icon},
    theme::{Type, TypeExt, color, danger},
};

pub struct Strip {
    shown: (Option<SharedString>, bool),
    _follow: Subscription,
}

/// What we share, and whether our camera is on.
fn shown(state: &State, lang: Lang) -> (Option<SharedString>, bool) {
    (video::sharing(state, lang), state.videos.camera.is_some())
}

impl Strip {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.has(Change::Call) && this.shown != cx.core().read(|s| shown(s, cx.lang())) {
                // Kept as it is drawn.
                cx.notify();
            }
        });
        Self { shown: Default::default(), _follow: follow }
    }
}

impl Strip {
    /// Whether it says anything.
    pub fn is_shown(&self) -> bool {
        self.shown.0.is_some() || self.shown.1
    }
}

impl Render for Strip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Again: the language may be another one.
        self.shown = cx.core().read(|s| shown(s, cx.lang()));
        let m = *cx.ui().metrics();
        let (container, content) = danger();
        let row = |id: &'static str, sign, text: SharedString, stop: IconBtn| {
            div()
                .flex()
                .items_center()
                .w_full()
                .gap(px(m.gap))
                .child(icon(sign, px(m.icon_small)))
                .child(div().flex_1().min_w_0().truncate().type_scale(Type::Small).child(text))
                .child(
                    div()
                        .debug_selector(move || id.into())
                        .child(stop.size(m.touch_target.min(32.0)).icon_size(m.icon_small).tone(Tone::Stop)),
                )
        };
        let (sharing, camera) = self.shown.clone();
        let sharing = sharing.map(|what| {
            let stop = IconBtn::new("strip-stop", Glyph::StopSharing, cx.t(t::STOP_SHARING));
            let stop = stop.on_click(|_, _, cx| cx.core().stop_sharing());
            div().debug_selector(|| "sharing-strip".into()).child(row("strip-stop", Glyph::ScreenShare, what, stop))
        });
        let camera = camera.then(|| {
            let stop = IconBtn::new("strip-camera", Glyph::CamcorderOff, cx.t(t::CAMERA_OFF));
            let stop = stop.on_click(|_, _, cx| _ = cx.core().turn_camera(None));
            div().debug_selector(|| "camera-strip".into()).child(row(
                "strip-camera",
                Glyph::Camcorder,
                cx.t(t::FILMED),
                stop,
            ))
        });
        if sharing.is_none() && camera.is_none() {
            return div().into_any_element();
        }
        div()
            .id("showing")
            .role(Role::Status)
            .flex_none()
            .w_full()
            .px(px(m.padding))
            .py(px(2.0))
            .bg(color(container))
            .text_color(color(content))
            .children(sharing)
            .children(camera)
            .into_any_element()
    }
}
