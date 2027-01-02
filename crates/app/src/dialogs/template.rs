//! A new guild from the link of a template: what it holds is shown before.

use super::invitation::{self, Place};
use crate::{
    errors,
    i18n::{Translate, admin as t, common, invites as it, manage as mt},
    manage::{
        picks::problem,
        pictures::{self, Picture},
        widgets::{Loaded, PictureField, field_gap, role_chip},
    },
    overlay,
    shared::AppExt,
    shell::channel_icon,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{InstanceId, Key, Snowflake};
use turbocord_model::{ChannelKind, GuildTemplate, TemplateChannel};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, text_field},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

/// The address to give to people.
pub fn link(instance: InstanceId, code: &str, cx: &App) -> String {
    cx.core().read(|s| {
        let Some(endpoints) = s.instance(instance).map(|i| &i.config.endpoints) else { return code.to_owned() };
        if endpoints.quirks.official {
            return format!("https://discord.new/{code}");
        }
        format!("{}/template/{code}", endpoints.api.origin().ascii_serialization())
    })
}

/// Reads `https://discord.new/code`, `https://discord.com/template/code`, the address of another
/// server, or a code.
pub fn parse(text: &str) -> Option<(String, Place)> {
    let text = text.trim();
    let bare = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
    let bare = bare.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    let is_code = |c: &str| (2..=64).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let Some((host, path)) = bare.split_once('/') else {
        return is_code(bare).then(|| (bare.to_owned(), Place::Unsaid));
    };
    let host = host.to_ascii_lowercase();
    let code = path.strip_prefix("template/");
    let (code, place) = match host.strip_prefix("www.").unwrap_or(&host) {
        "discord.new" => (code.unwrap_or(path), Place::Discord),
        "discord.com" | "discordapp.com" | "ptb.discord.com" | "canary.discord.com" => (code?, Place::Discord),
        host if !host.is_empty() => (code?, Place::Host(host.to_owned())),
        _ => return None,
    };
    is_code(code).then(|| (code.to_owned(), place))
}

/// The channels as the sidebar will show them: those without a category first.
fn tree(channels: &[TemplateChannel]) -> Vec<(bool, &TemplateChannel)> {
    let is_category = |c: &&TemplateChannel| c.kind == ChannelKind::Category;
    let of = |parent: Option<Snowflake>| {
        let mut own: Vec<_> = channels.iter().filter(|c| !is_category(c) && c.parent_id == parent).collect();
        own.sort_by_key(|c| (c.kind.is_voice(), c.position, c.id));
        own
    };
    let mut categories: Vec<_> = channels.iter().filter(is_category).collect();
    categories.sort_by_key(|c| (c.position, c.id));
    let mut all: Vec<_> = of(None).into_iter().map(|c| (false, c)).collect();
    for category in categories {
        all.push((false, category));
        all.extend(of(Some(category.id)).into_iter().map(|c| (true, c)));
    }
    all
}

enum Step {
    Ask,
    Show(InstanceId, String, Loaded<Box<GuildTemplate>>),
}

struct FromTemplate {
    /// Where a code without an address comes from.
    instance: InstanceId,
    link: Entity<InputState>,
    name: Entity<InputState>,
    icon: Option<Picture>,
    step: Step,
    error: Option<SharedString>,
    busy: bool,
    asking: Option<Task<()>>,
    _typed: [Subscription; 2],
}

pub fn open(instance: InstanceId, window: &mut Window, cx: &mut App) {
    let me = cx.core().read(|s| s.instance(instance).map(|i| i.me.display_name().to_owned())).unwrap_or_default();
    let usual = it::server_of(cx.lang(), me);
    let view = cx.new(|cx| {
        let link = cx.new(|cx| InputState::new(window, cx).placeholder(cx.t(t::TEMPLATE_HINT)));
        let name = cx.new(|cx| InputState::new(window, cx).default_value(usual));
        let typed = [
            cx.subscribe(&link, |this: &mut FromTemplate, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.look(cx),
                _ => {
                    this.error = None;
                    cx.notify();
                }
            }),
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.create(window, cx),
                _ => cx.notify(),
            }),
        ];
        FromTemplate {
            instance,
            link,
            name,
            icon: None,
            step: Step::Ask,
            error: None,
            busy: false,
            asking: None,
            _typed: typed,
        }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).link, window);
}

impl FromTemplate {
    /// Asks the server of the link what the template holds.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some((code, place)) = parse(&self.link.read(cx).value()) else {
            self.error = Some(cx.t(t::WRONG_TEMPLATE));
            return cx.notify();
        };
        let accounts = cx.core().read(|s| invitation::accounts(s, &place, Some(self.instance)));
        let Some(instance) = accounts.first().copied() else {
            self.error = Some(cx.t(t::TEMPLATE_ELSEWHERE));
            return cx.notify();
        };
        self.error = None;
        self.step = Step::Show(instance, code.clone(), Loaded::Waiting);
        let core = cx.core().clone();
        self.asking = Some(cx.spawn(async move |this, cx| {
            let result = core.template(instance, code).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                if let Step::Show(_, _, found) = &mut this.step {
                    *found = Loaded::from(result.map(Box::new), cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let Step::Show(instance, code, Loaded::Ready(_)) = &self.step else { return };
        if self.busy || name.is_empty() {
            return;
        }
        let (core, instance, code) = (cx.core().clone(), *instance, code.clone());
        let icon = self.icon.as_ref().and_then(Picture::data);
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = core.use_template(instance, code, name, icon).await;
            if let Ok(guild) = &result {
                super::join::arrive(&core, Key::new(instance, guild.id)).await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    // The dialog below is the one to create a guild: both are over.
                    Ok(_) => window.defer(cx, |window, cx| while overlay::close(window, cx) {}),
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

    fn content(template: &GuildTemplate, cx: &App) -> Div {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let source = &template.serialized_source_guild;
        let channels: Vec<_> = tree(&source.channels)
            .into_iter()
            .map(|(inside, channel)| {
                let glyph = match channel.kind {
                    ChannelKind::Category => Glyph::ChevronDown,
                    kind => channel_icon(kind).glyph(),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .pl(px(if inside { 16.0 } else { 0.0 }))
                    .text_color(muted)
                    .child(icon(glyph, px(16.0)))
                    .child(div().min_w_0().truncate().child(channel.name.clone()))
            })
            .collect();
        let roles: Vec<_> =
            source.roles.iter().filter(|r| r.id.0 != 0).map(|r| role_chip(r.name.clone(), r.color, cx)).collect();
        let list = div()
            .id("channels")
            .flex()
            .flex_col()
            .gap(px(4.0))
            .max_h(px(190.0))
            .overflow_y_scroll()
            .p(px(m.padding * 0.75))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .children(channels);
        let maker = template.creator.as_ref().map(|u| t::made_by(cx.lang(), u.display_name()));
        div()
            .flex()
            .flex_col()
            .gap(px(m.gap))
            .child(div().type_scale(Type::Title).child(t::template_of(cx.lang(), &template.name)))
            .children(template.description.clone().filter(|d| !d.is_empty()).map(|d| div().text_color(muted).child(d)))
            .children(maker.map(|m| div().type_scale(Type::Small).text_color(muted).child(m)))
            .child(list)
            .when(!roles.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.0)).children(roles)))
    }
}

impl Render for FromTemplate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self.error.clone().map(problem);
        let back = |this: &mut Self, cx: &mut Context<Self>| {
            (this.step, this.error, this.asking) = (Step::Ask, None, None);
            cx.notify();
        };
        let asks = matches!(self.step, Step::Ask);
        let title = if asks { t::USE_TEMPLATE } else { it::CREATE_TITLE };
        let view = dialog("template", cx.t(title), |window, cx| _ = overlay::close(window, cx));
        let Step::Show(_, _, found) = &self.step else {
            let typed = !self.link.read(cx).value().trim().is_empty();
            return view
                .content(
                    dialog_body()
                        .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::USE_TEMPLATE_TEXT)))
                        .child(text_field("link", &self.link, cx.t(t::TEMPLATE_LINK), cx).error(self.error.is_some()))
                        .children(error),
                )
                .action(
                    button("back", cx.t(common::BACK), Emphasis::Text, cx)
                        .on_click(|_, window, cx| _ = overlay::close(window, cx)),
                )
                .action(
                    button("look", cx.t(it::LOOK), Emphasis::Filled, cx)
                        .disabled(!typed)
                        .on_click(cx.listener(|this, _, _, cx| this.look(cx))),
                );
        };
        let waiting = found.placeholder(cx.listener(|this, _, _, cx| this.look(cx)), cx);
        let content = found.ready().map(|template| {
            const SIDE: f32 = 64.0;
            let name: SharedString = self.name.read(cx).value().to_string().into();
            let source = self.icon.as_ref().map(|p| p.preview.clone());
            let (this, dropped) = (cx.weak_entity(), cx.weak_entity());
            let field = PictureField { source, letters: name, width: SIDE, height: SIDE, radius: cx.ui().round(SIDE) };
            let icon = field.render(
                "icon",
                cx.t(it::UPLOAD),
                cx,
                move |_, window, cx| _ = this.update(cx, |this, cx| this.pick(None, window, cx)),
                move |files, window, cx| _ = dropped.update(cx, |this, cx| this.pick(Some(files), window, cx)),
                None,
            );
            let name = text_field("name", &self.name, cx.t(mt::NAME), cx).max_length(100);
            div().flex().flex_col().gap(field_gap(cx)).child(Self::content(template, cx)).child(
                div().flex().items_center().gap(field_gap(cx)).child(icon).child(div().flex_1().min_w_0().child(name)),
            )
        });
        let ready = content.is_some() && !self.busy && !self.name.read(cx).value().trim().is_empty();
        view.width(520.0)
            .content(dialog_body().children(waiting).children(content).children(error))
            .action(
                button("back", cx.t(common::BACK), Emphasis::Text, cx)
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| back(this, cx))),
            )
            .action(
                button("create", cx.t(mt::CREATE), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn links_of_templates() {
        for (text, place) in [
            ("https://discord.new/hgM48av5Q69A", Place::Discord),
            (" discord.new/hgM48av5Q69A/ ", Place::Discord),
            ("https://discord.com/template/hgM48av5Q69A?x=1", Place::Discord),
            ("http://127.0.0.1:3230/template/hgM48av5Q69A", Place::Host("127.0.0.1:3230".into())),
            ("hgM48av5Q69A", Place::Unsaid),
        ] {
            assert_eq!(parse(text), Some(("hgM48av5Q69A".into(), place)), "{text}");
        }
        for text in ["", "https://discord.new/", "https://discord.com/invite/abc", "https://example.org/abc", "é"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn channels_are_under_their_category() {
        let channel = |id, kind, parent: u64, position| TemplateChannel {
            id: Snowflake(id),
            kind,
            parent_id: Some(Snowflake(parent)).filter(|p| p.0 != 0),
            position,
            name: id.to_string(),
        };
        let all = [
            channel(4, ChannelKind::Voice, 3, 0),
            channel(5, ChannelKind::Text, 3, 1),
            channel(3, ChannelKind::Category, 0, 1),
            channel(1, ChannelKind::Category, 0, 0),
            channel(6, ChannelKind::Text, 0, 9),
            channel(2, ChannelKind::Text, 1, 0),
        ];
        let order: Vec<_> = tree(&all).into_iter().map(|(inside, c)| (c.id.0, inside)).collect();
        assert_eq!(order, [(6, false), (1, false), (2, true), (3, false), (5, true), (4, true)]);
    }
}
