use std::collections::HashMap;
use tokio::{runtime::Handle, task::AbortHandle};
use zbus::{Connection, OwnedObjectPath, Variant, proxy};

const APP: &str = crate::shell::window::APP_ID;

/// The desktop forgets the request when our connection to the bus ends, with this task.
pub struct Awake(AbortHandle);

impl Awake {
    pub fn keep(reason: String, runtime: &Handle) -> Self {
        let task = runtime.spawn(async move {
            match ask(Connection::session().await, Connection::system().await, &reason).await {
                Some(_held) => std::future::pending().await,
                None => tracing::info!("nothing here keeps the computer awake during the call"),
            }
        });
        Self(task.abort_handle())
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// GNOME, Cinnamon, Budgie, MATE.
#[proxy(
    interface = "org.gnome.SessionManager",
    default_service = "org.gnome.SessionManager",
    default_path = "/org/gnome/SessionManager"
)]
trait Session {
    fn inhibit(&self, app: &str, window: u32, reason: &str, flags: u32) -> zbus::Result<u32>;
}

/// KDE, Xfce, LXQt.
#[proxy(
    interface = "org.freedesktop.PowerManagement.Inhibit",
    default_service = "org.freedesktop.PowerManagement",
    default_path = "/org/freedesktop/PowerManagement/Inhibit"
)]
trait Power {
    fn inhibit(&self, app: &str, reason: &str) -> zbus::Result<u32>;
}

/// The others. The answer comes later, and we do not wait for it: there is nothing left to try.
#[proxy(
    interface = "org.freedesktop.portal.Inhibit",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait Portal {
    fn inhibit(&self, window: &str, flags: u32, options: HashMap<&str, Variant<'_>>) -> zbus::Result<OwnedObjectPath>;
}

/// Without a desktop, when systemd puts the computer to sleep by itself.
#[proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<zbus::OwnedFd>;
}

/// The same number for GNOME and for the portal: only sleep, neither the screen nor logging out.
const SUSPEND: u32 = 4;

/// What must be kept.
#[expect(dead_code, reason = "dropped at the end of the call")]
enum Held {
    Session(Connection),
    Login(zbus::OwnedFd),
}

async fn ask(session: zbus::Result<Connection>, system: zbus::Result<Connection>, reason: &str) -> Option<Held> {
    if let Ok(bus) = session
        && asked_desktop(&bus, reason).await
    {
        return Some(Held::Session(bus));
    }
    let login = async { LoginProxy::new(&system?).await?.inhibit("idle", "TurboCord", reason, "block").await };
    login.await.ok().map(Held::Login)
}

/// Whether one of them agreed.
async fn asked_desktop(bus: &Connection, reason: &str) -> bool {
    let gnome = async { SessionProxy::new(bus).await?.inhibit(APP, 0, reason, SUSPEND).await };
    let power = async { PowerProxy::new(bus).await?.inhibit("TurboCord", reason).await };
    let portal = async {
        let options = HashMap::from([("reason", reason.into())]);
        PortalProxy::new(bus).await?.inhibit("", SUSPEND, options).await
    };
    gnome.await.is_ok() || power.await.is_ok() || portal.await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::bus_tests::Bus;
    use futures::StreamExt;
    use std::time::Duration;
    use tokio::time::timeout;
    use zbus::fdo;

    /// Stands for the desktop.
    struct Desktop(futures::channel::mpsc::UnboundedSender<String>);

    #[zbus::interface(name = "org.freedesktop.PowerManagement.Inhibit")]
    impl Desktop {
        fn inhibit(&self, app: &str, reason: &str, #[zbus(header)] header: zbus::message::Header<'_>) -> u32 {
            let sender = header.sender().unwrap();
            self.0.unbounded_send(format!("{app}: {reason}")).unwrap();
            self.0.unbounded_send(sender.to_string()).unwrap();
            7
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_desktop_is_asked_and_told_when_it_is_over() {
        let Some(bus) = Bus::start() else { return };
        let none = || Err(zbus::Error::InvalidReply);
        let ours = || async { Ok(bus.connect().build().await.unwrap()) };
        assert!(ask(ours().await, none(), "A call").await.is_none(), "no desktop, no systemd");

        let (tell, mut told) = futures::channel::mpsc::unbounded();
        let desktop = bus.connect().serve_at("/org/freedesktop/PowerManagement/Inhibit", Desktop(tell));
        let desktop = desktop.name("org.freedesktop.PowerManagement").build().await.unwrap();
        let held = ask(ours().await, none(), "A call").await.expect("the desktop agrees");
        assert_eq!(told.next().await.unwrap(), "TurboCord: A call");
        let us = told.next().await.unwrap();
        let names = fdo::DBusProxy::new(&desktop).await.unwrap();
        let mut left = names.receive_name_owner_changed_with_args(&[(0, us.as_str())]).await.unwrap();
        drop(held);
        // This is how the desktop knows.
        timeout(Duration::from_secs(10), left.next()).await.expect("our connection ends with the call");
    }
}
