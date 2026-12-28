//! The roles from the highest to the lowest, and the editor of one of them.

use super::{permissions, role::Editor};
use crate::{
    bridge::follow,
    i18n::{Translate, manage as t},
    manage::{
        choose::sorted_roles,
        draft,
        widgets::{concerns, hint},
    },
    menus,
    shared::{AppExt, act, act_then},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::collections::HashMap;
use turbocord_core::{Key, Snowflake, client::RoleEdit};
use turbocord_model::{Permissions, Role};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, SearchBox, button},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, readable, tint},
};

pub struct Roles {
    guild: Key,
    query: Entity<InputState>,
    /// How many members each one has, where the server says it.
    counts: HashMap<Snowflake, u32>,
    editor: Option<Entity<Editor>>,
    _subscriptions: Vec<Subscription>,
}

/// Payload of a dragged role.
#[derive(Clone)]
struct Dragged {
    guild: Key,
    id: Snowflake,
    name: SharedString,
    rgb: u32,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(cx.ui().radius(12.0))
            .shadow_lg()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .text_color(color(ColorRole::ON_SURFACE))
            .font_family(cx.ui().font_family())
            .type_scale(Type::Label)
            .child(dot(self.rgb))
            .child(self.name.clone())
    }
}

fn dot(rgb: u32) -> Div {
    let ink = if rgb == 0 { Hsla::from(color(ColorRole::ON_SURFACE_VARIANT)) } else { readable(rgb) };
    div().flex_none().size(px(12.0)).rounded_full().bg(ink)
}

/// Whether we may change a role: `@everyone` is below all others.
pub fn is_editable(guild: Key, role: &Role, cx: &App) -> bool {
    cx.core().read(|s| {
        let me = s.instance(guild.instance).map(|i| i.me.id).unwrap_or_default();
        let Some(state) = s.guild(guild) else { return false };
        let below = role.id == guild.id || role.position < state.rank(me);
        below && state.base_permissions(me).contains(Permissions::MANAGE_ROLES)
    })
}

/// The new heights after moving a role next to another. `movable` holds the
/// roles below `ceiling` with their height, the highest first.
fn reorder(
    movable: &[(Snowflake, i32)],
    ceiling: i32,
    moved: Snowflake,
    target: Snowflake,
    above: bool,
) -> Vec<(Snowflake, i32)> {
    let mut order: Vec<_> = movable.iter().map(|(id, _)| *id).filter(|id| *id != moved).collect();
    let Some(at) = order.iter().position(|id| *id == target).filter(|_| order.len() + 1 == movable.len()) else {
        return Vec::new();
    };
    order.insert(at + usize::from(!above), moved);
    // The same heights are given out again, for the others not to move. Two roles
    // at one height are parted, downwards.
    let mut last = ceiling;
    let heights = movable.iter().map(|(_, height)| {
        last = (*height).min(last - 1).max(1);
        last
    });
    let new: Vec<_> = order.into_iter().zip(heights).collect();
    new.into_iter().filter(|new| !movable.contains(new)).collect()
}

impl Roles {
    pub fn new(guild: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::SEARCH_ROLES);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscriptions = vec![
            cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify()),
            follow(cx, move |this, batch, cx| {
                if concerns(batch, guild) {
                    this.leave_if_gone(cx);
                    cx.notify();
                }
            }),
        ];
        let this = Self { guild, query, counts: HashMap::new(), editor: None, _subscriptions: subscriptions };
        this.count(cx);
        this
    }

    fn count(&self, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn(async move |this, cx| {
            // Without them, the list only says less.
            let Ok(counts) = core.role_counts(guild).await else { return };
            let _ = this.update(cx, |this, cx| {
                this.counts = counts;
                cx.notify();
            });
        })
        .detach();
    }

    fn leave_if_gone(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editor.as_ref().map(|e| e.read(cx).role()) else { return };
        let there = cx.core().read(|s| s.guild(self.guild).is_some_and(|g| g.role(id).is_some()));
        if !there {
            self.editor = None;
            draft::forget(cx);
        }
    }

    pub fn edit(&mut self, role: Snowflake, window: &mut Window, cx: &mut Context<Self>) {
        let guild = self.guild;
        self.editor = Some(cx.new(|cx| Editor::new(guild, role, window, cx)));
        cx.notify();
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !draft::keeps(window, cx) {
            self.editor = None;
            self.count(cx);
            cx.notify();
        }
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let (guild, this) = (self.guild, cx.weak_entity());
        let edit = RoleEdit { name: Some(cx.t(t::NEW_ROLE).to_string()), ..Default::default() };
        act_then(
            cx,
            |core| async move { core.create_role(guild, edit).await },
            move |role, cx| {
                crate::shared::with_window(cx, move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.edit(role.id, window, cx));
                });
            },
        );
    }

    fn drop(&mut self, dragged: &Dragged, target: Snowflake, above: bool, cx: &mut Context<Self>) {
        if dragged.guild != self.guild {
            return;
        }
        let guild = self.guild;
        let ceiling = cx.core().read(|s| {
            let me = s.instance(guild.instance).map(|i| i.me.id).unwrap_or_default();
            s.guild(guild).map_or(0, |g| g.rank(me))
        });
        let roles = sorted_roles(guild, cx);
        let movable: Vec<_> =
            roles.iter().filter(|r| r.id != guild.id && r.position < ceiling).map(|r| (r.id, r.position)).collect();
        let moves = reorder(&movable, ceiling, dragged.id, target, above);
        if !moves.is_empty() {
            act(cx, |core| async move { core.move_roles(guild, moves).await });
        }
    }

    fn row(&self, role: &Role, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let (guild, id) = (self.guild, role.id);
        let editable = is_editable(guild, role, cx);
        let height = m.list_row.max(m.avatar_list + 4.0);
        let name: SharedString = role.name.clone().into();
        let dragged = Dragged { guild, id, name: name.clone(), rgb: role.color };
        let half = |above: bool, cx: &mut Context<Self>| {
            div()
                .absolute()
                .left_0()
                .w_full()
                .h_1_2()
                .map(|d| if above { d.top(px(-2.0)) } else { d.bottom(px(-2.0)) })
                .drag_over::<Dragged>(move |style, _, _, _| {
                    let style = style.border_color(color(ColorRole::PRIMARY));
                    if above { style.border_t_2() } else { style.border_b_2() }
                })
                .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| this.drop(dragged, id, above, cx)))
        };
        let count = self.counts.get(&id).copied().unwrap_or(0);
        let picture = role.unicode_emoji.clone().map(|e| turbocord_ui::base::emoji_glyph(e, 18.0, cx));
        div()
            .id(("role", id.0))
            .role(gpui_kit::Role::Button)
            .aria_label(name.clone())
            .tab_index(0)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(height))
            .px(px(m.gap))
            .gap(px(m.gap * 1.25))
            .rounded(cx.ui().radius(12.0))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
            .child(if editable {
                icon(Glyph::Drag, px(m.icon_small)).text_color(color(ColorRole::ON_SURFACE_VARIANT))
            } else {
                icon(Glyph::Lock, px(m.icon_small)).text_color(color(ColorRole::ON_SURFACE_VARIANT))
            })
            .child(dot(role.color))
            .children(picture)
            .child(div().flex_1().min_w_0().truncate().type_scale(Type::Label).child(name))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .type_scale(Type::Small)
                    .child(count.to_string())
                    .child(icon(Glyph::Person, px(m.icon_small))),
            )
            .child(icon(Glyph::ChevronRight, px(m.icon_small)))
            .on_click(cx.listener(move |this, _, window, cx| this.edit(id, window, cx)))
            .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                menus::role::open(guild, id, e.position, window, cx)
            })
            .when(editable, |d| {
                d.on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                    .child(half(true, cx))
                    .child(half(false, cx))
            })
            .into_any_element()
    }
}

impl Render for Roles {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let page = div().flex().flex_col().w_full().gap(px(m.padding));
        if let Some(editor) = &self.editor {
            let back = div()
                .id("back")
                .role(gpui_kit::Role::Button)
                .aria_label(cx.t(t::BACK_TO_ROLES))
                .tab_index(0)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .text_color(color(ColorRole::PRIMARY))
                .type_scale(Type::Label)
                .child(icon(Glyph::ArrowBack, px(m.icon_small)))
                .child(cx.t(t::BACK_TO_ROLES))
                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)));
            return page.child(div().flex().child(back)).child(editor.clone());
        }
        let everyone = self.guild.id;
        let query = self.query.read(cx).value().trim().to_lowercase();
        let roles = sorted_roles(self.guild, cx);
        let shown = roles.iter().filter(|r| r.id != everyone && r.name.to_lowercase().contains(&query));
        let shown: Vec<_> = shown.cloned().collect();
        let rows: Vec<_> = shown.iter().map(|role| self.row(role, cx)).collect();
        let manages = permissions(self.guild, cx).contains(Permissions::MANAGE_ROLES);
        let defaults = div()
            .id("everyone")
            .role(gpui_kit::Role::Button)
            .aria_label(cx.t(t::EVERYONE_ROLE))
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(m.padding))
            .p(px(m.padding * 0.75))
            .rounded(cx.ui().radius(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.1)))
            .child(icon(Glyph::Members, px(m.icon)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_scale(Type::Label).child(cx.t(t::EVERYONE_ROLE)))
                    .child(hint(cx.t(t::EVERYONE_ROLE_D)).type_scale(Type::Small)),
            )
            .child(icon(Glyph::ChevronRight, px(m.icon_small)))
            .on_click(cx.listener(move |this, _, window, cx| this.edit(everyone, window, cx)));
        page.child(hint(cx.t(t::ROLES_INTRO)))
            .child(defaults)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .child(div().flex_1().min_w_0().child(SearchBox::new("search", &self.query)))
                    .when(manages, |d| {
                        d.child(
                            button("create", cx.t(t::CREATE_ROLE), Emphasis::Filled, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                        )
                    }),
            )
            .child(div().flex().flex_col().w_full().children(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::reorder;
    use turbocord_core::Snowflake;

    fn moved(heights: &[(u64, i32)], ceiling: i32, id: u64, target: u64, above: bool) -> Vec<(u64, i32)> {
        let movable: Vec<_> = heights.iter().map(|(id, h)| (Snowflake(*id), *h)).collect();
        let new = reorder(&movable, ceiling, Snowflake(id), Snowflake(target), above);
        new.into_iter().map(|(id, h)| (id.0, h)).collect()
    }

    #[test]
    fn only_what_moved_is_sent() {
        let roles = [(4, 9), (3, 7), (2, 5), (1, 1)];
        assert_eq!(moved(&roles, 10, 2, 3, true), [(2, 7), (3, 5)]);
        assert_eq!(moved(&roles, 10, 4, 1, false), [(3, 9), (2, 7), (1, 5), (4, 1)]);
        assert_eq!(moved(&roles, 10, 3, 4, false), [], "where it already is");
        assert_eq!(moved(&roles, 10, 9, 4, false), [], "not one of them");
        assert_eq!(moved(&roles, 10, 3, 9, false), [], "next to one that cannot move");
    }

    #[test]
    fn roles_at_the_same_height_are_parted() {
        assert_eq!(moved(&[(3, 4), (2, 4), (1, 4)], 5, 1, 3, true), [(3, 3), (2, 2)]);
        assert_eq!(moved(&[(2, 1), (1, 1)], 2, 1, 2, true), [], "no room below");
    }
}
