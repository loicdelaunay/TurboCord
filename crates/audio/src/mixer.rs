use crate::clip::{self, Clip, Listening, Track};
use crate::cue::{Player, Ringer};
use crate::decoder::{self, Buffer};
use crate::limiter::Limiter;
use crate::{Cue, Error, MAX_VOLUME, Ring, Source, decibels, loudness};
use neteq::api::clock::Clock;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// What is sent before a pause, to end on silence.
pub const SILENCE: [u8; 3] = [0xF8, 0xFF, 0xFE];
/// Samples in 10 ms, for both ears.
pub const TICK: usize = 960;

/// More than a channel holds: a server cannot make us use memory without end.
const MOST_PEOPLE: usize = 128;
/// Someone who sends nothing for that long is not speaking any more. In microseconds, as all below.
const PAUSE: i64 = 400_000;
/// Nothing more to play from them, when they did not say so.
const OVER: i64 = 1_000_000;
/// The same once they did: their next words start afresh, instead of waiting for the end of a pause.
const ENDED: i64 = 100_000;
/// Without playing for that long, what waited meanwhile is not worth hearing: it would only put
/// everything that follows late.
const STUCK: i64 = 200_000;
/// Their buffer is worth its memory no longer.
const GONE: i64 = 60_000_000;

/// A frame of someone, kept until the engine takes it.
pub struct Packet {
    pub source: Source,
    pub ssrc: u32,
    pub sequence: u16,
    pub timestamp: u32,
    pub data: Vec<u8>,
    /// When it came, on the clock of the mixer.
    pub received: i64,
}

struct Person {
    source: Source,
    buffer: Buffer,
    /// What was last applied: changes are spread over 10 ms.
    gain: f32,
    /// When their last frame came.
    last: i64,
    /// Being played. Otherwise nothing is spent on them.
    active: bool,
    /// They just started: their second frame may come a little late, and would leave a hole.
    starting: bool,
    /// Their last frame was silence, so that nothing is missing after it.
    ended: bool,
    /// The same, until something else is played.
    silent: bool,
    speaking: bool,
    level: f32,
}

/// Everybody's sound, and that of the application, into one.
pub struct Mixer {
    clock: Arc<dyn Clock>,
    people: Vec<Person>,
    volumes: HashMap<Source, f32>,
    cues: Vec<Player>,
    ringer: Option<Ringer>,
    /// The sounds that people play in the call, with their volume.
    effects: Vec<(clip::Player, f32)>,
    /// What someone here listens to, whatever the call.
    listening: Option<Listening>,
    /// It is over, to be taken.
    pub listened: bool,
    /// Ourselves, during the microphone test.
    own: VecDeque<f32>,
    own_ready: bool,
    output_gain: f32,
    pub output_volume: f32,
    pub deafened: bool,
    limiter: Limiter<2>,
    frame: neteq::AudioFrame,
    /// When something was last played.
    rendered: i64,
    /// Who started or stopped speaking, to be taken.
    pub changes: Vec<(Source, bool)>,
    pub heard: u64,
    pub invented: u64,
}

impl Mixer {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            people: Vec::new(),
            volumes: HashMap::new(),
            cues: Vec::new(),
            ringer: None,
            effects: Vec::new(),
            listening: None,
            listened: false,
            own: VecDeque::new(),
            own_ready: false,
            output_gain: 1.0,
            output_volume: 1.0,
            deafened: false,
            limiter: Limiter::new(),
            frame: neteq::AudioFrame::new(),
            rendered: 0,
            changes: Vec::new(),
            heard: 0,
            invented: 0,
        }
    }

    pub fn set_volume(&mut self, source: Source, volume: f32) {
        self.volumes.insert(source, clean_volume(volume));
    }

    pub fn play(&mut self, cue: Cue) {
        // Ten people arriving together need not make ten noises.
        if self.cues.len() < 3 {
            self.cues.push(Player::new(cue));
        }
    }

    pub fn ring(&mut self, ring: Option<Ring>) {
        match (&mut self.ringer, ring) {
            (Some(ringer), Some(ring)) if ringer.rings(ring) => {}
            (_, Some(ring)) => self.ringer = Some(Ringer::new(ring)),
            (Some(ringer), None) => ringer.stop(),
            (None, None) => {}
        }
    }

    /// A sound of the soundboard, unless we hear nobody.
    pub fn effect(&mut self, clip: Arc<Clip>, volume: f32) {
        // Nobody can fill a call with noise, nor our processor.
        const MOST: usize = 8;
        if !self.deafened && self.effects.len() < MOST {
            self.effects.push((clip::Player::new(clip, 0), clean_volume(volume)));
        }
    }

    /// Instead of the former one. The same again only tells that it changed.
    pub fn listen(&mut self, track: Option<Arc<Track>>) {
        let known = |listening: &Listening| track.as_ref().is_some_and(|track| Arc::ptr_eq(track, &listening.track));
        if !self.listening.as_ref().is_some_and(known) {
            if let Some(former) = self.listening.take() {
                former.track.stop();
            }
            self.listening = track.map(Listening::new);
        }
        // Stopped while it was silent: nothing will play that says so.
        if self.listening.take_if(|listening| listening.track.is_over() && !listening.sounds()).is_some() {
            self.listened = true;
        }
    }

    /// Whether the application itself has something to play: what does not depend on the others.
    pub fn has_cues(&self) -> bool {
        !self.cues.is_empty() || !self.effects.is_empty() || self.listening.as_ref().is_some_and(Listening::sounds)
    }

    /// They could not be played in time, for that reason.
    pub fn drop_cues(&mut self, why: Error) {
        self.cues.clear();
        self.effects.clear();
        if let Some(listening) = self.listening.take_if(|listening| listening.sounds()) {
            listening.track.fail(why);
            self.listened = true;
        }
    }

    pub fn anyone_speaking(&self) -> bool {
        self.people.iter().any(|person| person.speaking)
    }

    pub fn hear_oneself(&mut self, samples: &[f32]) {
        self.own.extend(samples);
        // The two devices do not run at the same speed.
        if self.own.len() > 2880 {
            self.own.drain(..self.own.len() - 1440);
        }
    }

    pub fn stop_hearing_oneself(&mut self) {
        self.own.clear();
        self.own_ready = false;
    }

    pub fn forget(&mut self, source: Source) {
        if let Some(index) = self.people.iter().position(|person| person.source == source) {
            let person = self.people.swap_remove(index);
            if person.speaking {
                self.changes.push((source, false));
            }
        }
    }

    pub fn receive(&mut self, packet: Packet) {
        if !decoder::readable(&packet.data) {
            return;
        }
        let silence = packet.data == SILENCE;
        let index = match self.people.iter().position(|person| person.source == packet.source) {
            Some(index) => index,
            None if silence => return,
            None => {
                self.make_room();
                self.people.push(Person {
                    source: packet.source,
                    buffer: Buffer::new(packet.ssrc, self.clock.clone()),
                    gain: self.volumes.get(&packet.source).copied().unwrap_or(1.0),
                    last: packet.received,
                    active: false,
                    starting: false,
                    ended: false,
                    silent: false,
                    speaking: false,
                    level: 0.0,
                });
                self.people.len() - 1
            }
        };
        let person = &mut self.people[index];
        if person.buffer.ssrc() != packet.ssrc {
            person.buffer = Buffer::new(packet.ssrc, self.clock.clone());
            person.active = false;
        }
        person.last = person.last.max(packet.received);
        person.ended = silence;
        person.silent |= silence;
        if person.speaking == silence {
            person.speaking = !silence;
            self.changes.push((person.source, person.speaking));
        }
        if self.deafened {
            person.active = false;
            return;
        }
        if !person.active {
            if silence {
                return;
            }
            // Time went by without reading it: what it expects next is out of date.
            person.buffer.empty();
            person.active = true;
            person.starting = true;
        }
        person.buffer.insert(packet.sequence, packet.timestamp, &packet.data, packet.received);
    }

    fn make_room(&mut self) {
        if self.people.len() >= MOST_PEOPLE
            && let Some(quietest) = self.people.iter().min_by_key(|person| person.last).map(|person| person.source)
        {
            self.forget(quietest);
        }
    }

    /// Notices who fell silent without a word: to call from time to time.
    pub fn check(&mut self) {
        let now = self.clock.current_time_us();
        for person in &mut self.people {
            if person.speaking && now - person.last > PAUSE {
                person.speaking = false;
                self.changes.push((person.source, false));
            }
        }
        self.people.retain(|person| now - person.last < GONE);
    }

    /// The next 10 ms.
    pub fn render(&mut self, output: &mut [f32; TICK]) {
        output.fill(0.0);
        let now = self.clock.current_time_us();
        let stuck = now - std::mem::replace(&mut self.rendered, now) > STUCK;
        for person in &mut self.people {
            if stuck {
                person.buffer.empty();
            }
            if self.deafened {
                person.active = false;
            }
            if !person.active {
                person.level = 0.0;
                continue;
            }
            if std::mem::take(&mut person.starting) {
                continue;
            }
            let (samples, invented) = person.buffer.read(&mut self.frame);
            let volume = self.volumes.get(&person.source).copied().unwrap_or(1.0);
            let gain = person.gain;
            add(output, samples, gain, volume);
            person.gain = volume;
            person.level = loudness(samples.iter().map(|sample| f32::from(*sample) / 32768.0)) * volume;
            person.silent &= person.ended || invented > 0;
            if !person.silent {
                self.heard += (TICK / 2) as u64;
                self.invented += invented;
            }
            let quiet = person.level < 1e-3 * volume.max(1.0);
            if now - person.last > OVER || (person.ended && quiet && now - person.last > ENDED) {
                person.active = false;
            }
        }
        // A little in advance, since our own blocks do not come regularly.
        self.own_ready = self.own.len() >= if self.own_ready { TICK / 2 } else { TICK };
        if self.own_ready {
            for (frame, sample) in output.as_chunks_mut::<2>().0.iter_mut().zip(self.own.drain(..TICK / 2)) {
                frame[0] += sample;
                frame[1] += sample;
            }
        }
        self.cues.retain_mut(|cue| cue.add(output));
        if self.deafened {
            self.effects.clear();
        }
        self.effects.retain_mut(|(player, volume)| player.add(output, *volume, *volume));
        if self.listening.as_mut().is_some_and(|listening| !listening.add(output)) {
            self.listening = None;
            self.listened = true;
        }
        if let Some(ringer) = &mut self.ringer {
            ringer.add(output);
            if ringer.is_over() {
                self.ringer = None;
            }
        }
        let (from, to) = (self.output_gain, clean_volume(self.output_volume));
        for (index, frame) in output.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let gain = slide(from, to, index);
            frame[0] *= gain;
            frame[1] *= gain;
        }
        self.output_gain = to;
        self.limiter.run(output);
    }

    pub fn levels(&self) -> Vec<(Source, f32)> {
        self.people
            .iter()
            .filter(|person| person.active)
            .map(|person| (person.source, decibels(person.level)))
            .collect()
    }

    /// The longest wait of those being played, in milliseconds.
    pub fn delay(&self) -> u32 {
        self.people.iter().filter(|person| person.active).map(|person| person.buffer.delay()).max().unwrap_or(0)
    }
}

fn add(output: &mut [f32], samples: &[i16], from: f32, to: f32) {
    for (index, (output, samples)) in
        output.as_chunks_mut::<2>().0.iter_mut().zip(samples.as_chunks::<2>().0).enumerate()
    {
        let gain = slide(from, to, index) / 32768.0;
        output[0] += f32::from(samples[0]) * gain;
        output[1] += f32::from(samples[1]) * gain;
    }
}

pub fn slide(from: f32, to: f32, index: usize) -> f32 {
    from + (to - from) * (index + 1) as f32 / (TICK / 2) as f32
}

/// Settings come from a file that anyone can edit.
pub fn clean_volume(volume: f32) -> f32 {
    if volume.is_finite() { volume.clamp(0.0, MAX_VOLUME) } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SAMPLE_RATE;
    use crate::microphone::{Gate, Microphone};
    use crate::synthetic::{Sound, Synthetic, measure};
    use neteq::api::clock::SimulatedClock;

    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) % sides
        }
    }

    fn frames(tone: f32, bitrate: u32) -> Vec<Vec<u8>> {
        let mut microphone = Microphone::new(Synthetic::settings(), bitrate).unwrap();
        microphone.opened(0);
        let turn = tone * std::f32::consts::TAU / 48_000.0;
        microphone.heard((0..48_000).map(|at| 0.3 * (at as f32 * turn).sin()), 48_000);
        let mut frames = Vec::new();
        let gate = Gate { talking: false, monitor: false };
        microphone.process(gate, &mut |frame| frames.push(frame.data.to_vec()), &mut |_| {});
        frames
    }

    const SOURCE: Source = Source { person: 1, screen: false };

    /// What a stranger can send: absurd times and orders, damaged frames, other lengths, other
    /// people. Always the same ones. More with `ROUNDS=1000000`, better in release.
    #[test]
    fn nothing_a_stranger_sends_stops_the_call() {
        let rounds: u32 = std::env::var("ROUNDS").map_or(20_000, |rounds| rounds.parse().unwrap());
        let clock = SimulatedClock::new(0);
        let mut mixer = Mixer::new(Arc::new(clock.clone()));
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
        let mut good = frames(300.0, 64_000);
        good.extend(frames(3000.0, 12_000));
        good.extend(frames(100.0, 256_000));
        let mut streams = [(0u16, 0u32, 1u32); 4];
        for round in 0..rounds {
            let who = dice.roll(4) as usize;
            let (sequence, timestamp, ssrc) = &mut streams[who];
            match dice.roll(60) {
                0 => *timestamp = dice.roll(1 << 32) as u32,
                1 => *sequence = dice.roll(1 << 16) as u16,
                2 => *ssrc = dice.roll(3) as u32,
                3 => *timestamp = timestamp.wrapping_sub(dice.roll(48_000) as u32),
                4 => *timestamp = timestamp.wrapping_add(dice.roll(480_000) as u32),
                5 => *sequence = sequence.wrapping_add(dice.roll(300) as u16),
                6 => (*timestamp, *sequence) = (0u32.wrapping_sub(960 * 3), 0u16.wrapping_sub(3)),
                _ => {}
            }
            *sequence = sequence.wrapping_add(1);
            *timestamp = timestamp.wrapping_add(960);
            let mut data = good[dice.roll(good.len() as u64) as usize].clone();
            match dice.roll(12) {
                0 => data = (0..dice.roll(200)).map(|_| dice.roll(256) as u8).collect(),
                1 => data.truncate(dice.roll(data.len() as u64 + 1) as usize),
                2 => data = SILENCE.to_vec(),
                // Another length, bandwidth or number of frames.
                3 => data[0] = dice.roll(256) as u8,
                4 => {
                    let at = dice.roll(data.len() as u64) as usize;
                    data[at] ^= 1 << dice.roll(8);
                }
                5 => data.resize(dice.roll(3000) as usize + 1, 0),
                _ => {}
            }
            let (sequence, timestamp, ssrc) = streams[who];
            mixer.receive(Packet {
                source: Source { person: who as u64, screen: dice.roll(50) == 0 },
                ssrc,
                sequence,
                timestamp,
                data,
                received: neteq::api::clock::Clock::current_time_us(&clock) - dice.roll(100_000) as i64,
            });
            if dice.roll(3) == 0 {
                clock.advance_time_ms(10);
                mixer.check();
                let mut output = [0.0; TICK];
                mixer.render(&mut output);
                assert!(output.iter().all(|sample| sample.abs() < 0.9), "round {round}");
            }
            if dice.roll(3000) == 0 {
                clock.advance_time_ms(dice.roll(70_000) as i64);
            }
        }
        mixer.changes.clear();
        assert!(mixer.heard > 0);
    }

    #[test]
    fn people_are_bounded_and_forgotten() {
        let clock = SimulatedClock::new(0);
        let mut mixer = Mixer::new(Arc::new(clock.clone()));
        let frame = frames(300.0, 64_000).remove(5);
        for person in 0..1000 {
            let source = Source { person, screen: false };
            let data = frame.clone();
            mixer.receive(Packet { source, ssrc: 1, sequence: 1, timestamp: 1, data, received: person as i64 });
        }
        assert_eq!(mixer.people.len(), MOST_PEOPLE);
        clock.advance_time_ms(1000);
        mixer.check();
        assert!(!mixer.anyone_speaking());
        clock.advance_time_ms(100_000);
        mixer.check();
        assert!(mixer.people.is_empty());
        mixer.forget(SOURCE);
    }

    /// Twenty seconds of someone through a network that loses frames, in percent, and delays each one
    /// differently, in milliseconds on average. Always the same, and without a real clock: what is
    /// measured does not depend on the computer. Gives the share invented, what was played, and how
    /// long it waited in the end.
    fn through(sound: Sound, loss: u64, jitter: f64) -> (f32, Vec<f32>, u32) {
        let mut microphone = Microphone::new(Synthetic::settings(), 64_000).unwrap();
        microphone.opened(0);
        microphone.heard((0..960_000).map(|at| 0.25 * sound.at(at)), 48_000);
        let mut dice = Dice(0x2545_F491_4F6C_DD1D);
        let (mut packets, mut sequence) = (Vec::new(), 0u16);
        let gate = Gate { talking: false, monitor: false };
        let mut send = |frame: crate::Encoded<'_>| {
            sequence += 1;
            if dice.roll(100) >= loss {
                let delay = -(1.0 - dice.roll(1 << 30) as f64 / f64::from(1 << 30)).ln() * jitter;
                let received = i64::from(frame.timestamp) * 1000 / 48 + (delay * 1000.0) as i64;
                let (timestamp, data) = (frame.timestamp, frame.data.to_vec());
                packets.push(Packet { source: SOURCE, ssrc: 1, sequence, timestamp, data, received });
            }
        };
        microphone.process(gate, &mut send, &mut |_| {});
        packets.sort_by_key(|packet| packet.received);
        let clock = SimulatedClock::new(0);
        let mut mixer = Mixer::new(Arc::new(clock.clone()));
        let (mut packets, mut played, mut start) = (packets.into_iter().peekable(), Vec::new(), (0, 0));
        for tick in 0..2000 {
            let now = tick * 10_000;
            clock.set_time_us(now);
            while let Some(packet) = packets.next_if(|packet| packet.received <= now) {
                mixer.receive(packet);
            }
            let mut output = [0.0; TICK];
            mixer.render(&mut output);
            // It needs a moment to know the network.
            if tick == 200 {
                start = (mixer.heard, mixer.invented);
            } else if tick > 200 {
                played.extend(output.as_chunks::<2>().0.iter().map(|frame| frame[0]));
            }
        }
        let share = (mixer.invented - start.1) as f32 / (mixer.heard - start.0) as f32;
        (share, played, mixer.delay())
    }

    #[test]
    fn a_clean_network_adds_nothing() {
        for (name, sound) in [("voice", Sound::Voice(130.0)), ("tone", Sound::Tone(440.0))] {
            let (invented, played, delay) = through(sound, 0, 1.0);
            println!("{name}: {:.2} % invented, waits {delay} ms", 100.0 * invented);
            assert!(invented < 0.01, "{invented}");
            assert!(delay < 60, "{delay} ms");
            if matches!(sound, Sound::Tone(_)) {
                let (level, noise) = measure(&played, SAMPLE_RATE, &[440.0]);
                assert!((level[0] - 0.25).abs() < 0.005 && noise < 0.01, "{level:?}, {noise}");
            }
        }
    }

    #[test]
    fn a_bad_network_is_hidden() {
        for (loss, jitter) in [(5, 10.0), (5, 25.0), (0, 25.0)] {
            // Better protected: each frame of a voice repeats the previous one when it matters.
            let (invented, _, delay) = through(Sound::Voice(130.0), loss, jitter);
            println!("{loss} % lost, {jitter} ms: {:.2} % of a voice invented, waits {delay} ms", 100.0 * invented);
            assert!(invented < 0.05, "{invented}");
            assert!(delay < 250, "{delay} ms");
            let (invented, played, delay) = through(Sound::Tone(440.0), loss, jitter);
            let (level, noise) = measure(&played, SAMPLE_RATE, &[440.0]);
            println!("  tone: {:.2} % invented, {:.2} % of noise, waits {delay} ms", 100.0 * invented, 100.0 * noise);
            assert!(noise < 0.05, "{noise}");
            assert!((level[0] - 0.25).abs() < 0.02, "{level:?}");
        }
    }

    /// Someone who speaks a little each second, whose frames come up to 8 ms late.
    #[test]
    fn words_after_a_pause_start_without_a_hole() {
        let mut microphone = Microphone::new(Synthetic::settings(), 64_000).unwrap();
        microphone.opened(0);
        let word = |at: u64| if at % 48_000 < 19_200 { 0.25 * Sound::Voice(130.0).at(at) } else { 0.0 };
        microphone.heard((0..480_000).map(word), 48_000);
        let mut dice = Dice(0x2545_F491_4F6C_DD1D);
        let (mut packets, mut sequence) = (Vec::new(), 0u16);
        let gate = Gate { talking: false, monitor: false };
        let mut send = |frame: crate::Encoded<'_>| {
            sequence += 1;
            let received = (i64::from(frame.timestamp) / 48 + 20 + dice.roll(8) as i64) * 1000;
            let (timestamp, data) = (frame.timestamp, frame.data.to_vec());
            packets.push(Packet { source: SOURCE, ssrc: 1, sequence, timestamp, data, received });
        };
        microphone.process(gate, &mut send, &mut |_| {});
        let clock = SimulatedClock::new(0);
        let mut mixer = Mixer::new(Arc::new(clock.clone()));
        let mut packets = packets.into_iter().peekable();
        for tick in 0..1000 {
            clock.set_time_us(tick * 10_000 + 3000);
            while let Some(packet) = packets.next_if(|packet| packet.received <= tick * 10_000 + 3000) {
                mixer.receive(packet);
            }
            mixer.render(&mut [0.0; TICK]);
            assert_eq!(mixer.invented, 0, "after {} ms", tick * 10);
        }
        assert!(mixer.heard > 300_000);
    }

    #[test]
    fn a_stop_of_the_speakers_puts_nothing_late() {
        let clock = SimulatedClock::new(0);
        let mut mixer = Mixer::new(Arc::new(clock.clone()));
        let speech = frames(440.0, 64_000);
        for tick in 0..90u32 {
            if tick % 2 == 0 {
                let (sequence, timestamp) = (tick as u16 / 2, tick * 480);
                let data = speech[tick as usize / 2].clone();
                let received = i64::from(tick) * 10_000;
                mixer.receive(Packet { source: SOURCE, ssrc: 1, sequence, timestamp, data, received });
            }
            if !(20..60).contains(&tick) {
                mixer.render(&mut [0.0; TICK]);
            }
            clock.advance_time_ms(10);
        }
        assert!(mixer.delay() < 100, "{} ms", mixer.delay());
    }

    /// As many starts as stops, and nothing invented around a pause.
    #[test]
    fn pauses_are_silent() {
        let clock = SimulatedClock::new(0);
        let mut mixer = Mixer::new(Arc::new(clock.clone()));
        let speech = frames(440.0, 64_000);
        let mut packets = Vec::new();
        for start in [0u32, 300] {
            let ending = std::iter::repeat_n(SILENCE.to_vec(), 5);
            for (index, data) in speech.iter().cloned().chain(ending).enumerate() {
                packets.push((start + index as u32, data));
            }
        }
        let mut after = Vec::new();
        for tick in 0..900u32 {
            for (index, (_, data)) in packets.iter().enumerate().filter(|(_, (at, _))| at * 2 == tick) {
                let received = i64::from(tick) * 10_000;
                let (sequence, timestamp) = (index as u16, packets[index].0 * 960);
                mixer.receive(Packet { source: SOURCE, ssrc: 1, sequence, timestamp, data: data.clone(), received });
            }
            mixer.check();
            let mut output = [0.0; TICK];
            mixer.render(&mut output);
            clock.advance_time_ms(10);
            if (125..590).contains(&tick) {
                after.extend(output);
            }
        }
        assert!(after.iter().all(|sample| sample.abs() < 1e-3));
        assert_eq!(mixer.invented, 0, "of {}", mixer.heard);
        let changes: Vec<bool> = mixer.changes.iter().map(|(_, on)| *on).collect();
        assert_eq!(changes, [true, false, true, false]);
    }

    /// `cargo test --release -p turbocord-audio costs -- --ignored --nocapture`. In microseconds
    /// for 10 ms of sound: 100 is 1 % of a processor. The best of several passes, since other
    /// programs only make it slower.
    #[test]
    #[ignore = "a measure, to be made by hand on a quiet computer"]
    fn costs() {
        use crate::{Noise, Settings};
        // Of this thread alone, in seconds, where the system says it.
        let processor = || {
            let used = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
            used.split(' ').next().and_then(|used| used.parse::<f64>().ok()).unwrap_or(0.0) / 1e9
        };
        let best = |blocks: usize, mut work: Box<dyn FnMut()>| {
            let passes = (0..9).map(|_| {
                let start = processor();
                work();
                (processor() - start) * 1e6 / blocks as f64
            });
            passes.fold(f64::INFINITY, f64::min)
        };
        let voice: Vec<f32> = (0..480_000).map(|at| 0.25 * Sound::Voice(130.0).at(at)).collect();
        let other: Vec<f32> = (0..480_000).map(|at| 0.1 * Sound::Voice(210.0).at(at + 9_000)).collect();
        let raw = Synthetic::settings();
        let chains = [
            ("encoding alone", raw.clone()),
            ("and the echo canceller", Settings { echo_cancellation: true, ..raw.clone() }),
            ("and noise suppression", Settings { noise: Noise::Standard, ..raw.clone() }),
            ("and automatic gain", Settings { automatic_gain: true, ..raw }),
            ("all but gain, voices recognised", Settings::default()),
        ];
        for (name, settings) in chains {
            let mut microphone = Microphone::new(settings, 64_000).unwrap();
            microphone.opened(0);
            let (voice, other) = (voice.clone(), other.clone());
            let cost = best(
                1000,
                Box::new(move || {
                    for (block, other) in voice.as_chunks::<480>().0.iter().zip(other.as_chunks::<480>().0) {
                        microphone.played(&std::array::from_fn::<f32, TICK, _>(|at| other[at / 2]));
                        microphone.heard(block.iter().copied(), 48_000);
                        microphone.process(Gate { talking: false, monitor: false }, &mut |_| {}, &mut |_| {});
                    }
                }),
            );
            println!("{name}: {cost:.0} us");
        }
        let mut microphone = Microphone::new(Synthetic::settings(), 64_000).unwrap();
        microphone.heard(voice.iter().copied(), 48_000);
        let mut frames = Vec::new();
        let gate = Gate { talking: false, monitor: false };
        microphone.process(gate, &mut |frame| frames.push((frame.timestamp, frame.data.to_vec())), &mut |_| {});
        for people in [1, 3, 10, 25] {
            let clock = SimulatedClock::new(0);
            let mut mixer = Mixer::new(Arc::new(clock.clone()));
            let frames = frames.clone();
            let mut turn = 0u32;
            let cost = best(
                1000,
                Box::new(move || {
                    for tick in 0..1000u32 {
                        let time = tick * 480 + turn * 480_000;
                        for (index, (timestamp, data)) in frames.iter().enumerate() {
                            // Alike frames, at the same time for everybody: the worst moment.
                            if timestamp / 960 != tick / 2 || tick % 2 == 1 {
                                continue;
                            }
                            for person in 0..people {
                                mixer.receive(Packet {
                                    source: Source { person, screen: false },
                                    ssrc: 1,
                                    sequence: (index as u32 + turn * frames.len() as u32) as u16,
                                    timestamp: time,
                                    data: data.clone(),
                                    received: neteq::api::clock::Clock::current_time_us(&clock),
                                });
                            }
                        }
                        mixer.render(&mut [0.0; TICK]);
                        clock.advance_time_ms(10);
                    }
                    turn += 1;
                }),
            );
            println!("{people} people heard: {cost:.0} us");
        }
    }
}
