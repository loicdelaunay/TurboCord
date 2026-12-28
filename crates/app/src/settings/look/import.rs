//! Adding a theme from a file, a link or a text someone sent.

use crate::{
    files,
    i18n::{Translate, themes as t},
    overlay,
    themes::{UNNAMED, address, download, import},
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, text_area, text_field},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

struct Import {
    link: Entity<InputState>,
    text: Entity<TextareaState>,
    problems: Vec<SharedString>,
    busy: bool,
    _entered: Subscription,
}

pub fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx: &mut Context<Import>| {
        let link = cx.new(|cx| InputState::new(window, cx));
        let entered = cx.subscribe_in(&link, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && !this.busy {
                this.run(window, cx);
            }
        });
        let text = cx.new(|cx| TextareaState::new(window, cx).rows(6));
        Import { link, text, problems: Vec::new(), busy: false, _entered: entered }
    });
    overlay::focus_field(&view.read(cx).link.clone(), window);
    overlay::dialog(view, window, cx);
}

impl Import {
    /// Closes first: a question may follow.
    fn add(&mut self, text: String, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        match import(text, name, cx) {
            Ok(()) => window.defer(cx, |window, cx| _ = overlay::close(window, cx)),
            Err(problems) => self.problems = problems,
        }
        cx.notify();
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problems.clear();
        let typed = self.link.read(cx).value().trim().to_owned();
        let pasted = self.text.read(cx).value().to_string();
        if typed.is_empty() {
            if !pasted.trim().is_empty() {
                self.add(pasted, UNNAMED, window, cx);
            }
            return;
        }
        let Some(url) = address(&typed) else {
            self.problems = vec![cx.t(t::NOT_A_LINK)];
            return cx.notify();
        };
        let name = url.rsplit('/').next().and_then(|f| f.strip_suffix(".toml")).unwrap_or(UNNAMED).to_owned();
        self.busy = true;
        let work = download(url, cx);
        cx.spawn_in(window, async move |this, cx| {
            let text = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match text {
                    Ok(text) => this.add(text, &name, window, cx),
                    Err(e) => {
                        tracing::info!("no theme there: {e:#}");
                        this.problems = vec![cx.t(t::NOT_DOWNLOADED)];
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = files::choose(false, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = chosen.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                match std::fs::read_to_string(&path) {
                    _ if size > 64 << 10 => this.problems = vec![cx.t(t::TOO_BIG)],
                    Ok(text) => return this.add(text, &name, window, cx),
                    Err(e) => this.problems = vec![e.to_string().into()],
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Import {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problems = self
            .problems
            .iter()
            .map(|p| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(p.clone()));
        let file = button("file", cx.t(t::IMPORT_FILE), Emphasis::Tonal, cx)
            .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx)));
        dialog("import", cx.t(t::IMPORT_TITLE), |window, cx| _ = overlay::close(window, cx))
            .width(520.0)
            .content(
                dialog_body()
                    .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::IMPORT_TEXT)))
                    .child(div().flex().child(file))
                    .child(text_field("link", &self.link, cx.t(t::IMPORT_LINK), cx))
                    .child(text_area("text", &self.text, cx.t(t::IMPORT_PASTE), cx))
                    .child(div().flex().flex_col().gap(px(4.0)).children(problems)),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("import", cx.t(t::IMPORT_ACTION), Emphasis::Filled, cx)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            )
    }
}
