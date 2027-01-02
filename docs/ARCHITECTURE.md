# Architecture

[Français](fr/ARCHITECTURE.md)

TurboCord is a Discord-compatible desktop client (Linux, Windows, macOS) in
Rust, a small self-hosted server speaking the same protocol, and a sandboxed
plugin system. This document records what was decided and the contracts between
crates. When code and this document disagree, fix one of them in the same change.

## Decisions

| Topic | Decision |
|---|---|
| Official Discord | Supported with the user's own account, after a warning shown once: third-party clients are not sanctioned and the account may be suspended. The client names itself honestly (`browser: "TurboCord"`), only acts on user input, never solves or bypasses a CAPTCHA (it sends the user to the official client), and sends no telemetry. |
| Login | E-mail + password + MFA, pasted token, QR code. The QR gateway only accepts connections whose `Origin` is discord.com; it is the only place that header is sent. A captcha is answered by the user on Discord's own page (`accounts/web.rs`, WebView2 or WebKit, not on Linux), which gives us the session it opened. |
| Several servers | One unified guild rail grouped by instance, DMs and friends merged with a filter, tabs may mix instances, and so may the panes that share the window. |
| Self-hosting | `turbocord-server`, made for a VPS: file configuration, automatic HTTPS (ACME), Docker image, registration by invitation. Starting it locally from the app is secondary. Spacebar servers can be added as remote instances. |
| Plugins | WebAssembly components (Rust SDK), explicit permissions, no access to tokens. Lists of extensions: ours, and any the user adds (`registry/index.json` of a GitHub repository); also any `owner/repo` directly. |
| First plugins | *Typing everywhere*: who is typing, next to channels and guilds. *Deleted messages*: kept in memory only, gone when the app closes. |
| Updates | From GitHub Releases, signed, downloaded in the background, applied on restart. A plugin asking for new permissions waits for consent. |
| Look | Discord's structure with a Material 3 finish: see [DESIGN.md](DESIGN.md). |
| UI | GPUI Kit + `gpui-kit-material`, dynamic colour from a seed. Density: super compact, compact, normal, large; chosen by hand, optionally automatic by window width. |
| GIFs | The instance's own search, Klipy, Giphy (user-supplied keys), favourites and a local folder. |
| Translations | On this computer, off by default: Mozilla's models for Firefox, downloaded one language at a time, run by a WebAssembly module. See the `translate` crate. |
| Speech | On this computer, off by default: `tinyasr`, with one model per group of languages, downloaded when it is first needed. Notes of calls keep text, never sound. See the `speech` crate. |
| Languages | French and English, detected from the system. |
| Developer mode | Performance overlay, network inspector, raw data, plugin console. |
| Out of scope for now | Android. Never: buying Nitro, Quests; these and Activities link to discord.com. |
| Licence | GPL-3.0-only; the plugin SDK, its WIT files and the example plugins are MIT. |

## Rules

1. **Routing.** Every object of a server is designated by `Key { instance, id }`.
   A bare `Snowflake` never decides where a request goes. A token is only ever
   sent to the hosts of its own instance (REST, gateway) and never to a CDN. The token of a
   call, which only opens that call, goes to the host of the instance too, or to
   `*.discord.media` for official Discord: never elsewhere, whatever address a server gives.
2. **Idle means idle.** No timer ticks while nothing is displayed or pending. State
   changes reach the UI in batches. The window can close to the background, where
   only gateway heartbeats remain, and a call if there is one: its threads leave with it.
3. **Bounded memory.** Message history per channel, open channels, images,
   inspector logs and deleted messages all have caps.
4. **The UI never blocks.** Network and disk work run on one small tokio runtime.
5. **Secrets** live in the system keyring; when there is none, the user is told
   and the token lasts for the session. They never reach logs, the inspector or plugins.
6. **No telemetry.** Requests only go to: instances the user added, enabled GIF
   providers, media in messages, covers of what plays when the media controls are on, and
   the voice server of a call one joined, and GitHub for updates (can be disabled):
   `github.com` for releases, `raw.githubusercontent.com` for the plugin catalogue and
   for themes imported from a link; `storage.googleapis.com`, where Mozilla publishes its
   models, when the user downloads a language pack; `ciscobinary.openh264.org`, where Cisco
   publishes its H.264 codec, when the user agrees to download it.
7. **Official Discord gets less.** What it keeps for bots, or asks people to do on
   its own site (bulk deletion, second factor, account deletion), is answered with
   `Error::Unsupported` without a request.
8. **Messages come from strangers.** An invitation card asks nothing of a server where
   the user has no account until they press it: its owner would learn who reads.

## Crates

```
model ──┬── client ── core ──┬── app
        ├── plugin-host ─────┤
        └── server           │
rtp ─────── client, server   │
audio ───── core             │
video ───── core             │
translate ── packs ──────────┤
speech ───── packs ──────────┤
shrink ───── audio ──────────┤
theme ───── ui ──────────────┤
update ──────────────────────┘      plugin-sdk ── extensions/*
```

`model`, `rtp`, `client`, `audio`, `video`, `core`, `theme`, `plugin-host`, `packs`, `translate`, `speech`, `shrink`, `update` and
`server` do not depend on GPUI and are tested headless. `core` is also tested against the real
`server` (`crates/core/tests/interop.rs`). `plugin-host` only takes `Key` from `model`.

### model: the protocol

Types shared by both sides, lenient when read: missing and `null` fields take
their default, unknown kinds and fields are tolerated. `Event` has a variant for
every event either side acts upon. `Ready.guilds` is `Vec<Option<Guild>>`, read one
guild at a time (as a whole it would cost ten times its size), `None` marking one
that could not be read since other lists follow the same order. `Component` never
fails to read: what is not understood becomes `Unknown` with its raw content.

`voice` holds what is said over the WebSocket of a call: `ClientMessage` and `ServerMessage`
(JSON), `DaveCommand` and `DaveEvent` (binary, whose content is left to the encryption library).
Tokens inside messages are `Secret`, keys `SecretKey`: printing an event never shows them.

### rtp: the packets of a call

Everything both sides read and write over UDP, without network or clock: `Kind::of` tells a
datagram apart, then `discovery`, `ping`, `Packet` with its `Extensions`, `rtcp`, `Ssrcs`. Where UDP
is blocked, `tunnel::Queue` says what may leave through a WebSocket, and drops what is late.

```rust
pub enum Mode { Aes256Gcm, XChaCha20Poly1305 }      // Mode::choose(&ready.modes)
pub enum Side { Client, Server }                    // each one counts in its own half
pub struct SessionKey(..);                          // SessionKey::new(mode, &secret), Clone
impl Sealer { pub fn new(key: SessionKey, side: Side) -> Self; pub fn append(&mut self, out: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) -> Result<(), SealError>; pub fn left(&self) -> u32 }
impl Opener { pub fn new(key: SessionKey, from: Option<Side>) -> Self; pub fn open<'a>(&mut self, datagram: &'a mut [u8]) -> Result<Opened<'a>, OpenError> }
pub struct Opened<'a> { pub packet: &'a [u8], pub counter: u32, pub newest: bool }
```

- One `Sealer` per session and per side, kept through a resume: a second one would use the same
  counters again. Under `RENEW_BELOW` counters left, make another session.
- `Opener::new(key, None)` is for the servers of Discord only: how they count is unknown.
- A relay follows a change of address only for a packet that is `newest`.
- What strangers send never panics, and lists are bounded: `tests/hostile.rs` tries 250,000
  damaged packets at each run, always the same ones.

### client: one instance

```rust
pub struct Endpoints { pub name: String, pub api: Url, pub gateway: Url, pub cdn: Url, pub quirks: Quirks,
                       pub remote_auth: Option<Url> /* QR login: Discord only */ }   // serde: saved by core
impl Endpoints { pub fn discord() -> Self; pub async fn discover(host_or_url: &str) -> Result<Self>; pub fn cdn(&self) -> Cdn; }
pub struct Quirks { pub official: bool, pub bulk_subscriptions: bool, pub cdn_resize: bool, pub gif_search: bool }

pub struct Rest { .. }            // Clone; owns the token, rate limits, base URL
pub enum Error { Unauthorized, Captcha, MfaRequired(MfaChallenge), RateLimited{..}, Api{status, error}, Unsupported, .. }
pub mod auth;                     // login, MFA, register (self-hosted), QR (remote auth v2), authenticator secrets
pub struct GatewayHandle { .. }   // spawn(rt, endpoints, token, options) -> (handle, mpsc::Receiver<GatewayEvent>)
pub enum GatewayEvent { Status(Status), Event(model::Event), TokenRotated(Token) /* store it, and Rest::set_token */ }
pub struct Cdn;                   // URL builders: avatar, icon, emoji, sticker, banner, attachment
/// REST exchanges and gateway frames alike, secrets redacted. Costs nothing while `enabled()` is false.
pub trait Inspector: Send + Sync { fn record(&self, entry: Record); fn enabled(&self) -> bool; }
```

- A server describes itself: its name is shown with its address, its API and its gateway
  must go together, and neither may be Discord's.
- WebSockets are opened by the same HTTP client as REST: the proxy of the system
  (HTTP, HTTPS, SOCKS5) and its certificates apply to both, never to local addresses.
- Requests wait for rate limits up to 30 s. Messages of a channel leave in order.
- Files are sent ahead of their message, and deleted if it is refused or given up.
- `GatewayHandle::set_voice_state` joins, moves, mutes and leaves: the whole of our state, each
  time. It is said once: a new session is in no channel until asked again.
- A renewed token (`edit_account`, `enable_totp`...) is in use at once in `Rest`; the
  caller stores it and hands it to `GatewayHandle::set_token`.

`voice` is one connection to a voice server: WebSocket, UDP or the tunnel that replaces it, encryption, resume. A channel, a
private call, a stream sent and a stream watched are the same type. It knows neither a sound card
nor a codec, and nothing of the main gateway.

```rust
pub fn connect(rt: &Handle, endpoints: &Endpoints, target: Target, options: Options) -> (VoiceHandle, mpsc::Receiver<VoiceEvent>);
pub trait Receive: Send + Sync { fn sound(&self, frame: SoundFrame<'_>); fn video(&self, frame: VideoFrame<'_>) {} }
```

- Events go through the channel, and none is lost. Frames go straight to `Options::receiver`,
  and ours leave through a `Sender`: from any thread, without waiting, dropped when nobody could
  read them.
- `Target::guild`, `call` and `stream` name the encryption group; another one is refused. So is a
  call without end-to-end encryption, except in a stage channel of official Discord.
- `Reason` tells what to do once it is over: `SessionLost` asks the main gateway again, once;
  `Disconnected` waits for a move for a few seconds; the others stop. Cuts are repaired inside.
- `Person::state` is per person: a key that is late or lost shows there, not as the end of the call.
- Nothing leaves while nobody could read it: `Sender::sound` then does nothing.
- `VOICE_SERVER_UPDATE` with a null endpoint is not its business: `core` drops the handle, and
  connects again when the next one comes.
- Video: `Options::video` says what the connection is for, since it cannot change. `VoiceHandle::publish`
  announces ours, `Sender::video` sends its pictures, dropped with those that need them when the
  network is late or when nobody watches that quality. `want` asks for those of someone. They come
  in order, and none after a hole until a whole one, which the connection asks for by itself.
  `VoiceEvent::KeyframeWanted`, `Bitrate` and `Wanted` are for the encoder. See
  [How pictures travel](VOICE.md#how-pictures-travel).
- `GatewayHandle::stream` asks the main gateway to share, watch, stop or pause a screen.
  `Event::StreamCreate` then `StreamServerUpdate` give what `Target::stream` needs.
- Which way the packets go is its own business, and may change during a call: `Status::Connected`
  and `Measures::route` tell. `Reason::NoRoute`: the network blocks UDP, and there is no tunnel.

### audio: the sound of a call

```rust
impl Engine {
    pub fn start(backend: Box<dyn Backend>, settings: Settings, controls: Controls, host: Box<dyn Host>) -> Result<Engine>;  // returns at once
    pub fn configure(&self, settings: Settings); pub fn control(&self, controls: Controls);   // the whole of it, each time
    pub fn playback(&self) -> Playback;                                                       // Clone, for the network side
    pub fn set_volume(&self, source: Source, volume: f32); pub fn levels(&self) -> Levels; pub fn play(&self, cue: Cue);
    pub fn measures(&self) -> Measures;                                                       // what was invented to fill holes, delays
}
pub trait Host: Send { fn encoded(&mut self, frame: Encoded<'_>); fn event(&mut self, event: Event); }
pub trait Backend: Send { .. }                      // system() for the devices of the computer, Synthetic for tests, file::Files
```

- One thread does all the work, at the pace of the speakers. A second one only opens and closes
  devices, which can take a second. Both go away with the devices when `Engine` is dropped.
  `Settings` are saved, `Controls` belong to a call: muted (the microphone closes), deafened (so do
  the speakers), key held, test, bitrate. Muted and deafened, a call uses no processor.
- A device that fails, disappears or falls silent is opened again; the default one stands for a
  chosen one that is not there, until it comes back. On Linux a stream never moves to another
  microphone by itself: what the server would take is often what the speakers play.
- The engine decides when speech starts and ends, and gives the five frames of silence that come
  before a pause. `core` only passes each `Encoded` to `Sender::sound`, after one
  `Sender::speaking` for the whole call.
- `core` turns a `SoundFrame` into a `Received`, with the user and whether it is the sound of a
  screen as `Source`: one volume each.
- Linux: PulseAudio and PipeWire are spoken to directly, ALSA is looked for only when neither
  answers, and nothing is linked. Windows and macOS: `cpal`.
- `Synthetic` plays one tone per person in tests, and an `Ear` tells what came out. Tones need
  `Synthetic::settings()`: cleaning takes them for noise.
- `share::Sharing::start(Heard, bitrate, Box<dyn Listener>)` records what goes with a shared screen:
  `Heard::Computer`, or `Heard::Program` with the process of a window (`video::Offer::process`). It
  never holds what the call plays; `Why::Unsupported` says that this cannot be avoided, and then
  there is no sound. Its frames go to the `Sender` of the stream, not to that of the voice. It may
  take a second to start: not from the interface.

### video: the pictures of a call

How each system does it, what was seen working and what it costs is in
[VOICE.md](VOICE.md#capturing-and-encoding).

```rust
pub trait Backend: Send + Sync {                    // System for this computer, synthetic::Synthetic for tests
    fn offers(&self) -> Result<Offers>;             // screens, windows, cameras; or a chooser of the desktop (Wayland)
    fn preview(&self, source: &Source, size: (u32, u32)) -> Result<Image>;
    fn codecs(&self) -> Codecs;                     // { encode, decode }: System | OpenH264 | None(why)
    fn record(&self, source: Source, settings: Settings, controls: Controls, host: Box<dyn Host>) -> Result<Box<dyn Recording>>;
    fn watch(&self, viewer: Box<dyn Viewer>) -> Result<Box<dyn Watching>>;
}
pub trait Recording: Send + Sync { fn control(&self, controls: Controls); fn ask_keyframe(&self, layer: u8); }  // dropped: closed
pub trait Host: Send { fn encoded(&mut self, picture: Encoded<'_>); fn preview(&mut self, image: Image) {} fn event(&mut self, event: Event); }
pub trait Watching: Send + Sync { fn push(&self, picture: Received<'_>); fn show(&self, size: Option<(u32, u32)>); }
pub trait Viewer: Send { fn image(&mut self, image: Image); fn event(&mut self, event: ViewerEvent); }
pub fn run_decoder();                               // first thing in main: this process may be a decoder
impl OpenH264 { pub fn new(dir) -> Self; pub fn is_installed(&self) -> bool; pub fn install(&self, packed: &[u8]) -> Result<(), InstallError>;
                pub fn library(&self) -> Option<PathBuf>; pub fn remove(&self) -> io::Result<()> }
```

- Capturing and encoding are one thing, for a picture to be able to stay on the graphics card.
  `Settings` hold for a capture, `Controls` (bitrate, qualities wanted, preview) change at any time.
- `Encoded` and `Received` are H.264 as `client::voice` carries it. `Image` is ready to be drawn,
  at the size of its view, and moves from hand to hand without a copy.
- Nothing of a dependency shows, and no type prints a picture.
- A capture has one thread, which sleeps until the system or a control wakes it, and another one
  under X11 and Wayland. Its first picture is taken even when nobody watches, for `Event::Formats`
  to tell what is to be announced.
- Each `Watching` has one thread and one process, both asleep between pictures. The process is there
  while the video is shown: hiding it ends it, and showing it again starts one and asks for a whole
  picture. `image` is only called when something changed.
- Without the right to see the screen, macOS gives one screen without a name and no window: starting
  it is what asks the user, and gives `Error::Refused` meanwhile.
- `codecs()` starts a process and tries an encoder the first time: up to some seconds, never from
  the interface.
- It has no network: the application downloads Cisco's file after a consent, with `Build::url`,
  and `install` only keeps the one whose hash is in the source.
- `Synthetic` has no clock: a test draws each picture with `Hand::draw`, and each one tells its
  number. Its "H.264" has the shape of the real one, to be cut and carried, and nothing in it. For
  real codecs without a screen, the feature `testing` gives `System::built`, with OpenH264 made from
  its source, and a `testing::Painter` whose pictures tell their number too, at any size. A program
  that uses it must have a `main` that calls `run_decoder`: see `crates/video/tests/video`.
  **That feature never goes into what is published**: only `dev-dependencies` may ask for it.

### core: the application without its window

```rust
pub struct Core { .. }  // Clone; closes with its last clone
impl Core {
    pub async fn start(config: CoreConfig, hooks: Arc<dyn Hooks>) -> Result<(Core, ChangeReceiver)>;
    pub fn read<R>(&self, f: impl FnOnce(&State) -> R) -> R;   // the state is locked: call no other method inside
    pub fn view(&self, f: impl FnOnce(&mut View));             // what is on screen: drives loading, reading, subscriptions
    // One async method per user action; each takes a Key (or InstanceId) and goes to that instance.
}
/// `recv().await -> Option<Changes { set: HashSet<Change>, notices: Vec<Notice> }>`, from any executor. Not a
/// channel: whatever happens accumulates into one batch until it is taken.
pub struct ChangeReceiver;
/// A part of the state to look at again; only sent for what is displayed, badges excepted.
pub enum Change { Instances, Connection(InstanceId), Guilds, Guild(Key), Channels(Key), PrivateChannels, Messages(Key), Unread(Key), Typing(Key), Members(Key), AutoMod(Key), Integrations(Key), Presence, Relationships, Settings, Tabs, Call, Secrets }
/// Something that happens once: a notification, an expired login, a form to fill...
pub enum Notice { Notify(Notification), LoginExpired(InstanceId), Form(Box<Form>), CallEnded { channel: Key, why: CallEnd }, .. }

/// Called synchronously from the network side, without any lock, must return fast. All have a default.
pub trait Hooks: Send + Sync {
    fn before_send(&self, channel: Key, content: String) -> String;           // for the app itself: plugins cannot
    fn on_event(&self, instance: InstanceId, event: &Event);                   // before the state changes
    fn on_edited(&self, before: &Message, after: &Message, channel: Key);      // before the text is replaced
    fn on_edit(&self, before: &Message, channel: Key) -> bool;                 // whether to keep the former text
    fn on_delete(&self, message: &Message, channel: Key) -> DeleteDecision;    // Remove | Keep
    fn on_typing_stop(&self, channel: Key, user: Snowflake);                   // sent, gave up, or connection lost
    fn wants_recent_messages(&self) -> bool;                                   // remember 1000 for closed channels
}
```

`State` holds instances, guilds, channels, bounded message windows, members seen,
presences, read states, relationships, notification settings, typing, tabs and their panes, and
derives unread badges, permissions, sorted channel trees and notification
decisions. It never holds a token.

A window of messages is one contiguous run. Whatever may have been missed after its end
(a new session, a guild that only announced that a channel moved on) is loaded again, and
messages received meanwhile never pass for the ones that follow. What is not certain to
join is dropped, and comes back by scrolling. A channel counts as read once the interface
said that its end is on screen, and nothing covers it (`View`).

`Tabs` holds the panes (`PaneId`, six at most), the tabs of each, and the tree that says how
they share the window (`Layout`: rows and columns of parts with their share, never two of the
same axis in one another). It is pure: splitting, moving, copying, closing and coming back from
`state.json` all happen there. One pane is active. Methods that name no pane are about it, and
so are `shown_channel` and `shown_guild`: the sidebar, the members, the plugins. What is loaded,
subscribed to and read is what *any* pane shows, `shown_channels`: an action that ends later
goes to the pane it came from, not to the active one, and leaves the keyboard where it is.
`View::alone` says that there is only
room for the active pane, `View::at_bottom` which panes show the end of their conversation.
The saved tabs stay one list with the layout beside it, so that a version without panes, or a
damaged layout, shows them all in one pane.

A channel open in two panes has one window of messages, which follows the last pane used or
scrolled when it has to be loaded further, and one draft, the text of one pane.

Marking everything as read shows at once, and servers are only told once it can no longer be
undone: `read_everything` and `undo_read_everything`. What a server could not be told is
unread again. A long text leaves through `send_in_turn`, cut by `split`: each message waits for
the one before, and what did not leave comes back in the field, or is the draft when quitting.

What the account knows wins over this computer. A mute ends when its date passes,
wherever it was set, and so does a custom status. A status chosen elsewhere applies here. The order of the
guilds goes to the account, except on official Discord, where it stays local: its
current settings format is not implemented, and a mistake would undo the user's folders.
Results of GIF providers are never merged: KLIPY's rules want its own section, uncached.

Numbers of one instance mean nothing on another. A message forwarded elsewhere goes
through `markup::portable`, which writes mentions, channels, roles and custom emoji
by their name, and it leaves without the right to notify anyone.

**The call.** There is one at most, whatever the number of accounts and panes. One task (`core::call`)
holds it: it asks the main gateway for a place, then joins `client::voice` to the sound engine. It
sleeps without a call, and knows nothing of the window: closing it changes nothing.

```rust
impl Core {
    pub fn join_call(&self, channel: Key) -> Result<()>;      // leaves the former one, on any instance; also moves
    pub fn leave_call(&self);
    pub async fn start_call(&self, channel: Key) -> Result<()>;   // private: joins, and calls the others if there was no call
    pub async fn refuse_call(&self, channel: Key) -> Result<()>;  // on every device; silent here at once
    pub async fn ring(&self, channel: Key, person: Option<Snowflake>) -> Result<()>; pub async fn stop_ringing(&self, channel: Key, person: Snowflake) -> Result<()>;
    pub fn mute_self(&self, muted: bool); pub fn deafen_self(&self, deafened: bool);   // kept from one call to the next
    pub fn hear_person(&self, sound: PersonSound);            // { person: Key, volume: 0 to 4, muted }, for us only
    pub fn push_to_talk(&self, held: bool); pub fn test_microphone(&self, on: bool);   // the test works without a call too
    pub async fn sound_devices(&self) -> Result<Devices>;
    pub fn sound_levels(&self) -> Option<Levels>; pub fn call_measures(&self) -> CallMeasures;   // asked while displayed
}
pub struct Call { pub channel: Key, pub guild: Option<Key> /* None in a conversation */, pub status: CallStatus /* Joining | Connected | Reconnecting */,
                  pub since: Option<u64> /* Unix ms: the timer */, pub encrypted: Option<bool>, pub code: Option<String>,
                  pub people: BTreeMap<Snowflake, InCall /* { state, speaking } */>, pub speaking: bool }
```

- To read: `State::call`, `State::sound` (our devices, and whether one failed), `Saved::muted` and
  `deafened`, `Settings::voice` (devices, cleaning, threshold or key to talk, volumes, all in
  `config.toml`; change it with `update_settings`, a call follows at once). All of it is announced by
  `Change::Call`, except settings. `State::voice_states` says who is in a channel or in a private
  call, and who is muted.
- `State::private_call` is the call going on in a conversation, whether we are in it or not, with those
  being called. `State::incoming` lists what rings here, from every instance: it is answered with
  `join_call`. `core` plays the ring itself, with or without a window, and tells of it by a
  `Notice::Notify` when the window is not in front (`NotificationKind::Call`, then `MissedCall`).
- `since` starts when we are connected to a channel. A cut or another voice server does not change
  it, another channel does. It says nothing of how long the others have been there: no event we read tells it.
- `State::call_refused` says beforehand why a channel cannot be joined. Afterwards, it is a
  `Notice::CallEnded`, never sent for what the user did.
- `people` are those of the encryption group, who may differ from those the server shows.
  `encrypted: Some(false)` and `PersonState::Unreadable` are to be shown as problems.
- Someone silenced by the server, or without the permission to speak, is not captured either: the
  microphone closes.
- When a connection is lost: `client::voice` repairs what it can; a lost session is asked for again,
  three times in a row at most; a new session of the main gateway asks for the place again. After
  five minutes without a connection, the call is over. Another device of the account that joins ends
  it here.
- `CoreConfig::backends` gives the sound devices: those of the computer, or `Synthetic`. Tests of
  whole calls are in `crates/core/tests/calls`, through a network that is cut and loses packets.

**Its videos.** `core::shows` holds them inside the task of the call: what we capture, a connection for
each stream, ours or watched, and a decoder for each video on screen. Nothing of it outlives the call,
nor follows us to another channel.

```rust
impl Core {
    pub async fn video_offers(&self) -> Result<Offers>; pub async fn video_preview(&self, source: Source, size: (u32, u32)) -> Result<Image>;
    pub async fn video_codecs(&self) -> Result<Codecs>;
    pub fn start_sharing(&self, share: Share) -> Result<()>; pub fn stop_sharing(&self);   // Share { channel, source, name, settings, sound: Option<Heard> }
    pub fn turn_camera(&self, camera: Option<(Source, Settings)>) -> Result<()>;
    pub fn watch(&self, person: Key) -> Result<()>; pub fn stop_watching(&self, person: Key);
    pub fn video(&self, video: VideoId, size: (u32, u32)) -> Result<VideoFeed>;   // VideoId { person: Key, screen: bool }
    pub fn try_camera(&self, camera: Option<SourceId>, size: (u32, u32)) -> Result<CameraTest>;   // for us alone, without a call
    pub fn codec(&self) -> &OpenH264; pub async fn install_codec(&self, packed: Vec<u8>) -> Result<(), InstallError>; pub async fn remove_codec(&self) -> io::Result<()>;
}
impl VideoFeed { pub async fn next(&mut self) -> Option<Image>; pub fn resize(&self, size: Option<(u32, u32)>); }   // dropped: nothing is received
pub struct Videos { pub screen: Option<Sent>, pub camera: Option<Sent>, pub watched: BTreeMap<Key, Watched>, pub cameras: BTreeMap<Key, Option<(u32, u32)>>,
                    pub failed: BTreeMap<VideoId, video::Error> }
```

- To read: `State::videos`, announced by `Change::Call`. Pictures are not: they only wake the view
  that holds their `VideoFeed`. Who shares something is in `GuildState::voice`.
- `State::sharing_refused` and `watching_refused` say beforehand what prevents it. Afterwards it is
  a `Notice::VideoEnded`, never sent for what the user did, and the call goes on. Only
  `VideoEnd::wants_codec` calls for offering Cisco's codec.
- `Instance::video_limits` is the best that may be sent there, and `allowed_video` what the choices
  of the user become.
- A screen is captured first, and the server only asked for a stream once there is a picture: nobody is
  told of a screen that the user did not choose in the end. The camera is said in our voice state, for the
  same reason, once it gives something. Another source goes into the same stream.
- A stream has its own delays and its own attempts. After a new session of the main gateway it is asked for
  again once our place is confirmed, and those we watched once their author shares again: a restarted
  server brings all of it back. Without a connection for 90 s, it is over.
- Answers do not say what they answer: only the last one awaited counts (`owed`).
- A decoder is there for as long as a `VideoFeed` has a size, 25 at most. One that fails is in
  `Videos::failed`, its sound goes on, and another feed or another codec tries again.
- The sound of a watched screen is heard whether it is on screen or not, with a volume of its own
  (`PersonSound::stream`). It shows nobody as speaking.
- Kept in `config.toml` (`Settings::video`): size, pictures a second, pointer, sound, and which camera.
  Never that something was shared, nor that the camera was on.
- `CoreConfig::video` gives the devices, `shared_sounds` what the computer plays.

Data directory: `config.toml` (settings, instances, no secrets), `state.json`
(tabs and panes, last channels, drafts, GIF favourites, whether we are muted), `plugins/`, `themes/`, `translator/`
(language packs), `speech/` (models of the transcription), `notes/` (one JSON file for each note of a call), `codecs/` (Cisco's H.264 codec, if the user downloaded it), `cache/`
(pictures already seen, oldest out first, within the size chosen in the settings).

### plugin-host and plugin-sdk

wasmtime component model; the WIT world lives in `wit/turbocord-plugin.wit`. A
plugin is a single `plugin.wasm` with its manifest embedded, so that one hash
covers the code and its permissions. Plugins are event-driven and declarative: they
receive only the events their permissions cover and answer with actions and
decorations that the app draws; they never alter an outgoing message. No WASI,
memory and time limits per call, nothing runs while idle. Compilation happens in a
child process (`run_compiler()` first thing in `main`).

### packs and speech

`packs::Store` downloads files whose size and hash are written in the program, goes on where it stopped and never
keeps one that is not the expected one. `translate` and `speech` each have their own folder of them.

`Listener::ask(sound, languages) -> receiver`, as `Translator`: a thread that starts with the first sound and ends
after a minute without any, two models in memory at most. The recogniser is `vendor/tinyasr`, unchanged, and its models come from
its repository at the commit written in `packs.tsv`. A language that nobody usually speaks here has to be obvious:
a wrong guess would download a model for nothing. Licences are credited in `crates/speech/NOTICE.md`.

What people say in a call comes from `Core::write_down(wanted)`: `audio::Sentences` decodes each person apart, at
16 kHz, and cuts at the pauses. It is neither copied nor decoded unless it was asked for, and does not depend on
what is played; those we muted are not heard, as the server does not send them.

### shrink

`shrink(source, kind, wish, folder, control)` blocks, on a thread of its own, and gives a lighter file or says why
not. Pictures become WebP with libwebp, in C and built with the program, as `image` only writes it without a loss;
JPEG and PNG can be asked for. Sounds become Opus (`audio::convert`). Videos become H.264 in MP4 with what the system
has, since encoders are large and its own use the graphics card: Media Foundation on Windows, `avconvert` on macOS,
`ffmpeg` where it is installed, which Linux needs. When a limit is given, the quality goes down first, then the size.
Nothing of the metadata follows. The application keeps the results in `lighter/`, emptied at each start.

### translate

`Translator::ask(texts, languages) -> receiver`, on a thread that starts with the first text
and ends after a minute without any. Dropping the receiver cancels. `Packs` downloads, checks
and deletes the models listed in `packs.tsv`; `Language::of` tells the language or `None`.

- **Models**: the ones of Firefox Translations (MPL-2.0, like the engine), from the address where
  Mozilla publishes them. A pack is one language, both ways with English, through which the
  others go: 26 to 68 MB. Each file is checked against the SHA-256 of the list before each use.
  That address is public but meant for Firefox: with many users, copies of our own would be
  fairer (`PUBLISHER` in `packs.rs`).
- **Engine**: `fxtranslate`, the same inference rewritten in Rust, built as a WebAssembly module
  (`engine/`, 167 KB, committed as `engine.wasm`) and run by the wasmtime that the plugins
  already need. No import, 256 MB at most, stopped after 30 s. A stranger's
  text can do nothing worse than fail.
- **Why not** the others, measured on French to English with the same model (10 messages,
  700 characters, on 4 busy cores of a Xeon at 2.6 GHz):

  | | Time | Memory | |
  |---|---|---|---|
  | This one | 2.4-2.7 s | 100 MB | 0.3 s to compile, at the first text |
  | The same, native, without SIMD | 3.2 s | 65 MB | a panic would end the application |
  | The same, native, with its C++ | 0.7 s | 66 MB | needs AVX2 or i8mm without checking for them: older PCs and the Apple M1 have neither |
  | Bergamot of Firefox, WebAssembly | 1.8 s | 300 MB with Node | 5 MB, and needs its 100 KB of JavaScript |

  Once the machine is free, an ordinary message takes 0.1 to 0.2 s, twice that through
  English. Its translations are those of Bergamot, or better ones since it looks at the whole
  vocabulary. CTranslate2 and ONNX Runtime were left out without a measure: C++ to build on
  three systems, for larger models.
- **Memory**: 100 MB for one direction, 230 MB through English, none after a minute.
- **Markup**: a sentence goes whole, with `[1]` for what must not change. When something is
  lost, the parts that have a style are translated apart, then each group of words: what is
  kept always comes out intact. Spoilers and links are always apart, so that no word leaves
  or enters them, and a sentence that would gain a mention or a link stays as it was written.
- **Licences**: credited in `crates/translate/NOTICE.md`.

### update

`turbocord.json` (version, per-target url + size + sha256, minimum host version)
plus `turbocord.json.minisig`, fetched from
`github.com/<owner>/<repo>/releases/latest/download/`, never from the rate-limited
API. Same module for the app and its plugins. A repository can hold several plugins:
`owner/repo#name` reads `name.turbocord.json`. A plugin's public key is published
as `turbocord.pub` or `name.turbocord.pub`, pinned at the first install. The app
replaces itself by renaming, keeps the previous version, and returns to it when the
new one does not start.

### theme and ui

A theme is one TOML file: seed colour, variant, contrast, optional role
overrides for light and dark, shape, fonts. `theme` parses it and holds the
metrics of each density; `ui` turns it into Material 3 components.

### app: the window, and what goes on without it

- `shell` draws the panes of the core, each a `shell::pane::Pane` with its tabs, header, list of
  messages and message field. A shortcut moves them at once (`Shell::catch_up`), before the core
  tells: what is typed next is for the pane just reached. What one leaves (a reply, files, a scroll position) waits in
  `chat::Desk` for the next pane that shows the conversation. What is about a message goes
  through `with_composer_of(channel)`, never through the active pane.
- `calls` shows the call and changes nothing of it: it goes on without a window. The call of a
  conversation is the page of a voice channel (`VoicePage`), above the messages, for as long as it
  lasts. `calls::IncomingCalls` is over everything else, dialogs included, and never takes the keyboard.
  Someone in a call
  is a `PersonView`, and so is each channel of the sidebar a view: `Change::Call` comes several
  times a second while people talk, and only the person concerned is drawn again. The others
  compare what they would show with what they do, and stay still. Before joining a call of official
  Discord on a computer that has a proxy, `calls::join` says that the sound goes round it.
- `calls::show` has one `Show` for each video on screen, whatever the number of places that show it: it asks
  for the size of the largest one. A place where a picture has waited 1.5 s to be painted is not seen
  (another page, a hidden window, scrolled away): without any other, the video is not received any more, and
  comes back with the next painting. Each picture is a new `RenderImage`, and the former one is given back
  at once. Only the `Screen` that shows it is drawn again; without a graphics card the whole window is
  painted each time, hence 12 pictures a second at most.
- `calls::stream` is the tile of a shared screen, `calls::cinema` a video in the whole window,
  `calls::picker` the choice of what to share, `calls::codec` the question before downloading from Cisco.
- `plugins::Bridge` is the `Hooks` of the core: it turns events into those of
  `plugin-host`, only when a running plugin wants them. What plugins ask for comes back
  as one batch, from their thread to the interface.
- Requests of plugins use a client of their own: HTTPS only, no redirect, no proxy, no
  address that is not public once the name is resolved, 1 MB, 20 s.
- `popups::viewer` shows pictures, `popups::album` which ones: those of the conversation in memory,
  then what a search of the server gives, a page at a time and only as one moves. The copy
  that fits is decoded, with its two neighbours; the original only once zoomed in, never more
  than the budget of pictures. What is left behind is freed at once (`Media::forget`).
- `popups::reverse` never sends a picture: it opens the page of a service in the browser, with an
  address that must be public (`net::is_reachable`). A private conversation asks first.
- `net::Fetcher` gets the pictures and files of messages: over HTTPS, from public
  addresses, except for the servers the user added.
- `translate` holds the translations, in memory only (300), and what was chosen for each
  conversation. Nothing is translated without a button, except in the conversations where the
  user asked for it, and then only what is on screen. A text to send is replaced in the field:
  it only leaves with Enter.
- `speech` has the recogniser, its downloads and what voice messages say, in memory only (200). `notes` listens to
  the call while a note goes on, writes it every few seconds, and ends it with the call.
- `background` keeps the core running when the window is closed, with the display given
  back. The icon and the notifications of Linux are its own (D-Bus); `tray-icon` and GPUI
  do it elsewhere. A call goes on there: a notification says so each time the window closes, the
  icon mutes and hangs up, and a call that ends without us is notified too. Someone who calls is a
  notification with two buttons, withdrawn when it does not ring any more; the icon answers and refuses.
- `player` shows what plays on this computer, when its setting is on: over MPRIS on Linux, from
  the media sessions of Windows, not at all on macOS, which has no public way to know. It only
  listens to signals, works out by itself where a track is, and lets go with the window. Players
  are strangers too: their texts are cut, their numbers checked, and their covers are files or
  public HTTPS addresses, never the servers of the user.
- `voice` is what a call needs around the window. The key to talk is heard at the root of the window,
  before the shortcuts, and let go when the window loses the keyboard or closes. In any doubt
  (`voice::talk`) the microphone closes. With the setting on, and only on the settings page or during a
  call where we have not muted ourselves, `voice::everywhere` asks the system for the state of that one
  key: there is no hook, and nothing typed is kept or logged. X11 only answers for the whole keyboard:
  the rest is dropped at once. On Wayland the desktop does it (GlobalShortcuts portal). `voice::awake` puts off the sleep that comes by itself, not that of the
  screen, for as long as there is a call.
- `updates` sleeps between two checks, about a day apart. Without a key in
  `crates/update/keys/app.pub` nothing is asked. Nothing restarts the application during a call.
- `dev` only measures and listens for what is on screen.

### server

axum and SQLite (WAL, one writer, three readers) in one binary; schema in
`src/db/NNN.sql`, applied in order at start and never edited afterwards.

- Events are published while the writer is held: every client sees changes in the
  order they were made, and READY is consistent with what follows.
- Permissions come from an in-memory snapshot of each guild, replaced after each
  change. A hidden channel answers like one that does not exist.
- No timer: ends of mutes, archives and events are worked out when read. Calls are the exception:
  a few single waits (an answer, a resume), none that repeats, and nothing at all without a call.
- `voice` is in memory only: a restart ends the calls. Of private ones (`voice::calls`), only what their
  message says is saved, with who took part written as they come. Places in channels (`voice::states`) change
  while the writer is held, like the rest, and are judged again each time their guild changes. A
  thread waits for the packets (`voice::relay`) and never for a database: the other side writes
  permissions in its table. A second one, asleep while nobody sends video, spreads the pictures over
  time (`voice::video`). `voice::dave` decides on the encryption without network or clock.
  `voice::streams` makes a shared screen a call next to that of its channel.
  `voice::tunnel` is another way to the relay, never another set of rules.
  Locks go from the writer to the hub, the calls, then the relay, never backwards.
- Every action on a guild goes through `Tx::audit` or `Tx::audit_change`, kept 90 days.
- A sensitive action calls `Ctx::require_mfa`. Tickets and proofs are signed, not stored.
- It never requests an address found in a message: no link previews, and embeds of
  webhooks lose their pictures.
- The directory only lists guilds whose owners asked for it (feature `DISCOVERABLE`);
  they are joined like Discord's, with `PUT /guilds/{id}/members/@me`.
- A deleted account becomes a nameless row, for its messages to remain.

## Conventions

- Errors: `thiserror` in libraries whose callers branch on them, `anyhow` elsewhere.
- Comments explain why, in English. User-facing text goes through translations.
- Formatting: `cargo fmt` (see `rustfmt.toml`). `cargo clippy` must be clean.
