//! Reports about what arrives, and requests to the one who sends.

use crate::take;

/// Blocks in one report: their number has five bits.
const MAX_REPORTS: usize = 31;
/// Packets asked for, or reported, in one message. Two bytes can announce 8191 packets, so that
/// a small message must not become a large list.
pub const MAX_LISTED: usize = 4096;

const SENDER: u8 = 200;
const RECEIVER: u8 = 201;
/// About the transport, then about one payload.
const TRANSPORT: u8 = 205;
const PAYLOAD: u8 = 206;
const LIMIT: &[u8; 4] = b"REMB";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Rtcp {
    /// What was sent so far, to match the clocks of sound and picture.
    SenderReport {
        ssrc: u32,
        sent: Sent,
        reports: Vec<Report>,
    },
    ReceiverReport {
        ssrc: u32,
        reports: Vec<Report>,
    },
    /// Packets to send again.
    Nack {
        sender: u32,
        media: u32,
        lost: Vec<u16>,
    },
    /// The picture cannot be shown any more: a whole one is needed.
    Pli {
        sender: u32,
        media: u32,
    },
    Feedback(Feedback),
    /// The most that is worth sending of these streams, in bits per second (REMB): beyond, those
    /// who receive them cannot follow.
    Limit {
        sender: u32,
        bitrate: u64,
        media: Vec<u32>,
    },
    /// Not understood, and written as nothing.
    Other {
        kind: u8,
        format: u8,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Sent {
    /// Date in 1/2³² of a second since 1900.
    pub ntp: u64,
    /// The same instant, on the clock of the packets.
    pub rtp: u32,
    pub packets: u32,
    pub bytes: u32,
}

/// How one stream arrives.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Report {
    pub ssrc: u32,
    /// Since the last report, in 1/256.
    pub lost_now: u8,
    /// Since the beginning, on 24 bits. Negative when packets came twice.
    pub lost: i32,
    /// See [`crate::Unwrapper::highest`].
    pub highest: u32,
    /// In units of the RTP clock.
    pub jitter: u32,
    /// The middle of [`Sent::ntp`] in the last sender report received, 0 without one.
    pub last_sent: u32,
    /// Since it arrived, in 1/65536 of a second.
    pub delay: u32,
}

/// When each packet of a connection arrived, by its transport sequence number, for the sender to
/// work out what the network can carry.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Feedback {
    pub sender: u32,
    pub media: u32,
    /// Counts these messages.
    pub count: u8,
    /// The sequence number of the first of `packets`.
    pub first: u16,
    /// In units of 64 ms since an instant chosen by the receiver, on 24 bits.
    pub reference: i32,
    /// Time since `reference` in units of 250 µs, `None` for what did not arrive.
    pub packets: Vec<Option<i32>>,
}

/// Reads the messages of an opened packet, one after the other, up to the first damaged one.
pub fn read(packet: &[u8]) -> impl Iterator<Item = Rtcp> {
    let mut rest = packet;
    std::iter::from_fn(move || {
        let [first, kind, ..] = *rest else { return None };
        (first >> 6 == 2).then_some(())?;
        let words = usize::from(u16::from_be_bytes(take(rest, 2)?));
        let (message, next) = rest.split_at_checked(4 + words * 4)?;
        rest = next;
        let mut body = &message[4..];
        // Times of arrival tell their number: some implementations count their padding wrong there.
        if first & 0x20 != 0 && (kind, first & 31) != (TRANSPORT, 15) {
            let padding = usize::from(*body.last()?);
            body = &body[..body.len().checked_sub(padding)?];
        }
        read_one(kind, first & 31, body)
    })
}

fn word(body: &[u8], at: usize) -> Option<u32> {
    take(body, at).map(u32::from_be_bytes)
}

/// `format` counts the blocks of a report, and tells the others apart.
fn read_one(kind: u8, format: u8, body: &[u8]) -> Option<Rtcp> {
    Some(match (kind, format) {
        (SENDER, count) => Rtcp::SenderReport {
            ssrc: word(body, 0)?,
            sent: Sent {
                ntp: take(body, 4).map(u64::from_be_bytes)?,
                rtp: word(body, 12)?,
                packets: word(body, 16)?,
                bytes: word(body, 20)?,
            },
            reports: read_reports(body.get(24..)?, count)?,
        },
        (RECEIVER, count) => {
            Rtcp::ReceiverReport { ssrc: word(body, 0)?, reports: read_reports(body.get(4..)?, count)? }
        }
        (TRANSPORT, 1) => {
            let mut lost = Vec::new();
            for &[a, b, c, d] in body.get(8..)?.as_chunks().0 {
                let first = u16::from_be_bytes([a, b]);
                let following = u16::from_be_bytes([c, d]);
                lost.push(first);
                lost.extend((0..16).filter(|i| following >> i & 1 != 0).map(|i| first.wrapping_add(i + 1)));
                if lost.len() >= MAX_LISTED {
                    lost.truncate(MAX_LISTED);
                    break;
                }
            }
            Rtcp::Nack { sender: word(body, 0)?, media: word(body, 4)?, lost }
        }
        (TRANSPORT, 15) => Rtcp::Feedback(Feedback::read(body)?),
        (PAYLOAD, 15) if take(body, 8) == Some(*LIMIT) => {
            let value = word(body, 12)?;
            // Of six bits: a larger number than any network carries.
            let bitrate = u64::from(value & 0x3_FFFF).checked_mul(1 << (value >> 18 & 0x3F)).unwrap_or(0x3_FFFF << 46);
            let media = body.get(16..)?.as_chunks().0.iter().take((value >> 24) as usize);
            Rtcp::Limit { sender: word(body, 0)?, bitrate, media: media.map(|b| u32::from_be_bytes(*b)).collect() }
        }
        (PAYLOAD, 1) => Rtcp::Pli { sender: word(body, 0)?, media: word(body, 4)? },
        _ => Rtcp::Other { kind, format },
    })
}

fn read_reports(body: &[u8], count: u8) -> Option<Vec<Report>> {
    let blocks = body.as_chunks::<24>().0.get(..count.into())?;
    let read = |b: &[u8; 24]| {
        let lost = word(b, 4)?;
        Some(Report {
            ssrc: word(b, 0)?,
            lost_now: (lost >> 24) as u8,
            lost: (lost << 8) as i32 >> 8,
            highest: word(b, 8)?,
            jitter: word(b, 12)?,
            last_sent: word(b, 16)?,
            delay: word(b, 20)?,
        })
    };
    blocks.iter().map(read).collect()
}

fn write_reports(out: &mut Vec<u8>, reports: &[Report]) {
    for r in reports.iter().take(MAX_REPORTS) {
        let lost = r.lost.clamp(-0x80_0000, 0x7F_FFFF) as u32 & 0xFF_FFFF;
        for word in [r.ssrc, u32::from(r.lost_now) << 24 | lost, r.highest, r.jitter, r.last_sent, r.delay] {
            out.extend(word.to_be_bytes());
        }
    }
}

impl Rtcp {
    /// Adds the message at the end of `out`. Several can follow one another in a packet, which is
    /// then sealed as one. Lists longer than the format allows are cut.
    pub fn write(&self, out: &mut Vec<u8>) {
        let start = out.len();
        let mut head = |kind: u8, format: usize, words: &[u32]| {
            out.extend([0x80 | format as u8 & 31, kind, 0, 0]);
            words.iter().for_each(|word| out.extend(word.to_be_bytes()));
        };
        match self {
            Self::SenderReport { ssrc, sent, reports } => {
                let (high, low) = ((sent.ntp >> 32) as u32, sent.ntp as u32);
                let words = [*ssrc, high, low, sent.rtp, sent.packets, sent.bytes];
                head(SENDER, reports.len().min(MAX_REPORTS), &words);
                write_reports(out, reports);
            }
            Self::ReceiverReport { ssrc, reports } => {
                head(RECEIVER, reports.len().min(MAX_REPORTS), &[*ssrc]);
                write_reports(out, reports);
            }
            Self::Nack { sender, media, lost } => {
                head(TRANSPORT, 1, &[*sender, *media]);
                let mut lost = lost.iter().copied().take(MAX_LISTED).peekable();
                while let Some(first) = lost.next() {
                    let mut following = 0u16;
                    while let Some(i @ 0..16) = lost.peek().map(|next| next.wrapping_sub(first).wrapping_sub(1)) {
                        following |= 1 << i;
                        lost.next();
                    }
                    out.extend(first.to_be_bytes());
                    out.extend(following.to_be_bytes());
                }
            }
            Self::Pli { sender, media } => head(PAYLOAD, 1, &[*sender, *media]),
            Self::Limit { sender, bitrate, media } => {
                head(PAYLOAD, 15, &[*sender, 0]);
                let exponent = (64 - bitrate.leading_zeros()).saturating_sub(18);
                let media = &media[..media.len().min(255)];
                let value = (media.len() as u32) << 24 | exponent << 18 | (bitrate >> exponent) as u32;
                out.extend(LIMIT);
                out.extend(value.to_be_bytes());
                media.iter().for_each(|ssrc| out.extend(ssrc.to_be_bytes()));
            }
            Self::Feedback(feedback) => {
                head(TRANSPORT, 15, &[feedback.sender, feedback.media]);
                feedback.write(out);
                let padding = (4 - (out.len() - start) % 4) % 4;
                if padding != 0 {
                    out.extend([0, 0, padding as u8].iter().skip(3 - padding));
                    out[start] |= 0x20;
                }
            }
            Self::Other { .. } => return,
        }
        let words = (out.len() - start) / 4 - 1;
        out[start + 2..start + 4].copy_from_slice(&(words as u16).to_be_bytes());
    }
}

/// How a packet appears in the list that precedes the times.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Lost = 0,
    /// Up to 255 units after the one before.
    Near = 1,
    /// Further, or before it.
    Far = 2,
    /// Reserved. Taken as lost: there is no time to read.
    Untimed = 3,
}

impl Status {
    fn from_bits(bits: u16) -> Self {
        [Self::Lost, Self::Near, Self::Far, Self::Untimed][usize::from(bits & 3)]
    }
}

impl Feedback {
    /// Reports packets given in order with their time of arrival, in microseconds since any
    /// instant that stays the same during the call. Also tells how many of them fit: the others
    /// go in another message.
    pub fn new(sender: u32, media: u32, count: u8, arrivals: &[(u16, u64)]) -> (Self, usize) {
        const UNIT: u64 = 64_000;
        let mut new = Self { sender, media, count, ..Default::default() };
        let Some(&(first, start)) = arrivals.first() else { return (new, 0) };
        new.first = first;
        // Kept on 24 bits, sign included: the receiver only looks at differences.
        new.reference = ((start / UNIT) << 8) as i32 >> 8;
        let (mut last, mut taken) = (0i32, 0);
        for &(sequence, at) in arrivals {
            let place = usize::from(sequence.wrapping_sub(first));
            let time = (at as i64).wrapping_sub((start / UNIT * UNIT) as i64) / 250;
            let near = i64::from(i16::MIN)..=i64::from(i16::MAX);
            if place >= MAX_LISTED || place < new.packets.len() || !near.contains(&(time - i64::from(last))) {
                break;
            }
            last = time as i32;
            new.packets.resize(place, None);
            new.packets.push(Some(last));
            taken += 1;
        }
        (new, taken)
    }

    /// The time of arrival of `packets[i]` in microseconds, to compare with those of other
    /// messages. It starts again every 12 days.
    pub fn micros(&self, i: usize) -> Option<i64> {
        self.packets.get(i)?.map(|units| i64::from(self.reference) * 64_000 + i64::from(units) * 250)
    }

    fn read(body: &[u8]) -> Option<Self> {
        let count = usize::from(u16::from_be_bytes(take(body, 10)?));
        let reference = word(body, 12)?;
        let mut feedback = Self {
            sender: word(body, 0)?,
            media: word(body, 4)?,
            count: reference as u8,
            first: u16::from_be_bytes(take(body, 8)?),
            reference: reference as i32 >> 8,
            packets: Vec::new(),
        };
        (count <= MAX_LISTED).then_some(())?;
        let mut statuses = Vec::with_capacity(count);
        let mut at = 16;
        while statuses.len() < count {
            let chunk = u16::from_be_bytes(take(body, at)?);
            at += 2;
            let left = count - statuses.len();
            if chunk >> 15 == 0 {
                let run = usize::from(chunk & 0x1FFF);
                // One that brings nothing would let the list go on for as long as the message.
                (run != 0).then_some(())?;
                statuses.resize(statuses.len() + run.min(left), Status::from_bits(chunk >> 13));
            } else if chunk >> 14 & 1 == 0 {
                statuses.extend((0..14).rev().take(left).map(|i| Status::from_bits(chunk >> i & 1)));
            } else {
                statuses.extend((0..7).rev().take(left).map(|i| Status::from_bits(chunk >> (2 * i))));
            }
        }
        let mut time = 0i32;
        feedback.packets.reserve_exact(count);
        for status in statuses {
            let delta = match status {
                Status::Lost | Status::Untimed => None,
                Status::Near => {
                    at += 1;
                    Some(i32::from(*body.get(at - 1)?))
                }
                Status::Far => {
                    at += 2;
                    Some(i32::from(i16::from_be_bytes(take(body, at - 2)?)))
                }
            };
            feedback.packets.push(delta.map(|delta| {
                time = time.saturating_add(delta);
                time
            }));
        }
        Some(feedback)
    }

    /// After the two SSRCs.
    fn write(&self, out: &mut Vec<u8>) {
        let packets = &self.packets[..self.packets.len().min(MAX_LISTED)];
        out.extend(self.first.to_be_bytes());
        out.extend((packets.len() as u16).to_be_bytes());
        out.extend(((self.reference as u32) << 8 | u32::from(self.count)).to_be_bytes());
        let mut last = 0i32;
        let deltas: Vec<Option<i16>> = packets
            .iter()
            .map(|time| {
                time.map(|time| {
                    let delta = time.saturating_sub(last).clamp(i16::MIN.into(), i16::MAX.into());
                    last = last.saturating_add(delta);
                    delta as i16
                })
            })
            .collect();
        let status = |delta: &Option<i16>| match delta {
            None => Status::Lost,
            Some(0..=255) => Status::Near,
            Some(_) => Status::Far,
        };
        let statuses: Vec<Status> = deltas.iter().map(status).collect();
        let mut rest = statuses.as_slice();
        while let Some(&first) = rest.first() {
            let run = rest.iter().take(0x1FFF).take_while(|status| **status == first).count();
            // A list of statuses holds 14 of them, or 7 when one takes two bits.
            let small = rest.iter().take(14).all(|status| *status != Status::Far);
            let held = if small { 14 } else { 7 };
            let (chunk, taken) = if run >= held.min(rest.len()) {
                ((first as u16) << 13 | run as u16, run)
            } else {
                let bits = if small { 1 } else { 2 };
                let list = rest.iter().take(held).enumerate();
                let list = list.fold(0, |list, (i, status)| list | (*status as u16) << (bits * (held - 1 - i)));
                (0x8000 | u16::from(!small) << 14 | list, held.min(rest.len()))
            };
            out.extend(chunk.to_be_bytes());
            rest = &rest[taken..];
        }
        for delta in deltas.into_iter().flatten() {
            match u8::try_from(delta) {
                Ok(near) => out.push(near),
                Err(_) => out.extend(delta.to_be_bytes()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(packet: &[u8]) -> Rtcp {
        let mut all = read(packet);
        let first = all.next().unwrap();
        assert_eq!(all.next(), None);
        first
    }

    fn written(message: &Rtcp) -> Vec<u8> {
        let mut out = Vec::new();
        message.write(&mut out);
        out
    }

    const REPORT: Report = Report {
        ssrc: 0xBC5E_9A40,
        lost_now: 0,
        lost: 0,
        highest: 0x46E1,
        jitter: 273,
        last_sent: 0x9F3_6432,
        delay: 150_137,
    };

    /// The bytes of these come from the tests of pion/rtcp (MIT).
    #[test]
    fn reports_and_requests_of_another_implementation() {
        let block = [
            0xBC, 0x5E, 0x9A, 0x40, 0, 0, 0, 0, 0, 0, 0x46, 0xE1, 0, 0, 1, 0x11, 9, 0xF3, 0x64, 0x32, 0, 2, 0x4A, 0x79,
        ];
        let receiver = [&[0x81, 0xC9, 0, 7, 0x90, 0x2F, 0x9E, 0x2E][..], &block].concat();
        let expected = Rtcp::ReceiverReport { ssrc: 0x902F_9E2E, reports: vec![REPORT] };
        assert_eq!(one(&receiver), expected);
        assert_eq!(written(&expected), receiver);

        let head = [
            0x81, 0xC8, 0, 12, 0x90, 0x2F, 0x9E, 0x2E, 0xDA, 0x8B, 0xD1, 0xFC, 0xDD, 0xDD, 0xA0, 0x5A, 0xAA, 0xF4,
            0xED, 0xD5, 0, 0, 0, 1, 0, 0, 0, 2,
        ];
        let sender = [&head[..], &block].concat();
        let sent = Sent { ntp: 0xDA8B_D1FC_DDDD_A05A, rtp: 0xAAF4_EDD5, packets: 1, bytes: 2 };
        let expected = Rtcp::SenderReport { ssrc: 0x902F_9E2E, sent, reports: vec![REPORT] };
        assert_eq!(one(&sender), expected);
        assert_eq!(written(&expected), sender);

        let nack = [0x81, 0xCD, 0, 3, 0x90, 0x2F, 0x9E, 0x2E, 0x90, 0x2F, 0x9E, 0x2E, 0xAA, 0xAA, 0x55, 0x55];
        let lost = [0, 1, 3, 5, 7, 9, 11, 13, 15].map(|i| 0xAAAA + i).to_vec();
        let expected = Rtcp::Nack { sender: 0x902F_9E2E, media: 0x902F_9E2E, lost };
        assert_eq!(one(&nack), expected);
        assert_eq!(written(&expected), nack);

        let both = [&receiver[..], &nack, &[0x81, 0xCE, 0, 2, 0, 0, 0, 1, 0, 0, 0, 2]].concat();
        let kinds: Vec<Rtcp> = read(&both).collect();
        assert_eq!(kinds.len(), 3);
        assert_eq!(kinds[2], Rtcp::Pli { sender: 1, media: 2 });
    }

    #[test]
    fn losses_can_be_negative_and_lists_have_bounds() {
        for lost in [-1, -0x80_0000, 0x7F_FFFF, 5] {
            let report = Rtcp::ReceiverReport { ssrc: 1, reports: vec![Report { lost, lost_now: 255, ..REPORT }; 2] };
            assert_eq!(one(&written(&report)), report);
        }
        let many = Rtcp::ReceiverReport { ssrc: 1, reports: vec![REPORT; 40] };
        let Rtcp::ReceiverReport { reports, .. } = one(&written(&many)) else { panic!() };
        assert_eq!(reports.len(), 31);
        // Across the end of the numbers, and one packet alone in its block.
        let lost = Rtcp::Nack { sender: 1, media: 2, lost: vec![65_530, 65_535, 0, 10, 11, 200] };
        assert_eq!(written(&lost).len(), 12 + 3 * 4);
        assert_eq!(one(&written(&lost)), lost);
        for (bitrate, read) in [(0, 0), (1_200_000, 1_200_000), (262_143, 262_143), (u64::MAX, 0x3_FFFF << 46)] {
            let limit = |bitrate| Rtcp::Limit { sender: 1, bitrate, media: vec![7, 9] };
            assert_eq!(one(&written(&limit(bitrate))), limit(read));
        }
        // From the draft: 8927168 bits per second, for one stream.
        let bytes = [
            0x8F, 206, 0, 5, 0, 0, 0, 1, 0, 0, 0, 0, b'R', b'E', b'M', b'B', 1, 0x1A, 0x20, 0xDF, 0x48, 0x74, 0x37,
            0xED,
        ];
        assert_eq!(one(&bytes), Rtcp::Limit { sender: 1, bitrate: 8_927_168, media: vec![0x4874_37ED] });
        let all = Rtcp::Nack { sender: 1, media: 2, lost: (0..5000).collect() };
        let Rtcp::Nack { lost, .. } = one(&written(&all)) else { panic!() };
        assert_eq!(lost.len(), MAX_LISTED);
    }

    fn feedback(bytes: &[u8]) -> Feedback {
        let Rtcp::Feedback(f) = one(bytes) else { panic!() };
        f
    }

    /// Captured by pion/rtcp (MIT) from other implementations.
    #[test]
    fn arrival_times_of_another_implementation() {
        let a = [
            0xAF, 0xCD, 0, 5, 0xFA, 0x17, 0xFA, 0x17, 0x43, 3, 0x2F, 0xA0, 0, 0x99, 0, 1, 0x3D, 0xE8, 2, 0x17, 0x20, 1,
            0x94, 1,
        ];
        let expected = Feedback {
            sender: 0xFA17_FA17,
            media: 1_124_282_272,
            count: 23,
            first: 153,
            reference: 4_057_090,
            packets: vec![Some(148)],
        };
        assert_eq!(feedback(&a), expected);
        assert_eq!(expected.micros(0), Some(4_057_090 * 64_000 + 37_000));
        assert_eq!(written(&Rtcp::Feedback(expected)), a);

        // Two far ones, then near ones.
        let c = [
            0xAF, 0xCD, 0, 7, 0xFA, 0x17, 0xFA, 0x17, 0x19, 0x3D, 0xD8, 0xBB, 1, 0x74, 0, 6, 0x45, 0xB1, 0x5A, 0x40,
            0x40, 2, 0x20, 4, 0x1F, 0xFE, 0x1F, 0x9A, 0xD0, 0, 0xD0, 0,
        ];
        let times = [8190, 16_280, 16_488, 16_488, 16_696, 16_696].map(Some);
        assert_eq!(feedback(&c).packets, times);

        // A list of two bits each, where the reserved status brings no time.
        let b = [
            0xAF, 0xCD, 0, 6, 0xFA, 0x17, 0xFA, 0x17, 0x19, 0x3D, 0xD8, 0xBB, 1, 0x74, 0, 14, 0x45, 0xB1, 0x5A, 0x40,
            0xD8, 0, 0xF0, 0xFF, 0xD0, 0, 0, 3,
        ];
        let read = feedback(&b);
        assert_eq!((read.packets.len(), &read.packets[..3]), (14, &[Some(208), Some(208), None][..]));

        // A list of one bit each.
        let e = [
            0xAF, 0xCD, 0, 6, 0xFA, 0x17, 0xFA, 0x17, 0x19, 0x3D, 0xD8, 0xBB, 0, 1, 0, 14, 0x10, 0x63, 0x6D, 0, 0xBA,
            0, 0x10, 0xC, 0xC, 0x10, 0, 3,
        ];
        let expected = [Some(16), Some(28), Some(40), None, Some(56)];
        assert_eq!(feedback(&e).packets[..5], expected);
        // Theirs says three bytes of padding where there are two.
        assert_eq!(written(&Rtcp::Feedback(feedback(&e)))[..27], e[..27]);
    }

    /// Examples of draft-holmer-rmcat-transport-wide-cc-extensions-01, sections 3.1.3 and 3.1.4.
    #[test]
    fn lists_of_the_specification() {
        let read = |chunk: [u8; 2], count: u8, times: &[u8]| {
            let mut body = vec![0; 8];
            body.extend([0, 0, 0, count, 0, 0, 0, 0]);
            body.extend(chunk);
            body.extend(times);
            Feedback::read(&body).unwrap().packets
        };
        assert_eq!(read([0, 0xDD], 221, &[]), [None; 221]);
        let got: Vec<bool> = read([0x9F, 0x1C], 14, &[1; 8]).iter().map(Option::is_some).collect();
        assert_eq!(got, [0, 1, 1, 1, 1, 1, 0, 0, 0, 1, 1, 1, 0, 0].map(|b| b == 1));
        let got: Vec<bool> = read([0xCD, 0x50], 7, &[1; 3]).iter().map(Option::is_some).collect();
        assert_eq!(got, [0, 0, 1, 1, 1, 0, 0].map(|b| b == 1));
    }

    #[test]
    fn arrivals_are_reported_within_250_microseconds() {
        // Losses, one that overtook another, a pause, and a turn of the numbers.
        let mut arrivals: Vec<(u16, u64)> = Vec::new();
        let mut at = 5_000_000_000u64;
        for i in 0..900u16 {
            at += [0, 260, 2_300, 40_000][usize::from(i % 4)];
            if i % 7 != 3 && !(300..420).contains(&i) {
                let late = if i % 50 == 0 { 900 } else { 0 };
                arrivals.push((i.wrapping_add(65_000), at - late));
            }
        }
        let (feedback, taken) = Feedback::new(1, 2, 3, &arrivals);
        assert_eq!(taken, arrivals.len());
        let read = self::feedback(&written(&Rtcp::Feedback(feedback.clone())));
        assert_eq!(read, feedback);
        let (_, start) = arrivals[0];
        for (sequence, at) in &arrivals {
            let place = usize::from(sequence.wrapping_sub(65_000));
            let error = (*at as i64 - start as i64) - (read.micros(place).unwrap() - read.micros(0).unwrap());
            assert!(error.abs() < 500, "{error}");
        }
        assert_eq!(read.packets.iter().flatten().count(), arrivals.len());
    }

    #[test]
    fn what_does_not_fit_waits_for_the_next_message() {
        let second = 1_000_000;
        // Nine seconds do not fit in 16 bits, nor does a gap of 5000 packets.
        assert_eq!(Feedback::new(1, 2, 0, &[(1, 0), (2, second), (3, 10 * second)]).1, 2);
        assert_eq!(Feedback::new(1, 2, 0, &[(1, 0), (5001, 1)]).1, 1);
        // Out of order, or twice: never a list that lies.
        assert_eq!(Feedback::new(1, 2, 0, &[(5, 0), (5, 1)]).1, 1);
        assert_eq!(Feedback::new(1, 2, 0, &[]), (Feedback { sender: 1, media: 2, ..Default::default() }, 0));
        // The time of a computer that has been on for a year.
        let (late, _) = Feedback::new(1, 2, 0, &[(1, 365 * 86_400 * second)]);
        assert_eq!(self::feedback(&written(&Rtcp::Feedback(late.clone()))), late);
    }

    #[test]
    fn small_messages_do_not_become_large_lists() {
        let mut body = vec![0; 8];
        body.extend([0, 0, 0xFF, 0xFF, 0, 0, 0, 0]);
        body.extend([0x1F, 0xFF].repeat(9));
        assert_eq!(Feedback::read(&body), None);
        // Runs of nothing.
        body[10..12].copy_from_slice(&[0, 9]);
        body.splice(16.., [0; 40]);
        assert_eq!(Feedback::read(&body), None);
    }
}
