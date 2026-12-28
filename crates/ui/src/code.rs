//! A block of code, highlighted, selectable, with a copy button.

use crate::base::IconBtn;
use crate::highlight::{Token, highlight};
use crate::icons::Glyph;
use crate::strings::Label;
use crate::theme::{ColorRole, UiExt, color, text_px, tint};
use gpui_kit::base::SelectableText;
use gpui_kit::{prelude::*, *};

fn token_style(token: Token) -> HighlightStyle {
    let ink = |role| Some(color(role).into());
    let ink = match token {
        Token::Comment => Some(tint(ColorRole::ON_SURFACE_VARIANT, 0.75)),
        Token::String | Token::Added => ink(ColorRole::SUCCESS),
        Token::Number | Token::Type => ink(ColorRole::WARNING),
        Token::Keyword => ink(ColorRole::PRIMARY),
        Token::Call => ink(ColorRole::TERTIARY),
        Token::Meta => ink(ColorRole::SECONDARY),
        Token::Removed => ink(ColorRole::ERROR),
    };
    HighlightStyle { color: ink, ..Default::default() }
}

#[derive(IntoElement)]
pub struct CodeBlock {
    id: ElementId,
    lang: Option<SharedString>,
    code: SharedString,
}

impl CodeBlock {
    pub fn new(id: impl Into<ElementId>, lang: Option<SharedString>, code: impl Into<SharedString>) -> Self {
        Self { id: id.into(), lang, code: code.into() }
    }
}

impl RenderOnce for CodeBlock {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colours = self.lang.as_deref().map(|lang| highlight(lang, &self.code)).unwrap_or_default();
        let group = SharedString::from("code");
        let copied = self.code.clone();
        let copy = div().absolute().top(px(4.0)).right(px(4.0)).invisible().group_hover(group.clone(), |s| s.visible());
        div()
            .id(self.id)
            .group(group)
            .relative()
            .w_full()
            .min_w_0()
            .px(px(10.0))
            .py(px(8.0))
            .rounded(cx.ui().radius(8.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .font_family(cx.ui().mono_family())
            .text_size(text_px(13.0))
            .line_height(text_px(18.0))
            .text_color(color(ColorRole::ON_SURFACE))
            .child(
                SelectableText::new("text", self.code)
                    .in_paint_order()
                    .highlights(colours.into_iter().map(|(range, token)| (range, token_style(token)))),
            )
            .child(
                copy.child(
                    IconBtn::new("copy", Glyph::Copy, cx.tr(Label::Copy))
                        .size(26.0)
                        .icon_size(16.0)
                        .tone(crate::base::Tone::Tonal)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
                        }),
                ),
            )
    }
}
