//! The settings: categories on the left, one page at a time.
//!
//! A page is a file with a view. To add one: its file, a variant of [`Page`],
//! and its three lines below.

mod about;
mod account;
mod accounts;
mod advanced;
mod appearance;
mod chat;
mod devices;
mod language;
pub mod privacy;
pub mod profile;
mod server_invites;
mod whose;

use crate::{
    i18n::{Text, Translate, account as a, settings as t},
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
    Language,
    Advanced,
    About,
}

/// In the order of the navigation.
const SECTIONS: &[(Text, &[Page])] = &[
    (
        t::ACCOUNT_SECTION,
        &[Page::Account, Page::Profile, Page::Privacy, Page::Devices, Page::Accounts, Page::ServerInvites],
    ),
    (t::APP_SECTION, &[Page::Appearance, Page::Chat, Page::Language, Page::Advanced, Page::About]),
];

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
            Self::Language => (t::LANGUAGE, Glyph::Language),
            Self::Advanced => (t::ADVANCED, Glyph::Terminal),
            Self::About => (t::ABOUT, Glyph::Info),
        }
    }

    /// Whether there is anything to see there.
    fn applies(self, cx: &App) -> bool {
        self != Self::ServerInvites || server_invites::applies(cx)
    }

    fn view(self, window: &mut Window, cx: &mut App) -> AnyView {
        match self {
            Self::Account => cx.new(account::Account::new).into(),
            Self::Profile => cx.new(|cx| profile::Profile::new(window, cx)).into(),
            Self::Privacy => cx.new(privacy::Privacy::new).into(),
            Self::Devices => cx.new(devices::Devices::new).into(),
            Self::ServerInvites => cx.new(server_invites::ServerInvites::new).into(),
            Self::Accounts => cx.new(accounts::Accounts::new).into(),
            Self::Appearance => cx.new(appearance::Appearance::new).into(),
            Self::Chat => cx.new(chat::Chat::new).into(),
            Self::Language => cx.new(language::Language::new).into(),
            Self::Advanced => cx.new(advanced::Advanced::new).into(),
            Self::About => cx.new(|_| about::About).into(),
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
}

impl Settings {
    fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self { page, content: page.view(window, cx), scroll: ScrollHandle::new(), reading: true }
    }

    fn select(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != page && draft::keeps(window, cx) {
            return;
        }
        self.reading = true;
        if self.page != page {
            self.page = page;
            self.content = page.view(window, cx);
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
                cx.listener(|this, _, _, cx| {
                    this.reading = false;
                    cx.notify();
                }),
            );
        }
        view.child(self.content.clone())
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
