//! Attachments made lighter before they leave: those that are too large, or those that one wants.

use crate::{
    chat::Pending,
    format,
    i18n::{Translate, lighten as t},
    overlay,
    shared::{AppExt, with_window},
    shell::with_composers,
};
use futures::{FutureExt, channel::oneshot, future::select};
use gpui_kit::{prelude::*, *};
use std::{path::PathBuf, time::Duration};
use turbocord_core::{Key, LightLevel, LightPicture, Lighten};
use turbocord_shrink::{Control, Done, Failure, Kind, Level, PictureFormat, Source, Wish, shrink};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, segmented, switch},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    page::SettingRow,
    theme::{ColorRole, Type, TypeExt, color},
};

/// Below, nothing is worth the time.
const WORTH: u64 = 500 << 10;
/// Between two looks at how far it is.
const LOOK: Duration = Duration::from_millis(150);

/// What the last start left: files that were sent.
pub fn init(cx: &App) {
    let folder = folder(cx);
    cx.background_spawn(async move { _ = std::fs::remove_dir_all(folder) }).detach();
}

fn folder(cx: &App) -> PathBuf {
    cx.shared().data_dir.join("lighter")
}

/// A file of a message, that can be made lighter.
#[derive(Clone)]
pub struct Heavy {
    id: u64,
    name: SharedString,
    kind: Kind,
    size: u64,
    lighter: bool,
}

impl Heavy {
    pub fn new(file: &Pending) -> Option<Self> {
        Some(Self {
            id: file.id,
            name: file.name().to_owned().into(),
            kind: file.kind()?,
            size: file.whole_size(),
            lighter: file.is_lighter(),
        })
    }
}

/// What the settings say of files just attached. With `light`, it was asked for.
pub fn consider(channel: Key, new: &[Pending], light: bool, cx: &mut App) {
    let (chat, limit) = cx.core().read(|s| (s.settings.chat.clone(), s.upload_limit(channel)));
    let heavy = |file: &Heavy| limit.is_some_and(|limit| file.size > limit) || chat.lighten_all && file.size >= WORTH;
    let files: Vec<_> = new.iter().filter_map(Heavy::new).filter(|file| light || heavy(file)).collect();
    if files.is_empty() {
        return;
    }
    match chat.lighten {
        Lighten::Automatic if !light => {
            let wish = Wish { level: level(chat.light_level), format: picture(chat.light_picture), side: None, limit };
            let ids = files.iter().map(|file| file.id).collect();
            // The field is being changed right now.
            cx.defer(move |cx| begin(ids, wish, cx));
        }
        Lighten::Never if !light => {}
        _ => with_window(cx, move |window, cx| open(channel, files, window, cx)),
    }
}

fn level(level: LightLevel) -> Level {
    match level {
        LightLevel::Light => Level::Light,
        LightLevel::Balanced => Level::Balanced,
        LightLevel::High => Level::High,
    }
}

fn picture(format: LightPicture) -> PictureFormat {
    match format {
        LightPicture::WebP => PictureFormat::WebP,
        LightPicture::Jpeg => PictureFormat::Jpeg,
        LightPicture::Png => PictureFormat::Png,
    }
}

/// Changes a file, wherever it is now: in a field, or put aside with its conversation. `None` once it left.
fn with_file<R>(id: u64, cx: &mut App, f: impl FnOnce(&mut Pending) -> R) -> Option<R> {
    let (mut f, mut result, mut desk) = (Some(f), None, None);
    with_composers(cx, |composer, cx| {
        desk.get_or_insert_with(|| composer.desk().clone());
        if let Some(file) = composer.files().iter_mut().find(|file| file.id == id)
            && let Some(f) = f.take()
        {
            result = Some(f(file));
            cx.notify();
        }
    });
    result.or_else(|| desk?.with_file(id, f?))
}

/// Makes these files lighter, one after the other. Each one stops when it is removed from its message.
fn begin(ids: Vec<u64>, wish: Wish, cx: &mut App) {
    let work = |id: u64| Some((id, with_file(id, cx, |file| file.begin())??));
    let works: Vec<_> = ids.into_iter().filter_map(work).collect();
    let folder = folder(cx);
    cx.spawn(async move |cx| {
        for (id, (source, kind, control)) in works {
            let mut done = run(source, kind, wish.clone(), folder.clone(), control.clone()).fuse();
            let result = loop {
                let timer = cx.background_executor().timer(LOOK).fuse();
                futures::pin_mut!(timer);
                match select(&mut done, timer).await {
                    futures::future::Either::Left((result, _)) => break result,
                    // What it draws changed.
                    futures::future::Either::Right(_) => cx.update(|cx| _ = with_file(id, cx, |_| ())),
                }
            };
            cx.update(|cx| finish(id, &control, result.unwrap_or(Err(Failure::Stopped)), cx));
        }
    })
    .detach();
}

/// On a thread of its own, as it may take minutes.
fn run(
    source: Source,
    kind: Kind,
    wish: Wish,
    folder: PathBuf,
    control: Control,
) -> oneshot::Receiver<Result<Done, Failure>> {
    let (tell, done) = oneshot::channel();
    let work = move || _ = tell.send(shrink(&source, kind, &wish, &folder, &control));
    if let Err(e) = std::thread::Builder::new().name("lighten".into()).spawn(work) {
        tracing::warn!("no file can be made lighter: {e}");
    }
    done
}

fn finish(id: u64, control: &Control, result: Result<Done, Failure>, cx: &mut App) {
    let lang = cx.lang();
    let told = with_file(id, cx, |file| {
        // Something else was asked for meanwhile.
        if !file.waits_for(control) {
            return None;
        }
        file.give_up();
        let name = file.name().to_owned();
        Some(match result {
            Ok(done) => {
                let now = format::bytes(lang, done.size);
                file.become_lighter(done);
                t::done(lang, name, format::bytes(lang, file.whole_size()), now)
            }
            Err(Failure::Stopped) => return None,
            Err(Failure::NotLighter) => t::NOT_LIGHTER.get(lang).into(),
            Err(Failure::TooLarge) => t::cannot_fit(lang, name),
            Err(Failure::NoTool) => t::NO_VIDEO.get(lang).into(),
            Err(Failure::Unreadable) => t::unreadable(lang, name),
            Err(e) => {
                tracing::warn!("a file was not made lighter: {e}");
                t::failed(lang, name)
            }
        })
    });
    if let Some(told) = told.flatten() {
        overlay::toast(told, cx);
    }
}

// ---- Asking ----

/// Proposes to make these files of the message to `channel` lighter.
pub fn open(channel: Key, files: Vec<Heavy>, window: &mut Window, cx: &mut App) {
    let (chat, limit) = cx.core().read(|s| (s.settings.chat.clone(), s.upload_limit(channel)));
    let view = cx.new(|cx| {
        if files.iter().any(|file| file.kind == Kind::Video) {
            // It may have to ask another program.
            let known = cx.background_spawn(async { turbocord_shrink::has_videos() });
            cx.spawn(async move |this: WeakEntity<Dialog>, cx| {
                let videos = known.await;
                let _ = this.update(cx, |this, cx| {
                    this.videos = videos;
                    cx.notify();
                });
            })
            .detach();
        }
        Dialog {
            files,
            limit,
            level: chat.light_level,
            format: chat.light_picture,
            side: None,
            fit: true,
            always: false,
            videos: true,
        }
    });
    overlay::dialog(view, window, cx);
}

struct Dialog {
    files: Vec<Heavy>,
    limit: Option<u64>,
    level: LightLevel,
    format: LightPicture,
    side: Option<u32>,
    fit: bool,
    always: bool,
    /// Whether this computer can encode them.
    videos: bool,
}

const SIDES: [u32; 4] = [1440, 1080, 720, 480];

impl Dialog {
    fn has(&self, kind: Kind) -> bool {
        self.files.iter().any(|file| file.kind == kind)
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wish = Wish {
            level: level(self.level),
            format: picture(self.format),
            side: self.side,
            limit: self.limit.filter(|_| self.fit),
        };
        let (quality, format, always) = (self.level, self.format, self.always);
        // The next ones begin with the same choices.
        cx.core().update_settings(|s| {
            (s.chat.light_level, s.chat.light_picture) = (quality, format);
            if always {
                s.chat.lighten = Lighten::Automatic;
            }
        });
        let ids = self.files.iter().map(|file| file.id).collect();
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            begin(ids, wish, cx);
        });
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<_> = self.files.iter().map(|file| file.id).collect();
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            for id in ids {
                with_file(id, cx, |file| {
                    file.give_up();
                    file.restore();
                });
            }
        });
    }

    /// Buttons of which one is chosen, by their place.
    fn choice<const N: usize>(
        &self,
        id: &'static str,
        title: SharedString,
        options: [SharedString; N],
        chosen: usize,
        choose: fn(&mut Self, usize),
        cx: &Context<Self>,
    ) -> SettingRow {
        let this = cx.weak_entity();
        let options = options.into_iter().enumerate().map(|(i, name)| (i.to_string().into(), name));
        let control = segmented(
            id,
            title.clone(),
            options,
            chosen.to_string(),
            move |chosen, _, cx| {
                let Ok(chosen) = chosen.parse() else { return };
                let _ = this.update(cx, |this, cx| {
                    choose(this, chosen);
                    cx.notify();
                });
            },
            cx,
        );
        SettingRow::new(title).control(control).below()
    }

    fn switch(
        &self,
        id: &'static str,
        title: SharedString,
        on: bool,
        set: fn(&mut Self, bool),
        cx: &Context<Self>,
    ) -> SettingRow {
        let this = cx.weak_entity();
        let control = switch(id, title.clone(), on, move |on, _, cx| {
            let on = *on;
            let _ = this.update(cx, |this, cx| {
                set(this, on);
                cx.notify();
            });
        });
        SettingRow::new(title).control(control)
    }
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const LEVELS: [LightLevel; 3] = [LightLevel::Light, LightLevel::Balanced, LightLevel::High];
        const FORMATS: [LightPicture; 3] = [LightPicture::WebP, LightPicture::Jpeg, LightPicture::Png];
        let (lang, m) = (cx.lang(), *cx.ui().metrics());
        let quiet = color(ColorRole::ON_SURFACE_VARIANT);
        let limit = self.limit.map(|limit| format::bytes(lang, limit));
        let too_large = |file: &&Heavy| self.limit.is_some_and(|limit| file.size > limit);
        let about: SharedString = match (self.files.iter().filter(too_large).count(), &limit) {
            (0, _) | (_, None) => cx.t(t::FREE),
            (1, Some(limit)) => t::over_one(lang, limit).into(),
            (n, Some(limit)) => t::over(lang, n, limit).into(),
        };
        let rows = self.files.iter().map(|file| {
            let glyph = match file.kind {
                Kind::Picture => Glyph::Image,
                Kind::Sound => Glyph::Soundboard,
                Kind::Video => Glyph::Camcorder,
            };
            let ink = if too_large(&file) { ColorRole::ERROR } else { ColorRole::ON_SURFACE_VARIANT };
            let size = div().flex_none().text_color(color(ink)).child(format::bytes(lang, file.size));
            let name = div().flex_1().min_w_0().truncate().child(file.name.clone());
            div().flex().items_center().gap(px(m.gap)).child(icon(glyph, px(m.icon_small))).child(name).child(size)
        });
        let rows = div()
            .id("files")
            .flex()
            .flex_col()
            .gap(px(4.0))
            .max_h(px(132.0))
            .overflow_y_scroll()
            .p(px(m.gap * 1.25))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .type_scale(Type::Small)
            .children(rows.collect::<Vec<_>>());
        let level = LEVELS.iter().position(|level| *level == self.level).unwrap_or(1);
        let names = [t::LIGHT, t::BALANCED, t::HIGH].map(|name| cx.t(name));
        let mut options =
            vec![self.choice("level", cx.t(t::QUALITY), names, level, |this, i| this.level = LEVELS[i], cx)];
        if self.has(Kind::Picture) {
            let format = FORMATS.iter().position(|format| *format == self.format).unwrap_or(0);
            let names = ["WebP", "JPEG", "PNG"].map(SharedString::from);
            let row = self.choice("format", cx.t(t::FORMAT), names, format, |this, i| this.format = FORMATS[i], cx);
            options.push(row.detail(cx.t(t::FORMAT_DETAIL)));
        }
        if self.has(Kind::Picture) || self.has(Kind::Video) {
            let side = self.side.and_then(|side| SIDES.iter().position(|known| *known == side)).map_or(0, |i| i + 1);
            let sides = SIDES.map(|side| SharedString::from(format!("{side}p")));
            let [a, b, c, d] = sides;
            let names = [cx.t(t::AS_IT_IS), a, b, c, d];
            let set = |this: &mut Self, i: usize| this.side = i.checked_sub(1).map(|i| SIDES[i]);
            options.push(self.choice("side", cx.t(t::SIZE), names, side, set, cx));
        }
        if let Some(limit) = &limit {
            let row = self.switch("fit", t::fit(lang, limit).into(), self.fit, |this, on| this.fit = on, cx);
            options.push(row.detail(cx.t(t::FIT_DETAIL)));
        }
        if cx.core().read(|s| s.settings.chat.lighten != Lighten::Automatic) {
            options.push(self.switch("always", cx.t(t::ALWAYS), self.always, |this, on| this.always = on, cx));
        }
        let missing = (self.has(Kind::Video) && !self.videos)
            .then(|| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(cx.t(t::NO_VIDEO)));
        // Nothing else would be done.
        let useless = missing.is_some() && self.files.iter().all(|file| file.kind == Kind::Video);
        let restore = self.files.iter().any(|file| file.lighter).then(|| {
            button("restore", cx.t(t::RESTORE), Emphasis::Text, cx)
                .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx)))
        });
        let content =
            dialog_body().child(div().text_color(quiet).child(about)).child(rows).children(missing).children(options);
        let keep =
            button("keep", cx.t(t::KEEP), Emphasis::Text, cx).on_click(|_, window, cx| _ = overlay::close(window, cx));
        let go = button("lighten", cx.t(t::GO), Emphasis::Filled, cx)
            .disabled(useless)
            .on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        let mut view = dialog("lighten", cx.t(t::TITLE), |window, cx| _ = overlay::close(window, cx))
            .width(520.0)
            .content(content);
        if let Some(restore) = restore {
            view = view.action(restore);
        }
        let place = |name: &'static str, button: AnyElement| div().debug_selector(move || name.into()).child(button);
        view.action(place("lighten-keep", keep.into_any_element())).action(place("lighten-go", go.into_any_element()))
    }
}
