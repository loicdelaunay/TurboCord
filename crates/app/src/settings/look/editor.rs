//! The theme editor: the window itself shows what is being changed.

use crate::{
    i18n::{Text, Translate, common, themes as t},
    look::{self, Look, role, ui_theme},
    overlay::{self, Confirm},
    themes,
};
use gpui_kit::{
    base::{
        input::{InputEvent, InputState},
        slider::{SliderEvent, SliderState},
    },
    prelude::*,
    *,
};
use turbocord_theme::{Mode, Rgb, Role as Paint, Theme, Tint, Variant};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    color_picker::{ColorPicked, ColorPicker},
    controls::{Emphasis, button, chip, segmented, slider, switch, text_field},
    icons::Glyph,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// The editor is done: back to the list.
pub struct Left;

/// Ideas of a main colour, around the wheel.
const SUGGESTIONS: [u32; 12] = [
    0x5865F2, 0x1565A9, 0x0E9F9A, 0x2E7D32, 0x7A9A01, 0xE0A100, 0xC4552D, 0xD13438, 0xC2185B, 0x8E24AA, 0x5D6B7A,
    0x6D4C41,
];

const VARIANTS: [(Variant, Text); 9] = [
    (Variant::TonalSpot, t::TONAL_SPOT),
    (Variant::Vibrant, t::VIBRANT),
    (Variant::Expressive, t::EXPRESSIVE),
    (Variant::Fidelity, t::FIDELITY),
    (Variant::Content, t::CONTENT),
    (Variant::Neutral, t::NEUTRAL),
    (Variant::Monochrome, t::MONOCHROME),
    (Variant::Rainbow, t::RAINBOW),
    (Variant::FruitSalad, t::FRUIT_SALAD),
];

/// The roles one wants to change by hand, in words.
const PAINTS: [(Paint, Text); 19] = [
    (Paint::Surface, t::ROLE_SURFACE),
    (Paint::SurfaceContainerLowest, t::ROLE_LOWEST),
    (Paint::SurfaceContainerLow, t::ROLE_LOW),
    (Paint::SurfaceContainer, t::ROLE_CONTAINER),
    (Paint::SurfaceContainerHigh, t::ROLE_HIGH),
    (Paint::SurfaceContainerHighest, t::ROLE_HIGHEST),
    (Paint::OnSurface, t::ROLE_TEXT),
    (Paint::OnSurfaceVariant, t::ROLE_TEXT_2),
    (Paint::OutlineVariant, t::ROLE_LINE),
    (Paint::Primary, t::ROLE_PRIMARY),
    (Paint::OnPrimary, t::ROLE_ON_PRIMARY),
    (Paint::SecondaryContainer, t::ROLE_SELECTED),
    (Paint::OnSecondaryContainer, t::ROLE_ON_SELECTED),
    (Paint::Tertiary, t::ROLE_TERTIARY),
    (Paint::Error, t::ROLE_ERROR),
    (Paint::ErrorContainer, t::ROLE_BADGE),
    (Paint::OnErrorContainer, t::ROLE_ON_BADGE),
    (Paint::Success, t::ROLE_ONLINE),
    (Paint::Warning, t::ROLE_IDLE),
];

/// Colours of messages, which Material has no role for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Line {
    Mention,
    Deleted,
    Own,
}

const LINES: [(Line, Text); 3] = [(Line::Mention, t::MENTION), (Line::Deleted, t::DELETED), (Line::Own, t::OWN)];

/// What the picker below the row changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Paint(Paint),
    Line(Line),
}

pub struct Editor {
    /// As it was opened, or saved last.
    saved: Theme,
    theme: Theme,
    /// It has a file.
    mine: bool,
    /// Which of its two sets of exact colours is shown.
    dark: bool,
    every_role: bool,
    seed: Entity<ColorPicker>,
    open: Option<(Target, Entity<ColorPicker>, Subscription)>,
    name: Entity<InputState>,
    author: Entity<InputState>,
    family: Entity<InputState>,
    mono: Entity<InputState>,
    contrast: Entity<SliderState>,
    shape: Entity<SliderState>,
    size: Entity<SliderState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Left> for Editor {}

fn luminance(rgb: u32) -> f32 {
    let channel = |shift: u32| {
        let c = (rgb >> shift & 0xFF) as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What is written on what, to warn when it cannot be read.
fn below(paint: Paint) -> Option<Paint> {
    Some(match paint {
        Paint::OnSurface | Paint::OnSurfaceVariant | Paint::Error => Paint::Surface,
        Paint::OnPrimary => Paint::Primary,
        Paint::OnSecondaryContainer => Paint::SecondaryContainer,
        Paint::OnErrorContainer => Paint::ErrorContainer,
        _ => return None,
    })
}

impl Editor {
    pub fn new(theme: Theme, mine: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut field = |value: &str, cx: &mut Context<Self>| {
            let value = value.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let name = field(&theme.name, cx);
        let author = field(theme.author.as_deref().unwrap_or_default(), cx);
        let family = field(theme.font.family.as_deref().unwrap_or_default(), cx);
        let mono = field(theme.font.mono.as_deref().unwrap_or_default(), cx);
        let range = |min: f32, max: f32, step: f32, value: f32, cx: &mut Context<Self>| {
            cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(value))
        };
        let contrast = range(-1.0, 1.0, 0.1, theme.contrast, cx);
        let shape = range(0.0, 2.0, 0.05, theme.shape.scale, cx);
        let size = range(10.0, 20.0, 0.5, theme.font.size.clamp(10.0, 20.0), cx);
        let seed = cx.new(|cx| ColorPicker::new(theme.seed.to_u32(), SUGGESTIONS.to_vec(), window, cx));
        let typed = |field: &Entity<InputState>, set: fn(&mut Theme, String), cx: &mut Context<Self>| {
            cx.subscribe(field, move |this, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = field.read(cx).value().trim().to_owned();
                    this.change(|theme| set(theme, value), cx);
                }
            })
        };
        let slid = |state: &Entity<SliderState>, set: fn(&mut Theme, f32), cx: &mut Context<Self>| {
            cx.subscribe(state, move |this, _, event: &SliderEvent, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let value = value.end();
                this.change(|theme| set(theme, value), cx);
            })
        };
        let subscriptions = vec![
            typed(&name, |t, v| t.name = v, cx),
            typed(&author, |t, v| t.author = (!v.is_empty()).then_some(v), cx),
            typed(&family, |t, v| t.font.family = (!v.is_empty()).then_some(v), cx),
            typed(&mono, |t, v| t.font.mono = (!v.is_empty()).then_some(v), cx),
            slid(&contrast, |t, v| t.contrast = v, cx),
            slid(&shape, |t, v| t.shape.scale = v, cx),
            slid(&size, |t, v| t.font.size = v, cx),
            cx.subscribe(&seed, |this, _, picked: &ColorPicked, cx| {
                let seed = Rgb::from_u32(picked.0);
                this.change(|theme| theme.seed = seed, cx);
            }),
            // Its file was saved by another program.
            cx.observe_global_in::<Look>(window, |this, window, cx| this.reloaded(window, cx)),
        ];
        cx.on_release(|_, cx| look::preview(None, cx)).detach();
        look::preview(Some(theme.clone()), cx);
        Self {
            saved: theme.clone(),
            dark: cx.ui().theme().dark,
            theme,
            mine,
            every_role: false,
            seed,
            open: None,
            name,
            author,
            family,
            mono,
            contrast,
            shape,
            size,
            _subscriptions: subscriptions,
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut Theme), cx: &mut Context<Self>) {
        f(&mut self.theme);
        look::preview(Some(self.theme.clone()), cx);
        cx.notify();
    }

    /// Takes the content of the file, unless something here is not saved.
    fn reloaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let library = &cx.global::<Look>().library;
        let Some(current) = library.get(&self.saved.id).filter(|_| self.mine).map(|e| e.theme.clone()) else { return };
        if current == self.saved || self.theme != self.saved {
            return;
        }
        (self.saved, self.theme) = (current.clone(), current.clone());
        self.open = None;
        let set = |field: &Entity<InputState>, value: Option<&str>, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.unwrap_or_default().to_owned();
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        };
        set(&self.name, Some(&current.name), window, cx);
        set(&self.author, current.author.as_deref(), window, cx);
        set(&self.family, current.font.family.as_deref(), window, cx);
        set(&self.mono, current.font.mono.as_deref(), window, cx);
        self.seed.update(cx, |seed, cx| seed.set(current.seed.to_u32(), window, cx));
        let values =
            [(&self.contrast, current.contrast), (&self.shape, current.shape.scale), (&self.size, current.font.size)];
        for (state, value) in values {
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        look::preview(Some(current), cx);
        overlay::toast(cx.t(t::CHANGED_OUTSIDE), cx);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.theme.name.is_empty() {
            self.theme.name = cx.t(t::MY_THEME).into();
        }
        if !self.mine {
            // Named as it is now, not as when it was opened.
            self.theme.id = themes::free_id(&self.theme.name, &cx.global::<Look>().library);
            self.mine = true;
        }
        self.saved = self.theme.clone();
        themes::keep(self.theme.clone(), cx);
        overlay::toast(t::saved(cx.lang(), &self.theme.name), cx);
        cx.notify();
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.theme == self.saved && self.mine {
            return cx.emit(Left);
        }
        let question = Confirm {
            title: cx.t(t::UNSAVED_TITLE),
            text: cx.t(t::UNSAVED_TEXT),
            action: cx.t(t::LEAVE),
            danger: true,
        };
        let this = cx.weak_entity();
        overlay::confirm(question, window, cx, move |_, cx| {
            let _ = this.update(cx, |_, cx| cx.emit(Left));
        });
    }

    /// The colour of a role now, whether it was chosen or derived.
    fn paint(&self, paint: Paint) -> u32 {
        let theme = ui_theme(&self.theme, self.dark);
        role(paint).map_or(0, |role| theme.scheme().get(role).to_argb() & 0xFF_FFFF)
    }

    fn line(&self, line: Line) -> Option<Tint> {
        let chat = &self.theme.chat;
        match line {
            Line::Mention => chat.mention,
            Line::Deleted => chat.deleted,
            Line::Own => chat.own_message,
        }
    }

    fn set(&mut self, target: Target, value: Option<Rgb>, cx: &mut Context<Self>) {
        let dark = self.dark;
        let tint = |former: Option<Tint>| {
            value.map(|value| {
                let former = former.unwrap_or(Tint { light: value, dark: value });
                if dark { Tint { dark: value, ..former } } else { Tint { light: value, ..former } }
            })
        };
        self.change(
            |theme| match target {
                Target::Paint(paint) => {
                    let set = if dark { &mut theme.overrides.dark } else { &mut theme.overrides.light };
                    match value {
                        Some(value) => _ = set.insert(paint, value),
                        None => _ = set.remove(&paint),
                    }
                }
                Target::Line(Line::Mention) => theme.chat.mention = tint(theme.chat.mention),
                Target::Line(Line::Deleted) => theme.chat.deleted = tint(theme.chat.deleted),
                Target::Line(Line::Own) => theme.chat.own_message = tint(theme.chat.own_message),
            },
            cx,
        );
    }

    /// Opens the picker below a row, or closes it.
    fn toggle(&mut self, target: Target, current: u32, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.as_ref().is_some_and(|(open, ..)| *open == target) {
            self.open = None;
        } else {
            let picker = cx.new(|cx| ColorPicker::new(current, Vec::new(), window, cx));
            let picked = cx.subscribe(&picker, move |this, _, picked: &ColorPicked, cx| {
                this.set(target, Some(Rgb::from_u32(picked.0)), cx);
            });
            self.open = Some((target, picker, picked));
        }
        cx.notify();
    }

    fn row(
        &self,
        target: Target,
        label: SharedString,
        shown: Option<u32>,
        chosen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = *cx.ui().metrics();
        let open = self.open.as_ref().filter(|(open, ..)| *open == target).map(|(_, picker, _)| picker.clone());
        let key = format!("{target:?}");
        let current = shown.unwrap_or(0x80_8080);
        let swatch = div()
            .flex_none()
            .size(px(26.0))
            .rounded_full()
            .border_1()
            .border_color(color(ColorRole::OUTLINE))
            .when_some(shown, |d, c| d.bg(rgb(c)));
        let warning = match target {
            Target::Paint(paint) => below(paint).and_then(|under| {
                let ratio = contrast(current, self.paint(under));
                (ratio < 4.5).then(|| t::weak(cx.lang(), format!("{ratio:.1}")))
            }),
            Target::Line(_) => None,
        };
        let reset = chosen.then(|| {
            IconBtn::new("reset", Glyph::Undo, cx.t(t::RESET)).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open = None;
                this.set(target, None, cx);
            }))
        });
        let code = shown.map(|c| format!("#{c:06X}")).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(ElementId::Name(key.into()))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap(px(m.padding * 0.75))
                    .min_h(px(m.list_row))
                    .cursor_pointer()
                    .child(swatch)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .type_scale(Type::Body)
                                    .when(chosen, |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .child(label),
                            )
                            .children(
                                warning.map(|w| {
                                    div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(w)
                                }),
                            ),
                    )
                    .children(reset)
                    .child(
                        div()
                            .flex_none()
                            .w(px(72.0))
                            .text_right()
                            .font_family(cx.ui().mono_family())
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(code),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.toggle(target, current, window, cx))),
            )
            .children(open.map(|picker| div().pb(px(m.padding)).child(picker)))
            .into_any_element()
    }

    fn exact(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let scheme = ui_theme(&self.theme, self.dark).scheme();
        let chosen = self.theme.overrides.get(self.dark).clone();
        let shown = |paint| role(paint).map(|r| scheme.get(r).to_argb() & 0xFF_FFFF);
        let mut rows: Vec<_> = PAINTS
            .iter()
            .map(|(paint, label)| {
                let label = cx.t(*label);
                self.row(Target::Paint(*paint), label, shown(*paint), chosen.contains_key(paint), cx)
            })
            .collect();
        for (line, label) in LINES {
            let tint = self.line(line).map(|t| t.get(self.dark).to_u32());
            let label = cx.t(label);
            rows.push(self.row(Target::Line(line), label, tint, tint.is_some(), cx));
        }
        let more = Paint::ALL.iter().filter(|p| !PAINTS.iter().any(|(known, _)| known == *p));
        let more: Vec<_> = more.filter(|p| self.every_role || chosen.contains_key(p)).copied().collect();
        for paint in more {
            // Their names are those of Material and of the file.
            rows.push(self.row(
                Target::Paint(paint),
                paint.name().into(),
                shown(paint),
                chosen.contains_key(&paint),
                cx,
            ));
        }
        rows
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(m.gap))
            .child(
                IconBtn::new("back", Glyph::ArrowBack, cx.t(t::CLOSE))
                    .on_click(cx.listener(|this, _, window, cx| this.leave(window, cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(200.0))
                    .child(div().type_scale(Type::Title).child(cx.t(t::EDITOR)))
                    .child(
                        div()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(cx.t(t::EDITOR_DETAIL)),
                    ),
            )
            .child(
                button("copy", cx.t(t::COPY), Emphasis::Text, cx)
                    .on_click(cx.listener(|this, _, _, cx| crate::shared::copy(this.theme.to_toml(), cx))),
            )
            .child(
                button("save", cx.t(common::SAVE), Emphasis::Filled, cx)
                    .disabled(self.mine && self.theme == self.saved)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            );
        let field = |id: &'static str, state: &Entity<InputState>, label: Text, cx: &App| {
            div().flex_1().min_w(px(180.0)).child(text_field(id, state, cx.t(label), cx))
        };
        let pair = |a: Div, b: Div| {
            div().flex().flex_wrap().py(px(m.gap)).gap(px(m.padding)).child(a).child(b).into_any_element()
        };
        let variants = VARIANTS.map(|(variant, label)| {
            let this = cx.weak_entity();
            chip(variant.name(), cx.t(label), self.theme.variant == variant, move |_, _, cx| {
                let _ = this.update(cx, |this, cx| this.change(|theme| theme.variant = variant, cx));
            })
        });
        let modes =
            [("auto", t::BOTH, Mode::Auto), ("light", t::ONLY_LIGHT, Mode::Light), ("dark", t::ONLY_DARK, Mode::Dark)];
        let this = cx.weak_entity();
        let works = segmented(
            "works",
            cx.t(t::LIGHT_DARK),
            modes.map(|(key, label, _)| (SharedString::from(key), cx.t(label))),
            self.theme.mode.name(),
            move |key, _, cx| {
                let mode = modes.iter().find(|(k, ..)| *k == key.as_ref()).map(|(.., mode)| *mode);
                if let Some(mode) = mode {
                    let _ = this.update(cx, |this, cx| this.change(|theme| theme.mode = mode, cx));
                }
            },
            cx,
        );
        let wide = |state: &Entity<SliderState>, label: Text, format: fn(f32) -> SharedString, cx: &App| {
            let value = format(state.read(cx).value().end());
            div()
                .flex()
                .items_center()
                .gap(px(m.padding))
                .child(div().w(px(240.0)).child(slider(state, cx.t(label), format)))
                .child(div().w(px(52.0)).text_right().type_scale(Type::Small).child(value))
        };
        let main = vec![
            pair(field("name", &self.name, t::NAME, cx), field("author", &self.author, t::AUTHOR, cx)),
            SettingRow::new(cx.t(t::SEED))
                .detail(cx.t(t::SEED_DETAIL))
                .below()
                .control(self.seed.clone())
                .into_any_element(),
            SettingRow::new(cx.t(t::STYLE))
                .below()
                .control(div().flex().flex_wrap().gap(px(8.0)).children(variants))
                .into_any_element(),
            SettingRow::new(cx.t(t::LIGHT_DARK)).below().control(works).into_any_element(),
            SettingRow::new(cx.t(t::CONTRAST))
                .control(wide(&self.contrast, t::CONTRAST, |v| format!("{v:+.1}").into(), cx))
                .into_any_element(),
            SettingRow::new(cx.t(t::ROUNDNESS))
                .control(wide(&self.shape, t::ROUNDNESS, |v| format!("{:.0} %", v * 100.0).into(), cx))
                .into_any_element(),
            SettingRow::new(cx.t(t::TEXT_SIZE))
                .control(wide(&self.size, t::TEXT_SIZE, |v| format!("{v:.1} px").into(), cx))
                .into_any_element(),
            pair(field("family", &self.family, t::FONT, cx), field("mono", &self.mono, t::MONO, cx)),
        ];
        let this = cx.weak_entity();
        let side = segmented(
            "side",
            cx.t(t::EXACT),
            [("light", t::LIGHT), ("dark", t::DARK)].map(|(key, label)| (SharedString::from(key), cx.t(label))),
            if self.dark { "dark" } else { "light" },
            move |key, _, cx| {
                let dark = key.as_ref() == "dark";
                let _ = this.update(cx, |this, cx| {
                    (this.dark, this.open) = (dark, None);
                    cx.notify();
                });
            },
            cx,
        );
        let mut exact =
            vec![SettingRow::new(cx.t(t::EXACT)).detail(cx.t(t::EXACT_DETAIL)).control(side).into_any_element()];
        exact.extend(self.exact(cx));
        let this = cx.weak_entity();
        exact.push(
            SettingRow::new(cx.t(t::ALL_ROLES))
                .control(switch("every-role", cx.t(t::ALL_ROLES), self.every_role, move |on, _, cx| {
                    let on = *on;
                    let _ = this.update(cx, |this, cx| {
                        this.every_role = on;
                        cx.notify();
                    });
                }))
                .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(m.padding))
            .child(bar)
            .child(setting_group(None, main, cx))
            .child(setting_group(None, exact, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{VARIANTS, contrast};
    use turbocord_theme::Variant;

    #[test]
    fn contrast_follows_the_definition() {
        assert!((contrast(0xFFFFFF, 0x000000) - 21.0).abs() < 0.01);
        assert!((contrast(0x777777, 0xFFFFFF) - 4.48).abs() < 0.01);
        assert_eq!(contrast(0x123456, 0x123456), 1.0);
    }

    #[test]
    fn every_style_has_a_name() {
        assert_eq!(VARIANTS.map(|(v, _)| v), *Variant::ALL);
    }
}
