//! Adding an account: which server, then who. Covers the window.

#[cfg(debug_assertions)]
pub mod dev;
mod login;
mod mfa;
mod official;
pub mod qr;
mod register;
mod server;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod web;

use crate::{
    errors,
    i18n::{Text, Translate, accounts as t, common},
    shared::AppExt,
    shell::with_shell,
};
use futures::StreamExt;
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::future::Future;
use turbocord_core::{
    Core, Error, InstanceId, Location, LoginSession,
    client::{self, Endpoints, MfaMethod, auth::MfaLogin},
};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::text_field,
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Method {
    Password,
    Token,
}

/// What the warning interrupted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wanted {
    LogIn,
    Qr,
    Page,
}

enum Step {
    /// What using another client than Discord's means.
    Warning {
        endpoints: Endpoints,
        method: Method,
        wanted: Wanted,
    },
    Address,
    /// The first page, for Discord. Its QR code is beside the form.
    Login {
        endpoints: Endpoints,
        method: Method,
    },
    /// Discord's own page, where its captcha can be answered.
    Page {
        endpoints: Endpoints,
        view: AnyView,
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
    /// The login by phone, which goes on while the form is filled.
    scanning: Option<Task<()>>,
    /// How many codes expired in a row without anyone scanning them.
    expired: u8,
    error: Option<SharedString>,
    /// The request under way. Leaving the step drops it, and its answer.
    asking: Option<Task<()>>,
    /// An invitation to accept once the account is there.
    then_join: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl Accounts {
    /// On the page of Discord.
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            step: discord(),
            fields,
            qr: qr::State::default(),
            scanning: None,
            expired: 0,
            error: None,
            asking: None,
            then_join: None,
            _subscriptions: subscriptions,
        }
    }

    /// For the first start, when there is nothing to come back to.
    pub fn welcome(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut page = Self::new(window, cx);
        page.go(discord(), window, cx);
        page
    }

    /// To add another account.
    pub fn open(window: &mut Window, cx: &mut App) {
        let page = cx.new(|cx| Self::welcome(window, cx));
        with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
    }

    /// To connect to a server by its address.
    pub fn open_address(window: &mut Window, cx: &mut App) {
        let page = cx.new(|cx| {
            let mut page = Self::new(window, cx);
            page.go(Step::Address, window, cx);
            page
        });
        with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
    }

    /// To answer an invitation of a server where we have no account.
    pub fn open_with(endpoints: Endpoints, invite: String, register: bool, window: &mut Window, cx: &mut App) {
        let page = cx.new(|cx| {
            let mut page = Self::new(window, cx);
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
            let mut page = Self::new(window, cx);
            if !official {
                page.fields.login.update(cx, |f, cx| f.set_value(username, window, cx));
            }
            page.go(Step::Login { endpoints, method: Method::Password }, window, cx);
            page
        });
        with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
    }

    /// The page of a server that is not found by its address.
    #[cfg(test)]
    pub fn open_on(endpoints: Endpoints, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let page = cx.new(|cx| {
            let mut page = Self::new(window, cx);
            page.go(Step::Login { endpoints, method: Method::Password }, window, cx);
            page
        });
        let shown = page.clone();
        with_shell(window, cx, |shell, window, cx| shell.open_page(shown, window, cx));
        page
    }

    #[cfg(test)]
    pub fn fill(&self, login: &str, password: &str, window: &mut Window, cx: &mut App) {
        for (field, text) in [(&self.fields.login, login), (&self.fields.password, password)] {
            field.update(cx, |f, cx| f.set_value(text.to_owned(), window, cx));
        }
    }

    /// As if the page of Discord were open, and the user logged in there.
    #[cfg(test)]
    pub fn adopt_from_page(&mut self, token: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Login { endpoints, .. } = &self.step else { panic!("not on the page to log in") };
        let (endpoints, view) = (endpoints.clone(), cx.new(|_| gpui_kit::Empty).into());
        self.go(Step::Page { endpoints, view }, window, cx);
        self.adopt(token.to_owned(), window, cx);
    }

    #[cfg(test)]
    pub fn complaint(&self) -> Option<SharedString> {
        self.error.clone()
    }

    /// The step, whether something was asked, and the state of the login by phone.
    #[cfg(test)]
    pub fn seen(&self, cx: &App) -> (&'static str, bool, &'static str, String) {
        let step = match &self.step {
            Step::Warning { .. } => "warning",
            Step::Address => "address",
            Step::Login { .. } => "login",
            Step::Page { .. } => "page",
            Step::Register { .. } => "register",
            Step::Mfa { .. } => "mfa",
        };
        let scan = match &self.qr {
            _ if self.scanning.is_none() => "off",
            qr::State::Ended(_) => "ended",
            _ => "on",
        };
        (step, self.asking.is_some(), scan, Self::text(&self.fields.login, cx))
    }

    fn go(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.step = step;
        self.error = None;
        self.asking = None;
        self.qr = qr::State::default();
        self.scanning = None;
        self.expired = 0;
        let first = match &self.step {
            Step::Address => Some(&self.fields.address),
            Step::Login { method: Method::Password, .. } if Self::filled(&self.fields.login, cx) => {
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
        if let Step::Login { method: Method::Password, endpoints } = &self.step
            && endpoints.remote_auth.is_some()
            && Self::allowed(endpoints, cx)
        {
            let endpoints = endpoints.clone();
            self.show_qr(endpoints, window, cx);
        }
        cx.notify();
    }

    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let former = match &self.step {
            Step::Warning { endpoints, method, .. } => Step::Login { endpoints: endpoints.clone(), method: *method },
            Step::Address => discord(),
            Step::Login { endpoints, .. } if endpoints.quirks.official => return,
            Step::Login { .. } => Step::Address,
            Step::Page { endpoints, .. } => Step::Login { endpoints: endpoints.clone(), method: Method::Password },
            Step::Register { endpoints } => Step::Login { endpoints: endpoints.clone(), method: Method::Password },
            Step::Mfa { session, .. } => {
                Step::Login { endpoints: session.endpoints().clone(), method: Method::Password }
            }
        };
        self.go(former, window, cx);
    }

    /// What the Enter key does.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            return;
        }
        match &self.step {
            Step::Login { endpoints, method } if !Self::allowed(endpoints, cx) => {
                let filled = match method {
                    Method::Password => Self::filled(&self.fields.login, cx) && Self::filled(&self.fields.password, cx),
                    Method::Token => Self::filled(&self.fields.token, cx),
                };
                if filled {
                    self.warn(Wanted::LogIn, window, cx);
                }
            }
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
                    Err(e) => this.failed(&e, window, cx),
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

    /// A captcha is for the user to answer, where Discord asks for it. Any other error is shown.
    fn failed(&mut self, error: &Error, window: &mut Window, cx: &mut Context<Self>) {
        if !(matches!(error, Error::Client(client::Error::Captcha)) && self.open_page_of_discord(window, cx)) {
            self.error = Some(self.explain(error, cx));
        }
    }

    /// Returns whether there is such a page here.
    fn open_page_of_discord(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Step::Login { endpoints, .. } = &self.step else { return false };
        if !web::AVAILABLE || !endpoints.quirks.official {
            return false;
        }
        let endpoints = endpoints.clone();
        let data_dir = cx.shared().data_dir.clone();
        let Some(web::Page { view, mut events }) = web::open(&data_dir, window, cx) else { return false };
        self.go(Step::Page { endpoints, view }, window, cx);
        // Leaving the step drops this with the page.
        self.scanning = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                match event {
                    web::Event::Link(url) => {
                        cx.update(|_, cx| _ = turbocord_ui::open_link(&url, cx)).unwrap_or_default()
                    }
                    web::Event::Session(token) => {
                        let _ = this.update_in(cx, |this, window, cx| this.adopt(token, window, cx));
                        return;
                    }
                }
            }
        }));
        true
    }

    /// Goes on with the session that the page of Discord opened, and closes that page.
    fn adopt(&mut self, token: String, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Page { endpoints, .. } = &self.step else { return };
        let endpoints = endpoints.clone();
        self.step = Step::Login { endpoints: endpoints.clone(), method: Method::Password };
        self.ask(|core| async move { core.log_in(endpoints)?.token(&token).await }, window, cx, Self::finish);
    }

    /// Why logging in failed. Where a phone can do it, a CAPTCHA is no dead end.
    fn explain(&self, error: &Error, cx: &App) -> SharedString {
        match (error, &self.step) {
            (Error::Client(client::Error::Captcha), Step::Login { endpoints, .. })
                if endpoints.remote_auth.is_some() =>
            {
                cx.t(t::CAPTCHA_QR)
            }
            _ => errors::login(error, cx.lang()),
        }
    }

    // ---- Pieces shared by the steps ----

    /// Spaces count in passwords, and a field with only them is not empty.
    fn filled(field: &Entity<InputState>, cx: &App) -> bool {
        !field.read(cx).value().is_empty()
    }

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

fn discord() -> Step {
    Step::Login { endpoints: Endpoints::discord(), method: Method::Password }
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

impl Accounts {
    /// The view of the system covers whatever is drawn where it is: our bar is above it.
    fn page_of_discord(&self, view: AnyView, closes: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let back = IconBtn::new("back", Glyph::ArrowBack, cx.t(common::BACK))
            .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)));
        let close = closes.then(|| {
            IconBtn::new("close", Glyph::Close, cx.tr(turbocord_ui::Label::Close)).on_click(|_, window, cx| {
                with_shell(window, cx, |shell, window, cx| shell.close_page(window, cx));
            })
        });
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(8.0))
            .child(back)
            .child(icon(Glyph::Lock, px(18.0)))
            .child(div().flex_none().type_scale(Type::Title).child("discord.com"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(cx.t(t::PAGE_DETAIL)),
            )
            .children(close);
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(color(ColorRole::SURFACE))
            .type_scale(Type::Body)
            .child(bar)
            .child(div().flex_1().min_h_0().w_full().child(view))
    }
}

/// Width of a form, and of the code beside it.
const FORM: f32 = 400.0;
const ASIDE: f32 = 260.0;

impl Render for Accounts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_accounts = cx.core().read(|s| !s.instances.is_empty());
        let official = |endpoints: &Endpoints| endpoints.quirks.official;
        let first = matches!(&self.step, Step::Login { endpoints, .. } if official(endpoints));
        let (title, content) = match &self.step {
            Step::Warning { .. } => (cx.t(t::WARNING_TITLE), self.warning(cx).into_any_element()),
            Step::Address => (cx.t(t::ADDRESS_TITLE), self.address(cx).into_any_element()),
            Step::Login { endpoints, method } => {
                let title = if first && !has_accounts {
                    cx.t(t::WELCOME)
                } else {
                    t::log_in_to(cx.lang(), &endpoints.name).into()
                };
                (title, self.login(endpoints.quirks.official, *method, cx).into_any_element())
            }
            Step::Page { view, .. } => return self.page_of_discord(view.clone(), has_accounts, cx).into_any_element(),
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
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let detail = address.filter(|_| !first).map(|endpoints| t::hosted_at(cx.lang(), endpoints.address()).into());
        let detail = detail.or_else(|| first.then(|| cx.t(t::WELCOME_DETAIL)));
        let detail = detail.map(|text: SharedString| {
            div().w_full().truncate().when(first, |d| d.text_center()).text_color(muted).child(text)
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
        let logo = first.then(|| div().flex().justify_center().child(img(crate::assets::LOGO).size(px(64.0))));
        let form = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .w_full()
            .max_w(px(FORM))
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
            .children(detail)
            .child(content)
            .children(self.error_line());

        let scan = match &self.step {
            Step::Login { endpoints, method: Method::Password } if endpoints.remote_auth.is_some() => {
                Some(div().flex_none().w(px(ASIDE)).child(self.qr_code(Self::allowed(endpoints, cx), cx)))
            }
            _ => None,
        };
        // Both side by side, as people know it from Discord, or the code below.
        let room = window.viewport_size().width;
        let (margin, inside) = if room < px(600.0) { (12.0, 20.0) } else { (24.0, 32.0) };
        let wide = scan.is_some() && room >= px(FORM + ASIDE + 40.0 + 2.0 * (margin + inside));
        let width = if wide { FORM + 40.0 + ASIDE } else { FORM } + 2.0 * inside;
        let card = div()
            .flex()
            .items_center()
            .when(!wide, |d| d.flex_col())
            .gap(px(if wide { 40.0 } else { 28.0 }))
            .w_full()
            .max_w(px(width))
            .p(px(inside))
            .rounded(cx.ui().radius(28.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(form)
            .children(scan);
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
                    .child(div().flex().min_h_full().items_center().justify_center().p(px(margin)).child(card)),
            )
            .children(close)
            .into_any_element()
    }
}
