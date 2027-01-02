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
    /// Hidden until the reader asks for it.
    pub spoiler: bool,
    /// It can be made lighter.
    pub heavy: bool,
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
    /// What is written, into another language.
    Translate,
    Emoji,
    /// Records a voice message.
    Voice,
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
    /// What to do about it.
    remedy: Option<AnyElement>,
    completion: Option<Completion>,
    typing: Option<(Vec<Typist>, SharedString)>,
    notice: Option<SharedString>,
    on_button: Option<OnButton>,
    on_send: Option<OnClick>,
    on_cancel: Option<OnClick>,
    on_remove_upload: Option<OnIndex>,
    on_edit_upload: Option<OnIndex>,
    on_lighten_upload: Option<OnIndex>,
    on_spoiler: Option<OnIndex>,
    ping: Option<(bool, OnClick)>,
    shows_typing: Option<(bool, OnClick)>,
    above: Vec<AnyElement>,
    body: Option<AnyElement>,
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
            remedy: None,
            completion: None,
            typing: None,
            notice: None,
            on_button: None,
            on_send: None,
            on_cancel: None,
            on_remove_upload: None,
            on_edit_upload: None,
            on_lighten_upload: None,
            on_spoiler: None,
            ping: None,
            shows_typing: None,
            above: Vec::new(),
            body: None,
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

    /// A button next to the reason why one cannot write.
    pub fn remedy(mut self, button: Option<impl IntoElement>) -> Self {
        self.remedy = button.map(IntoElement::into_any_element);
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

    /// The pencil of a file: its name and description.
    pub fn on_lighten_upload(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_lighten_upload = Some(Rc::new(f));
        self
    }

    pub fn on_edit_upload(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_edit_upload = Some(Rc::new(f));
        self
    }

    /// The eye of a file.
    pub fn on_spoiler(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_spoiler = Some(Rc::new(f));
        self
    }

    /// Whether the person answered is notified, and how to change it.
    pub fn ping(mut self, on: bool, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.ping = Some((on, Box::new(f)));
        self
    }

    /// A button telling whether the others see that we are typing, and how to change it.
    pub fn shows_typing(mut self, on: bool, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.shows_typing = Some((on, Box::new(f)));
        self
    }

    /// Something between the files and the field.
    pub fn above(mut self, element: Option<impl IntoElement>) -> Self {
        self.above.extend(element.map(IntoElement::into_any_element));
        self
    }

    /// Takes the place of the text, such as the options of a command.
    pub fn body(mut self, element: Option<impl IntoElement>) -> Self {
        self.body = element.map(IntoElement::into_any_element);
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
                ComposerButton::Translate => (Glyph::Translate, Label::Translate),
                ComposerButton::Emoji => (Glyph::Emoji, Label::Emoji),
                ComposerButton::Voice => (Glyph::Mic, Label::RecordVoice),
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
        let typing_button = self.shows_typing.map(|(on, f)| {
            let glyph = if on { Glyph::Keyboard } else { Glyph::KeyboardOff };
            IconBtn::new("shows-typing", glyph, cx.tr(Label::HideTyping))
                .size(button_side)
                .icon_size(m.icon)
                .toggle(!on)
                .on_click(f)
        });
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
                .children(self.ping.map(|(on, f)| {
                    let ink = if on { ColorRole::PRIMARY } else { ColorRole::ON_SURFACE_VARIANT };
                    div()
                        .id("ping")
                        .role(Role::Switch)
                        .aria_label(cx.tr(Label::ReplyPing(on)))
                        .tab_index(0)
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(3.0))
                        .px(px(6.0))
                        .rounded_full()
                        .text_color(color(ink))
                        .font_weight(FontWeight::SEMIBOLD)
                        .states(None, ink)
                        .tooltip(crate::base::tip(cx.tr(Label::ReplyPing(on))))
                        .child(icon(Glyph::At, px(14.0)))
                        .child(cx.tr(Label::Switch(on)))
                        .on_click(f)
                }))
                .children(self.on_cancel.map(|f| {
                    IconBtn::new("cancel", Glyph::Close, cx.tr(Label::Cancel)).size(22.0).icon_size(14.0).on_click(f)
                }))
        });
        let tray = (!self.uploads.is_empty()).then(|| {
            let cards: Vec<_> = self
                .uploads
                .into_iter()
                .enumerate()
                .map(|(i, upload)| {
                    let lighten = self.on_lighten_upload.clone().filter(|_| upload.heavy);
                    let actions = [
                        (Glyph::Compress, Label::LightenAttachment, lighten),
                        (Glyph::Visibility, Label::SpoilerTag, self.on_spoiler.clone()),
                        (Glyph::Edit, Label::EditAttachment, self.on_edit_upload.clone()),
                        (Glyph::Delete, Label::RemoveAttachment, self.on_remove_upload.clone()),
                    ];
                    upload_card(i, upload, actions, cx)
                })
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
        let field = match self.blocked {
            Some(reason) => div()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .min_h(px(height))
                .px(px(m.padding))
                .text_color(muted)
                .child(icon(Glyph::Lock, px(m.icon_small)))
                .child(div().flex_1().min_w_0().child(reason))
                .children(self.remedy),
            None => div()
                .flex()
                .items_end()
                .min_h(px(height))
                .px(px(4.0))
                .gap(px(2.0))
                .child(div().flex().py(px((height - button_side) / 2.0)).children(leading))
                .child(div().flex().flex_1().min_w_0().min_h(px(height)).items_center().px(px(4.0)).map(|d| {
                    match self.body {
                        Some(body) => d.child(body),
                        None => d.child(
                            Textarea::new(&self.state).appearance(false).bordered(false).p_0().w_full().text_size(text),
                        ),
                    }
                }))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(2.0))
                        .py(px((height - button_side) / 2.0))
                        .children(typing_button)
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
                    .children(self.above)
                    .child(field),
            )
            .child(typing)
    }
}

type Action = (Glyph, Label, Option<OnIndex>);

fn upload_card(index: usize, upload: Upload, actions: [Action; 4], cx: &App) -> impl IntoElement {
    const WIDTH: f32 = 148.0;
    const PREVIEW: f32 = 84.0;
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
    let veil = upload.spoiler.then(|| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .flex()
            .items_end()
            .justify_center()
            .w(px(WIDTH))
            .h(px(PREVIEW))
            .pb(px(8.0))
            .rounded(radius)
            .bg(tint(ColorRole::SCRIM, 0.6))
            .child(
                crate::base::tag(cx.tr(Label::SpoilerTag), ColorRole::INVERSE_SURFACE, ColorRole::INVERSE_ON_SURFACE)
                    .rounded_full()
                    .px(px(8.0)),
            )
    });
    let actions = actions.into_iter().enumerate().filter_map(|(i, (glyph, label, f))| {
        let f = f?;
        let glyph = if i == 1 && upload.spoiler { Glyph::VisibilityOff } else { glyph };
        let button = IconBtn::new(("action", i), glyph, cx.tr(label)).size(26.0).icon_size(16.0);
        Some(button.on_click(move |_, window, cx| f(index, window, cx)))
    });
    let actions: Vec<_> = actions.collect();
    div()
        .id(("upload", index))
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(WIDTH))
        .child(preview)
        .children(veil)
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
        .when(!actions.is_empty(), |d| {
            d.child(floating(cx.ui().radius(13.0)).absolute().top(px(4.0)).right(px(4.0)).flex().children(actions))
        })
}

/// Of what cannot be chosen.
pub(crate) const LOCKED: f32 = 0.35;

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
    /// Of the title, such as the colour of a role.
    pub color: Option<u32>,
    /// A heading above this one.
    pub section: Option<SharedString>,
    /// Cannot be chosen: shown faded, with the reason as its detail.
    pub locked: bool,
}

impl CompletionItem {
    pub fn new(icon: CompletionIcon, title: impl Into<SharedString>, detail: Option<SharedString>) -> Self {
        Self { icon, title: title.into(), detail, color: None, section: None, locked: false }
    }
}

/// Suggestions for a mention, a channel, an emoji or a command. The application
/// moves the selection when it receives the arrow keys.
#[derive(IntoElement)]
pub struct Completion {
    title: SharedString,
    items: Vec<CompletionItem>,
    selected: usize,
    scroll: Option<ScrollHandle>,
    on_pick: Option<OnIndex>,
}

impl Completion {
    pub fn new(title: impl Into<SharedString>, items: Vec<CompletionItem>, selected: usize) -> Self {
        Self { title: title.into(), items, selected, scroll: None, on_pick: None }
    }

    /// To follow the selection in a long list, see [`Self::reveal`].
    pub fn track_scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// Scrolls to a suggestion.
    pub fn reveal(items: &[CompletionItem], index: usize, scroll: &ScrollHandle) {
        // The title and the headings are rows of the list too.
        let headings = items.iter().take(index + 1).filter(|i| i.section.is_some()).count();
        scroll.scroll_to_item(if index == 0 { 0 } else { index + headings + 1 });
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
        let title = |text: SharedString| {
            div()
                .flex_none()
                .px(px(m.gap + 4.0))
                .py(px(4.0))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(text)
        };
        let rows: Vec<_> = self
            .items
            .into_iter()
            .enumerate()
            .flat_map(|(i, item)| {
                let heading = item.section.clone().map(|s| title(s).font_weight(FontWeight::MEDIUM).into_any_element());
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
                let row = div()
                    .id(("suggestion", i))
                    .flex_none()
                    .role(Role::ListBoxOption)
                    .aria_label(item.title.clone())
                    .aria_selected(selected)
                    .when_some(item.detail.clone().filter(|_| item.locked), |d, why| d.aria_description(why))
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
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .justify_center()
                            .w(px(side))
                            .when(item.locked, |d| d.opacity(LOCKED))
                            .child(leading),
                    )
                    .child(
                        div()
                            .when(item.locked, |d| d.text_color(color(ColorRole::ON_SURFACE_VARIANT)))
                            .flex_none()
                            .max_w(relative(0.6))
                            .truncate()
                            .when_some(item.color.filter(|_| !selected), |d, c| d.text_color(crate::theme::readable(c)))
                            .child(item.title),
                    )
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
                    .when_some(self.on_pick.clone().filter(|_| !item.locked), |d, f| {
                        d.on_click(move |_, window, cx| f(i, window, cx))
                    });
                heading.into_iter().chain([row.into_any_element()])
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
            .when_some(self.scroll, |d, scroll| d.track_scroll(&scroll))
            .py(px(4.0))
            .type_scale(Type::Body)
            .child(title(self.title))
            .children(rows)
    }
}
