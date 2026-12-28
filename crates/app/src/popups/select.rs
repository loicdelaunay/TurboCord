//! What a menu of an application offers: choices, people, roles or channels.

use crate::{
    i18n::{Translate, bots as t},
    images,
    lookup::{self, Kind},
    overlay,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::rc::Rc;
use turbocord_core::Key;
use turbocord_model::component::{Component, SelectDefault, SelectOption};
use turbocord_ui::{
    UiExt,
    composer::CompletionIcon,
    controls::{Emphasis, SearchBox, button},
    icons::{Glyph, icon},
    media::{Fit, Picture},
    theme::{ColorRole, Type, TypeExt, color, readable, tint},
};

/// Values and labels.
pub type Chosen = Vec<(String, SharedString)>;

#[derive(Clone)]
enum Source {
    Options(Rc<Vec<SelectOption>>),
    Known(Kind),
}

/// A menu, ready to be opened.
#[derive(Clone)]
pub struct Choices {
    pub hint: Option<SharedString>,
    source: Source,
    pub min: usize,
    pub max: usize,
    /// Chosen by the application in advance.
    pub defaults: Vec<String>,
}

impl Choices {
    /// `None` for what is not a menu.
    pub fn new(component: &Component) -> Option<Self> {
        let known = |kind, hint: &Option<String>, min: u32, max: u32, defaults: &[SelectDefault]| Self {
            hint: hint.clone().filter(|h| !h.is_empty()).map(Into::into),
            source: Source::Known(kind),
            min: min as usize,
            max: max as usize,
            defaults: defaults.iter().map(|d| d.id.to_string()).collect(),
        };
        Some(match component {
            Component::StringSelect(s) => Self {
                hint: s.placeholder.clone().filter(|h| !h.is_empty()).map(Into::into),
                source: Source::Options(Rc::new(s.options.clone())),
                min: s.min_values.0 as usize,
                max: s.max_values.0 as usize,
                defaults: s.options.iter().filter(|o| o.default).map(|o| o.value.clone()).collect(),
            },
            Component::UserSelect(s) => {
                known(Kind::User, &s.placeholder, s.min_values.0, s.max_values.0, &s.default_values)
            }
            Component::RoleSelect(s) => {
                known(Kind::Role, &s.placeholder, s.min_values.0, s.max_values.0, &s.default_values)
            }
            Component::MentionableSelect(s) => {
                known(Kind::Mentionable, &s.placeholder, s.min_values.0, s.max_values.0, &s.default_values)
            }
            Component::ChannelSelect(s) => {
                let kind = Kind::Channel(s.channel_types.clone());
                known(kind, &s.placeholder, s.min_values.0, s.max_values.0, &s.default_values)
            }
            _ => return None,
        })
    }

    /// The label of something chosen in advance.
    pub fn label(&self, place: Key, value: &str, cx: &App) -> Option<SharedString> {
        match &self.source {
            Source::Options(options) => options.iter().find(|o| o.value == value).map(|o| o.label.clone().into()),
            Source::Known(kind) => {
                let id = value.parse().ok()?;
                let found = cx.core().read(|s| match kind {
                    Kind::Channel(_) => lookup::channel(s, place.with(id)),
                    _ => lookup::person(s, place, id).or_else(|| lookup::role(s, place, id)),
                });
                Some(found?.name)
            }
        }
    }

    pub fn defaults(&self, place: Key, cx: &App) -> Chosen {
        let named = |v: &String| Some((v.clone(), self.label(place, v, cx)?));
        self.defaults.iter().filter_map(named).collect()
    }
}

struct Line {
    value: String,
    label: SharedString,
    detail: Option<SharedString>,
    icon: Option<CompletionIcon>,
    color: Option<u32>,
}

type OnChosen = Rc<dyn Fn(Chosen, &mut Window, &mut App)>;

struct Select {
    place: Key,
    choices: Choices,
    query: Entity<InputState>,
    chosen: Chosen,
    selected: usize,
    done: OnChosen,
    _typed: Subscription,
    _follow: Subscription,
}

const SHOWN: usize = 25;

/// Opens a menu; `done` receives what was chosen, unless the user gives up.
pub fn open(
    place: Key,
    choices: Choices,
    chosen: Chosen,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(Chosen, &mut Window, &mut App) + 'static,
) {
    let view = cx.new(|cx| {
        let hint = cx.t(t::FIND);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed =
            cx.subscribe_in(&query, window, |this: &mut Select, query, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.selected = 0;
                    if matches!(this.choices.source, Source::Known(Kind::User | Kind::Mentionable)) {
                        lookup::ask(this.place, &query.read(cx).value(), cx);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(line) = this.lines(cx).into_iter().nth(this.selected) {
                        this.toggle(line.value, line.label, window, cx);
                    }
                }
                _ => {}
            });
        let follow = crate::bridge::follow(cx, |_, batch, cx| {
            if batch.any(|c| matches!(c, turbocord_core::Change::Members(_))) {
                cx.notify();
            }
        });
        Select { place, choices, query, chosen, selected: 0, done: Rc::new(done), _typed: typed, _follow: follow }
    });
    overlay::popup(view.clone(), at, Anchor::TopLeft, window, cx);
    view.read(cx).query.clone().update(cx, |query, cx| query.focus(window, cx));
}

impl Select {
    fn lines(&self, cx: &App) -> Vec<Line> {
        let text = self.query.read(cx).value().trim().to_lowercase();
        match &self.choices.source {
            Source::Options(options) => cx.core().read(|s| {
                let wanted = options.iter().filter(|o| o.label.to_lowercase().contains(&text));
                let line = |o: &SelectOption| {
                    let icon = o.emoji.as_ref().and_then(|e| match e.id {
                        Some(id) => {
                            Some(CompletionIcon::Image(images::emoji(s, self.place.instance, id, e.animated, 24.0)))
                        }
                        None => e.name.clone().map(|name| CompletionIcon::Emoji(name.into())),
                    });
                    Line {
                        value: o.value.clone(),
                        label: o.label.clone().into(),
                        detail: o.description.clone().filter(|d| !d.is_empty()).map(Into::into),
                        icon,
                        color: None,
                    }
                };
                wanted.map(line).take(SHOWN).collect()
            }),
            Source::Known(kind) => {
                let found = cx.core().read(|s| lookup::find(s, self.place, kind, &text, SHOWN));
                let line = |f: lookup::Found| Line {
                    value: f.id.to_string(),
                    label: f.name,
                    detail: f.detail,
                    icon: Some(f.icon),
                    color: f.color,
                };
                found.into_iter().map(line).collect()
            }
        }
    }

    fn toggle(&mut self, value: String, label: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.choices.max <= 1 {
            self.chosen = vec![(value, label)];
            // Nothing to confirm when there is only one choice.
            return self.finish(window, cx);
        }
        match self.chosen.iter().position(|(v, _)| *v == value) {
            Some(i) => _ = self.chosen.remove(i),
            None if self.chosen.len() < self.choices.max => self.chosen.push((value, label)),
            None => {}
        }
        cx.notify();
    }

    fn finish(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chosen.len() < self.choices.min {
            return;
        }
        let (done, chosen) = (self.done.clone(), self.chosen.clone());
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            done(chosen, window, cx);
        });
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.lines(cx).len();
        let step = match event.keystroke.key.as_str() {
            "down" => 1,
            "up" => count.saturating_sub(1),
            _ => return,
        };
        cx.stop_propagation();
        if count > 0 {
            self.selected = (self.selected + step) % count;
            cx.notify();
        }
    }
}

impl Render for Select {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let several = self.choices.max > 1;
        let lines = self.lines(cx);
        let empty = lines.is_empty();
        let row = m.list_row.min(40.0);
        let rows = lines.into_iter().enumerate().map(|(i, line)| {
            let on = self.chosen.iter().any(|(v, _)| *v == line.value);
            let leading = line.icon.map(|kind| {
                let side = row * 0.6;
                let picture = match kind {
                    CompletionIcon::Glyph(glyph) => icon(glyph, px(m.icon_small)).into_any_element(),
                    CompletionIcon::Emoji(emoji) => turbocord_ui::base::emoji_glyph(emoji, side, cx).into_any_element(),
                    CompletionIcon::Image(source) => {
                        Picture::square("image", source, side).fit(Fit::Contain).into_any_element()
                    }
                    CompletionIcon::Avatar(source) => {
                        turbocord_ui::avatar::Avatar::new("avatar", line.label.clone(), side)
                            .image(source)
                            .into_any_element()
                    }
                };
                div().flex().flex_none().justify_center().w(px(side)).child(picture)
            });
            let (value, label) = (line.value, line.label.clone());
            div()
                .id(("choice", i))
                .role(Role::ListBoxOption)
                .aria_label(line.label.clone())
                .aria_selected(on)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(m.gap))
                .min_h(px(row))
                .px(px(m.gap))
                .py(px(3.0))
                .rounded(cx.ui().radius(8.0))
                .cursor_pointer()
                .when(on, |d| d.bg(color(ColorRole::SECONDARY_CONTAINER)))
                .when(i == self.selected, |d| d.bg(tint(ColorRole::ON_SURFACE, 0.12)))
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.12)))
                .children(leading)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div().truncate().when_some(line.color, |d, c| d.text_color(readable(c))).child(line.label),
                        )
                        .children(line.detail.map(|d| {
                            div()
                                .truncate()
                                .type_scale(Type::Small)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(d)
                        })),
                )
                .when(on, |d| d.child(icon(Glyph::Check, px(m.icon_small))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.selected = i;
                    this.toggle(value.clone(), label.clone(), window, cx);
                }))
        });
        let rows: Vec<_> = rows.collect();
        let confirm = several.then(|| {
            let ready = self.chosen.len() >= self.choices.min;
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .px(px(m.gap))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(format!("{} / {}", self.chosen.len(), self.choices.max))
                .child(
                    button("confirm", cx.t(t::CONFIRM), Emphasis::Filled, cx)
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| this.finish(window, cx))),
                )
        });
        div()
            .flex()
            .flex_col()
            .w(px(340.0))
            .max_h(px(420.0))
            .p(px(m.gap))
            .gap(px(m.gap * 0.75))
            .rounded(cx.ui().radius(12.0))
            .shadow_lg()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .text_color(color(ColorRole::ON_SURFACE))
            .type_scale(Type::Body)
            .capture_key_down(cx.listener(Self::key))
            .child(SearchBox::new("query", &self.query))
            .child(
                div()
                    .id("choices")
                    .role(Role::ListBox)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(1.0))
                    .overflow_y_scroll()
                    .children(rows)
                    .when(empty, |d| {
                        d.child(
                            div()
                                .p(px(m.padding))
                                .text_center()
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(cx.t(t::NOTHING)),
                        )
                    }),
            )
            .children(confirm)
    }
}
