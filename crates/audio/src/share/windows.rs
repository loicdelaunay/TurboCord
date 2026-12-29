//! What Windows calls the loopback of a process: the sound of one program, or of everything but
//! one, with those that it started. Windows 11 documents it; Windows 10 has it since version 2004.
//! A program that TurboCord itself started, a browser opened by a link for instance, is left out
//! with it.

use super::{Heard, Why};
use crate::{Error, Format, Input, SAMPLE_RATE};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};

const FORMAT: Format = Format { channels: 2, rate: SAMPLE_RATE };
/// Between two looks at whether to stop, while nothing plays.
const TICK_MS: u32 = 200;
/// To begin. Nobody is asked for anything: only a busy computer takes long.
const START: Duration = Duration::from_secs(10);

struct Recorder {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn open(heard: Heard, input: Box<dyn Input>) -> Result<Box<dyn Send>, Why> {
    let stop = Arc::new(AtomicBool::new(false));
    let (begun, begins) = mpsc::channel();
    let stopped = stop.clone();
    let run = move || {
        let mut input = input;
        if let Err(error) = record(heard, &mut *input, &stopped, &begun)
            && begun.send(Err(error.clone())).is_err()
            && !stopped.load(Relaxed)
        {
            input.failed(Error::Lost);
        }
    };
    let thread = thread::Builder::new().name("shared-sound".into()).spawn(run).map_err(|_| Error::Lost)?;
    let recorder = Recorder { stop, thread: Some(thread) };
    match begins.recv_timeout(START) {
        Ok(Ok(())) => Ok(Box::new(recorder)),
        Ok(Err(error)) => {
            tracing::info!("the sound of programs cannot be shared: {error}");
            Err(Why::Unsupported)
        }
        Err(_) => Err(Error::NoAnswer.into()),
    }
}

fn record(
    heard: Heard,
    input: &mut dyn Input,
    stop: &AtomicBool,
    begun: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let text = |e: wasapi::WasapiError| e.to_string();
    windows_core::init_mta().map_err(|e| e.to_string())?;
    let (process, include) = match heard {
        Heard::Computer => (std::process::id(), false),
        Heard::Program(process) => (process, true),
    };
    let mut client = AudioClient::new_application_loopback_client(process, include).join().map_err(text)?;
    let format = WaveFormat::new(32, 32, SampleType::Float, FORMAT.rate as usize, 2, None);
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 200_000 };
    client.initialize_client(&format, Direction::Capture, mode, None).map_err(text)?;
    let event = client.set_get_eventhandle().map_err(text)?;
    let capture = client.get_audiocaptureclient().map_err(text)?;
    client.start_stream().map_err(text)?;
    let _ = begun.send(Ok(()));
    let (mut bytes, mut samples) = (Vec::new(), Vec::new());
    while !stop.load(Relaxed) {
        // Nothing plays: that is not an error.
        let _ = event.wait_for_event(TICK_MS);
        while let Some(frames @ 1..) = capture.get_next_packet_size().map_err(text)? {
            bytes.resize(frames as usize * format.get_blockalign() as usize, 0);
            let (read, about) = capture.read_from_device(&mut bytes).map_err(text)?;
            let read = &bytes[..read as usize * format.get_blockalign() as usize];
            samples.clear();
            let sample = |bytes: &[u8; 4]| if about.flags.silent { 0.0 } else { f32::from_le_bytes(*bytes) };
            samples.extend(read.as_chunks::<4>().0.iter().map(sample));
            input.heard(FORMAT, &samples);
        }
    }
    client.stop_stream().map_err(text)
}
