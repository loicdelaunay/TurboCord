<div align="center">

<img src="packaging/icon.png" width="112" alt="">

# TurboCord

**A light, native, telemetry-free client compatible with Discord.<br>
Your Discord guilds and your own server, in the same window.**

![Rust](https://img.shields.io/badge/Rust-native-B7410E?logo=rust&logoColor=white)
![Material Design 3](https://img.shields.io/badge/Material_Design-3-6750A4?logo=materialdesign&logoColor=white)
![Systems](https://img.shields.io/badge/Linux_·_Windows_·_macOS-0A5F74)
![Telemetry](https://img.shields.io/badge/telemetry-none-2E7D32)
[![Licence](https://img.shields.io/badge/licence-GPL--3.0-555)](LICENSE)

[Features](#-features) · [Install](#-install) · [Your server](#-host-your-own-server) · [Extensions](#-extensions) · [Themes](#-themes) · [Français](docs/fr/README.md)

<img src="docs/images/overview.webp" width="900" alt="TurboCord in its dark theme: guilds of two servers on the left, tabs at the top, the conversation in the middle, members on the right">

</div>

> [!IMPORTANT]
> **TurboCord is under heavy development: there is nothing to download yet.**
> Features marked 🚧 are waiting for the first published release, those marked 🔭 come later.

## ✨ Features

### 💬 Everything you need to talk
- Guilds, channels, threads, forums, announcements, private messages and groups
- Replies, edits, reactions, polls, files, pinned messages, forwarding and search
- Full formatting: highlighted code, spoilers, quotes, lists, mentions
- Slash commands, bot buttons and menus, quick switcher with <kbd>Ctrl</kbd> <kbd>K</kbd>
- GIFs from several sources: Discord, KLIPY and GIPHY (with your own free key), your favourites and a folder on your computer
- 🔭 Voice channels, then video and screen sharing, on Discord and on your own server ([what is planned](docs/ROADMAP.md))

### 🛠️ Everything you need to run your guilds
- Roles, permissions, channels, categories, emoji, stickers, webhooks, invitations and events
- Moderation: kicks, bans, timeouts and audit log
- Your account: profile, two-factor authentication, connected devices and privacy

### 🌐 Several servers, a single window
- Discord **and** independent servers connected at the same time, in the same guild bar
- A badge shows where each guild comes from, and each action always goes to the right server
- Several accounts at once

### 🗂️ Real tabs
- Open a channel in a new tab with a middle click
- Pin, move, reopen a closed tab, go back: like in a browser

### 🪟 A split view
<img src="docs/images/split-view.webp" alt="Three conversations side by side, on two different servers">

- Drag a tab, a channel or a private message to an edge of the window: the view splits, as in VS Code
- Up to six panes side by side or one above the other, each with its tabs and the message being written
- Conversations of different servers in view at the same time, and still there at the next start

### 🎨 To your taste
- The structure of Discord you already know, with the finish of Material Design 3
- 10 themes included, light and dark
- Four display sizes: **super compact**, **compact**, **normal** and **large**
- A theme editor with live preview, and Material You colours taken from your system or a picture

| Light | Super compact | Large |
|:---:|:---:|:---:|
| <img src="docs/images/light.webp" alt="Light Forest theme, normal size"> | <img src="docs/images/super-compact.webp" alt="Dark Ocean theme, one line per message"> | <img src="docs/images/large.webp" alt="Light Pastel theme, large elements"> |

### 🧩 Extensible
- Extensions in Rust, fast and isolated, that announce the permissions they ask for
- Several lists of extensions: add those of the community, turn them off, or publish yours on GitHub
- Two already written: **Typing everywhere** (who is typing, in every channel) and **Deleted messages**
- Installed, set up and turned on from the application, or from a folder to create yours
- 🚧 Built-in catalogue, and installation from any GitHub repository

### ⚡ Light and discreet
- A native Rust application: no browser inside
- Nothing is drawn again when nothing moves
- **No telemetry**, no TurboCord account, no statistics
- Runs in the background without a window, with notifications
- 🚧 Automatic signed updates, for the application and its extensions

### 🤓 Developer mode
- Live performance, network inspector, raw data of messages and console of the extensions

## 📦 Install

There is no ready-made version yet. They will appear in the [Releases](https://github.com/loicdelaunay/TurboCord/releases).

To try it right now, you need [Rust](https://rustup.rs) and, on Linux, the packages listed in the [development guide](docs/DEVELOPMENT.md):

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord
cargo run --release -p turbocord
```

> [!NOTE]
> TurboCord has only been tried by hand on Linux so far. On Windows and macOS it is compiled and tested automatically, but nobody has used it there yet.

## ⚠️ With your Discord account

TurboCord is neither affiliated with Discord nor endorsed by it. **Discord does not allow third-party clients on user accounts: your account could be suspended.** The application reminds you of it before the first connection.

TurboCord says who it is, automates nothing and gets around no captcha. Your session is kept in the keyring of your system, never in a plain file. Signing in to the real Discord has not been tested yet.

## 🏠 Host your own server

`turbocord-server` is a small compatible server, written in Rust, to install at home or on a VPS:

- a single program and a SQLite database, with no other service to install
- automatic HTTPS
- registration **by invitation**
- roles, permissions, threads, forums, files, search, webhooks, audit log and two-factor authentication

Everything is explained in the [hosting guide](docs/SELF_HOSTING.md).

## 🧩 Extensions

An extension is a single WebAssembly file. It can read neither your session nor your files, and only does what you allowed.

To create yours, follow the [step-by-step guide](docs/CREATE_EXTENSION.md): from an empty folder to a published extension. Everything else is in the [reference](docs/PLUGINS.md).

## 🎨 Themes

A theme is a small text file, and a single colour is enough to begin:

```toml
id = "my-theme"
name = "My theme"
seed = "#7C4DFF"
```

Every option is in the [theme guide](docs/THEMES.md).

## 🛠️ Contribute

The [architecture](docs/ARCHITECTURE.md) and the [development guide](docs/DEVELOPMENT.md) explain how the project is built and how to run it with a demonstration server.

The documentation is in English in `docs`, with one folder for each other language, such as [`docs/fr`](docs/fr/README.md).

TurboCord is free software under the [GPL-3.0](LICENSE) licence. The kit to create extensions is under the [MIT](crates/plugin-sdk/LICENSE) licence.

Discord is a trademark of Discord Inc.
