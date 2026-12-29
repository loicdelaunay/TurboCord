//! Cuts an H.264 picture into payloads, and puts it back together (RFC 6184, packetization mode 1).
//!
//! What is cut is already encrypted end to end: the encryption leaves in clear what is read here,
//! the first byte of each unit, and sees to it that no start code appears by accident.

/// Of a payload, for the whole datagram to stay under 1200 bytes with the headers, the extensions,
/// the seal and the number that a packet sent again has in addition.
pub const MAX_PAYLOAD: usize = 1120;

const START: [u8; 4] = [0, 0, 0, 1];
/// Types of units: a slice of a whole picture, the parameters that come before it.
const WHOLE: u8 = 5;
const PARAMETERS: u8 = 7;
/// Types of payloads: several units, and a part of one.
const SEVERAL: u8 = 24;
const PART: u8 = 28;

const TYPE: u8 = 0x1F;
/// How much a unit matters, and whether it is damaged.
const REST: u8 = 0xE0;

/// Units of a picture, without their start codes.
fn units(picture: &[u8]) -> impl Iterator<Item = &[u8]> {
    // The code found last: where it begins and where it ends.
    let next = |from: usize| {
        let at = from + picture.get(from..)?.windows(3).position(|w| w == [0, 0, 1])?;
        // A zero before it belongs to the code, which is then of four bytes.
        Some((at - usize::from(at > from && picture[at - 1] == 0), at + 3))
    };
    let mut start = next(0).map(|(_, end)| end);
    std::iter::from_fn(move || {
        let from = start?;
        let following = next(from);
        start = following.map(|(_, end)| end);
        picture.get(from..following.map_or(picture.len(), |(begin, _)| begin))
    })
    .filter(|unit| !unit.is_empty())
}

/// Whether a picture can be shown without the ones before.
pub fn is_whole(picture: &[u8]) -> bool {
    units(picture).any(|unit| unit[0] & TYPE == WHOLE)
}

/// The payloads of a picture, in order, of `max` bytes at most.
pub fn split(picture: &[u8], max: usize) -> Vec<Vec<u8>> {
    let max = max.max(3);
    let mut out: Vec<Vec<u8>> = Vec::new();
    // Small units waiting to leave together, with the size that takes.
    let mut together: Vec<&[u8]> = Vec::new();
    let mut size = 1;
    let leave = |together: &mut Vec<&[u8]>, out: &mut Vec<Vec<u8>>| {
        match together[..] {
            [] => {}
            [alone] => out.push(alone.to_vec()),
            _ => {
                let damaged = together.iter().fold(0, |all, unit| all | unit[0] & 0x80);
                let matters = together.iter().map(|unit| unit[0] & 0x60).max().unwrap_or_default();
                let mut payload = vec![damaged | matters | SEVERAL];
                for unit in &*together {
                    payload.extend((unit.len() as u16).to_be_bytes());
                    payload.extend(*unit);
                }
                out.push(payload);
            }
        }
        together.clear();
    };
    for unit in units(picture) {
        let room = 2 + unit.len();
        if size + room > max {
            leave(&mut together, &mut out);
            size = 1;
        }
        if unit.len() > max {
            let (header, content) = (unit[0], &unit[1..]);
            let mut parts = content.chunks(max - 2).peekable();
            let mut first = true;
            while let Some(part) = parts.next() {
                let place = u8::from(first) << 7 | u8::from(parts.peek().is_none()) << 6;
                let mut payload = Vec::with_capacity(2 + part.len());
                payload.extend([header & REST | PART, place | header & TYPE]);
                payload.extend(part);
                out.push(payload);
                first = false;
            }
            continue;
        }
        together.push(unit);
        size += room;
    }
    leave(&mut together, &mut out);
    out
}

/// Whether a whole picture begins in this payload: it holds its parameters, without which nothing can
/// be shown. A first slice alone does not count: its parameters may only be late.
pub fn begins_whole(payload: &[u8]) -> bool {
    let whole = |unit: u8| unit & TYPE == PARAMETERS;
    match payload {
        [first, second, ..] if first & TYPE == PART => second & 0x80 != 0 && whole(*second),
        [first, rest @ ..] if first & TYPE == SEVERAL => several(rest).flatten().any(|unit| whole(unit[0])),
        [first, ..] => whole(*first),
        [] => false,
    }
}

/// The units of a payload that holds several. `None` once for a size that is wrong.
fn several(mut rest: &[u8]) -> impl Iterator<Item = Option<&[u8]>> {
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let unit = rest.split_first_chunk::<2>().and_then(|(size, after)| {
            let (unit, after) = after.split_at_checked(u16::from_be_bytes(*size).into())?;
            (!unit.is_empty()).then_some((unit, after))
        });
        rest = unit.map_or(&[], |(_, after)| after);
        Some(unit.map(|(unit, _)| unit))
    })
}

/// Puts a picture back together from all its payloads, in order. `None` when they do not make one,
/// or make more than `max` bytes.
pub fn join<'a>(payloads: impl IntoIterator<Item = &'a [u8]>, max: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    // The type of the unit whose parts are coming.
    let mut open: Option<u8> = None;
    for payload in payloads {
        let first = *payload.first()?;
        let kind = first & TYPE;
        // A unit that was not finished never will be.
        (kind == PART || open.is_none()).then_some(())?;
        match kind {
            1..=23 => {
                out.extend(START);
                out.extend(payload);
            }
            SEVERAL => {
                for unit in several(&payload[1..]) {
                    out.extend(START);
                    out.extend(unit?);
                }
            }
            PART => {
                let [_, second, part @ ..] = payload else { return None };
                let unit = second & TYPE;
                if second & 0x80 != 0 {
                    open.is_none().then_some(())?;
                    out.extend(START);
                    out.push(first & REST | unit);
                    open = Some(unit);
                }
                (open == Some(unit)).then_some(())?;
                out.extend(part);
                if second & 0x40 != 0 {
                    open = None;
                }
            }
            _ => return None,
        }
        (out.len() <= max).then_some(())?;
    }
    (open.is_none() && !out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draws(mut state: u32) -> impl FnMut(usize) -> usize {
        move |below| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as usize % below.max(1)
        }
    }

    /// Units of these types and sizes, whose content holds no start code.
    fn picture(shape: &[(u8, usize)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, (kind, size)) in shape.iter().enumerate() {
            out.extend(START);
            out.push(0x60 | kind);
            out.extend((1..*size).map(|n| ((n * 7 + i) % 250) as u8 + 2));
        }
        out
    }

    fn joined(payloads: &[Vec<u8>]) -> Option<Vec<u8>> {
        join(payloads.iter().map(Vec::as_slice), 1 << 20)
    }

    #[test]
    fn a_picture_comes_back_as_it_was() {
        for shape in [
            &[(7, 12), (8, 4), (5, 30_000)][..],
            &[(1, 1)],
            &[(1, MAX_PAYLOAD)],
            &[(1, MAX_PAYLOAD + 1)],
            &[(1, MAX_PAYLOAD - 3), (1, 1), (1, 1)],
            &[(9, 2), (7, 12), (8, 4), (6, 20), (5, 900), (5, 1200), (5, 10)],
        ] {
            let picture = picture(shape);
            for max in [3, 60, MAX_PAYLOAD] {
                let payloads = split(&picture, max);
                assert!(payloads.iter().all(|p| p.len() <= max.max(1)), "{shape:?} {max}");
                assert!(joined(&payloads).is_some_and(|back| back == picture), "{shape:?} {max}");
            }
        }
        // The parameters leave together, the picture in as many parts as needed.
        let payloads = split(&picture(&[(7, 12), (8, 4), (5, 3000)]), MAX_PAYLOAD);
        let kinds: Vec<_> = payloads.iter().map(|p| p[0] & TYPE).collect();
        assert_eq!(kinds, [SEVERAL, PART, PART, PART]);
        assert_eq!(payloads.iter().map(|p| begins_whole(p)).collect::<Vec<_>>(), [true, false, false, false]);
        assert_eq!(payloads[1][1], 0x85);
    }

    #[test]
    fn start_codes_of_three_bytes_and_zeros_at_the_end_are_kept() {
        let odd = [&[0, 0, 1, 0x67, 9][..], &[0, 0, 1, 0x65, 5, 0, 0, 0, 0, 1, 0x65, 6, 0]].concat();
        // The second unit ends with a zero, as what was encrypted may.
        let found: Vec<_> = units(&odd).collect();
        assert_eq!(found, [&[0x67, 9][..], &[0x65, 5, 0], &[0x65, 6, 0]]);
        let back = joined(&split(&odd, MAX_PAYLOAD)).unwrap();
        assert_eq!(units(&back).collect::<Vec<_>>(), found);
        assert!(is_whole(&odd) && !is_whole(&picture(&[(1, 50), (6, 5)])));
        assert!(split(b"no start code", 50).is_empty() && split(&[], 50).is_empty());
        assert!(split(&[0, 0, 0, 1], 50).is_empty() && split(&[0, 0, 1, 0, 0, 1], 50).is_empty());
    }

    #[test]
    fn missing_or_mixed_parts_make_no_picture() {
        let whole = split(&picture(&[(5, 4000)]), MAX_PAYLOAD);
        for lost in 0..whole.len() {
            let mut some = whole.clone();
            some.remove(lost);
            // The middle can only be missed by the numbers of the packets.
            assert_eq!(joined(&some).is_some(), (1..whole.len() - 1).contains(&lost), "{lost}");
        }
        let twice = [whole.clone(), whole.clone()].concat();
        assert!(joined(&twice).is_some(), "two units");
        assert!(joined(&[&whole[..2], &[vec![0x61, 1]], &whole[2..]].concat()).is_none());
        assert!(join(whole.iter().map(Vec::as_slice), 3999).is_none(), "too large");
        for bad in [&[][..], &[24, 0, 5, 1], &[24, 0, 0], &[24, 9], &[28], &[0], &[25, 1], &[29, 1, 1], &[30]] {
            assert!(join([bad], 1000).is_none(), "{bad:?}");
            begins_whole(bad);
        }
        assert!(join([], 1000).is_none());
    }

    #[test]
    fn noise_never_panics_and_what_is_cut_comes_back() {
        let mut draw = draws(3);
        for _ in 0..20_000 {
            // Many zeros and ones, for start codes to come up everywhere.
            let noise: Vec<u8> = (0..draw(200)).map(|_| [0, 0, 1, 3, 24, 28, 0x85, draw(256) as u8][draw(8)]).collect();
            let payloads = split(&noise, 3 + draw(40));
            let before: Vec<_> = units(&noise).map(<[u8]>::to_vec).collect();
            assert_eq!(payloads.is_empty(), before.is_empty());
            // Types that are not of units cannot travel.
            if before.iter().all(|u| (1..=23).contains(&(u[0] & TYPE))) && !before.is_empty() {
                let back = joined(&payloads).unwrap();
                assert_eq!(units(&back).collect::<Vec<_>>(), before);
            }
            let cut = draw(5) + 1;
            _ = join(noise.chunks(cut), 100);
            noise.chunks(cut).for_each(|part| _ = begins_whole(part));
        }
    }
}
