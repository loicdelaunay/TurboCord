//! What several pages draw alike.

use super::choose::{Choice, row};
use crate::{
    bridge::Batch,
    errors,
    i18n::{Translate, common},
    images,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, InstanceId, Key, Snowflake};
use turbocord_model::User;
use turbocord_ui::{
    Label, UiExt,
    avatar::Avatar,
    base::IconBtn,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    media::{Picture, Source},
    page::{EmptyState, row_skeletons},
    theme::{ColorRole, Type, TypeExt, color, readable, tint},
};

/// What a press does.
pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Between fields: their labels stand on their border, and need room above in
/// the tightest density.
pub fn field_gap(cx: &App) -> Pixels {
    px(cx.ui().metrics().padding.max(12.0))
}

/// A sentence that explains what is below.
pub fn hint(text: impl Into<SharedString>) -> Div {
    div().type_scale(Type::Body).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text.into())
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div().type_scale(Type::Title).child(text.into())
}

/// The current value of a choice, with an arrow: opens a list or a menu.
pub fn select(id: impl Into<ElementId>, value: &Choice, cx: &App) -> Stateful<Div> {
    let height = cx.ui().metrics().list_row.min(44.0);
    row(value, height, cx)
        .id(id)
        .role(Role::Button)
        .aria_label(value.label.clone())
        .tab_index(0)
        .rounded(cx.ui().radius(12.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .cursor_pointer()
        .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
        .child(div().ml_auto().flex_none().child(icon(Glyph::DropDown, px(cx.ui().metrics().icon_small + 2.0))))
}

/// Something loaded for a page: on its way, there, or refused.
pub enum Loaded<T> {
    Waiting,
    Ready(T),
    Failed(SharedString),
}

impl<T> Loaded<T> {
    pub fn from(result: turbocord_core::Result<T>, cx: &App) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(e) => Self::Failed(errors::describe(&e, cx.lang())),
        }
    }

    pub fn ready(&self) -> Option<&T> {
        if let Self::Ready(value) = self { Some(value) } else { None }
    }

    pub fn ready_mut(&mut self) -> Option<&mut T> {
        if let Self::Ready(value) = self { Some(value) } else { None }
    }

    /// What stands for the content while there is none.
    pub fn placeholder(
        &self,
        retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Option<AnyElement> {
        let m = cx.ui().metrics();
        match self {
            Self::Ready(_) => None,
            Self::Waiting => Some(row_skeletons(6, m.list_row, m.avatar_list, cx).into_any_element()),
            Self::Failed(e) => Some(
                EmptyState::new(Glyph::Error, e.clone())
                    .action(button("retry", cx.t(common::RETRY), Emphasis::Tonal, cx).on_click(retry))
                    .into_any_element(),
            ),
        }
    }
}

/// Someone in a list: picture, name, and what is known of them below.
pub fn person(
    instance: InstanceId,
    guild: Option<Snowflake>,
    user: &User,
    name: impl Into<SharedString>,
    ink: Option<u32>,
    detail: Option<SharedString>,
    cx: &App,
) -> Div {
    let m = *cx.ui().metrics();
    let name: SharedString = name.into();
    let avatar = cx.core().read(|s| images::member_avatar(s.instance(instance)?, guild, user, m.avatar_list));
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(m.gap * 1.25))
        .child(Avatar::new(("avatar", user.id.0), name.clone(), m.avatar_list).image(avatar))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .type_scale(Type::Label)
                        .when_some(ink, |d, ink| d.text_color(readable(ink)))
                        .child(name),
                )
                .children(detail.map(|d| {
                    div().truncate().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(d)
                })),
        )
}

/// A small rounded label with the colour of a role.
pub fn role_chip(name: impl Into<SharedString>, rgb: u32, cx: &App) -> Div {
    let ink = if rgb == 0 { Hsla::from(color(ColorRole::ON_SURFACE_VARIANT)) } else { readable(rgb) };
    div()
        .flex()
        .flex_none()
        .items_center()
        .max_w(px(160.0))
        .gap(px(5.0))
        .px(px(8.0))
        .py(px(2.0))
        .rounded(cx.ui().radius(8.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .type_scale(Type::Small)
        .child(div().flex_none().size(px(9.0)).rounded_full().bg(ink))
        .child(div().min_w_0().truncate().child(name.into()))
}

/// A line of a list, on its own card.
pub fn card(cx: &App) -> Div {
    let m = cx.ui().metrics();
    div()
        .flex()
        .flex_none()
        .items_center()
        .w_full()
        .gap(px(m.gap))
        .px(px(m.padding * 0.75))
        .py(px(m.gap * 0.75))
        .rounded(cx.ui().radius(12.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
}

/// What a field holds, and how to change it: a picture that a click replaces.
pub struct PictureField {
    pub source: Option<Source>,
    /// Drawn while there is no picture.
    pub letters: SharedString,
    pub width: f32,
    pub height: f32,
    pub radius: Pixels,
}

impl PictureField {
    /// `on_files` receives what was dropped there.
    pub fn render(
        self,
        id: &'static str,
        label: SharedString,
        cx: &App,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_files: impl Fn(Vec<std::path::PathBuf>, &mut Window, &mut App) + 'static,
        on_clear: Option<OnClick>,
    ) -> Div {
        let Self { source, letters, width, height, radius } = self;
        let face = match source {
            Some(source) => {
                Picture::new((id, 0usize), source, size(px(width), px(height))).radius(radius).into_any_element()
            }
            None if width == height && !letters.is_empty() => {
                Avatar::new("letters", letters, width).radius(radius).into_any_element()
            }
            None => div()
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(icon(Glyph::Image, px(height.min(56.0) * 0.5)))
                .into_any_element(),
        };
        let m = cx.ui().metrics();
        div()
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .child(
                div()
                    .id(id)
                    .group(id)
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .tab_index(0)
                    .relative()
                    .size_full()
                    .rounded(radius)
                    .overflow_hidden()
                    .cursor_pointer()
                    .tooltip(turbocord_ui::base::tip(label))
                    .child(face)
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(radius)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(0xff_ffff))
                            .bg(hsla(0.0, 0.0, 0.0, 0.45))
                            .invisible()
                            .group_hover(id, |s| s.visible())
                            .child(icon(Glyph::Camera, px(m.icon))),
                    )
                    .drag_over::<ExternalPaths>(|s, _, _, _| s.opacity(0.7))
                    .on_drop(move |files: &ExternalPaths, window, cx| on_files(files.paths().to_vec(), window, cx))
                    .on_click(on_click),
            )
            .children(on_clear.map(|clear| {
                div().absolute().top(px(-6.0)).right(px(-6.0)).child(
                    IconBtn::new((id, 1usize), Glyph::Close, cx.tr(Label::Clear))
                        .size(24.0)
                        .icon_size(16.0)
                        .tone(turbocord_ui::base::Tone::Tonal)
                        .on_click(clear),
                )
            }))
    }
}

/// Whether a batch says something new of a guild: its settings, its roles, its people.
pub fn concerns(batch: &Batch, guild: Key) -> bool {
    batch.has(Change::Guild(guild)) || batch.has(Change::Guilds) || batch.has(Change::Channels(guild))
}
