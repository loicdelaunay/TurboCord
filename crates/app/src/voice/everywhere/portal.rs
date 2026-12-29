//! Wayland lets no program ask about keys. The desktop does it for us: its own window asks which
//! key to use, and it only tells when that one is pressed and let go (GlobalShortcuts portal:
//! KDE Plasma, GNOME since 48, Hyprland).

use super::{super::talk::TalkKey, Tell, Told, Trouble};
use futures::{StreamExt, select};
use std::collections::HashMap;
use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant, proxy};

/// What we call our only shortcut.
const TALK: &str = "talk";
const APP: &str = crate::shell::window::APP_ID;

type Options<'a> = HashMap<&'a str, Variant<'a>>;
type Results = HashMap<String, OwnedVariant>;

#[proxy(
    interface = "org.freedesktop.portal.GlobalShortcuts",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait Shortcuts {
    fn create_session(&self, options: Options<'_>) -> zbus::Result<OwnedObjectPath>;

    fn bind_shortcuts(
        &self,
        session: &ObjectPath<'_>,
        shortcuts: &[(&str, Options<'_>)],
        parent: &str,
        options: Options<'_>,
    ) -> zbus::Result<OwnedObjectPath>;

    #[zbus(signal)]
    fn activated(&self, session: ObjectPath<'_>, id: &str, time: u64, options: Results) -> zbus::Result<()>;

    #[zbus(signal)]
    fn deactivated(&self, session: ObjectPath<'_>, id: &str, time: u64, options: Results) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.portal.Request", default_service = "org.freedesktop.portal.Desktop")]
trait Request {
    #[zbus(signal)]
    fn response(&self, code: u32, results: Results) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.portal.Session", default_service = "org.freedesktop.portal.Desktop")]
trait Session {
    #[zbus(signal)]
    fn closed(&self) -> zbus::Result<()>;
}

/// Tells the portal who we are, for the desktop to remember our key. Older ones guess it.
#[proxy(
    interface = "org.freedesktop.host.portal.Registry",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait Registry {
    fn register(&self, app: &str, options: Options<'_>) -> zbus::Result<()>;
}

/// Goes on until the task is stopped: the session ends with the connection to the bus.
pub async fn follow(key: TalkKey, about: String, tell: Tell) {
    let served = async { serve(&Connection::session().await?, &key, &about, &tell).await };
    if let Err(error) = served.await {
        tracing::info!("the desktop does not follow the key to talk: {error}");
    }
    let _ = tell.unbounded_send(Told::Held(false));
    let _ = tell.unbounded_send(Told::Failed(Trouble::Desktop));
}

async fn serve(bus: &Connection, key: &TalkKey, about: &str, tell: &Tell) -> zbus::Result<()> {
    if let Ok(registry) = RegistryProxy::new(bus).await {
        let _ = registry.register(APP, HashMap::new()).await;
    }
    let portal = ShortcutsProxy::new(bus).await?;
    let results = answered(bus, "turbocord_session", async |token| {
        let options =
            HashMap::from([("handle_token", token.into()), ("session_handle_token", "turbocord_talk".into())]);
        portal.create_session(options).await
    })
    .await?;
    let session = results.get("session_handle").and_then(text).ok_or(zbus::Error::InvalidReply)?;
    let session = ObjectPath::try_from(session)?;
    let ends = SessionProxy::builder(bus).path(session.clone()).build().await?;
    // Before anything can be pressed.
    let mut pressed = portal.receive_activated().await?.fuse();
    let mut released = portal.receive_deactivated().await?.fuse();
    let mut closed = ends.receive_closed().await?.fuse();
    let results = answered(bus, "turbocord_bind", async |token| {
        let mut talk = HashMap::from([("description", about.into())]);
        if let Some(trigger) = trigger(key) {
            talk.insert("preferred_trigger", trigger.into());
        }
        portal.bind_shortcuts(&session, &[(TALK, talk)], "", HashMap::from([("handle_token", token.into())])).await
    })
    .await?;
    let _ = tell.unbounded_send(Told::Following(chosen(&results)));
    // Other sessions of ours cannot exist, but the signals name theirs.
    loop {
        select! {
            signal = pressed.next() => match signal.as_ref().map(|s| s.args()) {
                Some(Ok(args)) if args.session == session && args.id == TALK => {
                    let _ = tell.unbounded_send(Told::Held(true));
                }
                Some(_) => {}
                None => return Ok(()),
            },
            signal = released.next() => match signal.as_ref().map(|s| s.args()) {
                Some(Ok(args)) if args.session == session && args.id == TALK => {
                    let _ = tell.unbounded_send(Told::Held(false));
                }
                Some(_) => {}
                None => return Ok(()),
            },
            _ = closed.next() => return Ok(()),
        }
    }
}

/// Asks something of the portal, and waits for the user to answer.
async fn answered(
    bus: &Connection,
    token: &str,
    ask: impl AsyncFnOnce(&str) -> zbus::Result<OwnedObjectPath>,
) -> zbus::Result<Results> {
    // The answer can come before the call returns: its place is known beforehand.
    let me = bus.unique_name().map(|name| name.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
    let place = format!("/org/freedesktop/portal/desktop/request/{me}/{token}");
    let request = RequestProxy::builder(bus).path(place).build().await?;
    let mut responses = request.receive_response().await?;
    ask(token).await?;
    let response = responses.next().await.ok_or(zbus::Error::InvalidReply)?;
    let args = response.args()?;
    if args.code == 0 { Ok(args.results) } else { Err(zbus::Error::Failure("the user or the desktop refused".into())) }
}

fn text(value: &OwnedVariant) -> Option<String> {
    <&str>::try_from(value).ok().map(str::to_owned)
}

/// What the desktop calls the key it listens to.
fn chosen(results: &Results) -> Option<String> {
    let bound = results.get("shortcuts")?.try_clone().ok()?;
    let bound = Vec::<(String, Results)>::try_from(bound).ok()?;
    let (_, talk) = bound.into_iter().find(|(id, _)| id == TALK)?;
    talk.get("trigger_description").and_then(text).filter(|name| !name.trim().is_empty())
}

/// As the "shortcuts" specification of freedesktop.org writes keys. Only a proposal: the user
/// decides. A modifier alone, or a button of the mouse, cannot be proposed.
fn trigger(key: &TalkKey) -> Option<String> {
    let TalkKey::Key(name) = key else { return None };
    let named = match name.as_str() {
        "enter" => "Return",
        "backspace" => "BackSpace",
        "tab" => "Tab",
        "escape" => "Escape",
        "insert" => "Insert",
        "delete" => "Delete",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "pause" => "Pause",
        "scroll_lock" => "Scroll_Lock",
        "space" => "space",
        name if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() => name,
        name if name.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok()) => return Some(name.to_uppercase()),
        _ => return None,
    };
    Some(named.to_owned())
}

#[cfg(test)]
#[path = "portal_tests.rs"]
mod tests;
