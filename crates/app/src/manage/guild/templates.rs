//! The template of a guild: a copy from which anyone with its link creates another one.

use crate::{
    dialogs::template::link,
    format,
    i18n::{Translate, admin as t, menus as mt},
    manage::{
        draft::{self, Draft, Drafted},
        picks::problem,
        widgets::{Loaded, field_gap, hint},
    },
    overlay::{self, Confirm},
    shared::{AppExt, act_then, copy},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Key, client::TemplateEdit, clock};
use turbocord_model::GuildTemplate;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button, text_field},
    icons::{Glyph, icon},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// In characters.
const NAME: usize = 100;
const DESCRIPTION: usize = 120;

pub struct Template {
    guild: Key,
    /// A guild has one at most.
    known: Loaded<Option<GuildTemplate>>,
    name: Entity<InputState>,
    description: Entity<InputState>,
    /// It is being copied again.
    copying: bool,
    draft: Draft,
    _typed: [Subscription; 2],
}

impl Template {
    pub fn new(guild: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (name, description) = (cx.new(|cx| InputState::new(window, cx)), cx.new(|cx| InputState::new(window, cx)));
        let typed = [&name, &description].map(|f| cx.subscribe(f, |_, _, _: &InputEvent, cx| cx.notify()));
        let this = Self {
            guild,
            known: Loaded::Waiting,
            name,
            description,
            copying: false,
            draft: Draft::default(),
            _typed: typed,
        };
        this.load(window, cx);
        this
    }

    fn load(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn_in(window, async move |this, cx| {
            let result = core.guild_templates(guild).await.map(|all| all.into_iter().next());
            let _ = this.update_in(cx, |this, window, cx| {
                this.known = Loaded::from(result, cx);
                this.reset(window, cx);
            });
        })
        .detach();
    }

    fn template(&self) -> Option<&GuildTemplate> {
        self.known.ready()?.as_ref()
    }

    fn written(&self, cx: &App) -> (String, Option<String>) {
        let read = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        (read(&self.name), Some(read(&self.description)).filter(|d| !d.is_empty()))
    }

    /// What differs from the server, once there is a template.
    fn edit(&self, cx: &App) -> Option<TemplateEdit> {
        let known = self.template()?;
        let (name, description) = self.written(cx);
        let was = known.description.clone().filter(|d| !d.is_empty());
        let edit = TemplateEdit {
            name: (!name.is_empty() && name != known.name).then_some(name),
            description: (description != was).then_some(description),
        };
        (edit.name.is_some() || edit.description.is_some()).then_some(edit)
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (name, description) = self.written(cx);
        let edit = TemplateEdit { name: Some(name), description: Some(description) };
        let guild = self.guild;
        draft::run(
            self,
            window,
            cx,
            |core| async move { core.create_template(guild, edit).await },
            |this, made, window, cx| {
                this.known = Loaded::Ready(Some(made));
                this.reset(window, cx);
            },
        );
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.template().map(|t| t.code.clone()).filter(|_| !self.copying) else { return };
        self.copying = true;
        cx.notify();
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn(async move |this, cx| {
            let result = core.sync_template(guild, code).await;
            let _ = this.update(cx, |this, cx| {
                this.copying = false;
                match result {
                    Ok(new) => this.known = Loaded::Ready(Some(new)),
                    Err(e) => overlay::toast(crate::errors::describe(&e, cx.lang()), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.template().map(|t| t.code.clone()) else { return };
        let question = Confirm {
            title: cx.t(t::DELETE_TEMPLATE_TITLE),
            text: cx.t(t::DELETE_TEMPLATE_TEXT),
            action: cx.t(t::DELETE_TEMPLATE),
            danger: true,
        };
        let (guild, this) = (self.guild, cx.weak_entity());
        overlay::confirm(question, window, cx, move |_, cx| {
            let (this, code) = (this.clone(), code.clone());
            act_then(
                cx,
                |core| async move { core.delete_template(guild, code).await },
                move |(), cx| {
                    crate::shared::with_window(cx, move |window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.known = Loaded::Ready(None);
                            this.reset(window, cx);
                        });
                    });
                },
            );
        });
    }

    fn fields(&self, cx: &App) -> [AnyElement; 2] {
        [
            text_field("name", &self.name, cx.t(t::TEMPLATE_NAME), cx).max_length(NAME).into_any_element(),
            text_field("description", &self.description, cx.t(t::TEMPLATE_DESCRIPTION), cx)
                .max_length(DESCRIPTION)
                .into_any_element(),
        ]
    }

    fn current(&self, known: &GuildTemplate, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let address = link(self.guild.instance, &known.code, cx);
        let copied = address.clone();
        let when = known
            .updated_at
            .as_deref()
            .and_then(clock::parse_iso)
            .map(|at| t::copied_on(lang, format::relative(lang, (at as i64 - clock::now_ms() as i64) / 1000)));
        let uses = crate::i18n::manage::uses(lang, crate::i18n::grouped(lang, known.usage_count));
        let facts = [when, Some(uses)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let address = div()
            .flex()
            .items_center()
            .gap(px(m.gap))
            .child(div().font_family(cx.ui().mono_family()).type_scale(Type::Body).child(address))
            .child(IconBtn::new("copy", Glyph::Copy, cx.t(mt::COPY_LINK)).on_click(move |_, _, cx| {
                copy(copied.clone(), cx);
            }));
        let sync = button("sync", cx.t(t::SYNC_TEMPLATE), Emphasis::Tonal, cx)
            .disabled(self.copying)
            .on_click(cx.listener(|this, _, _, cx| this.sync(cx)));
        let dirty = known.is_dirty.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_color(color(ColorRole::TERTIARY))
                .type_scale(Type::Small)
                .child(icon(Glyph::SyncProblem, px(m.icon_small)))
                .child(cx.t(t::DIRTY))
        });
        let rows = [
            SettingRow::new(cx.t(t::TEMPLATE_LINK)).detail(facts).control(address).below().into_any_element(),
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(m.gap))
                .py(px(m.gap))
                .child(sync)
                .child(
                    button("delete", cx.t(t::DELETE_TEMPLATE), Emphasis::Text, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
                )
                .children(dirty)
                .into_any_element(),
        ];
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            .child(setting_group(None, rows, cx))
            .children(self.fields(cx))
    }

    fn first(&self, cx: &mut Context<Self>) -> Div {
        let ready = !self.draft.busy && !self.written(cx).0.is_empty();
        let create = button("create", cx.t(t::CREATE_TEMPLATE), Emphasis::Filled, cx)
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx)));
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            .children(self.fields(cx))
            .children(self.draft.error.clone().map(problem))
            .child(div().flex().child(create))
    }
}

impl Drafted for Template {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((edit, code)) = self.edit(cx).zip(self.template().map(|t| t.code.clone())) else { return };
        let guild = self.guild;
        draft::run(
            self,
            window,
            cx,
            |core| async move { core.edit_template(guild, code, edit).await },
            |this, new, window, cx| {
                this.known = Loaded::Ready(Some(new));
                this.reset(window, cx);
            },
        );
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (name, description) =
            self.template().map(|t| (t.name.clone(), t.description.clone().unwrap_or_default())).unwrap_or_default();
        self.name.update(cx, |f, cx| f.set_value(name, window, cx));
        self.description.update(cx, |f, cx| f.set_value(description, window, cx));
        cx.notify();
    }
}

impl Render for Template {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        // While there is none, the page has a button of its own, and its own place for an error.
        let bar = match self.template().is_some() {
            true => draft::bar(self, self.edit(cx).is_some(), window, cx),
            false => None,
        };
        let waiting = self.known.placeholder(cx.listener(|this, _, window, cx| this.load(window, cx)), cx);
        let content = self.known.ready().cloned().map(|known| match known {
            Some(known) => self.current(&known, cx),
            None => self.first(cx),
        });
        let fact = |glyph, text, role| {
            div()
                .flex()
                .gap(px(m.gap))
                .child(icon(glyph, px(m.icon_small)).text_color(color(role)))
                .child(div().flex_1().min_w_0().type_scale(Type::Body).child(cx.t(text)))
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            // Room for the bar of unsaved changes.
            .pb(px(72.0))
            .child(hint(cx.t(t::TEMPLATE_INTRO)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(m.gap * 0.75))
                    .child(fact(Glyph::Check, t::TEMPLATE_COPIES, ColorRole::PRIMARY))
                    .child(fact(Glyph::Close, t::TEMPLATE_LEAVES, ColorRole::ERROR)),
            )
            .children(waiting)
            .children(content)
            .children(bar)
    }
}
