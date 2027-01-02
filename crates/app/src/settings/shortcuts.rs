//! Every shortcut, as a page of the settings and as what Ctrl+/ opens.

use crate::{
    bridge::follow,
    i18n::{Lang, Text, Translate, calls, preferences as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, TwiceKey};
use turbocord_ui::{
    UiExt,
    controls::segmented,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Keys are separated by spaces, `ctrl` standing for Command on macOS.
type Line = (Text, &'static [&'static str]);

/// From a pane to another, as in `keys.rs`.
const BESIDE: &[&str] = if cfg!(target_os = "macos") {
    &["ctrl alt left", "ctrl alt right"]
} else {
    &["alt shift left", "alt shift right"]
};
const ABOVE: &[&str] = if cfg!(target_os = "macos") {
    &["ctrl alt pageup", "ctrl alt pagedown"]
} else {
    &["alt shift pageup", "alt shift pagedown"]
};

const GROUPS: &[(Text, &[Line])] = &[
    (
        t::NAVIGATION,
        &[
            (t::QUICK_SWITCH, &["ctrl k"]),
            (t::CHANNELS, &["alt up", "alt down"]),
            (t::UNREAD_CHANNELS, &["alt shift up", "alt shift down"]),
            (t::GUILDS, &["ctrl alt up", "ctrl alt down"]),
            (t::BACK_FORWARD, &["alt left", "alt right"]),
            (t::INBOX, &["ctrl i"]),
            (t::PINS, &["ctrl p"]),
            (t::SEARCH, &["ctrl f"]),
            (t::MEMBERS, &["ctrl u"]),
            (t::MARK_CHANNEL, &["esc"]),
            (t::MARK_GUILD, &["shift esc"]),
            (t::SCROLL, &["pageup", "pagedown"]),
        ],
    ),
    (
        t::WRITING,
        &[
            (t::NEW_LINE, &["shift enter"]),
            (t::EDIT_LAST, &["up"]),
            (t::COMPLETE, &["tab"]),
            (t::UPLOAD, &["ctrl shift u"]),
            (t::EMOJI, &["ctrl e"]),
            (t::GIFS, &["ctrl g"]),
            (t::STICKERS, &["ctrl s"]),
        ],
    ),
    (
        t::MESSAGES,
        &[
            (t::MOVE, &["up", "down"]),
            (t::EDIT_MESSAGE, &["E"]),
            (t::REPLY, &["R"]),
            (t::REACT, &["+"]),
            (t::DELETE, &["backspace", "delete"]),
            (t::PIN, &["P"]),
            (t::FORWARD, &["F"]),
            (t::THREAD, &["T"]),
            (t::COPY, &["ctrl c"]),
            (t::MARK_UNREAD, &["alt enter"]),
            (t::ACTIONS, &["enter"]),
        ],
    ),
    (
        t::TABS,
        &[
            (t::NEW_TAB, &["ctrl t"]),
            (t::CLOSE_TAB, &["ctrl w"]),
            (t::REOPEN_TAB, &["ctrl shift t"]),
            (t::NEXT_TAB, &["control tab", "control shift tab"]),
        ],
    ),
    (
        t::PANES,
        &[
            (t::SPLIT_RIGHT, &["ctrl \\"]),
            (t::SPLIT_DOWN, &["ctrl shift \\"]),
            (t::PANE_BESIDE, BESIDE),
            (t::PANE_ABOVE, ABOVE),
            (t::CLOSE_PANE, &["ctrl shift w"]),
        ],
    ),
    (
        calls::CALLS,
        &[
            (calls::SHORTCUT_MUTE, &["ctrl shift M"]),
            (calls::SHORTCUT_DEAFEN, &["ctrl shift D"]),
            (calls::SHORTCUT_ANSWER, &["ctrl enter"]),
            (calls::SHORTCUT_DECLINE, &["esc"]),
            (calls::SHORTCUT_CALL, &["ctrl '"]),
        ],
    ),
    (t::WINDOW, &[(t::SETTINGS, &["ctrl ,"]), (t::ZOOM, &["ctrl +", "ctrl -", "ctrl 0"]), (t::HELP, &["ctrl /"])]),
];

/// The name printed on the key.
pub fn key(name: &str, lang: Lang) -> String {
    let french = lang == Lang::French;
    let mac = cfg!(target_os = "macos");
    match name {
        "ctrl" if mac => "⌘",
        "control" if mac => "⌃",
        "alt" if mac => "⌥",
        "ctrl" | "control" => "Ctrl",
        "alt" => "Alt",
        "shift" if french => "Maj",
        "shift" => "Shift",
        "enter" if french => "Entrée",
        "enter" => "Enter",
        "esc" if french => "Échap",
        "esc" => "Esc",
        "tab" => "Tab",
        "backspace" if french => "Retour",
        "backspace" => "Backspace",
        "delete" if french => "Suppr",
        "delete" => "Del",
        "pageup" if french => "Pg préc",
        "pageup" => "Page Up",
        "pagedown" if french => "Pg suiv",
        "pagedown" => "Page Down",
        "up" => "↑",
        "down" => "↓",
        "left" => "←",
        "right" => "→",
        other => return other.to_uppercase(),
    }
    .to_owned()
}

fn keys(combination: &str, cx: &App) -> Div {
    let lang = cx.lang();
    let caps = combination.split(' ').map(|name| {
        div()
            .px(px(7.0))
            .min_w(px(24.0))
            .text_center()
            .rounded(px(6.0))
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .type_scale(Type::Small)
            .font_weight(FontWeight::MEDIUM)
            .child(key(name, lang))
    });
    div().flex().flex_none().gap(px(3.0)).children(caps.collect::<Vec<_>>())
}

pub fn list(cx: &App) -> Div {
    let m = *cx.ui().metrics();
    let groups = GROUPS.iter().map(|(title, lines)| {
        let rows = lines.iter().map(|(what, combinations)| {
            let all = combinations.iter().map(|c| keys(c, cx));
            div()
                .flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(m.gap))
                .py(px(m.gap * 0.6))
                .child(div().min_w_0().child(cx.t(*what)))
                .child(div().flex().flex_wrap().gap(px(m.gap * 1.25)).children(all.collect::<Vec<_>>()))
                .into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        let hint = (*title == t::MESSAGES).then(|| {
            div()
                .px(px(m.gap))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(t::MESSAGES_DETAIL))
        });
        div().flex().flex_col().gap(px(m.gap * 0.5)).child(setting_group(Some(cx.t(*title)), rows, cx)).children(hint)
    });
    div().flex().flex_col().gap(px(m.padding)).type_scale(Type::Body).children(groups.collect::<Vec<_>>())
}

pub struct Shortcuts {
    _follow: Subscription,
}

const TWICE: [(&str, Text, TwiceKey); 4] = [
    ("shift", t::TWICE_SHIFT, TwiceKey::Shift),
    ("control", t::TWICE_CONTROL, TwiceKey::Control),
    ("alt", t::TWICE_ALT, TwiceKey::Alt),
    ("off", t::TWICE_OFF, TwiceKey::Off),
];

impl Shortcuts {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        Self { _follow: follow }
    }
}

impl Render for Shortcuts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = cx.core().read(|s| s.settings.search_key);
        let selected = TWICE.iter().find(|(.., key)| *key == chosen).map_or("off", |(name, ..)| *name);
        let options: Vec<_> = TWICE.iter().map(|(name, label, _)| (SharedString::from(*name), cx.t(*label))).collect();
        let set = |name: &SharedString, _: &mut Window, cx: &mut App| {
            if let Some((.., key)) = TWICE.iter().find(|(known, ..)| *known == name.as_ref()) {
                cx.core().update_settings(|s| s.search_key = *key);
            }
        };
        let choice = segmented("search-key", cx.t(t::SEARCH_ALL), options, selected, set, cx);
        let row = SettingRow::new(cx.t(t::SEARCH_ALL)).detail(cx.t(t::SEARCH_ALL_D)).below().control(choice);
        let gap = px(cx.ui().metrics().padding);
        div().flex().flex_col().gap(gap).child(setting_group(None, [row.into_any_element()], cx)).child(list(cx))
    }
}
