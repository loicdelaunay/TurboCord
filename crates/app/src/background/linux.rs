//! The desktop of Linux, over D-Bus: an icon (StatusNotifierItem) with its menu
//! (dbusmenu), and notifications with buttons, a reply where the desktop has a
//! field for it, and its own sound.

use super::{
    Command, Look, Signal, icon,
    notify::{Answer, Bubble, Kind},
};
use crate::i18n::background as t;
use futures::{StreamExt, channel::mpsc, select};
use gpui_kit::App;
use parking_lot::Mutex;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use zbus::{Connection, ObjectPath, OwnedVariant, Variant, fdo, object_server::SignalEmitter, proxy};

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/StatusNotifierItem/Menu";
const APP: &str = crate::shell::window::APP_ID;

enum Order {
    Look(Look),
    Notify(Bubble),
    Dismiss(String),
}

pub struct System {
    orders: mpsc::UnboundedSender<Order>,
}

impl System {
    pub fn new(look: Look, signals: mpsc::UnboundedSender<Signal>, cx: &App) -> Self {
        use crate::shared::AppExt;
        let (orders, received) = mpsc::unbounded();
        cx.core().runtime().spawn(watch_network(signals.clone()));
        cx.core().runtime().spawn(async move {
            if let Err(e) = serve(look, received, signals.clone()).await {
                tracing::warn!("no icon nor notifications on this desktop: {e}");
                let _ = signals.unbounded_send(Signal::Tray(false));
            }
        });
        Self { orders }
    }

    pub fn show(&self, look: Look) {
        let _ = self.orders.unbounded_send(Order::Look(look));
    }

    pub fn notify(&self, bubble: Bubble, _: &App) {
        let _ = self.orders.unbounded_send(Order::Notify(bubble));
    }
}

/// Removes a notification that was dealt with.
pub fn dismiss(tag: &str, cx: &App) {
    let orders = &cx.global::<super::Background>().system.orders;
    let _ = orders.unbounded_send(Order::Dismiss(tag.to_owned()));
}

// ---- The icon ---------------------------------------------------------------

type Pixmaps = Vec<(i32, i32, Vec<u8>)>;

struct Item {
    look: Arc<Mutex<Look>>,
    signals: mpsc::UnboundedSender<Signal>,
}

impl Item {
    fn command(&self, command: Command) {
        let _ = self.signals.unbounded_send(Signal::Command(command));
    }
}

fn pixmap(look: Look) -> Pixmaps {
    let (width, height, mut pixels) = icon::draw(look);
    // ARGB, in network order.
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.rotate_right(1));
    vec![(width as i32, height as i32, pixels)]
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    fn activate(&self, _x: i32, _y: i32) {
        self.command(Command::Open);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        self.command(Command::Open);
    }

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(property)]
    fn category(&self) -> &str {
        "Communications"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "turbocord"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "TurboCord"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Pixmaps {
        pixmap(*self.look.lock())
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        let look = *self.look.lock();
        let text = match (look.mentions, look.unread) {
            (0, false) => String::new(),
            (0, true) => t::NEW_ACTIVITY.get(look.lang).to_owned(),
            (n, _) => crate::i18n::labels::text(look.lang, turbocord_ui::Label::Mentions(n)),
        };
        (String::new(), Vec::new(), "TurboCord".into(), text)
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU)
    }

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// `com.canonical.dbusmenu`: a flat list of entries, numbered from 1.
struct Menu {
    look: Arc<Mutex<Look>>,
    signals: mpsc::UnboundedSender<Signal>,
}

type Properties = HashMap<String, OwnedVariant>;
type Layout = (i32, Properties, Vec<OwnedVariant>);

/// The line drawn above the last entries.
const SEPARATOR: i32 = 100;

fn owned<'a>(value: impl Into<Variant<'a>>) -> Option<OwnedVariant> {
    // Only fails for file descriptors, and there is none.
    value.into().try_into().ok()
}

impl Menu {
    fn ids() -> impl Iterator<Item = i32> {
        let entries = 1..=Command::ALL.len() as i32;
        let separated = |id| Self::command(id) == Some(Command::CheckUpdates);
        entries.flat_map(move |id| separated(id).then_some(SEPARATOR).into_iter().chain([id]))
    }

    fn command(id: i32) -> Option<Command> {
        Command::ALL.get(usize::try_from(id).ok()?.checked_sub(1)?).copied()
    }

    fn properties(&self, id: i32) -> Properties {
        let look = *self.look.lock();
        let mut found = Vec::new();
        if id == 0 {
            found.push(("children-display", owned("submenu")));
        } else if id == SEPARATOR {
            found.push(("type", owned("separator")));
        } else if let Some(command) = Self::command(id) {
            // An underscore announces a shortcut.
            found.push(("label", owned(command.label(look).get(look.lang).replace('_', "__"))));
            found.push(("visible", owned(command.is_possible(look))));
            if command == Command::Silence {
                found.push(("toggle-type", owned("checkmark")));
                found.push(("toggle-state", owned(i32::from(look.silent))));
            }
        }
        found.into_iter().filter_map(|(k, v)| Some((k.to_owned(), v?))).collect()
    }

    fn layout(&self, id: i32) -> Layout {
        let children = if id == 0 { Self::ids().collect() } else { Vec::new() };
        let children = children.into_iter().filter_map(|child| {
            let value: Variant<'_> = zbus::Structure::from(self.layout(child)).into();
            value.try_into().ok()
        });
        (id, self.properties(id), children.collect())
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(out_args("revision", "layout"))]
    fn get_layout(&self, parent: i32, _depth: i32, _names: Vec<String>) -> (u32, Layout) {
        (1, self.layout(parent))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        let ids = if ids.is_empty() { Self::ids().collect() } else { ids };
        ids.into_iter().map(|id| (id, self.properties(id))).collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedVariant> {
        self.properties(id).remove(name).ok_or_else(|| fdo::Error::InvalidArgs(name.to_owned()))
    }

    fn event(&self, id: i32, event: &str, _data: OwnedVariant, _time: u32) {
        if event == "clicked"
            && let Some(command) = Self::command(id)
        {
            let _ = self.signals.unbounded_send(Signal::Command(command));
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, event, data, time) in events {
            self.event(id, &event, data, time);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(signal)]
    async fn layout_updated(emitter: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn items_properties_updated(
        emitter: &SignalEmitter<'_>,
        updated: Vec<(i32, Properties)>,
        removed: Vec<(i32, Vec<String>)>,
    ) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.kde.StatusNotifierWatcher",
    default_service = "org.kde.StatusNotifierWatcher",
    default_path = "/StatusNotifierWatcher"
)]
trait Watcher {
    fn register_status_notifier_item(&self, service: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> zbus::Result<bool>;
}

/// Shows the icon. `false` when this desktop has no place for it.
async fn register(bus: &Connection) -> bool {
    let ask = async {
        let watcher = WatcherProxy::new(bus).await?;
        // The path tells which object to look at on our connection.
        watcher.register_status_notifier_item(ITEM).await?;
        // Not all of them say it; those that do not are there to show icons.
        Ok::<_, zbus::Error>(watcher.is_status_notifier_host_registered().await.unwrap_or(true))
    };
    ask.await.inspect_err(|e| tracing::debug!("no place for an icon: {e}")).unwrap_or(false)
}

// ---- Notifications ----------------------------------------------------------

#[proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    fn get_capabilities(&self) -> zbus::Result<Vec<String>>;

    #[expect(clippy::too_many_arguments, reason = "defined by the desktop")]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Variant<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    fn close_notification(&self, id: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    fn action_invoked(&self, id: u32, action: &str) -> zbus::Result<()>;

    /// KDE's, for a reply typed in the notification.
    #[zbus(signal)]
    fn notification_replied(&self, id: u32, text: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;
}

/// The desktop's numbers of our notifications. Bounded: a closed one that was
/// not announced must not stay forever.
#[derive(Default)]
struct Numbers(VecDeque<(String, u32)>);

impl Numbers {
    fn of(&self, tag: &str) -> u32 {
        self.0.iter().find(|(t, _)| t == tag).map_or(0, |(_, id)| *id)
    }

    fn tag(&self, id: u32) -> Option<String> {
        self.0.iter().find(|(_, i)| *i == id).map(|(t, _)| t.clone())
    }

    fn set(&mut self, tag: String, id: u32) {
        self.0.retain(|(t, _)| *t != tag);
        if self.0.len() == 64 {
            self.0.pop_front();
        }
        self.0.push_back((tag, id));
    }

    fn remove(&mut self, id: u32) {
        self.0.retain(|(_, i)| *i != id);
    }
}

async fn notify(
    desktop: &NotificationsProxy<'_>,
    abilities: &[String],
    numbers: &mut Numbers,
    bubble: Bubble,
) -> zbus::Result<()> {
    let can = |ability: &str| abilities.iter().any(|a| a == ability);
    let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
    hints.insert("desktop-entry", APP.into());
    let mut actions = Vec::new();
    if can("actions") {
        actions.extend(["default", t::OPEN.get(bubble.lang)]);
    }
    if bubble.kind == Kind::Call {
        hints.insert("category", "call.incoming".into());
        // Stays there until it is answered or withdrawn.
        hints.insert("urgency", 2u8.into());
    }
    if bubble.kind == Kind::Message {
        hints.insert("category", "im.received".into());
        if can("inline-reply") {
            actions.extend(["inline-reply", t::REPLY.get(bubble.lang)]);
            hints.insert("x-kde-reply-placeholder-text", t::REPLY.get(bubble.lang).into());
        }
    }
    if can("actions") {
        let buttons = bubble.kind.buttons().iter().filter(|(id, _)| *id != "reply" || !can("inline-reply"));
        actions.extend(buttons.flat_map(|(id, label)| [*id, label.get(bubble.lang)]));
    }
    if bubble.sound {
        hints.insert("sound-name", "message-new-instant".into());
    } else {
        hints.insert("suppress-sound", true.into());
    }
    // What people write must not be read as markup.
    let body = if can("body-markup") {
        bubble.body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    } else {
        bubble.body
    };
    let replaces = numbers.of(&bubble.tag);
    let id = desktop.notify("TurboCord", replaces, APP, &bubble.title, &body, &actions, hints, -1).await?;
    numbers.set(bubble.tag, id);
    Ok(())
}

// ---- Everything together ----------------------------------------------------

async fn serve(
    look: Look,
    mut orders: mpsc::UnboundedReceiver<Order>,
    signals: mpsc::UnboundedSender<Signal>,
) -> zbus::Result<()> {
    let look = Arc::new(Mutex::new(look));
    let bus = zbus::connection::Builder::session()
        .serve_at(ITEM, Item { look: look.clone(), signals: signals.clone() })
        .serve_at(MENU, Menu { look: look.clone(), signals: signals.clone() })
        .build()
        .await?;
    let item = bus.object_server().interface::<_, Item>(ITEM).await?;
    let menu = bus.object_server().interface::<_, Menu>(MENU).await?;
    let _ = signals.unbounded_send(Signal::Tray(register(&bus).await));

    // The panel can start after us, or start again.
    let owners = fdo::DBusProxy::new(&bus).await?;
    let watcher = "org.kde.StatusNotifierWatcher";
    let mut panels = owners.receive_name_owner_changed_with_args(&[(0, watcher)]).await?.fuse();

    let desktop = NotificationsProxy::new(&bus).await?;
    let mut abilities = None;
    let mut numbers = Numbers::default();
    let mut pressed = desktop.receive_action_invoked().await?.fuse();
    let mut replied = desktop.receive_notification_replied().await?.fuse();
    let mut closed = desktop.receive_notification_closed().await?.fuse();
    let answer = |numbers: &Numbers, id: u32, action: Answer| {
        // Other applications' are announced to everyone too.
        if let Some(tag) = numbers.tag(id) {
            let _ = signals.unbounded_send(Signal::Notification { tag, action });
        }
    };
    loop {
        select! {
            order = orders.next() => match order {
                None => return Ok(()),
                Some(Order::Look(new)) => {
                    let former = std::mem::replace(&mut *look.lock(), new);
                    let emitter = item.signal_emitter();
                    Item::new_icon(emitter).await?;
                    Item::new_tool_tip(emitter).await?;
                    if (former.silent, former.lang, former.calling, former.called)
                        != (new.silent, new.lang, new.calling, new.called) {
                        Menu::layout_updated(menu.signal_emitter(), 1, 0).await?;
                        let changed = {
                            let entries = menu.get().await;
                            Menu::ids().map(|id| (id, entries.properties(id))).collect()
                        };
                        Menu::items_properties_updated(menu.signal_emitter(), changed, Vec::new()).await?;
                    }
                }
                Some(Order::Notify(bubble)) => {
                    let abilities = match &mut abilities {
                        Some(known) => known,
                        // Starts the service that shows them, if there is one.
                        none => none.insert(desktop.get_capabilities().await.unwrap_or_default()),
                    };
                    if let Err(e) = notify(&desktop, abilities, &mut numbers, bubble).await {
                        tracing::warn!("the desktop did not show a notification: {e}");
                    }
                }
                Some(Order::Dismiss(tag)) => {
                    let id = numbers.of(&tag);
                    if id != 0 {
                        // Closed already by most desktops.
                        let _ = desktop.close_notification(id).await;
                    }
                }
            },
            signal = pressed.next() => if let Some(Ok(args)) = signal.as_ref().map(|s| s.args()) {
                answer(&numbers, args.id, Answer::of(Some(args.action)));
            },
            signal = replied.next() => if let Some(Ok(args)) = signal.as_ref().map(|s| s.args()) {
                answer(&numbers, args.id, Answer::Send(args.text.to_owned()));
            },
            signal = closed.next() => if let Some(Ok(args)) = signal.as_ref().map(|s| s.args()) {
                numbers.remove(args.id);
            },
            signal = panels.next() => if let Some(Ok(args)) = signal.as_ref().map(|s| s.args()) {
                let shown = args.new_owner().is_some() && register(&bus).await;
                let _ = signals.unbounded_send(Signal::Tray(shown));
            },
        }
    }
}

#[proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait Network {
    #[zbus(property)]
    fn primary_connection(&self) -> zbus::Result<zbus::OwnedObjectPath>;
}

/// Tells when the computer moves to another network: connections of the former
/// one are dead, and would only be found out at the next heartbeat.
async fn watch_network(signals: mpsc::UnboundedSender<Signal>) {
    let watch = async {
        let network = NetworkProxy::new(&Connection::system().await?).await?;
        let changes = network.receive_primary_connection_changed().await;
        let mut paths = changes.then(|change| async move { change.get().await.ok() }).boxed();
        // The first one is what it is now.
        let mut current = paths.next().await.flatten();
        while let Some(path) = paths.next().await {
            // "/" while there is none.
            if path.as_ref().is_some_and(|p| p.as_str() != "/") && path != current {
                let _ = signals.unbounded_send(Signal::NetworkChanged);
                current = path;
            }
        }
        Ok::<_, zbus::Error>(())
    };
    if let Err(e) = watch.await {
        // Not every system runs NetworkManager: the heartbeat finds out later.
        tracing::debug!("network changes are not announced: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_replaced_and_bounded() {
        let mut numbers = Numbers::default();
        numbers.set("a".into(), 4);
        numbers.set("a".into(), 5);
        assert_eq!((numbers.of("a"), numbers.tag(4), numbers.tag(5)), (5, None, Some("a".into())));
        numbers.remove(5);
        assert_eq!(numbers.of("a"), 0);
        for i in 1..200 {
            numbers.set(i.to_string(), i);
        }
        assert_eq!(numbers.0.len(), 64);
        assert_eq!(numbers.of("199"), 199);
    }

    #[test]
    fn the_menu_has_every_command() {
        let shown: Vec<_> = Menu::ids().collect();
        assert_eq!(shown, [1, 2, 3, 4, 5, 6, SEPARATOR, 7, 8]);
        assert_eq!(shown.iter().filter_map(|id| Menu::command(*id)).collect::<Vec<_>>(), Command::ALL);
        assert_eq!(Menu::command(0), None);
    }
}
