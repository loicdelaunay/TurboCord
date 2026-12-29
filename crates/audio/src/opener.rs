//! Opens and closes devices, away from the thread where every millisecond is heard: a headset can
//! take a second, and a sound server that hangs may never answer.

use crate::{Backend, DeviceId, Error, Input, OpenDevice, Output};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, Thread};
use std::time::Duration;

/// How often to look whether the system changed its mind about the default device, or whether the
/// chosen one came back. Only while a device is open.
const LOOK: Duration = Duration::from_secs(2);

pub enum End {
    Input(Box<dyn Input>),
    Output(Box<dyn Output>),
}

pub struct Order {
    /// Given back with the answer: an order given meanwhile makes it worthless.
    pub number: u64,
    pub device: Option<DeviceId>,
    /// The one the user chose, while this one replaces it.
    pub missing: Option<DeviceId>,
    /// `None` closes.
    pub end: Option<End>,
}

pub enum Answer {
    Open(String),
    Failed(Error),
    /// Another device should be used now.
    Outdated,
}

/// `true` stands for the input.
pub type Reply = (bool, u64, Answer);

pub struct Opener {
    pub orders: Sender<(bool, Order)>,
    pub answers: Receiver<Reply>,
}

/// The thread ends when `orders` is dropped, unless a device holds it for ever.
pub fn start(backend: Box<dyn Backend>, engine: Thread) -> std::io::Result<Opener> {
    let (orders, received) = channel();
    let (answer, answers) = channel();
    thread::Builder::new().name("voice-devices".into()).spawn(move || run(backend, &received, &answer, &engine))?;
    Ok(Opener { orders, answers })
}

#[derive(Default)]
struct Slot {
    number: u64,
    missing: Option<DeviceId>,
    device: Option<Box<dyn OpenDevice>>,
}

fn run(mut backend: Box<dyn Backend>, orders: &Receiver<(bool, Order)>, answers: &Sender<Reply>, engine: &Thread) {
    let mut slots = [Slot::default(), Slot::default()];
    let tell = |input: bool, number: u64, answer: Answer| {
        let _ = answers.send((input, number, answer));
        engine.unpark();
    };
    loop {
        let (input, order) = if slots.iter().any(|slot| slot.device.is_some()) {
            match orders.recv_timeout(LOOK) {
                Ok(order) => order,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    for (index, slot) in slots.iter_mut().enumerate() {
                        let input = index == 0;
                        let Some(device) = &mut slot.device else { continue };
                        let back = |missing: &DeviceId, backend: &mut Box<dyn Backend>| {
                            backend.devices().is_ok_and(|devices| {
                                let devices = if input { devices.inputs } else { devices.outputs };
                                devices.iter().any(|device| device.id == *missing)
                            })
                        };
                        if device.outdated() || slot.missing.as_ref().is_some_and(|missing| back(missing, &mut backend))
                        {
                            slot.missing = None;
                            tell(input, slot.number, Answer::Outdated);
                        }
                    }
                    continue;
                }
            }
        } else {
            let Ok(order) = orders.recv() else { return };
            order
        };
        let slot = &mut slots[usize::from(!input)];
        // First: some systems refuse to share, and others do not like two streams at once.
        slot.device = None;
        slot.number = order.number;
        slot.missing = order.missing;
        let opened = match order.end {
            None => continue,
            Some(End::Input(end)) => backend.open_input(order.device.as_ref(), end),
            Some(End::Output(end)) => backend.open_output(order.device.as_ref(), end),
        };
        match opened {
            Ok(device) => {
                tell(input, order.number, Answer::Open(device.name().to_owned()));
                slot.device = Some(device);
            }
            Err(error) => tell(input, order.number, Answer::Failed(error)),
        }
    }
}
