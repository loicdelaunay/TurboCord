//! A video in the whole window, or on the whole screen.

use super::{Strip, mini, show::Screen, stream, video as words};
use crate::{
    bridge::follow,
    i18n::{Translate, video as t},
    overlay,
    shared::{AppExt, with_window},
};
use gpui_kit::{prelude::*, *};
use std::time::Duration;
use turbocord_core::{
    Change, State,
    state::{VideoEnd, VideoId},
};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    channels::{live_tag, over_picture},
    icons::Glyph,
    theme::{Type, TypeExt},
};

/// What is over the video leaves once the pointer has not moved for that long.
const QUIET: Duration = Duration::from_secs(3);

struct Cinema {
    video: VideoId,
    screen: Entity<Screen>,
    /// What we show meanwhile.
    strip: Entity<Strip>,
    /// The window takes the whole screen because of us.
    full: bool,
    /// Whether the buttons are shown, and what will hide them.
    awake: bool,
    resting: Option<Task<()>>,
    pointer: Point<Pixels>,
    focus: FocusHandle,
    _follow: Subscription,
}

pub fn open(video: VideoId, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        // However it is closed.
        cx.on_release(|this: &mut Cinema, cx| {
            if this.full {
                with_window(cx, |window, _| {
                    if window.is_fullscreen() {
                        window.toggle_fullscreen();
                    }
                });
            }
        })
        .detach();
        let follow = follow(cx, |this: &mut Cinema, batch, cx| {
            if batch.has(Change::Call) {
                this.changed(cx);
            }
        });
        let mut this = Cinema {
            video,
            screen: cx.new(|cx| Screen::new(video, false, cx)),
            strip: cx.new(Strip::new),
            full: false,
            awake: true,
            resting: None,
            pointer: window.mouse_position(),
            focus: cx.focus_handle(),
            _follow: follow,
        };
        this.wake(cx);
        this
    });
    overlay::cover(view.clone(), window, cx);
    // That of the button just pressed may still be about to come, over the video.
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(800)).await;
        cx.update(|cx| with_window(cx, |window, _| overlay::hide_tooltip(window)));
    })
    .detach();
    view.read(cx).focus.clone().focus(window, cx);
}

/// Whether the video is still there to be shown.
pub fn goes_on(state: &State, video: VideoId) -> bool {
    let me = state.instance(video.person.instance).is_some_and(|i| i.me.id == video.person.id);
    let videos = &state.videos;
    match (me, video.screen) {
        (true, true) => videos.screen.is_some(),
        (true, false) => videos.camera.is_some(),
        (false, true) => videos.watched.contains_key(&video.person),
        (false, false) => videos.cameras.contains_key(&video.person),
    }
}

impl Cinema {
    fn changed(&mut self, cx: &mut Context<Self>) {
        if !cx.core().read(|s| goes_on(s, self.video)) {
            let focus = self.focus.clone();
            // Only when it is on top: a menu or a question over it stays.
            with_window(cx, move |window, cx| {
                if focus.contains_focused(window, cx) {
                    overlay::close(window, cx);
                }
            });
        }
        cx.notify();
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.awake {
            self.awake = true;
            cx.notify();
        }
        self.resting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUIET).await;
            let _ = this.update(cx, |this, cx| {
                (this.awake, this.resting) = (false, None);
                cx.notify();
            });
        }));
    }

    fn toggle_full(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.toggle_fullscreen();
        self.full = !self.full;
        cx.notify();
    }
}

impl Render for Cinema {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let video = self.video;
        let (failed, viewers, ours) = cx.core().read(|s| {
            let watched = s.videos.watched.get(&video.person).filter(|_| video.screen);
            let me = s.instance(video.person.instance).is_some_and(|i| i.me.id == video.person.id);
            (s.videos.failed.get(&video).cloned(), watched.map(|w| w.viewers.len()), me)
        });
        let name = words::name(video.person, cx);
        let title = if video.screen { t::screen_of(lang, name) } else { t::camera_of(lang, name) };
        let full = window.is_fullscreen();
        let (glyph, label) =
            if full { (Glyph::FullscreenExit, t::LEAVE_FULL_SCREEN) } else { (Glyph::Fullscreen, t::FULL_SCREEN) };
        let awake = self.awake || self.focus.contains_focused(window, cx) && !self.focus.is_focused(window);
        let bar = awake.then(|| {
            over_picture()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .px(px(m.padding))
                .py(px(m.gap * 0.75))
                .type_scale(Type::Body)
                .children(video.screen.then(|| live_tag(cx.t(t::LIVE))))
                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                .children(
                    viewers
                        .filter(|n| *n > 0)
                        .map(|n| div().flex_none().type_scale(Type::Small).child(stream::viewers(n, lang))),
                )
                .children((video.screen && !ours).then(|| stream::volume_slider(video.person, 110.0, cx)))
                .child(IconBtn::new("small", Glyph::OpenNew, cx.t(t::SMALL)).on_click(move |_, window, cx| {
                    mini::open(Some(video), cx);
                    overlay::close(window, cx);
                }))
                .child(
                    IconBtn::new("full", glyph, cx.t(label))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_full(window, cx))),
                )
                .child(
                    IconBtn::new("close", Glyph::Close, cx.t(t::CLOSE_LARGE))
                        .on_click(|_, window, cx| _ = overlay::close(window, cx)),
                )
        });
        let failed = failed.map(|error| {
            let why = words::end(&VideoEnd::from(error), lang);
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .p(px(m.padding * 2.0))
                .text_color(white())
                .child(div().max_w(px(420.0)).text_center().child(why))
        });
        div()
            .id("cinema")
            .debug_selector(|| "cinema".into())
            .role(Role::Dialog)
            .aria_label(title)
            .track_focus(&self.focus)
            .occlude()
            .relative()
            .size_full()
            .bg(black())
            .child(self.screen.clone())
            .children(failed)
            .children(bar)
            .child(div().absolute().bottom_0().left_0().right_0().child(self.strip.clone()))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                // Pictures that change below make the system say again where the pointer is.
                if this.pointer != e.position {
                    this.pointer = e.position;
                    this.wake(cx);
                }
            }))
            .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                if e.click_count() == 2 {
                    this.toggle_full(window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let plain = !e.keystroke.modifiers.modified();
                match e.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        overlay::close(window, cx);
                    }
                    "f" if plain => {
                        cx.stop_propagation();
                        this.toggle_full(window, cx);
                    }
                    _ => this.wake(cx),
                }
            }))
    }
}
