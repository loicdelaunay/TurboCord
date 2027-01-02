# Changelog

[Français](fr/CHANGELOG.md)

What each version changes. Its section becomes the notes of the release, which the application
shows too.

## 0.1.0

The first version to download. It is a young program: please read what has not been tried.

**What it does**
- Guilds, channels, threads, forums, private messages, search, files, reactions and polls
- Discord and your own servers side by side in one window, each action going to the right one
- Voice channels, private calls, screen sharing and cameras, encrypted from end to end
- Tabs, a split view, four display sizes, ten themes and a theme editor
- Voice messages and calls written down on your computer, when asked
- Attachments that are too large made lighter on your computer: pictures, sounds and videos
- Local translation, picture gallery, media controls, long texts cut into several messages
- Isolated extensions, with two to begin with: Typing everywhere and Deleted messages
- `turbocord-server`, a server of your own in a single file or a Docker image
- No telemetry

**What to know before you install it**
- **Discord does not allow third-party clients: your account could be suspended.** Signing in to
  the real Discord and joining a voice channel there work, but have been used very little.
- It was used by hand on Linux, and a little on Windows. On macOS it is only tested automatically.
- Voice and video were tried with invented sounds and pictures, never with a real microphone or
  camera.
- On Linux without a graphics card, as in some virtual machines, the window may stay black with
  older drivers. This was seen with those of Ubuntu 22.04, and not with those of 24.04.

**Which file**
- Windows: `TurboCord-0.1.0-windows-x86_64.zip`. Extract it, start `turbocord.exe`; if Windows
  warns about an unknown publisher, choose **More info**, then **Run anyway**.
- macOS: `macos-aarch64` for Apple chips, `macos-x86_64` for Intel. After the first refusal, allow
  it in **System Settings › Privacy & Security › Open Anyway**.
- Linux: the `.AppImage`, to be made executable, or the `.tar.gz`. Ubuntu 22.04, Debian 12,
  Fedora 36 or newer.
- Your own server: `turbocord-server-0.1.0-linux-…` and
  [its guide](https://github.com/loicdelaunay/TurboCord/blob/HEAD/docs/SELF_HOSTING.md).

The `update-…` files are for the application itself.
