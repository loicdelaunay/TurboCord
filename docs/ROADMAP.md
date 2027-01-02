# To do

[Français](fr/ROADMAP.md)

What is decided and not finished yet, in the order planned. What is ticked is done. What exists
already is described in the [README](../README.md).

How it will be done, in which order and with what limits: [the plan](VOICE.md).

## 1. Voice

**Server (`turbocord-server`)**
- [x] Voice channels: joining, leaving, seeing who is there, moving and disconnecting people
- [x] A voice connection compatible with the protocol of Discord: the same application must
      work on both sides
- [x] Sound relayed without decoding nor mixing it, so that a small VPS is enough
- [x] Calls in private messages and groups
- [x] Permissions: connecting, speaking, muting and deafening others, priority
- [x] Limits to set: bitrate, number of people in a channel and on the whole server
- [x] A UDP port to open: Docker, systemd, firewall, and the hosting guide
- [x] Voice through HTTPS where a network blocks UDP

**Application**
- [x] Joining a voice channel on your own server
- [x] The same on Discord: first joined from Windows; to be used more
- [x] Choice of the microphone and of the output, push to talk, noise reduction
- [x] End-to-end encryption of every call
- [x] Duration of the call, above our name
- [x] Volume of each person, from 0 to 400 %

- [ ] Trying real microphones and headsets, Windows, macOS and Wayland
- [x] Private and group calls on your own server: ringing, answering, refusing
- [x] The text conversation of a voice channel
- [x] Stage channels
- [ ] A stronger noise reduction to choose, free software too: Krisp is not, so it cannot come with
      TurboCord. Today it is RNNoise

## 2. Video and screen sharing

**Server (`turbocord-server`)**
- [x] Camera and shared screen relayed, without encoding them again
- [x] Sending each person only what they look at, in the quality their connection can take
- [x] The "Video" permission, and limits of quality and bitrate to set

**Application**
- [x] Camera, sharing a window or the screen, with its sound
- [x] Watching one or several screens in a pane of the split view, in the whole window, full screen
- [x] The codec of Cisco, downloaded after a question, where the system has none
- [ ] The same on Discord: written, but nobody has tried it yet
- [ ] Trying real cameras, Windows, macOS and Wayland, and the codecs of the systems
- [ ] Decoding on the graphics card: written, never run
- [ ] Drawing without the detour through the memory of the computer

## 3. What Discord has and we have not

Looked for in the code on 1 January 2027. The most useful first.

**Every day**
- [x] Recording a voice message (received ones are played)
- [x] The status of a voice channel: reading it, and setting it
- [x] The soundboard
- [x] A call or a shared screen in a small window that stays above the others
- [x] The tag of a server beside names, role colours in gradients, decorations of avatars and profiles
- [x] Message requests from strangers, and ignoring someone without blocking them
- [x] Super reactions
- [x] A blurred background for the camera
- [ ] A picture instead of the background
- [ ] Streamer mode, which hides what is private

**For those who run a server**
- [x] AutoMod: setting its rules (its alerts and its actions are shown)
- [x] The welcome questions of a server, and accepting its rules before writing
- [x] Bots and integrations of a server, its templates, its own invitation address, its figures

**Account**
- [ ] Security keys and passkeys
- [ ] Linking other accounts, such as Spotify or Steam, and a phone number

**Large, or elsewhere**
- [ ] Phones
- [ ] The overlay above games, and clips
- [ ] Activities, Quests and the shop: they open on discord.com, as decided
