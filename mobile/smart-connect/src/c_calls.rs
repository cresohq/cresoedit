//! The functions that `include/creso_smart.h` declares, for the iPhone app.

use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use crate::computers::{self, Error, Read};

/// What went wrong, as the header names it.
const FAILED: i32 = 1;
const NOT_PAIRED: i32 = 2;

const AT_END: i32 = -1;
const TIMED_OUT: i32 = -2;

/// Runs `call`. A problem goes to `problem`, and the caller gets the default instead of an answer.
///
/// # Safety
/// `problem` points to an `int32_t` that can be written.
unsafe fn answer<T: Default>(problem: *mut i32, call: impl FnOnce() -> Result<T, Error>) -> T {
    let (answer, what) = match catch_unwind(AssertUnwindSafe(call)) {
        Ok(Ok(answer)) => (answer, 0),
        Ok(Err(Error::NotPaired)) => (T::default(), NOT_PAIRED),
        Ok(Err(Error::Io(_))) | Err(_) => (T::default(), FAILED),
    };
    // SAFETY: the caller promises it.
    unsafe { problem.write(what) };
    answer
}

/// # Safety
/// `text` ends with a zero byte and stays as it is during the call.
unsafe fn text<'a>(text: *const c_char) -> Result<&'a str, Error> {
    // SAFETY: the caller promises it.
    let text = unsafe { CStr::from_ptr(text) };
    text.to_str().map_err(|error| Error::Io(error.to_string()))
}

/// A text for the caller, who gives it back to `creso_smart_free`.
struct Given(*mut c_char);

impl Default for Given {
    fn default() -> Self {
        Self(std::ptr::null_mut())
    }
}

fn give(text: Option<String>) -> Result<Given, Error> {
    let Some(text) = text else {
        return Ok(Given::default());
    };
    let text = CString::new(text).map_err(|error| Error::Io(error.to_string()))?;
    Ok(Given(text.into_raw()))
}

/// # Safety
/// `text` is from a function here and was not given back before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: it is from `give`.
        drop(unsafe { CString::from_raw(text) });
    }
}

/// # Safety
/// See [`text`] and [`answer`]; the same holds for everything below.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_pair(
    invitation: *const c_char,
    label: *const c_char,
    client_id: *const c_char,
    problem: *mut i32,
) -> *mut c_char {
    // SAFETY: the header asks the caller for it.
    unsafe {
        answer(problem, || {
            // Without an ID it is an empty text.
            let client_id = Some(text(client_id)?).filter(|id| !id.is_empty());
            give(Some(computers::pair(
                text(invitation)?,
                text(label)?,
                client_id,
            )?))
        })
    }
    .0
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_relay_of(
    invitation: *const c_char,
    problem: *mut i32,
) -> *mut c_char {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || give(computers::relay_of(text(invitation)?))) }.0
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_sign_out(access: *const c_char, problem: *mut i32) -> bool {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || computers::sign_out(text(access)?)) }
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_open(access: *const c_char, problem: *mut i32) -> i64 {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || computers::open(text(access)?)) }
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_next_event(computer: i64, problem: *mut i32) -> *mut c_char {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || give(computers::next_event(computer)?)) }.0
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_path_to(
    address: *const c_char,
    problem: *mut i32,
) -> *mut c_char {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || give(computers::path_to(text(address)?)?)) }.0
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_use_only_relay(
    computer: i64,
    only_relay: bool,
    problem: *mut i32,
) {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || computers::use_only_relay(computer, only_relay)) }
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_network_changed(computer: i64, problem: *mut i32) {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || computers::network_changed(computer)) }
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_close_unused(computer: i64, problem: *mut i32) {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || computers::close_unused(computer)) }
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_release(computer: i64, problem: *mut i32) {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || computers::release(computer)) }
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_stream(computer: i64, problem: *mut i32) -> i64 {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || computers::stream(computer)) }
}

/// # Safety
/// See [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_connect(stream: i64, problem: *mut i32) {
    // SAFETY: the header asks the caller for it.
    unsafe { answer(problem, || computers::connect(stream)) }
}

/// # Safety
/// `into` has room for `length` bytes and nobody else uses it during the call. See also [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_read(
    stream: i64,
    into: *mut u8,
    length: usize,
    within_ms: u32,
    problem: *mut i32,
) -> i32 {
    // SAFETY: the header asks the caller for it.
    unsafe {
        answer(problem, || {
            let into = std::slice::from_raw_parts_mut(into, length);
            let within = Duration::from_millis(within_ms.into());
            Ok(match computers::read(stream, into, within)? {
                Read::End => AT_END,
                Read::TimedOut => TIMED_OUT,
                Read::Bytes(count) => i32::try_from(count).unwrap_or(i32::MAX),
            })
        })
    }
}

/// # Safety
/// `from` has `length` bytes, which stay as they are during the call. See also [`creso_smart_pair`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn creso_smart_write(
    stream: i64,
    from: *const u8,
    length: usize,
    problem: *mut i32,
) {
    // SAFETY: the header asks the caller for it.
    unsafe {
        answer(problem, || {
            computers::write(stream, std::slice::from_raw_parts(from, length))
        })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn creso_smart_end(stream: i64) {
    computers::end(stream);
}
