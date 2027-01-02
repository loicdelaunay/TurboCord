//! Discord's own login page, inside the window: the only place where a captcha can be answered,
//! by the user. It is the browser of the system (WebView2, WebKit), which says so to Discord and
//! only runs while this page is open. Nothing of it is kept but the session.

use futures::channel::mpsc;
use gpui_kit::AnyView;
use url::Url;

/// Whether this system has a browser to lend. Linux has one on some computers only, and a
/// program that asks for it does not start on the others.
/// Tests draw windows that the system knows nothing of.
pub const AVAILABLE: bool = cfg!(all(not(test), any(windows, target_os = "macos")));

pub struct Page {
    pub view: AnyView,
    pub events: mpsc::UnboundedReceiver<Event>,
}

pub enum Event {
    /// The user is logged in: the session key of the account.
    Session(String),
    /// Its terms, its help: for the browser of the user.
    Link(String),
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn open(_: &std::path::Path, _: &mut gpui_kit::Window, _: &mut gpui_kit::App) -> Option<Page> {
    None
}

/// `None` where the browser of the system is missing, which the log explains.
#[cfg(any(windows, target_os = "macos"))]
pub fn open(data_dir: &std::path::Path, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) -> Option<Page> {
    use gpui_kit::AppContext;
    use wry::{NewWindowResponse, WebContext, WebViewBuilder};

    let (sender, events) = mpsc::unbounded();
    let links = sender.clone();
    // WebView2 writes there even in private, by default beside our program. What a former page
    // left goes first: its browser may still have held it when it closed.
    let dir = data_dir.join("login-page");
    let _ = std::fs::remove_dir_all(&dir);
    let mut context = WebContext::new(Some(dir));
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_incognito(true)
        .with_url("https://discord.com/login")
        .with_initialization_script_for_main_only(include_str!("web.js"), true)
        .with_ipc_handler(move |message| {
            if is_discord(&message.uri().to_string()) {
                let _ = sender.unbounded_send(Event::Session(message.into_body()));
            }
        })
        .with_navigation_handler(|url| belongs(&url))
        .with_new_window_req_handler(move |url, _| {
            let _ = links.unbounded_send(Event::Link(url));
            NewWindowResponse::Deny
        })
        .with_download_started_handler(|_, _| false)
        .with_devtools(false);
    match gpui_webview::WebView::build(builder, window, cx) {
        Ok(view) => Some(Page { view: cx.new(|_| view).into(), events }),
        Err(e) => {
            tracing::warn!("cannot show the page of Discord: {e}");
            None
        }
    }
}

fn is_discord(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| url.scheme() == "https" && url.host_str() == Some("discord.com"))
}

/// Where the page may go: Discord, and who checks for it that someone is there. Frames are
/// asked about as well on macOS.
fn belongs(url: &str) -> bool {
    if matches!(url, "about:blank" | "about:srcdoc") {
        return true;
    }
    let Ok(url) = Url::parse(url) else { return false };
    let Some(host) = url.host_str() else { return false };
    let under = |domain: &str| host == domain || host.strip_suffix(domain).is_some_and(|sub| sub.ends_with('.'));
    url.scheme() == "https" && (under("discord.com") || under("hcaptcha.com") || host == "challenges.cloudflare.com")
}

#[cfg(test)]
mod tests {
    use super::{belongs, is_discord};

    #[test]
    fn the_page_stays_at_discord() {
        for url in [
            "https://discord.com/login",
            "https://discord.com/channels/@me",
            "https://newassets.hcaptcha.com/captcha/v1/x/static/hcaptcha.html",
            "https://challenges.cloudflare.com/turnstile",
            "about:blank",
        ] {
            assert!(belongs(url), "{url}");
        }
        for url in [
            "http://discord.com/login",
            "https://discord.com.example.org/login",
            "https://notdiscord.com/",
            "https://discord.com@example.org/",
            "https://evilhcaptcha.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "discord://login",
            "",
        ] {
            assert!(!belongs(url), "{url}");
        }
        // A session is taken from nobody else.
        assert!(is_discord("https://discord.com/channels/@me"));
        for url in ["https://cdn.discord.com/", "https://newassets.hcaptcha.com/", "http://discord.com/", "about:blank"]
        {
            assert!(!is_discord(url), "{url}");
        }
    }
}
