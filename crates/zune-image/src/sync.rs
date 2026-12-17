//! The lock guarding the decoder registry: the standard library's with `std`, a
//! spin lock without it

#[cfg(not(feature = "std"))]
pub(crate) use spin::{RwLock, RwLockReadGuard, RwLockWriteGuard};
#[cfg(feature = "std")]
pub(crate) use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Lock for reading. A lock poisoned by a panicking writer is still read: the
/// registry is never left half updated.
pub(crate) fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    #[cfg(feature = "std")]
    return lock.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    #[cfg(not(feature = "std"))]
    return lock.read();
}

/// Lock for writing
pub(crate) fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    #[cfg(feature = "std")]
    return lock.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    #[cfg(not(feature = "std"))]
    return lock.write();
}
