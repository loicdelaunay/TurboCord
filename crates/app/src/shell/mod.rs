//! The window: rail, sidebar, tabs, header, content, members. Each part is a
//! view of its own, drawn again only when something it shows has changed.

mod banners;
mod channel_order;
mod header;
mod members;
pub mod navigate;
mod rail;
mod rail_order;
mod rows;
mod sidebar;
mod tabs;
mod title;
mod user_panel;
pub mod window;

pub use navigate::{go, jump, open_in_new_tab};
pub use rows::Rows;
pub use sidebar::channel_icon;
pub use user_panel::account;

use crate::{
    accounts::Accounts,
    bridge::follow,
    chat::{Composer, Messages},
    dev, dialogs, keys, look,
    overlay::{self, Overlays},
    pages::{Forum, Friends},
    plugins, popups, settings,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Appearance, Change, Key, Location};
use turbocord_plugin_host::Target;
use turbocord_theme::{Panels, Placement};
use turbocord_ui::{
    Metrics, UiExt,
    overlay::OverlayPanel,
    theme::{ColorRole, color, tint},
};

/// What fills the middle of the window, by kind of place.
enum Center {
    Friends(Entity<Friends>),
    /// The list of messages and the message field.
    Chat,
    Forum(Entity<Forum>),
    Voice(Key),
    /// A guild without channels, or a place that is gone.
    Nothing,
    /// For an instant, before a page that needs the window.
    Opening,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Drawer {
    Channels,
    Members,
}

pub struct Shell {
    rail: Entity<rail::Rail>,
    sidebar: Entity<sidebar::Sidebar>,
    user: Entity<user_panel::UserPanel>,
    tabs: Entity<tabs::TabBar>,
    header: Entity<header::Header>,
    banners: Entity<banners::Banners>,
    members: Entity<members::Members>,
    messages: Entity<Messages>,
    composer: Entity<Composer>,
    overlays: Entity<Overlays>,
    downloads: Entity<crate::files::Transfers>,
    tools: Entity<dev::Tools>,
    center: Center,
    location: Location,
    panels: Option<Panels>,
    drawer: Option<Drawer>,
    /// In place of the members, about a guild or a conversation: the search.
    aside: Option<(Key, AnyView)>,
    /// Covers everything: settings, accounts.
    page: Option<AnyView>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    fn new(overlays: Entity<Overlays>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            follow(cx, |this, batch, cx| {
                if batch.has(Change::Settings) {
                    crate::shared::with_window(cx, look::apply);
                    cx.notify();
                }
                if batch.has(Change::Tabs) || batch.any(|c| matches!(c, Change::Channels(_) | Change::PrivateChannels))
                {
                    this.relocate(cx);
                }
                if batch.has(Change::Instances) {
                    this.welcome(cx);
                }
                title::refresh(cx);
            }),
            plugins::shown::follow(
                cx,
                |this, t| matches!(t, Target::Composer(c) if this.location.channel() == Some(*c)),
            ),
            cx.observe_window_bounds(window, |this, window, cx| {
                look::apply(window, cx);
                window::remember(window, cx);
                this.fit(window, cx);
                cx.notify();
            }),
            cx.observe_window_activation(window, |_, window, cx| {
                let focused = window.is_window_active();
                cx.core().view(|v| v.focused = focused);
            }),
            cx.observe_window_visibility(window, |_, visibility, _, cx| {
                cx.core().view(|v| v.visible = visibility.is_visible());
            }),
            // What had the focus is gone, such as the row of a removed account:
            // without this the shortcuts would stop working.
            // Also in a dialog, whose next step may lack the button just pressed:
            // Escape must still reach us.
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
            cx.observe_window_appearance(window, |_, window, cx| {
                if cx.core().read(|s| s.settings.appearance == Appearance::System) {
                    look::apply(window, cx);
                }
            }),
        ];
        let focused = window.is_window_active();
        // The former window may have been closed on a page.
        cx.core().view(|v| (v.visible, v.focused, v.covered) = (true, focused, false));
        let messages = cx.new(|cx| Messages::new(window, cx));
        let composer = cx.new(|cx| Composer::new(messages.clone(), window, cx));
        let mut this = Self {
            rail: cx.new(rail::Rail::new),
            sidebar: cx.new(|cx| sidebar::Sidebar::new(window, cx)),
            user: cx.new(user_panel::UserPanel::new),
            tabs: cx.new(tabs::TabBar::new),
            header: cx.new(header::Header::new),
            banners: cx.new(banners::Banners::new),
            members: cx.new(members::Members::new),
            messages,
            composer,
            overlays,
            downloads: crate::files::transfers(cx),
            tools: cx.new(dev::Tools::new),
            center: Center::Nothing,
            location: Location::default(),
            panels: None,
            drawer: None,
            aside: None,
            page: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.fit(window, cx);
        this.relocate(cx);
        this.welcome(cx);
        this
    }

    pub fn messages(&self) -> &Entity<Messages> {
        &self.messages
    }

    pub fn composer(&self) -> &Entity<Composer> {
        &self.composer
    }

    /// Without any account there is nothing else to show.
    fn welcome(&mut self, cx: &mut Context<Self>) {
        if self.page.is_none() && cx.core().read(|s| s.instances.is_empty()) {
            let this = cx.weak_entity();
            crate::shared::with_window(cx, move |window, cx| {
                let page = cx.new(|cx| Accounts::welcome(window, cx));
                let _ = this.update(cx, |this, cx| this.open_page(page, window, cx));
            });
        }
    }

    /// Covers the window with a page, until [`Self::close_page`].
    pub fn open_page(&mut self, page: impl Into<AnyView>, window: &mut Window, cx: &mut Context<Self>) {
        overlay::hide_tooltip(window);
        self.page = Some(page.into());
        // What arrives behind it is not read.
        cx.core().view(|v| v.covered = true);
        self.drawer = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn close_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = None;
        cx.core().view(|v| v.covered = false);
        self.focus_content(window, cx);
        cx.notify();
        // Still no account: back to the welcome page.
        self.welcome(cx);
    }

    /// Shows what is behind the page that covers the window, if any. Returns whether
    /// it does: unsaved changes keep the page.
    pub fn uncover(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.page.is_some() {
            if crate::manage::draft::keeps(window, cx) {
                return false;
            }
            self.close_page(window, cx);
        }
        true
    }

    /// Shows something on the right of the messages, about `place`.
    pub fn open_aside(&mut self, place: Key, view: impl Into<AnyView>, cx: &mut Context<Self>) {
        self.aside = Some((place, view.into()));
        self.drawer = None;
        cx.notify();
    }

    pub fn close_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.aside.take().is_some() {
            self.focus_content(window, cx);
            cx.notify();
        }
    }

    /// After an overlay: back to writing, or to where a page was.
    pub fn regain_focus(&self, former: Option<FocusHandle>, window: &mut Window, cx: &mut Context<Self>) {
        match former {
            _ if overlay::is_open(cx) => {}
            Some(former) if self.page.is_some() => window.focus(&former, cx),
            _ => self.focus_content(window, cx),
        }
    }

    /// Letters typed while a button has the keyboard are the start of a message.
    fn typed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let combined = keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform;
        let letter =
            keys.key_char.as_deref().filter(|c| !combined && !c.chars().any(|c| c.is_whitespace() || c.is_control()));
        let elsewhere = window
            .context_stack()
            .iter()
            .any(|c| c.contains("Input") || c.contains(keys::MESSAGES) || c.contains(keys::COMPOSER));
        if let Some(letter) = letter
            && !elsewhere
            && self.page.is_none()
            && !overlay::is_open(cx)
            && matches!(self.center, Center::Chat)
        {
            self.composer.update(cx, |c, cx| c.insert(letter, window, cx));
        }
    }

    fn focus_content(&self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.center, Center::Chat) {
            self.composer.update(cx, |c, cx| c.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// Follows the active tab.
    fn relocate(&mut self, cx: &mut Context<Self>) {
        enum Kind {
            Friends,
            Chat,
            Forum,
            Voice,
            Nothing,
        }
        let (location, kind, key) = cx.core().read(|s| {
            let location = s.tabs().active().location.clone();
            let key = location.channel();
            let kind = match &location {
                Location::Friends => Kind::Friends,
                Location::Channel(key) => match s.channel(*key).map(|c| c.kind) {
                    Some(kind) if kind.is_forum() => Kind::Forum,
                    Some(kind) if kind.is_voice() => Kind::Voice,
                    None if s.is_gone(*key) => Kind::Nothing,
                    // Not received yet: most are text channels.
                    None => Kind::Chat,
                    Some(kind) if kind.has_messages() => Kind::Chat,
                    Some(_) => Kind::Nothing,
                },
                _ => Kind::Nothing,
            };
            (location, kind, key)
        });
        let moved = self.location != location;
        // A search is about the place where it was asked.
        self.aside.take_if(|(place, _)| {
            let here = key.is_some_and(|k| k == *place || cx.core().read(|s| s.guild_of(k)) == Some(*place));
            !here
        });
        self.location = location;
        self.center = match (kind, key) {
            (Kind::Friends, _) => match &self.center {
                Center::Friends(page) => Center::Friends(page.clone()),
                _ => {
                    let this = cx.weak_entity();
                    crate::shared::with_window(cx, move |window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if this.location == Location::Friends && matches!(this.center, Center::Opening) {
                                this.center = Center::Friends(cx.new(|cx| Friends::new(window, cx)));
                                cx.notify();
                            }
                        });
                    });
                    Center::Opening
                }
            },
            (Kind::Chat, _) => Center::Chat,
            (Kind::Forum, Some(key)) => match &self.center {
                Center::Forum(page) if page.read(cx).channel() == key => Center::Forum(page.clone()),
                _ => {
                    // Its search field needs the window, which is not at hand here.
                    let this = cx.weak_entity();
                    crate::shared::with_window(cx, move |window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if this.location.channel() == Some(key) && matches!(this.center, Center::Opening) {
                                this.center = Center::Forum(cx.new(|cx| Forum::new(key, window, cx)));
                                cx.notify();
                            }
                        });
                    });
                    Center::Opening
                }
            },
            (Kind::Voice, Some(key)) => Center::Voice(key),
            _ => Center::Nothing,
        };
        if moved {
            self.drawer = None;
            let this = cx.weak_entity();
            crate::shared::with_window(cx, move |window, cx| {
                let _ = this.update(cx, |this, cx| {
                    if this.page.is_none() && !overlay::is_open(cx) {
                        this.focus_content(window, cx);
                    }
                });
            });
        }
        cx.notify();
    }

    /// Which panels have room next to the content.
    fn fit(&mut self, window: &Window, cx: &mut Context<Self>) {
        let metrics = look::panel_metrics(cx);
        let open = cx.core().read(|s| s.settings.show_member_list);
        let width = f32::from(window.bounds().size.width);
        let panels = Panels::fit(width, &metrics, open, self.panels);
        self.panels = Some(panels);
        let docked = |place, width| if place == Placement::Docked { width } else { 0.0 };
        let left = docked(panels.rail, metrics.rail_width) + docked(panels.sidebar, metrics.sidebar_width);
        self.header.update(cx, |h, cx| {
            let narrow = panels.sidebar == Placement::Overlay;
            h.set_layout(narrow, panels.members != Placement::Overlay, width - left, cx);
        });
        if panels.sidebar == Placement::Docked && self.drawer == Some(Drawer::Channels) {
            self.drawer = None;
        }
    }

    pub fn toggle_drawer(&mut self, drawer: Drawer, cx: &mut Context<Self>) {
        self.drawer = (self.drawer != Some(drawer)).then_some(drawer);
        cx.notify();
    }

    /// The member list is docked when there is room, else it comes over the messages.
    pub fn toggle_members(&mut self, cx: &mut Context<Self>) {
        if self.panels.is_some_and(|p| p.members == Placement::Overlay) {
            self.toggle_drawer(Drawer::Members, cx);
        } else {
            cx.core().update_settings(|s| s.show_member_list = !s.show_member_list);
        }
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if overlay::close(window, cx) {
            return;
        }
        if self.page.is_some() {
            self.uncover(window, cx);
        } else if self.drawer.take().is_some() {
            cx.notify();
        } else if self.aside.is_some() {
            self.close_aside(window, cx);
        } else if let Some(channel) = self.location.channel() {
            cx.core().mark_read(channel);
            self.messages.update(cx, |m, cx| m.show_present(cx));
        }
    }

    fn side(&self, m: &Metrics, cx: &App) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(m.sidebar_width))
            .h_full()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(self.sidebar.clone().cached(StyleRefinement::default().flex_1().min_h_0().w_full()))
            .child(
                self.user.clone().cached(StyleRefinement::default().flex_none().w_full().h(px(user_panel::height(cx)))),
            )
    }

    fn content(&self, cx: &App) -> AnyElement {
        match &self.center {
            Center::Friends(page) => page.clone().cached(StyleRefinement::default().size_full()).into_any_element(),
            Center::Forum(page) => page.clone().cached(StyleRefinement::default().size_full()).into_any_element(),
            Center::Voice(channel) => crate::pages::voice(*channel, cx).into_any_element(),
            Center::Nothing => crate::pages::nothing(cx).into_any_element(),
            Center::Opening => div().into_any_element(),
            Center::Chat => {
                // Views are only cached with a known size: the field tells its own.
                let height = self.composer.read(cx).height();
                let composer = self.composer.downgrade();
                div()
                    .id("chat")
                    .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(tint(ColorRole::PRIMARY, 0.12)))
                    .on_drop(move |files: &ExternalPaths, window, cx| {
                        let _ = composer.update(cx, |c, cx| {
                            c.attach(files.paths(), cx);
                            c.focus(window, cx);
                        });
                    })
                    .flex()
                    .flex_col()
                    .size_full()
                    .child(self.messages.clone().cached(StyleRefinement::default().flex_1().min_h_0().w_full()))
                    .child(self.composer.clone().cached(StyleRefinement::default().flex_none().w_full().h(height)))
                    .children(self.location.channel().and_then(|c| plugins::shown::under_composer(c, cx)))
                    .into_any_element()
            }
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit(window, cx);
        let m = *cx.ui().metrics();
        let panels = self.panels.unwrap_or(Panels {
            rail: Placement::Docked,
            sidebar: Placement::Docked,
            members: Placement::Docked,
        });
        let rail = || self.rail.clone().cached(StyleRefinement::default().flex_none().w(px(m.rail_width)).h_full());
        let members = |cx: &App| {
            members::applies(cx).then(|| {
                self.members.clone().cached(StyleRefinement::default().flex_none().w(px(m.members_width)).h_full())
            })
        };
        let this = cx.weak_entity();
        let close_drawer = move |_: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.drawer = None;
                cx.notify();
            });
        };
        let drawer = self.drawer.and_then(|drawer| match drawer {
            Drawer::Channels => {
                let rail_width = if panels.rail == Placement::Overlay { m.rail_width } else { 0.0 };
                let panel = OverlayPanel::new("drawer", px(rail_width + m.sidebar_width), true, close_drawer);
                Some(panel.when(rail_width > 0.0, |p| p.child(rail())).child(self.side(&m, cx)))
            }
            Drawer::Members => {
                let list = members(cx)?;
                Some(OverlayPanel::new("drawer", px(m.members_width), false, close_drawer).child(list))
            }
        });
        const ASIDE: f32 = 420.0;
        let docked = |place, width| if place == Placement::Docked { width } else { 0.0 };
        let left = docked(panels.rail, m.rail_width) + docked(panels.sidebar, m.sidebar_width);
        let room = f32::from(window.bounds().size.width) - left;
        // Next to the messages when both have room, else over them.
        let beside = room >= ASIDE * 2.0;
        let mut aside = self.aside.as_ref().map(|(_, view)| view.clone());
        let aside_over = aside.take_if(|_| !beside).map(|view| {
            let this = cx.weak_entity();
            let close = move |window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| this.close_aside(window, cx));
            };
            OverlayPanel::new("aside", px(ASIDE.min(room + left - 40.0)), false, close)
                .child(div().size_full().child(view))
        });
        let window_content = match &self.page {
            Some(page) => div().size_full().child(page.clone()),
            None => {
                let docked_members =
                    (panels.members == Placement::Docked && aside.is_none()).then(|| members(cx)).flatten();
                let aside = aside.map(|view| div().flex_none().w(px(ASIDE)).h_full().child(view));
                div()
                    .flex()
                    .size_full()
                    .when(panels.rail == Placement::Docked, |d| d.child(rail()))
                    .when(panels.sidebar == Placement::Docked, |d| d.child(self.side(&m, cx)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(
                                self.tabs.clone().cached(
                                    StyleRefinement::default()
                                        .flex_none()
                                        .w_full()
                                        .h(px(turbocord_ui::tabs::tab_height(cx))),
                                ),
                            )
                            .child(self.banners.clone())
                            .child(
                                self.header
                                    .clone()
                                    .cached(StyleRefinement::default().flex_none().w_full().h(px(m.header_height))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_h_0()
                                    .child(div().flex_1().min_w_0().h_full().child(self.content(cx)))
                                    .children(docked_members)
                                    .children(aside),
                            ),
                    )
            }
        };
        let lists_members = self.page.is_none()
            && match self.drawer {
                Some(Drawer::Members) => true,
                _ => panels.members == Placement::Docked && self.aside.is_none(),
            };
        if !lists_members && cx.core().read(|s| s.view.members.is_some()) {
            // Nobody looks: the server can stop sending it.
            cx.core().view(|v| v.members = None);
        }
        let content = div()
            .key_context(keys::WINDOW)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::typed))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .child(div().relative().flex_1().min_h_0().w_full().child(window_content))
            .child(self.tools.clone())
            .children(drawer.filter(|_| self.page.is_none()))
            .children(aside_over.filter(|_| self.page.is_none()))
            .children(self.page.is_none().then(|| self.downloads.clone()))
            .child(self.overlays.clone());
        turbocord_ui::root(self.shortcuts(content, cx), cx)
    }
}

impl Shell {
    /// A shortcut about the conversation: it does nothing when a page or a dialog
    /// covers it.
    fn here<A: 'static>(
        &self,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &A, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        cx.listener(move |this, action, window, cx| {
            if this.page.is_none() && !overlay::is_open(cx) {
                f(this, action, window, cx);
            }
        })
    }

    fn shortcuts(&self, content: Div, cx: &mut Context<Self>) -> Div {
        use keys::*;
        let tabs = self.tabs_shortcuts(content, cx);
        tabs.on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(self.here(cx, |this, _: &ToggleMembers, _, cx| this.toggle_members(cx)))
            .on_action(self.here(cx, |this, _: &ScrollUp, _, cx| this.messages.update(cx, |m, cx| m.scroll(-0.9, cx))))
            .on_action(self.here(cx, |this, _: &ScrollDown, _, cx| this.messages.update(cx, |m, cx| m.scroll(0.9, cx))))
            .on_action(self.here(cx, |this, _: &AttachFiles, window, cx| {
                this.composer.update(cx, |c, cx| c.browse(window, cx));
            }))
            .on_action(self.here(cx, |this, _: &OpenEmoji, window, cx| {
                this.composer.update(cx, |c, cx| c.pick_emoji(window, cx));
            }))
            .on_action(self.here(cx, |this, _: &OpenGifs, window, cx| {
                this.composer.update(cx, |c, cx| c.express(popups::expressions::Page::Gifs, None, window, cx));
            }))
            .on_action(self.here(cx, |this, _: &OpenStickers, window, cx| {
                this.composer.update(cx, |c, cx| c.express(popups::expressions::Page::Stickers, None, window, cx));
            }))
            .on_action(self.here(cx, |_, _: &QuickSwitch, window, cx| dialogs::switcher::open(window, cx)))
            .on_action(self.here(cx, |_, _: &OpenPins, window, cx| popups::pins::open(None, window, cx)))
            .on_action(self.here(cx, |_, _: &OpenSearch, window, cx| popups::search::open(window, cx)))
            .on_action(self.here(cx, |_, _: &ToggleInbox, window, cx| popups::inbox::open(None, window, cx)))
            .on_action(|_: &ShowShortcuts, window, cx| {
                if !overlay::is_open(cx) {
                    dialogs::shortcuts::open(window, cx);
                }
            })
            .on_action(|_: &OpenSettings, window, cx| settings::open(settings::Page::default(), window, cx))
            .on_action(|_: &Quit, _, cx| cx.quit())
            .on_action(|_: &ToggleTools, _, cx| {
                if dev::is_on(cx) {
                    dev::change(cx, |open| open.panel = !open.panel);
                }
            })
            .on_action(|_: &TogglePerformance, _, cx| {
                if dev::is_on(cx) {
                    dev::change(cx, |open| open.overlay = !open.overlay);
                }
            })
    }
}

/// Runs something on the shell, from anywhere.
pub fn with_shell(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)) {
    let shell = cx.shared().window.as_ref().and_then(|w| w.shell.upgrade());
    if let Some(shell) = shell {
        shell.update(cx, |shell, cx| f(shell, window, cx));
    }
}

/// Runs something on the message field, from anywhere.
pub fn with_composer(
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut Composer, &mut Window, &mut Context<Composer>),
) {
    with_shell(window, cx, |shell, window, cx| {
        shell.composer.clone().update(cx, |composer, cx| f(composer, window, cx));
    });
}
