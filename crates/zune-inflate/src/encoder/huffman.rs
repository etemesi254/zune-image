/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Length-limited Huffman codes, after libdeflate's `make_huffman_code`.

use alloc::vec::Vec;

use crate::encoder::tables::{NUM_LITLEN_SYMS, NUM_PRECODE_SYMS};

const NUM_SYMBOL_BITS: u32 = 10;
const SYMBOL_MASK: u32 = (1 << NUM_SYMBOL_BITS) - 1;
const FREQ_MASK: u32 = !SYMBOL_MASK;
const MAX_CODEWORD_LEN: usize = 15;

/// The largest total frequency a code can be built from: symbol frequencies are
/// packed with the symbol number into 32 bits.
pub const MAX_TOTAL_FREQ: u32 = (1 << (32 - NUM_SYMBOL_BITS)) - 1;

/// Build a Huffman code for `freqs` with no codeword longer than `max_len` bits.
///
/// Writes each symbol's codeword length to `lens` (0 for unused symbols) and its
/// codeword, bit reversed so it can be written least significant bit first, to
/// `codewords`.
///
/// If fewer than two symbols are used, two codewords of length 1 are still made,
/// since some decoders reject a code with a single codeword.
pub fn make_huffman_code(freqs: &[u32], max_len: u32, lens: &mut [u8], codewords: &mut [u32]) {
    let num_syms = freqs.len();
    debug_assert!(num_syms <= NUM_LITLEN_SYMS);
    debug_assert!(lens.len() >= num_syms && codewords.len() >= num_syms);
    debug_assert!(freqs.iter().map(|&f| u64::from(f)).sum::<u64>() <= u64::from(MAX_TOTAL_FREQ));

    // Sort the used symbols by frequency, packing (frequency, symbol) into one u32.
    let mut a = [0_u32; NUM_LITLEN_SYMS];
    let mut num_used = 0;
    for (sym, &freq) in freqs.iter().enumerate() {
        lens[sym] = 0;
        if freq != 0 {
            a[num_used] = (freq << NUM_SYMBOL_BITS) | sym as u32;
            num_used += 1;
        }
    }
    let a = &mut a[..num_used];
    a.sort_unstable();

    if num_used < 2 {
        let sym = if num_used == 1 { (a[0] & SYMBOL_MASK) as usize } else { 0 };
        let other = if sym == 0 { 1 } else { sym };
        codewords[..num_syms].fill(0);
        lens[0] = 1;
        codewords[0] = 0;
        lens[other] = 1;
        codewords[other] = 1;
        return;
    }

    build_tree(a);

    let mut len_counts = [0_u32; MAX_CODEWORD_LEN + 1];
    compute_length_counts(a, num_used - 2, &mut len_counts, max_len as usize);

    // The least frequent symbols come first and get the longest codewords.
    let mut i = 0;
    for len in (1..=max_len as usize).rev() {
        for _ in 0..len_counts[len] {
            lens[(a[i] & SYMBOL_MASK) as usize] = len as u8;
            i += 1;
        }
    }
    codewords_from_lens(&lens[..num_syms], &mut codewords[..num_syms]);
}

/// Turn the sorted leaves in `a` into a Huffman tree, in place.
///
/// Afterwards `a[0..len - 1]` are the internal nodes, the root last. Each node
/// keeps its symbol bits and has its parent's index in the frequency bits.
fn build_tree(a: &mut [u32]) {
    let last_idx = a.len() - 1;
    // i: next unused leaf, b: next unused internal node, e: next node to make
    let (mut i, mut b, mut e) = (0, 0, 0);
    loop {
        let new_freq;
        if i < last_idx && (b == e || (a[i + 1] & FREQ_MASK) <= (a[b] & FREQ_MASK)) {
            // two leaves
            new_freq = (a[i] & FREQ_MASK) + (a[i + 1] & FREQ_MASK);
            i += 2;
        } else if b + 2 <= e && (i > last_idx || (a[b + 1] & FREQ_MASK) < (a[i] & FREQ_MASK)) {
            // two internal nodes
            new_freq = (a[b] & FREQ_MASK) + (a[b + 1] & FREQ_MASK);
            a[b] = ((e as u32) << NUM_SYMBOL_BITS) | (a[b] & SYMBOL_MASK);
            a[b + 1] = ((e as u32) << NUM_SYMBOL_BITS) | (a[b + 1] & SYMBOL_MASK);
            b += 2;
        } else {
            // a leaf and an internal node
            new_freq = (a[i] & FREQ_MASK) + (a[b] & FREQ_MASK);
            a[b] = ((e as u32) << NUM_SYMBOL_BITS) | (a[b] & SYMBOL_MASK);
            i += 1;
            b += 1;
        }
        a[e] = new_freq | (a[e] & SYMBOL_MASK);
        e += 1;
        if e >= last_idx {
            break;
        }
    }
}

/// Count how many leaves are at each depth, limiting depths to `max_len`.
///
/// Walking from the root down, each internal node at depth `d` turns one leaf at
/// `d` into two at `d + 1`. A node that would go past `max_len` takes a leaf from
/// the deepest shorter length instead, which keeps the code complete.
fn compute_length_counts(a: &mut [u32], root_idx: usize, len_counts: &mut [u32], max_len: usize) {
    len_counts[..=max_len].fill(0);
    len_counts[1] = 2;
    a[root_idx] &= SYMBOL_MASK;
    for node in (0..root_idx).rev() {
        let parent = (a[node] >> NUM_SYMBOL_BITS) as usize;
        let parent_depth = (a[parent] >> NUM_SYMBOL_BITS) as usize;
        let mut depth = parent_depth + 1;
        a[node] = (a[node] & SYMBOL_MASK) | ((depth as u32) << NUM_SYMBOL_BITS);
        if depth >= max_len {
            depth = max_len;
            loop {
                depth -= 1;
                if len_counts[depth] != 0 {
                    break;
                }
            }
        }
        len_counts[depth] -= 1;
        len_counts[depth + 1] += 2;
    }
}

/// Assign canonical codewords to codeword lengths, bit reversed.
pub fn codewords_from_lens(lens: &[u8], codewords: &mut [u32]) {
    let mut len_counts = [0_u32; MAX_CODEWORD_LEN + 1];
    for &len in lens {
        len_counts[usize::from(len)] += 1;
    }
    len_counts[0] = 0;
    let mut next = [0_u32; MAX_CODEWORD_LEN + 1];
    for len in 2..=MAX_CODEWORD_LEN {
        next[len] = (next[len - 1] + len_counts[len - 1]) << 1;
    }
    for (sym, &len) in lens.iter().enumerate() {
        let len = usize::from(len);
        if len == 0 {
            codewords[sym] = 0;
            continue;
        }
        codewords[sym] = next[len].reverse_bits() >> (32 - len);
        next[len] += 1;
    }
}

/// Run-length encode the codeword lengths of a dynamic block header with the
/// precode symbols 16 (repeat the previous length), 17 and 18 (runs of zeros).
///
/// Each item is a precode symbol in the low 5 bits and its extra bits above.
/// Returns the precode symbol frequencies.
pub fn precode_items(lens: &[u8], items: &mut Vec<u32>) -> [u32; NUM_PRECODE_SYMS] {
    let mut freqs = [0_u32; NUM_PRECODE_SYMS];
    items.clear();
    let num_lens = lens.len();
    let mut run_start = 0;
    while run_start != num_lens {
        let len = lens[run_start];
        let mut run_end = run_start + 1;
        while run_end != num_lens && lens[run_end] == len {
            run_end += 1;
        }
        if len == 0 {
            while run_end - run_start >= 11 {
                let extra = (run_end - run_start - 11).min(0x7F);
                freqs[18] += 1;
                items.push(18 | ((extra as u32) << 5));
                run_start += 11 + extra;
            }
            if run_end - run_start >= 3 {
                let extra = (run_end - run_start - 3).min(0x7);
                freqs[17] += 1;
                items.push(17 | ((extra as u32) << 5));
                run_start += 3 + extra;
            }
        } else if run_end - run_start >= 4 {
            freqs[usize::from(len)] += 1;
            items.push(u32::from(len));
            run_start += 1;
            loop {
                let extra = (run_end - run_start - 3).min(0x3);
                freqs[16] += 1;
                items.push(16 | ((extra as u32) << 5));
                run_start += 3 + extra;
                if run_end - run_start < 3 {
                    break;
                }
            }
        }
        while run_start != run_end {
            freqs[usize::from(len)] += 1;
            items.push(u32::from(len));
            run_start += 1;
        }
    }
    freqs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kraft_sum(lens: &[u8]) -> f64 {
        lens.iter().filter(|&&l| l > 0).map(|&l| 2f64.powi(-i32::from(l))).sum()
    }

    #[test]
    fn codes_are_complete_and_limited() {
        let mut lens = [0_u8; 288];
        let mut cws = [0_u32; 288];
        // fibonacci frequencies force very deep trees without the limit
        let mut fib = [0_u32; 288];
        let (mut x, mut y) = (1_u32, 1_u32);
        for f in fib.iter_mut().take(30) {
            *f = x;
            let z = x + y;
            x = y;
            y = z;
        }
        for (freqs, max) in [(&fib[..], 14), (&fib[..30], 7), (&fib[..19], 7)] {
            make_huffman_code(freqs, max, &mut lens, &mut cws);
            let lens = &lens[..freqs.len()];
            assert!(lens.iter().all(|&l| u32::from(l) <= max));
            assert!((kraft_sum(lens) - 1.0).abs() < 1e-9, "{lens:?}");
        }
    }

    #[test]
    fn one_or_no_symbol_gives_two_codewords() {
        let mut lens = [0_u8; 32];
        let mut cws = [0_u32; 32];
        let mut freqs = [0_u32; 32];
        make_huffman_code(&freqs, 15, &mut lens, &mut cws);
        assert_eq!(lens.iter().filter(|&&l| l == 1).count(), 2);
        freqs[7] = 10;
        make_huffman_code(&freqs, 15, &mut lens, &mut cws);
        assert_eq!((lens[0], lens[7]), (1, 1));
        assert_eq!(lens.iter().filter(|&&l| l != 0).count(), 2);
    }

    #[test]
    fn precode_items_expand_back_to_the_lengths() {
        let lens: Vec<u8> = [&[0_u8; 140][..], &[8; 9], &[7; 3], &[0; 4], &[5; 1], &[0; 2], &[9; 20]].concat();
        let mut items = Vec::new();
        precode_items(&lens, &mut items);
        let mut out: Vec<u8> = Vec::new();
        for item in items {
            let (sym, extra) = (item & 31, item >> 5);
            match sym {
                16 => {
                    let prev = *out.last().unwrap();
                    out.extend(core::iter::repeat_n(prev, 3 + extra as usize));
                }
                17 => out.extend(core::iter::repeat_n(0, 3 + extra as usize)),
                18 => out.extend(core::iter::repeat_n(0, 11 + extra as usize)),
                len => out.push(len as u8)
            }
        }
        assert_eq!(out, lens);
    }
}
