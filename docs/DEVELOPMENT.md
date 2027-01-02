# Development

[Français](fr/DEVELOPMENT.md)

Rust 1.100 or later (`rust-version` in `Cargo.toml`). Everything builds with
`cargo`; there is no other build tool.

```sh
cargo build                       # the application and the server
cargo test -p turbocord-model     # one crate; the headless ones build in seconds
cargo clippy --workspace --all-targets
cargo fmt
```

The first build of anything that depends on `turbocord-ui` compiles GPUI and takes
several minutes (a quarter of an hour on two cores); later ones take a few seconds.

## System packages (Linux)

Debian and Ubuntu, for building:

```sh
sudo apt install pkg-config clang cmake libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libx11-dev libx11-xcb-dev libxcb-xkb-dev \
  libfontconfig-dev libfreetype-dev libasound2-dev
```

This list works but may hold more than the strict minimum. To run, a machine needs
Vulkan or OpenGL drivers (`mesa-vulkan-drivers`) and, for emoji in colour, an emoji
font (`fonts-noto-color-emoji`). Windows and macOS need nothing besides their usual
compilers. The sound of calls compiles `libopus` with `cmake` on the three systems, and needs no
library of the system, neither to be built nor to start.

## The application with a demo server

`crates/app/examples/demo.rs` starts a server on the loopback and fills it: seven
people, guilds, roles, a forum, threads, files, a poll, private messages. Seeding
takes a minute or two, because the server limits how fast people write. Give it a
folder to keep it for the next time.

```sh
cargo build -p turbocord --bin turbocord --example demo
target/debug/examples/demo serve 3180 "Demo" /tmp/demo-a      # loic, amelie, omar… password: turbocord
target/debug/examples/demo serve 3190 "Chez Kenji" /tmp/demo-b

target/debug/examples/demo say 3180 omar general "Hello"      # someone else writes
target/debug/examples/demo type 3180 omar general             # or is typing
target/debug/examples/demo talk 3180 lounge amelie omar kenji # people talking in turn, until Ctrl+C
target/debug/examples/demo call 3180 amelie                   # calls loic, until Ctrl+C; `call 3180 kenji group` for a group
target/debug/examples/demo answer 3180 amelie                 # answers whoever calls her, after four seconds
target/debug/examples/demo talk 3180 lounge amelie:screen zoe:camera # someone shares a screen, another one has a camera
target/debug/examples/demo bots 3200                          # applications, see below
target/debug/examples/demo live 3210 3180 table                # the soundboard and a stage, see below
```

TurboCord Server has no bots, so `demo bots` pretends to be a server that has some:
buttons, menus, forms, layouts, slash commands and stickers, each answering with what
it received. It holds everything in memory and only knows the routes this needs:
editing a message there fails, for instance. It also stands for KLIPY and GIPHY when
`TURBOCORD_DEV_GIFS=http://127.0.0.1:3200` is set, with any text as the key.

`demo live` stands in front of the server of another port and adds what only Discord has: a soundboard,
and stages, which are the voice channels named at the end. Calls are real; log in there and give its port to
`talk`. The tests of calls use the same file, `crates/core/tests/calls/pretend.rs`.

`demo talk` puts people in a voice channel (`lounge`, `table`, which takes three people, or `closed`),
each with an invented voice: the rings, the page and the encryption can be seen without any sound
device. To talk oneself without a microphone, start the application with
`TURBOCORD_DEV_MICROPHONE=140`, the pitch of the voice in hertz; `0` is a computer without one.

In `talk`, `call` and `answer`, a name followed by `:screen`, `:camera` or both shows something that moves:
charts, and somebody drawn with a few shapes, encoded for real by OpenH264 made from its source. To have a
camera without one, `TURBOCORD_DEV_CAMERA="Notes"` films the window of that title (debug builds only). The
application itself needs a codec, as everywhere: it offers to download that of Cisco, or takes it from
`codecs/` in its data directory. Two windows need two X displays (`SCREEN`), and one shares what is on its own.
Tell `demo serve` a folder to be able to restart it during a call.

Build both at once, as above: the example turns on features of GPUI meant for tests,
and building the application alone afterwards compiles everything a second time.

An application that was killed instead of closed stays in its call for a minute and a half: whoever
calls meanwhile joins that call, and nothing rings.

`scripts/try-app.sh` runs the application there, in a virtual screen and already
logged in:

```sh
scripts/try-app.sh start 3180 3190                 # one account on each server
scripts/try-app.sh do mousemove 100 414 click 1    # any xdotool command
scripts/try-app.sh shot history.png
scripts/try-app.sh stop
```

| Variable | Meaning |
|---|---|
| `PERSON` | who logs in, `loic` by default |
| `SIZE` | `1280x800` by default; `420x800` shows the drawers |
| `SETTINGS` | lines of the `[settings]` of `config.toml`, such as `density = "compact"` |
| `LANGUAGE` | `fr_FR.UTF-8` for French |
| `SCREEN` | number of the X display, `97` by default: use another one for a second person |

It relies on `TURBOCORD_DEV_LOGIN`, which only exists in debug builds and refuses
official Discord; `TURBOCORD_DEV_GIFS` only exists there too, and so do `TURBOCORD_DEV_MICROPHONE`
`TURBOCORD_DEV_PICTURE`, the picture chosen when the system has no file chooser, and `TURBOCORD_DEV_PASTE`, the files
that Ctrl+V attaches. `TURBOCORD_DATA_DIR`
moves the data folder, and `TURBOCORD_LOG` (`info`, `turbocord_core=debug`) says more
in the terminal; the network libraries stay quiet whatever it says, since they would
write tokens.

## Updates and extensions without GitHub

A debug build can be told to take a server of this computer for GitHub, which allows
trying installations and updates from end to end, with keys made for the occasion:

| Variable | Meaning |
|---|---|
| `TURBOCORD_GITHUB` | `127.0.0.1:8443`: where `github.com` and `raw.githubusercontent.com` lead |
| `TURBOCORD_UPDATE_KEY` | public key to trust for the application, which then replaces the program running |
| `SSL_CERT_FILE` | the authorities to trust, including the one of that server |

The server answers over HTTPS under both names, with the files listed in
[the page on releases](RELEASING.md#what-it-publishes), at the same paths as GitHub.
Release builds ignore these variables.

An extension under development needs none of this: turn the developer mode on and load its
folder from **Settings › Extensions** or from the console (Ctrl+Shift+I).

## What goes on without a window

Closing the window gives back everything that was there to draw it, down to the connection
to the display; the core goes on. Anything that must work then belongs in `background`,
`plugins` or `updates`, never in a view. `shared::with_window` does nothing meanwhile, and
`shell::window::show` brings the window back. `turbocord --hidden` starts this way.

On Linux the icon and the notifications go through D-Bus. `dbus-run-session` gives a bus to
try them on; `dunst` shows notifications without any desktop. So do the media controls: on the
same bus, `cargo run -p turbocord --example fake_player -- Name Title Artist 240` stands for a
player, and says which orders it receives. Their tests start a `dbus-daemon` of their own.

## Where things are in the application

| To add | Do |
|---|---|
| A page of settings | a file in `crates/app/src/settings`, a variant of `Page` |
| A page about a guild or a channel | a file in `manage/guild` or `manage/channel`, a variant of their `Page` with the permission it needs |
| Fields saved together | `manage::draft`: the bar of unsaved changes, and leaving the page asks first |
| An action that may want the second factor | `manage::factor::act`, or `Form::account` |
| A context menu | a file in `menus` with a function `open` |
| A question with a few fields | `dialogs::form::Form`, in a file of `dialogs` |
| A pop-up next to a button | a view in a file of `popups`, given to `overlay::popup` |
| A view over the whole window | `overlay::dialog` when it draws a Material dialog, else `overlay::cover` |
| Something about a call | `calls`; what shows someone who talks is a view of its own, never its parent |
| A view that follows the state | `bridge::follow`, and test the batch before `cx.notify()` |
| An action on the server | `shared::act`, which tells the user when it fails |
| A text | `i18n`, in the file of its area, in both languages side by side |
| A shortcut | an action in `keys.rs`, handled in `shell/mod.rs` |
| Something extensions are told | `plugins/hooks.rs` |
| Something extensions show | `plugins/shown.rs`, drawn with `turbocord_ui::ornament` |
| A developer tool | a file in `dev`, a variant of its `Tab` |
| A language of the translator | `LANGUAGES` in `crates/translate/scripts/packs.py`, then run it; `detect.rs` and `i18n/languages.rs` |
| A colour or a size of themes | `turbocord-theme`, then `look.rs` and `settings/look/editor.rs` |

What needs a window can be tested without a screen: `testing::window` opens one, with an
empty core and the overlays, for a `#[gpui_kit::test]`.

Two rules avoid most surprises: never call the core again from inside `core.read`, and
never use `with_shell` or `with_composer_of` from a listener of that same view.

## The component gallery

`crates/ui/examples/gallery` shows every component with made-up content and never
uses the network. It is the place to look at a change to `turbocord-ui`:

```sh
cargo run -p turbocord-ui --example gallery
```

| Variable | Values |
|---|---|
| `GALLERY_PAGE` | `chat` (default), `pieces`, `picker`, `menu`, `dialog`, `sheet`, `drawer`, `settings`, `states`, `developer` |
| `GALLERY_DENSITY` | `super_compact`, `compact`, `normal` (default), `large` |
| `GALLERY_LIGHT` | `1` for the light theme |
| `GALLERY_SEED` | seed colour, such as `386A20` |
| `GALLERY_LANG` | `fr` for French |
| `GALLERY_STATS` | `1` prints, every five seconds, how many frames were drawn and what the image cache holds |

The settings page (the gear next to the name) changes theme, density and language live.

## Without a screen

GPUI runs in a virtual X server with Mesa's software renderer (lavapipe), which is
enough to check layout, colours and interactions:

```sh
sudo apt install xvfb mesa-vulkan-drivers xdotool imagemagick fonts-roboto \
  fonts-noto-color-emoji

Xvfb :99 -screen 0 1280x800x24 &
export DISPLAY=:99; unset WAYLAND_DISPLAY
GALLERY_DENSITY=compact target/debug/examples/gallery &
sleep 5
xdotool search --name TurboCord windowmove 0 0
xdotool mousemove 640 400 click 4          # wheel up
import -window root compact.png
```

- Without a window manager no window has the focus: `xdotool search --name TurboCord
  windowfocus` gives it, which animated images need in order to move.
- `windowsize 1280 2000`, with an equally tall screen, shows a whole conversation.
- `libEGL warning: DRI3 error` is expected.

Look at every density, light and dark, after changing a component: sizes come from
`Metrics`, colours from Material roles, and neither may be written in a component.

## Idle must stay idle

With `GALLERY_STATS=1` and nothing moving, the number of frames must not change. A
component that keeps asking for frames, or a timer that comes back, shows there. The
process itself then uses about 0.4 % of a core on X11, where GPUI polls the display,
and next to nothing on Wayland. Animated images redraw the window at their own pace,
only while they are visible and the window has the focus.

## Weight

Measured on Linux with the release profile, one account on `turbocord-server`, X11 and
Mesa's software renderer, which alone maps about 100 MB of shared libraries:

| | Resident | Of its own (`RssAnon`) | Processor |
|---|---|---|---|
| Window open, idle | 218 MB | 63 MB | 0.4-0.6 % of a core |
| Window closed | 123 MB | 23 MB | none measured in 20 s |
| Started with `--hidden` | 31 MB | 4 MB | 10 ms in 40 s |

The window appears about 0.2 s after the start, or after a click on the icon. The program
is 56 MB (17 MB once compressed with `xz`), of which about 5 MB are the engine of the
extensions. A real graphics card was never measured, and the last two lines were not measured
again since there are calls.

The allocator stays the one of the system, which gives its free pages back when the window
closes (`malloc_trim`). Preloaded in its place, without an equivalent call, mimalloc and
jemalloc used 64 to 66 MB with the window open and kept 59 to 61 MB once it was closed.

## Sound without a sound card

The tests of `turbocord-audio` invent their devices. To try the real ones, PulseAudio or PipeWire can
play into nothing, and one of these silent speakers can serve as a microphone:

```sh
export XDG_RUNTIME_DIR=$(mktemp -d)
pulseaudio -n --exit-idle-time=-1 -L module-native-protocol-unix -L "module-null-sink sink_name=speakers" \
  -L "module-null-sink sink_name=mouth" -L "module-remap-source source_name=microphone master=mouth.monitor" &
pactl set-default-sink speakers; pactl set-default-source microphone

paplay -d mouth voice.wav &                                          # someone speaks
cargo run --release -p turbocord-audio --example talk -- 10 people=3  # hears oneself three times, and what it costs
cargo run --release -p turbocord-audio --example talk -- 10 in=voice.wav out=result.wav   # with files alone
```

`cargo test -p turbocord-core --test calls` runs whole calls between several applications and the real
server, in the time they take; those of `calls::shows` share screens and cameras, whose pictures tell their
number. One of its tests, ignored, joins a call with something else: a bot, or
another client.

`scripts/try-network.py`, as root, runs that same test between network namespaces: one computer behind
a NAT, the other on a line that delays, loses packets, or blocks UDP from the start or midway. It
needs `iproute2`, `iptables`, `ethtool` and `curl`, and touches nothing outside its namespaces.

`cargo test -p turbocord-server --test server video` has our client and server carry screens and
cameras, on lines that lose, delay and narrow. No picture is decoded: some are those of
`crates/server/tests/data/clip.h264`, 60 pictures of a fractal encoded for this. Two of these tests are ignored:
`measure_ten_viewers` gives the cost of the server, best built for release (`SERVER_PROGRAM`), and
`another_implementation_shares_and_watches` starts the program named by `OTHER_CLIENT`, another client
to share with and to watch. It was tried with a script around `dave.py`, thus Discord's own library.

`cargo test --release -p turbocord-audio costs -- --ignored --nocapture` gives the cost of each step.
Release builds matter here: see the levels of optimisation in [VOICE.md](VOICE.md#budget).

## Pictures without a screen or a graphics card

`cargo test -p turbocord-video --test video` sends real pictures through a real codec and the process
that decodes. It starts an `Xvfb`, a `pipewire` and a `dbus-daemon` of its own, and says when it leaves
tests out for lack of one. OpenH264 is compiled from its source for that, with a C++ compiler; `nasm`
makes it faster, and is not needed.

To see what a computer can do, and what it costs, with the codec of the system or Cisco's:

```sh
cargo run --release -p turbocord-video --example share                             # what there is to share
cargo run --release -p turbocord-video --example share -- 10 screen height=1080 codec=folder still=last.ppm
```

`folder` holds Cisco's file once unpacked, under the name that `crates/video/src/openh264.rs` gives it.

The two pictures on which a decoder tries itself, `crates/video/src/watch/*.h264`, are written by
`cargo test -p turbocord-video --lib -- --ignored make_the_samples`.

## Generated files

**Icons.** `crates/ui/assets/icons/*.svg` come from Material Symbols Rounded
(Apache-2.0). To add one, add a line to the list in `crates/ui/src/icons.rs` with its
name at <https://fonts.google.com/icons>, whether it is filled (`1`) or not (`0`) and
a file name, then run

```sh
cargo run -p turbocord-ui --example export_icons --features export-icons
```

which rewrites the whole directory. The feature embeds the 15 MB font in the example
only. An icon that the Material kit uses by itself and that is missing from the list
draws nothing; a test checks the ones it names.

**Fonts.** `crates/ui/assets/fonts` comes from the npm packages `@fontsource/<font>`, each unpacked in
`x/<font>/package`, and is written by `crates/ui/scripts/fonts.py . crates/ui/assets/fonts`, which needs
`fonttools` and `brotli`. A font that reserves its name cannot be reduced: it stays out.

**Translator.** `crates/translate/engine.wasm` is built from `crates/translate/engine` with
`crates/translate/engine/build.sh` (it needs the target `wasm32-unknown-unknown`); a test fails
when it was forgotten. `packs.tsv` is written by `scripts/packs.py`, which downloads every
model once to take its hash. To see what the translator says and costs:

```sh
echo "Salut, ça va ?" | cargo run --release -p turbocord-translate --example measure -- /tmp/packs fr en
```

**Transcription.** `vendor/tinyasr` is a copy of the sources at the commit that its README names; `packs.tsv` lists
the models of that same commit. To hear a file, then somebody who says it in a call of the demo:

```sh
cargo run --release -p turbocord-speech --example hear -- /tmp/models words.wav fr en
cargo run -p turbocord --example demo -- talk 3080 lounge omar:say=words.wav   # 16 kHz, one channel
```

**Emoji.** `crates/ui/assets/emoji.tsv` holds names, keywords and shortcodes in
English and French, from the npm package `emojibase-data` (MIT):

```sh
npm pack emojibase-data && tar xzf emojibase-data-*.tgz
python3 -I crates/ui/scripts/emoji.py package > crates/ui/assets/emoji.tsv
```
