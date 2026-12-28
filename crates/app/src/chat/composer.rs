//! The message field.

use super::{
    Messages,
    uploads::{MAX_FILES, Pending},
};
use crate::{
    bridge::{Batch, follow},
    format,
    i18n::{Lang, Translate, chat as t},
    images,
    keys::{self, CancelMode, EditLast, PasteFiles},
    menus, popups,
    shared::{AppExt, act},
};
use gpui_kit::{
    base::input::{InputEvent, TextareaState},
    prelude::*,
    *,
};
use std::{path::PathBuf, time::Duration};
use turbocord_core::{Change, Key, Outgoing, Snowflake, State, clock, composer::to_wire, state::Connection};
use turbocord_model::{ChannelKind, Permissions};
use turbocord_ui::{
    UiExt,
    channels::Typist,
    composer::{Composer as Field, ComposerButton, ComposerMode},
};

#[derive(Clone, PartialEq, Debug, Default)]
enum Mode {
    #[default]
    Write,
    Reply(Snowflake),
    Edit(Snowflake),
}

/// What was being prepared in a channel that is no longer on screen.
struct Parked {
    channel: Key,
    reply: Option<Snowflake>,
    files: Vec<Pending>,
}

pub struct Composer {
    messages: Entity<Messages>,
    channel: Option<Key>,
    input: Entity<TextareaState>,
    mode: Mode,
    files: Vec<Pending>,
    parked: Vec<Parked>,
    /// Names written in the text, with what stands for them in the message.
    names: Vec<(String, String)>,
    placeholder: SharedString,
    height: Pixels,
    /// Counts the seconds of the slow mode, only while there are some.
    countdown: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// What can be done here, read from the state for each drawing.
struct Situation {
    blocked: Option<SharedString>,
    /// Milliseconds before the next message.
    wait: u64,
    slow: Option<SharedString>,
    typists: Vec<Typist>,
    sentence: SharedString,
    can_attach: bool,
    message_limit: usize,
    upload_limit: Option<u64>,
}

fn blocked(state: &State, channel: Key, lang: Lang) -> Option<SharedString> {
    let instance = state.instance(channel.instance)?;
    if instance.connection == Connection::LoggedOut {
        return Some(t::BLOCKED_LOGGED_OUT.get(lang).into());
    }
    let info = instance.channel(channel.id)?;
    if info.kind == ChannelKind::Dm && instance.recipients(info).any(|u| instance.is_blocked(u.id)) {
        return Some(t::BLOCKED_USER.get(lang).into());
    }
    let permissions = instance.permissions(channel.id);
    if let Some(guild) = instance.guild_of(channel.id) {
        let me = guild.members.get(&instance.me.id);
        let until = me.and_then(|m| m.communication_disabled_until.as_deref()).and_then(clock::parse_iso);
        if let Some(until) = until.filter(|u| *u > clock::now_ms())
            && !permissions.contains(Permissions::ADMINISTRATOR)
        {
            return Some(t::blocked_timeout(lang, format::full(lang, &format::local(until))).into());
        }
    }
    if info.thread_metadata.as_ref().is_some_and(|m| m.locked) && !permissions.contains(Permissions::MANAGE_THREADS) {
        return Some(t::BLOCKED_ARCHIVED.get(lang).into());
    }
    (!permissions.contains(Permissions::SEND_MESSAGES)).then(|| t::BLOCKED_PERMISSION.get(lang).into())
}

/// "Ana and Bob are typing…"
fn sentence(names: &[&str], lang: Lang) -> SharedString {
    match names {
        [] => SharedString::default(),
        [a] => t::typing_one(lang, a).into(),
        [a, b] => t::typing_two(lang, a, b).into(),
        [a, b, c] => t::typing_three(lang, a, b, c).into(),
        _ => t::TYPING_MANY.get(lang).into(),
    }
}

fn situation(state: &State, channel: Key, lang: Lang) -> Situation {
    let instance = state.instance(channel.instance);
    let guild = state.guild_of(channel).map(|g| g.id);
    let people = state.typing(channel).filter_map(|key| {
        let instance = instance.filter(|i| !i.is_blocked(key.id))?;
        let user = state.user(key)?;
        Some(Typist {
            name: state.display_name(channel, user).to_owned().into(),
            avatar: images::member_avatar(instance, guild, user, 16.0),
        })
    });
    let typists: Vec<_> = people.collect();
    let names: Vec<_> = typists.iter().map(|p| p.name.as_ref()).collect();
    let slow = state.slow_mode(channel);
    let wait = slow.map_or(0, |s| s.until.saturating_sub(clock::now_ms()));
    let slow = slow.map(|s| match wait {
        0 => t::slow_mode(lang, format::duration(u64::from(s.interval))).into(),
        wait => t::slow_wait(lang, format::duration(wait.div_ceil(1000))).into(),
    });
    Situation {
        blocked: blocked(state, channel, lang),
        wait,
        slow,
        sentence: sentence(&names, lang),
        typists,
        can_attach: state.permissions(channel).contains(Permissions::ATTACH_FILES),
        message_limit: state.message_limit(channel.instance),
        upload_limit: state.upload_limit(channel),
    }
}

impl Composer {
    pub fn new(messages: Entity<Messages>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 10).submit_on_enter(true));
        let subscriptions = vec![
            follow(cx, Self::changed),
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                InputEvent::Change => this.written(cx),
                _ => {}
            }),
        ];
        let m = cx.ui().metrics();
        let height = px(m.composer_height + 20.0 * m.text_scale);
        Self {
            messages,
            channel: None,
            input,
            mode: Mode::Write,
            files: Vec::new(),
            parked: Vec::new(),
            names: Vec::new(),
            placeholder: SharedString::default(),
            height,
            countdown: None,
            _subscriptions: subscriptions,
        }
    }

    /// What it needs, measured the last time it was drawn.
    pub fn height(&self) -> Pixels {
        self.height
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn changed(&mut self, batch: &Batch, cx: &mut Context<Self>) {
        let mine = self.channel.is_some_and(|c| {
            batch.has(Change::Typing(c))
                || batch.has(Change::Messages(c))
                || batch.connection(c.instance)
                || batch.any(|x| matches!(x, Change::Channels(g) | Change::Guild(g) if g.instance == c.instance))
        });
        if mine || batch.has(Change::Tabs) || batch.has(Change::Relationships) {
            cx.notify();
        }
    }

    /// Changes channel: the text is a draft there, the rest waits here.
    fn move_to(&mut self, channel: Option<Key>, window: &mut Window, cx: &mut Context<Self>) {
        if self.channel == channel {
            return;
        }
        if let Some(former) = self.channel {
            let reply = if let Mode::Reply(id) = self.mode { Some(id) } else { None };
            let files = std::mem::take(&mut self.files);
            if reply.is_some() || !files.is_empty() {
                self.parked.push(Parked { channel: former, reply, files });
            }
        }
        self.channel = channel;
        (self.mode, self.names, self.countdown) = (Mode::Write, Vec::new(), None);
        if let Some(i) = self.parked.iter().position(|p| Some(p.channel) == channel) {
            let parked = self.parked.remove(i);
            self.files = parked.files;
            self.mode = parked.reply.map_or(Mode::Write, Mode::Reply);
        }
        self.restore_draft(window, cx);
    }

    fn restore_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.channel.and_then(|c| cx.core().read(|s| s.draft(c).map(str::to_owned))).unwrap_or_default();
        self.set_text(draft, window, cx);
    }

    fn set_text(&self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    fn written(&mut self, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let text = self.input.read(cx).value();
        if !matches!(self.mode, Mode::Edit(_)) {
            cx.core().set_draft(channel, text.to_string());
            if !text.trim().is_empty() {
                cx.core().typing(channel);
            }
        }
        cx.notify();
    }

    /// Writes a name that stands for someone or something, such as a mention.
    pub fn insert_name(&mut self, label: String, wire: String, window: &mut Window, cx: &mut Context<Self>) {
        self.insert(&format!("{label} "), window, cx);
        self.names.push((label, wire));
    }

    /// Writes at the cursor.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.insert(text.to_owned(), window, cx);
            input.focus(window, cx);
        });
        self.written(cx);
    }

    // ---- Answering and editing ----

    pub fn reply(&mut self, message: Snowflake, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.mode, Mode::Edit(_)) {
            self.restore_draft(window, cx);
        }
        self.mode = Mode::Reply(message);
        self.focus(window, cx);
        cx.notify();
    }

    pub fn edit(&mut self, message: Snowflake, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let Some(text) = cx.core().read(|s| s.message(channel, message).map(|i| i.message.content.clone())) else {
            return;
        };
        self.mode = Mode::Edit(message);
        self.set_text(text, window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(std::mem::take(&mut self.mode), Mode::Edit(_)) {
            self.restore_draft(window, cx);
        }
        cx.notify();
    }

    // ---- Files ----

    /// Asks which files to attach.
    pub fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = this.update(cx, |this, cx| this.attach(&paths, cx));
            }
        })
        .detach();
    }

    pub fn attach(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.add(paths.iter().filter_map(|p| Pending::file(p)), cx);
    }

    fn add(&mut self, files: impl Iterator<Item = Pending>, cx: &mut Context<Self>) {
        let allowed =
            self.channel.is_some_and(|c| cx.core().read(|s| s.permissions(c).contains(Permissions::ATTACH_FILES)));
        if allowed && !matches!(self.mode, Mode::Edit(_)) {
            let room = MAX_FILES.saturating_sub(self.files.len());
            self.files.extend(files.take(room));
            cx.notify();
        }
    }

    /// Files and pictures of the clipboard. Text is left to the field.
    fn paste(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(clipboard) = cx.read_from_clipboard() else { return false };
        let mut files = Vec::new();
        let has_text = clipboard.text().is_some_and(|t| !t.trim().is_empty());
        for entry in clipboard.into_entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    files.extend(paths.paths().iter().filter_map(|p| Pending::file(p)));
                }
                // Office suites copy a picture of their text along with it.
                ClipboardEntry::Image(image) if !has_text => files.extend(Pending::pasted(image)),
                _ => {}
            }
        }
        let found = !files.is_empty();
        if found {
            self.add(files.into_iter(), cx);
        }
        found
    }

    // ---- Sending ----

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let text = to_wire(self.input.read(cx).value().trim(), &self.names);
        let lang = cx.lang();
        let now = cx.core().read(|s| situation(s, channel, lang));
        if let Mode::Edit(message) = self.mode {
            if text.is_empty() {
                menus::message::ask_delete(channel, message, window, cx);
            } else if text.chars().count() <= now.message_limit {
                act(cx, |core| async move { core.edit_message(channel, message, &text).await });
                self.cancel(window, cx);
            }
            return;
        }
        if !self.can_send(&now, &text) {
            return;
        }
        if self.files.is_empty() && crate::plugins::run_command(&text, channel, cx) {
            self.cancel(window, cx);
            return self.set_text(String::new(), window, cx);
        }
        let outgoing = Outgoing {
            content: text,
            reply_to: if let Mode::Reply(id) = self.mode { Some((id, true)) } else { None },
            files: std::mem::take(&mut self.files).into_iter().map(|f| f.upload).collect(),
            ..Default::default()
        };
        self.mode = Mode::Write;
        self.names.clear();
        self.set_text(String::new(), window, cx);
        let core = cx.core().clone();
        // What becomes of it shows on the message itself.
        cx.spawn(async move |_, _| _ = core.send(channel, outgoing).await).detach();
        self.messages.update(cx, |m, cx| m.show_present(cx));
        cx.notify();
    }

    fn can_send(&self, now: &Situation, text: &str) -> bool {
        now.blocked.is_none()
            && now.wait == 0
            && (!text.trim().is_empty() || !self.files.is_empty())
            && text.chars().count() <= now.message_limit
            && !self.files.iter().any(|f| f.is_too_big(now.upload_limit))
    }

    pub fn pick_emoji(&mut self, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let at = at.unwrap_or_else(|| {
            let size = window.bounds().size;
            point(size.width - px(24.0), size.height - self.height)
        });
        let this = cx.weak_entity();
        popups::emoji::pick(channel, at, window, cx, move |text, window, cx| {
            let _ = this.update(cx, |this, cx| this.insert(&text, window, cx));
        });
    }

    /// Draws again when a second of the slow mode has passed.
    fn count_down(&mut self, wait: u64, cx: &mut Context<Self>) {
        if wait == 0 {
            self.countdown = None;
        } else if self.countdown.is_none() {
            let next = Duration::from_millis((wait - 1) % 1000 + 1);
            let timer = cx.background_executor().timer(next);
            self.countdown = Some(cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, cx| {
                    this.countdown = None;
                    cx.notify();
                });
            }));
        }
    }

    fn field(&mut self, channel: Key, cx: &mut Context<Self>) -> Field {
        let lang = cx.lang();
        let now = cx.core().read(|s| situation(s, channel, lang));
        self.count_down(now.wait, cx);
        let text = self.input.read(cx).value();
        let editing = matches!(self.mode, Mode::Edit(_));
        let mode = match self.mode {
            Mode::Write => None,
            Mode::Edit(_) => Some(ComposerMode::Edit),
            Mode::Reply(id) => {
                let name = cx.core().read(|s| {
                    let item = s.message(channel, id)?;
                    Some(super::message::author(s, channel, &item.message, 16.0).name)
                });
                Some(ComposerMode::Reply(name.unwrap_or_default()))
            }
        };
        let left = now.message_limit as i64 - text.chars().count() as i64;
        // The length matters only near the limit, as in Discord.
        let notice = if left < 200 { Some(left.to_string().into()) } else { now.slow.clone() };
        // GIFs and stickers join these once there is something to choose them with.
        let mut buttons = vec![ComposerButton::Emoji];
        if now.can_attach && !editing {
            buttons.insert(0, ComposerButton::Attach);
        }
        let can_send = if editing { left >= 0 } else { self.can_send(&now, &text) };
        Field::new("composer", &self.input)
            .buttons(buttons)
            .mode(mode)
            .uploads(self.files.iter().map(|f| f.card(now.upload_limit, lang)).collect())
            .blocked(now.blocked)
            .can_send(can_send)
            .notice(notice)
            .typing(now.typists, now.sentence)
            .on_send(cx.listener(|this, _, window, cx| this.send(window, cx)))
            .on_cancel(cx.listener(|this, _, window, cx| this.cancel(window, cx)))
            .on_remove_upload({
                let this = cx.weak_entity();
                move |i, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if i < this.files.len() {
                            this.files.remove(i);
                        }
                        cx.notify();
                    });
                }
            })
            .on_button({
                let this = cx.weak_entity();
                move |button, e, window, cx| {
                    let at = e.position();
                    let _ = this.update(cx, |this, cx| match button {
                        ComposerButton::Attach => this.browse(window, cx),
                        ComposerButton::Emoji => this.pick_emoji(Some(at), window, cx),
                        ComposerButton::Gif | ComposerButton::Sticker => {}
                    });
                }
            })
    }

    fn placeholder(&mut self, channel: Key, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let text: SharedString = cx.core().read(|s| {
            let name = s.channel_name(channel);
            match s.channel(channel).map(|c| c.kind) {
                Some(kind) if kind.is_dm() => t::placeholder_dm(lang, name),
                Some(kind) if kind.is_thread() => t::placeholder_thread(lang, name),
                _ => t::placeholder(lang, name),
            }
            .into()
        });
        if self.placeholder != text {
            self.placeholder = text.clone();
            self.input.update(cx, |input, cx| input.set_placeholder(text, window, cx));
        }
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let channel = cx.core().read(|s| s.tabs().active().location.channel());
        self.move_to(channel, window, cx);
        let Some(channel) = channel else { return div() };
        self.placeholder(channel, window, cx);
        let field = self.field(channel, cx);
        let this = cx.weak_entity();
        let known = self.height;
        let measure = canvas(
            move |bounds, window, cx| {
                let height = bounds.size.height.ceil();
                if height != known {
                    // The shell gives this view its height: it has to be drawn again.
                    window.defer(cx, move |_, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.height = height;
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| (),
        );
        // Out of the flow, to be as tall as it wants.
        div().relative().size_full().child(
            div()
                .key_context(keys::COMPOSER)
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .on_action(cx.listener(|this, _: &EditLast, window, cx| {
                    let empty = this.mode == Mode::Write && this.input.read(cx).value().is_empty();
                    match this.messages.read(cx).last_own(cx).filter(|_| empty) {
                        Some(message) => this.edit(message, window, cx),
                        None => cx.propagate(),
                    }
                }))
                .on_action(cx.listener(|this, _: &PasteFiles, _, cx| {
                    if !this.paste(cx) {
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &CancelMode, window, cx| {
                    if this.mode == Mode::Write {
                        // On to the window: a pop-up to close, a channel to mark as read.
                        window.dispatch_action(Box::new(keys::Escape), cx);
                    } else {
                        this.cancel(window, cx);
                    }
                }))
                .child(field)
                .child(measure.absolute().size_full()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Lang, sentence, t};

    #[test]
    fn who_is_typing() {
        let say = |names: &[&str]| sentence(names, Lang::English).to_string();
        assert_eq!(say(&[]), "");
        assert_eq!(say(&["Ana"]), "Ana is typing…");
        assert_eq!(say(&["Ana", "Bob"]), "Ana and Bob are typing…");
        assert_eq!(say(&["Ana", "Bob", "Zoé"]), "Ana, Bob and Zoé are typing…");
        assert_eq!(say(&["a", "b", "c", "d"]), t::TYPING_MANY.en);
        assert_eq!(sentence(&["Ana", "Bob"], Lang::French), "Ana et Bob écrivent…");
    }
}
