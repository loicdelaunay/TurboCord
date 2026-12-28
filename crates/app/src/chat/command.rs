//! A command being filled, in place of the message field.

use super::{
    slash::{self, Slash, kind},
    uploads::Pending,
};
use crate::{
    i18n::{Translate, bots as t},
    interactions,
    lookup::{self, Kind},
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    component::input::Input,
    prelude::*,
    *,
};
use serde_json::{Value, json};
use std::time::Duration;
use turbocord_core::{
    Key,
    client::{CommandOption, OptionValue},
};
use turbocord_model::gateway::Choice;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    composer::{Completion, CompletionIcon, CompletionItem},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// The user changed their mind, or the command left.
pub struct Closed;

struct Field {
    option: CommandOption,
    input: Entity<InputState>,
    /// Picked in a list: what is written stands for this.
    chosen: Option<(SharedString, Value)>,
    file: Option<Pending>,
    _events: Subscription,
}

pub struct CommandLine {
    channel: Key,
    slash: Slash,
    fields: Vec<Field>,
    active: usize,
    picks: Vec<(CompletionItem, Value)>,
    selected: usize,
    /// Closed with Escape until something else is typed.
    hidden: bool,
    scroll: ScrollHandle,
    /// Suggestions of the application for the active field, and the request that
    /// is under way.
    offered: Vec<Choice>,
    asked: Option<String>,
    asking: Option<Task<()>>,
    problem: Option<SharedString>,
    /// Holds the keyboard when there is no field to do it.
    focus: FocusHandle,
}

impl EventEmitter<Closed> for CommandLine {}

const SHOWN: usize = 25;
/// Asking the application at each letter would be too much.
const PAUSE: Duration = Duration::from_millis(300);

impl CommandLine {
    pub fn new(channel: Key, slash: Slash, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            channel,
            slash,
            fields: Vec::new(),
            active: 0,
            picks: Vec::new(),
            selected: 0,
            hidden: false,
            scroll: ScrollHandle::new(),
            offered: Vec::new(),
            asked: None,
            asking: None,
            problem: None,
            focus: cx.focus_handle(),
        };
        let required: Vec<_> = this.slash.options.iter().filter(|o| o.required).cloned().collect();
        for option in required {
            this.add(option, window, cx);
        }
        this.activate(0, window, cx);
        this
    }

    fn add(&mut self, option: CommandOption, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx));
        let events = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.typed(input, cx),
            InputEvent::Focus => {
                if let Some(i) = this.fields.iter().position(|f| f.input == *input).filter(|i| *i != this.active) {
                    (this.active, this.offered, this.asked) = (i, Vec::new(), None);
                    this.hidden = false;
                    this.suggest(cx);
                }
            }
            InputEvent::PressEnter { .. } => this.enter(window, cx),
            InputEvent::Blur => {}
        });
        self.fields.push(Field { option, input, chosen: None, file: None, _events: events });
    }

    /// Optional options not shown yet.
    fn others(&self) -> Vec<CommandOption> {
        let shown = |o: &&CommandOption| self.fields.iter().any(|f| f.option.name == o.name);
        self.slash.options.iter().filter(|o| !shown(o)).cloned().collect()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(field) = self.fields.get(self.active) {
            field.input.update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
    }

    /// Without any field, these keys come here.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.fields.is_empty() {
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.run(window, cx),
            "tab" => self.tab(window, cx),
            "escape" | "backspace" => cx.emit(Closed),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index;
        (self.offered, self.asked, self.asking, self.hidden) = (Vec::new(), None, None, false);
        self.focus(window, cx);
        self.suggest(cx);
    }

    fn typed(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let text = input.read(cx).value();
        if let Some(field) = self.fields.iter_mut().find(|f| f.input == *input) {
            field.chosen.take_if(|(label, _)| *label != text);
        }
        (self.problem, self.selected, self.hidden) = (None, 0, false);
        self.suggest(cx);
        self.ask(cx);
    }

    /// What can be picked for the active field.
    fn suggest(&mut self, cx: &mut Context<Self>) {
        self.picks.clear();
        cx.notify();
        let Some(field) = self.fields.get(self.active).filter(|f| f.chosen.is_none()) else { return };
        let option = &field.option;
        let text = field.input.read(cx).value().trim().to_lowercase();
        let plain = |label: String, value| {
            (CompletionItem::new(CompletionIcon::Glyph(Glyph::ChevronRight), label, None), value)
        };
        let choice = |c: &Choice| (slash::localized(&c.name, &c.name_localized).to_owned(), c.value.clone());
        let people = |kind: &Kind, cx: &App| {
            let found = cx.core().read(|s| lookup::find(s, self.channel, kind, &text, SHOWN));
            found.iter().map(|f| (f.item(), json!(f.id))).collect::<Vec<_>>()
        };
        self.picks = match option.kind {
            _ if !option.choices.is_empty() => {
                let named = option.choices.iter().map(choice).filter(|(name, _)| name.to_lowercase().contains(&text));
                named.map(|(name, value)| plain(name, value)).take(SHOWN).collect()
            }
            _ if option.autocomplete => {
                self.offered.iter().map(choice).map(|(name, value)| plain(name, value)).take(SHOWN).collect()
            }
            kind::BOOLEAN => {
                let both = [(cx.t(t::TRUE), true), (cx.t(t::FALSE), false)].into_iter();
                let named = both.filter(|(name, _)| name.to_lowercase().starts_with(&text));
                named.map(|(name, value)| plain(name.to_string(), json!(value))).collect()
            }
            kind::USER => people(&Kind::User, cx),
            kind::ROLE => people(&Kind::Role, cx),
            kind::MENTIONABLE => people(&Kind::Mentionable, cx),
            kind::CHANNEL => {
                let kinds = option.channel_types.iter().map(|k| turbocord_model::ChannelKind::from_code(*k)).collect();
                people(&Kind::Channel(kinds), cx)
            }
            _ => Vec::new(),
        };
        if matches!(option.kind, kind::USER | kind::MENTIONABLE) && self.picks.len() < SHOWN {
            lookup::ask(self.channel, &text, cx);
        }
    }

    /// Members arrived: some may be the ones wanted.
    pub fn members_changed(&mut self, cx: &mut Context<Self>) {
        let people = self.fields.get(self.active).map(|f| f.option.kind);
        if people.is_some_and(|k| matches!(k, kind::USER | kind::MENTIONABLE)) {
            let text = |this: &Self, cx: &App| this.fields.get(this.active).map(|f| f.input.read(cx).value());
            let known = self.picks.len();
            // Not asking again for the answer just received.
            if text(self, cx).is_some() {
                self.suggest(cx);
            }
            self.selected = if self.picks.len() == known { self.selected } else { 0 };
        }
    }

    /// Asks the application, once the user pauses.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let wanted = self.fields.get(self.active).is_some_and(|f| f.option.autocomplete);
        if !wanted {
            return;
        }
        self.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let request = this.update(cx, |this, cx| {
                let options = this.slash.wrap(this.partial(cx));
                let (core, command) = (cx.core().clone(), this.slash.command().clone());
                let channel = this.channel;
                async move { core.autocomplete(channel, command, options).await }
            });
            let Ok(request) = request else { return };
            if let Ok(nonce) = request.await {
                let _ = this.update(cx, |this, _| this.asked = Some(nonce));
            }
        }));
    }

    /// What is written so far, for suggestions: nothing is checked.
    fn partial(&self, cx: &App) -> Vec<OptionValue> {
        let filled = self.fields.iter().enumerate().filter(|(_, f)| f.option.kind != kind::FILE);
        filled
            .filter_map(|(i, f)| {
                let text = f.input.read(cx).value();
                let focused = i == self.active;
                let value = f
                    .chosen
                    .as_ref()
                    .map(|(_, v)| v.clone())
                    .or_else(|| (focused || !text.is_empty()).then(|| json!(text.as_ref())))?;
                Some(OptionValue {
                    kind: f.option.kind,
                    name: f.option.name.clone(),
                    value: Some(value),
                    options: Vec::new(),
                    focused,
                })
            })
            .collect()
    }

    /// The application answers. The answer may come before the end of the request.
    pub fn offered(&mut self, nonce: Option<&str>, choices: Vec<Choice>, cx: &mut Context<Self>) {
        if self.asked.is_none() || nonce.is_none() || self.asked.as_deref() == nonce {
            self.offered = choices;
            self.suggest(cx);
        }
    }

    // ---- Keys ----

    /// Whether the arrows move in the list.
    fn is_open(&self) -> bool {
        !self.hidden && !self.picks.is_empty()
    }

    pub fn move_by(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        if !self.is_open() {
            return false;
        }
        self.selected = (self.selected as isize + step).rem_euclid(self.picks.len() as isize) as usize;
        self.scroll.scroll_to_item(self.selected + 1);
        cx.notify();
        true
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((item, value)) = self.picks.get(index).cloned() else { return };
        if let Some(field) = self.fields.get_mut(self.active) {
            field.chosen = Some((item.title.clone(), value));
            let end = item.title.len();
            field.input.update(cx, |input, cx| {
                input.set_value(item.title, window, cx);
                input.set_selected_range(end..end, cx);
            });
        }
        self.problem = None;
        self.next(1, window, cx);
    }

    /// Goes to the next field. After the last one, stays there.
    pub fn next(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.active.saturating_add_signed(step).min(self.fields.len().saturating_sub(1));
        self.activate(target, window, cx);
    }

    /// Tab: takes the suggestion, moves on, or opens the next optional option.
    pub fn tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let empty = self.fields.get(self.active).is_none_or(|f| f.input.read(cx).value().is_empty());
        if self.is_open() && !empty {
            return self.pick(self.selected, window, cx);
        }
        if self.active + 1 >= self.fields.len()
            && let Some(option) = self.others().into_iter().next()
        {
            self.add(option, window, cx);
            return self.activate(self.fields.len() - 1, window, cx);
        }
        self.next(1, window, cx);
    }

    pub fn escape(&mut self, cx: &mut Context<Self>) {
        if self.is_open() {
            self.hidden = true;
            cx.notify();
        } else {
            cx.emit(Closed);
        }
    }

    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.fields.get(self.active);
        let written = field.is_some_and(|f| f.chosen.is_none() && !f.input.read(cx).value().is_empty());
        let needed = field.is_some_and(|f| f.option.required && f.chosen.is_none());
        if self.is_open() && (written || needed) {
            return self.pick(self.selected, window, cx);
        }
        self.run(window, cx);
    }

    /// Backspace in an empty field takes its option away, or gives up.
    fn backspace(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(field) = self.fields.get(index) else { return false };
        if !field.input.read(cx).value().is_empty() {
            return false;
        }
        if field.option.required {
            if index > 0 {
                self.activate(index - 1, window, cx);
            } else {
                cx.emit(Closed);
            }
        } else {
            self.fields.remove(index);
            self.activate(index.saturating_sub(1), window, cx);
        }
        true
    }

    // ---- Sending ----

    fn values(&self, cx: &App) -> Result<Vec<OptionValue>, (usize, String)> {
        let lang = cx.lang();
        let mut values = Vec::new();
        let mut files = 0;
        for (i, field) in self.fields.iter().enumerate() {
            let option = &field.option;
            let text = field.input.read(cx).value();
            let value = if option.kind == kind::FILE {
                match &field.file {
                    Some(_) => {
                        files += 1;
                        json!(files - 1)
                    }
                    None if option.required => return Err((i, t::missing(lang, &option.name))),
                    None => continue,
                }
            } else if let Some((_, value)) = &field.chosen {
                value.clone()
            } else if text.trim().is_empty() {
                if option.required {
                    return Err((i, t::missing(lang, &option.name)));
                }
                continue;
            } else {
                slash::read(option, &text, lang).map_err(|e| (i, format!("{} — {e}", option.name)))?
            };
            let (kind, name) = (option.kind, option.name.clone());
            values.push(OptionValue { kind, name, value: Some(value), options: Vec::new(), focused: false });
        }
        Ok(values)
    }

    pub fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.values(cx) {
            Ok(values) => {
                let files = self.fields.iter_mut().filter_map(|f| f.file.take()).map(|f| f.upload).collect();
                let options = self.slash.wrap(values);
                interactions::command(self.channel, self.slash.command().clone(), options, files, None, cx);
                cx.emit(Closed);
            }
            Err((field, problem)) => {
                self.activate(field, window, cx);
                self.problem = Some(problem.into());
            }
        }
    }

    fn browse(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = this
                    .update(cx, |this, cx| this.attach(Some(index), paths.first().and_then(|p| Pending::file(p)), cx));
            }
        })
        .detach();
    }

    /// Gives a file to an option, the first empty one unless told which.
    pub fn attach(&mut self, index: Option<usize>, file: Option<Pending>, cx: &mut Context<Self>) {
        let index = index.or_else(|| self.fields.iter().position(|f| f.option.kind == kind::FILE && f.file.is_none()));
        if let (Some(field), Some(file)) = (index.and_then(|i| self.fields.get_mut(i)), file) {
            field.file = Some(file);
            self.problem = None;
            cx.notify();
        }
    }

    // ---- Drawing ----

    /// The list above the field, and what the active option is about.
    pub fn completion(&self, cx: &Context<Self>) -> Option<Completion> {
        let field = self.fields.get(self.active)?;
        let option = &field.option;
        let description = slash::localized(&option.description, &option.description_localized);
        let name = slash::localized(&option.name, &option.name_localized);
        let title = if description.is_empty() { name.to_owned() } else { format!("{name} — {description}") };
        let items = if self.is_open() { self.picks.iter().map(|(item, _)| item.clone()).collect() } else { Vec::new() };
        let this = cx.weak_entity();
        Some(Completion::new(title, items, self.selected).track_scroll(&self.scroll).on_pick(move |i, window, cx| {
            let _ = this.update(cx, |this, cx| this.pick(i, window, cx));
        }))
    }

    pub fn notice(&self) -> Option<SharedString> {
        self.problem.clone()
    }

    pub fn can_send(&self, cx: &App) -> bool {
        self.values(cx).is_ok()
    }

    fn field(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let field = &self.fields[index];
        let m = *cx.ui().metrics();
        let active = index == self.active;
        let text = field.input.read(cx).value();
        // As wide as what is in it, for the options to stand in line.
        let width = (text.chars().count() as f32 * 8.5 + 16.0).clamp(56.0, 320.0);
        let name = slash::localized(&field.option.name, &field.option.name_localized).to_owned();
        let edge = if active { ColorRole::PRIMARY } else { ColorRole::OUTLINE_VARIANT };
        let content = if field.option.kind == kind::FILE {
            let label = field.file.as_ref().map_or_else(|| cx.t(t::CHOOSE_FILE), |f| f.upload.filename.clone().into());
            div()
                .id("file")
                .role(Role::Button)
                .flex()
                .items_center()
                .gap(px(4.0))
                .max_w(px(220.0))
                .px(px(6.0))
                .cursor_pointer()
                .text_color(color(ColorRole::PRIMARY))
                .child(icon(Glyph::Attach, px(m.icon_small)))
                .child(div().min_w_0().truncate().child(label))
                // The keyboard stays there, for Enter and Tab.
                .child(
                    div()
                        .w(px(1.0))
                        .overflow_hidden()
                        .child(Input::new(&field.input).appearance(false).bordered(false).p_0()),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.browse(index, window, cx)))
                .into_any_element()
        } else {
            div()
                .w(px(width))
                .px(px(6.0))
                .when(field.chosen.is_some(), |d| d.text_color(color(ColorRole::PRIMARY)))
                .child(Input::new(&field.input).appearance(false).bordered(false).p_0())
                .into_any_element()
        };
        div()
            .id(("option", index))
            .flex()
            .flex_none()
            .max_w_full()
            .items_center()
            .rounded(cx.ui().radius(6.0))
            .border_1()
            .border_color(color(edge))
            .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "backspace" && this.backspace(index, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .px(px(6.0))
                    .rounded_l(cx.ui().radius(5.0))
                    .bg(color(ColorRole::SECONDARY_CONTAINER))
                    .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                    .child(name),
            )
            .child(content)
            .into_any_element()
    }
}

impl Render for CommandLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let fields: Vec<_> = (0..self.fields.len()).map(|i| self.field(i, cx)).collect();
        let others = self.others().into_iter().enumerate().map(|(i, option)| {
            let name = slash::localized(&option.name, &option.name_localized).to_owned();
            div()
                .id(("optional", i))
                .role(Role::Button)
                .flex_none()
                .px(px(6.0))
                .rounded(cx.ui().radius(6.0))
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.1)))
                .child(format!("+ {name}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add(option.clone(), window, cx);
                    this.activate(this.fields.len() - 1, window, cx);
                }))
        });
        let others: Vec<_> = others.collect();
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .py(px(m.gap * 0.5))
            .type_scale(Type::Body)
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(format!("/{}", self.slash.name)))
            .children(fields)
            .children(others)
            .child(div().flex_1())
            .child(
                IconBtn::new("cancel-command", Glyph::Close, cx.tr(turbocord_ui::Label::Cancel))
                    .size(24.0)
                    .icon_size(16.0)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
            )
    }
}
