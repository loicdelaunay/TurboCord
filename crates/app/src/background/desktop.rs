//! The desktops of Windows and macOS: an icon next to the clock or in the menu
//! bar, and the notifications GPUI knows how to show there.

use super::{
    Command, Look, Signal, icon,
    notify::{Answer, Bubble},
};
use crate::i18n::background as t;
use futures::channel::mpsc;
use gpui_kit::{App, SystemNotification, SystemNotificationAction};
use std::{cell::RefCell, sync::Arc};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

/// Lives on the main thread, as these systems require.
pub struct System {
    tray: Option<Tray>,
}

struct Tray {
    icon: TrayIcon,
    silence: CheckMenuItem,
    entries: Vec<(Command, MenuItem)>,
    look: RefCell<Look>,
}

fn picture(look: Look) -> Option<Icon> {
    let (width, height, pixels) = icon::draw(look);
    Icon::from_rgba(pixels, width, height).ok()
}

impl Tray {
    fn new(look: Look) -> anyhow::Result<Self> {
        let menu = Menu::new();
        let silence =
            CheckMenuItem::with_id("silence", Command::Silence.label(look).get(look.lang), true, look.silent, None);
        let mut entries = Vec::new();
        for command in Command::ALL {
            if command == Command::CheckUpdates {
                menu.append(&PredefinedMenuItem::separator())?;
            }
            if command == Command::Silence {
                menu.append(&silence)?;
                continue;
            }
            let entry =
                MenuItem::with_id(id(command), command.label(look).get(look.lang), command.is_possible(look), None);
            menu.append(&entry)?;
            entries.push((command, entry));
        }
        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            // A click opens the window on Windows; macOS always opens the menu.
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .with_tooltip("TurboCord");
        if let Some(picture) = picture(look) {
            builder = builder.with_icon(picture);
        }
        Ok(Self { icon: builder.build()?, silence, entries, look: RefCell::new(look) })
    }

    fn show(&self, look: Look) {
        let former = self.look.replace(look);
        if (former.mentions > 0, former.unread) != (look.mentions > 0, look.unread) {
            let _ = self.icon.set_icon(picture(look));
        }
        let text = match look.mentions {
            0 if look.unread => format!("TurboCord – {}", t::NEW_ACTIVITY.get(look.lang)),
            0 => "TurboCord".to_owned(),
            n => format!("TurboCord – {}", crate::i18n::labels::text(look.lang, turbocord_ui::Label::Mentions(n))),
        };
        let _ = self.icon.set_tooltip(Some(text));
        self.silence.set_checked(look.silent);
        if (former.lang, former.calling, former.called) != (look.lang, look.calling, look.called) {
            self.silence.set_text(Command::Silence.label(look).get(look.lang));
            for (command, entry) in &self.entries {
                entry.set_text(command.label(look).get(look.lang));
                entry.set_enabled(command.is_possible(look));
            }
        }
    }
}

const fn id(command: Command) -> &'static str {
    match command {
        Command::Open => "open",
        Command::Answer => "answer",
        Command::Decline => "decline",
        Command::Microphone => "microphone",
        Command::HangUp => "hang-up",
        Command::Silence => "silence",
        Command::CheckUpdates => "updates",
        Command::Quit => "quit",
    }
}

impl System {
    pub fn new(look: Look, signals: mpsc::UnboundedSender<Signal>, cx: &App) -> Self {
        let pressed = signals.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some(command) = Command::ALL.into_iter().find(|c| event.id() == id(*c)) {
                let _ = pressed.unbounded_send(Signal::Command(command));
            }
        })));
        if !cfg!(target_os = "macos") {
            let clicked = signals.clone();
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } =
                    event
                {
                    let _ = clicked.unbounded_send(Signal::Command(Command::Open));
                }
            }));
        }
        #[cfg(windows)]
        watch_network(signals.clone());
        let answered = signals.clone();
        cx.on_system_notification_response(move |response, _| {
            let action = Answer::of(response.action_id.as_deref());
            let _ = answered.unbounded_send(Signal::Notification { tag: response.tag.to_string(), action });
        });
        let tray = Tray::new(look).inspect_err(|e| tracing::warn!("no icon on this desktop: {e:#}")).ok();
        let _ = signals.unbounded_send(Signal::Tray(tray.is_some()));
        Self { tray }
    }

    pub fn show(&self, look: Look) {
        if let Some(tray) = &self.tray {
            tray.show(look);
        }
    }

    pub fn notify(&self, bubble: Bubble, cx: &App) {
        let buttons = bubble.kind.buttons().iter();
        let actions = buttons
            .map(|(id, label)| SystemNotificationAction { id: (*id).into(), label: label.get(bubble.lang).into() })
            .collect();
        cx.show_system_notification(SystemNotification {
            tag: bubble.tag.into(),
            title: bubble.title.into(),
            body: bubble.body.into(),
            actions,
        });
        if bubble.sound {
            sound();
        }
    }
}

/// Removes a notification that was dealt with.
pub fn dismiss(tag: &str, cx: &App) {
    cx.dismiss_system_notification(tag).detach();
}

/// Tells when the computer gets or loses an address: connections of the former
/// network are dead, and would only be found out at the next heartbeat.
#[cfg(windows)]
#[allow(unsafe_code)]
fn watch_network(signals: mpsc::UnboundedSender<Signal>) {
    use std::{ffi::c_void, ptr, sync::OnceLock};
    use windows_sys::Win32::{
        NetworkManagement::IpHelper::{MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW, NotifyUnicastIpAddressChange},
        Networking::WinSock::AF_UNSPEC,
    };
    static SIGNALS: OnceLock<mpsc::UnboundedSender<Signal>> = OnceLock::new();

    unsafe extern "system" fn changed(_: *const c_void, _: *const MIB_UNICASTIPADDRESS_ROW, _: MIB_NOTIFICATION_TYPE) {
        if let Some(signals) = SIGNALS.get() {
            let _ = signals.unbounded_send(Signal::NetworkChanged);
        }
    }

    if SIGNALS.set(signals).is_err() {
        return;
    }
    let mut handle = ptr::null_mut();
    // SAFETY: the callback only uses a static, and stays for as long as the process.
    let error = unsafe { NotifyUnicastIpAddressChange(AF_UNSPEC, Some(changed), ptr::null(), false, &mut handle) };
    if error != 0 {
        tracing::debug!("network changes are not announced: error {error}");
    }
}

/// The one the user chose for notifications. GPUI shows them silent.
#[cfg(windows)]
#[allow(unsafe_code)]
fn sound() {
    use windows_sys::{
        Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT},
        w,
    };
    // SAFETY: the name is a constant ending with a zero; nothing is written.
    unsafe {
        PlaySoundW(w!("Notification.IM"), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(target_os = "macos")]
fn sound() {
    objc2_app_kit::NSBeep();
}

#[cfg(not(any(windows, target_os = "macos")))]
fn sound() {}
