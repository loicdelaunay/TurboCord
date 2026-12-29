//! Which lists the extensions on offer come from.

use crate::{
    bridge::follow,
    i18n::{Translate, extensions as t},
    plugins::{
        lists::{self, Catalogue},
        store::{Job, Store},
    },
    shared::AppExt,
    updates,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::Change;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button, switch, text_field},
    icons::Glyph,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};
use turbocord_update::Repo;

pub struct ExtensionLists {
    store: Entity<Store>,
    repository: Entity<InputState>,
    /// What was typed is not the name of a repository.
    invalid: bool,
    /// The list typed is being read.
    trying: bool,
    _subscriptions: Vec<Subscription>,
}

impl ExtensionLists {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::REPOSITORY);
        let repository = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscriptions = vec![
            cx.subscribe(&repository, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.add(cx),
                InputEvent::Change => {
                    this.invalid = false;
                    cx.notify();
                }
                _ => {}
            }),
            follow(cx, |this, batch, cx| {
                if batch.has(Change::Settings) {
                    this.store.update(cx, |store, cx| store.sync_lists(false, cx));
                }
            }),
            cx.observe_in(&store, window, |this, store, window, cx| {
                // Kept: the field is free for another one.
                if this.trying && store.read(cx).adding.is_none() {
                    this.repository.update(cx, |field, cx| field.set_value("", window, cx));
                }
                this.trying = matches!(store.read(cx).adding, Some(Job::Looking));
                cx.notify();
            }),
        ];
        Self { store, repository, invalid: false, trying: false, _subscriptions: subscriptions }
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let typed = self.repository.read(cx).value().trim().to_owned();
        let Ok(repo) = typed.parse::<Repo>() else {
            self.invalid = !typed.is_empty();
            return cx.notify();
        };
        self.store.update(cx, |store, cx| store.add_list(repo, cx));
    }

    /// `place` is the one in the settings, for a list that the user added.
    fn list(&self, repo: &Repo, enabled: bool, place: Option<usize>, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let m = cx.ui().metrics();
        let known = self.store.read(cx).lists.iter().find(|l| l.repo.is_beside(repo)).map(|l| &l.catalogue);
        let failed = matches!(known, Some(Catalogue::Failed(_)));
        let state = match known {
            _ if !enabled => cx.t(t::LIST_OFF),
            Some(Catalogue::Ready(entries)) => lists::size(lang, entries.len()).into(),
            Some(Catalogue::Failed(why)) => cx.t(*why),
            _ => cx.t(t::READING_LIST),
        };
        let detail = if place.is_none() { format!("{} · {state}", cx.t(t::OWN_LIST)) } else { state.to_string() };
        let name = repo.to_string();
        let id = |what: &str| ElementId::Name(format!("list-{what}-{name}").into());
        let open = {
            let url = repo.url();
            IconBtn::new(id("open"), Glyph::OpenNew, cx.t(t::SOURCE))
                .on_click(move |_, _, cx| _ = turbocord_ui::open_link(&url, cx))
        };
        let remove = place.map(|place| {
            let name = name.clone();
            IconBtn::new(id("remove"), Glyph::Delete, t::remove_list(lang, &name)).on_click(move |_, _, cx| {
                cx.core().update_settings(|s| {
                    let lists = &mut s.extensions.lists;
                    if lists.get(place).is_some_and(|l| l.repo == name) {
                        lists.remove(place);
                    }
                });
            })
        });
        let toggle = switch(id("on"), t::use_list(lang, &name), enabled, {
            let name = name.clone();
            move |on, _, cx| {
                let on = *on;
                cx.core().update_settings(|s| match place {
                    None => s.extensions.own_list = on,
                    Some(place) => {
                        if let Some(list) = s.extensions.lists.get_mut(place).filter(|l| l.repo == name) {
                            list.enabled = on;
                        }
                    }
                });
            }
        });
        let ink = if failed && enabled { ColorRole::ERROR } else { ColorRole::ON_SURFACE_VARIANT };
        div()
            .flex()
            .items_center()
            .min_h(px(m.list_row))
            .py(px(m.gap))
            .gap(px(m.gap))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().type_scale(Type::Label).child(name.clone()))
                    .child(div().type_scale(Type::Small).text_color(color(ink)).child(detail)),
            )
            .child(open)
            .children(remove)
            .child(toggle)
            .into_any_element()
    }
}

impl Render for ExtensionLists {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let settings = cx.core().read(|s| s.settings.extensions.clone());
        let mut rows = vec![self.list(&updates::repository(), settings.own_list, None, cx)];
        // One written wrong by hand in the file of the settings is left there, and out of here.
        let mine = settings.lists.iter().enumerate().filter_map(|(i, l)| Some((i, l.repo.parse::<Repo>().ok()?, l)));
        rows.extend(mine.map(|(place, repo, list)| self.list(&repo, list.enabled, Some(place), cx)));
        let adding = self.store.read(cx).adding.clone();
        let said = match (&adding, self.invalid) {
            (_, true) => Some((cx.t(t::NOT_A_REPOSITORY), ColorRole::ERROR)),
            (Some(Job::Failed(text)), _) => Some((text.clone(), ColorRole::ERROR)),
            (Some(_), _) => Some((cx.t(t::READING_LIST), ColorRole::ON_SURFACE_VARIANT)),
            (None, _) => None,
        };
        let busy = matches!(adding, Some(Job::Looking));
        let add = button("add-list", cx.t(t::ADD), Emphasis::Tonal, cx)
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| this.add(cx)));
        let field = div()
            .flex()
            .flex_col()
            .gap(px(m.gap))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .child(div().flex_1().min_w_0().child(text_field(
                        "list-repository",
                        &self.repository,
                        cx.t(t::REPOSITORY),
                        cx,
                    )))
                    .child(add),
            )
            .children(said.map(|(text, ink)| div().type_scale(Type::Small).text_color(color(ink)).child(text)));
        rows.push(
            SettingRow::new(cx.t(t::ADD_LIST)).detail(cx.t(t::LISTS_DETAIL)).below().control(field).into_any_element(),
        );
        setting_group(Some(cx.t(t::LISTS)), rows, cx)
    }
}
