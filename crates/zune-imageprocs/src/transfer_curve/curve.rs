//! Transfer functions evaluated through a table, for converting many samples
//!
//! The idea is the one in Fabian Giesen's float to sRGB8 conversion
//! (<https://gist.github.com/rygorous/2203834>): the bits of a float in `[0, 1)`
//! say which octave it is in (the exponent) and where in that octave (the
//! mantissa), so the top mantissa bits pick a small bucket of the curve and the
//! rest place the sample inside it, where a straight line is close enough to the
//! curve. Giesen's table is fixed to sRGB and 8-bit output; this one is built for
//! any [`TransferFunction`], either direction, and keeps f32 precision, so u16
//! and f32 images can use it too.
//!
//! Each bucket is checked when the table is built: where a straight line is
//! further than [`TOLERANCE`] from the curve at a quarter, half or three quarters
//! of the bucket (a kink,
//! a jump, a steep start), that bucket falls back to the exact function. Values
//! outside `[2^-OCTAVES, 1)` use the exact function too, so results only differ
//! from [`TransferFunction::linearize`] and [`TransferFunction::gamma`] by at
//! most about [`TOLERANCE`].
use crate::prelude::*;
use crate::transfer_curve::{ConversionType, TransferFunction};

/// Buckets per octave: `2^MANTISSA_BITS`
const MANTISSA_BITS: u32 = 10;
/// Mantissa bits that place a sample inside its bucket
const SHIFT: u32 = 23 - MANTISSA_BITS;
/// Octaves below 1.0 the table covers, `[2^-OCTAVES, 1)`
const OCTAVES: u32 = 16;
/// Bits of the smallest value in the table, `2^-OCTAVES`
const LOW_BITS: u32 = (127 - OCTAVES) << 23;
/// Bits of `1.0`, the end of the table
const ONE_BITS: u32 = 127 << 23;
/// Buckets in a table
const BUCKETS: usize = (OCTAVES << MANTISSA_BITS) as usize;
/// Largest distance allowed between the line through a bucket and the curve, in
/// the curve's units (`0.0..=1.0`): well under half a step of a 16-bit sample
pub(crate) const TOLERANCE: f32 = 1e-6;

/// A transfer function and its direction, evaluated exactly or through a table
pub(crate) struct Curve {
    function: TransferFunction,
    to_linear: bool,
    /// `[value at the bucket start, rise to the bucket end]`, `NaN` start for
    /// buckets that use the exact function; empty when not worth building
    buckets: Vec<[f32; 2]>,
}

impl Curve {
    /// A curve for `samples` conversions: the table costs four exact evaluations
    /// per bucket to build, so it is only built when there are many more samples
    /// than that
    pub fn new(function: TransferFunction, direction: ConversionType, samples: usize) -> Curve {
        let to_linear = direction == ConversionType::GammaToLinear;
        let mut curve = Curve {
            function,
            to_linear,
            buckets: Vec::new(),
        };
        // PQ in f32 subtracts two nearly equal numbers and raises the difference to
        // the power 6.3, so the exact function itself is noisy at about 1e-5; a
        // table cannot follow that within TOLERANCE
        let exact_only = matches!(function, TransferFunction::Linear | TransferFunction::PQ);
        if !exact_only && samples >= 16 * BUCKETS {
            curve.buckets = curve.build();
        }
        curve
    }

    fn build(&self) -> Vec<[f32; 2]> {
        let mut buckets = Vec::with_capacity(BUCKETS);
        let mut start = self.exact(f32::from_bits(LOW_BITS));
        for i in 0..BUCKETS as u32 {
            let bits = LOW_BITS + (i << SHIFT);
            let end = self.exact(f32::from_bits(bits + (1 << SHIFT)));
            let rise = end - start;
            // the line must hold at a quarter, half and three quarters of the bucket
            let line_ok = (1..4_u32).all(|q| {
                let inside = self.exact(f32::from_bits(bits + (q << (SHIFT - 2))));
                (start + 0.25 * q as f32 * rise - inside).abs() <= TOLERANCE
            });
            if line_ok && start.is_finite() && end.is_finite() {
                buckets.push([start, rise]);
            } else {
                buckets.push([f32::NAN, 0.0]);
            }
            start = end;
        }
        buckets
    }

    /// The transfer function itself
    #[inline]
    pub fn exact(&self, x: f32) -> f32 {
        if self.to_linear {
            self.function.linearize(x)
        } else {
            self.function.gamma(x)
        }
    }

    /// The transfer function at `x`, within [`TOLERANCE`]
    #[inline(always)]
    pub fn eval(&self, x: f32) -> f32 {
        let offset = x.to_bits().wrapping_sub(LOW_BITS);
        // negative values, NaN, 1.0 and above, and tiny values all land outside
        if offset < ONE_BITS - LOW_BITS {
            if let Some(&[start, rise]) = self.buckets.get((offset >> SHIFT) as usize) {
                if !start.is_nan() {
                    let t = (offset & ((1 << SHIFT) - 1)) as f32 * (1.0 / (1 << SHIFT) as f32);
                    return start + t * rise;
                }
            }
        }
        self.exact(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [TransferFunction; 13] = [
        TransferFunction::Srgb,
        TransferFunction::Rec709,
        TransferFunction::Gamma2p2,
        TransferFunction::Gamma2p8,
        TransferFunction::Smpte428,
        TransferFunction::Log100,
        TransferFunction::Log100Sqrt10,
        TransferFunction::Bt1361,
        TransferFunction::Smpte240,
        TransferFunction::Iec61966,
        TransferFunction::Linear,
        TransferFunction::PQ,
        TransferFunction::HLG,
    ];

    #[test]
    #[allow(clippy::float_cmp)] // outside the table the result must be the exact one
    fn table_stays_within_tolerance_of_the_exact_function() {
        for function in ALL {
            for direction in [ConversionType::GammaToLinear, ConversionType::LinearToGamma] {
                let curve = Curve::new(function, direction, usize::MAX);
                // every 1021st float from 0 to just above 1, plus values outside
                let mut worst = 0.0_f32;
                let mut bits = 0_u32;
                while bits <= ONE_BITS + 4096 {
                    let x = f32::from_bits(bits);
                    let (got, want) = (curve.eval(x), curve.exact(x));
                    if want.is_finite() {
                        worst = worst.max((got - want).abs());
                    }
                    bits += 1021;
                }
                for x in [-1.0, -0.0, f32::NAN, 1.0, 2.0, f32::INFINITY] {
                    let (got, want) = (curve.eval(x), curve.exact(x));
                    assert!(got == want || (got.is_nan() && want.is_nan()));
                }
                assert!(
                    worst <= 2.0 * TOLERANCE,
                    "{function:?} {direction:?}: {worst}"
                );
            }
        }
    }

    #[test]
    fn srgb_table_round_trips_every_u8() {
        let to_linear = Curve::new(
            TransferFunction::Srgb,
            ConversionType::GammaToLinear,
            usize::MAX,
        );
        let to_gamma = Curve::new(
            TransferFunction::Srgb,
            ConversionType::LinearToGamma,
            usize::MAX,
        );
        for v in 0..=255_u8 {
            let linear = to_linear.eval(f32::from(v) / 255.0);
            let back = (to_gamma.eval(linear) * 255.0 + 0.5) as u8;
            assert_eq!(back, v);
        }
    }

    #[test]
    fn most_srgb_buckets_use_the_line() {
        for direction in [ConversionType::GammaToLinear, ConversionType::LinearToGamma] {
            let curve = Curve::new(TransferFunction::Srgb, direction, usize::MAX);
            let exact = curve.buckets.iter().filter(|b| b[0].is_nan()).count();
            assert!(
                exact < BUCKETS / 100,
                "{direction:?}: {exact} of {BUCKETS} buckets exact"
            );
        }
    }
}
