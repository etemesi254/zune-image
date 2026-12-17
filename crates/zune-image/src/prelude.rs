//! Items every module may need, for building with or without `std`
//!
//! Without `std`, `Vec`, `String` and friends are not in the prelude, and the
//! float functions (`floor`, `powf`, ...) come from `num_traits` (backed by
//! `libm`) instead of inherent methods.
#![allow(unused_imports)]

pub(crate) use alloc::borrow::ToOwned;
pub(crate) use alloc::boxed::Box;
pub(crate) use alloc::string::{String, ToString};
pub(crate) use alloc::vec::Vec;
pub(crate) use alloc::{format, vec};

#[cfg(not(feature = "std"))]
pub(crate) use num_traits::Float;
