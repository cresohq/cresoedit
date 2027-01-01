//! The native half of `NativeSmart.kt` (Android) and `NativeSmart.kt` in `iosMain`. It only passes calls on: the
//! connection itself is `creso_smart::OnDemand`.
//!
//! Kotlin gets numbers for what lives here, never pointers, so a wrong one is an error and not a crash. Each call
//! blocks the thread that makes it, and `end` or `release` from another thread wakes it.

#[cfg(not(target_os = "android"))]
mod c_calls;
mod computers;
#[cfg(target_os = "android")]
mod jni_calls;
