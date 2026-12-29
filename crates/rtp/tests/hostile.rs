//! What strangers can send: damaged, cut, invented. The same inputs at each run, from a fixed seed.

use std::collections::BTreeSet;
use turbocord_rtp::*;

/// SplitMix64.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn bytes(&mut self, length: usize) -> Vec<u8> {
        (0..length).map(|_| self.next() as u8).collect()
    }

    fn damage(&mut self, bytes: &mut Vec<u8>) {
        for _ in 0..=self.below(3) {
            let at = self.below(bytes.len());
            match self.below(6) {
                0 => bytes.truncate(at),
                1 => bytes.extend(self.bytes(at.min(40))),
                2 => bytes.insert(at, self.next() as u8),
                3 if !bytes.is_empty() => bytes[at] = [0, 0xFF, 0x7F, 0x80][self.below(4)],
                _ if !bytes.is_empty() => bytes[at] ^= 1 << self.below(8),
                _ => {}
            }
        }
    }
}

/// Genuine messages of each kind, in clear.
fn examples() -> Vec<Vec<u8>> {
    let written = |message: Rtcp| {
        let mut out = Vec::new();
        message.write(&mut out);
        out
    };
    let extensions = Extensions {
        audio_level: Some(AudioLevel { voice: true, quiet: 9 }),
        send_time: Some(77),
        transport_sequence: Some(5),
        playout_delay: Some(PlayoutDelay { min: 1, max: 2 }),
        rid: Rid::new("100"),
        speaking: Some(1),
        ..Default::default()
    };
    let header = Header { marker: true, payload_type: H264, sequence: 9, timestamp: 8, ssrc: 7 };
    let mut rtp = Vec::new();
    Packet { header, extensions, payload: &[3; 30] }.write(&mut rtp);
    let arrivals: Vec<(u16, u64)> =
        (0..60).map(|i| (i * 2, u64::from(i) * 9_000 + u64::from(i % 5) * 70_000)).collect();
    let reports = vec![rtcp::Report { ssrc: 5, lost: -3, ..Default::default() }; 3];
    let sound = Header { payload_type: OPUS, ..header };
    let mut short = Vec::new();
    Packet { header: sound, extensions: Extensions::default(), payload: &SILENCE }.write(&mut short);
    let mut compound = written(Rtcp::SenderReport { ssrc: 1, sent: Default::default(), reports: reports.clone() });
    compound.extend(written(Rtcp::Nack { sender: 1, media: 2, lost: vec![1, 2, 40] }));
    compound.extend(written(Rtcp::Pli { sender: 1, media: 2 }));
    let answer = discovery::Response {
        ssrc: 7,
        address: "2001:db8::7".parse().unwrap(),
        port: 9,
        proof: Some(discovery::Proof([3; 16])),
    };
    vec![
        rtp,
        short,
        compound,
        written(Rtcp::ReceiverReport { ssrc: 9, reports }),
        written(Rtcp::Feedback(rtcp::Feedback::new(1, 2, 3, &arrivals).0)),
        written(Rtcp::Limit { sender: 1, bitrate: 2_500_000, media: vec![4, 5] }),
        discovery::request(7, true).to_vec(),
        answer.to_bytes().to_vec(),
        ping::request(3).to_vec(),
    ]
}

/// Every reader, and what it read written again must be read the same.
fn read_everything(bytes: &[u8]) {
    let _ = (Kind::of(bytes), Header::read(bytes), read_repair(bytes));
    let _ = (discovery::read_request(bytes), ping::answer(bytes), ping::read_answer(bytes));
    if let Some(answer) = discovery::Response::read(bytes) {
        let again = discovery::Response { address: answer.address.to_canonical(), ..answer };
        assert_eq!(discovery::Response::read(&answer.to_bytes()), Some(again));
    }
    if let Some(packet) = Packet::read(bytes) {
        let mut out = Vec::new();
        packet.write(&mut out);
        assert_eq!(Packet::read(&out), Some(packet));
        assert!(out.len() <= bytes.len() + 64);
    }
    for message in rtcp::read(bytes) {
        let mut out = Vec::new();
        message.write(&mut out);
        match &message {
            Rtcp::Other { .. } => assert!(out.is_empty()),
            Rtcp::Nack { lost, .. } => assert!(lost.len() <= rtcp::MAX_LISTED && lost.len() <= bytes.len() * 5),
            Rtcp::Feedback(f) => assert!(f.packets.len() <= rtcp::MAX_LISTED),
            Rtcp::SenderReport { reports, .. } | Rtcp::ReceiverReport { reports, .. } => {
                assert!(reports.len() * 24 <= bytes.len());
            }
            Rtcp::Limit { media, .. } => assert!(media.len() * 4 <= bytes.len()),
            Rtcp::Pli { .. } => {}
        }
        if !out.is_empty() {
            assert_eq!(out.len() % 4, 0);
            // A packet asked for twice in a row is written once.
            let once = |message| match message {
                Rtcp::Nack { sender, media, lost } => {
                    let lost: BTreeSet<u16> = lost.into_iter().collect();
                    Rtcp::Nack { sender, media, lost: lost.into_iter().collect() }
                }
                other => other,
            };
            assert_eq!(rtcp::read(&out).map(once).collect::<Vec<_>>(), [once(message)]);
        }
    }
}

#[test]
fn damaged_packets_never_stop_the_program() {
    let mut random = Random(1);
    let examples = examples();
    examples.iter().for_each(|example| read_everything(example));
    for i in 0..150_000 {
        let mut bytes = examples[i % examples.len()].clone();
        random.damage(&mut bytes);
        read_everything(&bytes);
    }
    for _ in 0..100_000 {
        let length = random.below(120);
        let mut bytes = random.bytes(length);
        // Half of them look like something.
        if random.below(2) == 0 && bytes.len() > 1 {
            bytes[0] = 0x80 | bytes[0] & 0x3F;
            bytes[1] = [120, 200, 201, 205, 206][random.below(5)];
            if bytes.len() > 4 {
                bytes[2] = 0;
                bytes[3] = random.below(length / 4 + 2) as u8;
            }
        }
        read_everything(&bytes);
    }
}

#[test]
fn damaged_seals_are_refused() {
    let mut random = Random(2);
    for mode in Mode::ALL {
        let key = SessionKey::new(mode, &[9; 32]);
        let mut sealer = Sealer::new(key.clone(), Side::Server);
        let mut opener = Opener::new(key, Some(Side::Server));
        let examples: Vec<_> = examples().into_iter().take(5).collect();
        for i in 0..20_000 {
            let example = &examples[i % examples.len()];
            let mut sealed = Vec::new();
            sealer.append(&mut sealed, |out| out.extend(example)).unwrap();
            let mut damaged = sealed.clone();
            random.damage(&mut damaged);
            if damaged != sealed {
                assert!(opener.open(&mut damaged).is_err());
            }
            let length = random.below(60);
            assert!(opener.open(&mut random.bytes(length)).is_err());
            // The genuine one still passes, and only once.
            assert_eq!(opener.open(&mut sealed.clone()).unwrap().packet, example);
            assert_eq!(opener.open(&mut sealed), Err(OpenError::Repeated));
        }
        let mut out = vec![1];
        assert_eq!(sealer.append(&mut out, |out| out.extend([0; 30])), Err(SealError::Malformed));
        assert_eq!(out, [1]);
    }
}
