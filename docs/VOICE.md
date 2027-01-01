# Voice, calls and video

[Français](fr/VOICE.md)

Status: plan of 29 December 2026, corrected after review and as it was built. Steps 1 to 8 are built: voice channels, private and group calls, shared screens with their sound, cameras, in the application and in `turbocord-server`. All of it was seen working between applications on Linux, in virtual screens, with invented voices and pictures. **Nobody has tried any of it on Discord, on Windows, on macOS, with a real camera nor with a real microphone.** **(U)** marks what is known only from unofficial documentation and other clients.

## Decisions

| Topic | Decision | Reason |
|---|---|---|
| Protocol | Discord's native one on both sides: voice gateway v8, RTP over UDP, no WebRTC | One implementation, tested on our own server |
| Encryption | DAVE v1 (end to end) required; the only exception is a stage channel on Discord, shown as "not encrypted" | Discord requires it since March 2026 |
| DAVE libraries | Client: `davey` at commit 7ef629c, copied in [vendor/davey](../vendor/davey/README.md) until a release follows 0.2.1. Server: our own delivery service on `aws-lc-rs`, which holds no key of the group | 0.2.1 fails our `cargo deny` with 5 advisories; that commit passes |
| Relay | Our own, inside `turbocord-server`, one UDP port, one blocking thread | One program, no work when nobody talks |
| Sound | `opus`, `neteq`, `sonora` (echo), `nnnoiseless` (noise), `earshot` (voices) | Measured; only libopus is C |
| Devices | `cpal` on Windows and macOS. On Linux, PulseAudio's protocol by ourselves (PipeWire speaks it too), else ALSA, looked for at run time | `cpal` would link ALSA, without which the application would not start; it cannot tell that the server moved us to the sound of our own speakers, and clears 1 MiB at each wake-up |
| Video | H.264 only at first: the codec of the system where it works, else [Cisco's OpenH264](#the-codec-of-cisco), downloaded with consent, else no video, and why | Discord's default, and what the three systems know. Building a codec ourselves would leave us its patent fees |
| Decoding | One process for each video, without rights: [our own program](#the-process-that-decodes), started with an argument | A stranger's video must not crash or take over the application |
| Drawing | A new `RenderImage` per picture, a GPUI patch only later | Works today on the three systems |
| Calls at once | One for the whole application, plus the streams watched | One microphone |

## Crates

```
model, rtp ──┬── client (voice) ──┐
             └── server (voice)   ├── core (call) ── app
                  audio, video ───┘
```

- **`model`**: gateway operations and events below, messages of the voice gateway (`voice`: JSON, and binary for DAVE), and `suppress`, `request_to_speak_timestamp`, `member` in `VoiceState`.
- **`rtp`** (both sides, no network, no clock, does not know `model`): discovery, ping, RTP, RTCP, extensions, sealing, replay window, SSRCs.
- **`client::voice`** owns *one connection*: WebSocket, UDP, DAVE, retransmission, reports, resume. It carries encoded frames and knows no sound card or codec. A channel, a call, a stream sent and a stream watched are the same type:

```rust
pub struct Target { server: Snowflake, channel: Snowflake, group: u64, stage: bool, access: Access }  // Target::guild, ::call, ::stream
pub struct Access { user: Snowflake, session: Secret, token: Secret, endpoint: String }                // of one session
pub fn connect(rt: &Handle, endpoints: &Endpoints, target: Target, options: Options) -> (VoiceHandle, mpsc::Receiver<VoiceEvent>);
// Options: receiver: Arc<dyn Receive>, video: None | Watch | Camera | Screen, udp: bool, inspector
// VoiceHandle: sender(), publish(&[VideoFormat]), want(user, Want { sound, video, pixels }), ask_keyframe(user), poke(), measures(). Dropping it hangs up.
// Sender (Clone, any thread, never waits): speaking(flags), sound(timestamp, opus), video(layer, Picture { timestamp, keyframe, data })
pub trait Receive: Send + Sync { fn sound(&self, frame: SoundFrame); fn video(&self, frame: VideoFrame) {} }
pub enum VoiceEvent { Status(..), People(Vec<Person>), Speaking { user, flags }, Code(Option<String>), KeyframeWanted { layer }, Bitrate(u32), Wanted([bool; 2]), Closed(Reason) }
```

  Frames do not travel with the events, unlike the first version of this plan: they come by the hundreds each second and are better dropped than late, while no event may be lost. `Receive` is called straight from the network.

  Two tasks: one owns the WebSocket, the other everything else, so that a stuck WebSocket never holds the sound back. A third one carries the packets while a tunnel is open. What `client::voice` does when things go wrong:

  - Cut: it resumes by itself, the sound going on meanwhile, and gives up after two minutes (`Unreachable`), or 30 s without a first session. Pings lost three times in a row: it goes on from another UDP port, and [through a tunnel](#where-udp-is-blocked) with our server; still nothing after 30 s: `SessionLost`. A ping after a doubt comes with an empty sealed report, for our server only: someone muted sends nothing else that would tell where they are now.
  - A key that does not come within 10 s, or someone who cannot be read for a second, is shown on that person (`Unreadable`). The connection then joins the group again, with another key package, after op 31 if it was someone's sound: at most once every 10 s, then 20, 40, up to 10 minutes, since anybody can send noise.
  - An op 4 without a usable key, an unknown sealing mode, a senseless address: `Incompatible`. Version 0: `Unencrypted`.
  - Whoever can read us is in `People`, even when the server says that they left. Only people it once announced are let into the group.
  - A server that does not answer pings (U) is measured by its heartbeats. `Measures` holds round trip, jitter, packets and bytes, losses and unreadable frames; the inspector shows operations and sizes, never contents.

- **`audio`** (new): devices behind a trait (real, or synthetic for tests), cleaning, Opus, one jitter buffer per person, volume 0 to 400 %, limiter. One thread at work, and one that only opens devices, since that can take a second; both gone when the call ends. `Engine` is given `Settings` (saved) and `Controls` (of this call), tells a `Host` what it encoded and what happens, and receives the others through a `Playback`. It decides when speech starts and ends, and adds the frames of silence. Being sure of a voice takes up to 100 ms, so a sound that stands out is sent at once and dropped if it is no voice 200 ms later.
- **`video`** (new): capture, H.264, conversion, the process that decodes. `moq-video` stays behind our own types. See [Video](#video).
- **`core::call`**: joining, moving, ringing, muting, reconnecting. The state shows who is there, who speaks, since when, whether it is encrypted. A call goes on with the window closed, and no update is to restart the application during one. What the window reads and calls is in [ARCHITECTURE.md](ARCHITECTURE.md). The rules it follows:

  - Only events that name our own session of the main gateway count. Until the server has confirmed the place asked for, what it says of another channel is about the former one.
  - One question at a time to each main gateway: answers do not say what they answer. Changing one's mind before the answer waits for it, 2 s at most; leaving never waits.
  - Muting is not told while the main gateway is away, but the microphone closes at once. Our server takes an operation 4 that changes nothing for someone who wants another connection.
  - An answer is awaited 10 s (a full channel gives none), a move 5 s after a 4014, another server 60 s after a null endpoint. Five minutes without a connection end the call.
  - A new session of the main gateway asks for the place again, and the sound goes on meanwhile if it can. A lost voice session is asked for again, three times in a row at most. After a refused token (4004), what the gateway already sent is first waited for, 0.5 s at most: a move may have crossed our question, and asking at once would make the token on its way worthless too.
  - Someone silenced by the server stays so, microphone closed, until the server says otherwise, even while it is away.
  - Going to another instance starts another sound engine: the numbers of people would be mixed up.
  - A private call is started like a channel is joined; the others are only called once we are there and the server says that there is a call. Joining one that goes on calls nobody, and so does coming back after a cut.
  - What rings comes from every instance at once, and stops at once here when it is refused, whatever the server says. It also stops while its server is away, and after 60 s whatever happens. A call that is not to be heard (*Do not disturb*, notifications off, conversation or server muted) is still shown in the window; someone we blocked is not shown at all.
  - Without a call, ringing opens the speakers only.
- **`app`** draws and asks. Plugins receive no sound, picture or key.
- **`server::voice`**: `states` (who is where, in the hub), `socket` (voice WebSocket), `dave` and `mls` (encryption service), `relay`, `tunnel`. It never decodes or mixes. Everyone has Video and voice activity in new guilds (`DEFAULT_EVERYONE`), and in those that existed (`005.sql`).

## Between client and server

**Main gateway**, client to server: 4 `{guild_id?, channel_id?, self_mute, self_deaf, self_video}`; 13 `{channel_id}` (U); streams 18 create, 19 stop, 20 watch, 21 the server does not answer, 22 pause (U): see [Streams](#streams).
Server to client: `VOICE_STATE_UPDATE`; `VOICE_SERVER_UPDATE {token, guild_id | channel_id, endpoint}` (`endpoint: null`: leave and wait for the next one); `CALL_CREATE`, `CALL_UPDATE`, `CALL_DELETE`, `STREAM_CREATE`, `STREAM_SERVER_UPDATE`, `STREAM_UPDATE`, `STREAM_DELETE` (U).
A stream is named `guild:G:C:U` or `call:C:U` (U). Capability bit 12 announces calls already going on (U).
Our server answers operation 4 with both events, in that order. The same state sent twice, or any state before the voice connection is made or once it is lost, asks for another connection. What is refused (no permission, full channel, a conversation where a message would be refused) gets no answer. One place per account: another device takes it. Whoever goes to another guild is first said to leave the former one, with the session of the device that took the place.
**A private call** (U) has no guild: `VOICE_SERVER_UPDATE` and the voice `server_id` name the channel. With our server it starts with the first person who joins: a message of type 3 is written, with `call {participants, ended_timestamp}`, then `CALL_CREATE {channel_id, message_id, ringing, voice_states}` goes to the people of the conversation and to nobody else. `CALL_UPDATE` says who is being called; `VOICE_STATE_UPDATE` without a guild says who is there, and without a channel who left. The last one who leaves ends it: the message is completed (`MESSAGE_UPDATE`), then `CALL_DELETE`. Joining, on any device, stops the ringing on all of them. Closing the conversation, leaving the group or blocking the other one leaves the call. Whoever is added to a group is told of its call, without being called. Someone who connects with capability bit 12 receives the `CALL_CREATE` of the calls going on right after `READY`, ringing included; the others ask (13).
**REST** (U): `GET /channels/{id}/call` answers `{ringable}`, asked before calling, since operation 4 is refused in silence; `POST …/call/ring {recipients}`, everybody else when `null`, only from within the call; `…/stop-ringing {recipients}`, oneself when `null`, others only from within the call. Our server only rings at friends, at those who wrote in the conversation at least once, and in groups: anybody of a common guild may write to someone, not make their telephone ring. It rings for `voice.ring_seconds` (30), tells nobody that someone blocked who calls, and takes 6 new calls a minute, 15 rings in five minutes, and 4 in two minutes for the same person. Official: `PATCH /guilds/{id}/members/{id} {mute, deaf, channel_id}`.

**Voice WebSocket**: `wss://{endpoint}?v=8`. Ours is `host/voice`, on the HTTPS port.

| Way | JSON operations |
|---|---|
| Client → server | 0 identify `{server_id, user_id, session_id, token, max_dave_protocol_version: 1}`, plus `channel_id`, `video`, `streams` (U), which our server never requires (without `video: true` it sends no video, which anybody could otherwise fill the line of the others with, and it only gives numbers to the `streams` offered); 1 select `{protocol: "udp", data: {address, port, mode}}`, plus `codecs` (U), H.264 being the only video our server passes on; 3 heartbeat `{t, seq_ack}`; 5 speaking `{speaking, delay, ssrc}`; 7 resume `{server_id, session_id, token, seq_ack}`; 12 video (U); 15 wanted `{any, "<ssrc>": 0–100}`; 23 and 31 `{transition_id}` |
| Server → client | 8 `{v, heartbeat_interval}`; 2 `{ssrc, ip, port, modes, streams}`; 4 `{mode, secret_key, dave_protocol_version, …}`; 5; 6 `{t}`; 9; 11 `{user_ids}`; 12, 14, 15 (U); 13 `{user_id}`; 21 `{transition_id, protocol_version}`; 22 `{transition_id}`; 24 `{protocol_version, epoch}` |

**DAVE messages** are binary. Server: `u16 sequence, u8 op, body`; client: `u8 op, body`.
25 external sender; 26 bare KeyPackage; 27 `u8` 0 add or 1 revoke, then a vector; 28 commit, then welcome if any; 29 `u16 transition`, commit; 30 `u16 transition`, welcome.

- After op 1 the server sends 4, 11, 25, in that order, then the last 5 and 12 of the others. It sends no media to someone who has no key yet.
- The first commit naming exactly the open proposals wins. 22 leaves when all have answered 23 or 31, or after 2 s.
- **One transition at a time**: arrivals and departures wait for the current 22, then leave together. A transition already announced is never dropped.
- A revocation goes only to those who received the proposal.
- **A refused commit**: op 31 before 23. From fewer than half of the others: only the reporter is removed and added again. From half or more, or with no valid commit in 5 s: a new group for all (24, epoch 1), proposed once everybody has sent a key package, or after 2 s. Its author, or those who were asked for a commit and gave none, are then the last whose commits are taken, without being expelled. Among three people one is exactly half of the others: whoever was at fault last is not believed alone. Op 31 after 23 only means "cannot decrypt" and accuses nobody. When only a few refuse, another author is preferred once. Each person has 6 refusals a minute; the next ones only count as an answer.
- **Key packages are counted**: one is due when arriving, after 24 and after 31. An older one may still be on its way when another is asked for: only the last one is used, or what there is after 2 s.
- **A key package that members could not add is refused**: a key that is not a point of the curve or that someone else already has, capabilities that miss ours or are cut. One of them in a proposal would keep everybody from committing. The key of whoever made the group is only known to its members: a copy of it costs one wait of 5 s.
- What someone says of their sound and video (5, 12) is passed on 60 times at once, then twice a second. The rest is dropped: it would fill what is kept for the others, who would have to join again.
- One person left: 24 with epoch 1, then 21 with transition 0.
- The MLS group is the channel; for a stream, `rtc_server_id - 1` (U).
- A token waits 60 s, an interrupted connection 30 s, during which sound goes on. Someone shown in a channel without a connection for 60 s leaves it.
- Resume below 4000 and on 4015; ask the main gateway again on 4006 and 4009; wait for a move on 4014; stop on 4004 (after the three attempts above), 4011, 4012, 4016, 4017, 4020, 4021, 4022. Another code: resume. A cut between op 1 and op 4 loses the session, since neither is said twice.
- Our server says what makes someone leave (a permission, a channel or a guild less) before it says that they left.
- A server that closes with a code reads to the end first: gone with something unread, the system throws the code away and the client resumes.

**UDP**, 443 by default (`voice.port`, `voice.address`):
`RTP header + CSRC + 4-byte extension preamble (clear) | extensions + DAVE frame (sealed) | tag 16 | counter u32`

- Modes `aead_aes256_gcm_rtpsize` (preferred) and `aead_xchacha20_poly1305_rtpsize`; nonce = counter, then zeros. Of RTCP, 8 bytes stay in clear.
- Both directions share `secret_key`: our server counts from 2³¹ and clients below, so a nonce never serves twice. The session is renewed before either half ends. Between us, a counter of the wrong half or already seen is refused. How Discord counts is unknown: there, the client accepts any counter and leaves repeats to the RTP sequence numbers.
- Discovery of 74 bytes, ping of 8 (U); eight bytes that mean nothing to us come back unchanged. Opus 48 kHz stereo, type 120, 20 ms; five frames `F8 FF FE` before silence.
- Video (U): own SSRC and retransmission SSRC for each quality, NACK, PLI, receiver reports, transport feedback every 100 ms. See [How pictures travel](#how-pictures-travel).

**Ours only**, used when op 2 announces it in `turbocord: {proof, tunnel_token}`, never sent to Discord:

- `any_video` in op 15: the same as `any`, for videos alone. We send 0: otherwise a camera that turns on would be sent to everybody until each one answers;
- a proof of 16 bytes, different for each address, at the end of the address field of the discovery answer repeated in op 1 as `data.proof` (hexadecimal). Only for a request that asks for it, with a 1 where the proof goes: some clients trim the zeros at the end of the address instead of stopping at the first one;
- a tunnel, below.

### Where UDP is blocked

A WebSocket at `{endpoint}/tunnel`, on the HTTPS port, carries the same datagrams, sealed the same way, discovery included, one per binary message. Its first message is the text of `tunnel_token`, which opens the tunnel of that session only. There is one per session: a newer one closes the former. It is only another address for the relay, which applies the same rules to each packet; pings are answered there only once the packets go there. Discovery answers `0.0.0.0` and port 0: an op 1 with port 0 means the tunnel.

- **When.** Joining: after three questions without an answer, 1.4 s, while UDP goes on being asked; the first way that answers is taken, and nothing after 15 s is `NoRoute`. During a call: our server is asked every 2 s instead of 5, and three answers missing open a tunnel, thus after 5 s at most. The server sends wherever the last sealed packet came from: no message says that the way changed, and the call, its keys and its counters stay the same.
- **Coming back to UDP: yes.** A tunnel delivers in order, so that one lost packet delays all those behind it, and a laptop goes from an office to a home. From the tunnel, UDP is asked after 30 s, then twice as rarely each time, up to 5 minutes, and at once when the network changes or the computer wakes up. Five answers in a row are needed; the tunnel stays until something comes back by UDP. A UDP that does not hold is asked again later and later, for the sound not to go back and forth.
- **Late sound is dropped, not queued.** What waits more than 0.2 s leaves the queue, the oldest first (`rtp::tunnel`). That is not enough: the system, and a proxy on the way, would take seconds of sound that cannot be taken back. So each side sends a ping of the WebSocket every 0.1 s of sound; when one takes 0.25 s more than usual to come back, nothing more leaves until all have, then what is still fresh does.
- **Video** goes through too, at 1.5 Mb/s at most each way, sound excluded: enough for a readable screen. It is not refused, since whoever has only this way would see nothing at all; it is lower because each packet goes through TLS and whatever stands on the way, and because one late packet delays the sound behind it.
- **Limits.** Sound and video are counted by the relay as over UDP. A tunnel takes 1000 messages a second and closes beyond, 2048 bytes each; it closes after 30 s of silence, and with the call. Opening one counts with the connections of its address.
- **Discord has none**: there, `NoRoute` says that the network blocks voice.
- **With a proxy in the system**, which UDP would go round, only the tunnel is used, from the start. On Discord, `Endpoints::is_behind_proxy` tells that the sound will not go through it: said before joining, until the user agrees once.

## Video

Built in `turbocord_video`, `client::voice`, `server::voice` and `core::shows`, and drawn by `crates/app/src/calls`. **The tables below say what was tried, and what was only compiled.**

**One way for all pictures.** `Recording` (captures and encodes) → `Sender::video` → the server → `Receive::video` → `Watching` (decodes) → `VideoFeed`, which a view draws. Types go from one to the next field for field; `crates/core/tests/video.rs` holds them together with an invented screen and codec, and `crates/core/tests/calls/shows.rs` with whole calls.

- **Pictures** are H.264 without any that refers to a later one, constrained baseline profile from Cisco's codec, up to High from those of the systems, units separated by start codes, parameter sets with each whole picture, 1 MiB at most. Time counts in 1/90000 of a second.
- **Losses are the business of the connection.** It asks for what is missing, then for a whole picture, and gives nothing after a hole until it comes. So a decoder only sees pictures in order. It asks for a whole one itself when it starts, or when what it was given is damaged (`ask_keyframe`); the connection repeats that until one comes.
- **What is not seen is not received.** A view holds a `VideoFeed` with the size at which it draws; without it the wish (op 15) is 0, no packet comes, and the decoder is given up. A sender whose qualities nobody watches (`VoiceEvent::Wanted`) keeps its screen or camera open, encodes nothing, and sends nothing.
- **Two qualities** for a camera, one for a screen. The small one is half as wide and high, for a fifth of the bitrate. The server passes to each viewer the one asked for, and changes over at a whole picture.
- **Rate.** `VoiceEvent::Bitrate` says what the network carries; `core` lowers it to the limits below and hands it to `Controls::bitrate`. The encoder obeys at once. When it is not enough, a screen gives fewer pictures (text stays sharp), a camera smaller ones.
- **A stream** (see [below](#streams)) is a connection of its own (`Target::stream`), next to that of the channel, which must stay. Its loss does not end the call. The sound of a screen belongs to `audio`, as a second source next to the microphone, and is sent on the stream with the flag 2 of op 5.
- An op 12, even empty, comes before any video is sent or received (U): Discord closes the connection otherwise.

**Limits** (`Instance::video_limits`), always lowered by the client, and counted by our server too:

| | Screen | Camera |
|---|---|---|
| Our server | What its owner decides, told in `READY` as `video_limits {width, height, framerate, bitrate}`; without it 1920×1080, 30 a second, 4 Mb/s | The same, at most 1280×720, 30 a second, 2.5 Mb/s |
| Official Discord | What was paid for, see below: from 1280×720, 30 a second, 2.5 Mb/s, to 2560×1440, 60 a second, 12 Mb/s | 1280×720, 30 a second, 2.5 Mb/s |

For Discord, the size is the one its help gives to everybody ("[all users can stream up to 720p/30fps](https://support.discord.com/hc/en-us/articles/360040816151-Go-Live-and-Screen-Share)"), and what its developer documentation calls the full quality of a camera. It gives no rate that we found: those here are our choice, enough for each size. More is what Discord sells, and comes only with what the account (`premium_type`) or the server of the call (`premium_tier`) was paid for, the better of the two:

| | Screen |
|---|---|
| Nothing, or Nitro Basic | 720p, 30 a second |
| Server of level 1 | 720p, 60 a second |
| Server of level 2 or 3, Nitro Classic | 1080p, 60 a second |
| Nitro | 1440p, 60 a second |

Only the first line comes from Discord's help. The boosts are as members of its forum quote them, and Nitro says "HD video streaming" without a number: 1440p is a careful guess. The permission is `STREAM` for screens and cameras alike; private calls have none.

### Streams

A shared screen is a call next to that of the channel: its own numbers, its own encryption group, and only its author heard and seen in it. `server::voice::streams` makes them, the same way in a guild and in a private call: `may_share` is the only place that tells them apart, and everybody may share in a private call.

- **Who may.** To share, one has to be in the channel, from that very connection to the main gateway, with the permission `STREAM`. To watch, one has to be in the channel. Both are looked at again each time a place, a role or a channel changes: whoever leaves the channel leaves its streams, and a stream ends when its author leaves, moves or loses the permission.
- **Answers.** Operations 18 and 20 give `STREAM_CREATE` then `STREAM_SERVER_UPDATE`, or `STREAM_DELETE` with a reason: `invalid_channel`, `unauthorized`, `stream_ended`, `stream_full`. Asked twice, they give another way in to the same stream. `STREAM_UPDATE` tells the author and the viewers who watches and whether it is paused. `self_stream`, in the voice states, tells the others.
- **Silence.** A stream that nobody connects to within 60 s, or whose connection does not come back in 90 s, ends. Someone muted by a moderator is not heard through the sound of their screen either.
- `rtc_channel_id` is our encryption group, one less than `rtc_server_id` (U): both ways of finding it agree.

### How pictures travel

**Cut and put together** (`rtp::h264`). RFC 6184, mode 1: small units leave together, large ones in parts of 1120 bytes, so that a datagram stays under 1200. A picture is encrypted first, whole. DAVE leaves in clear the parameter sets and the first bytes of each slice, which is what cutting, putting together and finding a whole picture need. The library of the encryption has no room for a picture of more than about 15 slices, which is then not sent: encoders must make few.

**Losses are repaired on each side of the relay**, not from one end to the other. What is missing is asked for 10 ms after it shows, up to 40 where packets often overtake one another, then every one and a half round trips. The relay asks the author once for everybody, keeps the last 1024 packets of each quality, and sends them again, on the SSRC of repairs, to whoever asks. The client gives up after 0.45 s and asks for a whole picture. The last packet of a picture leaves twice when nothing follows within 0.1 s: on a screen that stands still, nobody would know that it was lost.

**Whole pictures** cost ten times the others. One is asked for at most once a second for each quality, whoever asks, by the relay as by the client. Someone who arrives within half a second of the last one gets it from the memory of the relay.

**Numbers are written again for each viewer.** What was not sent on purpose, another quality or a video not looked at, is not taken for a loss.

**Rate** (`rtp::Estimator`, the same on the client and on the server). Each side tells every 0.1 s when each packet came. The shortest delay of each report is compared with the usual one: a queue delays every packet, a late thread or a disordered network only some. Over 50 ms more, or 10 % of losses, the rate goes down at once; it goes up by a third each second, by 6 % near the rate that was too much. A screen that stands still proves nothing, and changes nothing. Packets leave at 2.5 times that rate at most, so that a whole picture does not fill the queues that the sound goes through.

**The relay adapts to each viewer:**

- a camera has two qualities. The best one goes to whoever asks for more than 50, draws it larger than the small one, and has the line for it. When the small one had to do, the best one is tried again after 10 s, then twice as rarely each time;
- a screen has one. The author is told (REMB) how much is worth sending: what the slowest viewer can take, but never less than half of what the fastest can. A viewer slower than that sees pictures skipped until the next whole one, which is not asked for on their behalf more than once every 3 s;
- each viewer has a queue of one second at most. Beyond, all of it is dropped, and they go on from the next whole picture;
- all videos together may use nine tenths of `total_mbps`, shared between those who watch. Whoever needs less leaves the rest to the others. A new viewer of a screen is refused when everybody would be left with less than 0.6 Mb/s; cameras are only seen less well.

**Sound first.** It never waits in the queues of the videos, and the last tenth of `total_mbps` is refused to them. A second thread, `voice-video`, spreads the packets and repeats the requests. It sleeps for as long as nobody sends video.

**Assumed for Discord (U), never tried there:** the numbers of the header extensions; an empty playout delay on each packet; H.264 with types 103 and 104; `content_type` 1 for a screen; that its servers write numbers again as ours do. The bitrate of the browser reports (REMB) is followed when it comes.

### The codec of Cisco

Cisco pays the patent fees of H.264 for the file it builds itself, on four conditions: each user downloads it from Cisco, can turn it on and off, reads "OpenH264 Video Codec provided by Cisco Systems, Inc." where they do so, and finds its whole licence there. Hence:

- **Asked first, never by itself**: only when a video cannot be shown or sent for lack of a codec, or from the settings. The question names Cisco, the host and the size (0.5 to 0.6 MB), and shows that sentence. Saying no changes nothing else: the pane says why there is no picture.
- **Being on the disk is being turned on.** The switch in the settings downloads or deletes the file, in `codecs/` of the data directory. It is never part of our packages.
- **Where from**: `https://ciscobinary.openh264.org`, no other host. That is one more in rule 6 of [ARCHITECTURE.md](ARCHITECTURE.md).
- **Which file**: version 2.7.0, one file for each kind of computer that we publish for. The SHA-256 of the archive and of its content are in the source (`crates/video/src/openh264.rs`); the content is checked again before each use. A new version of Cisco waits for one of ours: when a hole is found in it, that is a release to make at once.
- Tried here: the four archives were downloaded and have these hashes, those of the content being the same as in the crate `openh264-sys2`. The one for Linux was downloaded by the application itself, after its question, and the stream that waited for it started at once; then it was deleted from the settings, and the question came back.

Whether what remains of the H.264 patents allows using the codecs of the systems from a free program was not looked at by a lawyer. It is what browsers do.

### The process that decodes

**Our own program with an argument** (`--turbocord-decode-video`), as for compiling plugins, not a second one. An update renames one file, an AppImage and a macOS bundle hold a single one, and two programs of different versions can never meet: the version goes with the argument. On Linux `/proc/self/exe` is started, the very file that runs, even if a package replaced it. In exchange each process maps a large program, whose pages are shared. Out of an example of 6 MB, a decoder has 19 MB of its own at 720p and 37 MB at 1080p; out of the application itself, 20 MB at 720p.

One process for each video, so that a hostile one can neither stop nor read the others. It gets two pipes, opens its codec, **gives up its rights, and only then reads the first byte of a stranger**. If a right cannot be given up, it stops: no video rather than an unprotected decoder. It is started again when it dies, three times a minute at most, then the pane says that the video cannot be decoded. It is ended when a picture takes more than 5 s. The application checks the size of each picture that comes back and nothing else. It is stopped with its pane, or as soon as that is hidden.

**It tries itself first.** Before giving up its rights, it decodes a small picture that this program holds, for the codec to load all that it needs; afterwards another one, larger. Only then does it say that it is ready. A codec of a system that cannot work without those rights is thus never chosen: the one of Cisco is. Parameter sets are read before any codec sees them: a size beyond 3840 × 2160, or more than 8 bits, is refused.

**What comes back** goes through a pipe, in three planes (less than half of the bytes of what is drawn), already as small as it is shown, and only when something changed. The application turns it into what GPUI draws. Shared memory would save a copy, and would let a decoder change a picture while it is read.

| System | What it can still do |
|---|---|
| Linux | Read its first pipe, write its second one, take memory up to 768 MB, never to be executed. Everything else ends it: seccomp has a list of about twenty calls, none of which opens anything, so that Landlock would forbid nothing more. With a codec of the graphics card (VA-API), also the calls to the devices that it already opened, an error instead of its end, and twice that memory, without counting what it shares with the driver |
| Windows | In an AppContainer without any capability: neither our files nor the network, except this program and Cisco's library, opened to it by name (one line added to the rights of these two files; Windows also keeps a folder named after the container in the profile of the user). In a job of one process and 768 MB; no memory to be executed. Where the container cannot be made, it lowers itself instead: no privilege, the lowest integrity, the same job. It then writes nowhere and starts nothing, but **may still read and use the network** |
| macOS | `sandbox_init` with nothing allowed but computing. With VideoToolbox, also its services (`com.apple.coremedia.videodecoder`). The function is marked as deprecated, and browsers still use it. **Its memory is not bounded** |

Seen working: Linux with OpenH264, where a test asks the process to read a file, write one, connect and start a program, all refused. **Windows and macOS are compiled only**; the same test is there for the CI to run on them, and says what is left. VA-API was never run: this machine has no graphics card. Encoding stays in the application: it only reads our own pictures.

### Capturing and encoding

| | How | Tried |
|---|---|---|
| X11 | Our own code: the server says when something was drawn (Damage), and only then is the picture read, through memory shared with it. Windows are read behind others (Composite), and are known by their number and their program: once a program left, the server gives its numbers to another one | In a virtual screen: moved, hidden, resized, minimized, closed |
| Wayland | The portal of the desktop, which asks the user, then PipeWire, looked for at that moment only. Pictures come in shared memory, not from the graphics card | Against a portal written for the tests and a real PipeWire 1.0; no desktop |
| Windows | Graphics Capture (Windows 10 2004), by `moq-video`. Without Media Foundation (editions N), nothing | Compiled only |
| macOS | ScreenCaptureKit from macOS 13, cameras from 14, by `moq-video`. Older ones only watch | Compiled only |
| Cameras | V4L2, AVFoundation, Media Foundation, by `moq-video` | Never: no camera here |

- **Encoders**: VideoToolbox, Media Foundation, NVENC or VA-API if one of them encodes a grey picture, else Cisco's. Only Cisco's was run. No whole picture unless one is asked for, or a page is replaced.
- **For a screen, the mode of OpenH264 made for it**: on a page that scrolls at 1 Mb/s, 37 dB instead of 28, for twice the work. On a film both are equal.
- **Fewer pictures, or smaller ones**, below 0.045 bit for each point: 1080p goes down from 30 a second under 2.8 Mb/s, never below 5. A camera goes to three quarters, a half, then three eighths, after a second of too little; it comes back after five seconds of enough.
- **What does not move** is encoded again four times a second for a second and a half, for it to get sharp, then once a second, for whoever lost the last packet to learn it. That is 1.3 % of a processor at 1080p, and nothing is drawn at the other end.
- **A window that is being resized** keeps its last picture until it stays the same for a quarter of a second: each size takes another encoder and a whole picture.
- **`moq-video`** (=0.22.11, MIT or Apache-2.0) changes every few days: one version, inside `crates/video` only. It cannot be built without `jpeg-encoder`, whose licence `deny.toml` does not allow and which we never call: [an empty crate](../vendor/jpeg-encoder/README.md) stands for it. Its own way to PipeWire would link that library, without which the application would not start: ours looks for it.
- **The application starts everywhere it did**: nothing of PipeWire, VA-API or NVIDIA is linked; on macOS three frameworks may be missing, on Windows Media Foundation too (`crates/app/build.rs`).

### The sound of a screen

`turbocord_audio::share`: one program, or the whole computer, **always without what the call plays**. Where that cannot be done, there is no sound and the reason is said, rather than an echo.

| System | How | Tried |
|---|---|---|
| Linux | Each program that plays is recorded by itself, at the entrance of its speaker, through PulseAudio or PipeWire's door for it, and mixed; ours is not asked for. Without a sound server, nothing | With PulseAudio 16 (in the tests) and PipeWire 1.0 (by hand): two programs on two speakers, and a call that is not heard |
| Windows | Process loopback, ours excluded with the programs that we started. Windows 10 2004, documented from Windows 11 | Compiled only |
| macOS | ScreenCaptureKit from macOS 13, which leaves us out | Compiled only, apart from the rest |

`Offer::process` tells the program of a window. A desktop under Wayland does not say which one was chosen: only the whole computer can then be heard, which is to be asked for, never assumed. Opus, stereo, 128 kb/s; five frames of silence, then nothing, when nothing plays.

## Security

1. A voice token goes only to the instance's own host, or to `*.discord.media` for Discord, always over `wss` there. It opens one session within 60 s, for one user and channel, then only resumes that session. It is the exception of rule 1 of [ARCHITECTURE.md](ARCHITECTURE.md).
2. Nothing is captured without a click. Muting closes the microphone. What is shared stays visible, and is for the people of one channel: it stops with the call, when we go or are moved to another channel, and when the computer goes to sleep, while the call itself comes back.
3. No sound leaves before the DAVE key is ready. Version 0 is refused, whatever the server says. The list of people comes from the MLS group.
4. **What encryption does not promise**: whoever runs a server can still add a visible participant or answer in someone's place. Only comparing the 30-digit code by another channel shows it. The code changes at each arrival or departure.
5. The relay enforces Connect, Speak, Video, mute, bitrate and SSRC on each packet. It rebuilds header extensions, forwards no RTCP, and limits joins, op 5, 12 and 31. What a viewer can make it send again is half of what they watch (or of 2 Mb/s, when that is more), whatever they ask and whatever they say of their line, and one whole picture a second; 200 reports a second are read. A sender has one and a half times `video_kbps`, and as many packets as that takes: small ones cost as much work as large ones. The size of a video is only what its author says: the relay cannot see it, and it is the rate that costs. Without a token, or for a channel that one does not see, nothing says who is there.
6. It only sends to an address with the same IP as the WebSocket, or that repeated the proof. This also holds when an address changes. Strangers get silence, repeated counters are dropped.
7. The client sends sound only to an address that answered its discovery, and bounds every number a server gives (heartbeat, list sizes, picture size).
8. No token, `secret_key` or MLS content in logs or the inspector.
9. UDP does not follow the system proxy. With a proxy set, only the tunnel is used on our server; on Discord, the application asks before connecting.
10. Packet and MLS readers contain no `unsafe`, never panic (`panic = "abort"` would stop everything) and are fuzzed.
11. On Discord: real name, only on a click, only the quality that every account has.
12. A video is only looked into by the process that decodes it. No picture in logs or the inspector.

## The key to talk, and a computer that stays awake

In the window, any key serves, or the middle and side buttons of the mouse. It is let go with the
window's focus, and as soon as Command is held, since macOS then never says that a key comes up. While
another program is in front, it is followed only if the user turned that on, during a call where we have
not muted ourselves (and on the settings page, to try it): someone muted by a moderator is still followed,
and not heard. The system is then asked every 15 ms for the state of that key: no hook, no log.
Only the key opens the microphone: neither the end of a test nor the choice of push to talk leaves it open
for the time that follows a key let go.

| System | How | Tried |
|---|---|---|
| Windows | `GetAsyncKeyState`, one key. It says nothing over a program run as an administrator | Compiled only |
| macOS | `CGEventSourceKeyState`, one key, once the user agreed under Input Monitoring. The system asks when the option is turned on, never before | Compiled only |
| X11 | `QueryKeymap`, which gives all the keys at once: the bits of ours are read, the rest is dropped. For the mouse, the state of its buttons | In a virtual screen |
| Wayland | GlobalShortcuts portal (KDE Plasma, GNOME 48, Hyprland): the desktop asks which key, and tells when it is held. Elsewhere, the page says that the key only works in the window | Against a portal written for the tests |

During a call the computer does not go to sleep by itself; its screen may, and the user still can. Linux:
the session manager of GNOME, else `org.freedesktop.PowerManagement.Inhibit`, else the Inhibit portal,
else systemd. Windows: `SetThreadExecutionState`. macOS: an activity of `NSProcessInfo`. An update that is
ready waits for the end of the call to offer a restart.

Closing the window during a call leaves the microphone as it is. A notification says so each time, and
the icon next to the clock can mute and hang up.

## Budget

Measured on a shared 2.6 GHz Xeon without sound card. Sound: `crates/audio` through PulseAudio 16 and PipeWire 1.0 playing into nothing, its crates at `opt-level = 2`. Server: as released, on loopback, 29 December 2026 (`measure_fifty_people` and `measure_ten_viewers` in its tests). The lines about the whole application: as released, the same day, in a virtual screen with software rendering, PulseAudio playing into nothing and Cisco's codec; the percentages are of one core, on a machine that did little else.

| | Limit | Measured |
|---|---|---|
| Microphone to speaker, network excluded | 80 ms; 110 ms with cleaning | 79; 108 |
| Client, talking | 4 % of a core; 9 % with cleaning | 4.3–4.4 %, slightly over; 7.6 % with 3 people |
| Client, 25 people talking | 18 % | 15–16 % |
| Of which the connection alone, one other person | | 0.6–0.8 % at level `s`; 2.5 MB |
| Client, muted | – | 1.2 %; nothing when deafened too |
| Sharing a screen of 1920×1080 at 720p30, software | | 36–54 % of a core: 1.6 ms to capture a picture, 10–16 to make it smaller and encode it |
| The same at 1080p30 | | 35–77 %: 1.6 and 11–28 ms |
| Watching 720p30, 1080p30, software, not drawn | | 14–18 %, 24–32 %: 3.2–4.4 then 6.6–7.4 ms to decode a picture, 1.3–1.6 then 2.6–3.2 to bring it back; ready 5 to 13 ms after it is given |
| A shared screen where nothing moves | | 1.3 % to send, 0.4 % to watch |
| The whole application at rest, without a call | | 0.4 %, 63 MB of its own; 0.5 % and 77 MB after a quarter of an hour of calls and videos |
| In a call with two people who talk, without video | | 12–17 %: 8–9 for the sound with its cleaning, 0.5 for the network, the rest to draw who talks and the timer; 9 % muted; 68 MB |
| Sharing 720p30 from a screen of 1920×1080 where a third moves, one viewer | | 52 %, call included: 32 to capture, make smaller and encode; 78 % with our own picture on the page, without a graphics card; 96 MB |
| The same while nobody watches | | 19 % |
| Watching 720p30, call included | | 55 %, of which 35 to draw the window without a graphics card (12 pictures a second at most), plus 11 % and 20 MB for the process that decodes |
| The same in a pane that is not on screen | | 18 %, as in a call without video, and no process |
| After the call | 0 % | no thread left |
| Sound invented, for a voice | 1 % on a clean network, 5 % with 5 % loss | 0 %; 0.7–1.0 % |
| Client memory | +20 MB sound, +50 MB video | 7–17; 32–40 |
| Client program | +5 MB for sound | 3.6 MB for a program with nothing else |
| Server, 50 people, 3 talking | 15 % of a VPS core, 20 MB | 2.6 %, +9 MB, all the sound delivered |
| Server, 10 people, 3 talking | | by UDP 0.7–0.8 %; all of them by a tunnel, without TLS, 2.9–3.9 % |
| Server, one screen, 10 viewers | | 2.1 % and 19 MB for 35 Mb/s received by all of them, invented pictures of 3.5 Mb/s, every one delivered; 0.1 % when nobody looks |

**The tunnel** (`measure_ten_people_in_tunnels`, on the shared machine): it adds 0.3 ms on loopback. On a line of 40 ms there and back that loses 5 % of the packets each way (`scripts/try-network.py`), the sound waits 90 to 145 ms before it is played instead of 35 to 50 by UDP, and 0.5 to 1.2 % of it is invented instead of 5 %: the connection sends again what is lost. At 160 ms there and back it waits 170 to 365 ms, 3 to 5 % of the packets are dropped and 6 to 7 % of the sound is invented.

Bandwidth (calculated): 14 Mb/s for 50 people in voice; 43 Mb/s for one 4 Mb/s stream with 10 viewers, 107 with 25.
Defaults: 25 people per channel, 100 per server, 64 kb/s sound, 1080p30 at 4 Mb/s, 80 Mb/s in total; 10 screens at once, 3 in a channel; video is lowered, then refused, before voice suffers.

**Levels of optimisation.** With everything at `s` and `lto = "fat"`, the limits above are exceeded: 6.5 %, 11 % and 22 to 24 %. Raising chosen crates is enough, contrary to what was first measured: the crates of the Fourier transform and ours must be among them. In microseconds for 10 ms of sound (100 is 1 % of a core), and the size of the example `talk`, all before the effort of the encoder was lowered from 9 to 7:

| Release profile | Microphone, all cleaning | 25 people heard | Size |
|---|---|---|---|
| `s`, `fat` (before) | 420 | 1315 | 2.50 MB |
| **`s`, `fat`, these crates at 2** (today) | 208 | 684 | 3.56 MB |
| `s`, `fat`, these crates at 3 | 208 | 676 | 3.63 MB |
| all at 2, `fat` | 212 | 672 | 3.18 MB |
| all at 3, `fat` | 210 | 676 | 3.25 MB |
| `s`, `thin`, these crates at 3 | 216 | 748 | 3.90 MB |
| `s`, `off`, these crates at 3 | 304 | 765 | 3.91 MB |

Adopted: `[profile.release.package]` puts `opusic-sys`, `neteq`, `sonora`, `sonora-aec3`, `sonora-agc2`, `sonora-common-audio`, `sonora-fft`, `sonora-ns`, `sonora-simd`, `nnnoiseless`, `earshot`, `rustfft`, `realfft`, `easyfft` and `turbocord-audio` at 2; everything else stays at `s`. For pictures, `fast_image_resize`, `yuv`, `moq-video` and `turbocord-video` too: 27 ms for each picture shared at 720p became 14. On the whole application for Linux, built both ways on 29 December 2026, that was 52.02 MB instead of 51.61, and 15.7 MB instead of 15.5 once compressed with `xz`. With calls, video and their windows: 55.9 MB, and 16.9.

## Steps

Tests run on loopback, with the real server, two or more `Core`, a synthetic microphone (one tone per person) and a UDP forwarder that loses, delays and reorders from a fixed seed. CI checks counts and generous ceilings; CPU limits are measured on one known machine.

1. **Relay** (built). `rtp`, `server::voice`, states, permissions, moving and disconnecting, limits, Docker and the guide. AFK channels and events in a voice channel are not there. *Done when* unmodified discord.js, current `libdave` and `davey` hear each other through joins, resume, revocation, a commit that everybody refuses, a member who never answers and false op 31; the readers survive fuzzing.
2. **Connection.** `client::voice`. *Done when* two clients exchange every frame, survive a cut and a null endpoint; a missing key is reported as an error. **Done** for sound, against a small server of its own tests (`crates/client/tests/voice`), then against `turbocord-server` and next to discord.js.
3. **Sound and channels.** Devices, microphone test, voice threshold, push to talk in the window, muting oneself or one person, volumes, sounds for joining and leaving, computer kept awake, user limit, licence notices, macOS microphone text. *Done when* each tone comes out at the others', under 1 % of sound invented on a clean network and under 5 % with 5 % loss. **Built**; the permissions asked by macOS were never seen: `crates/core/tests/calls` has up to four applications hear one another, through moves, moderators, cuts, a restarted server and 5 % of loss each way.
4. **Real life.** Moving and disconnecting people, limits, WebSocket fallback, global push to talk where the system allows it, Docker (`443:443/udp`), firewall, guide (UDP 443 may already belong to a proxy with HTTP/3). *Done when* a call works with UDP blocked. **First release: voice channels.** **Built**: moving and disconnecting, the tunnel, the key to talk everywhere, hosting (`turbocord-server check`, files and guide). Calls with UDP blocked from the start and midway are in `crates/core/tests/calls`; `scripts/try-network.py` tries them between network namespaces, behind a NAT and on a line that delays, loses and blocks.
5. **Calls.** Ringing, answering, refusing, groups, blocked people, answered on another device. *Done when* two accounts call each other, one restarting midway. **Built**: `crates/core/tests/calls/private.rs` does that, and more: a group, a call from another instance during the first one, a server that stops while it rings. Tried by hand on Linux, in a virtual screen, with invented voices. Nobody has tried it on Discord, nor heard the ring on real speakers.
6. **Watching.** H.264 in a pane, keyframe on loss, nothing received when hidden. *Done when* pictures of a recorded file match at 0 and 2 % loss, and damaged video only stops its own pane. **Built**: `crates/server/tests/server/video.rs` has our client and server carry a clip, cameras and screens, with losses, narrow lines, tunnels and late viewers; `crates/video/tests/video` damages what a real decoder reads; `crates/core/tests/calls/shows.rs` hides a stream, shows it again, and restarts the server under it.
7. **Sending the screen**, then its sound. *Done when* a virtual screen arrives and the rate follows the simulated link. **Built**, and tried by hand between two windows: a screen, then a window of X11; its sound, played by one PulseAudio and heard from another one; the server restarted meanwhile; the window closed, and sharing stopped from the icon next to the clock; a line of 0.5 Mb/s, then of 0.2. At 0.2, voices included, the picture of the viewer stood still for as long as that lasted, and the one who shared was told that the connection was slow; the viewer was told nothing.
8. **Camera.** Two qualities, a grid. *Done when* each viewer receives only the quality asked for. **Built**: a small tile takes the small quality, and the best one is then not even encoded. Tried with invented cameras and with a window taken for one, never with a real camera.
9. **Later.** Stage channels, AV1, YUV texture in GPUI, telling a viewer that the network is too slow, answering a call with the camera on.

## To be tried by the owner

- **Discord, with a real account of your choice**, after the usual warning: joining, being heard by an official client, a private call, watching, then sharing. No automated test contacts Discord. Until then these are announced as untested.
- Real microphones, Bluetooth headsets, echo in a room.
- Windows, macOS, Wayland: permissions, devices, capture, a real graphics card, a camera; `cargo run --release -p turbocord-video --example share` says what works and what it costs. On Windows and macOS, the process that decodes: the CI is to print what it can still reach.
- A real VPS: load, IPv6, Docker, UDP from other networks. IPv6 was never tried, not even on loopback: the machine that ran the tests has none.
- A network that really blocks UDP: a company, a hotel. Some also stop long WebSockets.

## Still open

1. macOS: `cpal` asks the system for two functions that only exist since 14.2, and we announce 11.
   Instead of a corrected copy, `crates/audio` defines those two functions itself, and refuses: the
   linker then asks the system for nothing. Checked on a program linked from Linux, by a test on
   macOS and when packaging. The CI has macOS 15 only: **nobody has started it on macOS 11 to 14.1**.
   If it fails there, the minimum goes up to 14.2.
2. macOS without an Apple certificate probably loses the microphone permission at each update.
   While it is refused, macOS probably gives silence instead of an error, which we could not tell apart.
3. H.264 has patents. Cisco's file settles it for those who download it; for the codecs of the
   systems, a lawyer was not asked. The owner decides before step 6 ships.
4. Unpacking Cisco's archive takes `bzip2-rs`, which has not changed since 2021. It only ever reads
   an archive whose hash is the expected one.
5. The codecs of the systems were never run by us, neither to encode nor to decode. On macOS,
   VideoToolbox may want more than the services that we allow to the process that decodes: it would
   then not be used, and Cisco's file be asked for.
6. macOS probably refuses the screen until the application is started again, once the user agreed;
   without an Apple certificate, probably after each update too.
