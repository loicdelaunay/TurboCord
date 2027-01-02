//! The list of messages of a pane.

use super::{
    Desk,
    content::{Content, contents, names},
    message::Around,
    rows::{Row, RowKey, rows},
    system,
};
use crate::{
    bridge::{Batch, Hub, follow},
    format,
    i18n::{Translate, chat as t, common, people},
    interactions, menus, plugins,
    shared::AppExt,
    shell::{Rows, with_composer_of},
    translate,
};
use gpui_kit::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use turbocord_core::{
    Change, ChatSettings, EditsShown, Key, PaneId, Snowflake, State,
    state::{Item, LoadFailure},
};
use turbocord_model::{ChannelKind, MessageFlags, MessageKind};
use turbocord_plugin_host::Target;
use turbocord_ui::{
    Metrics, UiExt,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    markdown::TextResolver,
    message::{date_divider, new_messages_divider},
    page::{EmptyState, message_skeletons},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// Rows left to scroll through when the next page is asked for.
const MARGIN: usize = 15;

/// What was parsed for a message, valid as long as the message is the same.
struct Parsed {
    item: Arc<Item>,
    content: Rc<Content>,
    forwarded: Option<Rc<Content>>,
}

/// Where the window of the core stands.
#[derive(Clone, Copy, Default, PartialEq)]
struct Progress {
    ready: bool,
    has_older: bool,
    has_newer: bool,
    loading: bool,
    failure: Option<LoadFailure>,
    /// The line of the new messages is above everything in memory.
    unread_above: Option<Snowflake>,
}

/// Where a jump leads. It says nothing of the other channels, which may be on
/// screen before this one is, or after.
#[derive(Clone, Copy)]
struct Wanted {
    channel: Key,
    message: Snowflake,
    /// What surrounds it was asked for: once it came, there is nothing to wait for.
    asked: bool,
}

pub struct Messages {
    pane: PaneId,
    desk: Desk,
    channel: Option<Key>,
    rows: Rows<RowKey>,
    /// One less than in the list, whose first row is the start of the channel.
    lines: Vec<Row>,
    parsed: HashMap<RowKey, Parsed>,
    names: Option<Rc<dyn TextResolver>>,
    progress: Progress,
    /// Not scrolled to its place yet, since the channel was opened.
    opening: bool,
    /// A message to go to, once it is in memory.
    wanted: Option<Wanted>,
    marked: Option<(Snowflake, Task<()>)>,
    /// Of the list, measured just before its rows are drawn.
    width: f32,
    /// First and last rows of the last drawing. The list itself does not tell
    /// which rows it shows when it is held at its end.
    drawn: Option<(usize, usize)>,
    /// Messages of the last drawing that are in view, only where they are translated as they
    /// come: rows are also made a little further, and the list does not tell them apart.
    in_view: Vec<Snowflake>,
    /// What the core was told about the end of the list.
    at_end: Option<bool>,
    /// Whether the core knows, and since which move: it forgets at the next one.
    told: bool,
    moves: u64,
    /// The line of the new messages has been on screen, or was dismissed.
    unread_seen: bool,
    choices: HashMap<Snowflake, Vec<u32>>,
    /// The list has the keyboard, on this message.
    cursor: Option<Snowflake>,
    focus: FocusHandle,
    /// Messages of blocked people the user wanted to see.
    unfolded: HashSet<Snowflake>,
    wanted_chat: ChatSettings,
    /// How the past of messages is shown, which changes their height.
    past: (EditsShown, bool),
    /// What the heights were measured with.
    measured: Option<(Metrics, crate::i18n::Lang, f32)>,
    _subscriptions: [Subscription; 4],
    _translated: Option<Subscription>,
    _transcribed: Option<Subscription>,
}

fn past(state: &State) -> (EditsShown, bool) {
    (state.settings.features.edits_shown, state.settings.features.deletion_on_hover)
}

impl Messages {
    pub fn new(pane: PaneId, desk: Desk, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Bottom, px(400.0));
        list.set_scroll_handler({
            let desk = desk.clone();
            move |_, _, _| desk.takes(pane)
        });
        let focus = cx.focus_handle();
        let hub = cx.hub();
        let subscriptions = [
            follow(cx, Self::changed),
            cx.subscribe(&hub, Self::decorated),
            // Buttons waiting for their application.
            cx.observe(&interactions::shared(cx), |_, _, cx| cx.notify()),
            cx.on_blur(&focus, window, |this, _, cx| {
                this.cursor = None;
                cx.notify();
            }),
        ];
        let mut this = Self {
            pane,
            desk,
            channel: None,
            rows: Rows::new(list),
            lines: Vec::new(),
            parsed: HashMap::new(),
            names: None,
            progress: Progress::default(),
            opening: true,
            wanted: None,
            marked: None,
            width: 0.0,
            drawn: None,
            in_view: Vec::new(),
            at_end: None,
            told: false,
            moves: 0,
            unread_seen: false,
            choices: HashMap::new(),
            cursor: None,
            focus,
            unfolded: HashSet::new(),
            wanted_chat: cx.core().read(|s| s.settings.chat.clone()),
            past: cx.core().read(past),
            measured: None,
            _subscriptions: subscriptions,
            _translated: translate::shared(cx).map(|t| cx.subscribe(&t, Self::translated)),
            _transcribed: crate::speech::shared(cx).map(|s| cx.subscribe(&s, Self::transcribed)),
        };
        this.refresh(cx);
        this
    }

    fn changed(&mut self, batch: &Batch, cx: &mut Context<Self>) {
        let messages = self.channel.is_some_and(|c| batch.has(Change::Messages(c)));
        let wanted = cx.core().read(|s| s.settings.chat.clone());
        if batch.has(Change::Settings) && wanted != self.wanted_chat {
            // What is hidden or shown changed: everything has to be read again.
            self.wanted_chat = wanted;
            self.parsed.clear();
            self.rows.list.remeasure();
            return self.refresh(cx);
        }
        let now = cx.core().read(past);
        if std::mem::replace(&mut self.past, now) != now {
            self.rows.list.remeasure();
            cx.notify();
        }
        if messages || batch.has(Change::Relationships) {
            self.refresh(cx);
        } else if let Some(channel) = self.channel {
            let guild = cx.core().read(|s| s.guild_of(channel));
            // With the tabs come the names of the channels.
            if batch.names(guild) || batch.connection(channel.instance) || batch.has(Change::Tabs) && self.is_short() {
                // Names and colours are read while drawing.
                cx.notify();
            }
        }
    }

    /// Whether the start of the channel may be on screen, which says its name.
    fn is_short(&self) -> bool {
        self.progress.ready && !self.progress.has_older && self.drawn.is_none_or(|(first, _)| first == 0)
    }

    /// Follows its pane, whose tab may have changed.
    pub fn relocate(&mut self, cx: &mut Context<Self>) {
        let (channel, moves) = self.place(cx);
        if channel != self.channel || moves != self.moves {
            self.refresh(cx);
        }
    }

    /// The channel of its pane, and how many times another one came there.
    fn place(&self, cx: &App) -> (Option<Key>, u64) {
        let pane = self.pane;
        cx.core().read(|s| (s.tabs().pane(pane).and_then(|p| p.active().location.channel()), s.moves(pane)))
    }

    /// Extensions wrote something on messages, or took it away.
    fn decorated(&mut self, _: Entity<Hub>, changed: &plugins::Changed, cx: &mut Context<Self>) {
        let (plugins::Changed::Shown(targets), Some(channel)) = (changed, self.channel) else { return };
        for target in targets.iter() {
            if let Target::Message(message) = target
                && message.instance == channel.instance
                && let Some(index) = self.position(message.id)
            {
                self.rows.list.remeasure_items(index..index + 1);
                cx.notify();
            }
        }
    }

    /// The translation of a message came, or went away.
    fn translated(&mut self, _: Entity<translate::Translations>, changed: &translate::Changed, cx: &mut Context<Self>) {
        match changed {
            translate::Changed::Message(channel, message) => self.redraw(*channel, *message, cx),
            translate::Changed::Packs => cx.notify(),
        }
    }

    fn transcribed(
        &mut self,
        _: Entity<crate::speech::Speech>,
        changed: &crate::speech::Changed,
        cx: &mut Context<Self>,
    ) {
        if let crate::speech::Changed::Message(channel, message) = changed {
            self.redraw(*channel, *message, cx);
        }
    }

    /// What is below a message changed, and its height with it.
    fn redraw(&mut self, channel: Key, message: Snowflake, cx: &mut Context<Self>) {
        let Some(index) = self.position(message).filter(|_| self.channel == Some(channel)) else { return };
        self.rows.list.remeasure_items(index..index + 1);
        cx.notify();
    }

    /// Goes to a message, loading it when needed.
    pub fn jump(&mut self, channel: Key, message: Snowflake, cx: &mut Context<Self>) {
        self.wanted = Some(Wanted { channel, message, asked: false });
        let (core, pane) = (cx.core().clone(), self.pane);
        cx.spawn(async move |this, cx| {
            let gone = core.go_to_message(pane, channel, message).await;
            let _ = this.update(cx, |this, cx| {
                match &mut this.wanted {
                    // Another jump replaced it meanwhile.
                    Some(w) if (w.channel, w.message) != (channel, message) => {}
                    Some(wanted) if gone.is_ok() => wanted.asked = true,
                    wanted => *wanted = None,
                }
                if let Err(e) = gone {
                    crate::overlay::toast(crate::errors::describe(&e, cx.lang()), cx);
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Back to the last message.
    pub fn show_present(&mut self, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        self.unread_seen = true;
        self.wanted = None;
        self.rows.list.scroll_to_end();
        if self.progress.has_newer {
            cx.core().load_latest(channel);
        }
        cx.notify();
    }

    /// Where the list was drawn.
    #[cfg(test)]
    pub fn viewport(&self) -> Bounds<Pixels> {
        self.rows.list.viewport_bounds()
    }

    /// Scrolls by a part of the height, from the keyboard.
    pub fn scroll(&mut self, pages: f32, cx: &mut Context<Self>) {
        self.rows.list.scroll_by(self.rows.list.viewport_bounds().size.height * pages);
        cx.notify();
    }

    /// Gives the keyboard to the list, on the last message in view.
    pub fn take_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if self.cursor.is_none() {
            let last = self.drawn.map_or(self.lines.len(), |(_, last)| last).min(self.lines.len());
            self.point(last, cx);
        }
    }

    /// Puts the cursor on a row, the first one being the start of the channel.
    fn point(&mut self, row: usize, cx: &mut Context<Self>) {
        let line = row.checked_sub(1).and_then(|i| self.lines.get(i));
        if let Some(line) = line {
            self.cursor = Some(line.item.message.id);
            self.rows.list.scroll_to_reveal_item(row);
            cx.notify();
        }
    }

    /// The keys of Discord, on the message chosen with the arrows.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let keys = &event.keystroke;
        let (alt, held) = (keys.modifiers.alt, keys.modifiers.secondary(cx) || keys.modifiers.platform);
        let place = self.cursor.and_then(|c| self.position(c));
        let last = self.lines.len();
        // What is typed says more than the key: `+` is not at the same place everywhere.
        let typed = keys.key_char.as_deref().unwrap_or(&keys.key).to_lowercase();
        let step = match keys.key.as_str() {
            "up" if !alt && !held => Some(place.map_or(last, |p| p.saturating_sub(1).max(1))),
            "down" if !alt && !held => Some(place.map_or(last, |p| (p + 1).min(last))),
            "home" => Some(1),
            "end" => Some(last),
            _ => None,
        };
        if let Some(row) = step {
            cx.stop_propagation();
            // Past the last message is the message field.
            if keys.key == "down" && place == Some(last) {
                return self.back_to_field(channel, window, cx);
            }
            return self.point(row, cx);
        }
        let Some(message) = self.cursor else { return };
        if keys.key == "tab" {
            cx.stop_propagation();
            return self.back_to_field(channel, window, cx);
        }
        let action = match keys.key.as_str() {
            "backspace" | "delete" if !held => menus::message::Quick::Delete,
            "enter" if alt => menus::message::Quick::MarkUnread,
            "enter" | "space" if !held => menus::message::Quick::Menu,
            "c" if held => menus::message::Quick::Copy,
            _ if held || alt => return,
            _ => match typed.as_str() {
                "e" => menus::message::Quick::Edit,
                "r" => menus::message::Quick::Reply,
                "+" => menus::message::Quick::React,
                "p" => menus::message::Quick::Pin,
                "f" => menus::message::Quick::Forward,
                "t" => menus::message::Quick::Thread,
                _ => return,
            },
        };
        cx.stop_propagation();
        // Where a menu goes: next to the message, on its right.
        let bounds = place.and_then(|p| self.rows.list.bounds_for_item(p));
        let at = bounds.map_or_else(|| window.mouse_position(), |b| point(b.right() - px(220.0), b.top() + px(24.0)));
        window.defer(cx, move |window, cx| menus::message::quick(channel, message, action, at, window, cx));
    }

    fn back_to_field(&self, channel: Key, window: &mut Window, cx: &mut Context<Self>) {
        window.defer(cx, move |window, cx| with_composer_of(channel, window, cx, |c, window, cx| c.focus(window, cx)));
    }

    /// Escape would first be the one of the window, which marks the channel read.
    fn release_keyboard(&mut self, _: &crate::keys::LeaveMessages, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = None;
        cx.notify();
        if let Some(channel) = self.channel {
            self.back_to_field(channel, window, cx);
        }
    }

    /// Our last message that can still be edited, for the Up key.
    pub fn last_own(&self, cx: &App) -> Option<Snowflake> {
        let me = self.channel.and_then(|c| cx.core().read(|s| s.instance(c.instance).map(|i| i.me.id)))?;
        let mine = |r: &&Row| {
            let m = &r.item.message;
            let written = matches!(m.kind, MessageKind::Default | MessageKind::Reply);
            m.author.id == me
                && written
                && m.webhook_id.is_none()
                && !m.flags.contains(MessageFlags::IS_VOICE_MESSAGE)
                && r.item.deleted_at.is_none()
                && !r.item.is_pending()
        };
        self.lines.iter().rev().find(mine).map(|r| r.item.message.id)
    }

    /// Reads the messages again.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (channel, moves) = self.place(cx);
        self.told &= moves == self.moves;
        self.moves = moves;
        if channel != self.channel {
            self.give_up();
            self.channel = channel;
            self.names = channel.map(names);
        }
        let Some(channel) = channel else { return };
        let unfolded = &self.unfolded;
        let parsed = &mut self.parsed;
        let (lines, progress) = cx.core().read(|s| {
            let (Some(window), Some(instance)) = (s.messages(channel), s.instance(channel.instance)) else {
                return Default::default();
            };
            let mut lines = rows(window, |user| instance.is_silenced(user));
            for line in &mut lines {
                line.folded &= !unfolded.contains(&line.item.message.id);
                line.button = system::call_button(s, channel, &line.item.message).is_some();
                let known = parsed.get(&line.key).is_some_and(|p| Arc::ptr_eq(&p.item, &line.item));
                if !known {
                    let message = &line.item.message;
                    let (content, forwarded) = contents(instance, message, &s.settings.chat);
                    parsed.insert(
                        line.key.clone(),
                        Parsed {
                            item: line.item.clone(),
                            content: Rc::new(content),
                            forwarded: forwarded.map(Rc::new),
                        },
                    );
                }
            }
            let drawn = lines.iter().any(|l| l.unread);
            let progress = Progress {
                ready: window.ready,
                has_older: window.has_older,
                has_newer: window.has_newer,
                loading: window.loading.all,
                failure: window.failure,
                unread_above: window.divider.filter(|d| !drawn && window.oldest().is_some_and(|o| *d < o)),
            };
            (lines, progress)
        });
        if parsed.len() > lines.len() {
            let present: HashSet<_> = lines.iter().map(|l| &l.key).collect();
            parsed.retain(|key, _| present.contains(key));
        }
        self.update(lines);
        self.progress = progress;
        self.settle(cx);
        cx.notify();
    }

    /// Its pane may show something else, and another pane this channel.
    pub fn leave(&mut self, cx: &App) {
        if self.place(cx).0 != self.channel {
            self.give_up();
        }
    }

    /// Forgets the channel that was shown, and remembers where it was.
    fn give_up(&mut self) {
        if let Some(channel) = self.channel.take() {
            let top = self.rows.list.logical_scroll_top();
            let line = top.item_ix.checked_sub(1).and_then(|i| self.lines.get(i));
            match line.filter(|_| self.at_end == Some(false)) {
                Some(line) => self.desk.scrolled(channel, line.key.clone(), top.offset_in_item),
                None => self.desk.forget_position(channel),
            }
            // Leaving before it came is giving up. One that leads elsewhere goes on.
            self.wanted.take_if(|w| w.channel == channel);
        }
        self.lines.clear();
        self.parsed.clear();
        self.unfolded.clear();
        self.choices.clear();
        self.rows.reset(Vec::new());
        self.progress = Progress::default();
        (self.opening, self.at_end, self.unread_seen, self.marked) = (true, None, false, None);
        self.cursor = None;
    }

    /// Replaces the lines without moving what is being read.
    fn update(&mut self, lines: Vec<Row>) {
        let list = &self.rows.list;
        // The first row has no height while there is more above. Holding on to it
        // would show the top of what is being added.
        if list.logical_scroll_top().item_ix == 0 && self.rows.len() > 1 {
            list.scroll_to(ListOffset { item_ix: 1, offset_in_item: px(0.0) });
        }
        let changed: Vec<_> = {
            let former: HashMap<_, _> = self.lines.iter().map(|l| (&l.key, l)).collect();
            let differs = |l: &Row| former.get(&l.key).is_some_and(|f| l.differs(f));
            lines.iter().enumerate().filter(|(_, l)| differs(l)).map(|(i, _)| i + 1).collect()
        };
        let keys = std::iter::once(RowKey::Start).chain(lines.iter().map(|l| l.key.clone())).collect();
        self.rows.update(keys);
        for index in changed {
            self.rows.list.remeasure_items(index..index + 1);
        }
        self.lines = lines;
    }

    fn position(&self, id: Snowflake) -> Option<usize> {
        self.rows.position(&RowKey::Message(id))
    }

    /// Scrolls to where the user expects to be, once there is something to show.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if !self.progress.ready {
            return;
        }
        let list = self.rows.list.clone();
        let show = |index: usize| {
            // With a little of what comes before.
            list.scroll_to(ListOffset { item_ix: index.saturating_sub(1).max(1), offset_in_item: px(0.0) });
        };
        let wanted = self.wanted.filter(|w| Some(w.channel) == self.channel);
        if let Some(Wanted { message: wanted, .. }) = wanted
            && let Some(index) = self.position(wanted)
        {
            self.wanted = None;
            self.opening = false;
            show(index);
            let timer = cx.background_executor().timer(Duration::from_secs(2));
            let unmark = cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, cx| {
                    this.marked = None;
                    cx.notify();
                });
            });
            self.marked = Some((wanted, unmark));
        } else if let Some(wanted) = wanted {
            // After a failure, it can still come when the user tries again.
            if !wanted.asked || self.progress.loading || self.progress.failure.is_some() {
                return;
            }
            // It exists no more, or never did: a read marker is not always a message.
            self.wanted = None;
            self.opening = false;
            match self.lines.iter().position(|l| l.item.message.id >= wanted.message) {
                Some(line) => show(line + 1),
                None => list.scroll_to_end(),
            }
        } else if self.opening && !self.lines.is_empty() {
            self.opening = false;
            let saved = self.channel.and_then(|c| self.desk.position(c));
            let unread = self.lines.iter().position(|l| l.unread).map(|i| i + 1);
            if let Some((key, offset)) = saved
                && let Some(index) = self.rows.position(&key)
            {
                list.scroll_to(ListOffset { item_ix: index, offset_in_item: offset });
            } else if let Some(index) = unread {
                show(index);
            }
        }
    }

    /// Looks at what the list shows now that it is laid out: it decides what to
    /// load, and whether new messages count as read.
    fn laid_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(channel), Some((first, last))) = (self.channel, self.drawn) else { return };
        let list = &self.rows.list;
        let count = self.rows.len();
        let viewport = list.viewport_bounds();
        // Held at its end, the list has no row on top.
        let at_bottom = list.logical_scroll_top().item_ix >= count
            || last + 1 >= count
                && list.bounds_for_item(count - 1).is_some_and(|b| b.bottom() <= viewport.bottom() + px(1.0));
        let at_end = at_bottom && !self.progress.has_newer && self.progress.ready;
        let core = cx.core().clone();
        // Another tab was just chosen: what is drawn says nothing of the place it shows.
        if self.place(cx) != (self.channel, self.moves) {
            return;
        }
        // Open twice, a channel follows the pane in use, even if it is only scrolled:
        // both would pull it their way.
        let pane = self.pane;
        let shows = |p: &&turbocord_core::Pane| p.active().location.channel() == Some(channel);
        let there: Vec<_> = core.read(|s| s.laid_out().filter(shows).map(|p| p.id).collect());
        let mine = self.desk.leads(pane, &there);
        if crate::speech::is_automatic(cx) {
            let messages = self.in_view.clone();
            window.defer(cx, move |_, cx| crate::speech::on_screen(channel, &messages, cx));
        }
        if let Some(translations) = translate::shared(cx)
            && translations.read(cx).follows(pane, channel)
        {
            let messages = std::mem::take(&mut self.in_view);
            window.defer(cx, move |_, cx| {
                translations.update(cx, |t, cx| t.on_screen(pane, channel, messages, cx));
            });
        }
        let failed = self.progress.failure.is_some();
        let idle = mine && !self.progress.loading && !failed && self.progress.ready && !self.opening;
        if idle && self.progress.has_older && first <= MARGIN {
            core.load_older(channel);
        }
        if idle && self.progress.has_newer && last + MARGIN >= count {
            core.load_newer(channel);
        }
        if !self.unread_seen && self.lines.iter().position(|l| l.unread).is_some_and(|line| line + 1 >= first) {
            self.unread_seen = true;
            self.notify_later(window, cx);
        }
        if !self.told || self.at_end != Some(at_end) {
            self.told = true;
            core.view(|v| v.set_at_bottom(pane, at_end));
        }
        if self.at_end != Some(at_end) {
            self.at_end = Some(at_end);
            self.notify_later(window, cx);
        }
    }

    /// While drawing, a view cannot ask to be drawn again.
    fn notify_later(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.defer(cx, move |_, cx| _ = this.update(cx, |_, cx| cx.notify()));
    }

    fn row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(channel) = self.channel else { return div().into_any_element() };
        self.drawn = Some(self.drawn.map_or((index, index), |(a, b)| (a.min(index), b.max(index))));
        let Some(line) = index.checked_sub(1).map(|i| self.lines.get(i)) else { return self.start(channel, cx) };
        let (Some(line), Some(names)) = (line, &self.names) else { return div().into_any_element() };
        let Some(parsed) = self.parsed.get(&line.key) else { return div().into_any_element() };
        let id = line.item.message.id;
        let lang = cx.lang();
        let day = line.day.map(|day| date_divider(format::date(lang, day), cx));
        let unread = line.unread.then(|| new_messages_divider(cx));
        let row = if line.folded {
            self.folded(id, line.item.message.author.id, cx)
        } else {
            let this = cx.weak_entity();
            let multiple = line.item.message.poll.as_ref().is_some_and(|p| p.allow_multiselect);
            line.render(
                &Around {
                    channel,
                    names,
                    content: &parsed.content,
                    forwarded: parsed.forwarded.as_ref(),
                    width: self.width,
                    marked: self.marked.as_ref().is_some_and(|(m, _)| *m == id),
                    focused: self.cursor == Some(id),
                    choices: self.choices.get(&id).map_or(&[], Vec::as_slice),
                    on_choice: Rc::new(move |answer, cx| {
                        let _ = this.update(cx, |this, cx| {
                            choose(this.choices.entry(id).or_default(), answer, multiple);
                            cx.notify();
                        });
                    }),
                },
                cx,
            )
        };
        let last = index + 1 == self.rows.len();
        // Only what is in view gets a place.
        let wanted =
            crate::speech::is_automatic(cx) || translate::shared(cx).is_some_and(|t| t.read(cx).is_automatic(channel));
        let watched = wanted.then(|| {
            let this = cx.entity();
            let seen = move |_, _: &mut Window, cx: &mut App| this.update(cx, |this, _| this.in_view.push(id));
            canvas(seen, |_, (), _, _| ()).absolute().size_0()
        });
        div()
            .w_full()
            .children(watched)
            .when(last, |d| d.pb(px(cx.ui().metrics().gap)))
            .children(day)
            .children(unread)
            .child(row)
            .into_any_element()
    }

    /// The first row: the beginning of the channel, or nothing when there is more.
    fn start(&self, channel: Key, cx: &App) -> AnyElement {
        if self.progress.has_older || !self.progress.ready {
            return div().into_any_element();
        }
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let (name, kind) =
            cx.core().read(|s| (s.channel_name(channel), s.channel(channel).map(|c| c.kind).unwrap_or_default()));
        let (glyph, title, detail) = match kind {
            ChannelKind::Dm => (Glyph::Person, name.clone(), t::welcome_dm(lang, name)),
            ChannelKind::GroupDm => (Glyph::Members, name.clone(), t::welcome_dm(lang, name)),
            kind if kind.is_thread() => (Glyph::Thread, name, t::WELCOME_THREAD.get(lang).to_owned()),
            _ => (Glyph::Text, t::welcome(lang, name), t::WELCOME_DETAIL.get(lang).to_owned()),
        };
        let side = m.icon * 2.6;
        div()
            .flex()
            .flex_col()
            .w_full()
            .px(px(m.padding))
            .pt(px(m.padding * 1.5))
            .pb(px(m.gap))
            .gap(px(m.gap))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(side))
                    .rounded(cx.ui().radius(side * 0.32))
                    .bg(color(ColorRole::SECONDARY_CONTAINER))
                    .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                    .child(icon(glyph, px(side * 0.55))),
            )
            .child(div().type_scale(Type::Headline).child(title))
            .child(div().type_scale(Type::Body).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(detail))
            .into_any_element()
    }

    fn folded(&self, id: Snowflake, author: Snowflake, cx: &Context<Self>) -> AnyElement {
        let m = cx.ui().metrics();
        let blocked = self.channel.is_some_and(|channel| {
            cx.core().read(|s| s.instance(channel.instance).is_some_and(|i| i.is_blocked(author)))
        });
        let text = if blocked { t::BLOCKED } else { people::IGNORED_ONE };
        div()
            .id(("folded", id.0))
            .debug_selector(move || format!("folded-{id}"))
            .role(Role::Button)
            .flex()
            .items_center()
            .gap(px(m.gap))
            .pt(px(m.group_gap))
            .px(px(m.padding))
            .type_scale(Type::Small)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .cursor_pointer()
            .child(icon(Glyph::VisibilityOff, px(m.icon_small)))
            .child(cx.t(text))
            .child(div().text_color(color(ColorRole::PRIMARY)).child(cx.t(t::SHOW)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.unfolded.insert(id);
                this.refresh(cx);
            }))
            .into_any_element()
    }

    /// "12 new messages since …", when they start above what is on screen.
    fn unread_bar(&self, channel: Key, cx: &Context<Self>) -> Option<AnyElement> {
        if self.unread_seen || self.opening {
            return None;
        }
        let lang = cx.lang();
        let first = self.lines.iter().position(|l| l.unread);
        let (target, count, since) = match (first, self.progress.unread_above) {
            (Some(i), _) => (self.lines[i].item.message.id, self.lines.len() - i, self.lines[i].at),
            // Only their beginning is known.
            (None, Some(read)) => (read, self.lines.len(), read.timestamp_ms()),
            (None, None) => return None,
        };
        let more = if first.is_none() { "+" } else { "" };
        let count = crate::i18n::chat::new_messages(lang, count as u64).replacen(' ', &format!("{more} "), 1);
        let text = t::new_since(lang, count, format::date(lang, format::local(since).date()));
        let m = cx.ui().metrics();
        Some(
            pill("unread-bar", ColorRole::PRIMARY, ColorRole::ON_PRIMARY)
                .top(px(m.gap))
                .child(div().id("go").flex().items_center().gap(px(m.gap)).cursor_pointer().child(text).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.unread_seen = true;
                        this.jump(channel, target, cx);
                    }),
                ))
                .child(
                    div()
                        .id("read")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(cx.t(t::MARK_READ))
                        .child(icon(Glyph::MarkRead, px(m.icon_small)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.unread_seen = true;
                            cx.core().mark_read(channel);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    /// The way back, when the end is not on screen.
    fn present_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.at_end != Some(false) || !self.progress.ready {
            return None;
        }
        let m = cx.ui().metrics();
        let back = cx.listener(|this, _: &ClickEvent, _, cx| this.show_present(cx));
        if !self.progress.has_newer {
            return Some(
                div()
                    .absolute()
                    .right(px(m.padding * 1.5))
                    .bottom(px(m.gap))
                    .child(
                        turbocord_ui::base::IconBtn::new("present", Glyph::ArrowDown, cx.t(t::TO_PRESENT))
                            .tone(turbocord_ui::base::Tone::Tonal)
                            .on_click(back),
                    )
                    .into_any_element(),
            );
        }
        Some(
            pill("present-bar", ColorRole::INVERSE_SURFACE, ColorRole::INVERSE_ON_SURFACE)
                .bottom(px(m.gap))
                .child(cx.t(t::OLDER))
                .child(
                    div()
                        .id("present")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(ColorRole::INVERSE_PRIMARY))
                        .child(cx.t(t::TO_PRESENT))
                        .child(icon(Glyph::ArrowDown, px(m.icon_small)))
                        .on_click(back),
                )
                .into_any_element(),
        )
    }
}

/// A bar floating over the messages, at the top or at the bottom.
fn pill(id: &'static str, container: ColorRole, content: ColorRole) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .absolute()
        .left(px(16.0))
        .right(px(16.0))
        .flex()
        .justify_between()
        .items_center()
        .gap(px(12.0))
        .px(px(14.0))
        .py(px(5.0))
        .rounded_full()
        .shadow_md()
        .bg(color(container))
        .text_color(color(content))
        .type_scale(Type::Small)
}

/// Ticks an answer, or unticks it. A poll with one answer changes it.
fn choose(chosen: &mut Vec<u32>, answer: u32, multiple: bool) {
    match chosen.iter().position(|a| *a == answer) {
        Some(i) => _ = chosen.remove(i),
        None => {
            if !multiple {
                chosen.clear();
            }
            chosen.push(answer);
        }
    }
}

impl Render for Messages {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let signature = (*cx.ui().metrics(), cx.lang(), cx.ui().theme().font_size);
        if self.measured.as_ref() != Some(&signature) {
            if self.measured.is_some() {
                self.rows.list.remeasure();
            }
            self.measured = Some(signature);
        }
        let area = div()
            // Only once a message is chosen: after a mere click, letters go to the field.
            .when(self.cursor.is_some(), |d| d.key_context(crate::keys::MESSAGES))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(Self::release_keyboard))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE));
        let Some(channel) = self.channel else { return area };
        if self.lines.is_empty() && !self.progress.ready {
            let Some(failure) = self.progress.failure else {
                let skeletons = message_skeletons(12, cx);
                return area.child(div().flex_1()).child(skeletons);
            };
            let forbidden = failure == LoadFailure::Forbidden;
            let text = if forbidden { t::CANNOT_READ } else { t::CANNOT_LOAD };
            let glyph = if forbidden { Glyph::Lock } else { Glyph::CloudOff };
            let retry = button("retry", cx.t(common::RETRY), Emphasis::Tonal, cx)
                .on_click(move |_, _, cx| cx.core().retry_load(channel));
            return area.child(EmptyState::new(glyph, cx.t(text)).action(retry));
        }
        self.drawn = None;
        self.in_view.clear();
        let this = cx.entity();
        let watch =
            canvas(move |_, window, cx| this.update(cx, |this, cx| this.laid_out(window, cx)), |_, (), _, _| ());
        let this = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| this.update(cx, |this, _| this.width = bounds.size.width.into()),
            |_, (), _, _| (),
        );
        let list = list(self.rows.list.clone(), cx.processor(|this, i: usize, _, cx| this.row(i, cx))).size_full();
        // Something failed to load: the rest can still be read.
        let failed = self.progress.failure.map(|_| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .py(px(4.0))
                .bg(tint(ColorRole::ERROR, 0.12))
                .type_scale(Type::Small)
                .child(cx.t(t::CANNOT_LOAD))
                .child(
                    button("retry", cx.t(common::RETRY), Emphasis::Text, cx)
                        .on_click(move |_, _, cx| cx.core().retry_load(channel)),
                )
        });
        area.children(failed)
            .child(div().relative().flex_1().min_h_0().w_full().child(measure.absolute().size_full()).child(list))
            // After the list, whose layout it reads.
            .child(watch.absolute().size_0())
            .children(self.unread_bar(channel, cx))
            .children(self.present_bar(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::choose;

    #[test]
    fn ticking_answers() {
        let mut chosen = Vec::new();
        for (answer, multiple, expected) in
            [(1, false, vec![1]), (2, false, vec![2]), (3, true, vec![2, 3]), (2, true, vec![3]), (3, true, vec![])]
        {
            choose(&mut chosen, answer, multiple);
            assert_eq!(chosen, expected);
        }
    }
}
