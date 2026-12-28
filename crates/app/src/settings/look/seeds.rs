//! Which of the colours of a picture to make a theme from.

use crate::{
    i18n::{Translate, themes as t},
    overlay, themes,
};
use gpui_kit::{prelude::*, *};
use turbocord_theme::Rgb;
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button},
    overlay::{dialog, dialog_body},
};

struct Seeds(Vec<Rgb>);

/// Asks for a picture, then for one of its colours.
pub fn choose(cx: &mut App) {
    let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
    let chosen = cx.prompt_for_paths(options);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(Ok(Some(paths))) = chosen.await else { return };
        let Some(picture) = paths.into_iter().next() else { return };
        let found = themes::seeds(picture, cx).await;
        cx.update(|cx| match found.as_slice() {
            [] => overlay::toast(cx.t(t::NO_SEED), cx),
            [only] => themes::use_seed(*only, false, cx),
            _ => crate::shared::with_window(cx, |window, cx| {
                overlay::dialog(cx.new(|_| Seeds(found)), window, cx);
            }),
        });
    })
    .detach();
}

impl Render for Seeds {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let swatches = self.0.iter().enumerate().map(|(i, seed)| {
            let seed = *seed;
            div()
                .id(("seed", i))
                .role(Role::Button)
                .aria_label(seed.to_string())
                .tab_index(0)
                .size(px(56.0))
                .rounded_full()
                .bg(rgb(seed.to_u32()))
                .cursor_pointer()
                .hover(|s| s.shadow_lg())
                .on_click(move |_, window, cx| {
                    overlay::close(window, cx);
                    themes::use_seed(seed, false, cx);
                })
        });
        dialog("seeds", cx.t(t::PICK_SEED), |window, cx| _ = overlay::close(window, cx))
            .content(dialog_body().child(div().flex().flex_wrap().gap(px(12.0)).children(swatches)))
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
    }
}
