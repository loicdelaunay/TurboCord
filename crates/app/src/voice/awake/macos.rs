use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

/// Also tells macOS not to slow us down when the window is hidden.
pub struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl Awake {
    pub fn keep(reason: String, _: &tokio::runtime::Handle) -> Self {
        // Without the option about the display, which may go off.
        let options = NSActivityOptions::UserInitiated;
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &NSString::from_str(&reason)))
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: this is what `beginActivity` gave, and it ends once.
        unsafe {
            NSProcessInfo::processInfo().endActivity(&self.0);
        }
    }
}
