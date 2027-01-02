//! A message of the list.

use super::{
    content::Content,
    past,
    rows::{Row, RowKey},
    system,
};
use crate::{
    flair, format,
    i18n::{Lang, Text, Translate, chat as t, shell},
    images, menus,
    plugins::shown,
    popups,
    shared::{AppExt, act},
    translate,
};
use gpui_kit::{prelude::*, *};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};
use turbocord_core::{
    EditsShown, Key, Snowflake, State, clock, markup,
    state::{Delivery, Item, SendFailure},
};
use turbocord_model::{Channel, Message, MessageFlags, MessageKind, Permissions, Poll as KnownPoll};
use turbocord_ui::{
    Label, UiExt,
    avatar::RoleBadge,
    base::IconBtn,
    content::{Poll, PollAnswer},
    controls::{Emphasis, button},
    flair::Flair,
    icons::{Glyph, icon},
    markdown::{TextResolver, parse_inline},
    media::Source,
    message::{MessageRow, MessageState, Reaction, ReactionEmoji, ReactionsBar, ReplyPreview, SystemRow},
    theme::{ColorRole, Type, TypeExt, color, readable, tint},
};

type OnChoice = Rc<dyn Fn(u32, &mut App)>;

/// What the list knows about a row besides its message.
pub struct Around<'a> {
    pub channel: Key,
    pub names: &'a Rc<dyn TextResolver>,
    pub content: &'a Rc<Content>,
    /// The content of a forwarded message.
    pub forwarded: Option<&'a Rc<Content>>,
    /// Of the list.
    pub width: f32,
    /// Just jumped to.
    pub marked: bool,
    /// Chosen with the arrow keys.
    pub focused: bool,
    /// Answers ticked before voting.
    pub choices: &'a [u32],
    pub on_choice: OnChoice,
}

/// The name, the colour and the picture of an author.
pub struct Author {
    pub name: SharedString,
    pub color: Option<u32>,
    pub avatar: Option<Source>,
    pub role: Option<RoleBadge>,
}

/// As seen from the channel. The name of a webhook is only in its message.
pub fn author(state: &State, channel: Key, message: &Message, side: f32) -> Author {
    let user = &message.author;
    let guild = state.guild_of(channel).map(|g| g.id);
    let instance = state.instance(channel.instance);
    let avatar = instance.filter(|_| message.webhook_id != Some(Snowflake(0))).and_then(|i| match message.webhook_id {
        Some(_) => images::avatar(i, user, side),
        None => images::member_avatar(i, guild, user, side),
    });
    let name = match message.webhook_id {
        Some(_) => user.display_name(),
        None => state.display_name(channel, user),
    };
    Author {
        name: name.to_owned().into(),
        color: message.webhook_id.is_none().then(|| state.name_color(channel, user.id)).flatten(),
        avatar,
        role: message.webhook_id.is_none().then(|| images::role_badge(state, channel, user.id)).flatten(),
    }
}

/// What the author shows with their name. A webhook is nobody.
fn worn(state: &State, channel: Key, message: &Message, side: f32, lang: Lang) -> Flair {
    if message.webhook_id.is_some() {
        return Flair::default();
    }
    flair::of(state, channel, &message.author, side, flair::Place::Alone, lang)
}

/// One line about a message without text.
fn summary(state: &State, channel: Key, message: &Message, lang: Lang) -> SharedString {
    let text = markup::plain(state, channel, &message.content);
    if !text.is_empty() {
        text.into()
    } else if !message.sticker_items.is_empty() {
        t::STICKER_ONLY.get(lang).into()
    } else {
        t::ATTACHMENT_ONLY.get(lang).into()
    }
}

/// Everything read from the state for a row, so as to read it only once.
struct Known {
    author: Author,
    flair: Flair,
    mine: bool,
    mentioned: bool,
    reply: Option<ReplyPreview>,
    /// The channel and message answered.
    replied: Option<(Key, Snowflake)>,
    system: Option<(Glyph, String)>,
    /// Of the message of a call: what its button does.
    call: Option<Text>,
    permissions: Permissions,
    thread: Option<Thread>,
}

struct Thread {
    key: Key,
    name: SharedString,
    count: u32,
}

fn known(state: &State, channel: Key, message: &Message, side: f32, lang: Lang) -> Option<Known> {
    let instance = state.instance(channel.instance)?;
    let me = instance.me.id;
    let replied = message
        .message_reference
        .as_ref()
        .filter(|r| r.kind == 0 && message.kind == MessageKind::Reply)
        .and_then(|r| Some((channel.with(r.channel_id.unwrap_or(channel.id)), r.message_id?)));
    let reply = (message.kind == MessageKind::Reply).then(|| match &message.referenced_message {
        Some(original) => {
            let author = author(state, channel, original, 16.0);
            ReplyPreview {
                author: Some(author.name),
                author_color: author.color,
                gradient: worn(state, channel, original, 16.0, lang).gradient,
                avatar: author.avatar,
                text: summary(state, channel, original, lang),
            }
        }
        None => ReplyPreview::default(),
    });
    let roles = || {
        let member = state.guild_of(channel).and_then(|g| state.guild(g)?.members.get(&me));
        member.is_some_and(|m| message.mention_roles.iter().any(|r| m.roles.contains(r)))
    };
    let thread = message.thread.as_ref().filter(|_| message.kind != MessageKind::ThreadCreated).map(|t| {
        let key = channel.with(t.id);
        // The state knows of later messages, the copy in the message does not.
        let current: &Channel = state.channel(key).unwrap_or(t);
        Thread { key, name: current.name.clone().unwrap_or_default().into(), count: current.message_count }
    });
    Some(Known {
        author: author(state, channel, message, side),
        flair: worn(state, channel, message, side, lang),
        mine: message.author.id == me && message.webhook_id.is_none(),
        mentioned: message.author.id != me
            && (message.mention_everyone || message.mentions.iter().any(|u| u.id == me) || roles()),
        reply,
        replied,
        system: system::describe(state, channel, message, lang),
        call: system::call_button(state, channel, message),
        permissions: state.permissions(channel),
        thread,
    })
}

pub fn failure(failure: &SendFailure, lang: Lang) -> SharedString {
    let text = match failure {
        SendFailure::Network => t::FAILED_NETWORK,
        SendFailure::Forbidden => t::FAILED_FORBIDDEN,
        SendFailure::NotVerified => crate::i18n::errors::NOT_VERIFIED,
        SendFailure::PrivateMessagesRefused => t::FAILED_PRIVATE,
        SendFailure::TooSoon { wait: 0 } => t::FAILED_SOON,
        SendFailure::TooSoon { wait } => return t::failed_soon(lang, format::duration(wait.div_ceil(1000))).into(),
        SendFailure::Captcha => t::FAILED_CAPTCHA,
        SendFailure::TooLarge => t::FAILED_LARGE,
        SendFailure::File => t::FAILED_FILE,
        SendFailure::LoggedOut => t::FAILED_LOGGED_OUT,
        SendFailure::Refused { message, .. } => return message.clone().into(),
    };
    text.get(lang).into()
}

fn state_of(item: &Item, lang: Lang) -> MessageState {
    match &item.delivery {
        _ if item.deleted_at.is_some() => MessageState::Deleted,
        Delivery::Sent => MessageState::Normal,
        Delivery::Failed(reason) => MessageState::Failed(failure(reason, lang)),
        Delivery::Sending(transfer) => {
            let (sent, total) = transfer.get();
            MessageState::Pending((total > 0).then_some(sent as f32 / total as f32))
        }
    }
}

/// A number for a row, which the components use to tell them apart.
fn number(key: &RowKey) -> u64 {
    match key {
        RowKey::Message(id) => id.0,
        other => {
            let mut hasher = DefaultHasher::new();
            other.hash(&mut hasher);
            hasher.finish()
        }
    }
}

impl Row {
    pub fn render(&self, around: &Around, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let channel = around.channel;
        let message = &self.item.message;
        let side = cx.ui().metrics().avatar_message.max(16.0);
        let Some(known) = cx.core().read(|s| known(s, channel, message, side, lang)) else {
            return div().into_any_element();
        };
        let time = format::local(self.at);
        let full_time =
            if crate::dev::is_on(cx) { crate::dev::raw::precise(self.at) } else { format::full(lang, &time) };
        // Grouped messages and the one-line layout only have room for the hour.
        let short = self.grouped || cx.ui().is_inline();
        let when =
            if short { format::clock(lang, &time) } else { format::message_time(lang, &time, format::now().date()) };
        if let Some((glyph, text)) = known.system {
            return self.system(channel, glyph, &known.author, text, when, known.call, cx);
        }
        let id = message.id;
        let sent = matches!(self.key, RowKey::Message(_));
        let ephemeral = message.flags.contains(MessageFlags::EPHEMERAL);
        let author_id = message.author.id;
        let is_person = message.webhook_id.is_none();
        let edited = message.edited_timestamp.is_some().then(|| cx.t(t::EDITED));
        // What the avatar, or the time and the name, leave to the content.
        let m = cx.ui().metrics();
        let gutter = if cx.ui().is_inline() { 160.0 * m.text_scale } else { m.avatar_message + m.gap * 1.5 };
        let width = around.width - gutter - m.padding * 2.0;
        let mut parts = around.content.elements(channel, around.names, edited, width, cx);
        if let Some(forwarded) = around.forwarded {
            parts.push(forward(forwarded.elements(channel, around.names, None, width - 16.0, cx), cx));
        }
        if let Some(translation) = translate::note(channel, message, around.names, cx) {
            let place = if around.content.has_text() { 1 } else { parts.len() };
            parts.insert(place, translation);
        }
        parts.extend(crate::speech::note(channel, message, cx));
        if let Some(poll) = &message.poll {
            parts.push(self.poll(poll, around, cx));
        }
        let can_react = known.permissions.contains(Permissions::ADD_REACTIONS);
        if !message.reactions.is_empty() {
            parts.push(reactions(channel, message, can_react, cx).into_any_element());
        }
        if let Some(thread) = known.thread {
            parts.push(thread_link(thread, cx));
        }
        if ephemeral {
            parts.push(only_you(channel, id, cx));
        }
        let state = state_of(&self.item, lang);
        let note = shown::note(channel.with(id), state == MessageState::Deleted, cx);
        let (deleted_note, lines) = note.map(|n| (n.badge, n.lines)).unwrap_or_default();
        // What we remember by ourselves, without any plugin.
        let (edits, on_hover) =
            cx.core().read(|s| (s.settings.features.edits_shown, s.settings.features.deletion_on_hover));
        let when_deleted = self.item.deleted_at.filter(|_| deleted_note.is_none()).map(|at| past::deleted(at, lang));
        // Without anything to put the pointer on, it is said all the same.
        let on_hover = on_hover && !parts.is_empty();
        let below = edits == EditsShown::Below || parts.is_empty();
        let inline = (edits == EditsShown::Inline && around.content.has_text())
            .then(|| cx.core().read(|s| past::inline(s, channel, &self.item, cx.t(t::EDITED))))
            .flatten();
        // Too long to be compared.
        let below = below || edits == EditsShown::Inline && inline.is_none();
        if let Some(text) = inline {
            parts[0] = text;
        }
        if !parts.is_empty() {
            let first = parts.remove(0);
            let when = when_deleted.clone().filter(|_| on_hover);
            parts.insert(0, past::hover(first, when, &self.item, edits == EditsShown::Hover, lang));
        }
        if below {
            parts.extend(self.item.edits.iter().map(|edit| shown::former(&edit.content, Some(edit.until), lang)));
        }
        let quiet = on_hover && deleted_note.is_none();
        let deleted_note = deleted_note.or(when_deleted);
        parts.extend(lines);
        let live = sent && !ephemeral && state == MessageState::Normal;
        let mut row = MessageRow::new(number(&self.key), known.author.name, when, full_time)
            .author_color(known.author.color)
            .flair(known.flair)
            .role(known.author.role)
            .avatar(known.author.avatar)
            .tag((message.author.bot || message.webhook_id.is_some()).then(|| cx.t(shell::APP_TAG)))
            .grouped(self.grouped)
            .mentioned(known.mentioned)
            .own(known.mine)
            .marked(around.marked)
            .focused(around.focused)
            .state(state)
            .deleted_note(deleted_note)
            .deleted_quietly(quiet)
            .reply(known.reply)
            .children(parts);
        if is_person {
            row = row.on_author(move |e, window, cx| {
                popups::profile::open(channel, author_id, e.position(), window, cx);
            });
            row = row.on_author_menu(move |at, window, cx| menus::user::open(channel, author_id, at, window, cx));
        }
        if let Some((channel, message)) = known.replied {
            row = row.on_reply(move |_, _, cx| crate::shell::jump(channel, message, cx));
        }
        match &self.key {
            RowKey::Unsent(nonce) => {
                let (again, menu) = (nonce.clone(), nonce.clone());
                row = row
                    .on_retry(move |_, _, cx| {
                        let (core, nonce) = (cx.core().clone(), again.clone());
                        cx.spawn(async move |_| _ = core.retry(channel, &nonce).await).detach();
                    })
                    .on_menu(move |at, window, cx| menus::message::open_unsent(channel, menu.clone(), at, window, cx));
            }
            _ => row = row.on_menu(move |at, window, cx| menus::message::open(channel, id, at, window, cx)),
        }
        if live {
            // The first button edits ours, and answers what cannot be edited.
            let mine = known.mine && !message.flags.contains(MessageFlags::IS_VOICE_MESSAGE);
            let can_send = known.permissions.contains(Permissions::SEND_MESSAGES);
            let translated = translate::offered(channel, message, cx);
            row = row.toolbar(move |cx| toolbar(channel, id, mine, can_react, can_send, translated, cx));
        }
        row.into_any_element()
    }

    #[expect(clippy::too_many_arguments, reason = "one line of the list")]
    fn system(
        &self,
        channel: Key,
        glyph: Glyph,
        who: &Author,
        text: String,
        when: String,
        call: Option<Text>,
        cx: &App,
    ) -> AnyElement {
        let target = system::target(self, channel);
        let id = self.item.message.id;
        let ink = who.color.map_or_else(|| color(ColorRole::ON_SURFACE).into(), readable);
        let author = self.item.message.author.id;
        let name = 0..who.name.len();
        let rest = name.end + 1..name.end + 1 + text.len();
        let strong = HighlightStyle { color: Some(ink), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
        let line = StyledText::new(format!("{} {text}", who.name)).with_highlights([(name.clone(), strong)]);
        let parts = if target.is_some() { vec![name, rest] } else { vec![name] };
        let sentence =
            InteractiveText::new("sentence", line).on_click(parts, move |part, window, cx| match (part, target) {
                (0, _) => popups::profile::open(channel, author, window.mouse_position(), window, cx),
                (_, Some((place, Some(message)))) => crate::shell::jump(place, message, cx),
                (_, Some((place, None))) => act(cx, |core| async move { core.go_to_channel(place).await }),
                (_, None) => {}
            });
        let mut row = SystemRow::new(id.0, glyph, when).child(sentence);
        if let Some(label) = call {
            let button = button(("call", id.0), cx.t(label), Emphasis::Tonal, cx)
                .on_click(move |_, _, cx| crate::calls::start(channel, cx));
            let button = div().flex_none().debug_selector(move || format!("call-{id}")).child(button);
            row = row.child(div().flex().pt(px(cx.ui().metrics().gap * 0.75)).child(button));
        }
        if !self.item.message.reactions.is_empty() {
            row = row.child(reactions(channel, &self.item.message, true, cx));
        }
        div()
            .id(("system-row", id.0))
            .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                menus::message::open(channel, id, e.position, window, cx);
            })
            .child(row)
            .into_any_element()
    }

    fn poll(&self, poll: &KnownPoll, around: &Around, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let (channel, message) = (around.channel, self.item.message.id);
        let results = poll.results.clone().unwrap_or_default();
        let expiry = poll.expiry.as_deref().and_then(clock::parse_iso);
        let ended = results.is_finalized || expiry.is_some_and(|e| e <= clock::now_ms());
        let voted = results.answer_counts.iter().any(|c| c.me_voted);
        let answers = poll.answers.iter().map(|answer| {
            let count = results.answer_counts.iter().find(|c| c.id == answer.answer_id);
            let emoji = answer.poll_media.emoji.as_ref().filter(|e| e.id.is_none());
            PollAnswer {
                text: parse_inline(answer.poll_media.text.as_deref().unwrap_or_default()),
                emoji: emoji.and_then(|e| e.name.clone()).map(SharedString::from),
                votes: count.map_or(0, |c| c.count),
                chosen: count.is_some_and(|c| c.me_voted) || around.choices.contains(&answer.answer_id),
            }
        });
        let answers: Vec<_> = answers.collect();
        let ids: Vec<_> = poll.answers.iter().map(|a| a.answer_id).collect();
        let left = expiry.map(|e| format::relative(lang, (e as i64 - clock::now_ms() as i64) / 1000));
        let detail = left.map(|left| t::poll_ends(lang, left)).unwrap_or_default();
        let question = parse_inline(poll.question.text.as_deref().unwrap_or_default());
        let (choices, on_choice) = (around.choices.to_vec(), around.on_choice.clone());
        Poll::new("poll", question, answers, detail, around.names.clone())
            .multiple(poll.allow_multiselect)
            .answered(voted)
            .ended(ended)
            .on_select(move |i, _, cx| {
                if let Some(id) = ids.get(i) {
                    on_choice(*id, cx);
                }
            })
            .on_vote(move |_, _, cx| {
                let choices = choices.clone();
                act(cx, |core| async move { core.vote(channel, message, choices).await });
            })
            .into_any_element()
    }
}

/// The buttons over a message, in the order of Discord. `translated` is whether its
/// translation shows, `None` when there is no question of any.
fn toolbar(
    channel: Key,
    id: Snowflake,
    mine: bool,
    react: bool,
    send: bool,
    translated: Option<bool>,
    cx: &mut App,
) -> Vec<IconBtn> {
    use crate::{
        i18n::{menus as m, translate as tr},
        shell::with_composer_of,
    };
    let mut buttons = Vec::new();
    if react {
        buttons.push(
            IconBtn::new("react", Glyph::AddReaction, cx.tr(Label::React))
                .on_click(move |e, window, cx| popups::emoji::react(channel, id, e.position(), window, cx)),
        );
    }
    if mine {
        buttons.push(IconBtn::new("edit", Glyph::Edit, cx.t(m::EDIT)).on_click(move |_, window, cx| {
            with_composer_of(channel, window, cx, |c, w, cx| c.edit(channel, id, w, cx))
        }));
    } else if send {
        buttons.push(IconBtn::new("reply", Glyph::Reply, cx.t(m::REPLY)).on_click(move |_, window, cx| {
            with_composer_of(channel, window, cx, |c, w, cx| c.reply(channel, id, w, cx))
        }));
    }
    if let Some(shown) = translated {
        let label = if shown { tr::HIDE } else { tr::TRANSLATE };
        buttons.push(
            IconBtn::new("translate", Glyph::Translate, cx.t(label))
                .selected(shown)
                .on_click(move |_, _, cx| translate::toggle(channel, id, cx)),
        );
    }
    buttons.push(
        IconBtn::new("forward", Glyph::Forward, cx.t(m::FORWARD))
            .on_click(move |_, window, cx| crate::dialogs::forward::open(channel, id, window, cx)),
    );
    buttons.push(
        IconBtn::new("more", Glyph::More, cx.t(m::MORE))
            .on_click(move |e, window, cx| menus::message::open(channel, id, e.position(), window, cx)),
    );
    buttons
}

fn reactions(channel: Key, message: &Message, can_add: bool, cx: &App) -> ReactionsBar {
    let id = message.id;
    let shown = cx.core().read(|s| {
        // A super reaction has a chip of its own, before the plain one.
        let chips = |r: &turbocord_model::Reaction| {
            let name: SharedString = r.emoji.name.clone().unwrap_or_default().into();
            let emoji = match r.emoji.id {
                Some(custom) => ReactionEmoji::Custom {
                    name,
                    image: images::emoji(s, channel.instance, custom, r.emoji.animated, 20.0),
                },
                None => ReactionEmoji::Unicode(name),
            };
            let counts = r.counts();
            let (burst, colors) = (counts.burst > 0, flair::burst(r));
            let burst = burst.then(|| {
                let chip = Reaction { emoji: emoji.clone(), count: counts.burst, me: r.me_burst, burst: Some(colors) };
                (chip, r.emoji.clone())
            });
            // Nobody gave it: nothing but a server that counts otherwise says so.
            let plain = (counts.normal > 0 || burst.is_none())
                .then(|| (Reaction { emoji, count: counts.normal, me: r.me, burst: None }, r.emoji.clone()));
            [burst, plain].into_iter().flatten()
        };
        message.reactions.iter().flat_map(chips).collect::<Vec<_>>()
    });
    let (shown, given): (Vec<_>, Vec<_>) = shown
        .into_iter()
        .map(|(r, emoji)| {
            let burst = r.burst.is_some();
            (r, (emoji, burst))
        })
        .unzip();
    let bar = ReactionsBar::new(shown).on_toggle(move |i, _, cx| match given.get(i).cloned() {
        Some((emoji, true)) => crate::popups::super_reaction::toggle(channel, id, emoji, cx),
        Some((emoji, false)) => act(cx, |core| async move { core.toggle_reaction(channel, id, emoji).await }),
        None => {}
    });
    if can_add {
        bar.on_add(move |e, window, cx| popups::emoji::react(channel, id, e.position(), window, cx))
    } else {
        bar
    }
}

fn forward(parts: Vec<AnyElement>, cx: &App) -> AnyElement {
    let title = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .type_scale(Type::Small)
        .italic()
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .child(icon(Glyph::Forward, px(14.0)))
        .child(cx.t(t::FORWARDED));
    div()
        .flex()
        .w_full()
        .gap(px(10.0))
        .child(div().flex_none().w(px(3.0)).rounded_full().bg(color(ColorRole::OUTLINE_VARIANT)))
        .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.0)).child(title).children(parts))
        .into_any_element()
}

fn thread_link(thread: Thread, cx: &App) -> AnyElement {
    let m = cx.ui().metrics();
    let key = thread.key;
    div()
        .id("thread")
        .role(Role::Button)
        .aria_label(thread.name.clone())
        .tab_index(0)
        .flex()
        .max_w(px(440.0))
        .items_center()
        .gap(px(m.gap))
        .px(px(m.gap * 1.25))
        .py(px(m.gap * 0.75))
        .rounded(cx.ui().radius(12.0))
        .bg(color(ColorRole::SURFACE_CONTAINER))
        .cursor_pointer()
        .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.12)))
        .type_scale(Type::Label)
        .child(icon(Glyph::Thread, px(m.icon_small)))
        .child(div().min_w_0().truncate().child(thread.name))
        .child(
            div()
                .flex_none()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::PRIMARY))
                .child(t::thread_messages(cx.lang(), u64::from(thread.count))),
        )
        .child(icon(Glyph::ChevronRight, px(m.icon_small)))
        .on_click(move |_, _, cx| act(cx, |core| async move { core.go_to_channel(key).await }))
        .into_any_element()
}

fn only_you(channel: Key, id: Snowflake, cx: &App) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .type_scale(Type::Small)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .child(icon(Glyph::Visibility, px(14.0)))
        .child(cx.t(t::ONLY_YOU))
        .child(
            div()
                .id("dismiss")
                .role(Role::Button)
                .tab_index(0)
                .text_color(color(ColorRole::PRIMARY))
                .cursor_pointer()
                .hover(|s| s.underline())
                .child(cx.t(t::DISMISS))
                .on_click(move |_, _, cx| cx.core().dismiss_message(channel, id)),
        )
        .into_any_element()
}

/// Room for the pictures of a [`Preview`], in the panels that show some.
const PREVIEW: f32 = 320.0;

/// A message out of its conversation, for lists such as pins and results. A
/// click goes to it.
pub struct Preview {
    pub channel: Key,
    pub message: Rc<Message>,
    content: Rc<Content>,
    names: Rc<dyn TextResolver>,
}

/// Reads a message to show it with [`Preview::render`].
pub fn preview(channel: Key, message: Message, cx: &App) -> Option<Preview> {
    let content = cx.core().read(|s| Some(Content::new(s.instance(channel.instance)?, &message, &s.settings.chat)))?;
    Some(Preview {
        channel,
        message: Rc::new(message),
        content: Rc::new(content),
        names: super::content::names(channel),
    })
}

impl Preview {
    pub fn render(&self, cx: &App) -> MessageRow {
        let lang = cx.lang();
        let (author, flair) = cx.core().read(|s| {
            let message = &self.message;
            (author(s, self.channel, message, 40.0), worn(s, self.channel, message, 40.0, lang))
        });
        let time = format::local(super::rows::written_at(&self.message));
        let when = format::message_time(lang, &time, format::now().date());
        MessageRow::new(self.message.id.0, author.name, when, format::full(lang, &time))
            .author_color(author.color)
            .flair(flair)
            .role(author.role)
            .avatar(author.avatar)
            .tag(self.message.author.bot.then(|| cx.t(shell::APP_TAG)))
            .children(self.content.elements(self.channel, &self.names, None, PREVIEW, cx))
    }
}
