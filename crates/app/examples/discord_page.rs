//! Shows the login page of Discord as the application does, to see whether the browser of the
//! system works: `cargo run -p turbocord --example discord_page [SECONDS]`. Not on Linux.

#[allow(dead_code)]
#[path = "../src/accounts/web.rs"]
mod web;

use futures::StreamExt;
use gpui_kit::{prelude::*, *};
use std::time::Duration;

struct Shown(Option<AnyView>);

impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let bar = div().h(px(40.0)).p(px(8.0)).bg(rgb(0x2b2d31)).text_color(white()).child("discord.com");
        let page = div().flex_1().min_h_0().w_full().children(self.0.clone());
        div().size_full().flex().flex_col().bg(rgb(0x1e1f22)).child(bar).child(page)
    }
}

fn main() {
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok());
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let place = Bounds::centered(None, size(px(980.0), px(640.0)), cx);
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(place)), ..Default::default() };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            let data = std::env::temp_dir().join("turbocord-discord-page");
            let page = web::open(&data, window, cx);
            println!("{}", if page.is_some() { "the page is there" } else { "no browser to show it with" });
            let (view, events) = page.map(|p| (p.view, p.events)).unzip();
            if let Some(mut events) = events {
                cx.spawn(async move |_| {
                    while let Some(event) = events.next().await {
                        match event {
                            web::Event::Link(url) => println!("a link to {url}"),
                            // Never its value.
                            web::Event::Session(_) => println!("logged in"),
                        }
                    }
                })
                .detach();
            }
            cx.new(|_| Shown(view))
        });
        opened.detach();
        if let Some(seconds) = seconds {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(seconds)).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
    });
}
