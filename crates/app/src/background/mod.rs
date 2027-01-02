//! TurboCord without its window: the icon next to the clock, notifications, and
//! what happens when the window closes and comes back.

pub mod autostart;
mod icon;
pub mod notify;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(not(target_os = "linux"))]
#[path = "desktop.rs"]
mod system;

use crate::{
    bridge::Batch,
    calls,
    i18n::{Lang, Text, Translate, background as t, calls as calls_text, labels, video as video_text},
    interface, overlay,
    shared::{AppExt, Shared},
    shell::window,
    updates,
};
use futures::{StreamExt, channel::mpsc};
use gpui_kit::{prelude::*, *};
use std::time::Duration;
use turbocord_core::{Change, state::Badge};
use turbocord_ui::Media;

/// What the desktop tells about our icon and our notifications.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Signal {
    /// Whether an icon of ours is visible somewhere.
    Tray(bool),
    Command(Command),
    /// A notification was used, known by its tag.
    Notification {
        tag: String,
        action: notify::Answer,
    },
    /// Another network, or none any more. macOS only tells when it wakes up.
    #[cfg_attr(target_os = "macos", expect(dead_code, reason = "not announced there"))]
    NetworkChanged,
}

/// Entries of the menu of the icon, in this order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Command {
    Open,
    /// These two are only there while someone calls us.
    Answer,
    Decline,
    /// This one and hanging up are only there during a call.
    Microphone,
    /// Only while we share our screen, then while our camera is on.
    StopSharing,
    CameraOff,
    HangUp,
    Silence,
    CheckUpdates,
    Quit,
}

impl Command {
    pub const ALL: [Self; 10] = [
        Self::Open,
        Self::Answer,
        Self::Decline,
        Self::Microphone,
        Self::StopSharing,
        Self::CameraOff,
        Self::HangUp,
        Self::Silence,
        Self::CheckUpdates,
        Self::Quit,
    ];

    pub const fn label(self, look: Look) -> Text {
        match self {
            Self::Open => t::OPEN,
            Self::Answer => calls_text::ANSWER,
            Self::Decline => calls_text::DECLINE,
            Self::Microphone if matches!(look.calling, Some(true)) => calls_text::UNMUTE,
            Self::Microphone => calls_text::MUTE,
            Self::StopSharing => video_text::STOP_SHARING,
            Self::CameraOff => video_text::CAMERA_OFF,
            Self::HangUp => calls_text::LEAVE,
            Self::Silence => t::SILENCE,
            Self::CheckUpdates => t::CHECK_UPDATES,
            Self::Quit => t::QUIT,
        }
    }

    pub const fn is_possible(self, look: Look) -> bool {
        match self {
            Self::Microphone | Self::HangUp => look.calling.is_some(),
            Self::StopSharing => look.sharing,
            Self::CameraOff => look.camera,
            Self::Answer | Self::Decline => look.called,
            _ => true,
        }
    }
}

/// The tag of what is notified about our call: the last one only.
const CALL: &str = "call";

/// What the icon says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Look {
    pub lang: Lang,
    pub mentions: u32,
    pub unread: bool,
    pub silent: bool,
    /// During a call, whether our microphone is off.
    pub calling: Option<bool>,
    /// The others see our screen, and our camera.
    pub sharing: bool,
    pub camera: bool,
    /// Someone calls us.
    pub called: bool,
}

impl Look {
    /// What changes the entries of the menu.
    pub fn menu(&self) -> impl PartialEq + use<> {
        (self.lang, self.calling, self.sharing, self.camera, self.called)
    }

    /// The same in words, when there is something to say.
    pub fn says(&self) -> Option<String> {
        Some(match self.mentions {
            _ if self.sharing => video_text::SHARING.get(self.lang).to_owned(),
            _ if self.camera => video_text::FILMED.get(self.lang).to_owned(),
            0 if self.unread => t::NEW_ACTIVITY.get(self.lang).to_owned(),
            0 => return None,
            n => labels::text(self.lang, turbocord_ui::Label::Mentions(n)),
        })
    }
}

pub struct Background {
    system: system::System,
    look: Look,
    tray: bool,
    /// The connection to the display was given up with the window.
    headless: bool,
    notify: notify::Shown,
    /// The question of [`ask`], while it is on screen.
    question: WeakEntity<Keep>,
    /// Gives memory back once a connection has settled.
    tidying: Task<()>,
}

impl Global for Background {}

fn look(cx: &App) -> Look {
    let (badge, silent, calling, called, sharing, camera) = cx.core().read(|s| {
        let badge = if s.settings.notifications.badge { s.total_badge() } else { Badge::default() };
        (
            badge,
            !s.settings.notifications.enabled,
            s.call.as_ref().map(|_| s.saved.muted || s.saved.deafened),
            !s.incoming().is_empty(),
            s.videos.screen.is_some(),
            s.videos.camera.is_some(),
        )
    });
    Look { lang: cx.lang(), mentions: badge.mentions, unread: badge.unread, silent, calling, sharing, camera, called }
}

/// `hidden`: the display was not even opened.
pub fn init(hidden: bool, cx: &mut App) {
    let (signals, mut received) = mpsc::unbounded();
    let look = look(cx);
    let system = system::System::new(look, signals.clone(), cx);
    cx.set_global(Background {
        system,
        look,
        tray: false,
        headless: hidden,
        notify: notify::Shown::default(),
        question: WeakEntity::new_invalid(),
        tidying: Task::ready(()),
    });
    if hidden {
        unseen(cx);
    }
    let hub = cx.hub();
    cx.subscribe(&hub, |_, batch: &Batch, cx| {
        let mine = |c: &Change| {
            matches!(
                c,
                Change::Unread(_)
                    | Change::Guilds
                    | Change::PrivateChannels
                    | Change::Settings
                    | Change::Instances
                    | Change::Call
            )
        };
        if batch.any(mine) {
            refresh(cx);
        }
        if batch.has(Change::Call) {
            notify::follow_calls(cx);
        }
        if batch.any(|c| matches!(c, Change::Connection(_))) {
            tidy(cx);
        }
    })
    .detach();
    cx.on_window_closed(|cx, _| left(cx)).detach();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(signal) = received.next().await {
            cx.update(|cx| receive(signal, cx));
        }
    })
    .detach();
}

fn refresh(cx: &mut App) {
    let look = look(cx);
    let background = cx.global_mut::<Background>();
    if std::mem::replace(&mut background.look, look) != look {
        background.system.show(look);
    }
}

fn receive(signal: Signal, cx: &mut App) {
    match signal {
        Signal::Tray(visible) => cx.global_mut::<Background>().tray = visible,
        Signal::Command(command) => run(command, cx),
        Signal::Notification { tag, action } => notify::answered(&tag, action, cx),
        Signal::NetworkChanged => cx.core().network_changed(),
    }
}

fn run(command: Command, cx: &mut App) {
    match command {
        Command::Open => window::show(cx, |_| ()),
        Command::Answer => {
            if let Some(channel) = calls::first_incoming(cx) {
                window::show(cx, move |cx| calls::answer(channel, cx));
            }
        }
        Command::Decline => {
            if let Some(channel) = calls::first_incoming(cx) {
                calls::decline(channel, cx);
            }
        }
        Command::Microphone => calls::toggle_microphone(cx),
        Command::StopSharing => cx.core().stop_sharing(),
        Command::CameraOff => _ = cx.core().turn_camera(None),
        Command::HangUp => {
            cx.core().leave_call();
            system::dismiss(CALL, cx);
        }
        Command::Silence => {
            cx.core().update_settings(|s| s.notifications.enabled = !s.notifications.enabled);
        }
        Command::CheckUpdates => {
            if let Some(updater) = updates::updater(cx) {
                updater.update(cx, |updater, cx| updater.check(false, cx));
            }
            window::show(cx, |cx| {
                crate::shared::with_window(cx, |window, cx| {
                    crate::settings::open(crate::settings::Page::Updates, window, cx);
                });
            });
        }
        Command::Quit => cx.quit(),
    }
}

/// The user closes the window. Returns whether it may go now.
pub fn closing(window: &mut Window, cx: &mut App) -> bool {
    if !cx.core().read(|s| s.settings.run_in_background) {
        cx.quit();
        return true;
    }
    let told = interface::read(cx.core()).background_told;
    let tray = cx.global::<Background>().tray;
    if !tray && !told {
        ask(window, cx);
        return false;
    }
    if !told {
        interface::update(cx, |i| i.background_told = true);
        notify::plain("background".into(), cx.t(t::STILL_TITLE).into(), cx.t(t::STILL_TRAY).into(), cx);
    }
    still_calling(cx);
    leave(cx);
    true
}

/// Each time: a microphone must not stay open without the user knowing.
fn still_calling(cx: &App) {
    let call = cx.core().read(|s| {
        let call = s.call.as_ref()?;
        let shows = (s.videos.screen.is_some(), s.videos.camera.is_some());
        Some((s.channel_name(call.channel), call.guild.is_none(), s.saved.muted || s.saved.deafened, shows))
    });
    if let Some((name, private, muted, shows)) = call {
        let lang = cx.lang();
        let mut text = match (private, muted) {
            (false, false) => t::still_there(lang, name),
            (false, true) => t::still_there_muted(lang, name),
            (true, false) => t::still_with(lang, name),
            (true, true) => t::still_with_muted(lang, name),
        };
        let shown = match shows {
            (true, true) => Some(t::STILL_BOTH),
            (true, false) => Some(t::STILL_SHARING),
            (false, true) => Some(t::STILL_FILMED),
            (false, false) => None,
        };
        if let Some(shown) = shown {
            text.push(' ');
            text.push_str(shown.get(lang));
        }
        notify::plain(CALL.into(), cx.t(t::CALL_GOES_ON).into(), text, cx);
    }
}

/// The call ended without us. Said by the system when there is no window to say it.
pub fn call_ended(text: &str, cx: &App) -> bool {
    without_window(t::CALL_OVER, text, cx)
}

/// The same for what we were showing: the call goes on.
pub fn video_ended(text: &str, cx: &App) -> bool {
    without_window(t::VIDEO_OVER, text, cx)
}

fn without_window(title: Text, text: &str, cx: &App) -> bool {
    let unseen = cx.shared().window.is_none();
    if unseen {
        notify::plain(CALL.into(), cx.t(title).into(), text.to_owned(), cx);
    }
    unseen
}

/// The window is back: it says all this itself.
pub fn seen(cx: &App) {
    if cx.has_global::<Background>() {
        system::dismiss(CALL, cx);
    }
}

/// Without an icon, staying there unseen would be a surprise: asked once.
fn ask(window: &mut Window, cx: &mut App) {
    if cx.global::<Background>().question.upgrade().is_some() {
        return;
    }
    let view = cx.new(|_| Keep);
    cx.global_mut::<Background>().question = view.downgrade();
    overlay::dialog(view, window, cx);
}

struct Keep;

impl Render for Keep {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use turbocord_ui::{
            controls::{Emphasis, button},
            overlay::dialog,
        };
        fn choose(keep: bool, window: &mut Window, cx: &mut App) {
            interface::update(cx, |i| i.background_told = true);
            if keep {
                overlay::close(window, cx);
                window::remember(window, cx);
                still_calling(cx);
                leave(cx);
                window.remove_window();
            } else {
                cx.core().update_settings(|s| s.run_in_background = false);
                cx.quit();
            }
        }
        dialog("keep", cx.t(t::KEEP_TITLE), |window, cx| _ = overlay::close(window, cx))
            .supporting_text(if cx.core().read(|s| s.call.is_some()) {
                SharedString::from(format!("{} {}", cx.t(t::KEEP_TEXT), cx.t(t::KEEP_CALL)))
            } else {
                cx.t(t::KEEP_TEXT)
            })
            .action(
                button("stop", cx.t(t::STOP), Emphasis::Text, cx).on_click(|_, window, cx| choose(false, window, cx)),
            )
            .action(
                button("keep", cx.t(t::KEEP), Emphasis::Filled, cx).on_click(|_, window, cx| choose(true, window, cx)),
            )
    }
}

/// The window is about to go.
fn leave(cx: &mut App) {
    cx.global_mut::<Shared>().window = None;
    unseen(cx);
}

/// Nothing is read any more, and what arrives is worth a notification.
fn unseen(cx: &App) {
    cx.core().view(|v| (v.visible, v.focused, v.members) = (false, false, None));
}

/// The window is gone, and the display with it.
fn left(cx: &mut App) {
    // The small window of a call still needs the display: this comes again once it is closed.
    if cx.shared().window.is_some() || calls::mini::is_open(cx) {
        return;
    }
    Media::clear(cx);
    let headless = cx.request_windowing(WindowingRequest::Headless);
    cx.spawn(async move |cx: &mut AsyncApp| {
        // Windows has no such mode: the window is gone all the same.
        let headless = headless.await.inspect_err(|e| tracing::debug!("the display stays open: {e:#}")).is_ok();
        let reopened = cx.update(|cx| {
            cx.global_mut::<Background>().headless = headless;
            cx.shared().window.is_some()
        });
        if !reopened {
            release_memory();
        }
    })
    .detach();
}

/// What a server says first takes several times the room of what is kept of it:
/// that room is given back, once, when nothing more has happened for a while.
fn tidy(cx: &mut App) {
    const SETTLED: Duration = Duration::from_secs(5);
    let timer = cx.background_executor().timer(SETTLED);
    let tidying = cx.background_executor().spawn(async move {
        timer.await;
        release_memory();
    });
    cx.global_mut::<Background>().tidying = tidying;
}

/// Has a few threads share their free memory. By default each one keeps its own,
/// and ours only allocate a little, now and then. Call it before starting any.
pub fn share_free_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[allow(unsafe_code)]
    // SAFETY: only changes a number that the allocator reads when a thread first asks for memory.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

/// Gives the pages that are free back to the system. Allocators keep them for
/// themselves otherwise.
pub fn release_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[allow(unsafe_code)]
    // SAFETY: only returns free memory; callable at any time from any thread.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Goes back to a mode where a window can be opened, then runs `then`.
pub fn with_display(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let headless = cx.try_global::<Background>().is_some_and(|b| b.headless);
    if !headless {
        return then(cx);
    }
    let windowed = cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect()));
    cx.spawn(async move |cx: &mut AsyncApp| match windowed.await {
        Ok(()) => cx.update(|cx| {
            cx.global_mut::<Background>().headless = false;
            then(cx);
            // macOS puts what just appeared in the Dock behind the rest.
            cx.activate(true);
        }),
        Err(e) => {
            tracing::error!("no display to open the window on: {e:#}");
            eprintln!("TurboCord cannot reach the display: {e:#}");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_call_adds_to_the_menu() {
        let look = |calling| Look {
            lang: Lang::English,
            mentions: 0,
            unread: false,
            silent: false,
            calling,
            sharing: false,
            camera: false,
            called: false,
        };
        let shown = |calling| {
            let possible = Command::ALL.into_iter().filter(|c| c.is_possible(look(calling)));
            possible.map(|c| c.label(look(calling)).get(Lang::English)).collect::<Vec<_>>()
        };
        let usual = ["Open TurboCord", "Mute notifications", "Check for updates", "Quit TurboCord"];
        assert_eq!(shown(None), usual);
        assert_eq!(shown(Some(false))[..3], ["Open TurboCord", "Mute", "Leave the call"]);
        assert_eq!(shown(Some(true))[1], "Unmute");
        let sharing = Look { sharing: true, camera: true, ..look(Some(false)) };
        let possible: Vec<_> = Command::ALL.into_iter().filter(|c| c.is_possible(sharing)).collect();
        assert_eq!(possible[2..5], [Command::StopSharing, Command::CameraOff, Command::HangUp]);
        assert_eq!(sharing.says().as_deref(), Some("You are sharing your screen"));
        let ringing = Look { called: true, ..look(None) };
        let possible: Vec<_> = Command::ALL.into_iter().filter(|c| c.is_possible(ringing)).collect();
        assert_eq!(possible[..3], [Command::Open, Command::Answer, Command::Decline]);
    }
}
