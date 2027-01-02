//! What can be done with a picture, in the viewer and above the menu of its message.

use crate::{
    chat::{Medium, Origin, save},
    clipboard,
    i18n::{Translate, media, popups},
    overlay,
    popups::reverse::{self, Service},
    shared::copy,
};
use gpui_kit::*;
use turbocord_core::Key;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};
use url::Url;

pub fn open(medium: Medium, origin: Origin, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    super::message::open_with(origin.channel, origin.message, at, window, cx, move |cx| {
        entries(&medium, Some(origin.channel), cx)
    });
}

/// `channel` is where the picture was sent.
pub fn entries(medium: &Medium, channel: Option<Key>, cx: &App) -> Vec<MenuEntry> {
    let (saved, linked, opened) = (medium.clone(), medium.url.clone(), medium.url.clone());
    let mut entries = Vec::new();
    if medium.file().is_some() && !medium.item.video {
        let copied = medium.clone();
        let copy = MenuEntry::new(cx.t(media::COPY_PICTURE), move |_, cx| clipboard::copy_picture(&copied, cx));
        entries.push(copy.icon(Glyph::Copy));
    }
    if medium.file().is_some() {
        let label = if medium.item.video { media::SAVE_VIDEO } else { media::SAVE_PICTURE };
        entries.push(MenuEntry::new(cx.t(label), move |_, cx| save(&saved, cx)).icon(Glyph::Download));
    }
    entries
        .push(MenuEntry::new(cx.t(media::COPY_ADDRESS), move |_, cx| copy(linked.to_string(), cx)).icon(Glyph::Link));
    entries.push(
        MenuEntry::new(cx.t(popups::OPEN_ORIGINAL), move |_, cx| _ = turbocord_ui::open_link(&opened, cx))
            .icon(Glyph::OpenNew),
    );
    if let Some(url) = reverse::address(medium, cx) {
        let [last, others @ ..] = Service::all(cx);
        entries.push(service(last, &url, channel, cx).icon(Glyph::ImageSearch));
        let others = others.into_iter().map(|s| service(s, &url, channel, cx)).collect();
        entries.push(MenuEntry::submenu(cx.t(media::SEARCH_ELSEWHERE), others));
    }
    entries
}

/// The services alone, for a button.
pub fn services(url: &Url, channel: Option<Key>, cx: &App) -> Vec<MenuEntry> {
    Service::all(cx).into_iter().map(|s| service(s, url, channel, cx)).collect()
}

fn service(service: Service, url: &Url, channel: Option<Key>, cx: &App) -> MenuEntry {
    let url = url.clone();
    MenuEntry::new(media::search_with(cx.lang(), service.name()), move |window, cx| {
        reverse::search(service, url.clone(), channel, window, cx);
    })
}

/// Of the viewer, which is over the message.
pub fn open_in_viewer(
    medium: Medium,
    channel: Option<Key>,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    more: impl Fn(&App) -> Vec<MenuEntry> + 'static,
) {
    overlay::menu(at, window, cx, move |_, cx| {
        let mut all = entries(&medium, channel, cx);
        super::add_group(&mut all, more(cx));
        all
    });
}
