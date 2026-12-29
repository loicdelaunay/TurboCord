//! What the application calls inside of the sandbox. One instance holds one model and
//! has no imports: it can only compute.
//!
//! The memory given by [`reserve`] comes back with the call that uses it.

use fxtranslate::engine::Engine;
use std::cell::RefCell;

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
    /// The last translation, until the next one.
    static ANSWER: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Room for the application to write `len` bytes.
#[unsafe(no_mangle)]
pub extern "C" fn reserve(len: usize) -> *mut u8 {
    Box::into_raw(vec![0_u8; len].into_boxed_slice()).cast()
}

/// # Safety
/// `at` comes from `reserve(len)` and is used once.
unsafe fn take(at: *mut u8, len: usize) -> Box<[u8]> {
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(at, len)) }
}

/// Reads a model and its vocabularies. Returns whether it could.
///
/// # Safety
/// Each pair comes from [`reserve`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn load(
    model: *mut u8,
    model_len: usize,
    source: *mut u8,
    source_len: usize,
    target: *mut u8,
    target_len: usize,
) -> u32 {
    let (model, source, target) =
        unsafe { (take(model, model_len), take(source, source_len), take(target, target_len)) };
    let Ok(engine) = Engine::from_bytes(&model, &source, &target) else { return 0 };
    ENGINE.set(Some(engine));
    1
}

/// Translates UTF-8 text. Returns the address of the answer and its length, in the high
/// and in the low half.
///
/// # Safety
/// The pair comes from [`reserve`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn translate(text: *mut u8, len: usize) -> u64 {
    let text = unsafe { take(text, len) };
    let text = String::from_utf8_lossy(&text);
    let answer = ENGINE.with_borrow(|e| e.as_ref().map(|e| e.translate_long(&text)).unwrap_or_default());
    let place = ((answer.as_ptr() as u64) << 32) | answer.len() as u64;
    ANSWER.set(answer);
    place
}
