#![allow(unsafe_code)]

use std::marker::PhantomData;
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

/// Windows ties the request to the thread that made it: it stays on that of the interface.
pub struct Awake(PhantomData<*const ()>);

impl Awake {
    pub fn keep(_: String, _: &tokio::runtime::Handle) -> Self {
        // SAFETY: takes and gives plain numbers. 0 is a refusal.
        if unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) } == 0 {
            tracing::warn!("the computer may go to sleep during the call");
        }
        Self(PhantomData)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}
