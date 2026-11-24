//! Owner: T2. Shared mutex helper (SD-02): every crate that locks a `std::sync::Mutex`
//! recovers the data if another thread panicked while holding it, instead of propagating
//! the poison.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks `m`, recovering the data if another thread panicked while holding it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
