# Comparison with other clients

[Français](fr/COMPARISON.md)

This page gives the detail behind the table of the [README](../README.md): Discord's own two clients, and the five community clients written in Rust that people follow most on GitHub.

**How it was made.** State on 28 December 2026, from public code, releases, help pages and articles. None of the other programs was installed or run. A check means present in a published version, nightly builds included. For TurboCord it means present in the code: nothing is published yet, and signing in to the real Discord has not been tested. A promise in a README does not count, neither for the others nor for us.

**Worth knowing.** Dorion is a shell in Rust around the web application of Discord, not a rewrite. The code of RustCord can be read, but its licence only allows noncommercial use. Discord Phoenix is the official client in early access, not the unofficial project of a similar name. The cells marked \* were deduced from notes by third parties, or could not be confirmed.

Found a mistake? [Open an issue](https://github.com/loicdelaunay/TurboCord/issues): it will be corrected.

## Features

✅ there · ⚠️ partial or done differently · ❌ missing · – does not apply

| Feature | **TurboCord** | [Discord](https://discord.com) | [Discord Phoenix](https://support.discord.com/hc/en-us/articles/45653406599575) | [Dorion](https://github.com/SpikeHD/Dorion) | [Serein](https://github.com/ViceVerse-cz/Serein) | [Concord](https://github.com/chojs23/concord) | [RustCord](https://github.com/VRonGitHub/RustCord) | [Yapfast](https://github.com/yapfast/yapfast) |
|---|---|---|---|---|---|---|---|---|
| Text chat, files | ✅ | ✅ | ✅ | ✅ Discord's web app | ✅ | ✅ Images depend on the terminal | ✅ | ✅ |
| Voice and calls | ⚠️ Channels and calls, tried on turbocord-server only | ✅ | ✅ | ✅ | ✅ Channels and calls | ✅ Channels and calls; microphone to be enabled | ✅ Channels and calls | ✅ Channels and calls |
| Video, screen sharing | ⚠️ Camera and screen with its sound, tried on turbocord-server only and on Linux only | ✅ | ✅ Android screen sharing was broken at launch \* | ✅ Not established on macOS \* | ✅ Camera and screen; Linux capture unverified, say its authors | ⚠️ Screen sharing, sent and watched (with mpv); no camera | ✅ Camera and screen; camera experimental on macOS | ✅ Camera and screen |
| Threads, forums | ✅ | ✅ | ✅ \* | ✅ Discord's web app | ✅ | ⚠️ Reads and manages them, creates forum posts; cannot start a thread in a text channel | ✅ | ✅ |
| Search | ✅ | ✅ | ✅ | ✅ Discord's web app | ✅ With filters | ✅ With filters | ✅ With filters | ✅ With filters |
| Bot commands, buttons | ✅ Tried on a simulated server only | ✅ | ✅ \* | ✅ Discord's web app | ✅ | ⚠️ Commands work; buttons and menus are only shown | ✅ | ✅ |
| Roles, moderation | ✅ | ✅ | ✅ \* | ✅ Discord's web app | ✅ | ⚠️ Moderation in voice only; no roles, bans or audit log | ✅ | ✅ |
| Accounts at once | ✅ | ⚠️ Switches between up to 5, one connected at a time | ✅ | ⚠️ One per window; several windows with separate profiles (option) \* | ⚠️ Switches between them, one connected at a time | ❌ One account | ⚠️ Switches between them, one connected at a time | ⚠️ Switches between them, one connected at a time |
| Non-Discord servers | ✅ Those of turbocord-server | ❌ Discord only | ❌ Discord only | ❌ Discord only | ❌ Discord only | ❌ Discord only | ❌ Discord only | ✅ Matrix, in builds from source |
| Own server supplied | ✅ turbocord-server; no bots yet | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |
| Tabs | ✅ | ⚠️ Experiment, not open to everyone | ⚠️ Same experiment, not open to everyone | ⚠️ Through Equicord, an optional mod it offers | ❌ | ❌ | ❌ | ⚠️ Through a plugin (nightly builds) |
| Split view | ✅ Up to 6 panes | ⚠️ Only a thread or forum post beside its channel | ⚠️ Only a thread or forum post beside its channel \* | ⚠️ A thread beside its channel; any channel through Equicord, an optional mod it offers | ⚠️ Only a thread or a voice channel's chat beside | ❌ | ⚠️ Only a thread or forum post beside its channel | ⚠️ A thread or post beside its channel; any channel through a plugin (nightly builds) |
| Extensions | ✅ WebAssembly; two written so far, no catalogue yet | ❌ Client modifications not allowed | ❌ Client modifications not allowed | ✅ JavaScript: Shelter, and Vencord or Equicord as an option | ✅ WebAssembly, with a catalogue | ❌ | ✅ More than 90 built in; outside ones (WebAssembly) only rewrite the text you send | ✅ JavaScript, with a catalogue (nightly builds) |
| Isolated extensions | ✅ | – | – | ❌ They run inside Discord's page | ✅ | – | ⚠️ Outside ones isolated, without permissions to choose; the others are part of the program | ✅ Nightly builds |
| Custom themes | ✅ 10 built in and an editor | ⚠️ Own colours and gradients, with Nitro | ⚠️ Nitro colour themes \* | ✅ CSS, BetterDiscord ones included | ✅ Editor and catalogue | ✅ A text file: colours, borders, icons | ✅ Editor; Vencord and BetterDiscord themes | ✅ 21 built in, editor and catalogue |
| Compact mode | ✅ Super compact, compact, normal, large | ✅ Compact, Default, Spacious; compact messages | ✅ Default and compact messages \* | ✅ Default and compact messages \* | ✅ Normal and compact messages | ❌ | ✅ Compact, Default, Spacious; compact messages | ✅ Default and compact messages |
| Languages | ✅ English, French | ✅ About 30 | ✅ Number not verified \* | ✅ Discord's; its own settings in 8 | ✅ 15 | ❌ English only | ✅ 32 | ✅ 19 (nightly builds); English only in 0.5.1 |
| Background alerts | ✅ Tried on Linux only | ✅ | ✅ \* | ✅ Option, off by default | ✅ | ❌ Only while it runs in a terminal | ⚠️ Not on macOS yet | ✅ |
| Automatic updates | ❌ Written (signed), waiting for the first release | ✅ Automatic; signature check not established | ✅ Automatic; signature check not established | ⚠️ Off by default (notice only); Windows and macOS; no signature check | ⚠️ In the application, off by default; checksum everywhere, signature on macOS | ⚠️ Notice only | ✅ Signed, on by default; not for AppImage, Flatpak or packages | ⚠️ Signed; off by default, installed on a click |
| Developer tools | ✅ Network inspector, performance, raw data, extension console | ⚠️ Developer Mode copies IDs; web console only in test versions | ⚠️ Developer Mode copies IDs; other tools for Discord staff \* | ✅ Those of the browser engine | ⚠️ Copies IDs; diagnostic log; raw message through a plugin | ⚠️ Copies IDs; diagnostics panel with logs | ✅ Process viewer; request log (experimental) | ⚠️ Developer Mode and logs; plugin tools (nightly builds) |
| No telemetry | ✅ | ❌ Sends usage data | ❌ Sends usage data | ⚠️ None of its own found; Discord's app runs inside, its tracking calls are blocked \* | ✅ | ✅ None found in the code | ✅ | ✅ |
| Open source | ✅ GPL-3.0 | ❌ Proprietary | ❌ Proprietary | ✅ GPL-3.0 | ✅ MIT or Apache-2.0 | ✅ GPL-3.0 | ⚠️ Source available, noncommercial use only (PolyForm) | ✅ GPL-3.0 |
| Official client | ❌ Unofficial client; signing in to the real Discord works, little used yet | ✅ Official client | ✅ Official client, early access for Nitro | ❌ Unofficial client | ❌ Unofficial client | ❌ Unofficial client | ❌ Unofficial client | ❌ Unofficial client |

## Performance

**Do not rank these figures.** They were published by different people, on different machines, with different methods: resident memory or only what belongs to the program, a real account or a test server, the whole processor or a single core. "Start" does not stop at the same moment either.

|  | **TurboCord** | [Discord](https://discord.com) | [Discord Phoenix](https://support.discord.com/hc/en-us/articles/45653406599575) | [Dorion](https://github.com/SpikeHD/Dorion) | [Serein](https://github.com/ViceVerse-cz/Serein) | [Concord](https://github.com/chojs23/concord) | [RustCord](https://github.com/VRonGitHub/RustCord) | [Yapfast](https://github.com/yapfast/yapfast) |
|---|---|---|---|---|---|---|---|---|
| Built with | Rust, GPUI; no browser engine | Electron (bundles Chromium) | Rust, GPUI; web view only for embeds and Activities (on Linux it ships Chromium for that) | Tauri (Rust) around Discord's web app; WebView2 on Windows, WebKit on macOS, Chromium on Linux | Rust, egui; system web view only for login and verification | Rust, ratatui (terminal); no browser engine; mpv to play videos and streams | Rust, egui; system web view only for login, captchas and embedded players | Rust, iced; no browser engine |
| Systems | Nothing published yet; build from source, tried by hand on Linux, and a little on Windows | Windows, macOS, Linux; Android, iOS and browser as separate apps | Windows, macOS, Linux, Android, iOS (early access) | Windows, macOS, Linux | Windows, macOS, Linux (nightly builds only) | Terminal on Windows, macOS, Linux | Windows; Linux and macOS (experimental) | Windows, Linux (beta) |
| Memory at rest | 218 MB resident, 63 MB of its own; 123 and 23 MB with the window closed, before it had calls (its author, Linux, software rendering, own server) | ~400 MB (Justgeek, press, Jan 2026) to 1-2 GB (Windows Latest, press, Nov 2026); under 1 GB in normal use (Discord employee) | 290 MB with two accounts (Discord's CTO, early build, Windows 11); 58 and 133 MB (two users' screenshots) | ~370 MB in the background, WebView2 included (Justgeek, press, Jan 2026; PC not described; Discord ~400 MB in the same test) | 73 MiB resident on Linux, 127 MiB on macOS (its authors, demo mode without an account, Nov-Dec 2026) | ~20-40 MB in typical use (its author; system and method not given) | ~50 MB working set, ~250 MB private (its author, 0.4.36, in the background, Windows 11); ~245 MB resident on Linux (a user) | 30 MB of its own (its author, 0.2.0, NixOS, test server) |
| Processor at rest | 0.4-0.6 % of one core (its author, Linux X11, software rendering, own server) | 1.1 % and 1.9 % (two users' screenshots, PCs not described) | 0.1 % and 0.3 % (the same two users' screenshots) | ? No published figure found | 0-1.5 % (its authors, demo mode without an account, Apple M2 Pro, macOS) | ? No published figure found | 0.2-1 % of one core (its author, 0.4.36, Windows 11) | 0.015 % of a whole 24-thread processor, about 0.36 % of one core (its author, 0.2.0, NixOS, test server) |
| Start, until… | ~0.2 s until the window appears (its author, Linux, software rendering) | ~5 s to the interface (Discord's own video, cold start, Windows 11 ThinkPad, timed by Windows Latest) | Window in under 1 s (same video, same timing); "up to 90% faster" according to Discord | ? No published figure found | ? No published figure | ? No published figure found | ~0.35 s until the account is on screen (its author, 0.4.36, Windows 11) | 0.22 s until saved messages can be read (its author, Windows) |
| Download | No download yet; program of 56 MB, 17 MB compressed (Linux) | 165 MB installer (Windows x64) | 231 MB package, fetched by the usual client (Windows x64) | 5-8 MB Windows, 11-12 MB macOS (system web view not counted); 98-137 MB Linux with Chromium | 52-66 MB download | 7-13 MB download | 68-83 MB Windows, 32-36 MB Linux, 64 MB macOS (downloads) | 42-55 MB Windows, 48-53 MB Linux (downloads) |

## Versions looked at

- TurboCord: commit `d742744` (28 December 2026), nothing published
- Discord: 1.0.9275 for Windows, 0.0.429 for macOS, 1.0.177 for Linux
- Discord Phoenix: 2.0.102170 for Windows and macOS, 2.0.102204 for Linux
- Dorion: 7.1.0, code at `3948857`
- Serein: nightly of 27 December 2026, code at `9ec99c1`
- Concord: 2.8.2, code at `626d048`
- RustCord: 0.4.62, code at `483bff9`
- Yapfast: 0.5.1 and nightly of 22 December 2026, code at `026a5f1`

## Sources

<details>
<summary>TurboCord</summary>

- **Text chat, files**: crates/client/src/rest/messages.rs:183,187,283 ; crates/client/src/rest/upload.rs at d742744
- **Voice and calls**: crates/app/src/calls ; docs/ROADMAP.md, section 1
- **Video, screen sharing**: crates/video ; crates/core/src/core/shows.rs ; crates/app/src/calls ; docs/VOICE.md, what was tried
- **Threads, forums**: crates/client/src/rest/channels.rs:204-285 ; crates/app/src/pages/forum.rs:31 ; crates/app/src/popups/threads.rs:29 at d742744
- **Search**: crates/client/src/rest/messages.rs:352-360 ; crates/app/src/popups/search.rs:32 at d742744
- **Bot commands, buttons**: crates/client/src/rest/interactions.rs:153-205 ; crates/app/src/interactions.rs:185 ; crates/app/src/chat/slash.rs:1 at d742744
- **Roles, moderation**: crates/app/src/manage/guild/ (roles.rs, bans.rs, audit.rs, members.rs) ; crates/app/src/manage/channel/permissions.rs at d742744
- **Accounts at once**: crates/core/src/core/mod.rs, start_tasks (connects every account at the start) at d742744
- **Non-Discord servers**: crates/client/src/endpoints.rs ; crates/core/src/core/instances.rs ; crates/app/src/accounts/server.rs at d742744
- **Own server supplied**: crates/server ; deploy/ ; docs/SELF_HOSTING.md:13 at d742744
- **Tabs**: crates/app/src/shell/tabs.rs:26 ; crates/core/src/tabs.rs at d742744
- **Split view**: crates/core/src/panes.rs:7 ; crates/app/src/shell/split.rs:27 at d742744
- **Extensions**: crates/plugin-host/src/engine.rs ; extensions/ ; README.md, Extensible at d742744
- **Isolated extensions**: crates/plugin-host/src/guest.rs:225-250 ; docs/PLUGINS.md, Permissions at d742744
- **Custom themes**: themes/ ; crates/app/src/settings/look/editor.rs at d742744
- **Compact mode**: crates/theme/src/density.rs:3-10 at d742744
- **Languages**: crates/app/src/i18n/mod.rs:1 at d742744
- **Background alerts**: crates/app/src/background/mod.rs:1, notify.rs ; README.md, Install at d742744
- **Automatic updates**: crates/update/keys/app.pub (empty) ; crates/app/src/updates.rs:97 (disabled without a key) at d742744
- **Developer tools**: crates/app/src/dev/ (inspector.rs, process.rs, raw.rs, console.rs) at d742744
- **No telemetry**: crates searched at d742744; only match: a server route that answers with nothing (crates/server/src/rest/misc.rs)
- **Open source**: LICENSE ; Cargo.toml:12 at d742744
- **Official client**: README.md, 'With your Discord account' at d742744
- **Built with**: Cargo.toml (gpui-kit); no web view in Cargo.lock at d742744
- **Systems**: https://github.com/loicdelaunay/TurboCord/releases (empty) ; README.md, Install at d742744
- **Memory at rest**: docs/DEVELOPMENT.md, Weight at d742744
- **Processor at rest**: docs/DEVELOPMENT.md, Weight at d742744
- **Start, until…**: docs/DEVELOPMENT.md, Weight at d742744
- **Download**: docs/DEVELOPMENT.md, Weight at d742744

</details>

<details>
<summary>Discord</summary>

- **Text chat, files**: https://support.discord.com/hc/en-us/articles/360057382374-Replies-FAQ ; https://support.discord.com/hc/en-us/articles/360045138571-Beginner-s-Guide-to-Discord
- **Voice and calls**: https://support.discord.com/hc/en-us/articles/33030151293079-Discord-Voice-Video-Streaming-Guide
- **Video, screen sharing**: https://support.discord.com/hc/en-us/articles/360040816151-Go-Live-and-Screen-Share ; https://support.discord.com/hc/en-us/articles/360041721052-Video-Calls
- **Threads, forums**: https://support.discord.com/hc/en-us/articles/4403205878423-Threads-FAQ ; https://support.discord.com/hc/en-us/articles/6208479917079-Forum-Channels-FAQ
- **Search**: https://support.discord.com/hc/en-us/articles/115000468588-How-to-Use-Search-on-Discord
- **Bot commands, buttons**: https://support.discord.com/hc/en-us/articles/21334461140375-Using-Apps-on-Discord
- **Roles, moderation**: https://support.discord.com/hc/en-us/articles/214836687-Discord-Roles-and-Permissions ; https://support.discord.com/hc/en-us/articles/4413305239191-Time-Out-FAQ
- **Accounts at once**: https://support.discord.com/hc/en-us/articles/4412732047127-Discord-Account-Switcher-FAQ
- **Non-Discord servers**: No such option in https://support.discord.com/hc/en-us
- **Own server supplied**: https://discord.com/terms (hosted service; no server software published)
- **Tabs**: https://support.discord.com/hc/en-us/articles/45626011055895-How-to-Use-Tabs-on-Desktop ; experiment named in Nanda070/phoecord docs/PLUGINS.md:274 at 06485c2
- **Split view**: https://support.discord.com/hc/en-us/community/posts/360061376151-Split-View-for-Channels
- **Extensions**: https://discord.com/safety/platform-manipulation-policy-explainer
- **Isolated extensions**: See extensions row
- **Custom themes**: https://support.discord.com/hc/en-us/articles/207260127-How-to-Change-Discord-Color-Themes-and-Customize-Appearance-Settings
- **Compact mode**: https://support.discord.com/hc/en-us/articles/207260127-How-to-Change-Discord-Color-Themes-and-Customize-Appearance-Settings
- **Languages**: discord/discord-api-docs developers/reference.mdx:564 at 391bea7 (32 locales) ; https://support.discord.com/hc/en-us/articles/216406447-How-can-I-change-Discord-s-Language
- **Background alerts**: https://support.discord.com/hc/en-us/articles/209099387--Windows-Installer-Errors (runs in the system tray) ; https://support.discord.com/hc/en-us/articles/215253258-Notifications-Settings-101
- **Automatic updates**: https://discord.com/blog/discord-linux-a-year-of-upgrades
- **Developer tools**: https://support.discord.com/hc/en-us/articles/206346498-Where-can-I-find-my-User-Server-Message-ID ; https://support.discord.com/hc/en-us/articles/115001239472-Troubleshooting-Console-Log-Errors
- **No telemetry**: https://support.discord.com/hc/en-us/articles/21864805694999-Data-Used-to-Improve-Discord
- **Open source**: https://discord.com/terms
- **Official client**: https://discord.com/download
- **Built with**: https://discord.com/blog/discord-patch-notes-september-8-2026 (Electron 42)
- **Systems**: https://support.discord.com/hc/en-us/articles/213491697-What-are-the-OS-system-requirements-for-Discord
- **Memory at rest**: https://www.justgeek.fr/clients-discord-alternatifs-leger-146053/ ; https://www.windowslatest.com/2026/11/05/discord-is-killing-its-electron-app-that-can-eat-4gb-of-ram-on-windows-11-and-the-rust-rebuild-uses-just-290mb/
- **Processor at rest**: Tom's Hardware, 2026-12-11 (post by SynezOS): https://www.tomshardware.com/software/applications/discord-rebuilt-using-rust-to-reduce-impact-on-pc-resources-and-gaming-performance-early-access-program-up-to-10x-less-resource-intensive-using-less-ram-and-cpu ; https://www.pcguide.com/news/leaked-discord-phoenix-build-reveals-how-much-cpu-memory-usage-youll-save-with-new-rust-based-client/ (archer_uwu, 2026-11-25)
- **Start, until…**: https://www.windowslatest.com/2026/11/06/every-windows-11-app-should-kill-electron-and-discord-just-showed-why-no-starting-screen-and-70-less-ram-even-with-two-accounts-signed-in/
- **Download**: HTTP Content-Length 164678072 of https://stable.dl2.discordapp.net/distro/app/stable/win/x64/1.0.9275/DiscordSetup.exe, 2026-12-28 (first reader's measure, not repeated)

</details>

<details>
<summary>Discord Phoenix</summary>

- **Text chat, files**: https://support.discord.com/hc/en-us/articles/45653406599575 ; ProtonDev-sys/protonncord-phoenix docs/phoenix-internals.md:34,53,81,100 at e2d88f3
- **Voice and calls**: https://ghostrev.io/guides/discord-phoenix ; ProtonDev-sys/protonncord-phoenix docs/phoenix-internals.md:340 (voice slot shared by the accounts) at e2d88f3
- **Video, screen sharing**: Nanda070/phoecord docs/CHANGELOG.md:430 and docs/PLUGINS.md:257 (screens, windows, cameras) at 06485c2; https://alternativeto.net/news/2026/12/discord-phoenix-reaches-nitro-early-access-with-android-bug/ ; fix not verified
- **Threads, forums**: Nanda070/phoecord docs/re/notes/re-2-3-19-list-ids-2026-12-05.md:52 (ForumPostItem) and docs/themes/modern-glass.md:113 at 06485c2; no first-hand test found
- **Search**: Nanda070/phoecord docs/PLUGINS.md:48 and :85 at 06485c2
- **Bot commands, buttons**: Nanda070/phoecord docs/CHANGELOG.md:1353 at 06485c2; ProtonDev-sys/protonncord-phoenix docs/phoenix-internals.md:81 at e2d88f3; use of a bot's button not verified
- **Roles, moderation**: Nanda070/phoecord docs/phase-2/ai/ledger.md:550 at 06485c2 (Server Settings entry); the pages were not verified one by one
- **Accounts at once**: https://www.windowslatest.com/2026/11/06/every-windows-11-app-should-kill-electron-and-discord-just-showed-why-no-starting-screen-and-70-less-ram-even-with-two-accounts-signed-in/ (CTO: 'running 2 accounts concurrently'); ProtonDev-sys/protonncord-phoenix docs/phoenix-internals.md:340 at e2d88f3
- **Non-Discord servers**: https://support.discord.com/hc/en-us/articles/45653406599575
- **Own server supplied**: https://discord.com/terms
- **Tabs**: Nanda070/phoecord docs/PLUGINS.md:274 at 06485c2 (experiment 2026-12-desktop-channel-tabs)
- **Split view**: Nanda070/phoecord docs/themes/system24.md:61 and crates/phoecord-loader/src/theme/system24/system24.theme.css:478 at 06485c2; not seen live
- **Extensions**: https://discord.com/safety/platform-manipulation-policy-explainer
- **Isolated extensions**: See extensions row
- **Custom themes**: ProtonDev-sys/protonncord-phoenix docs/phoenix-internals.md:227 at e2d88f3; https://phoecord.dev/guides/vencord-for-discord-phoenix/
- **Compact mode**: ProtonDev-sys/protonncord-phoenix docs/phoenix-internals.md:180,193-194 at e2d88f3; interface density setting not verified
- **Languages**: ProtonDev-sys/protonncord-phoenix docs/phoenix-internals.md:26 (X-Discord-Locale) at e2d88f3; sunbird-tools/sunbird crates/runtime-desktop/src/gpui_font.rs:394 at c165a6e
- **Background alerts**: Nanda070/phoecord docs/CODE_MAP.md:1022 and docs/re/notes/re-navigation-2026-12-22.md:38 at 06485c2 (Windows; macOS and Linux not verified)
- **Automatic updates**: https://www.windowslatest.com/2026/11/06/every-windows-11-app-should-kill-electron-and-discord-just-showed-why-no-starting-screen-and-70-less-ram-even-with-two-accounts-signed-in/ (Discord employee: 'We auto-update in the background')
- **Developer tools**: Nanda070/phoecord docs/re/notes/ken-static-2.3.3-2026-11-28.md:39 at 06485c2; ProtonDev-sys/protonncord-phoenix docs/phoenix-internals.md:339 (Staff settings pages) at e2d88f3
- **No telemetry**: https://support.discord.com/hc/en-us/articles/21864805694999-Data-Used-to-Improve-Discord ; Nanda070/phoecord docs/phase-2-plugins/ai/ledger.md:202 at 06485c2 (POST /science sent by the app)
- **Open source**: https://discord.com/terms ; https://support.discord.com/hc/en-us/articles/45653406599575
- **Official client**: https://support.discord.com/hc/en-us/articles/45653406599575 ; https://discord.com/blog/discord-update-december-22-2026
- **Built with**: https://www.windowslatest.com/2026/11/06/every-windows-11-app-should-kill-electron-and-discord-just-showed-why-no-starting-screen-and-70-less-ram-even-with-two-accounts-signed-in/ (quotes Discord's CTO); Nanda070/phoecord docs/research/phoenix-linux.md:38 at 06485c2
- **Systems**: https://support.discord.com/hc/en-us/articles/45653406599575 ; Linux: https://discord.com/api/updates/distributions/phoenix/manifests/latest?channel=stable&platform=linux&arch=x64
- **Memory at rest**: https://www.windowslatest.com/2026/11/06/every-windows-11-app-should-kill-electron-and-discord-just-showed-why-no-starting-screen-and-70-less-ram-even-with-two-accounts-signed-in/ ; https://www.pcguide.com/news/leaked-discord-phoenix-build-reveals-how-much-cpu-memory-usage-youll-save-with-new-rust-based-client/ (133.2 MB against 1,789 MB, archer_uwu); 58 against 607 MB, SynezOS, in Tom's Hardware (address in the cpu cell)
- **Processor at rest**: https://www.tomshardware.com/software/applications/discord-rebuilt-using-rust-to-reduce-impact-on-pc-resources-and-gaming-performance-early-access-program-up-to-10x-less-resource-intensive-using-less-ram-and-cpu ; https://www.pcguide.com/news/leaked-discord-phoenix-build-reveals-how-much-cpu-memory-usage-youll-save-with-new-rust-based-client/
- **Start, until…**: https://www.windowslatest.com/2026/11/06/every-windows-11-app-should-kill-electron-and-discord-just-showed-why-no-starting-screen-and-70-less-ram-even-with-two-accounts-signed-in/ ; https://discord.com/blog/discord-update-december-22-2026
- **Download**: HTTP Content-Length 231358939 of https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/2.0.102170/full.distro, 2026-12-28 (first reader's measure, not repeated)

</details>

<details>
<summary>Dorion</summary>

- **Text chat, files**: src-tauri/tauri.conf.json:5 ; README.md, Platform Support at 3948857
- **Voice and calls**: README.md, Platform Support (Voice: Windows, Linux, macOS) at 3948857
- **Video, screen sharing**: src-tauri/injection/shared/display_media.ts:12-49 (Windows) ; src-tauri/src/permissions.rs:8-15 (Linux: camera, screen) at 3948857
- **Threads, forums**: src-tauri/tauri.conf.json:5 at 3948857
- **Search**: src-tauri/tauri.conf.json:5 at 3948857
- **Bot commands, buttons**: src-tauri/tauri.conf.json:5 at 3948857
- **Roles, moderation**: src-tauri/tauri.conf.json:5 at 3948857
- **Accounts at once**: src-tauri/src/main.rs:249-257 ; src-tauri/src/args.rs ; src-tauri/src/config.rs (multi_instance, off by default) at 3948857
- **Non-Discord servers**: src-tauri/tauri.conf.json:5 ; src-tauri/src/config.rs:13-57 at 3948857
- **Own server supplied**: Whole repository at 3948857
- **Tabs**: src-tauri/src/injection/client_mod.rs:26-29 at 3948857; Equicord src/equicordplugins/channelTabs/index.tsx at 3da8577; not tried in Dorion
- **Split view**: src-tauri/src/injection/client_mod.rs:26-29 at 3948857; Equicord src/equicordplugins/sidebarChat/index.tsx:314-316 at 3da8577; not tried in Dorion
- **Extensions**: src-tauri/src/injection/client_mod.rs:17-30 ; README.md, Plugins at 3948857
- **Isolated extensions**: src-tauri/src/injection/plugin.rs:42-85 ; src-tauri/src/injection/client_mod.rs at 3948857
- **Custom themes**: src-tauri/src/injection/theme.rs:15-38 ; README.md, Themes at 3948857
- **Compact mode**: src-tauri/tauri.conf.json:5 at 3948857 (Discord's web app); https://support.discord.com/hc/articles/207260127
- **Languages**: TRANSLATING.md at 3948857; https://github.com/SpikeHD/shelter-plugins/tree/3ca3696/i18n
- **Background alerts**: src-tauri/src/main.rs:414-424 ; src-tauri/src/config.rs:68,81 at 3948857
- **Automatic updates**: updater/src/main.rs:109-176,249-324 ; src-tauri/src/config.rs:79-80 at 3948857
- **Developer tools**: src-tauri/Cargo.toml:25,59 ; src-tauri/src/main.rs:307 at 3948857
- **No telemetry**: src-tauri/injection/shared/recreate.ts:13-21,56-66 ; src-tauri/injection/preinject.ts:84-90 (Antitrack, can be turned off) at 3948857
- **Open source**: LICENSE:1 at 3948857
- **Official client**: https://discord.com/terms ; src-tauri/src/injection/client_mod.rs:17-30 at 3948857
- **Built with**: src-tauri/Cargo.toml:24,59 ; src-tauri/tauri.conf.json:5 ; README.md (Shared CEF) at 3948857
- **Systems**: https://github.com/SpikeHD/Dorion/releases/tag/v7.1.0
- **Memory at rest**: https://www.justgeek.fr/clients-discord-alternatifs-leger-146053/ (before version 7)
- **Processor at rest**: README.md at 3948857; web search 28 December 2026
- **Start, until…**: README.md at 3948857; web search 28 December 2026
- **Download**: https://github.com/SpikeHD/Dorion/releases/expanded_assets/v7.1.0 (the .rpm, 11-12 MB, uses a shared Chromium)

</details>

<details>
<summary>Serein</summary>

- **Text chat, files**: docs/features.md:7-15 ; crates/client-core/src/replies.rs, reactions.rs, message_actions.rs at 9ec99c1
- **Voice and calls**: docs/features.md:16 ; docs/voice.md:150,187 at 9ec99c1 (README.md:84 calls live interoperability untested; docs/performance.md:821 reports a stream opened in the official client)
- **Video, screen sharing**: docs/features.md:18-19 ; docs/voice.md:840-898 ; README.md:84 at 9ec99c1
- **Threads, forums**: docs/features.md:20 ; crates/ui/src/forum.rs, thread_create.rs at 9ec99c1
- **Search**: crates/discord-api/src/lib.rs:2550-2551 ; crates/ui/src/search_filters.rs at 9ec99c1
- **Bot commands, buttons**: crates/ui/src/slash_commands.rs, components.rs ; crates/client-core/src/interactions.rs:60-105 at 9ec99c1
- **Roles, moderation**: docs/features.md:21 ; crates/discord-api/src/server_roles.rs:97-176, server_audit_log.rs:13, server_tools.rs:26-39 at 9ec99c1
- **Accounts at once**: apps/desktop/src/main.rs:1120-1130,8713-8729 ; docs/storage-policy.md:969 at 9ec99c1
- **Non-Discord servers**: crates/discord-api/src/lib.rs:63 ; crates/discord-gateway/src/lib.rs:276-281 at 9ec99c1
- **Own server supplied**: Whole repository at 9ec99c1
- **Tabs**: crates/ui/src, crates/ui/locales/en-US, apps and extensions/plugins searched at 9ec99c1
- **Split view**: crates/ui/src/split.rs:1-5 ; crates/client-core/src/beside.rs:1-20 at 9ec99c1
- **Extensions**: docs/extensions.md ; extensions/plugins/ and extensions/catalog.json at 9ec99c1
- **Isolated extensions**: docs/threat-model.md:3-20 ; docs/extensions.md at 9ec99c1
- **Custom themes**: docs/theme-api.md ; crates/ui/src/theme_editor.rs ; extensions/themes at 9ec99c1
- **Compact mode**: crates/ui/src/reading.rs:283-320 at 9ec99c1
- **Languages**: crates/ui/src/i18n.rs:71-88 at 9ec99c1
- **Background alerts**: docs/storage-policy.md:1601-1626 ; apps/desktop/src/tray_window.rs at 9ec99c1
- **Automatic updates**: docs/storage-policy.md:1794-1834 (auto_update default false) ; apps/desktop/src/updater.rs:307,566,969 ; apps/desktop/src/updater_install.rs:791-830 at 9ec99c1
- **Developer tools**: crates/diagnostics/src/lib.rs:1-11 ; crates/ui/locales/en-US/main.ftl:4130,4297-4321 ; extensions/plugins/view-raw-message at 9ec99c1
- **No telemetry**: README.md:128 at 9ec99c1; none found in the code
- **Open source**: LICENSE-MIT, LICENSE-APACHE ; README.md, License at 9ec99c1
- **Official client**: README.md:74-76 at 9ec99c1
- **Built with**: README.md:82,85 ; crates/platform/Cargo.toml:49-50 ; docs/performance.md:53-55 at 9ec99c1
- **Systems**: https://github.com/ViceVerse-cz/Serein/releases
- **Memory at rest**: docs/performance.md:19-37 (Apple M1, Fedora Asahi) and :179-213 (Apple M2 Pro, macOS) at 9ec99c1
- **Processor at rest**: docs/performance.md:179-221 at 9ec99c1
- **Start, until…**: docs/performance.md:221,434 at 9ec99c1 (startup not measured)
- **Download**: https://github.com/ViceVerse-cz/Serein/releases/expanded_assets/v1.0.0-nightly.20261227.147

</details>

<details>
<summary>Concord</summary>

- **Text chat, files**: src/discord/rest/messages.rs:37,154,177 ; src/discord/rest/reactions.rs:25 ; src/discord/rest/uploads.rs:35 at 626d048
- **Voice and calls**: src/discord/channel/state.rs:102-125 ; README.md:203-208 and [voice] options (allow_microphone_transmit = false) at 626d048
- **Video, screen sharing**: src/discord/commands.rs:600-619 ; README.md:207,251-260 at 626d048; no camera code in src/
- **Threads, forums**: src/discord/rest/forum.rs:37-217 ; src/discord/commands.rs:467-850 at 626d048
- **Search**: src/discord/rest/search.rs:21,113 at 626d048
- **Bot commands, buttons**: src/discord/rest/application_commands.rs:18-50 ; src/tui/message/format/components.rs:107-165 at 626d048
- **Roles, moderation**: src/discord/commands.rs:266-282 ; src/discord/rest/ searched (bans, kicks, roles, audit log) at 626d048
- **Accounts at once**: src/support/token_store.rs:99-167 ; src/tui/login.rs at 626d048
- **Non-Discord servers**: src/discord/rest/guilds.rs:53 ; src/discord/rest/forum.rs:51,217 at 626d048
- **Own server supplied**: Whole repository at 626d048
- **Tabs**: src/, docs/ and README.md searched at 626d048 (tabs only in the notification inbox)
- **Split view**: src/tui/ui/layout.rs ; src/tui/ui/panes/ at 626d048
- **Extensions**: src/, Cargo.toml and README.md searched at 626d048
- **Isolated extensions**: See extensions row
- **Custom themes**: docs/theme-options.md at 626d048
- **Compact mode**: src/config/options.rs ; README.md (options) at 626d048; Discord's compact setting is read but not used in the interface
- **Languages**: src/ searched at 626d048 (src/translation translates messages, not the interface)
- **Background alerts**: src/tui/runtime/effects.rs:349 at 626d048; no tray or background process found
- **Automatic updates**: src/support/version_check.rs:34-52 ; dist-workspace.toml at 626d048
- **Developer tools**: src/tui/ui/popups/debug_panel.rs:112-175,338 ; README.md:765 (CopyId) at 626d048
- **No telemetry**: src/ searched at 626d048 ; src/support/version_check.rs:5 (only an update check, can be turned off)
- **Open source**: Cargo.toml:9 at 626d048 (v2.8.2)
- **Official client**: README.md:1249-1262 at 626d048
- **Built with**: Cargo.toml:41-45 ; README.md:6,251-256 at 626d048
- **Systems**: https://github.com/chojs23/concord/releases/tag/v2.8.2 ; dist-workspace.toml:18-24 at 626d048
- **Memory at rest**: README.md:1237-1245 at 626d048 (100-200 MB briefly with many images)
- **Processor at rest**: README.md:1237-1245 at 626d048
- **Start, until…**: README.md:1237-1245 at 626d048
- **Download**: https://github.com/chojs23/concord/releases/expanded_assets/v2.8.2

</details>

<details>
<summary>RustCord</summary>

- **Text chat, files**: crates/discord/src/http.rs:1581,2165,2201 at v0.4.62
- **Voice and calls**: apps/rustcord/src/voice_call.rs:1 ; crates/voice/src/lib.rs:304 at v0.4.62
- **Video, screen sharing**: apps/rustcord/src/golive.rs:1 ; crates/voice/src/video_receive.rs ; README.md:268-272 at v0.4.62
- **Threads, forums**: apps/rustcord/src/ui/forum.rs:1, ui/thread.rs:1 at v0.4.62
- **Search**: crates/discord/src/http.rs:1983 ; apps/rustcord/src/ui/search/filters.rs at v0.4.62
- **Bot commands, buttons**: crates/discord/src/http.rs:1878 ; apps/rustcord/src/ui/slash.rs at v0.4.62
- **Roles, moderation**: apps/rustcord/src/ui/ss_roles.rs, ui/moderation.rs, ui/mod_view.rs, ui/ss_safety.rs:491 at v0.4.62
- **Accounts at once**: apps/rustcord/src/app.rs:1637-1640 ; apps/rustcord/src/accounts.rs:16 at v0.4.62
- **Non-Discord servers**: crates/discord/src/http.rs:16 at v0.4.62
- **Own server supplied**: README.md:970 at v0.4.62 (its server folder is a badge registry)
- **Tabs**: apps, crates/rencord, README.md and docs searched at 483bff9
- **Split view**: apps/rustcord/src/app.rs:592-593 at v0.4.62
- **Extensions**: crates/rencord/src/plugins/mod.rs:120 ; docs/wasm-plugins.md at v0.4.62
- **Isolated extensions**: docs/wasm-plugins.md ; crates/rencord/src/wasm.rs:1 at v0.4.62
- **Custom themes**: apps/rustcord/src/ui/theme_builder.rs ; crates/rencord/src/theme.rs:196 at v0.4.62
- **Compact mode**: apps/rustcord/src/ui/settings.rs:3193 ; apps/rustcord/src/features.rs:961 at v0.4.62
- **Languages**: apps/rustcord/src/i18n.rs:2 ; README.md:648 at v0.4.62
- **Background alerts**: README.md:268-270 (no desktop notifications on macOS) ; apps/rustcord/src/tray.rs:159,605,1341 at v0.4.62
- **Automatic updates**: apps/rustcord/src/updater.rs:1-40,87,812 at v0.4.62
- **Developer tools**: apps/rustcord/src/ui/process_viewer.rs:1 ; apps/rustcord/src/ui/request_log.rs:1-7,99-100 at v0.4.62
- **No telemetry**: README.md, Privacy and security at v0.4.62; none found in the code
- **Open source**: VRonGitHub/RustCord LICENSE:3 at v0.4.62
- **Official client**: README.md:37-42 at v0.4.62
- **Built with**: apps/rustcord/Cargo.toml:18,60 ; apps/rustcord/src/embed_view.rs:1-12 at v0.4.62
- **Systems**: https://github.com/VRonGitHub/RustCord/releases/expanded_assets/v0.4.62 ; README.md:25,287 at v0.4.62
- **Memory at rest**: README.md, Benchmarks at v0.4.62
- **Processor at rest**: README.md, Benchmarks at v0.4.62
- **Start, until…**: README.md, Benchmarks at v0.4.62
- **Download**: https://github.com/VRonGitHub/RustCord/releases/expanded_assets/v0.4.62

</details>

<details>
<summary>Yapfast</summary>

- **Text chat, files**: crates/yapfast-discord/src/api.rs:954,1123 at v0.5.1
- **Voice and calls**: crates/yapfast-discord/src/voice.rs:180 at v0.5.1
- **Video, screen sharing**: crates/yapfast-discord/src/stream_connection.rs, service/live.rs ; README.md, Voice, cameras and Go Live at v0.5.1
- **Threads, forums**: crates/yapfast-discord/src/api.rs:1475 ; crates/yapfast-iced/src/forum.rs:1 at v0.5.1
- **Search**: crates/yapfast-discord/src/api.rs:1430-1431 at v0.5.1
- **Bot commands, buttons**: crates/yapfast-discord/src/api.rs:668,908 ; README.md, Messages at v0.5.1
- **Roles, moderation**: crates/yapfast-core/src/application/server_settings/ ; README.md, Running a server at v0.5.1
- **Accounts at once**: docs/discord/README.md:231-256 at 026a5f1 ; crates/yapfast-iced/src/accounts.rs:2 at v0.5.1
- **Non-Discord servers**: README.md, 'What about Matrix?' at v0.5.1 ('in the same window as Discord') ; Cargo.toml:54 (feature matrix, off by default) at 026a5f1
- **Own server supplied**: Whole repository at 026a5f1 (Matrix needs a separate homeserver)
- **Tabs**: https://github.com/yapfast/plugins plugins/io.github.yapfast-ports.channel-tabs.json at 84f93a4 ; docs/plugins/interface.md:944 at 026a5f1; not tried
- **Split view**: crates/yapfast-iced/src/thread.rs:59 at v0.5.1 ; docs/plugins/abi.md:704 (ui.open_beside) at 026a5f1
- **Extensions**: docs/plugins/README.md and crates/yapfast-plugins in v0.6.0-nightly.20261222.32; none in v0.5.1 (README.md:240)
- **Isolated extensions**: docs/plugins/permissions.md ; crates/yapfast-plugin-host in v0.6.0-nightly.20261222.32
- **Custom themes**: crates/yapfast-core/src/theme.rs:1057 ; README.md, Themes at v0.5.1
- **Compact mode**: crates/yapfast-iced/src/settings/pages/accessibility.rs:82-85 at v0.5.1
- **Languages**: assets/translations (18 folders, plus English) in v0.6.0-nightly.20261222.32
- **Background alerts**: docs/tray.md:3 ; src/tray.rs:1, src/notify.rs:1 at v0.5.1
- **Automatic updates**: README.md, Updates ; src/update/signature.rs at v0.5.1
- **Developer tools**: docs/client/settings.md:270-271 at v0.5.1 ; docs/plugins/settings.md:488-508 at 026a5f1
- **No telemetry**: README.md:270 at v0.5.1; none found in the code
- **Open source**: yapfast/yapfast LICENSE and Cargo.toml at 026a5f1
- **Official client**: README.md, 'Will Discord ban me?' at v0.5.1
- **Built with**: crates/yapfast-iced-kit/Cargo.toml:20 at v0.5.1; no web view in Cargo.lock at 026a5f1
- **Systems**: https://github.com/yapfast/yapfast/releases ; README.md:340 at v0.5.1 (no macOS)
- **Memory at rest**: docs/measurements/README.md at 026a5f1 (own memory only; resident size not published)
- **Processor at rest**: docs/measurements/README.md at 026a5f1; conversion to one core is ours (0.015 x 24)
- **Start, until…**: README.md:50,62 at v0.5.1
- **Download**: https://github.com/yapfast/yapfast/releases/expanded_assets/v0.5.1

</details>
