/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use pyo3::prelude::*;
use zune_imageprocs::affine::AffineTransform as ZAffineTransform;

/// An affine transform, which maps each point to `(a*x + b*y + tx, c*x + d*y + ty)`
///
/// Build one from `rotation`, `scale`, `shear` and `translation`, combine them with `@`
/// (the right one is applied first), and pass it to `Image.transform`.
#[pyclass(frozen, from_py_object)]
#[derive(Copy, Clone)]
pub struct AffineTransform {
    pub(crate) transform: ZAffineTransform
}

impl From<ZAffineTransform> for AffineTransform {
    fn from(transform: ZAffineTransform) -> Self {
        AffineTransform { transform }
    }
}

// pymethods take `&self`
#[allow(clippy::trivially_copy_pass_by_ref)]
#[pymethods]
impl AffineTransform {
    #[new]
    #[pyo3(signature = (a = 1.0, b = 0.0, c = 0.0, d = 1.0, tx = 0.0, ty = 0.0))]
    #[allow(clippy::many_single_char_names)]
    fn new(a: f32, b: f32, c: f32, d: f32, tx: f32, ty: f32) -> Self {
        ZAffineTransform::new(a, b, c, d, tx, ty).into()
    }
    /// Rotate clockwise by an angle in degrees
    #[staticmethod]
    fn rotation(angle: f32) -> Self {
        ZAffineTransform::rotation(angle).into()
    }
    /// Scale the width and height
    #[staticmethod]
    fn scale(sx: f32, sy: f32) -> Self {
        ZAffineTransform::scale(sx, sy).into()
    }
    /// Shear horizontally and vertically
    #[staticmethod]
    fn shear(shx: f32, shy: f32) -> Self {
        ZAffineTransform::shear(shx, shy).into()
    }
    /// Move by a number of pixels
    #[staticmethod]
    fn translation(tx: f32, ty: f32) -> Self {
        ZAffineTransform::translation(tx, ty).into()
    }
    /// The matrix product: apply `other`, then this transform
    fn __matmul__(&self, other: AffineTransform) -> Self {
        self.transform.then(&other.transform).into()
    }
    /// The transform that undoes this one, or `None` if there is none
    fn inverse(&self) -> Option<Self> {
        self.transform.inverse().map(Self::from)
    }
    /// Where a point goes
    fn transform_point(&self, x: f32, y: f32) -> (f32, f32) {
        self.transform.transform_point(x, y)
    }
    /// The coefficients `(a, b, c, d, tx, ty)`
    fn coefficients(&self) -> (f32, f32, f32, f32, f32, f32) {
        let t = &self.transform;
        (t.a, t.b, t.c, t.d, t.tx, t.ty)
    }
    fn __repr__(&self) -> String {
        let t = &self.transform;
        format!(
            "AffineTransform(a={}, b={}, c={}, d={}, tx={}, ty={})",
            t.a, t.b, t.c, t.d, t.tx, t.ty
        )
    }
}
