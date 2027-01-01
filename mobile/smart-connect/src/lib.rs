//! The native half of `NativeSmart.kt`. It only passes calls on: the connection itself is `creso_smart::OnDemand`.
//!
//! Java gets numbers for what lives here, never pointers, so a wrong one is an error and not a crash. Each call
//! blocks the thread that makes it, and `end` or `release` from another thread wakes it.

mod computers;
mod jni_calls;
