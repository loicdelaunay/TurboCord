//! With a portal of our own, on a bus of our own.

use super::*;
use crate::voice::bus_tests::Bus;
use futures::channel::mpsc;
use std::time::Duration;
use tokio::time::timeout;
use zbus::{fdo, message::Header, object_server::SignalEmitter};

const DESKTOP: &str = "/org/freedesktop/portal/desktop";
const SESSION: &str = "/org/freedesktop/portal/desktop/session/1_1/turbocord_talk";

/// Stands for the desktop.
struct Portal {
    /// What the user answers to its window.
    accepts: bool,
    asked: mpsc::UnboundedSender<String>,
}

impl Portal {
    /// Answers at once, before the call itself returns.
    async fn answer(
        header: &Header<'_>,
        bus: &Connection,
        token: &str,
        code: u32,
        results: Options<'_>,
    ) -> OwnedObjectPath {
        let sender = header.sender().unwrap().trim_start_matches(':').replace('.', "_");
        let place = format!("{DESKTOP}/request/{sender}/{token}");
        let to = header.sender().cloned();
        bus.emit_signal(to, place.as_str(), "org.freedesktop.portal.Request", "Response", &(code, results))
            .await
            .unwrap();
        OwnedObjectPath::try_from(place).unwrap()
    }
}

#[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts")]
impl Portal {
    async fn create_session(
        &self,
        options: Results,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        let token = text(&options["handle_token"]).unwrap();
        Ok(Self::answer(&header, bus, &token, 0, HashMap::from([("session_handle", SESSION.into())])).await)
    }

    async fn bind_shortcuts(
        &self,
        session: OwnedObjectPath,
        shortcuts: Vec<(String, Results)>,
        _parent: String,
        options: Results,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        assert_eq!(session.as_str(), SESSION);
        let [(id, about)] = shortcuts.as_slice() else { panic!("one shortcut, and no other") };
        let said = |name: &str| about.get(name).and_then(text).unwrap_or_default();
        self.asked.unbounded_send(format!("{id}: {} [{}]", said("description"), said("preferred_trigger"))).unwrap();
        let talk: Options<'_> = HashMap::from([("trigger_description", "Ctrl+F9".into())]);
        let results = HashMap::from([("shortcuts", vec![(TALK, talk)].into())]);
        let token = text(&options["handle_token"]).unwrap();
        Ok(Self::answer(&header, bus, &token, u32::from(!self.accepts), results).await)
    }

    #[zbus(signal)]
    async fn activated(
        emitter: &SignalEmitter<'_>,
        session: ObjectPath<'_>,
        id: &str,
        time: u64,
        options: Options<'_>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn deactivated(
        emitter: &SignalEmitter<'_>,
        session: ObjectPath<'_>,
        id: &str,
        time: u64,
        options: Options<'_>,
    ) -> zbus::Result<()>;
}

async fn desktop(bus: &Bus, accepts: bool) -> (Connection, mpsc::UnboundedReceiver<String>) {
    let (asked, questions) = mpsc::unbounded();
    let desktop = bus.connect().serve_at(DESKTOP, Portal { accepts, asked });
    let desktop = desktop.name("org.freedesktop.portal.Desktop").build().await.unwrap();
    (desktop, questions)
}

async fn next<T>(from: &mut mpsc::UnboundedReceiver<T>) -> T {
    timeout(Duration::from_secs(10), from.next()).await.expect("nothing came").expect("still there")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desktop_tells_when_the_key_is_held() {
    let Some(bus) = Bus::start() else { return };
    let (desktop, mut questions) = desktop(&bus, true).await;
    let (tell, mut told) = mpsc::unbounded();
    let ours = bus.connect().build().await.unwrap();
    let key = TalkKey::parse("v").unwrap();
    let serving = tokio::spawn(async move { serve(&ours, &key, "Hold to talk", &tell).await });
    assert_eq!(next(&mut questions).await, "talk: Hold to talk [v]");
    assert_eq!(next(&mut told).await, Told::Following(Some("Ctrl+F9".into())));

    let emitter = SignalEmitter::new(&desktop, DESKTOP).unwrap();
    let ours = ObjectPath::try_from(SESSION).unwrap();
    let other = ObjectPath::try_from("/org/freedesktop/portal/desktop/session/1_9/other").unwrap();
    // Those of other programs and other shortcuts are nothing to us.
    Portal::activated(&emitter, other, TALK, 1, HashMap::new()).await.unwrap();
    Portal::activated(&emitter, ours.clone(), "other", 2, HashMap::new()).await.unwrap();
    Portal::activated(&emitter, ours.clone(), TALK, 3, HashMap::new()).await.unwrap();
    assert_eq!(next(&mut told).await, Told::Held(true));
    Portal::deactivated(&emitter, ours, TALK, 4, HashMap::new()).await.unwrap();
    assert_eq!(next(&mut told).await, Told::Held(false));
    // The desktop ends the session.
    let closed = desktop.emit_signal(None::<&str>, SESSION, "org.freedesktop.portal.Session", "Closed", &()).await;
    closed.unwrap();
    timeout(Duration::from_secs(10), serving).await.expect("it ends").unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_said() {
    let Some(bus) = Bus::start() else { return };
    let key = TalkKey::parse("mouse-back").unwrap();
    let (tell, _told) = mpsc::unbounded();
    let ours = bus.connect().build().await.unwrap();
    // No portal at all.
    assert!(serve(&ours, &key, "Talk", &tell).await.is_err());
    let (_desktop, mut questions) = desktop(&bus, false).await;
    assert!(serve(&ours, &key, "Talk", &tell).await.is_err());
    assert_eq!(next(&mut questions).await, "talk: Talk []");
}

#[test]
fn keys_are_proposed_as_the_specification_writes_them() {
    let of = |name: &str| trigger(&TalkKey::parse(name).unwrap());
    assert_eq!(of("v").as_deref(), Some("v"));
    assert_eq!(of("f13").as_deref(), Some("F13"));
    assert_eq!(of("pageup").as_deref(), Some("Page_Up"));
    for name in ["shift", "mouse-back", "é", "foo"] {
        assert_eq!(of(name), None);
    }
}
