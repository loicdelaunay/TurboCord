# Development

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
compilers.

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

**Emoji.** `crates/ui/assets/emoji.tsv` holds names, keywords and shortcodes in
English and French, from the npm package `emojibase-data` (MIT):

```sh
npm pack emojibase-data && tar xzf emojibase-data-*.tgz
python3 -I crates/ui/scripts/emoji.py package > crates/ui/assets/emoji.tsv
```
