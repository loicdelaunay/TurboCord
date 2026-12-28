//! The store of the extensions, and the settings of those that are installed.

use super::extension_lists::ExtensionLists;
use crate::{
    bridge::follow,
    i18n::{Lang, Translate, extensions as t},
    overlay::{self, Confirm},
    plugins::{
        self, Changed, Plugins,
        consent::{code, permissions},
        lists::{self, Catalogue, List},
        store::{Job, Offer, Store},
    },
    shared::{AppExt, copy},
    updates,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::collections::HashMap;
use turbocord_core::Change;
use turbocord_plugin_host::{Fault, Origin, PluginInfo, Setting, SettingKind, Value};
use turbocord_ui::{
    UiExt,
    avatar::initials,
    base::IconBtn,
    controls::{Emphasis, button, segmented, switch, text_field},
    icons::Glyph,
    page::{SettingRow, setting_group, skeleton},
    theme::{ColorRole, Type, TypeExt, color},
};
use turbocord_update::{RegistryEntry, Repo};

pub struct Extensions {
    /// Absent like the store, when the folder of the extensions cannot be used.
    lists: Option<Entity<ExtensionLists>>,
    repository: Entity<InputState>,
    /// What was typed is not the name of a repository.
    invalid: bool,
    /// Looked for from the field, to show what comes of it below.
    asked: Option<String>,
    open: Option<String>,
    /// Fields of the settings that are texts, by extension and key.
    texts: HashMap<(String, String), (Entity<InputState>, Subscription)>,
    _subscriptions: Vec<Subscription>,
}

fn store(cx: &App) -> Option<Entity<Store>> {
    cx.try_global::<Plugins>().map(|p| p.store.clone())
}

const fn language(lang: Lang) -> &'static str {
    match lang {
        Lang::English => "en",
        Lang::French => "fr",
    }
}

impl Extensions {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::REPOSITORY);
        let repository = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let hub = cx.hub();
        let mut subscriptions = vec![
            cx.subscribe(&repository, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.find(cx),
                InputEvent::Change => {
                    this.invalid = false;
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe(&hub, |_, _, changed: &Changed, cx| {
                if matches!(changed, Changed::Status) {
                    cx.notify();
                }
            }),
            follow(cx, |_, batch, cx| {
                if batch.has(Change::Settings) {
                    cx.notify();
                }
            }),
        ];
        let store = store(cx);
        if let Some(store) = &store {
            subscriptions.push(cx.observe(store, |_, _, cx| cx.notify()));
            store.update(cx, |store, cx| store.opened(cx));
        }
        Self {
            lists: store.map(|store| cx.new(|cx| ExtensionLists::new(store, window, cx))),
            repository,
            invalid: false,
            asked: None,
            open: None,
            texts: HashMap::new(),
            _subscriptions: subscriptions,
        }
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let typed = self.repository.read(cx).value().trim().to_owned();
        let Ok(repo) = typed.parse::<Repo>() else {
            self.invalid = !typed.is_empty();
            return cx.notify();
        };
        self.asked = Some(typed.clone());
        if let Some(store) = store(cx) {
            store.update(cx, |store, cx| store.look(typed, repo, None, cx));
        }
    }

    fn installed(&mut self, info: &PluginInfo, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let m = *cx.ui().metrics();
        let manifest = &info.manifest;
        let id = manifest.id.clone();
        let name = SharedString::from(manifest.name.get(language(lang)).to_owned());
        let open = self.open.as_ref() == Some(&id);
        let (job, offer) = store(cx)
            .map(|s| {
                let store = s.read(cx);
                (store.jobs.get(&id).cloned(), store.offers.get(&id).cloned())
            })
            .unwrap_or_default();
        let quiet =
            |text: String| div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text);
        let mut about = t::version(lang, &manifest.version);
        if !manifest.authors.is_empty() {
            about = format!("{} · {about}", t::by(lang, manifest.authors.join(", ")));
        }
        let fault = info.fault.as_ref().map(|fault| match fault {
            Fault::Crashed(reason) => t::crashed(lang, reason),
            Fault::Load(reason) => t::not_loaded(lang, reason),
        });
        let failed = if let Some(Job::Failed(text)) = &job { Some(text.to_string()) } else { None };
        let trouble = fault.into_iter().chain(failed).map(|text| {
            div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(text).into_any_element()
        });
        let trouble: Vec<_> = trouble.collect();
        let busy = matches!(job, Some(Job::Looking | Job::Installing));
        let offer = offer.map(|offer| {
            let (text, action) = match &offer {
                Offer::NeedsApp(version) => (t::needs_app(lang, version), None),
                Offer::Version { release, reasons } if reasons.is_empty() => {
                    (t::available(lang, &release.manifest.version), Some(t::UPDATE))
                }
                Offer::Version { release, .. } => (t::needs_consent(lang, &release.manifest.version), Some(t::REVIEW)),
            };
            let id = id.clone();
            let button = action.map(|label| {
                let label = if busy { t::INSTALLING } else { label };
                button("take", cx.t(label), Emphasis::Tonal, cx).disabled(busy).on_click(move |_, _, cx| {
                    if let Some(store) = store(cx) {
                        store.update(cx, |store, cx| store.take_offer(&id, cx));
                    }
                })
            });
            div()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .child(
                    div().flex_1().min_w_0().type_scale(Type::Small).text_color(color(ColorRole::PRIMARY)).child(text),
                )
                .children(button)
        });
        let toggle = switch(ElementId::Name(format!("enabled-{id}").into()), cx.t(t::ENABLED), info.enabled, {
            let id = id.clone();
            move |on, _, cx| {
                if let Some(host) = plugins::host(cx)
                    && let Err(e) = host.set_enabled(&id, *on)
                {
                    overlay::toast(t::error(cx.lang(), e), cx);
                }
            }
        });
        let expand = {
            let (glyph, label) =
                if open { (Glyph::ChevronUp, t::HIDE_DETAILS) } else { (Glyph::ChevronDown, t::DETAILS) };
            let id = id.clone();
            IconBtn::new("details", glyph, cx.t(label)).on_click(cx.listener(move |this, _, _, cx| {
                this.open = if open { None } else { Some(id.clone()) };
                cx.notify();
            }))
        };
        let details = open.then(|| self.details(info, busy, window, cx));
        div()
            .id(ElementId::Name(format!("extension-{id}").into()))
            .flex()
            .flex_col()
            .py(px(m.gap * 1.25))
            .gap(px(m.gap))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.padding * 0.75))
                    .child(picture(&name, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().type_scale(Type::Label).child(name))
                            .child(quiet(about)),
                    )
                    .child(expand)
                    .child(toggle),
            )
            .child(div().type_scale(Type::Body).child(manifest.description.get(language(lang)).to_owned()))
            .children(trouble)
            .children(offer)
            .children(details)
            .into_any_element()
    }

    fn details(&mut self, info: &PluginInfo, busy: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let m = *cx.ui().metrics();
        let manifest = info.manifest.clone();
        let id = manifest.id.clone();
        let title = |text| div().type_scale(Type::Label).text_color(color(ColorRole::PRIMARY)).child(text);
        let settings: Vec<_> =
            manifest.settings.iter().map(|setting| self.setting(info, setting, window, cx)).collect();
        let part = |heading: SharedString| div().flex().flex_col().gap(px(m.gap)).child(title(heading));
        let settings = (!settings.is_empty()).then(|| part(cx.t(t::SETTINGS)).gap(px(0.0)).children(settings));
        let commands = (!manifest.commands.is_empty()).then(|| {
            let lines = manifest.commands.iter().map(|c| {
                let arguments = c.arguments.as_ref().map(|a| format!(" {}", a.get(language(lang)))).unwrap_or_default();
                format!("/{}{arguments} – {}", c.name, c.description.get(language(lang)))
            });
            part(cx.t(t::COMMANDS)).children(lines.map(|l| div().type_scale(Type::Body).child(l)))
        });
        let can = part(cx.t(t::PERMISSIONS)).child(if manifest.permissions.is_empty() {
            div().type_scale(Type::Body).child(cx.t(t::NO_PERMISSION))
        } else {
            permissions(&manifest.permissions, cx)
        });
        let mut origin = part(cx.t(t::ORIGIN));
        let small = |text| div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text);
        let mut actions = Vec::new();
        match &info.origin {
            Origin::Repository { repo, public_key } => {
                origin = origin.child(div().type_scale(Type::Body).child(repo.clone()));
                if let Some(key) = public_key {
                    origin = origin.child(small(cx.t(t::KEY))).child(code(key.clone(), cx));
                }
                if let Ok(repo) = repo.parse::<Repo>() {
                    actions.push(
                        button("source", cx.t(t::SOURCE), Emphasis::Text, cx)
                            .on_click(move |_, _, cx| _ = turbocord_ui::open_link(&repo.url(), cx)),
                    );
                }
            }
            Origin::Folder(folder) => {
                origin = origin.child(small(cx.t(t::ORIGIN_FOLDER))).child(code(folder.display().to_string(), cx));
                let id = id.clone();
                actions.push(button("reload", cx.t(t::RELOAD), Emphasis::Text, cx).disabled(busy).on_click(
                    move |_, _, cx| {
                        if let Some(store) = store(cx) {
                            store.update(cx, |store, cx| store.reload(id.clone(), cx));
                        }
                    },
                ));
            }
            Origin::File => origin = origin.child(small(cx.t(t::ORIGIN_FILE))),
        }
        let sha256 = info.sha256.clone();
        origin = origin.child(small(cx.t(t::FINGERPRINT))).child(
            div()
                .id("fingerprint")
                .cursor_pointer()
                .child(code(sha256.clone(), cx))
                .on_click(move |_, _, cx| copy(sha256.clone(), cx)),
        );
        let name = manifest.name.get(language(lang)).to_owned();
        actions.push(button("uninstall", cx.t(t::UNINSTALL), Emphasis::Danger, cx).disabled(busy).on_click(
            move |_, window, cx| {
                let question = Confirm {
                    title: t::uninstall_title(cx.lang(), &name).into(),
                    text: cx.t(t::UNINSTALL_TEXT),
                    action: cx.t(t::UNINSTALL),
                    danger: true,
                };
                let id = id.clone();
                overlay::confirm(question, window, cx, move |_, cx| {
                    if let Some(store) = store(cx) {
                        store.update(cx, |store, cx| store.uninstall(id.clone(), cx));
                    }
                });
            },
        ));
        div()
            .flex()
            .flex_col()
            .gap(px(m.padding))
            .children(settings)
            .children(commands)
            .child(can)
            .child(origin)
            .child(div().flex().flex_wrap().justify_end().gap(px(m.gap)).children(actions))
            .into_any_element()
    }

    /// Drawn from the manifest: extensions have no page of their own.
    fn setting(
        &mut self,
        info: &PluginInfo,
        setting: &Setting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let code = language(cx.lang());
        let (id, key) = (info.manifest.id.clone(), setting.key.clone());
        let label = SharedString::from(setting.label.get(code).to_owned());
        let current = info.settings.get(&key).cloned().unwrap_or_else(|| setting.default_value());
        let element = ElementId::Name(format!("{id}-{key}").into());
        let set = {
            let (id, key) = (id.clone(), key.clone());
            move |value: Value, cx: &mut App| {
                if let Some(host) = plugins::host(cx)
                    && let Err(e) = host.set_setting(&id, &key, value)
                {
                    tracing::warn!("setting {key} of {id}: {e}");
                }
                cx.refresh_windows();
            }
        };
        let mut row = SettingRow::new(label.clone());
        if let Some(help) = &setting.help {
            row = row.detail(help.get(code).to_owned());
        }
        match (&setting.kind, current) {
            (SettingKind::Bool { .. }, value) => {
                let on = value == Value::Bool(true);
                row.control(switch(element, label, on, move |on, _, cx| set(Value::Bool(*on), cx)))
            }
            (SettingKind::Number { min, max, step, .. }, value) => {
                let now = if let Value::Number(n) = value { n } else { *min };
                let (min, max, step) = (*min, *max, (*step).max(1));
                let move_by = |name: &'static str, glyph, to: i64| {
                    let set = set.clone();
                    IconBtn::new(ElementId::from((element.clone(), name)), glyph, label.clone())
                        .disabled(to == now)
                        .on_click(move |_, _, cx| set(Value::Number(to), cx))
                };
                row.control(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(move_by("less", Glyph::ChevronLeft, now.saturating_sub(step).max(min)))
                        .child(div().min_w(px(40.0)).text_center().child(now.to_string()))
                        .child(move_by("more", Glyph::ChevronRight, now.saturating_add(step).min(max))),
                )
            }
            (SettingKind::Choice { options, .. }, value) => {
                let chosen = if let Value::Text(v) = value { v } else { String::new() };
                let options: Vec<_> = options
                    .iter()
                    .map(|o| (SharedString::from(o.value.clone()), SharedString::from(o.label.get(code).to_owned())))
                    .collect();
                row.below().control(segmented(
                    element,
                    label,
                    options,
                    chosen,
                    move |value, _, cx| set(Value::Text(value.to_string()), cx),
                    cx,
                ))
            }
            (SettingKind::Text { .. }, value) => {
                let text = if let Value::Text(v) = value { v } else { String::new() };
                let (state, _) = self.texts.entry((id, key)).or_insert_with(|| {
                    let state = cx.new(|cx| InputState::new(window, cx).default_value(text));
                    let changed = cx.subscribe(&state, move |_, state, event: &InputEvent, cx| {
                        // Not at each letter: the extension is told of every change.
                        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            let value = state.read(cx).value().to_string();
                            set(Value::Text(value), cx);
                        }
                    });
                    (state, changed)
                });
                row.below().control(text_field(element, state, label, cx))
            }
        }
        .into_any_element()
    }

    fn offered(&self, entry: &RegistryEntry, list: &List, job: Option<Job>, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let m = cx.ui().metrics();
        let name = SharedString::from(entry.name.get(language(lang)).to_owned());
        let mut about = String::from(entry.repo.clone());
        if let Some(author) = &entry.author {
            about = format!("{} · {about}", t::by(lang, author));
        }
        if !list.own {
            about = format!("{about} · {}", t::listed_by(lang, &list.repo));
        }
        let failed = if let Some(Job::Failed(text)) = &job { Some(text.clone()) } else { None };
        let label = match job {
            Some(Job::Looking) => t::LOOKING,
            Some(Job::Installing) => t::INSTALLING,
            _ => t::INSTALL,
        };
        let busy = matches!(job, Some(Job::Looking | Job::Installing));
        let (id, repo, key) = (entry.id.clone(), entry.repo.clone(), entry.key.clone());
        let install = button(ElementId::Name(format!("install-{id}").into()), cx.t(label), Emphasis::Tonal, cx)
            .disabled(busy)
            .on_click(move |_, _, cx| {
                if let Some(store) = store(cx) {
                    store.update(cx, |store, cx| store.look(id.clone(), repo.clone(), key.clone(), cx));
                }
            });
        div()
            .flex()
            .py(px(m.gap * 1.25))
            .gap(px(m.padding * 0.75))
            .child(picture(&name, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(div().type_scale(Type::Label).child(name))
                    .child(div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(about))
                    .child(div().type_scale(Type::Body).child(entry.description.get(language(lang)).to_owned()))
                    .children(
                        failed
                            .map(|text| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(text)),
                    ),
            )
            .child(div().flex_none().child(install))
            .into_any_element()
    }
}

/// Extensions have no picture: their initial is one.
fn picture(name: &str, cx: &App) -> Div {
    let side = cx.ui().metrics().avatar_message.max(28.0);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .rounded(cx.ui().radius(side * 0.3))
        .bg(color(ColorRole::TERTIARY_CONTAINER))
        .text_color(color(ColorRole::ON_TERTIARY_CONTAINER))
        .text_size(px(side * 0.45))
        .font_weight(FontWeight::SEMIBOLD)
        .child(initials(name, 1))
}

impl Render for Extensions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let page = div().flex().flex_col().gap(px(m.padding));
        let quiet = |text: SharedString| {
            div().type_scale(Type::Body).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text)
        };
        let (Some(host), Some(store_entity)) = (plugins::host(cx).cloned(), store(cx)) else {
            return page.child(quiet(cx.t(t::UNAVAILABLE)));
        };
        let installed = host.list();
        let line = |text: SharedString| quiet(text).py(px(m.gap)).into_any_element();
        let mine: Vec<_> = if installed.is_empty() {
            vec![line(cx.t(t::NONE_INSTALLED))]
        } else {
            installed.iter().map(|info| self.installed(info, window, cx)).collect()
        };
        let store = store_entity.read(cx);
        let waiting = store.lists.iter().any(|l| matches!(l.catalogue, Catalogue::NotAsked | Catalogue::Loading));
        let all = lists::offered(&store.lists);
        let new = all.filter(|(e, _)| !installed.iter().any(|i| i.manifest.id == e.id));
        let mut offered: Vec<_> =
            new.map(|(e, list)| self.offered(e, list, store.jobs.get(&e.id).cloned(), cx)).collect();
        for list in &store.lists {
            let Catalogue::Failed(why) = &list.catalogue else { continue };
            let retry = button(
                ElementId::Name(format!("retry-{}", list.repo).into()),
                cx.t(crate::i18n::common::RETRY),
                Emphasis::Tonal,
                cx,
            )
            .on_click({
                let (store, repo) = (store_entity.clone(), list.repo.clone());
                move |_, _, cx| store.update(cx, |store, cx| store.load_list(repo.clone(), cx))
            });
            let row = SettingRow::new(t::list_failed(cx.lang(), &list.repo)).detail(cx.t(*why)).control(retry);
            offered.push(row.into_any_element());
        }
        if waiting {
            offered.extend(
                (0..2).map(|_| div().py(px(m.gap)).child(skeleton(relative(1.0), px(48.0), cx)).into_any_element()),
            );
        } else if store.lists.is_empty() {
            offered.push(line(cx.t(t::NO_LIST)));
        } else if offered.is_empty() {
            offered.push(line(cx.t(t::CATALOGUE_EMPTY)));
        }
        let job = self.asked.as_ref().and_then(|a| store.jobs.get(a).cloned());
        let busy = matches!(job, Some(Job::Looking | Job::Installing));
        let said = match (&job, self.invalid) {
            (_, true) => Some((cx.t(t::NOT_A_REPOSITORY), ColorRole::ERROR)),
            (Some(Job::Failed(text)), _) => Some((text.clone(), ColorRole::ERROR)),
            (Some(Job::Looking), _) => Some((cx.t(t::LOOKING), ColorRole::ON_SURFACE_VARIANT)),
            (Some(Job::Installing), _) => Some((cx.t(t::INSTALLING), ColorRole::ON_SURFACE_VARIANT)),
            (None, _) => None,
        };
        // Folders that could not be read have no other place to say it.
        let folders = store.jobs.iter().filter_map(|(job, state)| match state {
            Job::Failed(text) if std::path::Path::new(job).is_absolute() => Some(format!("{job}: {text}")),
            _ => None,
        });
        let folders: Vec<_> =
            folders.map(|text| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(text)).collect();
        let find = button("find", cx.t(t::FIND), Emphasis::Tonal, cx)
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| this.find(cx)));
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
                        "repository",
                        &self.repository,
                        cx.t(t::REPOSITORY),
                        cx,
                    )))
                    .child(find),
            )
            .children(said.map(|(text, ink)| div().type_scale(Type::Small).text_color(color(ink)).child(text)));
        let mut more = vec![
            SettingRow::new(cx.t(t::FROM_GITHUB))
                .detail(cx.t(t::FROM_GITHUB_DETAIL))
                .below()
                .control(field)
                .into_any_element(),
        ];
        if cx.core().read(|s| s.settings.developer_mode) {
            let choose =
                button("folder", cx.t(t::CHOOSE), Emphasis::Tonal, cx).on_click(|_, _, cx| plugins::choose_folder(cx));
            more.push(
                SettingRow::new(cx.t(t::FROM_FOLDER))
                    .detail(cx.t(t::FROM_FOLDER_DETAIL))
                    .control(choose)
                    .into_any_element(),
            );
            more.extend(folders.into_iter().map(IntoElement::into_any_element));
        }
        // GitHub shows the branch of its home page for HEAD.
        let language = if cx.lang() == Lang::French { "" } else { "#english" };
        let guide = format!("{}/blob/HEAD/docs/CREATE_EXTENSION.md{language}", updates::repository().url());
        more.push(
            SettingRow::new(cx.t(t::CREATE))
                .detail(cx.t(t::CREATE_DETAIL))
                .control(
                    button("guide", cx.t(t::OPEN_GUIDE), Emphasis::Text, cx)
                        .on_click(move |_, _, cx| _ = turbocord_ui::open_link(&guide, cx)),
                )
                .into_any_element(),
        );
        page.child(quiet(cx.t(t::INTRO)))
            .child(setting_group(Some(cx.t(t::INSTALLED)), mine, cx))
            .child(setting_group(Some(cx.t(t::CATALOGUE)), offered, cx))
            .child(setting_group(None, more, cx))
            .children(self.lists.clone())
    }
}
