//! What the application does, by name: pages of its settings, and what has a shortcut.

use super::{Hit, Leading, Line};
use crate::{
    i18n::{Text, Translate, background, calls, find as t, notes, preferences as p, shell as names},
    keys, settings,
    shared::AppExt,
    shell::rail::read_everything,
};
use gpui_kit::{App, Window};
use turbocord_core::{
    Matcher,
    state::{Badge, Order},
};
use turbocord_ui::icons::Glyph;

#[derive(Clone)]
pub enum Action {
    Page(settings::Page),
    /// As its shortcut does.
    Key(fn() -> Box<dyn gpui_kit::Action>),
    Run(fn(&mut App)),
    Notes,
}

const DOES: &[(Text, Glyph, Action)] = &[
    (calls::SHORTCUT_MUTE, Glyph::Mic, Action::Key(|| Box::new(keys::ToggleMicrophone))),
    (calls::SHORTCUT_DEAFEN, Glyph::Headphones, Action::Key(|| Box::new(keys::ToggleSound))),
    (calls::LEAVE, Glyph::CallEnd, Action::Run(|cx| cx.core().leave_call())),
    (names::READ_ALL, Glyph::MarkRead, Action::Run(read_everything)),
    (p::INBOX, Glyph::Inbox, Action::Key(|| Box::new(keys::ToggleInbox))),
    (p::PINS, Glyph::Pin, Action::Key(|| Box::new(keys::OpenPins))),
    (p::SEARCH, Glyph::Search, Action::Key(|| Box::new(keys::OpenSearch))),
    (p::MEMBERS, Glyph::Person, Action::Key(|| Box::new(keys::ToggleMembers))),
    (p::NEW_TAB, Glyph::Tab, Action::Key(|| Box::new(keys::NewTab))),
    (p::REOPEN_TAB, Glyph::Tab, Action::Key(|| Box::new(keys::ReopenTab))),
    (p::SPLIT_RIGHT, Glyph::SplitRight, Action::Key(|| Box::new(keys::SplitRight))),
    (p::SPLIT_DOWN, Glyph::SplitDown, Action::Key(|| Box::new(keys::SplitDown))),
    (notes::TITLE, Glyph::Note, Action::Notes),
    (p::GIFS, Glyph::Gif, Action::Key(|| Box::new(keys::OpenGifs))),
    (p::EMOJI, Glyph::Emoji, Action::Key(|| Box::new(keys::OpenEmoji))),
    (p::HELP, Glyph::Keyboard, Action::Key(|| Box::new(keys::ShowShortcuts))),
    (background::QUIT, Glyph::Logout, Action::Key(|| Box::new(keys::Quit))),
];

impl Action {
    pub fn run(self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Page(page) => settings::open(page, window, cx),
            Self::Key(action) => window.dispatch_action(action(), cx),
            Self::Run(run) => run(cx),
            Self::Notes => crate::notes::open(None, window, cx),
        }
    }
}

pub fn find(words: &str, order: Order, limit: usize, cx: &App) -> Vec<Line> {
    let mut matcher = Matcher::new(words);
    let pages = settings::pages(cx).map(|(page, label, glyph)| (label, glyph, Action::Page(page), t::SETTINGS));
    let does = DOES.iter().map(|(label, glyph, action)| (*label, *glyph, action.clone(), t::ACTION));
    let mut found: Vec<_> = pages
        .chain(does)
        .filter_map(|(label, glyph, action, place)| {
            let name = cx.t(label);
            let line = Line {
                hit: Hit::Action(action),
                name: name.clone(),
                badge: Badge::default(),
                leading: Leading::Glyph(glyph),
                heading: None,
                place: cx.t(place),
            };
            Some((matcher.score(&name)?, line))
        })
        .collect();
    match order {
        Order::Name => found.sort_by_key(|(_, line)| line.name.to_lowercase()),
        Order::Best | Order::Recent => found.sort_by_key(|(score, _)| std::cmp::Reverse(*score)),
    }
    found.truncate(limit);
    found.into_iter().map(|(_, line)| line).collect()
}
