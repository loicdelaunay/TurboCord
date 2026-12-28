# Architecture

TurboCord is a Discord-compatible desktop client (Linux, Windows, macOS) in
Rust, a small self-hosted server speaking the same protocol, and a sandboxed
plugin system. This document records what was decided and the contracts between
crates. When code and this document disagree, fix one of them in the same change.

## Decisions

| Topic | Decision |
|---|---|
| Official Discord | Supported with the user's own account, after a warning shown once: third-party clients are not sanctioned and the account may be suspended. The client names itself honestly (`browser: "TurboCord"`), only acts on user input, never solves or bypasses a CAPTCHA (it sends the user to the official client), and sends no telemetry. |
| Login | E-mail + password + MFA, pasted token, QR code. The QR gateway only accepts connections whose `Origin` is discord.com; it is the only place that header is sent. |
| Several servers | One unified guild rail grouped by instance, DMs and friends merged with a filter, tabs may mix instances. |
| Self-hosting | `turbocord-server`, made for a VPS: file configuration, automatic HTTPS (ACME), Docker image, registration by invitation. Starting it locally from the app is secondary. Spacebar servers can be added as remote instances. |
| Plugins | WebAssembly components (Rust SDK), explicit permissions, no access to tokens. A default catalogue plus any `owner/repo` on GitHub. |
| First plugins | *Typing everywhere*: who is typing, next to channels and guilds. *Deleted messages*: kept in memory only, gone when the app closes. |
| Updates | From GitHub Releases, signed, downloaded in the background, applied on restart. A plugin asking for new permissions waits for consent. |
| Look | Discord's structure with a Material 3 finish: see [DESIGN.md](DESIGN.md). |
| UI | GPUI Kit + `gpui-kit-material`, dynamic colour from a seed. Density: super compact, compact, normal, large; chosen by hand, optionally automatic by window width. |
| GIFs | The instance's own search, Klipy, Giphy (user-supplied keys), favourites and a local folder. |
| Languages | French and English, detected from the system. |
| Developer mode | Performance overlay, network inspector, raw data, plugin console. |
| Out of scope for now | Android, voice, video, screen sharing. Never: buying Nitro, Quests; these and Activities link to discord.com. |
| Licence | GPL-3.0-only; the plugin SDK, its WIT files and the example plugins are MIT. |

## Rules

1. **Routing.** Every object of a server is designated by `Key { instance, id }`.
   A bare `Snowflake` never decides where a request goes. A token is only ever
   sent to the hosts of its own instance (REST, gateway) and never to a CDN.
2. **Idle means idle.** No timer ticks while nothing is displayed or pending. State
   changes reach the UI in batches. The window can close to the background, where
   only gateway heartbeats remain.
3. **Bounded memory.** Message history per channel, open channels, images,
   inspector logs and deleted messages all have caps.
4. **The UI never blocks.** Network and disk work run on one small tokio runtime.
5. **Secrets** live in the system keyring; when there is none, the user is told
   and the token lasts for the session. They never reach logs, the inspector or plugins.
6. **No telemetry.** Requests only go to: instances the user added, enabled GIF
   providers, media in messages, and GitHub for updates (can be disabled).

## Crates

```
model ──┬── client ── core ──┬── app
        └── server           │
theme ───── ui ──────────────┤
plugin-host, update ─────────┘      plugin-sdk ── extensions/*
```

`model`, `client`, `core`, `theme`, `plugin-host`, `update` and `server` do not
depend on GPUI and are tested headless.

### client: one instance

```rust
pub struct Endpoints { pub name: String, pub api: Url, pub gateway: Url, pub cdn: Url, pub quirks: Quirks }
impl Endpoints { pub fn discord() -> Self; pub async fn discover(host_or_url: &str) -> Result<Self>; }
pub struct Quirks { pub official: bool, pub bulk_subscriptions: bool, pub cdn_resize: bool, pub gif_search: bool }

pub struct Rest { .. }            // Clone; owns the token, rate limits, base URL
pub enum Error { Unauthorized, Captcha, RateLimited{..}, Api{status, ApiError}, Http(..), .. }
pub mod auth;                     // login, MFA, register (self-hosted), QR (remote auth v2)
pub struct GatewayHandle { .. }   // spawn(rt, endpoints, token, options) -> (handle, mpsc::Receiver<GatewayEvent>)
pub enum GatewayEvent { Status(Status), Event(Event), Frame(FrameInfo) /* only when inspecting */ }
pub struct Cdn;                   // URL builders: avatar, icon, emoji, sticker, banner, attachment
pub trait Inspector: Send + Sync { fn record(&self, entry: Record); }  // redacts secrets before recording
```

### core: the application without its window

```rust
pub struct Core { .. }  // Clone
impl Core {
    pub async fn start(config: CoreConfig, hooks: Arc<dyn Hooks>) -> Result<(Core, mpsc::Receiver<Changes>)>;
    pub fn read<R>(&self, f: impl FnOnce(&State) -> R) -> R;
    // One async method per user action; each takes a Key (or InstanceId) and goes to that instance.
}
/// Coalesced: at most one batch in flight, `HashSet<Change>` inside.
pub enum Change { Instances, Connection(InstanceId), Guilds, Channels(Key), Messages(Key), Unread(Key), Typing(Key), Members(Key), Presence, Relationships, Settings, .. }
/// Called synchronously from the network side, must return fast.
pub trait Hooks: Send + Sync {
    fn before_send(&self, channel: Key, content: String) -> String;
    fn on_event(&self, instance: InstanceId, event: &Event);
    fn on_delete(&self, message: &Message, channel: Key) -> DeleteDecision;   // Remove | Keep
}
```

`State` holds instances, guilds, channels, bounded message windows, members seen,
presences, read states, relationships, notification settings, typing, tabs, and
derives unread badges, permissions, sorted channel trees and notification
decisions. It never holds a token.

Data directory: `config.toml` (settings, instances, no secrets), `state.json`
(tabs, last channels, drafts, GIF favourites), `plugins/`, `themes/`, `cache/`.

### plugin-host and plugin-sdk

wasmtime component model; the WIT world lives in `wit/turbocord-plugin.wit`.
Plugins are event-driven and declarative: they receive only the events their
permissions cover and answer with actions and decorations that the app draws. No
WASI, memory and time limits per call, nothing runs while idle.

### update

`turbocord.json` (version, per-target url + size + sha256, minimum host version)
plus `turbocord.json.minisig`, fetched from
`github.com/<owner>/<repo>/releases/latest/download/`, never from the rate-limited
API. Same module for the app and its plugins.

### theme and ui

A theme is one TOML file: seed colour, variant, contrast, optional role
overrides for light and dark, shape, fonts. `theme` parses it and holds the
metrics of each density; `ui` turns it into Material 3 components.

## Conventions

- Errors: `thiserror` in libraries whose callers branch on them, `anyhow` elsewhere.
- Comments explain why, in English. User-facing text goes through translations.
- Formatting: `cargo fmt` (see `rustfmt.toml`). `cargo clippy` must be clean.
