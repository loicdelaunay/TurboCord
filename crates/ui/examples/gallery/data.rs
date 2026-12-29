//! Made-up content, and pictures drawn on the spot: the gallery never uses the network.

use futures::future::BoxFuture;
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};
use gpui_kit::{App, SharedString, Window};
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use turbocord_ui::markdown::{Activation, Mention, Target, TextResolver, Time, TimeStyle};
use turbocord_ui::media::Source;

pub fn picture(kind: &str, seed: u32, width: u32, height: u32) -> Source {
    format!("https://pictures.invalid/{kind}/{seed}/{width}/{height}").into()
}

pub struct Painter;

impl HttpClient for Painter {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(&self, request: Request<AsyncBody>) -> BoxFuture<'static, anyhow::Result<Response<AsyncBody>>> {
        Box::pin(async move {
            let path = request.uri().path().to_owned();
            let mut parts = path.split('/').skip(1);
            let kind = parts.next().unwrap_or_default().to_owned();
            let mut number = || parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(64);
            let (seed, width, height) = (number(), number(), number());
            let status = if kind == "missing" { 404 } else { 200 };
            let body = if kind == "gif" { gif(seed, width, height)? } else { png(&kind, seed, width, height)? };
            Ok(Response::builder().status(status).body(AsyncBody::from(body))?)
        })
    }
}

fn hue(h: f32, l: f32) -> [f32; 3] {
    let f = |shift: f32| (l + 0.32 * (std::f32::consts::TAU * (h + shift)).cos()).clamp(0.0, 1.0);
    [f(0.0), f(0.33), f(0.67)]
}

fn draw(kind: &str, seed: u32, w: u32, h: u32, phase: f32) -> RgbaImage {
    let base = (seed as f32 * 0.618).fract();
    RgbaImage::from_fn(w, h, |px, py| {
        let (x, y) = (px as f32 / w as f32, py as f32 / h as f32);
        let mix = |c: [f32; 3], a: f32| Rgba([c[0], c[1], c[2], a].map(|v| (v * 255.0) as u8));
        match kind {
            // Hills under a sky.
            "photo" => {
                let ridge = |n: f32| 0.35 + n * 0.16 + 0.07 * ((x * (5.0 + n * 3.0) + base * 9.0 + n).sin());
                let layer = (0..4).rev().find(|n| y > ridge(*n as f32));
                match layer {
                    Some(n) => mix(hue(base + 0.45, 0.5 - n as f32 * 0.11), 1.0),
                    None if ((x - 0.7).powi(2) * (w as f32 / h as f32).powi(2) + (y - 0.2).powi(2)) < 0.006 => {
                        mix([1.0, 0.95, 0.8], 1.0)
                    }
                    None => mix(hue(base, 0.55 + y * 0.6), 1.0),
                }
            }
            // A disc on transparency.
            "emoji" | "gif" => {
                let (dx, dy) = (x - 0.5, y - 0.5);
                let bounce = 0.08 * (phase * std::f32::consts::TAU).sin();
                let inside = dx * dx + (dy + bounce).powi(2) < 0.15;
                let eye = |ex: f32| (dx - ex).powi(2) + (dy + 0.1 + bounce).powi(2) < 0.004;
                let mouth = (dy + bounce) > 0.05 && dx * dx + (dy + bounce - 0.05).powi(2) < 0.03;
                if inside && (eye(-0.14) || eye(0.14) || mouth) {
                    mix([0.2, 0.15, 0.1], 1.0)
                } else if inside {
                    mix(hue(base, 0.72), 1.0)
                } else {
                    mix(hue(base + 0.5, 0.6), if kind == "gif" { 1.0 } else { 0.0 })
                }
            }
            _ => {
                let (dx, dy) = (x - 0.5, y - 0.4);
                let body = dx * dx + (y - 1.05).powi(2) < 0.16;
                let head = dx * dx + dy * dy < 0.035;
                if head || body { mix(hue(base, 0.85), 1.0) } else { mix(hue(base + 0.1, 0.42 + 0.15 * y), 1.0) }
            }
        }
    })
}

fn png(kind: &str, seed: u32, w: u32, h: u32) -> anyhow::Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    draw(kind, seed, w, h, 0.0).write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

fn gif(seed: u32, w: u32, h: u32) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = GifEncoder::new_with_speed(&mut out, 30);
    encoder.set_repeat(Repeat::Infinite)?;
    for i in 0..10 {
        let frame = draw("gif", seed, w, h, i as f32 / 10.0);
        encoder.encode_frame(Frame::from_parts(frame, 0, 0, Delay::from_numer_denom_ms(100, 1)))?;
    }
    drop(encoder);
    Ok(out)
}

pub struct Names;

impl TextResolver for Names {
    fn user(&self, id: u64, _: &App) -> Option<Mention> {
        let label = match id {
            1 => "@Loïc",
            2 => "@Amélie Dubois",
            _ => return None,
        };
        Some(Mention { label: label.into(), color: None })
    }

    fn role(&self, _: u64, _: &App) -> Option<Mention> {
        Some(Mention { label: "@Moderators".into(), color: Some(0x2ECC71) })
    }

    fn channel(&self, _: u64, _: &App) -> Option<Mention> {
        Some(Mention { label: "#announcements".into(), color: None })
    }

    fn emoji(&self, id: u64, animated: bool, _: &App) -> Source {
        picture(if animated { "gif" } else { "emoji" }, id as u32, 96, 96)
    }

    fn time(&self, _: i64, style: TimeStyle, _: &App) -> Time {
        let text = if style == TimeStyle::Relative { "in 3 days" } else { "31 December 2026 20:00" };
        Time { text: text.into(), full: "Thursday, 31 December 2026 20:00".into() }
    }

    fn activate(&self, activation: Activation, _: &mut Window, _: &mut App) {
        // The gallery opens nothing: it runs unattended.
        if let Target::Link { url, masked } = &activation.target {
            println!("link {url} (masked: {masked})");
        }
    }
}

pub struct Sample {
    pub author: &'static str,
    pub color: Option<u32>,
    pub time: &'static str,
    pub text: &'static str,
}

pub fn s(author: &'static str, time: &'static str, text: &'static str) -> Sample {
    let color = match author {
        "Amélie Dubois" => Some(0xE91E63),
        "Loïc" => Some(0x3498DB),
        "Kenji 健二" => Some(0xF1C40F),
        "deploy-bot" => Some(0x1ABC9C),
        _ => None,
    };
    Sample { author, color, time, text }
}

pub fn samples() -> Vec<Sample> {
    vec![
        s(
            "Amélie Dubois",
            "11:58",
            "Hello everyone 👋 the new build is out. **Please read** the notes in <#5> before updating — it changes the *theme* format, and ~~old themes break~~ old themes are converted.",
        ),
        s("Amélie Dubois", "11:58", "Nothing else to do on your side :tada:"),
        s(
            "Loïc",
            "12:01",
            "Thanks! <@2> does the *super compact* density keep `message_layout = \"inline\"` or did that move? See https://example.org/docs/density?lang=en#layout and [the summary](https://example.org/summary).",
        ),
        s(
            "Kenji 健二",
            "12:03",
            "日本語のテキストも折り返されます。長い文章でもレイアウトが崩れないことを確認しています。 <:cat:7> <a:party:3> ok <:cat:7>",
        ),
        s(
            "Kenji 健二",
            "12:03",
            "||The answer was *42* all along|| and <@&9> already knew, ping <@1> by <t:1798743600:R>",
        ),
        s("deploy-bot", "12:04", "Build finished"),
        s(
            "Marie-Hélène de la Tour du Pin-Verclause",
            "12:06",
            "# Release plan\n## Before Friday\n- merge the *markdown* branch\n- check long names\n  - in the member list\n  - in the sidebar\n1. tag\n2. publish\n> Quotes keep their **style**\n> on several lines\n-# posted from the gallery",
        ),
        s(
            "Loïc",
            "12:08",
            "Here is the function:\n```rs\n/// Fits `size` in `max`, never enlarging it.\nfn fitted(size: Size, max: f32) -> Size {\n    let scale = (max / size.width).min(1.0); // keep the ratio\n    Size { width: size.width * scale, height: size.height * scale }\n}\n```",
        ),
        s("Loïc", "12:08", "and the photos from yesterday"),
        s("Amélie Dubois", "12:10", "🎉🎉 <:cat:7>"),
        s("Kenji 健二", "12:11", "Which day works for you?"),
        s("Loïc", "12:12", "The archive is attached."),
        s("Zoé", "12:14", "@everyone lunch is served"),
        s("Loïc", "12:15", "This one is still being sent"),
        s("Loïc", "12:15", "And this one was refused by the server"),
        s("Zoé", "12:16", "I regret writing this message"),
        s(
            "Zoé",
            "12:17",
            "Averyveryverylongwordwithoutanyspaceinitthatmustbreaksomewhere_Averyveryverylongwordwithoutanyspaceinitthatmustbreaksomewhere_Averyveryverylongword",
        ),
    ]
}

pub const PEOPLE: [&str; 9] = [
    "Amélie Dubois",
    "Loïc",
    "Kenji 健二",
    "Marie-Hélène de la Tour du Pin-Verclause",
    "Zoé",
    "deploy-bot",
    "Omar",
    "Ingrid Ångström",
    "pixel_smith",
];

pub fn seed_of(name: &str) -> u32 {
    name.bytes().map(u32::from).sum()
}

pub fn avatar(name: &str) -> Option<Source> {
    // Some people have no picture.
    (!seed_of(name).is_multiple_of(3)).then(|| picture("avatar", seed_of(name), 128, 128))
}

pub fn shared(text: &str) -> SharedString {
    text.to_owned().into()
}
