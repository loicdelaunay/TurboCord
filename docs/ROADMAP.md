# To do

[Français](fr/ROADMAP.md)

What is decided and not started yet, in the order planned. What exists already is described
in the [README](../README.md).

## 1. Voice

**Server (`turbocord-server`)**
- [ ] Voice channels: joining, leaving, seeing who is there, moving and disconnecting people
- [ ] A voice connection compatible with the protocol of Discord: the same application must
      work on both sides
- [ ] Sound relayed without decoding nor mixing it, so that a small VPS is enough
- [ ] Calls in private messages and groups
- [ ] Permissions: connecting, speaking, muting and deafening others, priority
- [ ] Limits to set: bitrate, number of people in a channel and on the whole server
- [ ] A UDP port to open: Docker, systemd, firewall, and the hosting guide

**Application**
- [ ] Joining a voice channel on Discord and on your own server, each over its own
      connection
- [ ] Choice of the microphone and of the output, push to talk, noise reduction
- [ ] End-to-end encryption, where the server asks for it
- [ ] Duration of the call under the voice channel
- [ ] Volume of each person, from 0 to 400 %

## 2. Video and screen sharing

**Server (`turbocord-server`)**
- [ ] Camera and shared screen relayed, without encoding them again
- [ ] Sending each person only what they look at, in the quality their connection can take
- [ ] The "Video" permission, and limits of quality and bitrate to set

**Application**
- [ ] Camera, sharing a window or the screen, with its sound
- [ ] Decoding on the graphics card when it can
- [ ] A video in a pane of the split view

## To check before starting

- What the voice protocol of Discord asks for today, its end-to-end encryption above all.
- The memory and the network the relay uses with 10, 25 and 50 people.
