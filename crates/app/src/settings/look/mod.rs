//! Appearance: themes, densities, and what the user changes in all of them.

mod cards;
mod editor;
mod import;
mod seeds;

use crate::{
    bridge::follow,
    graphics,
    i18n::{Text, Translate, settings as t, themes as th},
    look::Look,
    overlay::{self, Confirm},
    shared::{AppExt, copy},
    themes,
};
use cards::{Card, Previews, density_card, font_card, font_sample, theme_card};
use editor::{Editor, Left};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Animations, Appearance as Mode, Change, Density, Settings};
use turbocord_theme::{Theme, Watcher};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button, segmented, switch, text_field},
    fonts,
    icons::Glyph,
    overlay::MenuEntry,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Appearance {
    previews: Previews,
    editor: Option<(Entity<Editor>, Subscription)>,
    font: Entity<InputState>,
    /// Under the pointer: its sample is shown instead of that of the chosen one.
    tried: Option<Option<&'static str>>,
    /// Of the page around: the editor starts at its top.
    scroll: ScrollHandle,
    /// Files edited elsewhere show at once while this page is open.
    _watcher: Option<Watcher>,
    _subscriptions: Vec<Subscription>,
}

const MODES: [(&str, Text, Mode); 3] = [
    ("system", t::MODE_SYSTEM, Mode::System),
    ("light", t::MODE_LIGHT, Mode::Light),
    ("dark", t::MODE_DARK, Mode::Dark),
];
const DENSITIES: [(Text, Density); 4] = [
    (t::SUPER_COMPACT, Density::SuperCompact),
    (t::COMPACT, Density::Compact),
    (t::NORMAL, Density::Normal),
    (t::LARGE, Density::Large),
];
const ANIMATIONS: [(&str, Text, Animations); 3] = [
    ("always", t::ALWAYS, Animations::Always),
    ("on-hover", t::ON_HOVER, Animations::OnHover),
    ("never", t::NEVER, Animations::Never),
];
const CONTRASTS: [(&str, Text, Option<f32>); 5] = [
    ("theme", th::OF_THEME, None),
    ("soft", th::SOFT, Some(-0.5)),
    ("standard", th::STANDARD, Some(0.0)),
    ("strong", th::MEDIUM, Some(0.5)),
    ("strongest", th::HIGH, Some(1.0)),
];
const SHAPES: [(&str, Text, Option<f32>); 5] = [
    ("theme", th::OF_THEME, None),
    ("square", th::SQUARE, Some(0.0)),
    ("slight", th::SLIGHT, Some(0.5)),
    ("standard", th::STANDARD, Some(1.0)),
    ("round", th::ROUND, Some(1.5)),
];

/// A choice between a few values, applied at once.
fn choice<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    label: Text,
    values: &'static [(&'static str, Text, T); N],
    current: T,
    set: fn(&mut Settings, T),
    cx: &App,
) -> impl IntoElement + use<T, N> {
    let selected = values.iter().find(|(.., v)| *v == current).map_or("", |(key, ..)| *key);
    let options: Vec<_> = values.iter().map(|(key, label, _)| (SharedString::from(*key), cx.t(*label))).collect();
    segmented(
        id,
        cx.t(label),
        options,
        selected,
        move |key, _, cx| {
            if let Some((.., value)) = values.iter().find(|(k, ..)| *k == key.as_ref()) {
                cx.core().update_settings(|s| set(s, *value));
            }
        },
        cx,
    )
}

const CARDS: [(&str, Text, graphics::Card); 3] = [
    ("automatic", t::CARD_AUTOMATIC, graphics::Card::Automatic),
    ("saving", t::CARD_SAVING, graphics::Card::Saving),
    ("fast", t::CARD_FAST, graphics::Card::Fast),
];

/// Whether the text system has this font, or we do.
fn is_installed(font: &str, cx: &App) -> bool {
    fonts::is_ours(font) || cx.text_system().all_font_names().iter().any(|name| name.eq_ignore_ascii_case(font))
}

impl Appearance {
    pub fn new(scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let font = cx.core().read(|s| s.settings.font.clone()).unwrap_or_default();
        let font = cx.new(|cx| InputState::new(window, cx).default_value(font));
        let subscriptions = vec![
            follow(cx, |_, batch, cx| {
                if batch.has(Change::Settings) {
                    cx.notify();
                }
            }),
            cx.observe_global::<Look>(|_, cx| cx.notify()),
            cx.subscribe(&font, |_, font, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let typed = font.read(cx).value().trim().to_owned();
                    // Half a name is no font: the window would jump at each letter.
                    if typed.is_empty() || is_installed(&typed, cx) {
                        cx.core().update_settings(|s| s.font = (!typed.is_empty()).then_some(typed));
                    }
                    cx.notify();
                }
            }),
        ];
        fonts::load_all(cx);
        // The files may have changed since the start.
        themes::reload(cx);
        Self {
            previews: Previews::default(),
            editor: None,
            font,
            tried: None,
            scroll,
            _watcher: themes::watch(cx),
            _subscriptions: subscriptions,
        }
    }

    /// `mine`: it has a file, which saving replaces.
    fn edit(&mut self, theme: Theme, mine: bool, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| Editor::new(theme, mine, window, cx));
        let left = cx.subscribe(&editor, |this, _, _: &Left, cx| {
            this.editor = None;
            cx.notify();
        });
        self.editor = Some((editor, left));
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn menu(
        &self,
        theme: &Theme,
        mine: bool,
        cx: &Context<Self>,
    ) -> impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static + use<> {
        let (this, theme) = (cx.weak_entity(), theme.clone());
        move |at, window, cx| {
            let (this, theme) = (this.clone(), theme.clone());
            overlay::menu(at, window, cx, move |_, cx| entries(&this, &theme, mine, cx));
        }
    }

    fn themes(&mut self, current: &str, dark: bool, cx: &mut Context<Self>) -> Div {
        let menu_label = cx.t(th::ACTIONS);
        let cards: Vec<_> = cards::themes(cx)
            .into_iter()
            .map(|(theme, mine)| {
                let card = Card {
                    selected: theme.id == current,
                    dark,
                    menu_label: menu_label.clone(),
                    on_menu: Box::new(self.menu(&theme, mine, cx)),
                };
                theme_card(&theme, card, &mut self.previews, cx)
            })
            .collect();
        let new = button("new", cx.t(th::NEW), Emphasis::Tonal, cx).on_click(cx.listener(|this, _, window, cx| {
            let name = cx.t(th::MY_THEME).to_string();
            let id = themes::free_id(&name, &cx.global::<Look>().library);
            let seed = turbocord_theme::Rgb::from_u32(cx.ui().theme().seed);
            this.edit(Theme::new(id, name, seed), false, window, cx);
        }));
        let import =
            button("import", cx.t(th::IMPORT), Emphasis::Tonal, cx).on_click(|_, window, cx| import::open(window, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(div().flex().flex_wrap().gap(px(8.0)).children(cards))
            .child(div().flex().gap(px(8.0)).child(new).child(import))
    }

    /// Files of the user that could not be read, with the lines to look at.
    fn broken(&self, cx: &App) -> Vec<AnyElement> {
        let lang = cx.lang();
        let broken = cx.global::<Look>().library.broken.iter().map(|broken| {
            let file = broken.path.file_name().unwrap_or_default().to_string_lossy();
            let problems = themes::describe_error(&broken.error, lang);
            let path = broken.path.clone();
            SettingRow::new(th::broken(lang, file)).detail(problems.join("\n")).control(
                button(ElementId::Name(path.display().to_string().into()), cx.t(th::OPEN_FILE), Emphasis::Text, cx)
                    .on_click(move |_, _, cx| cx.open_with_system(&path)),
            )
        });
        broken.map(IntoElement::into_any_element).collect()
    }

    /// Ours, each written with itself, then a sample of the one under the pointer.
    fn fonts(&self, chosen: Option<&str>, cx: &Context<Self>) -> Div {
        let theme = cx.core().read(|s| s.settings.theme.clone());
        let of_theme = cx.global::<Look>().library.get(&theme).and_then(|e| e.theme.font.family.clone());
        let of_theme = of_theme.map(SharedString::from);
        let all = std::iter::once(None).chain(fonts::ALL.iter().map(|font| Some(font.name)));
        let cards = all.map(|name| {
            let selected = match (name, chosen) {
                (Some(name), Some(chosen)) => name.eq_ignore_ascii_case(chosen),
                (None, None) => true,
                _ => false,
            };
            let family = name.map(SharedString::from).or(of_theme.clone()).unwrap_or_else(|| cx.ui().default_family());
            let label = name.map_or_else(|| cx.t(th::FONT_OF_THEME), SharedString::from);
            let choose = cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.font.update(cx, |field, cx| field.set_value(name.unwrap_or_default(), window, cx));
                cx.core().update_settings(|s| s.font = name.map(str::to_owned));
            });
            let hover = cx.listener(move |this, over: &bool, _, cx| {
                if *over {
                    this.tried = Some(name);
                } else if this.tried == Some(name) {
                    this.tried = None;
                }
                cx.notify();
            });
            font_card(family, label, selected, cx).on_click(choose).on_hover(hover)
        });
        let shown = match self.tried {
            Some(name) => name.map(SharedString::from).or(of_theme.clone()),
            None => chosen.map(|name| name.to_owned().into()).or(of_theme.clone()),
        };
        let family = shown.unwrap_or_else(|| cx.ui().default_family());
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(div().flex().flex_wrap().gap(px(8.0)).children(cards.collect::<Vec<_>>()))
            .child(font_sample(family, cx))
    }

    /// The graphics card, with the name of the one in use.
    fn card(&self, window: &Window, cx: &Context<Self>) -> SettingRow {
        let current = graphics::chosen();
        let selected = CARDS.iter().find(|(.., card)| *card == current).map_or("", |(key, ..)| *key);
        let options: Vec<_> = CARDS.iter().map(|(key, label, _)| (SharedString::from(*key), cx.t(*label))).collect();
        let this = cx.weak_entity();
        let choice = segmented(
            "card",
            cx.t(t::CARD),
            options,
            selected,
            move |key, _, cx| {
                let Some((.., card)) = CARDS.iter().find(|(k, ..)| *k == key.as_ref()) else { return };
                match graphics::choose(*card) {
                    Ok(()) => overlay::toast(cx.t(t::CARD_NEXT_START), cx),
                    Err(e) => {
                        tracing::warn!("cannot choose the graphics card: {e:#}");
                        overlay::toast(cx.t(t::CARD_FAILED), cx);
                    }
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            },
            cx,
        );
        let used = window.gpu_specs().map(|specs| t::card_in_use(cx.lang(), specs.device_name));
        let detail =
            [used, Some(cx.t(t::CARD_DETAIL).to_string())].into_iter().flatten().collect::<Vec<_>>().join("\n");
        SettingRow::new(cx.t(t::CARD)).detail(detail).below().control(choice)
    }

    fn densities(&self, s: &Settings, cx: &App) -> Div {
        let automatic = density_card(
            None,
            cx.t(th::AUTOMATIC),
            s.auto_density,
            |_, cx| cx.core().update_settings(|s| s.auto_density = true),
            cx,
        );
        let cards = DENSITIES.map(|(label, density)| {
            density_card(
                Some(density),
                cx.t(label),
                !s.auto_density && s.density == density,
                move |_, cx| cx.core().update_settings(|s| (s.density, s.auto_density) = (density, false)),
                cx,
            )
        });
        div().flex().flex_wrap().gap(px(8.0)).children(cards).child(automatic)
    }
}

fn entries(this: &WeakEntity<Appearance>, theme: &Theme, mine: bool, cx: &App) -> Vec<MenuEntry> {
    let edit = |label: Text, theme: Theme, mine: bool| {
        let this = this.clone();
        MenuEntry::new(cx.t(label), move |window, cx| {
            let theme = theme.clone();
            let _ = this.update(cx, |this, cx| this.edit(theme, mine, window, cx));
        })
    };
    let mut entries = Vec::new();
    if mine {
        entries.push(edit(th::EDIT, theme.clone(), true).icon(Glyph::Edit));
    }
    entries.push(edit(th::DUPLICATE, themes::duplicate(theme, cx), false).icon(Glyph::Copy));
    let id = theme.id.clone();
    entries.push(
        MenuEntry::new(cx.t(th::COPY), move |_, cx| {
            if let Some(text) = themes::text_of(&id, cx) {
                copy(text, cx);
            }
        })
        .icon(Glyph::Code)
        .separated(),
    );
    let id = theme.id.clone();
    entries.push(MenuEntry::new(cx.t(th::EXPORT), move |_, cx| export(&id, cx)).icon(Glyph::Download));
    if mine {
        let id = theme.id.clone();
        entries.push(
            MenuEntry::new(cx.t(th::OPEN_FILE), move |_, cx| {
                let source = cx.global::<Look>().library.get(&id).map(|e| e.source.clone());
                if let Some(turbocord_theme::Source::File(path)) = source {
                    cx.open_with_system(&path);
                }
            })
            .icon(Glyph::OpenNew),
        );
        let (id, name) = (theme.id.clone(), theme.name.clone());
        let delete = MenuEntry::new(cx.t(th::DELETE), move |window, cx| {
            let question = Confirm {
                title: th::delete_title(cx.lang(), &name).into(),
                text: cx.t(th::DELETE_TEXT),
                action: cx.t(th::DELETE),
                danger: true,
            };
            let id = id.clone();
            overlay::confirm(question, window, cx, move |_, cx| themes::delete(&id, cx));
        });
        entries.push(delete.icon(Glyph::Delete).danger().separated());
    }
    entries
}

fn export(id: &str, cx: &mut App) {
    let Some(text) = themes::text_of(id, cx) else { return };
    let folder = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
    let chosen = cx.prompt_for_new_path(&folder, Some(&format!("{id}.toml")));
    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(Ok(Some(path))) = chosen.await else { return };
        if let Err(e) = std::fs::write(&path, text) {
            tracing::warn!("a theme was not exported: {e}");
            cx.update(|cx| overlay::toast(cx.t(th::FAILED), cx));
        }
    })
    .detach();
}

impl Render for Appearance {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((editor, _)) = &self.editor {
            return editor.clone().into_any_element();
        }
        let s = cx.core().read(|s| s.settings.clone());
        let zoom = |id: &'static str, glyph, step: i32| {
            IconBtn::new(id, glyph, cx.t(t::ZOOM)).on_click(move |_, _, cx| {
                cx.core().update_settings(|s| s.zoom = (i32::from(s.zoom) + step).clamp(50, 200) as u16);
            })
        };
        let zoom = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(zoom("zoom-out", Glyph::ChevronLeft, -10))
            .child(div().w(px(56.0)).text_center().child(format!("{} %", s.zoom)))
            .child(zoom("zoom-in", Glyph::ChevronRight, 10));
        let dark = match s.appearance {
            Mode::Dark => true,
            Mode::Light => false,
            Mode::System => cx.ui().theme().dark,
        };
        let mode = SettingRow::new(cx.t(t::MODE)).control(choice(
            "mode",
            t::MODE,
            &MODES,
            s.appearance,
            |s, v| s.appearance = v,
            cx,
        ));
        let themes = SettingRow::new(cx.t(t::THEME)).below().control(self.themes(&s.theme, dark, cx));
        let you = SettingRow::new(cx.t(th::MATERIAL_YOU)).detail(cx.t(th::MATERIAL_YOU_DETAIL)).below().control(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    button("accent", cx.t(th::FROM_SYSTEM), Emphasis::Tonal, cx)
                        .on_click(|_, _, cx| themes::use_accent(cx)),
                )
                .child(
                    button("picture", cx.t(th::FROM_PICTURE), Emphasis::Tonal, cx)
                        .on_click(|_, _, cx| seeds::choose(cx)),
                ),
        );
        let mut look = vec![mode.into_any_element(), themes.into_any_element()];
        look.extend(self.broken(cx));
        look.push(you.into_any_element());

        let typed = self.font.read(cx).value().trim().to_owned();
        let unknown = !typed.is_empty() && !is_installed(&typed, cx);
        let font = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(self.fonts(s.font.as_deref(), cx).pb(px(8.0)))
            .child(text_field("font", &self.font, cx.t(th::FONT_OTHER), cx).error(unknown))
            .children(unknown.then(|| {
                div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(cx.t(th::FONT_UNKNOWN))
            }));
        let changes = [
            SettingRow::new(cx.t(th::CONTRAST)).below().control(choice(
                "contrast",
                th::CONTRAST,
                &CONTRASTS,
                s.contrast,
                |s, v| s.contrast = v,
                cx,
            )),
            SettingRow::new(cx.t(th::ROUNDNESS)).below().control(choice(
                "shape",
                th::ROUNDNESS,
                &SHAPES,
                s.roundness,
                |s, v| s.roundness = v,
                cx,
            )),
            SettingRow::new(cx.t(th::FONT)).detail(cx.t(th::FONT_DETAIL)).below().control(font),
        ];
        let density = if s.auto_density { th::AUTOMATIC_DETAIL } else { t::DENSITY_DETAIL };
        let bar = crate::shell::chrome::AVAILABLE.then(|| {
            SettingRow::new(cx.t(t::SYSTEM_BAR)).detail(cx.t(t::SYSTEM_BAR_DETAIL)).control(switch(
                "system-bar",
                cx.t(t::SYSTEM_BAR),
                s.system_title_bar,
                |on, _, cx| {
                    let on = *on;
                    cx.core().update_settings(|s| s.system_title_bar = on);
                },
            ))
        });
        let card = graphics::AVAILABLE.then(|| self.card(window, cx));
        let space = [
            SettingRow::new(cx.t(t::DENSITY)).detail(cx.t(density)).below().control(self.densities(&s, cx)),
            SettingRow::new(cx.t(t::ZOOM)).control(zoom),
            SettingRow::new(cx.t(t::ANIMATIONS)).control(choice(
                "animations",
                t::ANIMATIONS,
                &ANIMATIONS,
                s.animations,
                |s, v| s.animations = v,
                cx,
            )),
        ];
        let rows = |rows: Vec<SettingRow>| rows.into_iter().map(IntoElement::into_any_element).collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(setting_group(None, look, cx))
            .child(setting_group(None, rows(changes.into()), cx))
            .child(setting_group(None, rows(space.into_iter().chain(bar).chain(card).collect()), cx))
            .into_any_element()
    }
}
