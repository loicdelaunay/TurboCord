//! The call in a small window of its own, above the other programs: a screen or a camera, or the
//! people when there is no picture. It lives as long as the call, even without the large window.

use super::{cinema, person, show::Screen, stream, toggle_microphone, toggle_sound, video as words};
use crate::{
    bridge::follow,
    i18n::{Lang, Translate, calls as t, video as v},
    images,
    interface::{self, SavedWindow},
    shared::AppExt,
    shell,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Change, Key, Location, State,
    state::{CallStatus, VideoId},
};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::{IconBtn, Tone},
    channels::{live_tag, over_picture},
    icons::{Glyph, icon},
    media::Source,
    theme::{ColorRole, Type, TypeExt, Ui, color},
};

const USUAL: Size<Pixels> = size(px(400.0), px(225.0));
const SMALLEST: Size<Pixels> = size(px(220.0), px(124.0));
/// From the corner of the screen where it first opens.
const MARGIN: Pixels = px(24.0);
/// Of people, when there is no picture. The others are counted.
const FACES: usize = 6;

/// The only one.
struct Opened {
    window: AnyWindowHandle,
    view: WeakEntity<Mini>,
}

impl Global for Opened {}

#[derive(Clone, PartialEq)]
struct Face {
    name: SharedString,
    avatar: Option<Source>,
    speaking: bool,
    muted: bool,
}

/// Everything that is drawn besides the pictures.
#[derive(Clone, PartialEq)]
struct Shown {
    channel: Key,
    place: SharedString,
    status: CallStatus,
    video: Option<VideoId>,
    faces: Vec<Face>,
    more: usize,
    muted: bool,
    deafened: bool,
}

pub struct Mini {
    /// What was asked for. Something else is shown once it is over.
    chosen: Option<VideoId>,
    shown: Option<Shown>,
    screen: Option<(VideoId, Entity<Screen>)>,
    _follow: Subscription,
    _theme: Subscription,
}

pub fn is_open(cx: &App) -> bool {
    cx.try_global::<Opened>().is_some()
}

/// Shows the call above everything, and first this video if there is one.
pub fn open(chosen: Option<VideoId>, cx: &mut App) {
    if !cx.core().read(|s| s.call.is_some()) {
        return;
    }
    if let Some(Opened { window, view }) = cx.try_global::<Opened>() {
        let (window, view) = (*window, view.clone());
        // Later: one of the windows is being updated right now.
        return cx.defer(move |cx| {
            let _ = view.update(cx, |this, cx| {
                this.chosen = chosen.or(this.chosen);
                this.refresh(cx);
            });
            let _ = window.update(cx, |_, window, _| window.activate_window());
        });
    }
    let screens: Vec<_> = cx.displays().iter().map(|d| d.visible_bounds()).collect();
    let saved = interface::read(cx.core()).mini.and_then(|place| place.restore_small(&screens, SMALLEST));
    let bounds = saved.unwrap_or_else(|| {
        let area = cx.primary_display().map(|d| d.visible_bounds());
        let corner =
            area.map_or(Point::default(), |a| a.bottom_right() - point(USUAL.width + MARGIN, USUAL.height + MARGIN));
        Bounds::new(corner, USUAL)
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("TurboCord".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        // Nobody stops typing because of it.
        focus: false,
        // macOS has a kind that floats above all programs; the others are told once it is there.
        kind: if cfg!(target_os = "macos") { WindowKind::Floating } else { WindowKind::Normal },
        is_minimizable: false,
        app_owns_titlebar_drag: true,
        app_id: Some(shell::window::APP_ID.into()),
        window_min_size: Some(SMALLEST),
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        window.on_window_should_close(cx, |window, cx| {
            remember(window, cx);
            true
        });
        let view = cx.new(|cx| Mini::new(chosen, cx));
        cx.set_global(Opened { window: window.window_handle(), view: view.downgrade() });
        above::keep(window, cx);
        view
    });
    cx.spawn(async move |_| {
        if let Err(e) = opened.await {
            tracing::warn!("no small window: {e:#}");
        }
    })
    .detach();
}

fn remember(window: &Window, cx: &App) {
    let place = SavedWindow::from(window.window_bounds());
    interface::update(cx, |i| i.mini = Some(place));
}

fn close(window: &mut Window, cx: &App) {
    remember(window, cx);
    window.remove_window();
}

/// The large window, on the channel of the call.
fn come_back(channel: Key, cx: &mut App) {
    shell::window::show(cx, move |cx| cx.core().reveal(Location::Channel(channel)));
}

/// What to show: what was chosen, else a screen, else the camera of whoever speaks. It stays the same
/// as long as nothing better comes, for the picture not to jump with each word.
fn pick(state: &State, chosen: Option<VideoId>, now: Option<VideoId>) -> Option<VideoId> {
    let there = |video: &VideoId| cinema::goes_on(state, *video) && !state.videos.failed.contains_key(video);
    if let Some(chosen) = chosen.filter(there) {
        return Some(chosen);
    }
    let videos = &state.videos;
    let mut screens: Vec<_> =
        videos.watched.keys().map(|&person| VideoId { person, screen: true }).filter(there).collect();
    screens.sort_by_key(|video| video.person);
    if let Some(screen) = now.filter(|now| screens.contains(now)).or(screens.first().copied()) {
        return Some(screen);
    }
    let call = state.call.as_ref()?;
    let speaks = |video: &VideoId| call.people.get(&video.person.id).is_some_and(|p| p.speaking);
    let mut cameras: Vec<_> =
        videos.cameras.keys().map(|&person| VideoId { person, screen: false }).filter(there).collect();
    cameras.sort_by_key(|video| video.person);
    let now = now.filter(|now| cameras.contains(now));
    now.filter(speaks).or(cameras.iter().copied().find(speaks)).or(now).or(cameras.first().copied())
}

fn shown(state: &State, chosen: Option<VideoId>, now: Option<VideoId>, lang: Lang) -> Option<Shown> {
    let call = state.call.as_ref()?;
    let channel = call.channel;
    let instance = state.instance(channel.instance)?;
    let place = person::place(state, channel);
    let video = pick(state, chosen, now);
    let people = if video.is_some() { Vec::new() } else { person::everybody(state, channel) };
    let more = people.len().saturating_sub(FACES);
    let faces = people.iter().take(FACES).map(|&user| {
        let known = state.user(place.with(user));
        let me = instance.me.id == user;
        let there = state.voice_state(channel, user);
        Face {
            name: known.map_or_else(|| t::SOMEONE.get(lang).into(), |u| state.display_name(place, u).to_owned().into()),
            avatar: known.and_then(|u| images::member_avatar(instance, state.guild_of(channel).map(|g| g.id), u, 64.0)),
            speaking: if me { call.speaking } else { call.people.get(&user).is_some_and(|p| p.speaking) },
            muted: if me {
                state.saved.muted || state.saved.deafened
            } else {
                there.is_some_and(|v| v.mute || v.self_mute || v.self_deaf || v.suppress)
            },
        }
    });
    Some(Shown {
        channel,
        place: state.channel_name(channel).into(),
        status: call.status,
        video,
        faces: faces.collect(),
        more,
        muted: state.saved.muted || state.saved.deafened,
        deafened: state.saved.deafened,
    })
}

impl Mini {
    fn new(chosen: Option<VideoId>, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            let mine = |c: &Change| matches!(c, Change::Call | Change::Voice | Change::Settings);
            if batch.any(mine) || batch.instances() {
                this.refresh(cx);
            }
        });
        let theme = cx.observe_global::<Ui>(|_, cx| cx.notify());
        cx.on_release(|_, cx| _ = cx.remove_global::<Opened>()).detach();
        let mut this = Self { chosen, shown: None, screen: None, _follow: follow, _theme: theme };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let now = self.screen.as_ref().map(|(video, _)| *video);
        let shown = cx.core().read(|s| shown(s, self.chosen, now, cx.lang()));
        let Some(shown) = shown else {
            let window = cx.try_global::<Opened>().map(|opened| opened.window);
            return cx.defer(move |cx| {
                let _ = window.map(|w| w.update(cx, |_, window, cx| close(window, cx)));
            });
        };
        if shown.video != now {
            self.screen = shown.video.map(|video| (video, cx.new(|cx| Screen::new(video, !video.screen, cx))));
        }
        if self.shown.as_ref() != Some(&shown) {
            self.shown = Some(shown);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn video(cx: &App) -> Option<VideoId> {
        let view = cx.try_global::<Opened>()?.view.upgrade()?;
        view.read(cx).screen.as_ref().map(|(video, _)| *video)
    }

    /// Those who are there, when nobody shows anything.
    fn people(&self, shown: &Shown, room: Size<Pixels>, cx: &App) -> Div {
        let m = *cx.ui().metrics();
        let wide = f32::from(room.width) - m.padding * 2.0;
        let columns = shown.faces.len().clamp(1, 3);
        let rows = shown.faces.len().div_ceil(columns).max(1);
        // The names, and the buttons that come below.
        let high = (f32::from(room.height) - 64.0) / rows as f32 - 20.0;
        let side = (wide / columns as f32 - m.gap * 2.0).min(high).clamp(24.0, 96.0);
        let faces = shown.faces.iter().enumerate().map(|(i, face)| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .w(px(wide / columns as f32 - m.gap))
                .gap(px(2.0))
                .child(Avatar::new(i, face.name.clone(), side).image(face.avatar.clone()).speaking(face.speaking))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .max_w_full()
                        .gap(px(3.0))
                        .type_scale(Type::Small)
                        .children(face.muted.then(|| icon(Glyph::MicOff, px(12.0))))
                        .child(div().min_w_0().truncate().child(face.name.clone())),
                )
        });
        let more = (shown.more > 0).then(|| div().type_scale(Type::Small).child(format!("+{}", shown.more)));
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_wrap()
            .content_center()
            .items_center()
            .justify_center()
            .gap(px(m.gap * 0.5))
            .px(px(m.padding))
            .pb(px(18.0))
            .children(faces)
            .children(more)
    }

    fn buttons(shown: &Shown, room: Size<Pixels>, cx: &App) -> Div {
        let round = |id: &'static str, glyph, label, tone| {
            IconBtn::new(id, glyph, cx.t(label)).size(32.0).icon_size(18.0).tone(tone)
        };
        let toggled = |on| if on { Tone::Danger } else { Tone::Standard };
        let (mic, mic_label) = if shown.muted { (Glyph::MicOff, t::UNMUTE) } else { (Glyph::Mic, t::MUTE) };
        let (sound, sound_label) =
            if shown.deafened { (Glyph::HeadphonesOff, t::UNDEAFEN) } else { (Glyph::Headphones, t::DEAFEN) };
        let me = |video: &VideoId| {
            cx.core().read(|s| s.instance(video.person.instance).is_some_and(|i| i.me.id == video.person.id))
        };
        let heard = shown.video.filter(|video| video.screen && room.width > px(330.0) && !me(video));
        let channel = shown.channel;
        over_picture()
            .occlude()
            .flex()
            .items_center()
            .gap(px(2.0))
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(20.0))
            .children(heard.map(|video| stream::volume_slider(video.person, 64.0, cx)))
            .child(round("mic", mic, mic_label, toggled(shown.muted)).on_click(|_, _, cx| toggle_microphone(cx)))
            .child(round("sound", sound, sound_label, toggled(shown.deafened)).on_click(|_, _, cx| toggle_sound(cx)))
            .child(
                round("back", Glyph::OpenNew, v::COME_BACK, Tone::Standard)
                    .on_click(move |_, _, cx| cx.defer(move |cx| come_back(channel, cx))),
            )
            .child(round("leave", Glyph::CallEnd, t::LEAVE, Tone::Danger).on_click(|_, _, cx| cx.core().leave_call()))
    }
}

impl Render for Mini {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(shown) = self.shown.clone() else { return div().into_any_element() };
        let lang = cx.lang();
        let room = window.viewport_size();
        let picture = self.screen.clone().map(|(_, screen)| div().absolute().inset_0().child(screen));
        let waiting = self.screen.as_ref().is_some_and(|(_, screen)| !screen.read(cx).is_there(cx));
        let people = self.screen.is_none().then(|| self.people(&shown, room, cx));
        let (label, role) = super::panel::status(shown.status);
        let title = match shown.video {
            Some(video) => words::name(video.person, cx).into(),
            None => shown.place.clone(),
        };
        let tag = || over_picture().flex().items_center().gap(px(6.0)).px(px(6.0)).py(px(2.0)).rounded(px(8.0));
        let head = tag()
            .absolute()
            .top(px(6.0))
            .left(px(if cfg!(target_os = "macos") { 76.0 } else { 6.0 }))
            .max_w(room.width - px(if cfg!(target_os = "macos") { 120.0 } else { 52.0 }))
            .type_scale(Type::Small)
            .children(shown.video.filter(|video| video.screen).map(|_| live_tag(cx.t(v::LIVE))))
            .child(div().min_w_0().truncate().child(title))
            .children(
                (shown.status != CallStatus::Connected)
                    .then(|| div().flex_none().text_color(color(role)).child(cx.t(label))),
            );
        let wait = waiting.then(|| {
            let words = div().type_scale(Type::Small).text_color(white()).child(cx.t(v::CONNECTING));
            div().absolute().inset_0().flex().items_center().justify_center().child(words)
        });
        let seen = |place: Div| place.invisible().group_hover("mini", |s| s.visible());
        let close_button = IconBtn::new("close", Glyph::Close, cx.t(v::CLOSE_SMALL)).size(28.0).icon_size(16.0);
        let close_button = close_button.on_click(|_, window, cx| close(window, cx));
        let corner = over_picture().occlude().rounded_full().child(close_button);
        let corner = seen(div().absolute().top(px(4.0)).right(px(4.0))).child(corner);
        let bottom = div().absolute().bottom(px(8.0)).left_0().right_0().flex().justify_center();
        let bottom = seen(bottom).child(Self::buttons(&shown, room, cx));
        let aria = match shown.video {
            Some(video) if video.screen => v::screen_of(lang, words::name(video.person, cx)),
            Some(video) => v::camera_of(lang, words::name(video.person, cx)),
            None => cx.t(t::CALL).to_string(),
        };
        let grip = cfg!(target_os = "linux").then(grip);
        div()
            .id("mini")
            .debug_selector(|| "mini".into())
            .group("mini")
            .role(Role::Group)
            .aria_label(aria)
            // Held from anywhere.
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                if !cfg!(windows) {
                    window.start_window_move();
                }
            })
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .text_color(color(ColorRole::ON_SURFACE))
            .children(picture)
            .children(people)
            .children(wait)
            .child(head)
            .child(bottom)
            .child(corner)
            .children(grip)
            .into_any_element()
    }
}

/// Where the system leaves the edges of such a window to us.
fn grip() -> impl IntoElement {
    div()
        .id("grip")
        .absolute()
        .bottom_0()
        .right_0()
        .size(px(16.0))
        .occlude()
        .cursor(CursorStyle::ResizeUpLeftDownRight)
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(ResizeEdge::BottomRight);
        })
}

/// Above the windows of the other programs, which GPUI only asks of macOS.
mod above {
    use gpui_kit::{App, Window};

    #[cfg(windows)]
    pub fn keep(window: &Window, cx: &App) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
        };
        let Ok(RawWindowHandle::Win32(handle)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) else {
            return;
        };
        let handle = handle.hwnd.get();
        // Once the window is no longer being made: it is told at once, and answers.
        cx.spawn(async move |_| {
            // SAFETY: a window that is gone meanwhile is refused. On the thread of the windows.
            let kept = unsafe {
                SetWindowPos(handle as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
            };
            if kept == 0 {
                tracing::warn!("the small window is not above: {}", std::io::Error::last_os_error());
            }
        })
        .detach();
    }

    /// X11 only. Wayland has no way to ask: its own menu of the window does, in most desktops.
    #[cfg(target_os = "linux")]
    pub fn keep(window: &Window, cx: &App) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let id = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xcb(handle)) => handle.window.get(),
            Ok(RawWindowHandle::Xlib(handle)) => handle.window as u32,
            _ => return,
        };
        cx.background_executor()
            .spawn(async move {
                if let Err(e) = ask(id) {
                    tracing::warn!("the small window is not above: {e:#}");
                }
            })
            .detach();
    }

    #[cfg(target_os = "linux")]
    fn ask(window: u32) -> anyhow::Result<()> {
        use x11rb::{
            connection::Connection,
            protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask},
        };
        let (display, screen) = x11rb::connect(None)?;
        let atom = |name: &str| anyhow::Ok(display.intern_atom(false, name.as_bytes())?.reply()?.atom);
        let root = display.setup().roots[screen].root;
        let (state, above) = (atom("_NET_WM_STATE")?, atom("_NET_WM_STATE_ABOVE")?);
        // The desktop only listens to those on screen.
        for _ in 0..50 {
            let shown = display.get_window_attributes(window)?.reply()?.map_state;
            if shown == x11rb::protocol::xproto::MapState::VIEWABLE {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        // 1: add. The last 1: an ordinary program asks.
        let message = ClientMessageEvent::new(32, window, state, [1, above, 0, 1, 0]);
        let listening = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        display.send_event(false, root, listening, message)?.check()?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub fn keep(_: &Window, _: &App) {}
}
