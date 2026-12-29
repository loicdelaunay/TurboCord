//! ScreenCaptureKit, since macOS 13: it records what programs play, and leaves out what we play
//! when asked. It comes with pictures, the smallest that there are, which nobody looks at: it knows
//! no sound alone. The right to see the screen covers both.

#![allow(unsafe_code, reason = "Objective-C")]

use super::{Heard, Why};
use crate::{Error, Format, Input, SAMPLE_RATE};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_foundation::{NSArray, NSError, NSObject};
use objc2_screen_capture_kit::{
    SCContentFilter, SCRunningApplication, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate,
    SCStreamOutput, SCStreamOutputType, SCWindow,
};
use parking_lot::Mutex;
use std::{ptr, sync::mpsc, time::Duration};

/// For each answer of the system, which may be asking the user for something.
const PATIENCE: Duration = Duration::from_secs(10);

/// Handed over once by the queue of the system, then read by one thread.
struct Moved<T>(T);

// SAFETY: see above.
unsafe impl<T> Send for Moved<T> {}

struct Recorder {
    stream: Retained<SCStream>,
    _delegate: Retained<Delegate>,
    _queue: DispatchRetained<DispatchQueue>,
}

// SAFETY: only dropped, which asks the stream to stop: allowed from any thread.
unsafe impl Send for Recorder {}

impl Drop for Recorder {
    fn drop(&mut self) {
        // SAFETY: without a handler, nobody waits for the answer.
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}

pub fn open(heard: Heard, input: Box<dyn Input>) -> Result<Box<dyn Send>, Why> {
    // Asked by name: an older system has neither the class nor the setting.
    let configuration = AnyClass::get(c"SCStreamConfiguration").ok_or(Why::Unsupported)?;
    if !configuration.responds_to(sel!(setExcludesCurrentProcessAudio:)) {
        return Err(Why::Unsupported);
    }
    let content = content()?;
    let filter = filter(&content, heard)?;
    // SAFETY: calls in the order that its documentation asks for, with values that live as long.
    unsafe {
        let settings = SCStreamConfiguration::new();
        settings.setCapturesAudio(true);
        settings.setExcludesCurrentProcessAudio(true);
        settings.setSampleRate(SAMPLE_RATE as isize);
        settings.setChannelCount(2);
        settings.setWidth(2);
        settings.setHeight(2);
        settings.setMinimumFrameInterval(CMTime::new(10, 1));
        let delegate = Delegate::new(input);
        let queue = DispatchQueue::new("io.github.loicdelaunay.TurboCord.sound", None);
        let told = ProtocolObject::from_ref(&*delegate);
        let stream = SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &settings, Some(told));
        let heard = ProtocolObject::from_ref(&*delegate);
        stream
            .addStreamOutput_type_sampleHandlerQueue_error(heard, SCStreamOutputType::Audio, Some(&queue))
            .map_err(|e| Error::Other(e.localizedDescription().to_string()))?;
        let (tell, told) = mpsc::channel();
        let begun = RcBlock::new(move |error: *mut NSError| {
            let _ = tell.send(error.as_ref().map(|error| error.localizedDescription().to_string()));
        });
        stream.startCaptureWithCompletionHandler(Some(&begun));
        let recorder = Recorder { stream, _delegate: delegate, _queue: queue };
        match told.recv_timeout(PATIENCE) {
            Ok(None) => Ok(Box::new(recorder)),
            Ok(Some(error)) => Err(Error::Other(error).into()),
            Err(_) => Err(Error::NoAnswer.into()),
        }
    }
}

/// The screens, windows and programs. Refused without the right to see the screen.
fn content() -> Result<Retained<SCShareableContent>, Error> {
    let (tell, told) = mpsc::channel();
    let handler = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
        // SAFETY: what the system gives, or nothing.
        let _ = tell.send(unsafe { Retained::retain(content) }.map(Moved));
    });
    // SAFETY: the handler is kept by the system until it is called.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
    match told.recv_timeout(PATIENCE) {
        Ok(Some(Moved(content))) => Ok(content),
        Ok(None) => Err(Error::Refused),
        Err(_) => Err(Error::NoAnswer),
    }
}

fn filter(content: &SCShareableContent, heard: Heard) -> Result<Retained<SCContentFilter>, Error> {
    // SAFETY: only reads lists that do not change.
    unsafe {
        let display = content.displays().firstObject().ok_or(Error::NoDevice)?;
        let none = NSArray::<SCWindow>::new();
        Ok(match heard {
            // We are left out by the settings.
            Heard::Computer => {
                SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &display, &none)
            }
            Heard::Program(process) => {
                let programs = content.applications();
                let program = programs.iter().find(|program| u32::try_from(program.processID()) == Ok(process));
                let program = NSArray::<SCRunningApplication>::from_retained_slice(&[program.ok_or(Error::NoDevice)?]);
                SCContentFilter::initWithDisplay_includingApplications_exceptingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &program,
                    &none,
                )
            }
        })
    }
}

struct Ivars {
    input: Mutex<Box<dyn Input>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "TurboCordSharedSound"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl SCStreamDelegate for Delegate {
        #[unsafe(method(stream:didStopWithError:))]
        unsafe fn did_stop(&self, _stream: &SCStream, _error: &NSError) {
            self.ivars().input.lock().failed(Error::Lost);
        }
    }

    unsafe impl SCStreamOutput for Delegate {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn did_output(&self, _stream: &SCStream, sound: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind.0 == SCStreamOutputType::Audio.0 {
                heard(sound, &mut **self.ivars().input.lock());
            }
        }
    }
);

impl Delegate {
    fn new(input: Box<dyn Input>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { input: Mutex::new(input) });
        // SAFETY: the usual way to make an object.
        unsafe { msg_send![super(this), init] }
    }
}

/// Room for two buffers, one for each side: the type of the system only has one.
#[repr(C)]
struct Buffers {
    list: AudioBufferList,
    second: AudioBuffer,
}

/// Numbers of 32 bits, each side in its own buffer, or both in one.
fn heard(sound: &CMSampleBuffer, input: &mut dyn Input) {
    let mut block = ptr::null_mut();
    // SAFETY: zeros are an empty list. The sizes are those of the places given, and what is read is
    // kept by the block until it is let go at the end.
    unsafe {
        let mut buffers: Buffers = std::mem::zeroed();
        let status = sound.audio_buffer_list_with_retained_block_buffer(
            ptr::null_mut(),
            ptr::from_mut(&mut buffers).cast(),
            size_of::<Buffers>(),
            None,
            None,
            0,
            &mut block,
        );
        let Some(_block) = ptr::NonNull::new(block).map(|block| CFRetained::from_raw(block)) else {
            return;
        };
        if status != 0 {
            return;
        }
        let side = |buffer: &AudioBuffer| {
            let data = buffer.mData.cast::<f32>();
            if data.is_null() { &[][..] } else { std::slice::from_raw_parts(data, buffer.mDataByteSize as usize / 4) }
        };
        let first = &buffers.list.mBuffers[0];
        let format = |channels| Format { channels, rate: SAMPLE_RATE };
        match buffers.list.mNumberBuffers {
            2 => {
                let both: Vec<f32> =
                    side(first).iter().zip(side(&buffers.second)).flat_map(|(left, right)| [*left, *right]).collect();
                input.heard(format(2), &both);
            }
            1 => input.heard(format(first.mNumberChannels.clamp(1, 8) as u16), side(first)),
            _ => {}
        }
    }
}
