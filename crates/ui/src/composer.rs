//! Where messages are written.

use crate::avatar::Avatar;
use crate::base::{IconBtn, OnClick, OnIndex, StatesExt, Tone, emoji_glyph, floating};
use crate::channels::{Typist, typing_avatars};
use crate::icons::{Glyph, icon};
use crate::media::{Fit, Picture, Source};
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, text_px, tint};
use gpui_kit::base::input::TextareaState;
use gpui_kit::component::input::Textarea;
use gpui_kit::{prelude::*, *};
use std::rc::Rc;

type OnButton = Rc<dyn Fn(ComposerButton, &ClickEvent, &mut Window, &mut App)>;

/// A file about to be sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    pub name: SharedString,
    /// Its size, or why it cannot be sent.
    pub detail: SharedString,
    pub preview: Option<Source>,
    /// From 0 to 1 while it is being sent.
    pub progress: Option<f32>,
    pub failed: bool,
}

/// What the composer is doing besides writing a new message.
#[derive(Clone, Debug, PartialEq)]
pub enum ComposerMode {
    Reply(SharedString),
    Edit,
}

/// Buttons of the composer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComposerButton {
    Attach,
    Gif,
    Sticker,
    Emoji,
}

/// The rounded field, what is attached to it and its buttons. The application
/// owns the text state and reads it when asked to send.
#[derive(IntoElement)]
pub struct Composer {
    id: ElementId,
    state: Entity<TextareaState>,
    uploads: Vec<Upload>,
    mode: Option<ComposerMode>,
    buttons: Vec<ComposerButton>,
    can_send: bool,
    /// Replaces the field: no permission, slow mode...
    blocked: Option<SharedString>,
    completion: Option<Completion>,
    typing: Option<(Vec<Typist>, SharedString)>,
    notice: Option<SharedString>,
    on_button: Option<OnButton>,
    on_send: Option<OnClick>,
    on_cancel: Option<OnClick>,
    on_remove_upload: Option<OnIndex>,
}

impl Composer {
    /// Give the state its placeholder, `auto_grow` and `submit_on_enter`.
    pub fn new(id: impl Into<ElementId>, state: &Entity<TextareaState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            uploads: Vec::new(),
            mode: None,
            buttons: vec![ComposerButton::Attach, ComposerButton::Gif, ComposerButton::Sticker, ComposerButton::Emoji],
            can_send: false,
            blocked: None,
            completion: None,
            typing: None,
            notice: None,
            on_button: None,
            on_send: None,
            on_cancel: None,
            on_remove_upload: None,
        }
    }

    pub fn uploads(mut self, uploads: Vec<Upload>) -> Self {
        self.uploads = uploads;
        self
    }

    pub fn mode(mut self, mode: Option<ComposerMode>) -> Self {
        self.mode = mode;
        self
    }

    pub fn buttons(mut self, buttons: Vec<ComposerButton>) -> Self {
        self.buttons = buttons;
        self
    }

    pub fn can_send(mut self, can_send: bool) -> Self {
        self.can_send = can_send;
        self
    }

    pub fn blocked(mut self, reason: Option<SharedString>) -> Self {
        self.blocked = reason;
        self
    }

    /// Suggestions above the field.
    pub fn completion(mut self, completion: Option<Completion>) -> Self {
        self.completion = completion;
        self
    }

    /// People typing here, and the sentence that names them.
    pub fn typing(mut self, typists: Vec<Typist>, sentence: impl Into<SharedString>) -> Self {
        self.typing = (!typists.is_empty()).then(|| (typists, sentence.into()));
        self
    }

    /// A few words under the field, on the right: slow mode, length.
    pub fn notice(mut self, notice: Option<SharedString>) -> Self {
        self.notice = notice;
        self
    }

    pub fn on_button(mut self, f: impl Fn(ComposerButton, &ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_button = Some(Rc::new(f));
        self
    }

    /// The send button. The Enter key is an event of the text state.
    pub fn on_send(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_send = Some(Box::new(f));
        self
    }

    /// Leaves the reply or the edition.
    pub fn on_cancel(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Box::new(f));
        self
    }

    pub fn on_remove_upload(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_remove_upload = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Composer {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let height = m.composer_height;
        let radius = cx.ui().radius((height / 2.0).min(24.0));
        let button_side = (height - 8.0).min(40.0);
        let on_button = self.on_button;
        let button = |kind: ComposerButton, cx: &App| {
            let (glyph, label) = match kind {
                ComposerButton::Attach => (Glyph::AddCircle, Label::Attach),
                ComposerButton::Gif => (Glyph::Gif, Label::Gif),
                ComposerButton::Sticker => (Glyph::Sticker, Label::Sticker),
                ComposerButton::Emoji => (Glyph::Emoji, Label::Emoji),
            };
            let on_button = on_button.clone();
            IconBtn::new(("composer", kind as usize), glyph, cx.tr(label))
                .size(button_side)
                .icon_size(m.icon)
                .when_some(on_button, |b, f| b.on_click(move |e, window, cx| f(kind, e, window, cx)))
        };
        let blocked = self.blocked.is_some();
        let leading = self.buttons.contains(&ComposerButton::Attach).then(|| button(ComposerButton::Attach, cx));
        let trailing: Vec<_> =
            self.buttons.iter().filter(|b| **b != ComposerButton::Attach).map(|b| button(*b, cx)).collect();
        let send = self.on_send.map(|f| {
            IconBtn::new("send", Glyph::Send, cx.tr(Label::Send))
                .size(button_side)
                .icon_size(m.icon)
                .tone(if self.can_send { Tone::Filled } else { Tone::Standard })
                .disabled(!self.can_send)
                .on_click(f)
        });

        let mode = self.mode.map(|mode| {
            let (glyph, text) = match mode {
                ComposerMode::Reply(name) => (Glyph::Reply, cx.tr(Label::ReplyingTo(name))),
                ComposerMode::Edit => (Glyph::Edit, cx.tr(Label::EditingMessage)),
            };
            div()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .px(px(m.padding))
                .py(px(3.0))
                .rounded_t(radius)
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .type_scale(Type::Small)
                .text_color(muted)
                .child(icon(glyph, px(14.0)))
                .child(div().flex_1().min_w_0().truncate().child(text))
                .children(self.on_cancel.map(|f| {
                    IconBtn::new("cancel", Glyph::Close, cx.tr(Label::Cancel)).size(22.0).icon_size(14.0).on_click(f)
                }))
        });
        let tray = (!self.uploads.is_empty()).then(|| {
            let cards: Vec<_> = self
                .uploads
                .into_iter()
                .enumerate()
                .map(|(i, upload)| upload_card(i, upload, self.on_remove_upload.clone(), cx))
                .collect();
            div()
                .id("tray")
                .flex()
                .gap(px(m.gap))
                .p(px(m.gap))
                .overflow_x_scroll()
                .border_b_1()
                .border_color(color(ColorRole::OUTLINE_VARIANT))
                .children(cards)
        });
        // The field has a text size of its own, which would not follow the messages.
        let text = text_px(if m.composer_height < 36.0 { 14.0 } else { 15.0 });
        let field =
            match self.blocked {
                Some(reason) => div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .min_h(px(height))
                    .px(px(m.padding))
                    .text_color(muted)
                    .child(icon(Glyph::Lock, px(m.icon_small)))
                    .child(div().min_w_0().child(reason)),
                None => div()
                    .flex()
                    .items_end()
                    .min_h(px(height))
                    .px(px(4.0))
                    .gap(px(2.0))
                    .child(div().flex().py(px((height - button_side) / 2.0)).children(leading))
                    .child(div().flex().flex_1().min_w_0().min_h(px(height)).items_center().px(px(4.0)).child(
                        Textarea::new(&self.state).appearance(false).bordered(false).p_0().w_full().text_size(text),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(px(2.0))
                            .py(px((height - button_side) / 2.0))
                            .children(trailing)
                            .children(send),
                    ),
            };
        let completion = self.completion.filter(|_| !blocked).map(|c| {
            div().absolute().left(px(m.padding)).right(px(m.padding)).bottom(relative(1.0)).pb(px(6.0)).child(c)
        });
        // Always there, so that the messages above do not move when someone types.
        let typing = div().flex().items_center().w_full().h(text_px(20.0)).px(px(m.gap)).gap(px(6.0));
        let notice = self.notice.map(|n| div().flex_none().type_scale(Type::Small).text_color(muted).child(n));
        let typing = typing
            .children(self.typing.map(|(typists, sentence)| {
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(px(6.0))
                    .type_scale(Type::Small)
                    .text_color(muted)
                    .child(typing_avatars("typing", &typists, 14.0, cx))
                    .child(div().min_w_0().truncate().child(sentence))
            }))
            .child(div().flex_1())
            .children(notice);
        div()
            .id(self.id)
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .px(px(m.padding))
            .children(completion.map(deferred))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .rounded(radius)
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .text_size(text)
                    .line_height(text_px(21.0))
                    .children(mode)
                    .children(tray)
                    .child(field),
            )
            .child(typing)
    }
}

fn upload_card(index: usize, upload: Upload, on_remove: Option<OnIndex>, cx: &App) -> impl IntoElement {
    const WIDTH: f32 = 132.0;
    const PREVIEW: f32 = 76.0;
    let radius = cx.ui().radius(10.0);
    let ink = if upload.failed { ColorRole::ERROR } else { ColorRole::ON_SURFACE_VARIANT };
    let preview = match upload.preview {
        Some(source) => Picture::new("preview", source, size(px(WIDTH), px(PREVIEW))).radius(radius).into_any_element(),
        None => div()
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .h(px(PREVIEW))
            .rounded(radius)
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .text_color(color(ColorRole::PRIMARY))
            .child(icon(crate::content::glyph_for(&upload.name), px(32.0)))
            .into_any_element(),
    };
    let progress = upload.progress.map(|progress| {
        div()
            .absolute()
            .left(px(6.0))
            .right(px(6.0))
            .top(px(PREVIEW - 10.0))
            .h(px(4.0))
            .rounded_full()
            .bg(tint(ColorRole::SCRIM, 0.5))
            .child(div().h_full().w(relative(progress.clamp(0.0, 1.0))).rounded_full().bg(color(ColorRole::PRIMARY)))
    });
    div()
        .id(("upload", index))
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(WIDTH))
        .child(preview)
        .children(progress)
        .child(
            div()
                .pt(px(3.0))
                .truncate()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE))
                .child(upload.name),
        )
        .child(div().truncate().type_scale(Type::Tiny).text_color(color(ink)).child(upload.detail))
        .children(on_remove.map(|f| {
            div().absolute().top(px(4.0)).right(px(4.0)).child(
                IconBtn::new("remove", Glyph::Close, cx.tr(Label::RemoveAttachment))
                    .size(24.0)
                    .icon_size(16.0)
                    .tone(Tone::Tonal)
                    .on_click(move |_, window, cx| f(index, window, cx)),
            )
        }))
}

/// What a suggestion shows on its left.
#[derive(Clone, Debug, PartialEq)]
pub enum CompletionIcon {
    Glyph(Glyph),
    /// A Unicode emoji.
    Emoji(SharedString),
    Image(Source),
    Avatar(Option<Source>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompletionItem {
    pub icon: CompletionIcon,
    pub title: SharedString,
    pub detail: Option<SharedString>,
}

/// Suggestions for a mention, a channel, an emoji or a command. The application
/// moves the selection when it receives the arrow keys.
#[derive(IntoElement)]
pub struct Completion {
    title: SharedString,
    items: Vec<CompletionItem>,
    selected: usize,
    on_pick: Option<OnIndex>,
}

impl Completion {
    pub fn new(title: impl Into<SharedString>, items: Vec<CompletionItem>, selected: usize) -> Self {
        Self { title: title.into(), items, selected, on_pick: None }
    }

    pub fn on_pick(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Completion {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let height = m.list_row.min(44.0) * 0.9;
        let side = (height * 0.62).round();
        let rows: Vec<_> = self
            .items
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let leading = match item.icon {
                    CompletionIcon::Glyph(glyph) => icon(glyph, px(m.icon_small)).into_any_element(),
                    CompletionIcon::Emoji(emoji) => emoji_glyph(emoji, side, cx).into_any_element(),
                    CompletionIcon::Image(source) => {
                        Picture::square("image", source, side).fit(Fit::Contain).into_any_element()
                    }
                    CompletionIcon::Avatar(source) => {
                        Avatar::new("avatar", item.title.clone(), side).image(source).into_any_element()
                    }
                };
                let selected = i == self.selected;
                let container = selected.then_some(ColorRole::SECONDARY_CONTAINER);
                let content = if selected { ColorRole::ON_SECONDARY_CONTAINER } else { ColorRole::ON_SURFACE };
                div()
                    .id(("suggestion", i))
                    .role(Role::ListBoxOption)
                    .aria_label(item.title.clone())
                    .aria_selected(selected)
                    .flex()
                    .items_center()
                    .h(px(height))
                    .mx(px(4.0))
                    .px(px(m.gap))
                    .gap(px(m.gap))
                    .rounded(cx.ui().radius(8.0))
                    .when_some(container, |d, c| d.bg(color(c)))
                    .text_color(color(content))
                    .states(container, content)
                    .child(div().flex().flex_none().justify_center().w(px(side)).child(leading))
                    .child(div().flex_none().max_w(relative(0.6)).truncate().child(item.title))
                    .children(item.detail.map(|d| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(d)
                    }))
                    .when_some(self.on_pick.clone(), |d, f| d.on_click(move |_, window, cx| f(i, window, cx)))
            })
            .collect();
        floating(cx.ui().radius(12.0))
            .id("completion")
            .role(Role::ListBox)
            .occlude()
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(320.0))
            .overflow_y_scroll()
            .py(px(4.0))
            .type_scale(Type::Body)
            .child(
                div()
                    .px(px(m.gap + 4.0))
                    .py(px(4.0))
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(self.title),
            )
            .children(rows)
    }
}
