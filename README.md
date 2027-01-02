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

[Features](#-features) · [Comparison](#-how-it-compares) · [Install](#-install) · [Your server](#-host-your-own-server) · [Extensions](#-extensions) · [Themes](#-themes) · [Français](docs/fr/README.md)

<img src="docs/images/overview.webp" width="900" alt="TurboCord in its dark theme: guilds of two servers on the left, tabs at the top, the conversation in the middle, members on the right">

</div>

> [!IMPORTANT]
> **TurboCord is under heavy development: there is nothing to download yet.**
> Features marked 🚧 are waiting for the first published release.

## ✨ Features

### 💬 Everything you need to talk
- Guilds, channels, threads, forums, announcements, private messages and groups
- Replies, edits, reactions, polls, files, pinned messages, forwarding and search
- Full formatting: highlighted code, spoilers, quotes, lists, mentions
- Slash commands, bot buttons and menus
- **Search everything** with <kbd>Shift</kbd> <kbd>Shift</kbd>: places, people, messages, settings and actions
- GIFs from several sources: Discord, KLIPY and GIPHY (with your own free key), your favourites and a folder on your computer

### 🎁 Built in, each with its own switch
<img src="docs/images/translator.webp" alt="Messages in German, French and Spanish with their English translation below, and the media controls above the name">

- **Local translator**, 21 languages: messages and what you write, translated on your computer. You only download the languages you want, and everything can be translated as it comes
- **Voice messages in words**, in about 70 languages, recognised on your computer and translated if you want
- **Notes of a call**: what one person says, or a whole channel with who comes and goes, read again as a conversation. Only text is kept, and a sign reminds you that it is running
- **Gallery** of all the pictures of a conversation, with sharp zoom, copy, download and reverse image search in your browser
- **Files that are too large** made lighter before they leave: pictures, sounds and videos, on your computer
- **Long texts** cut cleanly into several messages, code blocks included
- **Hidden typing**, and **everything read** in one click, on all your servers at once
- **Media controls** above your name for what plays on your computer (Linux and Windows)
- Emoji you cannot use without Nitro are hidden from the picker

### 🛠️ Everything you need to run your guilds
- Roles, permissions, channels, categories, emoji, stickers, webhooks, invitations and events
- Moderation: kicks, bans, timeouts and audit log
- Your account: profile, two-factor authentication, connected devices and privacy

### 🌐 Several servers, a single window
- Discord **and** independent servers connected at the same time, in the same guild bar
- A badge shows where each guild comes from, and each action always goes to the right server
- Several accounts at once

### 🎙️ Voice channels and calls
<img src="docs/images/voice.webp" alt="A voice channel with five people, a green ring around those who talk, and the timer of the call above the name">

- One click to join. A green ring shows who talks, and a timer how long you have been there
- Encrypted from end to end: not even your own server can listen
- Push to talk, noise and echo removed, a volume for each person up to 400 %
- The call goes on when you close the window. On your own server, it also finds its way where a network blocks voice
- Private and group calls that ring, with a notification to answer them when the window is closed

### 📺 Screens and cameras
<img src="docs/images/stream.webp" alt="A call where somebody shares their screen, with the cameras of the others below, beside a text channel">

- Share a screen or a single window, with its sound if you want: never the voices of the call
- Watch one or several screens in a pane, beside your conversations, in the whole window or full screen
- Cameras in a voice channel as in a private call
- What you do not look at is neither received nor decoded, and each video is decoded in a process of its own, without rights
- You always see that you are sharing, and stop in one click, even with the window closed

⚠️ Voice, calls and video were tried between accounts of our own server, on Linux, with invented pictures and sounds. On Discord, a voice channel was joined from Windows; **private calls, sharing and cameras have not been tried there yet**, nor anything on macOS or with a real camera.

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
- One already written: **Typing everywhere** (who is typing, in every channel)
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

## 📊 How it compares

Discord's own two clients, and the five community clients written in Rust that people follow most on GitHub. ✅ there · ⚠️ partial or done differently · ❌ missing · ? not established

| Feature | **TurboCord** | [Discord](https://discord.com) | [Discord Phoenix](https://support.discord.com/hc/en-us/articles/45653406599575) | [Dorion](https://github.com/SpikeHD/Dorion) | [Serein](https://github.com/ViceVerse-cz/Serein) | [Concord](https://github.com/chojs23/concord) | [RustCord](https://github.com/VRonGitHub/RustCord) | [Yapfast](https://github.com/yapfast/yapfast) |
|---|:-:|:-:|:-:|:-:|:-:|:-:|:-:|:-:|
| Text chat, files | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Voice and calls | ⚠️ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Video, screen sharing | ⚠️ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| Threads, forums | ✅ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| Search | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Bot commands, buttons | ✅ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| Roles, moderation | ✅ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| Accounts at once | ✅ | ⚠️ | ✅ | ⚠️ | ⚠️ | ❌ | ⚠️ | ⚠️ |
| Non-Discord servers | ✅ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ✅ |
| Own server supplied | ✅ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |
| Tabs | ✅ | ⚠️ | ⚠️ | ⚠️ | ❌ | ❌ | ❌ | ⚠️ |
| Split view | ✅ | ⚠️ | ⚠️ | ⚠️ | ⚠️ | ❌ | ⚠️ | ⚠️ |
| Extensions | ✅ | ❌ | ❌ | ✅ | ✅ | ❌ | ✅ | ✅ |
| Isolated extensions | ✅ | – | – | ❌ | ✅ | – | ⚠️ | ✅ |
| Custom themes | ✅ | ⚠️ | ⚠️ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Compact mode | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | ✅ | ✅ |
| Languages | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | ✅ | ✅ |
| Background alerts | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | ⚠️ | ✅ |
| Automatic updates | ❌ | ✅ | ✅ | ⚠️ | ⚠️ | ⚠️ | ✅ | ⚠️ |
| Developer tools | ✅ | ⚠️ | ⚠️ | ✅ | ⚠️ | ⚠️ | ✅ | ⚠️ |
| No telemetry | ✅ | ❌ | ❌ | ⚠️ | ✅ | ✅ | ✅ | ✅ |
| Open source | ✅ | ❌ | ❌ | ✅ | ✅ | ✅ | ⚠️ | ✅ |
| Official client | ❌ | ✅ | ✅ | ❌ | ❌ | ❌ | ❌ | ❌ |

⚠️ for our voice and our video: channels, private calls, cameras and shared screens work, tried on `turbocord-server`; on Discord, only a voice channel was.

### Performance

| Client | Memory at rest | Processor at rest | Start, until… | Download |
|---|---|---|---|---|
| **TurboCord** | 218 MB, of which 63 of its own | 0.4–0.6 % of a core | 0.2 s, window | none yet (program: 56 MB) |
| Discord | 400 MB to 2 GB | 1.1–1.9 % | about 5 s, interface | 165 MB |
| Discord Phoenix | 58–290 MB | 0.1–0.3 % | under 1 s, window | 231 MB |
| Dorion | about 370 MB | ? | ? | 5–12 MB, 98–137 on Linux |
| Serein | 73–127 MB, without an account | 0–1.5 % | ? | 52–66 MB |
| Concord | 20–40 MB | ? | ? | 7–13 MB |
| RustCord | 50–250 MB | 0.2–1 % of a core | 0.35 s, account | 32–83 MB |
| Yapfast | 30 MB of its own | about 0.36 % of a core | 0.22 s, saved messages | 42–55 MB |

> [!NOTE]
> **These figures cannot be ranked.** Each was published by someone else, on another machine, with another method: ours come from Linux with software rendering, against a test server.

As of 28 December 2026, from public code, releases and articles: none of the other programs was run. For TurboCord, ✅ means that it is in the code, since nothing is published yet. Part of the marks of Discord Phoenix, in early access, come from notes by third parties. What each ⚠️ stands for, who measured what and every source are in [the full comparison](docs/COMPARISON.md). Found a mistake? [Open an issue](https://github.com/loicdelaunay/TurboCord/issues) and it will be corrected.

## 📦 Install

The first version is being prepared: it will appear in the [Releases](https://github.com/loicdelaunay/TurboCord/releases), and there is nothing there before.

| System | File | First start |
|---|---|---|
| **Windows** 10, 11 | `TurboCord-…-windows-x86_64.zip` | Extract it, start `turbocord.exe`. If Windows warns: **More info**, **Run anyway** |
| **macOS**, Apple chip | `TurboCord-…-macos-aarch64.zip` | After the refusal: **System Settings › Privacy & Security › Open Anyway** |
| **macOS**, Intel | `TurboCord-…-macos-x86_64.zip` | The same |
| **Linux** | `TurboCord-…-linux-x86_64.AppImage` | Make it executable, then start it. Ubuntu 22.04, Debian 12, Fedora 36 or newer |

The warnings come from certificates that Microsoft and Apple sell, and that this project does not have. What each version changes is in the [changelog](docs/CHANGELOG.md).

To build it yourself, you need [Rust](https://rustup.rs) and, on Linux, the packages listed in the [development guide](docs/DEVELOPMENT.md):

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord
cargo run --release -p turbocord
```

> [!NOTE]
> TurboCord has been used by hand on Linux, and a little on Windows. On macOS it is compiled and tested automatically, but nobody has used it there yet.

## ⚠️ With your Discord account

TurboCord is neither affiliated with Discord nor endorsed by it. **Discord does not allow third-party clients on user accounts: your account could be suspended.** The application reminds you of it before the first connection.

TurboCord says who it is, automates nothing and gets around no captcha. Your session is kept in the keyring of your system, never in a plain file. Signing in to the real Discord and joining a voice channel there work, as first tried on Windows; the rest of it has been used very little.

## 🏠 Host your own server

`turbocord-server` is a small compatible server, written in Rust, to install at home or on a VPS:

- a single program and a SQLite database, with no other service to install
- automatic HTTPS
- registration **by invitation**
- voice channels, private calls, cameras and shared screens, which it only passes on, encrypted, also where a network blocks UDP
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

The [architecture](docs/ARCHITECTURE.md) and the [development guide](docs/DEVELOPMENT.md) explain how the project is built and how to run it with a demonstration server. How calls and video work is in [a document of its own](docs/VOICE.md).

The documentation is in English in `docs`, with one folder for each other language, such as [`docs/fr`](docs/fr/README.md).

TurboCord is free software under the [GPL-3.0](LICENSE) licence. The kit to create extensions is under the [MIT](crates/plugin-sdk/LICENSE) licence.

Discord is a trademark of Discord Inc.
