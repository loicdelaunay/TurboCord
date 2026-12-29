use crate::i18n::{Translate, settings as t, sound};
use gpui_kit::{prelude::*, *};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    page::{SettingRow, setting_group},
    theme::{Type, TypeExt},
};

/// The same file as in the packages. Here too, since an update only replaces the program.
const NOTICES: &str = include_str!("../../../../packaging/THIRD-PARTY.txt");

#[derive(Default)]
pub struct About {
    /// The work whose licence is unfolded.
    open: Option<usize>,
}

/// The works of others, each with its text: titles are between two lines of `=`.
fn works() -> Vec<(&'static str, &'static str)> {
    let bar = "=".repeat(80);
    let mut parts = NOTICES.split(bar.as_str()).skip(1);
    std::iter::from_fn(|| Some((parts.next()?.trim(), parts.next()?.trim()))).collect()
}

impl Render for About {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let about = [
            SettingRow::new("TurboCord").detail(cx.t(t::ABOUT_TEXT)),
            SettingRow::new(t::version(cx.lang(), env!("CARGO_PKG_VERSION"))).detail(cx.t(t::LICENCE)).control(
                button("source", cx.t(t::SOURCE), Emphasis::Tonal, cx)
                    .on_click(|_, _, cx| _ = turbocord_ui::open_link(env!("CARGO_PKG_REPOSITORY"), cx)),
            ),
        ];
        let works: Vec<_> = works()
            .into_iter()
            .enumerate()
            .map(|(i, (title, text))| {
                let open = self.open == Some(i);
                let label = cx.t(if open { sound::HIDE } else { sound::SHOW });
                let show = button(("work", i), label.clone(), Emphasis::Text, cx)
                    .accessibility_label(format!("{label}: {title}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open = (!open).then_some(i);
                        cx.notify();
                    }));
                // Licences are written for terminals: their lines are kept, and folded when narrow.
                let text = open.then(|| {
                    div()
                        .w_full()
                        .pb(px(m.padding))
                        .type_scale(Type::Small)
                        .font_family(cx.ui().mono_family())
                        .children(text.lines().map(|line| {
                            let line = if line.is_empty() { " " } else { line };
                            div().w_full().child(SharedString::from(line))
                        }))
                });
                div().w_full().child(SettingRow::new(title).control(show)).children(text).into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(m.padding))
            .child(setting_group(None, about.map(IntoElement::into_any_element), cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(m.gap))
                    .child(setting_group(Some(cx.t(sound::NOTICES)), works, cx))
                    .child(div().type_scale(Type::Small).child(cx.t(sound::NOTICES_DETAIL))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{NOTICES, works};

    #[test]
    fn every_work_has_its_licence() {
        let works = works();
        assert!(works.len() >= 10, "{}", works.len());
        for (title, text) in &works {
            assert!(!title.is_empty() && !title.contains('='), "{title:?}");
            assert!(text.len() > 100, "{title} says nothing");
        }
    }

    /// The versions named are those we ship.
    #[test]
    fn the_notices_follow_the_versions() {
        let lock = include_str!("../../../../Cargo.lock");
        for name in
            ["opusic-sys", "opus", "earshot", "neteq", "sonora", "nnnoiseless", "libloading", "cpal", "hound", "davey"]
        {
            let versions: Vec<_> = lock
                .split("[[package]]")
                .filter(|package| package.contains(&format!("name = \"{name}\"\n")))
                .filter_map(|package| package.split_once("version = \"")?.1.split_once('"'))
                .map(|(version, _)| format!("{name} {version}"))
                .collect();
            assert!(versions.iter().any(|v| NOTICES.contains(v)), "{name}: {versions:?} is not in THIRD-PARTY.txt");
        }
    }
}
