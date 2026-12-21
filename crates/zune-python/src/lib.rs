/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![warn(
    clippy::correctness,
    clippy::perf,
    clippy::pedantic,
    clippy::inline_always,
    clippy::missing_errors_doc,
    clippy::panic
)]
#![allow(
    clippy::needless_return,
    // pyo3 hands arguments over by value
    clippy::needless_pass_by_value,
    clippy::similar_names,
    clippy::inline_always,
    clippy::doc_markdown,
    clippy::module_name_repetitions,
    clippy::missing_panics_doc,
    clippy::missing_errors_doc,
    clippy::wildcard_imports
)]
use py_functions::*;
use py_image::*;
use pyo3::prelude::*;

use crate::py_enums::{
    ColorProfile, ColorSpace, CompositeMethod, FlipDirection, Gravity, ImageDepth, ImageFormat,
    ImageThresholdType, JoinDirection, MirrorMode, PadMethod, ResizeFit, ResizeMethod,
    SpatialOperation, TransferDirection, TransferFunction
};
use crate::py_affine::AffineTransform;
use crate::py_options::{DecoderOptions, EncoderOptions, ImageInfo, JpegScale, PngCompression};

mod py_affine;
mod py_enums;
mod py_functions;
mod py_image;
mod py_options;

/// Initialize the logger.
///
/// This allows the library to print information about operations
/// status in the library
#[pyfunction]
#[allow(unused_results)]
pub fn init_logger() {
    let _ = pyo3_log::try_init();
}

#[pymodule]
#[pyo3(name = "zil")]
fn zune_image(_py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<ImageFormat>()?;
    m.add_class::<ColorSpace>()?;
    m.add_class::<Image>()?;
    m.add_class::<ImageDepth>()?;
    m.add_class::<ImageThresholdType>()?;
    m.add_class::<ResizeMethod>()?;
    m.add_class::<ResizeFit>()?;
    m.add_class::<FlipDirection>()?;
    m.add_class::<MirrorMode>()?;
    m.add_class::<CompositeMethod>()?;
    m.add_class::<Gravity>()?;
    m.add_class::<PadMethod>()?;
    m.add_class::<SpatialOperation>()?;
    m.add_class::<TransferFunction>()?;
    m.add_class::<TransferDirection>()?;
    m.add_class::<ColorProfile>()?;
    m.add_class::<JoinDirection>()?;
    m.add_class::<AffineTransform>()?;
    m.add_class::<DecoderOptions>()?;
    m.add_class::<EncoderOptions>()?;
    m.add_class::<JpegScale>()?;
    m.add_class::<PngCompression>()?;
    m.add_class::<ImageInfo>()?;
    m.add_function(wrap_pyfunction!(init_logger, m)?)?;

    m.add_function(wrap_pyfunction!(guess_format, m)?)?;
    m.add_function(wrap_pyfunction!(imread, m)?)?;
    m.add_function(wrap_pyfunction!(average, m)?)?;
    m.add_function(wrap_pyfunction!(read_info, m)?)?;

    Ok(())
}
