# Packaging

What turns executables into the files of a release. `.github/workflows/release.yml`
runs all of it; see `docs/RELEASING.md`.

| Path | Purpose |
|---|---|
| `icon.svg` | The icon, original work. `icons.py` makes the other formats |
| `linux/` | Desktop entry, archive and AppImage |
| `macos/` | `Info.plist`, `.app` bundle with an ad hoc signature, what it may ask for (`entitlements.plist`) |
| `THIRD-PARTY.txt` | Licences of the works we include, shipped with the application. To be changed along with the versions it names |
| `windows/` | Archives |
| `try.sh`, `windows/try.ps1` | Start what people download, and look whether a window opens |
| `sign.sh`, `notes.sh` | Signatures and checksums; notes of a version, out of `docs/CHANGELOG.md` |
| `docker/` | Image of the server |

The identifier of the app is `io.github.loicdelaunay.TurboCord`. The window must use
it as its Wayland `app_id` and X11 class, or Linux desktops show no icon.

## Windows executable

The icon and the version belong inside the `.exe`, so `crates/app/build.rs` has to add
them, with `winresource` as a build dependency:

```rust
fn main() {
    println!("cargo::rerun-if-changed=../../packaging/icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../packaging/icon.ico");
        resource.set("ProductName", "TurboCord");
        resource.compile().expect("cannot compile the Windows resources");
    }
}
```

`#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]` at
the top of `crates/app/src/main.rs` keeps a console from opening with the window.

The runtime of Microsoft's compiler is inside the program (`.cargo/config.toml`), since a new
computer does not have it.

## Linux libraries

The program needs glibc 2.35 (Ubuntu 22.04, Debian 12, Fedora 36 or newer), libxcb,
libxkbcommon and libxkbcommon-x11, and a Vulkan or OpenGL driver. Desktop systems have
them. They are not in the AppImage.

Without a graphics card, Mesa draws in software. Under X11, the version of Ubuntu 22.04 (Mesa 23.2)
then shows a black window: it sends pictures of 24 bits, and the X server refuses them (`BadMatch`)
since windows of GPUI have 32, for transparency. OpenGL does no better there. Mesa 25.2 sends the
right ones; the versions between them, and Wayland, were not tried. Hence `release.yml` builds on
Ubuntu 22.04 and starts the result on 24.04.

Sound needs nothing at start: the application speaks to PulseAudio or PipeWire by itself, and only
looks for ALSA (`libasound.so.2`) when neither answers. Without any of them, calls say that
there is no device.

Pictures need nothing at start either: `libpipewire-0.3.so.0` is looked for when a screen is shared
under Wayland, `libva.so.2` and NVIDIA's libraries when a codec is.

## What some systems lack

Windows without Media Foundation (editions N) and macOS before 14 start the application and cannot
share, or share less. `crates/app/build.rs` tells the linker so, and `macos/package.sh` checks that
no recent framework is asked for at start.
