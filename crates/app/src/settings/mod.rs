//! The settings: categories on the left, one page at a time.
//!
//! A page is a file with a view. To add one: its file, a variant of [`Page`],
//! and its three lines below.

mod about;
mod account;
mod accounts;
mod advanced;
mod background;
mod chat;
mod devices;
mod extension_lists;
mod extensions;
mod features;
mod gifs;
mod language;
mod notifications;
mod shortcuts;

pub use notifications::level_name;
pub use shortcuts::{key as key_name, list as shortcuts};
mod look;
pub mod privacy;
pub mod profile;
mod server_invites;
mod server_tag;
mod translator;
mod updates;
mod video;
mod voice;
mod whose;

use crate::{
    i18n::{Text, Translate, account as a, preferences, settings as t},
    manage::draft,
    shell::with_shell,
};
use gpui_kit::{prelude::*, *};
use turbocord_ui::{
    icons::Glyph,
    page::{NavEntry, SettingsPage},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    Account,
    Profile,
    Privacy,
    Devices,
    ServerInvites,
    Accounts,
    #[default]
    Appearance,
    Chat,
    Gifs,
    Notifications,
    Voice,
    Shortcuts,
    Background,
    Features,
    Extensions,
    Language,
    Updates,
    Advanced,
    About,
}

/// In the order of the navigation.
const SECTIONS: &[(Text, &[Page])] = &[
    (
        t::ACCOUNT_SECTION,
        &[Page::Account, Page::Profile, Page::Privacy, Page::Devices, Page::Accounts, Page::ServerInvites],
    ),
    (
        t::APP_SECTION,
        &[
            Page::Appearance,
            Page::Chat,
            Page::Gifs,
            Page::Notifications,
            Page::Voice,
            Page::Background,
            Page::Features,
            Page::Extensions,
            Page::Shortcuts,
            Page::Language,
            Page::Updates,
            Page::Advanced,
            Page::About,
        ],
    ),
];

/// Every page that can be opened, with its name.
pub fn pages(cx: &App) -> impl Iterator<Item = (Page, Text, Glyph)> {
    let pages = SECTIONS.iter().flat_map(|(_, pages)| pages.iter().copied());
    pages.filter(|page| page.applies(cx)).map(|page| {
        let (label, glyph) = page.label();
        (page, label, glyph)
    })
}

impl Page {
    /// Its name in the interface's own identifiers.
    const fn key(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Profile => "profile",
            Self::Privacy => "privacy",
            Self::Devices => "devices",
            Self::ServerInvites => "server-invites",
            Self::Accounts => "accounts",
            Self::Appearance => "appearance",
            Self::Chat => "chat",
            Self::Gifs => "gifs",
            Self::Notifications => "notifications",
            Self::Voice => "voice",
            Self::Shortcuts => "shortcuts",
            Self::Background => "background",
            Self::Features => "features",
            Self::Extensions => "extensions",
            Self::Updates => "updates",
            Self::Language => "language",
            Self::Advanced => "advanced",
            Self::About => "about",
        }
    }

    const fn label(self) -> (Text, Glyph) {
        match self {
            Self::Account => (a::MY_ACCOUNT, Glyph::Person),
            Self::Profile => (a::PROFILES, Glyph::Badge),
            Self::Privacy => (a::PRIVACY, Glyph::Shield),
            Self::Devices => (a::DEVICES, Glyph::Devices),
            Self::ServerInvites => (a::SERVER_INVITES, Glyph::Mail),
            Self::Accounts => (t::ACCOUNTS, Glyph::Dns),
            Self::Appearance => (t::APPEARANCE, Glyph::Palette),
            Self::Chat => (t::CHAT, Glyph::Direct),
            Self::Gifs => (preferences::GIFS, Glyph::Gif),
            Self::Notifications => (preferences::NOTIFICATIONS, Glyph::Bell),
            Self::Voice => (crate::i18n::sound::TITLE, Glyph::Voice),
            Self::Shortcuts => (preferences::SHORTCUTS, Glyph::Keyboard),
            Self::Background => (crate::i18n::background::PAGE, Glyph::Tab),
            Self::Features => (crate::i18n::features::TITLE, Glyph::Star),
            Self::Extensions => (crate::i18n::extensions::TITLE, Glyph::Extension),
            Self::Updates => (crate::i18n::updates::TITLE, Glyph::Update),
            Self::Language => (t::LANGUAGE, Glyph::Language),
            Self::Advanced => (t::ADVANCED, Glyph::Terminal),
            Self::About => (t::ABOUT, Glyph::Info),
        }
    }

    /// Whether there is anything to see there.
    fn applies(self, cx: &App) -> bool {
        self != Self::ServerInvites || server_invites::applies(cx)
    }

    fn view(self, scroll: &ScrollHandle, window: &mut Window, cx: &mut App) -> AnyView {
        match self {
            Self::Account => cx.new(account::Account::new).into(),
            Self::Profile => cx.new(|cx| profile::Profile::new(window, cx)).into(),
            Self::Privacy => cx.new(privacy::Privacy::new).into(),
            Self::Devices => cx.new(devices::Devices::new).into(),
            Self::ServerInvites => cx.new(server_invites::ServerInvites::new).into(),
            Self::Accounts => cx.new(accounts::Accounts::new).into(),
            Self::Appearance => cx.new(|cx| look::Appearance::new(scroll.clone(), window, cx)).into(),
            Self::Chat => cx.new(chat::Chat::new).into(),
            Self::Gifs => cx.new(gifs::Gifs::new).into(),
            Self::Notifications => cx.new(|cx| notifications::Notifications::new(window, cx)).into(),
            Self::Voice => cx.new(voice::Voice::new).into(),
            Self::Shortcuts => cx.new(shortcuts::Shortcuts::new).into(),
            Self::Background => cx.new(background::Background::new).into(),
            Self::Features => cx.new(features::Features::new).into(),
            Self::Extensions => cx.new(|cx| extensions::Extensions::new(window, cx)).into(),
            Self::Updates => cx.new(updates::Updates::new).into(),
            Self::Language => cx.new(language::Language::new).into(),
            Self::Advanced => cx.new(advanced::Advanced::new).into(),
            Self::About => cx.new(|_| about::About::default()).into(),
        }
    }
}

/// Covers the window with the settings.
pub fn open(page: Page, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Settings::new(page, window, cx));
    with_shell(window, cx, |shell, window, cx| shell.open_page(view, window, cx));
}

struct Settings {
    page: Page,
    content: AnyView,
    scroll: ScrollHandle,
    /// In a narrow window: the content, or the categories.
    reading: bool,
    focus: FocusHandle,
}

impl Settings {
    fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroll = ScrollHandle::new();
        Self { page, content: page.view(&scroll, window, cx), scroll, reading: true, focus: cx.focus_handle() }
    }

    fn select(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != page && draft::keeps(window, cx) {
            return;
        }
        self.reading = true;
        // The entry pressed may be gone: Escape and the shortcuts need someone.
        window.focus(&self.focus, cx);
        if self.page != page {
            self.page = page;
            self.content = page.view(&self.scroll, window, cx);
            self.scroll.set_offset(Point::default());
        }
        cx.notify();
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let select = move |key: &SharedString, window: &mut Window, cx: &mut App| {
            let pages = SECTIONS.iter().flat_map(|(_, pages)| *pages);
            if let Some(page) = pages.copied().find(|p| p.key() == key.as_ref()) {
                let _ = this.update(cx, |this, cx| this.select(page, window, cx));
            }
        };
        let mut view = SettingsPage::new(
            "settings",
            cx.t(self.page.label().0),
            self.page.key(),
            &self.scroll,
            select,
            |window, cx| {
                if !draft::keeps(window, cx) {
                    with_shell(window, cx, |shell, window, cx| shell.close_page(window, cx));
                }
            },
        );
        for (title, pages) in SECTIONS {
            let entries = pages.iter().filter(|p| p.applies(cx)).map(|page| {
                let (label, glyph) = page.label();
                NavEntry::new(page.key(), cx.t(label), glyph)
            });
            view = view.section(Some(cx.t(*title)), entries.collect());
        }
        if window.bounds().size.width < px(700.0) {
            view = view.narrow(
                self.reading,
                cx.listener(|this, _, window, cx| {
                    this.reading = false;
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            );
        }
        div().size_full().track_focus(&self.focus).child(view.child(self.content.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::SECTIONS;

    #[test]
    fn pages_are_told_apart() {
        let pages: Vec<_> = SECTIONS.iter().flat_map(|(_, pages)| *pages).map(|p| p.key()).collect();
        let mut unique = pages.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), pages.len());
    }
}
