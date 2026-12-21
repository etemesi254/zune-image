use libc::c_uint;
use zune_imageprocs::affine::AffineTransform;

use crate::enums::{ZImageColorspace, ZImageDepth, ZImageFormat};

/// Image metadata details
#[repr(C)]
pub struct ZImageMetadata {
    pub width:      c_uint,
    pub height:     c_uint,
    pub depth:      ZImageDepth,
    pub colorspace: ZImageColorspace,
    pub format:     ZImageFormat
}

impl Default for ZImageMetadata {
    fn default() -> Self {
        ZImageMetadata {
            width:      0,
            height:     0,
            depth:      ZImageDepth::ZilUnknownDepth,
            colorspace: ZImageColorspace::ZilUnknownColorspace,
            format:     ZImageFormat::ZilUnknownFormat
        }
    }
}

/// An affine transform, which maps each point to `(a*x + b*y + tx, c*x + d*y + ty)`
///
/// Create one with `zil_affine_rotation` and the functions like it, or fill it in
#[repr(C)]
#[derive(Copy, Clone)]
pub struct ZAffine {
    pub a:  f32,
    pub b:  f32,
    pub c:  f32,
    pub d:  f32,
    pub tx: f32,
    pub ty: f32
}

impl From<ZAffine> for AffineTransform {
    fn from(t: ZAffine) -> Self {
        AffineTransform::new(t.a, t.b, t.c, t.d, t.tx, t.ty)
    }
}

impl From<AffineTransform> for ZAffine {
    fn from(t: AffineTransform) -> Self {
        ZAffine { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty }
    }
}

/// A transform that rotates by an angle in degrees
#[no_mangle]
pub extern "C" fn zil_affine_rotation(angle: f32) -> ZAffine {
    AffineTransform::rotation(angle).into()
}

/// A transform that scales the width and height
#[no_mangle]
pub extern "C" fn zil_affine_scale(sx: f32, sy: f32) -> ZAffine {
    AffineTransform::scale(sx, sy).into()
}

/// A transform that shears horizontally and vertically
#[no_mangle]
pub extern "C" fn zil_affine_shear(shx: f32, shy: f32) -> ZAffine {
    AffineTransform::shear(shx, shy).into()
}

/// A transform that moves by a number of pixels
#[no_mangle]
pub extern "C" fn zil_affine_translation(tx: f32, ty: f32) -> ZAffine {
    AffineTransform::translation(tx, ty).into()
}

/// The matrix product `a * b`: the transform that applies `b` first, and `a` to its result
#[no_mangle]
pub extern "C" fn zil_affine_multiply(a: ZAffine, b: ZAffine) -> ZAffine {
    AffineTransform::from(a).then(&b.into()).into()
}

/// Invert a transform
///
/// \param transform: The transform to invert
/// \param inverse: The inverse is written here, CANNOT be null
///
/// \returns Whether the transform has an inverse
#[no_mangle]
pub extern "C" fn zil_affine_inverse(transform: ZAffine, inverse: *mut ZAffine) -> bool {
    match AffineTransform::from(transform).inverse() {
        Some(result) if !inverse.is_null() => {
            unsafe { *inverse = result.into() };
            true
        }
        _ => false
    }
}
