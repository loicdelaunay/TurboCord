//! Transport compression: one context for the whole life of a connection.

use crate::{Error, Result, ws::MAX_MESSAGE};
use flate2::{Decompress, FlushDecompress, Status};
use zstd::stream::raw::{DParameter, Decoder, InBuffer, Operation, OutBuffer};

/// Kept between frames. What a huge one needed on top is given back.
const KEEP: usize = 256 * 1024;

pub(super) struct Inflater {
    /// Chosen from the first bytes: what the server does matters more than
    /// what was asked for.
    codec: Option<Codec>,
    out: Vec<u8>,
    complete: bool,
}

enum Codec {
    Plain,
    Zlib(Box<Decompress>),
    Zstd(Decoder<'static>),
}

impl Inflater {
    pub fn new() -> Self {
        Self { codec: None, out: Vec::new(), complete: true }
    }

    /// The JSON of a frame, or `None` when its end is still to come.
    pub fn push(&mut self, input: &[u8]) -> Result<Option<&[u8]>> {
        if self.complete {
            self.out.clear();
            self.out.shrink_to(KEEP);
        }
        let codec = match &mut self.codec {
            Some(codec) => codec,
            empty => empty.insert(detect(input)?),
        };
        self.complete = match codec {
            Codec::Plain => {
                self.out.extend_from_slice(input);
                true
            }
            Codec::Zlib(context) => {
                zlib(context, input, &mut self.out)?;
                input.ends_with(&[0, 0, 0xff, 0xff])
            }
            Codec::Zstd(context) => {
                zstd(context, input, &mut self.out)?;
                true
            }
        };
        Ok(self.complete.then_some(self.out.as_slice()))
    }
}

fn detect(input: &[u8]) -> Result<Codec> {
    Ok(match input {
        [0x28, 0xb5, 0x2f, 0xfd, ..] => {
            let mut decoder = Decoder::new().map_err(broken)?;
            // The window is allocated by us but sized by the server.
            decoder.set_parameter(DParameter::WindowLogMax(25)).map_err(broken)?;
            Codec::Zstd(decoder)
        }
        [b'{', ..] => Codec::Plain,
        _ => Codec::Zlib(Box::new(Decompress::new(true))),
    })
}

fn broken<E>(_: E) -> Error {
    Error::Protocol("damaged compressed frame")
}

/// Makes room to write, up to the size a frame may reach.
fn grow(out: &mut Vec<u8>, input: usize) -> Result<()> {
    if out.len() >= MAX_MESSAGE {
        return Err(Error::Protocol("the frame is too large"));
    }
    if out.capacity() == out.len() {
        out.reserve((input * 4).clamp(4096, 1024 * 1024));
    }
    Ok(())
}

fn zlib(context: &mut Decompress, input: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let start = context.total_in();
    loop {
        let rest = &input[(context.total_in() - start) as usize..];
        grow(out, rest.len())?;
        let status = context.decompress_vec(rest, out, FlushDecompress::Sync).map_err(broken)?;
        let consumed = (context.total_in() - start) as usize == input.len();
        // A full output may hide more to come.
        if status == Status::StreamEnd || (consumed && out.len() < out.capacity()) {
            return Ok(());
        }
        if status == Status::BufError && out.len() < out.capacity() {
            return Err(broken(()));
        }
    }
}

fn zstd(context: &mut Decoder<'static>, input: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let mut input = InBuffer::around(input);
    loop {
        grow(out, input.src.len() - input.pos)?;
        let filled = out.len();
        let mut buffer = OutBuffer::around_pos(out, filled);
        context.run(&mut input, &mut buffer).map_err(broken)?;
        if input.pos == input.src.len() && out.len() < out.capacity() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compress, Compression, FlushCompress};
    use zstd::stream::raw::Encoder;

    fn frames() -> Vec<String> {
        let big: String =
            (0..200_000u32).map(|i| (b'a' + (i.wrapping_mul(2_654_435_761) >> 28) as u8) as char).collect();
        vec!["{\"op\":10}".into(), format!("{{\"op\":0,\"d\":\"{big}\"}}"), "{}".into(), format!("{{\"d\":\"{big}\"}}")]
    }

    #[test]
    fn zlib_streams_share_a_context_and_may_be_split() {
        let (mut context, mut inflater) = (Compress::new(Compression::default(), true), Inflater::new());
        for frame in frames() {
            let mut packed = Vec::with_capacity(frame.len() + 1024);
            context.compress_vec(frame.as_bytes(), &mut packed, FlushCompress::Sync).unwrap();
            assert!(packed.ends_with(&[0, 0, 0xff, 0xff]));
            let (a, b) = packed.split_at(packed.len() / 2);
            assert!(inflater.push(a).unwrap().is_none());
            assert_eq!(inflater.push(b).unwrap().unwrap(), frame.as_bytes());
        }
        assert!(inflater.out.capacity() < 1024 * 1024);
        assert!(inflater.push(&[1, 2, 3, 4, 5, 6, 7, 8, 9]).is_err());
    }

    #[test]
    fn zstd_streams_share_a_context() {
        let (mut context, mut inflater) = (Encoder::new(6).unwrap(), Inflater::new());
        for frame in frames() {
            let mut packed = Vec::with_capacity(frame.len() + 1024);
            context.run(&mut InBuffer::around(frame.as_bytes()), &mut OutBuffer::around(&mut packed)).unwrap();
            let filled = packed.len();
            assert_eq!(context.flush(&mut OutBuffer::around_pos(&mut packed, filled)).unwrap(), 0);
            assert_eq!(inflater.push(&packed).unwrap().unwrap(), frame.as_bytes());
        }
        assert!(inflater.push(b"garbage").is_err());
    }

    #[test]
    fn servers_that_do_not_compress_are_understood() {
        let mut inflater = Inflater::new();
        assert_eq!(inflater.push(b"{\"op\":10}").unwrap().unwrap(), b"{\"op\":10}");
        assert_eq!(inflater.push(b"{}").unwrap().unwrap(), b"{}");
    }
}
