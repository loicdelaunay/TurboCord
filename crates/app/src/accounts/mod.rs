//! Adding an account: which server, then who. Covers the window.

#[cfg(debug_assertions)]
pub mod dev;
mod login;
mod mfa;
mod official;
pub mod qr;
mod register;
mod server;

use crate::{
    errors,
    i18n::{Text, Translate, accounts as t, common},
    shared::AppExt,
    shell::with_shell,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::future::Future;
use turbocord_core::{
    Core, InstanceId, Location, LoginSession,
    client::{Endpoints, MfaMethod, auth::MfaLogin},
};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::text_field,
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Method {
    Password,
    Qr,
    Token,
}

enum Step {
    /// Official Discord, or another server.
    Choose,
    /// What using another client than Discord's means.
    Warning,
    Address,
    Login {
        endpoints: Endpoints,
        method: Method,
    },
    Register {
        endpoints: Endpoints,
    },
    Mfa {
        session: LoginSession,
        pending: MfaLogin,
        method: Option<MfaMethod>,
        sent_to: Option<String>,
    },
}

struct Fields {
    address: Entity<InputState>,
    login: Entity<InputState>,
    password: Entity<InputState>,
    token: Entity<InputState>,
    invite: Entity<InputState>,
    code: Entity<InputState>,
}

pub struct Accounts {
    step: Step,
    fields: Fields,
    qr: qr::State,
    error: Option<SharedString>,
    /// The request under way. Leaving the step drops it, and its answer.
    asking: Option<Task<()>>,
    /// An invitation to accept once the account is there.
    then_join: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl Accounts {
    fn new(step: Step, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Their labels say what they are; only the address needs an example.
        let field = |hint: Option<Text>, secret: bool, window: &mut Window, cx: &mut Context<Self>| {
            let hint = hint.map(|h| cx.t(h)).unwrap_or_default();
            cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(secret))
        };
        let fields = Fields {
            address: field(Some(t::ADDRESS_HINT), false, window, cx),
            login: field(None, false, window, cx),
            password: field(None, true, window, cx),
            token: field(None, true, window, cx),
            invite: field(None, false, window, cx),
            code: field(None, false, window, cx),
        };
        let all = [&fields.address, &fields.login, &fields.password, &fields.token, &fields.invite, &fields.code];
        let subscriptions = all.map(|f| {
            cx.subscribe_in(f, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            })
        });
        let subscriptions = subscriptions.into();
        Self {
            step,
            fields,
            qr: qr::State::default(),
            error: None,
            asking: None,
            then_join: None,
            _subscriptions: subscriptions,
        }
    }

    /// For the first start, when there is nothing to come back to.
    pub fn welcome(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(Step::Choose, window, cx)
    }

    /// To add another account.
    pub fn open(window: &mut Window, cx: &mut App) {
        let page = cx.new(|cx| Self::new(Step::Choose, window, cx));
        with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
    }

    /// To connect to a server by its address.
    pub fn open_address(window: &mut Window, cx: &mut App) {
        let page = cx.new(|cx| {
            let mut page = Self::new(Step::Choose, window, cx);
            page.go(Step::Address, window, cx);
            page
        });
        with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
    }

    /// To answer an invitation of a server where we have no account.
    pub fn open_with(endpoints: Endpoints, invite: String, register: bool, window: &mut Window, cx: &mut App) {
        let page = cx.new(|cx| {
            let mut page = Self::new(Step::Choose, window, cx);
            page.fields.address.update(cx, |f, cx| f.set_value(endpoints.address(), window, cx));
            page.fields.invite.update(cx, |f, cx| f.set_value(invite.clone(), window, cx));
            page.then_join = Some(invite);
            let step = if register {
                Step::Register { endpoints }
            } else {
                Step::Login { endpoints, method: Method::Password }
            };
            page.go(step, window, cx);
            page
        });
        with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
    }

    /// To log in again to an account that was logged out.
    pub fn open_again(instance: InstanceId, window: &mut Window, cx: &mut App) {
        let known =
            cx.core().read(|s| s.instance(instance).map(|i| (i.config.endpoints.clone(), i.config.username.clone())));
        let Some((endpoints, username)) = known else { return };
        let page = cx.new(|cx| {
            // Discord wants an address or a number, which is not kept.
            let official = endpoints.quirks.official;
            let mut page = Self::new(Step::Choose, window, cx);
            if !official {
                page.fields.login.update(cx, |f, cx| f.set_value(username, window, cx));
            }
            page.go(Step::Login { endpoints, method: Method::Password }, window, cx);
            page
        });
        with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
    }

    fn go(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.step = step;
        self.error = None;
        self.asking = None;
        self.qr = qr::State::default();
        let filled = |f: &Entity<InputState>, cx: &App| !f.read(cx).value().is_empty();
        let first = match &self.step {
            Step::Address => Some(&self.fields.address),
            Step::Login { method: Method::Password, .. } if filled(&self.fields.login, cx) => {
                Some(&self.fields.password)
            }
            Step::Login { method: Method::Password, .. } | Step::Register { .. } => Some(&self.fields.login),
            Step::Login { method: Method::Token, .. } => Some(&self.fields.token),
            Step::Mfa { .. } => Some(&self.fields.code),
            _ => None,
        };
        if let Some(first) = first.cloned() {
            // The field has to be drawn before it can have the keyboard.
            window.defer(cx, move |window, cx| first.update(cx, |f, cx| f.focus(window, cx)));
        }
        if let Step::Login { method: Method::Qr, endpoints } = &self.step {
            let endpoints = endpoints.clone();
            self.show_qr(endpoints, window, cx);
        }
        cx.notify();
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let former = match &self.step {
            Step::Choose => return,
            Step::Warning | Step::Address => Step::Choose,
            Step::Login { endpoints, .. } if endpoints.quirks.official => Step::Choose,
            Step::Login { .. } => Step::Address,
            Step::Register { endpoints } => Step::Login { endpoints: endpoints.clone(), method: Method::Password },
            Step::Mfa { session, .. } => {
                Step::Login { endpoints: session.endpoints().clone(), method: Method::Password }
            }
        };
        self.go(former, window, cx);
    }

    /// What the Enter key does.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            return;
        }
        match &self.step {
            Step::Address => self.find(window, cx),
            Step::Login { method: Method::Password, .. } => self.log_in(window, cx),
            Step::Login { method: Method::Token, .. } => self.use_token(window, cx),
            Step::Register { .. } => self.register(window, cx),
            Step::Mfa { .. } => self.verify(window, cx),
            _ => {}
        }
    }

    /// Asks a server, then `done` with its answer. An error is shown.
    fn ask<T: 'static, F>(
        &mut self,
        work: impl FnOnce(Core) -> F,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) where
        F: Future<Output = turbocord_core::Result<T>> + 'static,
    {
        self.error = None;
        let work = work(cx.core().clone());
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = None;
                match answer {
                    Ok(value) => done(this, value, window, cx),
                    Err(e) => this.error = Some(errors::login(&e, cx.lang())),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The account is there: on to it.
    fn finish(&mut self, instance: InstanceId, window: &mut Window, cx: &mut Context<Self>) {
        for field in [&self.fields.password, &self.fields.token, &self.fields.code] {
            field.update(cx, |f, cx| f.set_value("", window, cx));
        }
        let invite = self.then_join.take();
        // The invitation that opened an account may have served its only time.
        let registered = matches!(self.step, Step::Register { .. });
        window.defer(cx, move |window, cx| {
            with_shell(window, cx, |shell, window, cx| shell.close_page(window, cx));
            if let Some(code) = invite {
                return answer_invite(instance, code, !registered, cx);
            }
            // Without a place on that server yet, the private conversations are a start.
            let first = cx.core().read(|s| s.instances.len() == 1 && s.instance(instance).is_some());
            if first {
                cx.core().go(Location::Friends);
            }
        });
    }

    // ---- Pieces shared by the steps ----

    fn text(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().trim().to_owned()
    }

    fn input(&self, id: &'static str, field: &Entity<InputState>, label: Text, cx: &App) -> AnyElement {
        let label = cx.t(label);
        text_field(id, field, label, cx).error(self.error.is_some()).into_any_element()
    }

    fn error_line(&self) -> Option<Div> {
        self.error.clone().map(|e| {
            div()
                .flex()
                .gap(px(8.0))
                .w_full()
                .text_color(color(ColorRole::ERROR))
                .child(icon(Glyph::Error, px(18.0)))
                .child(div().flex_1().min_w_0().child(e))
        })
    }
}

/// Goes to what an invitation opens. Creating the account may have used it up,
/// having joined the guild already.
fn answer_invite(instance: InstanceId, code: String, complains: bool, cx: &mut App) {
    let core = cx.core().clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let joined = match core.accept_invite(instance, code).await {
            Ok(invite) => invite.guild.map(|g| g.id),
            Err(e) => {
                if complains {
                    cx.update(|cx| crate::overlay::toast(errors::describe(&e, cx.lang()), cx));
                }
                None
            }
        };
        for _ in 0..30 {
            if core.read(|s| s.instance(instance).is_some_and(|i| i.ready)) {
                break;
            }
            crate::shared::sleep(&core, std::time::Duration::from_millis(100)).await;
        }
        let guild = joined.or_else(|| core.read(|s| s.instance(instance)?.guilds.keys().next().copied()));
        match guild {
            Some(guild) => crate::dialogs::join::arrive(&core, turbocord_core::Key::new(instance, guild)).await,
            None => core.go(Location::Friends),
        }
    })
    .detach();
}

/// A large button with an icon, a title and a sentence.
fn card(id: &'static str, glyph: Glyph, title: SharedString, detail: SharedString, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(title.clone())
        .tab_index(0)
        .flex()
        .items_center()
        .w_full()
        .gap(px(16.0))
        .p(px(16.0))
        .rounded(cx.ui().radius(16.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
        .cursor_pointer()
        .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.12)))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(44.0))
                .rounded(cx.ui().radius(14.0))
                .bg(color(ColorRole::PRIMARY_CONTAINER))
                .text_color(color(ColorRole::ON_PRIMARY_CONTAINER))
                .child(icon(glyph, px(24.0))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().type_scale(Type::Title).child(title))
                .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(detail)),
        )
        .child(icon(Glyph::ChevronRight, px(20.0)))
}

impl Render for Accounts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_accounts = cx.core().read(|s| !s.instances.is_empty());
        let first = matches!(self.step, Step::Choose);
        let (title, content) = match &self.step {
            Step::Choose => {
                let title = if has_accounts { t::ADD } else { t::WELCOME };
                (cx.t(title), self.choose(cx).into_any_element())
            }
            Step::Warning => (cx.t(t::WARNING_TITLE), self.warning(cx).into_any_element()),
            Step::Address => (cx.t(t::ADDRESS_TITLE), self.address(cx).into_any_element()),
            Step::Login { endpoints, method } => {
                let title = t::log_in_to(cx.lang(), &endpoints.name).into();
                (title, self.login(endpoints.quirks.official, *method, cx).into_any_element())
            }
            Step::Register { endpoints } => {
                (t::register_on(cx.lang(), &endpoints.name).into(), self.registration(cx).into_any_element())
            }
            Step::Mfa { pending, method, sent_to, .. } => (
                cx.t(t::MFA_TITLE),
                self.second_factor(&pending.methods, *method, sent_to.as_deref(), cx).into_any_element(),
            ),
        };
        // Its name is whatever the server says: this is who receives what is typed.
        let address = match &self.step {
            Step::Login { endpoints, .. } | Step::Register { endpoints } => Some(endpoints),
            Step::Mfa { session, .. } => Some(session.endpoints()),
            _ => None,
        };
        let address = address.map(|endpoints| {
            div()
                .w_full()
                .truncate()
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(t::hosted_at(cx.lang(), &endpoints.address()))
        });
        let back = (!first).then(|| {
            IconBtn::new("back", Glyph::ArrowBack, cx.t(common::BACK))
                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
        });
        let close = has_accounts.then(|| {
            div().absolute().top(px(16.0)).right(px(16.0)).child(
                IconBtn::new("close", Glyph::Close, cx.tr(turbocord_ui::Label::Close)).on_click(|_, window, cx| {
                    with_shell(window, cx, |shell, window, cx| shell.close_page(window, cx));
                }),
            )
        });
        let logo =
            first.then(|| div().flex().justify_center().pb(px(4.0)).child(img(crate::assets::LOGO).size(px(88.0))));
        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(480.0))
            .gap(px(16.0))
            .children(logo)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(first, |d| d.justify_center())
                    .children(back)
                    .child(div().min_w_0().type_scale(Type::Headline).child(title)),
            )
            .children(address)
            .child(content)
            .children(self.error_line());
        div()
            .relative()
            .size_full()
            .bg(color(ColorRole::SURFACE))
            .type_scale(Type::Body)
            .child(
                div()
                    .id("accounts")
                    .size_full()
                    .overflow_y_scroll()
                    // Grows with its content and stays centred when there is room.
                    .child(div().flex().min_h_full().items_center().justify_center().p(px(24.0)).child(column)),
            )
            .children(close)
    }
}
