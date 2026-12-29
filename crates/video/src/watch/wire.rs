//! What the application and a decoding process say to each other, over two pipes. Every number is a
//! `u32`, the lowest byte first. One question, one answer, in turn: neither side ever has to guess.

use crate::{MAX_ENCODED, MAX_PIXELS, picture};
use std::io::{self, Read, Write};

/// Of every question and answer: four numbers.
const HEADER: usize = 16;

/// A picture to decode. Without any byte, the last one is shown again.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Question {
    pub keyframe: bool,
    /// The most to show. `None`: another picture comes right behind, and this one only serves it.
    pub show: Option<(u32, u32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// The codec is open and the rights are given up. The first answer, to no question. The number
    /// names the codec.
    Ready(u32),
    /// Decoded, and there is nothing new to see.
    Nothing,
    /// Followed by the picture, in three planes.
    Picture { size: (u32, u32), colours: u8 },
    /// Nothing can be decoded until a whole picture.
    Damaged,
    /// The first and the last answer: nothing will be decoded.
    Unable,
}

fn write(out: &mut impl Write, numbers: [u32; 4]) -> io::Result<()> {
    let mut header = [0; HEADER];
    header.as_chunks_mut().0.iter_mut().zip(numbers).for_each(|(to, number)| *to = number.to_le_bytes());
    out.write_all(&header)
}

fn read(from: &mut impl Read) -> io::Result<[u32; 4]> {
    let mut header = [0; HEADER];
    from.read_exact(&mut header)?;
    Ok(std::array::from_fn(|i| u32::from_le_bytes(std::array::from_fn(|byte| header[i * 4 + byte]))))
}

fn wrong(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl Question {
    pub fn write(self, out: &mut impl Write, data: &[u8]) -> io::Result<()> {
        let (width, height) = self.show.unwrap_or_default();
        write(out, [u32::from(self.keyframe), width, height, data.len() as u32])?;
        out.write_all(data)?;
        out.flush()
    }

    /// Fills `data`.
    pub fn read(from: &mut impl Read, data: &mut Vec<u8>) -> io::Result<Self> {
        let [keyframe, width, height, len] = read(from)?;
        if len as usize > MAX_ENCODED {
            return Err(wrong("too long"));
        }
        data.resize(len as usize, 0);
        from.read_exact(data)?;
        Ok(Self { keyframe: keyframe == 1, show: (width > 0 && height > 0).then_some((width, height)) })
    }
}

impl Answer {
    pub fn write(self, out: &mut impl Write, planar: &[u8]) -> io::Result<()> {
        let numbers = match self {
            Self::Ready(codec) => [0, codec, 0, 0],
            Self::Nothing => [1, 0, 0, 0],
            Self::Picture { size, colours } => [2, size.0, size.1, u32::from(colours)],
            Self::Damaged => [3, 0, 0, 0],
            Self::Unable => [4, 0, 0, 0],
        };
        write(out, numbers)?;
        out.write_all(planar)?;
        out.flush()
    }

    /// Fills `planar` for a picture. Whoever answers may have been taken over by what it decodes:
    /// nothing it says is believed, beginning with the size, compared with the one that was asked.
    pub fn read(from: &mut impl Read, asked: Option<(u32, u32)>, planar: &mut Vec<u8>) -> io::Result<Self> {
        Ok(match read(from)? {
            [0, codec, ..] => Self::Ready(codec),
            [1, ..] => Self::Nothing,
            [2, width, height, colours] => {
                let Some(most) = asked else { return Err(wrong("not asked for")) };
                let fits = |side: u32, most: u32| side >= 2 && side.is_multiple_of(2) && side <= most.max(2);
                if !fits(width, most.0) || !fits(height, most.1) || width.saturating_mul(height) > MAX_PIXELS {
                    return Err(wrong("size"));
                }
                planar.resize(picture::planar_len((width, height)), 0);
                from.read_exact(planar)?;
                Self::Picture { size: (width, height), colours: colours as u8 }
            }
            [3, ..] => Self::Damaged,
            [4, ..] => Self::Unable,
            _ => return Err(wrong("answer")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_and_answers_go_through() {
        let mut pipe = Vec::new();
        let question = Question { keyframe: true, show: Some((640, 360)) };
        question.write(&mut pipe, b"abc").unwrap();
        let mut data = vec![9; 100];
        assert_eq!(Question::read(&mut &pipe[..], &mut data).unwrap(), question);
        assert_eq!(data, b"abc");

        let answers = [
            Answer::Ready(1),
            Answer::Nothing,
            Answer::Picture { size: (4, 2), colours: 3 },
            Answer::Damaged,
            Answer::Unable,
        ];
        for answer in answers {
            let planes: &[u8] = if matches!(answer, Answer::Picture { .. }) { &[7; 12] } else { &[] };
            let mut pipe = Vec::new();
            answer.write(&mut pipe, planes).unwrap();
            let mut planar = Vec::new();
            assert_eq!(Answer::read(&mut &pipe[..], Some((4, 4)), &mut planar).unwrap(), answer);
            assert_eq!(planar, planes);
        }
    }

    #[test]
    fn nothing_senseless_is_believed() {
        let picture = |width: u32, height: u32, asked: Option<(u32, u32)>| {
            let mut pipe = Vec::new();
            super::write(&mut pipe, [2, width, height, 0]).unwrap();
            pipe.resize(HEADER + 4096, 0);
            let mut planar = Vec::new();
            let answer = Answer::read(&mut &pipe[..], asked, &mut planar);
            assert!(planar.capacity() < 1 << 16, "nothing is reserved for a lie");
            answer
        };
        assert!(picture(32, 32, Some((32, 32))).is_ok());
        assert!(picture(34, 32, Some((32, 32))).is_err(), "larger than asked");
        assert!(picture(31, 32, Some((32, 32))).is_err());
        assert!(picture(0, 0, Some((32, 32))).is_err());
        assert!(picture(u32::MAX - 1, u32::MAX - 1, Some((u32::MAX, u32::MAX))).is_err());
        assert!(picture(32, 32, None).is_err(), "not asked for");

        let mut pipe = Vec::new();
        super::write(&mut pipe, [0, 0, 0, u32::MAX]).unwrap();
        assert!(Question::read(&mut &pipe[..], &mut Vec::new()).is_err());
        super::write(&mut pipe, [77, 0, 0, 0]).unwrap();
        assert!(Answer::read(&mut &pipe[HEADER..], None, &mut Vec::new()).is_err());
    }
}
