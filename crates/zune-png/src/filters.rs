/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

#![allow(unused_variables)]
//! A set of optimized filter functions for de-filtering png
//! scanlines.
//!

use alloc::vec::Vec;

use crate::enums::FilterMethod;

pub mod de_filter;
mod filter;
mod portable_simd;
mod sse4;
mod neon;

/// The filters tried for each row.
const FILTERS: [FilterMethod; 5] = [
    FilterMethod::None,
    FilterMethod::Sub,
    FilterMethod::Up,
    FilterMethod::Average,
    FilterMethod::Paeth
];

/// Filter a row the way libpng does: try every filter, and keep the one whose
/// output, read as signed bytes, has the smallest sum of absolute values. Small
/// values mean the filter predicted the row well, which usually compresses best.
///
/// `previous_row` is the row above, or zeros for the first row. `output` gets the
/// filter type byte and the filtered row. `scratch` holds candidate rows between
/// calls.
pub fn filter_row_adaptive(
    current_row: &[u8], previous_row: &[u8], output: &mut [u8], components: usize,
    scratch: &mut [Vec<u8>; 5]
) {
    let mut best = 0;
    let mut best_score = u64::MAX;
    for (k, filter) in FILTERS.iter().enumerate() {
        let candidate = &mut scratch[k];
        candidate.resize(current_row.len() + 1, 0);
        filter_scanline(current_row, previous_row, candidate, *filter, components);
        let score = sum_of_absolute_values(&candidate[1..]);
        if score < best_score {
            best_score = score;
            best = k;
        }
    }
    output.copy_from_slice(&scratch[best]);
}

/// Sum of the absolute values of the bytes read as signed numbers.
fn sum_of_absolute_values(bytes: &[u8]) -> u64 {
    // sum in u32 lanes over blocks small enough not to overflow, so it vectorizes
    bytes
        .chunks(1 << 16)
        .map(|block| {
            block
                .iter()
                .map(|&b| u32::from((b as i8).unsigned_abs()))
                .sum::<u32>()
        })
        .map(u64::from)
        .sum()
}

/// Write the filter type byte and the filtered row to `output`.
pub fn filter_scanline(
    input: &[u8], previous_row: &[u8], output: &mut [u8], filter: FilterMethod, components: usize
) {
    let (filter_byte, filter_scanline) = output.split_at_mut(1);
    filter_byte[0] = filter.to_int();

    match filter {
        FilterMethod::None => filter_scanline.copy_from_slice(input),
        FilterMethod::Sub => filter::sub_filter(input, filter_scanline, components),
        FilterMethod::Up => filter::up_filter(input, previous_row, filter_scanline),
        FilterMethod::Average => filter::average_filter(input, previous_row, filter_scanline, components),
        FilterMethod::Paeth => filter::paeth_filter(input, previous_row, filter_scanline, components),
        _ => unreachable!("Unexpected input")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use crate::filters::de_filter;

    /// Every filter undoes exactly with the decoder's filters.
    #[test]
    fn filters_invert() {
        for components in [1, 2, 3, 4, 6, 8] {
            let len = components * 37;
            let previous: Vec<u8> = (0..len).map(|i| (i * 97 % 251) as u8).collect();
            let row: Vec<u8> = (0..len).map(|i| (i * 31 % 253) as u8 ^ 0x5A).collect();
            for filter in FILTERS {
                let mut out = vec![0; len + 1];
                filter_scanline(&row, &previous, &mut out, filter, components);
                let raw = &out[1..];
                let mut back = vec![0; len];
                match filter {
                    FilterMethod::None => back.copy_from_slice(raw),
                    FilterMethod::Sub => {
                        for i in 0..len {
                            let left = if i >= components { back[i - components] } else { 0 };
                            back[i] = raw[i].wrapping_add(left);
                        }
                    }
                    FilterMethod::Up => de_filter::handle_up(&previous, raw, &mut back),
                    FilterMethod::Average => {
                        for i in 0..len {
                            let left = if i >= components { back[i - components] } else { 0 };
                            back[i] = raw[i].wrapping_add(((u16::from(left) + u16::from(previous[i])) >> 1) as u8);
                        }
                    }
                    FilterMethod::Paeth => {
                        for i in 0..len {
                            let (a, c) = if i >= components {
                                (back[i - components], previous[i - components])
                            } else {
                                (0, 0)
                            };
                            back[i] = raw[i].wrapping_add(de_filter::paeth(a, previous[i], c));
                        }
                    }
                    _ => unreachable!()
                }
                assert_eq!(back, row, "{filter:?} with {components} components");
            }
        }
    }

    #[test]
    fn rows_get_the_filter_that_predicts_them() {
        let mut scratch = Default::default();
        let mut out = vec![0; 301];
        // a row like the one above: Up predicts it exactly
        let previous: Vec<u8> = (0..300).map(|i| (i * 7 % 256) as u8).collect();
        filter_row_adaptive(&previous, &previous, &mut out, 3, &mut scratch);
        assert_eq!(out[0], FilterMethod::Up.to_int());
        assert!(out[1..].iter().all(|&b| b == 0));
        // a row that repeats every pixel: Sub predicts it
        let row: Vec<u8> = (0..300).map(|i| [10, 200, 37][i % 3]).collect();
        filter_row_adaptive(&row, &previous, &mut out, 3, &mut scratch);
        assert_eq!(out[0], FilterMethod::Sub.to_int());
    }
}
