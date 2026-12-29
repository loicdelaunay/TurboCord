//! The H.264 decoder of Windows, in the memory of the processor: the graphics card would take the
//! rights that this process gives up.

#![allow(unsafe_code, reason = "Media Foundation is made of C++ interfaces")]

use super::codec::{Decode, MEDIA_FOUNDATION};
use crate::{MAX_PIXELS, picture, system::has_media_foundation};
use moq_video::{Color, Frame, I420, Size};
use std::mem::ManuallyDrop;
use windows::Win32::{
    Media::MediaFoundation::{
        CLSID_MSH264DecoderMFT, IMFMediaType, IMFSample, IMFTransform, MF_E_NOTACCEPTING,
        MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_LOW_LATENCY, MF_MT_DEFAULT_STRIDE,
        MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE, MF_VERSION,
        MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFSTARTUP_LITE,
        MFSampleExtension_FrameCorruption, MFStartup, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFVideoArea,
        MFVideoFormat_H264, MFVideoFormat_NV12,
    },
    System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
};
use windows::core::Result;

pub struct Decoder {
    transform: IMFTransform,
    count: i64,
    layout: Layout,
    color: Option<Color>,
    broken: bool,
}

/// How the pictures that come out are laid out.
#[derive(Clone, Copy, Default)]
struct Layout {
    stride: usize,
    /// Rows, with those that only complete the last blocks.
    rows: usize,
    /// What is to be seen.
    size: (u32, u32),
    /// The bytes that each takes.
    bytes: u32,
}

impl Decoder {
    pub fn new() -> Option<Self> {
        if !has_media_foundation() {
            return None;
        }
        // SAFETY: this process does nothing else with either, and keeps both until its end.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            MFStartup(MF_VERSION, MFSTARTUP_LITE).ok()?;
        }
        Self::open().ok()
    }

    fn open() -> Result<Self> {
        // SAFETY: calls in the order that its documentation asks for.
        unsafe {
            let transform: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            // Each picture as soon as it is decoded: none refers to a later one.
            transform.GetAttributes()?.SetUINT32(&MF_LOW_LATENCY, 1)?;
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            transform.SetInputType(0, &input, 0)?;
            let mut decoder = Self { transform, count: 0, layout: Layout::default(), color: None, broken: true };
            decoder.agree()?;
            decoder.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            decoder.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(decoder)
        }
    }

    /// On the pictures that come out: again each time that the stream says another size.
    fn agree(&mut self) -> Result<()> {
        // SAFETY: only reads what it is given.
        unsafe {
            let mut index = 0;
            let output = loop {
                let output = self.transform.GetOutputAvailableType(0, index)?;
                if output.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
                    break output;
                }
                index += 1;
            };
            self.transform.SetOutputType(0, &output, 0)?;
            self.layout = Layout::of(&output)?;
            let info = self.transform.GetOutputStreamInfo(0)?;
            self.layout.bytes = info.cbSize;
            if info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0 {
                // Only with a graphics card, which we never give it.
                return Err(MF_E_NOTACCEPTING.into());
            }
        }
        Ok(())
    }

    fn give(&mut self, data: &[u8]) -> Result<()> {
        // SAFETY: the bytes are copied within the buffer that was just made for them.
        unsafe {
            let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut at = std::ptr::null_mut();
            buffer.Lock(&mut at, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), at, data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(data.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            self.count += 1;
            sample.SetSampleTime(self.count * 333_333)?;
            sample.SetSampleDuration(333_333)?;
            self.transform.ProcessInput(0, &sample, 0)
        }
    }

    /// The next picture, `None` when it wants more first.
    fn take(&mut self) -> Result<Option<IMFSample>> {
        // At most one change of size for each picture given, and some room.
        for _ in 0..8 {
            // SAFETY: both places are taken back whatever the answer.
            let (done, sample) = unsafe {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&MFCreateMemoryBuffer(self.layout.bytes)?)?;
                let mut out = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(Some(sample)),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let done = self.transform.ProcessOutput(0, &mut out, &mut 0);
                let [out] = out;
                drop(ManuallyDrop::into_inner(out.pEvents));
                (done, ManuallyDrop::into_inner(out.pSample))
            };
            match done {
                Ok(()) => return Ok(sample),
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.agree()?,
                Err(e) => return Err(e),
            }
        }
        Err(MF_E_TRANSFORM_STREAM_CHANGE.into())
    }

    fn frame(&self, sample: &IMFSample) -> Option<Frame> {
        // SAFETY: what is locked is read before it is unlocked, within the length that is given.
        let planar = unsafe {
            if sample.GetUINT32(&MFSampleExtension_FrameCorruption).unwrap_or(0) != 0 {
                return None;
            }
            let buffer = sample.ConvertToContiguousBuffer().ok()?;
            let (mut at, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut at, None, Some(&mut length)).ok()?;
            let planar = self.layout.planar(std::slice::from_raw_parts(at, length as usize));
            buffer.Unlock().ok()?;
            planar?
        };
        let size = Size::new(self.layout.size.0, self.layout.size.1);
        let planar = I420::new(size, planar).ok()?;
        picture::frame(
            match self.color {
                Some(color) => planar.with_color(color),
                None => planar,
            },
            0,
        )
    }
}

impl Layout {
    fn of(output: &IMFMediaType) -> Result<Self> {
        // SAFETY: an area is made of plain numbers.
        let (coded, stride, area) = unsafe {
            let coded = output.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let stride = output.GetUINT32(&MF_MT_DEFAULT_STRIDE).ok();
            let mut area = [0u8; size_of::<MFVideoArea>()];
            let read = output.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None);
            let area = read.ok().map(|()| std::ptr::read_unaligned(area.as_ptr().cast::<MFVideoArea>()));
            (((coded >> 32) as u32, coded as u32), stride, area)
        };
        // Parts cut from the left or the top are not in what we announce, and stay visible.
        let seen = area
            .map_or(coded, |area| (coded.0.min(area.Area.cx.max(0) as u32), coded.1.min(area.Area.cy.max(0) as u32)));
        let stride = stride.map_or(coded.0 as usize, |stride| (stride as i32).unsigned_abs() as usize);
        Ok(Self { stride, rows: coded.1 as usize, size: (seen.0 & !1, seen.1 & !1), bytes: 0 })
    }

    /// From one plane of light and one of both colours, to three planes without gaps.
    fn planar(&self, data: &[u8]) -> Option<Vec<u8>> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        if width < 2 || height < 2 || self.size.0.checked_mul(self.size.1)? > MAX_PIXELS {
            return None;
        }
        let mut out = Vec::with_capacity(picture::planar_len(self.size));
        for row in 0..height {
            out.extend_from_slice(data.get(row * self.stride..row * self.stride + width)?);
        }
        let colours = data.get(self.stride * self.rows..)?;
        for first in 0..2 {
            for row in 0..height / 2 {
                let row = colours.get(row * self.stride..row * self.stride + width)?;
                out.extend(row.iter().skip(first).step_by(2));
            }
        }
        Some(out)
    }
}

impl Decode for Decoder {
    fn decode(&mut self, data: &[u8], keyframe: bool) -> std::result::Result<Option<Frame>, ()> {
        if keyframe {
            self.color = super::codec::colours(data);
            if self.broken {
                // SAFETY: forgets what came before, as after a loss.
                let _ = unsafe { self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0) };
            }
        } else if self.broken {
            return Err(());
        }
        self.broken = true;
        self.give(data).map_err(|_| ())?;
        let mut last = None;
        while let Some(sample) = self.take().map_err(|_| ())? {
            last = Some(self.frame(&sample).ok_or(())?);
        }
        self.broken = false;
        Ok(last)
    }

    fn id(&self) -> u32 {
        MEDIA_FOUNDATION
    }
}
