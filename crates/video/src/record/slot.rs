//! Room for one picture, between the thread that fetches it and the one that encodes it: a slow
//! encoder gets fewer pictures, never older ones.

use crate::{Error, Result};
use moq_video::Frame;
use parking_lot::Mutex;
use std::sync::Arc;
use tokio::sync::Notify;

#[derive(Default)]
struct Slot {
    state: Mutex<State>,
    filled: Notify,
}

#[derive(Default)]
struct State {
    frame: Option<Frame>,
    /// Why nothing more will come. Said once the last picture was taken.
    ended: Option<Error>,
}

pub struct Writer(Arc<Slot>);

pub struct Reader {
    slot: Arc<Slot>,
    /// Stops the other side when it goes.
    _stop: Box<dyn Send>,
}

pub fn slot(stop: impl Send + 'static) -> (Writer, Reader) {
    let slot = Arc::new(Slot::default());
    (Writer(slot.clone()), Reader { slot, _stop: Box::new(stop) })
}

impl Writer {
    pub fn put(&self, frame: Frame) {
        self.0.state.lock().frame = Some(frame);
        self.0.filled.notify_one();
    }

    #[cfg(feature = "testing")]
    pub fn is_read(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }

    pub fn end(&self, error: Error) {
        self.0.state.lock().ended.get_or_insert(error);
        self.0.filled.notify_one();
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.end(Error::Lost);
    }
}

impl Reader {
    pub async fn next(&mut self) -> Result<Frame> {
        loop {
            {
                let state = &mut *self.slot.state.lock();
                if let Some(frame) = state.frame.take() {
                    return Ok(frame);
                }
                if let Some(error) = &state.ended {
                    return Err(error.clone());
                }
            }
            self.slot.filled.notified().await;
        }
    }
}
