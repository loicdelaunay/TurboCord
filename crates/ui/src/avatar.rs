use crate::base::tip;
use crate::flair::Decoration;
use crate::media::{Picture, Source};
use crate::strings::Label;
use crate::theme::{ColorRole, UiExt, color};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::Tint;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Presence {
    Online,
    Idle,
    DoNotDisturb,
    #[default]
    Offline,
}

impl Presence {
    pub fn label(self) -> Label {
        match self {
            Self::Online => Label::Online,
            Self::Idle => Label::Idle,
            Self::DoNotDisturb => Label::DoNotDisturb,
            Self::Offline => Label::Offline,
        }
    }

    fn role(self) -> ColorRole {
        match self {
            Self::Online => ColorRole::SUCCESS,
            Self::Idle => ColorRole::WARNING,
            Self::DoNotDisturb => crate::theme::danger().0,
            Self::Offline => ColorRole::OUTLINE,
        }
    }
}

/// The dot telling whether someone is there. Shapes differ as well as colours.
pub fn presence_dot(presence: Presence, size: f32, surface: ColorRole) -> Div {
    let dot = div().relative().flex_none().size(px(size)).rounded_full().overflow_hidden();
    let hole = |w: f32, h: f32| div().absolute().w(px(size * w)).h(px(size * h)).rounded_full().bg(color(surface));
    let dot = dot.bg(color(presence.role()));
    match presence {
        Presence::Online => dot,
        Presence::Idle => dot.child(hole(0.7, 0.7).top(px(-size * 0.1)).left(px(-size * 0.1))),
        Presence::DoNotDisturb => dot.child(hole(0.7, 0.26).top(px(size * 0.37)).left(px(size * 0.15))),
        Presence::Offline => dot.child(hole(0.5, 0.5).top(px(size * 0.25)).left(px(size * 0.25))),
    }
}

/// Up to `max` first letters of the words of a name.
pub fn initials(name: &str, max: usize) -> SharedString {
    let letters: String = name
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.' | '/'))
        .filter_map(|word| word.graphemes(true).find(|g| g.chars().any(char::is_alphanumeric)))
        .take(max)
        .collect();
    if letters.is_empty() {
        name.graphemes(true).next().unwrap_or("?").to_owned().into()
    } else {
        letters.to_uppercase().into()
    }
}

/// The same name always gets the same of Material's tints.
fn tint_of(name: &str) -> Tint {
    let hash = name.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
    // The last one is that of errors: nobody is one.
    let tints = &Tint::ALL[..Tint::ALL.len() - 1];
    tints[hash as usize % tints.len()]
}

/// Someone's picture, or their initials, with an optional presence dot.
#[derive(IntoElement)]
pub struct Avatar {
    id: ElementId,
    name: SharedString,
    image: Option<Source>,
    size: f32,
    radius: Option<Pixels>,
    letters: usize,
    presence: Option<Presence>,
    speaking: bool,
    decoration: Option<Decoration>,
    surface: ColorRole,
}

impl Avatar {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, size: f32) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            image: None,
            size,
            radius: None,
            letters: 2,
            presence: None,
            speaking: false,
            decoration: None,
            surface: ColorRole::SURFACE,
        }
    }

    pub fn image(mut self, image: Option<impl Into<Source>>) -> Self {
        self.image = image.map(Into::into);
        self
    }

    /// Round by default.
    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    pub fn letters(mut self, max: usize) -> Self {
        self.letters = max;
        self
    }

    pub fn presence(mut self, presence: impl Into<Option<Presence>>) -> Self {
        self.presence = presence.into();
        self
    }

    /// Someone heard now: a ring around their picture. It takes no room.
    pub fn speaking(mut self, speaking: bool) -> Self {
        self.speaking = speaking;
        self
    }

    /// The picture they put around it. It takes no room either.
    pub fn decoration(mut self, decoration: Option<Decoration>) -> Self {
        self.decoration = decoration;
        self
    }

    /// What is behind, seen around the presence dot.
    pub fn on(mut self, surface: ColorRole) -> Self {
        self.surface = surface;
        self
    }
}

impl RenderOnce for Avatar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size;
        let radius = self.radius.unwrap_or_else(|| cx.ui().round(size));
        let letters = |max| {
            let tint = tint_of(&self.name);
            let text = initials(&self.name, max);
            // Three letters must fit where two do.
            let scale = if text.len() > 2 { 0.32 } else { 0.4 };
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(size))
                .rounded(radius)
                .bg(tint.container())
                .text_color(tint.content())
                .text_size(px((size * scale).max(8.0)))
                .line_height(px(size))
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        let max = if size < 24.0 { 1 } else { self.letters };
        let face = match self.image {
            Some(source) => Picture::square(self.id, source, size)
                .radius(radius)
                .placeholder(letters(max))
                .failed(letters(max))
                .into_any_element(),
            None => letters(max).into_any_element(),
        };
        let dot = self.presence.map(|presence| {
            let (dot, ring) = ((size * 0.28).clamp(7.0, 14.0), (size * 0.07).clamp(1.5, 3.0));
            div()
                .absolute()
                .right(px(-ring))
                .bottom(px(-ring))
                .p(px(ring))
                .rounded_full()
                .bg(color(self.surface))
                .child(presence_dot(presence, dot, self.surface))
        });
        let ring = self.speaking.then(|| {
            let width = (size * 0.07).clamp(1.5, 4.0);
            let ring = div().absolute().inset(px(-width)).border(px(width)).border_color(color(ColorRole::SUCCESS));
            ring.rounded(radius + px(width))
        });
        let around = self.decoration.map(|decoration| decoration.around(size));
        div().relative().flex_none().size(px(size)).child(face).children(around).children(ring).children(dot)
    }
}

/// The icon of a role, small, next to the names of its members.
#[derive(IntoElement, Clone)]
pub struct RoleBadge {
    pub icon: Source,
    /// Of the role, as a tooltip.
    pub name: SharedString,
}

impl RenderOnce for RoleBadge {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let side = cx.ui().metrics().icon_small - 2.0;
        div().id("role").flex_none().tooltip(tip(self.name.clone())).child(Picture::square("icon", self.icon, side))
    }
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn initials_of_all_sorts_of_names() {
        for (name, expected) in [
            ("Zoé Lambert", "ZL"),
            ("rust", "R"),
            ("été-indien_2024", "ÉI"),
            ("🎮 Gaming club", "GC"),
            ("🎮", "🎮"),
            ("", "?"),
            ("日本 語", "日語"),
        ] {
            assert_eq!(initials(name, 2), expected, "{name}");
        }
        assert_eq!(initials("The Rust Community", 3), "TRC");
    }
}
