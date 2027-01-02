//! Video of the calls: the camera, what goes with a shared screen, and who encodes and decodes.

use super::{
    chat::toggle,
    voice::{NARROW, shortened, with_problem},
};
use crate::{
    bridge::follow,
    calls::{codec, video as words},
    i18n::{Translate, video as t},
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;
use turbocord_core::{
    CameraTest, Change, Error,
    video::{Codec, Codecs, Offer, Source, SourceId, openh264::BUILD},
};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, switch},
    overlay::MenuEntry,
    page::{SettingRow, setting_group},
    video::{frame, mirrored, picture},
};

/// How large we see ourselves, at most.
const MIRROR: (f32, f32) = (320.0, 180.0);

pub struct Video {
    /// `None` until the system answered.
    cameras: Option<Vec<Offer>>,
    codecs: Option<Codecs>,
    /// What the camera sees, while we try it.
    trying: Option<Task<()>>,
    seen: Option<Arc<RenderImage>>,
    failed: Option<String>,
    _asking: Task<()>,
    _follow: Subscription,
}

impl Video {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| this.forget(cx)).detach();
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
            // Many cameras only serve one at a time: the call first.
            if batch.has(Change::Call) && cx.core().read(|s| s.videos.camera.is_some()) && this.trying.is_some() {
                this.stop(cx);
            }
        });
        Self {
            cameras: None,
            codecs: None,
            trying: None,
            seen: None,
            failed: None,
            _asking: Self::ask(cx),
            _follow: follow,
        }
    }

    /// Asked once: cameras are seldom plugged in while one looks at them.
    fn ask(cx: &mut Context<Self>) -> Task<()> {
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            let cameras = core.video_offers().await.map(|offers| offers.cameras).unwrap_or_default();
            let told = this.update(cx, |this, cx| {
                this.cameras = Some(cameras);
                cx.notify();
            });
            if told.is_err() {
                return;
            }
            let codecs = core.video_codecs().await.ok();
            let _ = this.update(cx, |this, cx| {
                this.codecs = codecs;
                cx.notify();
            });
        })
    }

    fn forget(&mut self, cx: &mut App) {
        if let Some(former) = self.seen.take() {
            cx.drop_image(former, None);
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.trying = None;
        self.forget(cx);
        cx.notify();
    }

    fn start(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.failed = None;
        let scale = window.scale_factor();
        let size = ((MIRROR.0 * scale) as u32, (MIRROR.1 * scale) as u32);
        let camera = cx.core().read(|s| s.settings.video.camera.clone());
        match cx.core().try_camera(camera, size) {
            Ok(test) => self.trying = Some(Self::watch(test, cx)),
            Err(Error::Video(why)) => self.failed = Some(words::end(&why, cx.lang())),
            Err(error) => self.failed = Some(crate::errors::describe(&error, cx.lang()).to_string()),
        }
        cx.notify();
    }

    fn watch(mut test: CameraTest, cx: &mut Context<Self>) -> Task<()> {
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            loop {
                let next = test.next().await;
                // A camera must not stay on for a window that nobody sees.
                let visible = core.read(|s| s.view.visible);
                let kept = this.update(cx, |this, cx| {
                    this.forget(cx);
                    match next {
                        Ok(image) if visible => {
                            let pixels = mirrored(image.width, image.pixels);
                            this.seen = picture(image.width, image.height, pixels);
                        }
                        Ok(_) => this.trying = None,
                        Err(error) => {
                            this.trying = None;
                            this.failed = Some(words::failure(&error, cx.lang()));
                        }
                    }
                    cx.notify();
                    this.trying.is_some()
                });
                if !kept.unwrap_or(false) {
                    return;
                }
            }
        })
    }

    fn camera(&self, narrow: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let (chosen, busy) = cx.core().read(|s| (s.settings.video.camera.clone(), s.videos.camera.is_some()));
        let cameras = self.cameras.clone().unwrap_or_default();
        let id = |offer: &Offer| match &offer.source {
            Source::Camera(id) => id.clone(),
            _ => None,
        };
        let name = |wanted: &SourceId| cameras.iter().find(|o| id(o).as_ref() == Some(wanted)).map(|o| o.name.clone());
        let label: SharedString = match (&chosen, &self.cameras) {
            (None, _) => cx.t(t::DEFAULT_CAMERA),
            (Some(_), None) => "…".into(),
            (Some(wanted), Some(_)) => name(wanted).map_or_else(|| cx.t(t::CAMERA_AWAY), SharedString::from),
        };
        let problem = match &self.cameras {
            Some(found) if found.is_empty() => Some(t::NO_CAMERA.get(lang).to_owned()),
            _ => None,
        };
        let nothing = problem.is_some();
        let choose = button("camera", shortened(&label), Emphasis::Tonal, cx)
            .accessibility_label(format!("{}: {label}", cx.t(t::CAMERA)))
            .disabled(cameras.is_empty())
            .on_click(move |e, window, cx| {
                let (cameras, chosen) = (cameras.clone(), chosen.clone());
                overlay::menu(e.position(), window, cx, move |_, cx| {
                    let set = |to: Option<SourceId>| {
                        move |_: &mut Window, cx: &mut App| {
                            let to = to.clone();
                            cx.core().update_settings(|s| s.video.camera = to);
                            if cx.core().read(|s| s.videos.camera.is_some()) {
                                words::turn_on(cx);
                            }
                        }
                    };
                    let default = cameras.iter().find(|camera| camera.is_default);
                    let default = default.map_or_else(
                        || cx.t(t::DEFAULT_CAMERA),
                        |camera| t::default_is(cx.lang(), &camera.name).into(),
                    );
                    let mut entries = vec![MenuEntry::new(default, set(None)).checked(chosen.is_none())];
                    for (i, camera) in cameras.iter().enumerate() {
                        let id = id(camera);
                        let entry = MenuEntry::new(camera.name.clone(), set(id.clone())).checked(chosen == id);
                        entries.push(if i == 0 { entry.separated() } else { entry });
                    }
                    entries
                });
            });
        let row = SettingRow::new(cx.t(t::CAMERA)).control(choose);
        let mut rows = vec![with_problem(if narrow { row.below() } else { row }, problem, cx)];
        if nothing {
            return rows;
        }
        let blurred = cx.core().read(|s| s.settings.video.camera_blur);
        let blur = switch(
            "blur",
            cx.t(t::BLUR),
            blurred,
            cx.listener(move |this, on: &bool, window, cx| {
                let on = *on;
                cx.core().update_settings(|s| s.video.camera_blur = on);
                // Both begin again, for nothing to be shown in between.
                if cx.core().read(|s| s.videos.camera.is_some()) {
                    words::turn_on(cx);
                }
                if this.trying.is_some() {
                    this.stop(cx);
                    this.start(window, cx);
                }
            }),
        );
        rows.push(SettingRow::new(cx.t(t::BLUR)).detail(cx.t(t::BLUR_D)).control(blur).into_any_element());
        let on = self.trying.is_some();
        let (label, emphasis) = if on { (t::STOP_CAMERA, Emphasis::Filled) } else { (t::TRY_CAMERA, Emphasis::Tonal) };
        let start = button("try", cx.t(label), emphasis, cx).disabled(busy).on_click(cx.listener(
            move |this, _, window, cx| {
                if on { this.stop(cx) } else { this.start(window, cx) }
            },
        ));
        let detail = cx.t(if busy { t::CAMERA_IN_USE } else { t::TRY_CAMERA_D });
        let row = SettingRow::new(cx.t(t::TRY_CAMERA)).detail(detail).control(start);
        rows.push(with_problem(if narrow { row.below() } else { row }, self.failed.clone(), cx));
        if on {
            let radius = cx.ui().radius(12.0);
            let mirror = div().w(px(MIRROR.0)).max_w_full().h(px(MIRROR.1)).rounded(radius).overflow_hidden();
            let mirror = mirror.child(frame(self.seen.clone(), true));
            rows.push(div().w_full().py(px(cx.ui().metrics().gap)).child(mirror).into_any_element());
        }
        rows
    }

    fn codec(&self, narrow: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let installed = cx.core().codec().is_installed();
        // The codecs of the system stay; the one of Cisco came or went since they were asked.
        let system = self.codecs.as_ref().map(|codecs| match (&codecs.decode, &codecs.encode) {
            (Codec::System(name), Codec::System(_)) => Some(name),
            _ => None,
        });
        let missing = !installed && system == Some(None) && BUILD.is_some();
        let detail: SharedString = match system {
            _ if installed => cx.t(t::CODEC_READY),
            None => cx.t(t::CODEC_CHECKING),
            Some(Some(name)) => t::codec_system(lang, name).into(),
            Some(None) => cx.t(if missing { t::CODEC_NONE } else { t::CODEC_IMPOSSIBLE }),
        };
        let row = SettingRow::new(cx.t(t::CODEC)).detail(detail);
        let row = if installed {
            row.control(
                button("remove-codec", cx.t(t::CODEC_REMOVE), Emphasis::Tonal, cx)
                    .on_click(|_, _, cx| codec::remove(cx)),
            )
        } else if missing {
            row.control(
                button("get-codec", cx.t(t::DOWNLOAD), Emphasis::Tonal, cx)
                    .on_click(|_, _, cx| codec::offer(|_| (), cx)),
            )
        } else {
            row
        };
        let mut rows = vec![if narrow { row.below() } else { row }.into_any_element()];
        if installed || missing {
            rows.push(codec::notice(cx).into_any_element());
        }
        rows
    }
}

impl Render for Video {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = window.bounds().size.width < px(NARROW);
        let video = cx.core().read(|s| s.settings.video.clone());
        let camera = self.camera(narrow, cx);
        let sharing = [
            toggle("cursor", t::CURSOR, Some(t::CURSOR_D), video.screen_cursor, |s, on| s.video.screen_cursor = on, cx),
            toggle(
                "sound",
                t::SOUND,
                Some(t::SOUND_COMPUTER),
                video.screen_sound,
                |s, on| s.video.screen_sound = on,
                cx,
            ),
        ];
        let codec = self.codec(narrow, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(setting_group(Some(cx.t(t::CAMERA)), camera, cx))
            .child(setting_group(Some(cx.t(t::SCREEN_SHARING)), sharing, cx))
            .child(setting_group(Some(cx.t(t::CODEC)), codec, cx))
    }
}
