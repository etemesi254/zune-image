/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! A decoder for Commodore 64 bitmap pictures
//!
//! These files are memory dumps of the VIC-II's bitmap, screen and colour
//! RAM, so they have no header. The format is told apart by the file length.
//!
//! | Format                | Extensions             | Bytes                  | Mode       |
//! |-----------------------|------------------------|------------------------|------------|
//! | Koala Painter         | `koa`, `kla`, `gig`    | 10001, 10003, 10006    | multicolor |
//! | Advanced Art Studio   | `ocp`, `mpi`, `mpic`   | 10018                  | multicolor |
//! | Art Studio            | `aas`, `art`, `hpi`    | 9002, 9003, 9009       | hires      |
//! | Doodle                | `dd`, `ddp`            | 9026, 9217, 9218, 9346 | hires      |
//!
//! The layouts follow [RECOIL](https://recoil.sourceforge.net).
//!
//! # Output
//! Pictures are always 320 by 200 RGB pixels. Multicolor pixels are twice as
//! wide as they are high, so each one comes out as two pixels.
//!
//! Colours come from the C64's 16 colour palette. There is no single right
//! palette for it; this uses Philip "Pepto" Timmermann's, [`PALETTE`], which
//! RECOIL and many emulators use too.
//!
//! Compressed variants (such as `gg` and `jj`), FLI and interlaced pictures are
//! not supported.
//!
//! ## `no_std`
//! Disable the `std` feature to build for `no_std` with `alloc`.
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub use decoder::*;
pub use errors::*;
pub use zune_core;

mod decoder;
mod errors;
