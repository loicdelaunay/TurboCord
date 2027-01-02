//! A new guild, empty or from a template, with its name and its icon.

use crate::{
    errors,
    i18n::{Text, Translate, admin, common, invites as t, manage as mt},
    manage::{
        pictures::{self, Picture},
        widgets::{PictureField, field_gap},
    },
    overlay,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Core, InstanceId, Key, Snowflake, client::ChannelEdit};
use turbocord_model::ChannelKind;
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, chip, text_field},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// A category and its channels, on top of what every new guild has.
struct Section {
    name: Text,
    channels: &'static [(Text, ChannelKind)],
}

struct Template {
    name: Text,
    glyph: Glyph,
    sections: &'static [Section],
}

const fn text(en: &'static str, fr: &'static str) -> Text {
    Text { en, fr }
}

const NEWS: (Text, ChannelKind) = (text("announcements", "annonces"), ChannelKind::Announcement);
const WELCOME: (Text, ChannelKind) = (text("welcome-and-rules", "bienvenue-et-règles"), ChannelKind::Text);
const RESOURCES: (Text, ChannelKind) = (text("resources", "ressources"), ChannelKind::Text);

const TEMPLATES: [Template; 7] = [
    Template { name: t::TEMPLATE_OWN, glyph: Glyph::Add, sections: &[] },
    Template {
        name: t::GAMING,
        glyph: Glyph::Activities,
        sections: &[Section {
            name: text("Games", "Jeux"),
            channels: &[
                (text("clips-and-highlights", "extraits-et-temps-forts"), ChannelKind::Text),
                (text("looking-for-players", "recherche-de-joueurs"), ChannelKind::Text),
            ],
        }],
    },
    Template {
        name: t::FRIENDS,
        glyph: Glyph::Symbols,
        sections: &[Section {
            name: text("Together", "Ensemble"),
            channels: &[
                (text("photos", "photos"), ChannelKind::Text),
                (text("going-out", "sorties"), ChannelKind::Text),
            ],
        }],
    },
    Template {
        name: t::STUDY,
        glyph: Glyph::Bookmark,
        sections: &[
            Section { name: text("Information", "Informations"), channels: &[WELCOME, RESOURCES] },
            Section {
                name: text("Work", "Travail"),
                channels: &[
                    (text("homework-help", "aide-aux-devoirs"), ChannelKind::Forum),
                    (text("session-planning", "organisation-des-séances"), ChannelKind::Text),
                ],
            },
        ],
    },
    Template {
        name: t::SCHOOL,
        glyph: Glyph::School,
        sections: &[Section {
            name: text("Information", "Informations"),
            channels: &[WELCOME, NEWS, RESOURCES, (text("meeting-plans", "réunions"), ChannelKind::Text)],
        }],
    },
    Template {
        name: t::CREATORS,
        glyph: Glyph::Brush,
        sections: &[
            Section { name: text("Information", "Informations"), channels: &[WELCOME, NEWS] },
            Section {
                name: text("Creations", "Créations"),
                channels: &[
                    (text("showcase", "vitrine"), ChannelKind::Text),
                    (text("ideas-and-feedback", "idées-et-retours"), ChannelKind::Forum),
                ],
            },
        ],
    },
    Template {
        name: t::COMMUNITY,
        glyph: Glyph::Place,
        sections: &[Section {
            name: text("Information", "Informations"),
            channels: &[WELCOME, NEWS, (text("events", "événements"), ChannelKind::Text), RESOURCES],
        }],
    },
];

pub fn open(instance: InstanceId, window: &mut Window, cx: &mut App) {
    let me = cx.core().read(|s| s.instance(instance).map(|i| i.me.display_name().to_owned())).unwrap_or_default();
    let usual = t::server_of(cx.lang(), me);
    let view = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(usual));
        let typed =
            cx.subscribe_in(&name, window, |this: &mut CreateGuild, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.create(window, cx),
                _ => cx.notify(),
            });
        CreateGuild { instance, template: None, name, icon: None, error: None, busy: false, _typed: typed }
    });
    overlay::dialog(view, window, cx);
}

struct CreateGuild {
    instance: InstanceId,
    /// Chosen first.
    template: Option<usize>,
    name: Entity<InputState>,
    icon: Option<Picture>,
    error: Option<SharedString>,
    busy: bool,
    _typed: Subscription,
}

/// Adds the channels of a template. The guild exists: one that is refused does
/// not take the others away.
async fn furnish(core: &Core, guild: Key, sections: Vec<(String, Vec<(String, ChannelKind)>)>) {
    for (name, channels) in sections {
        let category = ChannelEdit { name: Some(name), kind: Some(ChannelKind::Category), ..Default::default() };
        let parent: Option<Snowflake> = match core.create_channel(guild, category).await {
            Ok(category) => Some(category.id),
            Err(e) => {
                tracing::warn!("a category of the template was refused: {e}");
                None
            }
        };
        for (name, kind) in channels {
            let edit = |kind| ChannelEdit {
                name: Some(name.clone()),
                kind: Some(kind),
                parent_id: parent.map(Some),
                ..Default::default()
            };
            if let Err(e) = core.create_channel(guild, edit(kind)).await {
                // Discord keeps forums and announcements for communities.
                tracing::warn!("a channel of the template was refused: {e}");
                if kind != ChannelKind::Text {
                    let _ = core.create_channel(guild, edit(ChannelKind::Text)).await;
                }
            }
        }
    }
}

impl CreateGuild {
    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let Some(template) = self.template.map(|i| &TEMPLATES[i]).filter(|_| !self.busy && !name.is_empty()) else {
            return;
        };
        let lang = cx.lang();
        let channels = |s: &Section| s.channels.iter().map(|(n, k)| (n.get(lang).to_owned(), *k)).collect::<Vec<_>>();
        let sections: Vec<_> = template.sections.iter().map(|s| (s.name.get(lang).to_owned(), channels(s))).collect();
        let icon = self.icon.as_ref().and_then(Picture::data);
        let (core, instance) = (cx.core().clone(), self.instance);
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let made = core.create_guild(instance, name, icon).await;
            let result = match made {
                Ok(guild) => {
                    let guild = Key::new(instance, guild.id);
                    furnish(&core, guild, sections).await;
                    super::join::arrive(&core, guild).await;
                    Ok(guild)
                }
                Err(e) => Err(e),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(guild) => window.defer(cx, move |window, cx| {
                        overlay::close(window, cx);
                        // What everyone does next.
                        super::invite::open_for_guild(guild, window, cx);
                    }),
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, files: Option<Vec<std::path::PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let done = move |picture: Picture, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.icon = Some(picture);
                cx.notify();
            });
        };
        match files {
            Some(files) => pictures::read(files.into_iter().take(1).collect(), pictures::AVATAR, window, cx, done),
            None => pictures::pick(pictures::AVATAR, false, window, cx, done),
        }
    }

    fn templates(&self, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let row = |i: usize, template: &Template, cx: &mut Context<Self>| {
            div()
                .id(("template", i))
                .role(Role::Button)
                .aria_label(cx.t(template.name))
                .tab_index(0)
                .flex()
                .items_center()
                .w_full()
                .gap(field_gap(cx))
                .px(px(m.padding))
                .py(px(m.gap * 1.25))
                .rounded(cx.ui().radius(14.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
                .child(icon(template.glyph, px(m.icon)).text_color(color(ColorRole::PRIMARY)))
                .child(div().flex_1().min_w_0().type_scale(Type::Label).child(cx.t(template.name)))
                .child(icon(Glyph::ChevronRight, px(m.icon_small)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.template = Some(i);
                    overlay::focus_field(&this.name, window);
                    cx.notify();
                }))
        };
        let own = row(0, &TEMPLATES[0], cx);
        let others: Vec<_> = TEMPLATES.iter().enumerate().skip(1).map(|(i, t)| row(i, t, cx)).collect();
        // Which server it is on, when there are several.
        let known: Vec<_> = cx.core().read(|s| s.instances.iter().map(|i| (i.id(), i.config.name.clone())).collect());
        let instances = (known.len() > 1).then(|| {
            let chips = known.into_iter().map(|(id, name)| {
                chip(
                    ("instance", id.0 as usize),
                    crate::i18n::dialogs::on_instance(cx.lang(), name),
                    id == self.instance,
                    cx.listener(move |this, _, _, cx| {
                        this.instance = id;
                        cx.notify();
                    }),
                )
            });
            div().flex().flex_wrap().gap(px(m.gap)).children(chips.collect::<Vec<_>>())
        });
        let instance = self.instance;
        let link = button("template-link", cx.t(admin::USE_TEMPLATE), Emphasis::Text, cx)
            .on_click(move |_, window, cx| super::template::open(instance, window, cx));
        dialog_body()
            .gap(px(m.gap))
            .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::CREATE_TEXT)))
            .children(instances)
            .child(own)
            .child(div().pt(px(m.gap)).type_scale(Type::Label).child(cx.t(t::TEMPLATES)))
            .children(others)
            .child(div().flex().justify_center().pt(px(m.gap)).child(link))
    }
}

impl Render for CreateGuild {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.template.is_none() {
            return dialog("create-guild", cx.t(t::CREATE_TITLE), |window, cx| _ = overlay::close(window, cx))
                .content(self.templates(cx));
        }
        const SIDE: f32 = 88.0;
        let name: SharedString = self.name.read(cx).value().to_string().into();
        let ready = !self.busy && !name.trim().is_empty();
        let (this, dropped) = (cx.weak_entity(), cx.weak_entity());
        let source = self.icon.as_ref().map(|p| p.preview.clone());
        let field = PictureField { source, letters: name, width: SIDE, height: SIDE, radius: cx.ui().round(SIDE) };
        let icon = field.render(
            "icon",
            cx.t(t::UPLOAD),
            cx,
            move |_, window, cx| _ = this.update(cx, |this, cx| this.pick(None, window, cx)),
            move |files, window, cx| _ = dropped.update(cx, |this, cx| this.pick(Some(files), window, cx)),
            None,
        );
        let error =
            self.error.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        dialog("create-guild", cx.t(t::CUSTOMIZE_TITLE), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .gap(field_gap(cx))
                    .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::CUSTOMIZE_TEXT)))
                    .child(div().flex().justify_center().child(icon))
                    .child(text_field("name", &self.name, cx.t(mt::NAME), cx).max_length(100))
                    .children(error),
            )
            .action(button("back", cx.t(common::BACK), Emphasis::Text, cx).disabled(self.busy).on_click(cx.listener(
                |this, _, _, cx| {
                    this.template = None;
                    cx.notify();
                },
            )))
            .action(
                button("create", cx.t(mt::CREATE), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
            )
    }
}
