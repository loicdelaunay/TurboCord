//! The message field of a pane.

use super::{
    Desk, Messages,
    command::{Closed, CommandLine},
    complete::{Insert, Suggestions, suggest},
    recorder::{Recording, Wish},
    slash::Slash,
    uploads::{MAX_FILES, Pending},
};
use crate::{
    bridge::{Batch, follow},
    clipboard, dialogs, errors, format,
    i18n::{Lang, Translate, chat as t, compose, languages, lighten as l, translate as tr},
    images,
    keys::{self, CancelMode, Complete, EditLast, FocusMessages, MoveDown, PasteFiles},
    lighten, menus, overlay,
    popups::expressions,
    settings,
    shared::{AppExt, act_and_say, with_window},
    shell::{with_composer_of, with_composers},
    translate,
};
use gpui_kit::{
    base::input::{InputEvent, TextareaState},
    prelude::*,
    *,
};
use std::{path::PathBuf, rc::Rc, time::Duration};
use turbocord_core::{
    Change, Key, Outgoing, PaneId, Snowflake, State, Unfinished, clock,
    composer::{emoticons, expand_command, silent, to_wire},
    gif::GifItem,
    markup,
    split::{Part, split},
    state::{Connection, Waiting},
};
use turbocord_model::{ChannelKind, Permissions};
use turbocord_translate::{Failure, Language};
use turbocord_ui::{
    Label, UiExt,
    channels::Typist,
    composer::{Composer as Field, ComposerButton, ComposerMode},
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

#[derive(Clone, PartialEq, Debug, Default)]
enum Mode {
    #[default]
    Write,
    Reply(Snowflake),
    Edit(Snowflake),
}

/// Past this many messages, a long text is only offered as a file.
const MAX_PARTS: usize = 10;

/// A text over the limit, as the messages it would make.
struct Cut {
    /// As it was written.
    text: String,
    limit: usize,
    /// As it leaves.
    whole: String,
    silent: bool,
    parts: Vec<Part>,
}

impl Cut {
    fn new(text: &str, limit: usize, faces: bool) -> Self {
        let (whole, silent) = as_sent(text, faces);
        let whole = expand_command(&whole).unwrap_or(whole);
        let parts = split(&whole, limit);
        Self { text: text.to_owned(), limit, whole, silent, parts }
    }

    fn is_offered(&self) -> bool {
        (2..=MAX_PARTS).contains(&self.parts.len())
    }

    /// What to write again from one of the messages on.
    fn onwards(&self, next: usize) -> Option<String> {
        let left = self.parts.get(next)?.onwards(&self.whole);
        Some(if self.silent { format!("@silent {left}") } else { left })
    }
}

/// A text without `@silent`, which is told apart, and with its emoticons as emoji.
fn as_sent(text: &str, faces: bool) -> (String, bool) {
    let quiet = silent(text);
    let text = quiet.unwrap_or(text);
    (if faces { emoticons(text) } else { text.to_owned() }, quiet.is_some())
}

/// What becomes of the text once its translation is asked for. Nothing leaves by itself:
/// it only changes what is in the field.
enum Translating {
    Working {
        to: Language,
        _task: Task<()>,
    },
    /// Until the text changes: what was there before, and what replaced it, as they leave.
    Done {
        to: Language,
        before: String,
        after: String,
    },
    Failed(Failure),
}

pub struct Composer {
    pane: PaneId,
    desk: Desk,
    messages: Entity<Messages>,
    channel: Option<Key>,
    input: Entity<TextareaState>,
    mode: Mode,
    /// Whether the person answered is notified.
    ping: bool,
    files: Vec<Pending>,
    suggestions: Option<Suggestions>,
    /// A command being filled, instead of the text.
    command: Option<(Entity<CommandLine>, [Subscription; 2])>,
    /// A voice message being recorded, instead of the text.
    recording: Option<(Entity<Recording>, [Subscription; 2])>,
    /// Commands are being asked, for a channel.
    asking: Option<Key>,
    /// Names written in the text, with what stands for them in the message.
    names: Vec<(String, String)>,
    translating: Option<Translating>,
    placeholder: SharedString,
    height: Pixels,
    /// Where it was drawn, for what opens next to it.
    bounds: Bounds<Pixels>,
    /// Too narrow for every button.
    tight: bool,
    /// Of the text as it was last drawn, when it is too long.
    cut: Option<Cut>,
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
    /// Voice messages are allowed.
    can_record: bool,
    message_limit: usize,
    upload_limit: Option<u64>,
    /// A long text may leave as several messages.
    splits: bool,
    /// Whether the others see that we are typing, where a button tells it.
    typing_button: Option<bool>,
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
    if info.is_request() {
        return Some(crate::i18n::people::ACCEPT_FIRST.get(lang).into());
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
    if let Some(waiting) = state.guild_of(channel).and_then(|guild| state.waiting(guild)) {
        return Some(crate::arrival::why(&waiting, lang));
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
        let instance = instance.filter(|i| !i.is_silenced(key.id))?;
        let user = state.user(key)?;
        Some(Typist {
            name: state.display_name(channel, user).to_owned().into(),
            avatar: images::member_avatar(instance, guild, user, 16.0),
        })
    });
    let typists: Vec<_> = people.collect();
    let names: Vec<_> = typists.iter().map(|p| p.name.as_ref()).collect();
    let slow = state.slow_mode(channel);
    let features = &state.settings.features;
    // Each would wait for the one before.
    let splits = features.split_long && slow.is_none();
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
        can_record: state.permissions(channel).contains(Permissions::ATTACH_FILES | Permissions::SEND_VOICE_MESSAGES),
        message_limit: state.message_limit(channel.instance),
        upload_limit: state.upload_limit(channel),
        splits,
        typing_button: features.typing_button.then_some(state.settings.send_typing),
    }
}

impl Composer {
    pub fn new(
        pane: PaneId,
        desk: Desk,
        messages: Entity<Messages>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 10).submit_on_enter(true));
        let subscriptions = vec![
            follow(cx, Self::changed),
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => {
                    if !this.pick(None, window, cx) {
                        this.send(window, cx);
                    }
                }
                InputEvent::Change => this.written(cx),
                _ => {}
            }),
        ];
        let translations = translate::shared(cx).map(|t| cx.observe(&t, |_, _, cx| cx.notify()));
        let subscriptions: Vec<_> = subscriptions.into_iter().chain(translations).collect();
        let m = cx.ui().metrics();
        let height = px(m.composer_height + 20.0 * m.text_scale);
        Self {
            pane,
            desk,
            messages,
            channel: None,
            input,
            mode: Mode::Write,
            ping: true,
            files: Vec::new(),
            suggestions: None,
            command: None,
            recording: None,
            asking: None,
            names: Vec::new(),
            translating: None,
            placeholder: SharedString::default(),
            height,
            bounds: Bounds::default(),
            tight: false,
            cut: None,
            countdown: None,
            _subscriptions: subscriptions,
        }
    }

    /// What it needs, measured the last time it was drawn.
    pub fn height(&self) -> Pixels {
        self.height
    }

    /// The text and the number of files.
    #[cfg(test)]
    pub fn content(&self, cx: &App) -> (String, usize) {
        (self.input.read(cx).value().to_string(), self.files.len())
    }

    pub fn desk(&self) -> &Desk {
        &self.desk
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((command, _)) = &self.command {
            return command.clone().update(cx, |command, cx| command.focus(window, cx));
        }
        if let Some((recording, _)) = &self.recording {
            return recording.clone().update(cx, |recording, cx| recording.focus(window, cx));
        }
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn changed(&mut self, batch: &Batch, cx: &mut Context<Self>) {
        let mine = self.channel.is_some_and(|c| {
            batch.has(Change::Typing(c))
                || batch.has(Change::Messages(c))
                || batch.connection(c.instance)
                || batch.any(|x| matches!(x, Change::Channels(g) | Change::Guild(g) if g.instance == c.instance))
        });
        if mine || batch.has(Change::Tabs) || batch.has(Change::Relationships) || batch.has(Change::Settings) {
            cx.notify();
        }
        // People asked for while completing a name.
        let guild = self.channel.and_then(|c| cx.core().read(|s| s.guild_of(c)));
        if guild.is_some_and(|g| batch.has(Change::Members(g))) {
            if self.suggestions.as_ref().is_some_and(|s| s.people.is_some()) {
                self.complete(false, cx);
            }
            if let Some((command, _)) = &self.command {
                command.update(cx, |command, cx| command.members_changed(cx));
            }
        }
    }

    /// Gives up its channel: the text is a draft there, the rest waits for whichever
    /// pane shows it next.
    fn give_up(&mut self, cx: &mut Context<Self>) {
        if let Some(former) = self.channel.take() {
            let reply = if let Mode::Reply(id) = self.mode { Some(id) } else { None };
            self.desk.park(former, reply, std::mem::take(&mut self.files));
            // The microphone closes: nobody would see that it listens. What was said waits there.
            if let Some((recording, _)) = self.recording.take() {
                recording.update(cx, |recording, cx| recording.stop(cx));
                self.desk.keep_recording(former, recording);
            }
            // Another pane may have made its own text the draft meanwhile.
            if let Some(text) = self.desk.written(self.pane, former).filter(|t| !t.trim().is_empty()) {
                cx.core().set_draft(former, text);
            }
            self.desk.leave(self.pane);
        }
        (self.mode, self.names, self.countdown) = (Mode::Write, Vec::new(), None);
        (self.suggestions, self.command, self.translating) = (None, None, None);
    }

    /// Its pane may show something else: gives up the former channel, for another
    /// pane to show it. Then comes [`Self::arrive`].
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if self.channel != self.place(cx) {
            self.give_up(cx);
            cx.notify();
        }
    }

    /// Takes the channel of its pane, without waiting to be drawn: what is typed next
    /// is for that one.
    pub fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.place(cx), window, cx);
    }

    /// Takes over a draft that no pane has on screen any more.
    pub fn adopt_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel.filter(|_| self.mode == Mode::Write && self.command.is_none()) else { return };
        let written = !self.input.read(cx).value().trim().is_empty();
        if written || self.desk.elsewhere(self.pane, channel).is_some() {
            return;
        }
        if let Some(draft) = cx.core().read(|s| s.draft(channel).map(str::to_owned)) {
            // From now on no other pane takes it.
            self.desk.write(self.pane, channel, draft);
            self.restore_draft(window, cx);
            cx.notify();
        }
    }

    fn place(&self, cx: &App) -> Option<Key> {
        cx.core().read(|s| s.tabs().pane(self.pane)?.active().location.channel())
    }

    fn move_to(&mut self, channel: Option<Key>, window: &mut Window, cx: &mut Context<Self>) {
        if self.channel == channel {
            return;
        }
        self.give_up(cx);
        self.channel = channel;
        if let Some(parked) = channel.and_then(|c| self.desk.unpark(c)) {
            self.files = parked.files;
            self.mode = parked.reply.map_or(Mode::Write, Mode::Reply);
        }
        if let Some(recording) = channel.and_then(|c| self.desk.take_recording(c)) {
            self.show_recording(recording, window, cx);
        }
        self.restore_draft(window, cx);
    }

    /// Back to what was written here. The draft of a channel open twice stays in the
    /// pane where it is written.
    fn restore_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.translating = None;
        let draft = self.channel.map(|channel| {
            let own = self.desk.written(self.pane, channel);
            let taken = own.is_none() && self.desk.elsewhere(self.pane, channel).is_some();
            let draft = own.or_else(|| cx.core().read(|s| s.draft(channel).map(str::to_owned)).filter(|_| !taken));
            let draft = draft.unwrap_or_default();
            let editable = cx.core().read(|s| markup::editable(s, channel, &draft));
            self.desk.write(self.pane, channel, draft);
            editable
        });
        let (text, names) = draft.unwrap_or_default();
        self.names = names;
        self.set_text(text, window, cx);
    }

    /// Keeps what is written, as it is sent: the names would mean nothing without
    /// their identifiers.
    fn store(&self, cx: &App) {
        if let Some(channel) = self.channel {
            let text = to_wire(&self.input.read(cx).value(), &self.names);
            cx.core().set_draft(channel, self.desk.write(self.pane, channel, text));
        }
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
        // Typing goes on: a translation would come over it, and the one there is history.
        match &self.translating {
            Some(Translating::Done { after, .. }) if *after == self.wire(cx) => {}
            _ => self.translating = None,
        }
        if !matches!(self.mode, Mode::Edit(_)) {
            self.store(cx);
            if !text.trim().is_empty() && !text.starts_with('/') {
                cx.core().typing(channel);
            }
        }
        self.complete(true, cx);
        cx.notify();
    }

    // ---- Suggestions ----

    /// Looks for what could finish the word under the cursor.
    fn complete(&mut self, ask: bool, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let input = self.input.read(cx);
        let (text, cursor) = (input.value(), input.cursor());
        let mut found = suggest(channel, &text, cursor, cx);
        if let Some(found) = &mut found {
            if let Some(former) = &self.suggestions {
                found.keep_selection(former);
            }
            if let Some(people) = found.people.as_ref().filter(|_| ask) {
                crate::lookup::ask(channel, people, cx);
            }
            if found.commands && self.asking != Some(channel) {
                self.ask_commands(channel, cx);
            }
        }
        self.suggestions = found.filter(|f| !f.items.is_empty());
    }

    fn ask_commands(&mut self, channel: Key, cx: &mut Context<Self>) {
        self.asking = Some(channel);
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            // A server without applications answers with an error: there is nothing to say.
            let known = core.commands(channel).await.is_ok();
            let _ = this.update(cx, |this, cx| {
                if known {
                    this.asking = None;
                    if this.suggestions.is_some() || this.input.read(cx).value().starts_with('/') {
                        this.complete(false, cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Takes a suggestion, the selected one by default. Returns whether there was one.
    fn pick(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(suggestions) = self.suggestions.take() else { return false };
        // A command written in full is sent, with what follows it.
        let Some(insert) = suggestions.chosen(index) else { return false };
        match insert {
            Insert::Command(slash) => self.start_command(slash, window, cx),
            Insert::Word(label, wire) => {
                if index.is_none() && self.input.read(cx).value().trim() == label && wire.is_none() {
                    return false;
                }
                let label = self.name(label, wire);
                self.input.update(cx, |input, cx| {
                    input.set_selected_range(suggestions.range, cx);
                    input.replace(format!("{label} "), window, cx);
                    input.focus(window, cx);
                });
                self.written(cx);
            }
        }
        cx.notify();
        true
    }

    /// Remembers what a name stands for, and returns how to write it.
    fn name(&mut self, label: String, wire: Option<String>) -> String {
        let Some(wire) = wire else { return label };
        match self.names.iter().find(|(known, _)| *known == label) {
            Some((_, known)) if *known == wire => label,
            // Someone else has the same name: better exact than ambiguous.
            Some(_) => wire,
            None => {
                self.names.push((label.clone(), wire));
                label
            }
        }
    }

    fn start_command(&mut self, slash: Slash, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        self.set_text(String::new(), window, cx);
        self.store(cx);
        let command = cx.new(|cx| CommandLine::new(channel, slash, window, cx));
        let subscriptions = [
            cx.subscribe_in(&command, window, |this, _, _: &Closed, window, cx| {
                this.command = None;
                this.focus(window, cx);
                cx.notify();
            }),
            cx.observe(&command, |_, _, cx| cx.notify()),
        ];
        self.command = Some((command, subscriptions));
        self.focus(window, cx);
    }

    /// Suggestions of an application, for the command that asked.
    pub fn offered(
        &mut self,
        nonce: Option<&str>,
        choices: Vec<turbocord_model::gateway::Choice>,
        cx: &mut Context<Self>,
    ) {
        if let Some((command, _)) = &self.command {
            command.update(cx, |command, cx| command.offered(nonce, choices, cx));
        }
    }

    /// Writes a name that stands for someone or something, such as a mention.
    pub fn insert_name(&mut self, label: String, wire: String, window: &mut Window, cx: &mut Context<Self>) {
        let label = self.name(label, Some(wire));
        self.insert(&format!("{label} "), window, cx);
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

    /// Answers a message of the channel of this pane, which may have just gone there.
    pub fn reply(&mut self, channel: Key, message: Snowflake, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Some(channel), window, cx);
        if matches!(self.mode, Mode::Edit(_)) {
            self.restore_draft(window, cx);
        }
        self.mode = Mode::Reply(message);
        // Answering oneself never notifies.
        self.ping = cx.core().read(|s| {
            let author = s.message(channel, message).map(|i| i.message.author.id);
            s.settings.chat.reply_ping && author != s.instance(channel.instance).map(|i| i.me.id)
        });
        self.focus(window, cx);
        cx.notify();
    }

    pub fn edit(&mut self, channel: Key, message: Snowflake, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Some(channel), window, cx);
        let written = cx.core().read(|s| {
            let content = s.message(channel, message)?.message.content.clone();
            Some(markup::editable(s, channel, &content))
        });
        let Some((text, names)) = written else { return };
        (self.mode, self.names) = (Mode::Edit(message), names);
        // A translation was about the text that goes away: it would come over this one.
        (self.suggestions, self.command, self.translating) = (None, None, None);
        self.set_text(text, window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.translating = None;
        if matches!(std::mem::take(&mut self.mode), Mode::Edit(_)) {
            self.restore_draft(window, cx);
        }
        cx.notify();
    }

    // ---- Files ----

    /// Asks which files to attach. The system shows that in a window of its own: this
    /// one can go elsewhere meanwhile, and the files are still for the same channel.
    /// With `light`, they are to be made lighter, whatever they weigh.
    pub fn browse(&mut self, light: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        let desk = self.desk.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let files = paths.iter().filter_map(|p| Pending::file(p)).collect();
            Self::deliver(&this, channel, files, light, &desk, cx);
        })
        .detach();
    }

    /// Files that took a while, to the channel they were meant for, wherever it is now.
    fn deliver(
        this: &WeakEntity<Self>,
        channel: Key,
        files: Vec<Pending>,
        light: bool,
        desk: &Desk,
        cx: &mut AsyncWindowContext,
    ) {
        let mut files = Some(files);
        let mut take = |this: &mut Self, cx: &mut Context<Self>| {
            if this.channel == Some(channel)
                && let Some(files) = files.take()
            {
                this.add(files.into_iter(), light, cx);
            }
        };
        let _ = this.update(cx, &mut take);
        let elsewhere = cx.update(|window, cx| {
            with_composer_of(channel, window, cx, |other, _, cx| take(other, cx));
        });
        if let Some(files) = files.filter(|_| elsewhere.is_ok()) {
            desk.park(channel, None, files.into_iter().take(MAX_FILES).collect());
        }
    }

    pub fn attach(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.add(paths.iter().filter_map(|p| Pending::file(p)), false, cx);
    }

    fn add(&mut self, mut files: impl Iterator<Item = Pending>, light: bool, cx: &mut Context<Self>) {
        if let Some((command, _)) = &self.command {
            return command.update(cx, |command, cx| command.attach(None, files.next(), cx));
        }
        let allowed =
            self.channel.is_some_and(|c| cx.core().read(|s| s.permissions(c).contains(Permissions::ATTACH_FILES)));
        let refused = match self.mode {
            _ if !allowed => Some(compose::FILES_FORBIDDEN),
            Mode::Edit(_) => Some(compose::FILES_IN_EDIT),
            _ if self.files.len() >= MAX_FILES => Some(compose::FILES_FULL),
            _ => None,
        };
        // Nothing would happen, and nobody would know why.
        if let Some(why) = refused {
            return overlay::toast(cx.t(why), cx);
        }
        let room = MAX_FILES.saturating_sub(self.files.len());
        let former = self.files.len();
        self.files.extend(files.take(room));
        cx.notify();
        if let Some(channel) = self.channel {
            let new = &self.files[former..];
            lighten::consider(channel, new, light, cx);
        }
    }

    #[cfg(test)]
    pub fn forget_files(&mut self) {
        self.files.clear();
    }

    /// Those of the message being written, for who wants to change them.
    pub fn files(&mut self) -> &mut [Pending] {
        &mut self.files
    }

    /// Files and pictures of the clipboard. Text is left to the field.
    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Where nothing can be dropped, such as on a screen without anybody: see `docs/DEVELOPMENT.md`.
        #[cfg(all(debug_assertions, not(test)))]
        if let Some(paths) = std::env::var_os("TURBOCORD_DEV_PASTE") {
            self.attach(&std::env::split_paths(&paths).collect::<Vec<_>>(), cx);
            return true;
        }
        let Some(clipboard) = clipboard::read(cx) else { return false };
        let has_text = clipboard.text().is_some_and(|t| !t.trim().is_empty());
        let (mut files, mut pictures) = (Vec::new(), Vec::new());
        for entry in clipboard.into_entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    files.extend(paths.paths().iter().filter_map(|p| Pending::file(p)));
                }
                // Office suites copy a picture of their text along with it.
                ClipboardEntry::Image(image) if !has_text => pictures.push(image),
                _ => {}
            }
        }
        // A picture that comes with a file is the same one.
        if files.is_empty() {
            for picture in pictures {
                match Pending::pasted(picture) {
                    Ok(file) => files.push(file),
                    Err(picture) => {
                        self.paste_other(picture, window, cx);
                        return true;
                    }
                }
            }
        }
        let found = !files.is_empty();
        if found {
            self.add(files.into_iter(), false, cx);
        }
        found
    }

    /// A picture that messages cannot show as it is. Those of several screens take a while.
    fn paste_other(&mut self, picture: Image, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let (format, desk) = (picture.format, self.desk.clone());
        let work = cx.background_spawn(async move { clipboard::readable(&picture.bytes) });
        cx.spawn_in(window, async move |this, cx| match work.await {
            Ok(png) => Self::deliver(&this, channel, vec![Pending::picture(png, "png")], false, &desk, cx),
            Err(e) => {
                tracing::warn!("a pasted picture cannot be read, {format:?}: {e:#}");
                let _ = cx.update(|_, cx| overlay::toast(cx.t(compose::NOT_PASTED), cx));
            }
        })
        .detach();
    }

    // ---- Voice messages ----

    /// Opens the microphone. What is written stays for later: a voice message holds nothing else.
    pub(crate) fn record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_post(cx).is_none() || self.recording.is_some() || self.command.is_some() {
            return;
        }
        let recording = cx.new(|cx| Recording::new(window, cx));
        self.show_recording(recording, window, cx);
        self.suggestions = None;
        cx.notify();
    }

    /// How long what is being recorded is.
    #[cfg(test)]
    pub fn recorded(&self, cx: &App) -> Duration {
        self.recording.as_ref().map_or(Duration::ZERO, |(recording, _)| recording.read(cx).duration())
    }

    fn show_recording(&mut self, recording: Entity<Recording>, window: &mut Window, cx: &mut Context<Self>) {
        let wishes = cx.subscribe_in(&recording, window, |this, _, wish: &Wish, window, cx| match wish {
            Wish::Send => this.send(window, cx),
            Wish::Discard => {
                if let Some((recording, _)) = this.recording.take() {
                    recording.update(cx, |recording, cx| recording.stop(cx));
                }
                this.focus(window, cx);
                cx.notify();
            }
        });
        // Only whether it can be sent shows around it.
        let mut ready = recording.read(cx).can_send();
        let changes = cx.observe(&recording, move |_, recording, cx| {
            let now = recording.read(cx).can_send();
            if std::mem::replace(&mut ready, now) != now {
                cx.notify();
            }
        });
        self.recording = Some((recording, [wishes, changes]));
    }

    fn send_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.may_post(cx) else { return };
        let Some((recording, _)) = self.recording.as_ref() else { return };
        let Some(recorded) = recording.clone().update(cx, |recording, cx| recording.take(cx)) else { return };
        self.recording = None;
        self.post(channel, Outgoing::voice(recorded), cx);
        self.focus(window, cx);
    }

    // ---- Translating ----

    /// Replaces the text by its translation, for the user to read before sending it.
    fn translate(&mut self, to: Language, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(channel), Some(translations)) = (self.channel, translate::shared(cx)) else { return };
        // From the original again when only the language changes.
        let before = match &self.translating {
            Some(Translating::Done { before, .. }) => before.clone(),
            _ => self.wire(cx),
        };
        if before.is_empty() {
            return;
        }
        let now = self.wire(cx);
        let Some(answer) = translations.read(cx).draft(before.clone(), to) else { return };
        let task = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Changing the text or the channel gives it up: this only makes sure.
                if this.channel != Some(channel) || this.wire(cx) != now {
                    return;
                }
                this.translated(channel, to, before, answer, window, cx);
            });
        });
        self.suggestions = None;
        self.translating = Some(Translating::Working { to, _task: task });
        cx.notify();
    }

    pub(crate) fn translated(
        &mut self,
        channel: Key,
        to: Language,
        before: String,
        answer: Result<String, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.translating = Some(match answer {
            Ok(text) => {
                let after = self.replace(channel, text.trim(), window, cx);
                Translating::Done { to, before, after }
            }
            Err(failure) => {
                if let Some(translations) = translate::shared(cx) {
                    translations.update(cx, |t, cx| t.failed(&failure, cx));
                }
                Translating::Failed(failure)
            }
        });
        cx.notify();
    }

    /// Puts a text as it leaves in the field, and returns it as read from there.
    fn replace(&mut self, channel: Key, wire: &str, window: &mut Window, cx: &mut Context<Self>) -> String {
        let (text, names) = cx.core().read(|s| markup::editable(s, channel, wire));
        self.names = names;
        self.set_text(text, window, cx);
        if !matches!(self.mode, Mode::Edit(_)) {
            self.store(cx);
        }
        self.wire(cx)
    }

    pub(crate) fn undo_translation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(channel), Some(Translating::Done { before, .. })) = (self.channel, self.translating.take()) {
            self.replace(channel, &before, window, cx);
            self.focus(window, cx);
            cx.notify();
        }
    }

    /// Into the language of the conversation, or asks which one when there is none yet.
    fn press_translate(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(channel), Some(translations)) = (self.channel, translate::shared(cx)) else { return };
        // Pressed again after an answer, it is to choose another language.
        let answered = matches!(self.translating, Some(Translating::Done { .. } | Translating::Failed(_)));
        match translations.read(cx).writes_in(channel).filter(|_| !answered && !self.wire(cx).is_empty()) {
            Some(to) => self.translate(to, window, cx),
            None => self.choose_language(at, window, cx),
        }
    }

    fn choose_language(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(channel), Some(translations)) = (self.channel, translate::shared(cx)) else { return };
        let this = cx.weak_entity();
        let at = at - point(px(0.0), px(16.0));
        overlay::menu_above(at, window, cx, move |_, cx| {
            let lang = cx.lang();
            let own = translate::own_language(cx);
            let state = translations.read(cx);
            let (current, automatic) = (state.writes_in(channel), state.is_automatic(channel));
            let ready = languages::all(lang).filter(|l| *l != own && state.has(own) && state.has(*l));
            let mut entries: Vec<_> = ready
                .map(|language| {
                    let (this, translations) = (this.clone(), translations.clone());
                    let label = tr::write_in(lang, languages::name(lang, language));
                    MenuEntry::new(label, move |window, cx| {
                        let code = language.code().to_owned();
                        translations.update(cx, |t, cx| t.choose(channel, |c| c.to = Some(code), cx));
                        let _ = this.update(cx, |this, cx| this.translate(language, window, cx));
                    })
                    .checked(current == Some(language))
                })
                .collect();
            let translations = translations.clone();
            let arrives = MenuEntry::new(cx.t(tr::AUTOMATIC), move |_, cx| {
                translations.update(cx, |t, cx| t.set_automatic(channel, !automatic, cx));
            });
            entries.push(arrives.checked(automatic).separated());
            let packs = MenuEntry::new(cx.t(tr::PACKS), |window, cx| {
                settings::open(settings::Page::Features, window, cx);
            });
            entries.push(packs.icon(Glyph::Download));
            entries
        });
    }

    /// What is happening to the text, above it.
    fn translation_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lang = cx.lang();
        let (text, actions) = match self.translating.as_ref()? {
            Translating::Working { to, .. } => {
                let cancel = button("stop-translating", cx.t(tr::CANCEL), Emphasis::Text, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.translating = None;
                        cx.notify();
                    },
                ));
                (tr::translating_into(lang, languages::name(lang, *to)).into(), vec![cancel])
            }
            Translating::Done { to, .. } => {
                let undo = button("undo-translation", cx.t(tr::UNDO), Emphasis::Text, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.undo_translation(window, cx)));
                (tr::ready(lang, languages::name(lang, *to)).into(), vec![undo])
            }
            Translating::Failed(failure) => {
                let packs = matches!(failure, Failure::Missing(..) | Failure::Damaged).then(|| {
                    button("packs", cx.t(tr::PACKS), Emphasis::Text, cx)
                        .on_click(|_, window, cx| settings::open(settings::Page::Features, window, cx))
                });
                (translate::reason(failure, cx), packs.into_iter().collect())
            }
        };
        let m = cx.ui().metrics();
        let bar = div()
            .flex()
            .items_center()
            .gap(px(m.gap))
            .px(px(m.padding))
            .py(px(4.0))
            // At the top of the field, whose corners it follows.
            .when(self.mode == Mode::Write && self.files.is_empty(), |d| {
                d.rounded_t(cx.ui().radius((m.composer_height / 2.0).min(24.0)))
            })
            .bg(tint(ColorRole::PRIMARY, 0.1))
            .type_scale(Type::Small)
            .child(icon(Glyph::Translate, px(16.0)).text_color(color(ColorRole::PRIMARY)))
            .child(div().flex_1().min_w_0().child(text))
            .children(actions);
        Some(bar.into_any_element())
    }

    // ---- Sending ----

    /// The text as it leaves.
    fn wire(&self, cx: &App) -> String {
        to_wire(self.input.read(cx).value().trim(), &self.names)
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(command) = self.command.as_ref().map(|(c, _)| c.clone()) {
            return command.update(cx, |command, cx| command.run(window, cx));
        }
        if self.recording.is_some() {
            return self.send_recording(window, cx);
        }
        // Not the text that the user no longer wants to send.
        if matches!(self.translating, Some(Translating::Working { .. })) {
            return;
        }
        let Some(channel) = self.channel else { return };
        let text = self.wire(cx);
        let lang = cx.lang();
        let now = cx.core().read(|s| situation(s, channel, lang));
        if let Mode::Edit(message) = self.mode {
            if text.is_empty() {
                menus::message::ask_delete(channel, message, window, cx);
            } else if text.chars().count() <= now.message_limit {
                let typed = self.input.read(cx).value();
                let core = cx.core().clone();
                self.cancel(window, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let Err(e) = core.edit_message(channel, message, &text).await else { return };
                    let _ = this.update_in(cx, |this, window, cx| {
                        overlay::toast(errors::describe(&e, cx.lang()), cx);
                        // What was written comes back, unless something else was begun.
                        if this.channel == Some(channel) && this.input.read(cx).value().is_empty() {
                            this.edit(channel, message, window, cx);
                            this.set_text(typed.to_string(), window, cx);
                        }
                    });
                })
                .detach();
            }
            return;
        }
        if let Some(name) = text.strip_prefix("/nick").filter(|n| n.is_empty() || n.starts_with(' ')) {
            self.rename(channel, name.trim().to_owned(), window, cx);
            return;
        }
        if self.files.iter().any(Pending::is_working) {
            return overlay::toast(cx.t(l::WAIT), cx);
        }
        if !self.can_send(&now, &text) {
            return;
        }
        // However long: what is for an extension must not become messages.
        if self.files.is_empty() && crate::plugins::run_command(&text, channel, cx) {
            self.cancel(window, cx);
            return self.empty(window, cx);
        }
        if text.chars().count() > now.message_limit {
            if let Some(cut) = self.cut.take().filter(Cut::is_offered) {
                self.send_cut(channel, cut, window, cx);
            }
            return;
        }
        let (content, silent) = as_sent(&text, cx.core().read(|s| s.settings.chat.emoticons));
        let outgoing = Outgoing {
            content,
            files: std::mem::take(&mut self.files).into_iter().map(Pending::into_upload).collect(),
            silent,
            ..Default::default()
        };
        self.empty(window, cx);
        self.post(channel, outgoing, cx);
    }

    /// What was in the field left: so does the draft, which changes made from here
    /// do not touch.
    fn empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.names.clear();
        (self.suggestions, self.translating) = (None, None);
        self.set_text(String::new(), window, cx);
        self.store(cx);
    }

    /// The message being answered, which then no longer is.
    fn take_reply(&mut self) -> Option<(Snowflake, bool)> {
        // A message being edited, on the other hand, goes on after a GIF.
        let Mode::Reply(id) = self.mode else { return None };
        self.mode = Mode::Write;
        Some((id, self.ping))
    }

    /// Works out the messages that a text over the limit would make.
    fn cut(&mut self, text: &str, now: &Situation, cx: &App) {
        let length = text.chars().count();
        if !now.splits || length <= now.message_limit || length > now.message_limit * MAX_PARTS {
            self.cut = None;
        } else if self.cut.as_ref().is_none_or(|c| c.text != text || c.limit != now.message_limit) {
            let faces = cx.core().read(|s| s.settings.chat.emoticons);
            self.cut = Some(Cut::new(text, now.message_limit, faces));
        }
    }

    /// Sends a long text as several messages, one after the other. The files and the
    /// answer go with the first.
    fn send_cut(&mut self, channel: Key, cut: Cut, window: &mut Window, cx: &mut Context<Self>) {
        let message = |part: &Part| Outgoing {
            content: part.text.clone(),
            silent: cut.silent,
            literal: true,
            ..Default::default()
        };
        let mut messages: Vec<_> = cut.parts.iter().map(message).collect();
        messages[0].files = std::mem::take(&mut self.files).into_iter().map(Pending::into_upload).collect();
        messages[0].reply_to = self.take_reply();
        self.empty(window, cx);
        self.messages.update(cx, |m, cx| m.show_present(cx));
        let count = messages.len();
        self.desk.starts_leaving(channel, count);
        let (core, desk, cut) = (cx.core().clone(), self.desk.clone(), Rc::new(cut));
        let quitting = App::on_app_quit(cx, {
            let (desk, cut) = (desk.clone(), cut.clone());
            move |cx| {
                // From the one on its way, which may still be waiting for its turn: better
                // twice than a hole.
                let left = desk.leaving(channel).and_then(|l| cut.onwards(l.place - 1));
                left.into_iter().for_each(|left| put_in_draft(channel, left, cx));
                std::future::ready(())
            }
        });
        // Goes on when this pane is closed, and the window too.
        cx.spawn(async move |_, cx| {
            let _quitting = quitting;
            let draw = |cx: &mut App| with_composers(cx, |_, cx| cx.notify());
            let next = |i: usize| {
                let goes_on = desk.leaves(channel, i + 1);
                cx.update(draw);
                goes_on
            };
            let sent = core.send_in_turn(channel, messages, next).await;
            desk.has_left(channel);
            cx.update(|cx| {
                draw(cx);
                let Err(Unfinished { next, failure }) = sent else { return };
                if let Some(left) = cut.onwards(next) {
                    let sent = next - usize::from(failure.is_some());
                    overlay::toast(compose::came_back(cx.lang(), sent, count), cx);
                    come_back(channel, left, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Writes again what did not leave, ahead of what was written since.
    fn take_back(&mut self, channel: Key, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(Some(channel), window, cx);
        let since = self.desk.written(self.pane, channel).filter(|s| !s.trim().is_empty());
        cx.core().set_draft(channel, self.desk.write(self.pane, channel, before(text, since)));
        // A message being edited stays there; this comes after it.
        if !matches!(self.mode, Mode::Edit(_)) {
            self.restore_draft(window, cx);
        }
        cx.notify();
    }

    /// Sends something, as an answer if one was being written.
    fn post(&mut self, channel: Key, outgoing: Outgoing, cx: &mut Context<Self>) {
        let outgoing = Outgoing { reply_to: self.take_reply(), ..outgoing };
        let core = cx.core().clone();
        // What becomes of it shows on the message itself.
        cx.spawn(async move |_, _| _ = core.send(channel, outgoing).await).detach();
        self.messages.update(cx, |m, cx| m.show_present(cx));
        cx.notify();
    }

    /// `/nick`: an empty name goes back to the one of the account.
    fn rename(&mut self, channel: Key, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(guild) = cx.core().read(|s| s.guild_of(channel)) else { return };
        self.empty(window, cx);
        let said = cx.t(compose::RENAMED);
        act_and_say(
            cx,
            said,
            |core| async move { core.set_own_nick(guild, Some(name).filter(|n| !n.is_empty())).await },
        );
        cx.notify();
    }

    fn may_post(&self, cx: &App) -> Option<Key> {
        let (channel, lang) = (self.channel?, cx.lang());
        let now = cx.core().read(|s| situation(s, channel, lang));
        (now.blocked.is_none() && now.wait == 0 && self.desk.leaving(channel).is_none()).then_some(channel)
    }

    pub fn send_gif(&mut self, gif: &GifItem, cx: &mut Context<Self>) {
        if let Some(channel) = self.may_post(cx) {
            self.post(channel, Outgoing::gif(gif), cx);
        }
    }

    pub fn send_sticker(&mut self, sticker: Snowflake, cx: &mut Context<Self>) {
        if let Some(channel) = self.may_post(cx) {
            self.post(channel, Outgoing { stickers: vec![sticker], ..Default::default() }, cx);
        }
    }

    /// Turns a text that is too long for a message into a file.
    fn text_to_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        self.add(std::iter::once(Pending::text(&text)), false, cx);
        self.names.clear();
        self.set_text(String::new(), window, cx);
        self.written(cx);
    }

    fn can_send(&self, now: &Situation, text: &str) -> bool {
        now.blocked.is_none()
            && now.wait == 0
            && (!text.trim().is_empty() || !self.files.is_empty())
            && (text.chars().count() <= now.message_limit
                || self.cut.as_ref().is_some_and(|c| c.is_offered() && c.text == text))
            && self.channel.is_none_or(|c| self.desk.leaving(c).is_none())
            && !self.files.iter().any(|f| f.is_too_big(now.upload_limit))
    }

    /// GIFs, stickers and emoji, in one pop-up.
    pub fn express(
        &mut self,
        page: expressions::Page,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(channel) = self.channel else { return };
        let at = at.unwrap_or_else(|| self.bounds.top_right() - point(px(24.0), px(0.0)));
        let this = cx.weak_entity();
        expressions::open(channel, page, at, window, cx, move |chosen, window, cx| {
            let _ = this.update(cx, |this, cx| match chosen {
                // A notification led this pane elsewhere: it was not for that one.
                _ if this.channel != Some(channel) => {}
                expressions::Chosen::Emoji { text, wire } => {
                    let text = this.name(text, wire);
                    this.insert(&text, window, cx);
                }
                expressions::Chosen::Gif(gif) => this.send_gif(&gif, cx),
                expressions::Chosen::Sticker(id) => this.send_sticker(id, cx),
            });
        });
    }

    pub fn pick_emoji(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.express(expressions::Page::Emoji, None, window, cx);
    }

    /// The (+): files first, as in Discord, then what else a message can hold.
    fn open_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channel else { return };
        let (can, threads) = cx.core().read(|s| {
            let kind = s.channel(channel).map(|c| c.kind);
            (s.permissions(channel), matches!(kind, Some(ChannelKind::Text | ChannelKind::Announcement)))
        });
        // Its button has no room.
        let tight = self.tight;
        let this = cx.weak_entity();
        let at = at - point(px(0.0), px(16.0));
        overlay::menu_above(at, window, cx, move |_, cx| {
            let mut entries = Vec::new();
            if can.contains(Permissions::ATTACH_FILES) {
                let this = this.clone();
                let light = this.clone();
                let files = MenuEntry::new(cx.t(compose::UPLOAD), move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.browse(false, window, cx));
                });
                entries.push(files.icon(Glyph::Upload));
                let files = MenuEntry::new(cx.t(l::ADD), move |window, cx| {
                    let _ = light.update(cx, |this, cx| this.browse(true, window, cx));
                });
                entries.push(files.icon(Glyph::Compress));
            }
            if threads && can.contains(Permissions::CREATE_PUBLIC_THREADS) {
                let thread = MenuEntry::new(cx.t(compose::THREAD), move |window, cx| {
                    dialogs::thread::open(channel, None, window, cx);
                });
                entries.push(thread.icon(Glyph::Thread));
            }
            if can.contains(Permissions::SEND_POLLS) {
                let this = this.clone();
                let poll = MenuEntry::new(cx.t(compose::POLL), move |window, cx| {
                    dialogs::poll::open(channel, this.clone(), window, cx);
                });
                entries.push(poll.icon(Glyph::Poll));
            }
            if can.contains(Permissions::USE_APPLICATION_COMMANDS) {
                let this = this.clone();
                let command = MenuEntry::new(cx.t(compose::USE_COMMAND), move |window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.set_text(String::new(), window, cx);
                        this.insert("/", window, cx);
                    });
                });
                entries.push(command.icon(Glyph::Terminal));
            }
            // Its button has no room.
            if tight && can.contains(Permissions::ATTACH_FILES | Permissions::SEND_VOICE_MESSAGES) {
                let this = this.clone();
                let record = MenuEntry::new(cx.tr(Label::RecordVoice), move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.record(window, cx));
                });
                entries.push(record.icon(Glyph::Mic));
            }
            let (button, shown) = cx.core().read(|s| (s.settings.features.typing_button, s.settings.send_typing));
            if tight && button {
                let hide = MenuEntry::new(cx.t(compose::HIDE_TYPING), |_, cx| toggle_typing(cx));
                entries.push(hide.icon(Glyph::KeyboardOff).checked(!shown).separated());
            }
            // Its button is not there any more.
            if tight && translate::is_on(cx) {
                let this = this.clone();
                let translate = MenuEntry::new(cx.tr(Label::Translate), move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.press_translate(at, window, cx));
                });
                entries.push(translate.icon(Glyph::Translate));
            }
            entries
        });
    }

    /// Posts a poll made in its dialog, unless another conversation came here since.
    pub fn send_poll(&mut self, to: Key, poll: turbocord_core::client::NewPoll, cx: &mut Context<Self>) {
        if let Some(channel) = self.may_post(cx).filter(|c| *c == to) {
            self.post(channel, Outgoing { poll: Some(poll), ..Default::default() }, cx);
        }
    }

    /// A file of the message to `channel`, which may have left this pane since.
    pub fn change_file(&mut self, channel: Key, index: usize, f: impl FnOnce(&mut Pending), cx: &mut Context<Self>) {
        if let Some(file) = self.files.get_mut(index).filter(|_| self.channel == Some(channel)) {
            f(file);
            cx.notify();
        }
    }

    fn move_in_list(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        if let Some((command, _)) = &self.command {
            return command.update(cx, |c, cx| c.move_by(step, cx));
        }
        let Some(suggestions) = &mut self.suggestions else { return false };
        suggestions.move_by(step);
        cx.notify();
        true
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
        let text = self.wire(cx);
        let editing = matches!(self.mode, Mode::Edit(_));
        if editing || self.command.is_some() || self.recording.is_some() || now.blocked.is_some() {
            self.cut = None;
        } else {
            self.cut(&text, &now, cx);
        }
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
        let mut notice = if left < 200 { Some(left.to_string().into()) } else { now.slow.clone() };
        let mut buttons = vec![ComposerButton::Emoji];
        if !editing {
            buttons.insert(0, ComposerButton::Attach);
            // The pop-up of the emoji leads to the others.
            if !self.tight {
                buttons.splice(1..1, [ComposerButton::Gif, ComposerButton::Sticker]);
            }
        }
        if !self.tight && translate::is_on(cx) {
            buttons.insert(buttons.len() - 1, ComposerButton::Translate);
        }
        if !self.tight && !editing && now.can_record {
            buttons.push(ComposerButton::Voice);
        }
        let working = matches!(self.translating, Some(Translating::Working { .. }));
        let mut can_send = !working && if editing { left >= 0 } else { self.can_send(&now, &text) };
        let mut completion = self.suggestions.as_ref().map(Suggestions::view).map(|c| {
            let this = cx.weak_entity();
            c.on_pick(move |i, window, cx| {
                let _ = this.update(cx, |this, cx| this.pick(Some(i), window, cx));
            })
        });
        let command = self.command.as_ref().map(|(c, _)| c.clone());
        if let Some(command) = &command {
            let (list, problem, ready) = command.update(cx, |c, cx| (c.completion(cx), c.notice(), c.can_send(cx)));
            (completion, notice, can_send) = (list, problem, ready);
            buttons.clear();
        }
        let recording = self.recording.as_ref().map(|(r, _)| r.clone());
        if let Some(recording) = &recording {
            (completion, can_send) = (None, recording.read(cx).can_send() && now.blocked.is_none() && now.wait == 0);
            notice = now.slow.clone();
            buttons.clear();
        }
        let above = match self.desk.leaving(channel) {
            Some(leaving) => {
                let text = compose::leaving(lang, leaving.place, leaving.count);
                let stop = button("stop", cx.t(compose::STOP), Emphasis::Text, cx)
                    .disabled(leaving.stopped || leaving.place == leaving.count);
                let desk = self.desk.clone();
                Some(notice_bar(Glyph::Send, text, cx).child(stop.on_click(cx.listener(move |_, _, _, cx| {
                    desk.stop_leaving(channel);
                    cx.notify();
                }))))
            }
            None if left < 0 && !editing && command.is_none() && recording.is_none() => {
                let parts = self.cut.as_ref().filter(|c| c.is_offered()).map(|c| c.parts.len()).map(|count| {
                    // What Enter does too.
                    button("as-messages", compose::as_messages(lang, count), Emphasis::Filled, cx)
                        .disabled(!can_send)
                        .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
                });
                let file = now.can_attach.then(|| {
                    button("as-file", cx.t(compose::AS_FILE), Emphasis::Text, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.text_to_file(window, cx)))
                });
                let text = compose::too_long(lang, crate::i18n::grouped(lang, left.unsigned_abs()));
                (parts.is_some() || file.is_some())
                    .then(|| notice_bar(Glyph::File, text, cx).children(parts).children(file))
            }
            None => None,
        };
        let alone = command.is_none() && recording.is_none();
        let typing_button = now.typing_button.filter(|_| !editing && !self.tight && alone);
        let body = command.map(IntoElement::into_any_element).or(recording.map(IntoElement::into_any_element));
        let replying = matches!(self.mode, Mode::Reply(_));
        // The rules to accept first are read from here.
        let rules = cx.core().read(|s| s.guild_of(channel).filter(|g| s.waiting(*g) == Some(Waiting::Rules)));
        let rules = rules.map(|guild| {
            button("rules", cx.t(crate::i18n::arrival::READ_RULES), Emphasis::Filled, cx)
                .on_click(move |_, window, cx| crate::arrival::read_rules(guild, window, cx))
        });
        Field::new("composer", &self.input)
            .buttons(buttons)
            .mode(mode)
            .uploads(self.files.iter().map(|f| f.card(now.upload_limit, lang)).collect())
            .blocked(now.blocked)
            .remedy(rules)
            .can_send(can_send)
            .notice(notice)
            .above(above)
            .above(self.translation_bar(cx).filter(|_| self.recording.is_none()))
            .body(body)
            .completion(completion)
            .typing(now.typists, now.sentence)
            .when(replying, |field| {
                field.ping(
                    self.ping,
                    cx.listener(|this, _, _, cx| {
                        this.ping = !this.ping;
                        cx.notify();
                    }),
                )
            })
            .when_some(typing_button, |field, shown| {
                field.shows_typing(
                    shown,
                    cx.listener(|this, e: &ClickEvent, window, cx| {
                        toggle_typing(cx);
                        // With the mouse, one goes on writing.
                        if !e.is_keyboard() {
                            this.focus(window, cx);
                        }
                    }),
                )
            })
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
            .on_spoiler({
                let this = cx.weak_entity();
                move |i, _, cx| {
                    let _ = this.update(cx, |this, cx| this.change_file(channel, i, Pending::toggle_spoiler, cx));
                }
            })
            .on_lighten_upload({
                let this = cx.weak_entity();
                move |i, window, cx| {
                    let file = this.upgrade().and_then(|t| lighten::Heavy::new(t.read(cx).files.get(i)?));
                    if let Some(file) = file {
                        lighten::open(channel, vec![file], window, cx);
                    }
                }
            })
            .on_edit_upload({
                let this = cx.weak_entity();
                move |i, window, cx| {
                    let file = this.upgrade().and_then(|t| {
                        let file = t.read(cx).files.get(i)?;
                        Some((file.name().to_owned(), file.upload.description.clone(), file.is_spoiler()))
                    });
                    if let Some(file) = file {
                        dialogs::attachment::open((this.clone(), channel, i), file, window, cx);
                    }
                }
            })
            .on_button({
                let this = cx.weak_entity();
                move |button, e, window, cx| {
                    let at = e.position();
                    let _ = this.update(cx, |this, cx| match button {
                        // Twice is the quick way to the files, as in Discord.
                        ComposerButton::Attach if e.click_count() > 1 => {
                            overlay::close(window, cx);
                            this.browse(false, window, cx);
                        }
                        ComposerButton::Attach => this.open_menu(at, window, cx),
                        ComposerButton::Voice => this.record(window, cx),
                        ComposerButton::Translate => this.press_translate(at, window, cx),
                        ComposerButton::Emoji => this.express(expressions::Page::Emoji, Some(at), window, cx),
                        ComposerButton::Gif => this.express(expressions::Page::Gifs, Some(at), window, cx),
                        ComposerButton::Sticker => this.express(expressions::Page::Stickers, Some(at), window, cx),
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

fn toggle_typing(cx: &mut App) {
    cx.core().update_settings(|s| s.send_typing = !s.send_typing);
}

fn before(text: String, since: Option<String>) -> String {
    match since {
        Some(since) => format!("{text}\n{since}"),
        None => text,
    }
}

fn put_in_draft(channel: Key, text: String, cx: &App) {
    let since = cx.core().read(|s| s.draft(channel).map(str::to_owned));
    cx.core().set_draft(channel, before(text, since));
}

/// Gives back a text to whichever pane shows the channel, else it is its draft.
fn come_back(channel: Key, text: String, cx: &mut App) {
    if cx.shared().window.is_none() {
        return put_in_draft(channel, text, cx);
    }
    with_window(cx, move |window, cx| {
        let mut text = Some(text);
        with_composer_of(channel, window, cx, |composer, window, cx| {
            if let Some(text) = text.take() {
                composer.take_back(channel, text, window, cx);
            }
        });
        if let Some(text) = text {
            put_in_draft(channel, text, cx);
        }
    });
}

/// A line above the field, for its buttons to be added.
fn notice_bar(glyph: Glyph, text: String, cx: &App) -> Div {
    let m = cx.ui().metrics();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(m.gap))
        .px(px(m.padding))
        .py(px(4.0))
        .bg(tint(ColorRole::PRIMARY, 0.1))
        .type_scale(Type::Small)
        .child(icon(glyph, px(16.0)).text_color(color(ColorRole::PRIMARY)))
        .child(div().flex_1().min_w(px(140.0)).child(text))
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let channel = self.place(cx);
        self.move_to(channel, window, cx);
        let Some(channel) = channel else { return div() };
        self.placeholder(channel, window, cx);
        let field = self.field(channel, cx);
        let this = cx.weak_entity();
        let (known, tight) = (self.height, self.tight);
        // A message has to fit between the buttons.
        let hides = cx.core().read(|s| s.settings.features.typing_button);
        let buttons = 10.0 + f32::from(u8::from(hides)) + f32::from(u8::from(translate::is_on(cx)));
        let narrow = px(cx.ui().metrics().composer_height * buttons);
        let measure = canvas(
            move |bounds, window, cx| {
                let height = bounds.size.height.ceil();
                _ = this.update(cx, |this, _| this.bounds = bounds);
                let too_narrow = bounds.size.width < narrow;
                if height != known || too_narrow != tight {
                    // The pane gives this view its height: it has to be drawn again.
                    window.defer(cx, move |_, cx| {
                        let _ = this.update(cx, |this, cx| {
                            (this.height, this.tight) = (height, too_narrow);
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
                    if this.move_in_list(-1, cx) {
                        return;
                    }
                    let empty = this.mode == Mode::Write && this.input.read(cx).value().is_empty();
                    let last = this.messages.read(cx).last_own(cx).filter(|_| empty && this.command.is_none());
                    match last.zip(this.channel) {
                        Some((message, channel)) => this.edit(channel, message, window, cx),
                        None => cx.propagate(),
                    }
                }))
                .on_action(cx.listener(|this, _: &MoveDown, _, cx| {
                    if !this.move_in_list(1, cx) {
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &Complete, window, cx| {
                    if let Some((command, _)) = &this.command {
                        command.clone().update(cx, |c, cx| c.tab(window, cx));
                    } else if !this.pick(None, window, cx) {
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &FocusMessages, window, cx| match &this.command {
                    Some((command, _)) => command.clone().update(cx, |c, cx| c.next(-1, window, cx)),
                    None => this.messages.update(cx, |m, cx| m.take_keyboard(window, cx)),
                }))
                .on_action(cx.listener(|this, _: &PasteFiles, window, cx| {
                    if !this.paste(window, cx) {
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &CancelMode, window, cx| {
                    if let Some((command, _)) = &this.command {
                        command.clone().update(cx, |c, cx| c.escape(cx));
                    } else if this.suggestions.take().is_some() {
                        cx.notify();
                    } else if this.mode == Mode::Write {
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
