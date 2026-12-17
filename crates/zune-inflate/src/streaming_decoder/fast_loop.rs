use super::{DecodeStatus, StreamingDecoder};
use crate::constants::{
    HUFFDEC_END_OF_BLOCK, HUFFDEC_EXCEPTIONAL, OFFSET_ENOUGH, OFFSET_TABLEBITS,
    STREAM_FASTLOOP_MAX_BYTES_WRITTEN, STREAM_LITERAL, STREAM_LITERAL_PAIR, STREAM_LITLEN_BITS,
    STREAM_LITLEN_ENOUGH,
};

const LITLEN_MASK: u64 = (1 << STREAM_LITLEN_BITS) - 1;
const OFFSET_MASK: u64 = (1 << OFFSET_TABLEBITS) - 1;

/// `PATTERN_REPEAT[d]` multiplied with the `d` bytes of a pattern repeats it over 16 bytes
static PATTERN_REPEAT: [u128; 16] = pattern_repeat();
/// The largest multiple of `d` up to 16: how far a repeated pattern can advance
static PATTERN_STRIDE: [u8; 16] = pattern_stride();

const fn pattern_repeat() -> [u128; 16] {
    let mut table = [0; 16];
    let mut d = 1;
    while d < 16 {
        let mut shift = 0;
        while shift < 128 {
            table[d] |= 1_u128 << shift;
            shift += 8 * d;
        }
        d += 1;
    }
    table
}

const fn pattern_stride() -> [u8; 16] {
    let mut table = [0; 16];
    let mut d = 1;
    while d < 16 {
        table[d] = (16 - 16 % d) as u8;
        d += 1;
    }
    table
}

/// Why the fast loop stopped
pub(super) enum FastLoopExit {
    /// Too close to the end of the input or output
    Boundary,
    EndOfBlock,
}

/// Merge the literals that fit in one lookup.
///
/// An entry for a literal leaves some of the bits it was looked up with unused. If
/// those hold a whole literal, store it in the same entry
pub(super) fn pair_literals(table: &mut [u32; STREAM_LITLEN_ENOUGH]) {
    // The second literal is found at a lower index, so going down reads entries that
    // are not merged yet
    for i in (1..1 << STREAM_LITLEN_BITS).rev() {
        let first = table[i];
        if first & STREAM_LITERAL != 0 {
            let second = table[i >> (first & 0xF)];
            let bits = (first & 0xFF) + (second & 0xFF);

            if second & STREAM_LITERAL != 0 && bits <= STREAM_LITLEN_BITS as u32 {
                table[i] = (second & 0x00FF_0000) << 8
                    | (first & 0x00FF_FF00)
                    | STREAM_LITERAL_PAIR
                    | bits;
            }
        }
    }
}

#[inline(always)]
fn read_16(out: &[u8], pos: usize) -> [u8; 16] {
    out[pos..pos + 16].try_into().unwrap()
}

/// Copy a match, writing up to 31 bytes past its end
#[inline(always)]
fn copy_match(out: &mut [u8], pos: usize, offset: usize, length: usize) {
    let mut src = pos - offset;
    let mut dest = pos;
    let end = pos + length;

    if offset >= 16 {
        loop {
            let a = read_16(out, src);
            out[dest..dest + 16].copy_from_slice(&a);
            let b = read_16(out, src + 16);
            out[dest + 16..dest + 32].copy_from_slice(&b);
            src += 32;
            dest += 32;
            if dest >= end {
                break;
            }
        }
    } else {
        // The match repeats its own start: fill 16 bytes with the pattern and store it
        // at multiples of the pattern length
        let offset = offset & 15;
        let pattern = u128::from_le_bytes(read_16(out, src)) & ((1_u128 << (8 * offset)) - 1);
        let pattern = pattern.wrapping_mul(PATTERN_REPEAT[offset]).to_le_bytes();
        let stride = usize::from(PATTERN_STRIDE[offset]);
        loop {
            out[dest..dest + 16].copy_from_slice(&pattern);
            dest += stride;
            if dest >= end {
                break;
            }
        }
    }
}

impl StreamingDecoder {
    /// Decode symbols while there is room to not check for the end of the input and
    /// output after every step
    #[inline(never)]
    pub(super) fn decode_fast(
        &mut self, chunk: &[u8], out: &mut [u8],
    ) -> Result<FastLoopExit, DecodeStatus> {
        let litlen: &[u32; STREAM_LITLEN_ENOUGH] = &self.deflate_header_tables.litlen_decode_table;
        let offsets: &[u32; OFFSET_ENOUGH] = &self.deflate_header_tables.offset_decode_table;

        // Everything the loop changes is kept in local variables, for the compiler to
        // keep them in registers
        let mut buffer = self.stream.buffer;
        let mut bits_left = u32::from(self.stream.bits_left);
        let mut input = chunk.get(self.stream.position..).unwrap_or(&[]);
        let mut pos = self.dest_offset;

        // Fill the buffer to 56 bits or more
        macro_rules! refill {
            ($on_empty:expr) => {
                if let Some((bytes, _)) = input.split_first_chunk::<8>() {
                    buffer |= u64::from_le_bytes(*bytes).wrapping_shl(bits_left);
                    input = &input[((!bits_left >> 3) & 7) as usize..];
                    bits_left |= 56;
                } else {
                    $on_empty
                }
            };
        }
        macro_rules! consume {
            ($entry:expr) => {
                // Only the low 6 bits of `bits_left` are kept right, as with libdeflate:
                // shifts ignore the others, and it avoids masking every entry
                buffer = buffer.wrapping_shr($entry);
                bits_left = bits_left.wrapping_sub($entry);
            };
        }
        macro_rules! litlen_entry {
            () => {
                litlen[(buffer & LITLEN_MASK) as usize]
            };
        }

        let exit = 'decode: {
            if out.len() < STREAM_FASTLOOP_MAX_BYTES_WRITTEN || input.len() < 24 {
                break 'decode Ok(FastLoopExit::Boundary);
            }
            let max_pos = out.len() - STREAM_FASTLOOP_MAX_BYTES_WRITTEN;

            refill!(break 'decode Ok(FastLoopExit::Boundary));
            let mut entry = litlen_entry!();

            loop {
                // The entry was looked up but its bits are not consumed yet, so it is
                // fine to stop here. One iteration reads at most 7 + 7 + 7 bytes
                if pos > max_pos || input.len() < 24 {
                    break 'decode Ok(FastLoopExit::Boundary);
                }
                refill!(unreachable!());

                if entry & STREAM_LITERAL != 0 {
                    macro_rules! literal {
                        () => {
                            out[pos..pos + 2]
                                .copy_from_slice(&((entry >> 16) as u16).to_le_bytes());
                            pos += 1 + ((entry & STREAM_LITERAL_PAIR) >> 13) as usize;
                            consume!(entry);
                            entry = litlen_entry!();
                        };
                    }
                    // 12 bits each, which leaves 20 bits or more
                    literal!();
                    if entry & STREAM_LITERAL != 0 {
                        literal!();
                        if entry & STREAM_LITERAL != 0 {
                            literal!();
                            continue;
                        }
                    }
                }

                if entry & HUFFDEC_EXCEPTIONAL != 0 {
                    if entry & HUFFDEC_END_OF_BLOCK != 0 {
                        consume!(entry);
                        break 'decode Ok(FastLoopExit::EndOfBlock);
                    }
                    // A code longer than the main table, up to 3 bits more
                    consume!(entry);
                    let index = (entry >> 16) as usize
                        + (buffer & ((1 << ((entry >> 8) & 0xF)) - 1)) as usize;
                    entry = litlen[index % STREAM_LITLEN_ENOUGH];

                    if entry & STREAM_LITERAL != 0 {
                        out[pos] = (entry >> 16) as u8;
                        pos += 1;
                        consume!(entry);
                        entry = litlen_entry!();
                        continue;
                    }
                    if entry & HUFFDEC_END_OF_BLOCK != 0 {
                        consume!(entry);
                        break 'decode Ok(FastLoopExit::EndOfBlock);
                    }
                }

                // The length: bits 0-7 are the code and extra bits, 8-11 only the code
                let extra = buffer & (1_u64.wrapping_shl(entry) - 1);
                let length = (entry >> 16) as usize + (extra >> ((entry >> 8) & 0xF)) as usize;
                consume!(entry);

                // An offset needs 28 bits, and the next litlen lookup 12
                if bits_left & 0x3F < 40 {
                    refill!(unreachable!());
                }
                entry = offsets[(buffer & OFFSET_MASK) as usize];
                if entry & HUFFDEC_EXCEPTIONAL != 0 {
                    buffer >>= OFFSET_TABLEBITS;
                    bits_left = bits_left.wrapping_sub(OFFSET_TABLEBITS as u32);
                    let index = (entry >> 16) as usize
                        + (buffer & ((1 << ((entry >> 8) & 0x3F)) - 1)) as usize;
                    entry = offsets[index % OFFSET_ENOUGH];
                }
                let extra = buffer & (1_u64.wrapping_shl(entry) - 1);
                let offset = (entry >> 16) as usize + (extra >> ((entry >> 8) & 0xF)) as usize;
                consume!(entry);

                if offset > pos {
                    break 'decode Err(DecodeStatus::InputBackReferenceTooSmall {
                        expected: offset,
                        actual: pos,
                    });
                }
                // Before the copy, so that both can run at the same time
                entry = litlen_entry!();
                copy_match(out, pos, offset, length);
                pos += length;
            }
        };

        self.stream.buffer = buffer;
        self.stream.bits_left = (bits_left & 0x3F) as u8;
        self.stream.position = chunk.len() - input.len();
        self.dest_offset = pos;
        exit
    }
}
