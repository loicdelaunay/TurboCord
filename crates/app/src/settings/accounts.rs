use crate::{
    accounts as login,
    bridge::follow,
    dialogs::form::Form,
    i18n::{Lang, Translate, common, settings as t},
    images,
    overlay::{self, Confirm},
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{InstanceId, state::Connection};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::IconBtn,
    controls::{Emphasis, button},
    icons::Glyph,
    media::Source,
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Accounts {
    _follow: Subscription,
}

struct Known {
    id: InstanceId,
    name: SharedString,
    person: SharedString,
    avatar: Option<Source>,
    address: String,
    connection: Connection,
}

fn state(connection: Connection, lang: Lang) -> (&'static str, ColorRole) {
    let (text, ink) = match connection {
        Connection::Online => (t::CONNECTED, ColorRole::SUCCESS),
        Connection::Connecting | Connection::Waiting { .. } => (t::CONNECTING, ColorRole::ON_SURFACE_VARIANT),
        Connection::LoggedOut => (t::LOGGED_OUT, ColorRole::ERROR),
        Connection::Off | Connection::Refused(_) => (t::OFFLINE, ColorRole::ON_SURFACE_VARIANT),
    };
    (text.get(lang), ink)
}

impl Accounts {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.instances() {
                cx.notify();
            }
        });
        Self { _follow: follow }
    }
}

fn menu(id: InstanceId, name: SharedString, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| {
        let connection = cx.core().read(|s| s.instance(id).map(|i| i.connection));
        let (rename, out, gone) = (name.clone(), name.clone(), name.clone());
        let mut entries = vec![
            MenuEntry::new(cx.t(t::RENAME), move |window, cx| ask_name(id, &rename, window, cx)).icon(Glyph::Edit),
        ];
        match connection {
            Some(Connection::LoggedOut) | None => {}
            Some(Connection::Off | Connection::Refused(_)) => entries.push(
                MenuEntry::new(cx.t(t::CONNECT), move |_, cx| {
                    act(cx, |core| async move { core.reconnect(id).await });
                })
                .icon(Glyph::Refresh),
            ),
            Some(_) => {
                entries.push(
                    MenuEntry::new(cx.t(t::DISCONNECT), move |_, cx| cx.core().disconnect(id)).icon(Glyph::CloudOff),
                );
                entries.push(
                    MenuEntry::new(cx.t(t::LOG_OUT), move |window, cx| {
                        let question = Confirm {
                            title: t::log_out_title(cx.lang(), &out).into(),
                            text: cx.t(t::LOG_OUT_TEXT),
                            action: cx.t(t::LOG_OUT),
                            danger: true,
                        };
                        overlay::confirm(question, window, cx, move |_, cx| {
                            act(cx, |core| async move { core.log_out(id).await });
                        });
                    })
                    .icon(Glyph::Logout)
                    .separated(),
                );
            }
        }
        entries.push(
            MenuEntry::new(cx.t(t::REMOVE), move |window, cx| {
                let question = Confirm {
                    title: t::remove_title(cx.lang(), &gone).into(),
                    text: cx.t(t::REMOVE_TEXT),
                    action: cx.t(t::REMOVE),
                    danger: true,
                };
                overlay::confirm(question, window, cx, move |_, cx| {
                    act(cx, |core| async move { core.remove_instance(id).await });
                });
            })
            .icon(Glyph::Delete)
            .danger(),
        );
        entries
    });
}

fn ask_name(id: InstanceId, name: &str, window: &mut Window, cx: &mut App) {
    Form::new(cx.t(t::RENAME), cx.t(common::SAVE)).field(cx.t(t::INSTANCE_NAME), name).open(
        window,
        cx,
        move |values, core| async move {
            core.rename_instance(id, values.first().map(String::as_str).unwrap_or_default());
            Ok(())
        },
    );
}

impl Render for Accounts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let side = m.avatar_list * 1.25;
        let known: Vec<_> = cx.core().read(|s| {
            let one = |i: &turbocord_core::state::Instance| Known {
                id: i.id(),
                name: i.config.name.clone().into(),
                person: i.me.display_name().to_owned().into(),
                avatar: images::avatar(i, &i.me, side),
                address: {
                    let api = &i.config.endpoints.api;
                    let port = api.port().map(|p| format!(":{p}")).unwrap_or_default();
                    format!("{}{port}", api.host_str().unwrap_or_default())
                },
                connection: i.connection,
            };
            s.instances.iter().map(one).collect()
        });
        let cards = known.into_iter().map(|k| {
            let (text, ink) = state(k.connection, lang);
            let id = k.id;
            let name = k.name.clone();
            let again = (k.connection == Connection::LoggedOut).then(|| {
                button(("log-in", id.0 as usize), cx.t(t::LOG_IN), Emphasis::Filled, cx)
                    .on_click(move |_, window, cx| login::Accounts::open_again(id, window, cx))
            });
            div()
                .flex()
                .items_center()
                .w_full()
                .gap(px(m.padding))
                .p(px(m.padding))
                .rounded(cx.ui().radius(16.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .child(Avatar::new(("avatar", id.0 as usize), k.person.clone(), side).image(k.avatar))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().type_scale(Type::Label).child(format!("{} · {}", k.person, k.name)))
                        .child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .type_scale(Type::Small)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(div().text_color(color(ink)).child(text))
                                .child(div().min_w_0().truncate().child(format!("· {}", k.address))),
                        ),
                )
                .children(again)
                .child(
                    IconBtn::new(("more", id.0 as usize), Glyph::MoreVert, cx.t(crate::i18n::menus::MORE))
                        .on_click(move |e, window, cx| menu(id, name.clone(), e.position(), window, cx)),
                )
        });
        let cards: Vec<_> = cards.collect();
        div().flex().flex_col().gap(px(m.gap)).children(cards).child(
            div().flex().pt(px(m.gap)).child(
                button("add", cx.t(t::ADD_ACCOUNT), Emphasis::Tonal, cx)
                    .on_click(|_, window, cx| login::Accounts::open(window, cx)),
            ),
        )
    }
}
