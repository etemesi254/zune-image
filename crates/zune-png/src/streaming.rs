use crate::alloc::string::ToString;

use crate::decoder::{DecodingState, PLTEEntry};
use crate::enums::{FilterMethod, PngChunkType, PngColor};
use crate::error::PngDecodeErrors;
use crate::filters::de_filter::{
    handle_avg, handle_avg_first, handle_paeth, handle_paeth_first, handle_sub, handle_up,
};
use crate::utils::{
    add_alpha, expand_bits_to_byte, expand_palette, expand_palette_sub_byte, expand_trns,
};
use crate::{InterlaceMethod, PngDecoder};
use zune_core::bytestream::ZByteReaderTrait;
use zune_core::log::{trace, warn};
use zune_inflate::errors::DecodeErrorStatus;
use zune_inflate::DecodeStatus;

use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
const XORIG: [usize; 7] = [0, 4, 0, 2, 0, 1, 0];
const YORIG: [usize; 7] = [0, 0, 4, 0, 2, 0, 1];
const XSPC: [usize; 7] = [8, 8, 4, 4, 2, 2, 1];
const YSPC: [usize; 7] = [8, 8, 8, 4, 4, 2, 2];

// Minimum bytes read on a delfate buffer
const BUF_READ: usize = 65536;
// Decoded bytes kept for the inflate decoder, a match can copy from this far back
const INFLATE_WINDOW: usize = 32768;
// Room for new bytes in the inflate buffer, next to the window and one row.
//
// Every time the buffer is full the window is moved to the start, so a small value spends
// more time on moving memory than on decoding. A large one doesn't fit in the L2 cache
const INFLATE_ROOM: usize = 4 * 32768;
// Extra room when the whole image fits in the buffer, the inflate decoder switches to a
// slower loop close to the end of it
const INFLATE_SLACK: usize = 1024;

/// Sizes of the buffers for compressed and decompressed data, `(read, inflate)`
///
/// `total` is the decompressed size of the image and `row_size` that of its longest row.
/// Small images get small buffers, for them clearing the memory would be most of the work
fn buffer_sizes(total: usize, row_size: usize) -> (usize, usize) {
    let whole_image = total.saturating_add(INFLATE_SLACK);
    (
        BUF_READ.min(whole_image),
        (INFLATE_WINDOW + INFLATE_ROOM + row_size).min(whole_image),
    )
}

struct InterlaceState {
    // Current interlace pass, bounded from 0 to 7
    current_pass: usize,
    // Maximum pass width
    pass_w: usize,
    // Maximum pass height
    pass_h: usize,
    current_row_idx: usize,
    row_size: usize,
    width_stride: usize,
    out_chunk_size: usize,
    // The Ping-Pong buffer (size: width_stride * 2)
    raw_buffers: Vec<u8>,
    // Holds the fully processed row before scattering
    post_processed_row: Vec<u8>,
    filter_components: usize,
    is_complete: bool,
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum ProcessingStatus {
    Continue,
    Stop,
}

impl<T> PngDecoder<T>
where
    T: ZByteReaderTrait,
{
    /// Inner shared logic in between interlaced
    /// and standard png decoding
    #[inline(never)]
    fn process_zlib_stream<F>(
        &mut self, decoder: &mut zune_inflate::StreamingDecoder, byte_buf: &mut [u8],
        deflate_buf: &mut [u8], final_out: &mut [u8], mut extract_callback: F,
    ) -> Result<(), PngDecodeErrors>
    where
        // Returns (Status, is_complete)
        F: FnMut(
            &mut Self,
            &[u8],      // deflate_buf
            &mut usize, // processed_bytes
            usize,      // current_dest_offset
            &mut [u8],  // final_out
        ) -> Result<(ProcessingStatus, bool), PngDecodeErrors>,
    {
        let mut processed_bytes = 0;
        // The 2-byte zlib header may be split across IDAT chunks
        let mut zlib_header_left = 2;
        let mut is_final_chunk = false;
        let mut finished = false;

        loop {
            let mut chunk_pos = 0;

            if self.current_idat_bytes_left == 0 && !is_final_chunk {
                self.stream.skip(4)?; // Skip the CRC
                let header = self.read_chunk_header()?;

                if finished {
                    self.non_parsed_header = Some(header);
                    return Ok(());
                }

                if header.chunk_type != PngChunkType::IDAT
                    && header.chunk_type != PngChunkType::fdAT
                {
                    // if not idat, save it in the global context so `decode_headers` can pick it up
                    self.non_parsed_header = Some(header);
                    is_final_chunk = true;
                    self.current_idat_bytes_left = 0;
                } else {
                    self.current_idat_bytes_left = header.length;
                    // fdat has 4 leading bytes for the sequence number
                    // so skip that
                    if header.chunk_type == PngChunkType::fdAT {
                        chunk_pos += 4;
                    }
                }
            }

            if finished {
                warn!("No header found after stream end, possibly corrupt image");
                return Ok(());
            }

            // After the last IDAT the decoder still has to be called once with an empty
            // final chunk, even when the file ends right after the chunk header that
            // ended the IDAT run.
            if !is_final_chunk && self.stream.eof()? {
                // The file is cut short, keep the rows that could be decoded
                let rows = extract_callback(
                    self,
                    deflate_buf,
                    &mut processed_bytes,
                    decoder.current_dest_offset(),
                    final_out,
                );
                return match rows {
                    Err(e) if self.options.strict_mode() => Err(e),
                    _ => Ok(()),
                };
            }

            let read_len = core::cmp::min(byte_buf.len(), self.current_idat_bytes_left);
            let chunk_size = if read_len > 0 {
                self.stream.read_bytes(&mut byte_buf[..read_len])?
            } else {
                0
            };

            self.current_idat_bytes_left = self.current_idat_bytes_left.saturating_sub(chunk_size);

            if zlib_header_left > 0 {
                let skip = zlib_header_left.min(chunk_size.saturating_sub(chunk_pos));
                chunk_pos += skip;
                zlib_header_left -= skip;
            }

            'decoding: loop {
                let input_slice: &[u8] = if chunk_size == 0 && is_final_chunk {
                    &[]
                } else if let Some(v) = byte_buf.get(chunk_pos..chunk_size) {
                    v
                } else {
                    return Err(PngDecodeErrors::GenericStatic("Invalid Truncated ZLIB"));
                };

                match decoder.decode_chunk(input_slice, is_final_chunk, deflate_buf) {
                    DecodeStatus::NeedsMoreInput => break,

                    DecodeStatus::NeedsMoreOutput { .. } => {
                        let (status, is_complete) = extract_callback(
                            self,
                            deflate_buf,
                            &mut processed_bytes,
                            decoder.current_dest_offset(),
                            final_out,
                        )?;

                        if status == ProcessingStatus::Stop || is_complete {
                            return Ok(());
                        }

                        let unread_bytes = decoder
                            .current_dest_offset()
                            .saturating_sub(processed_bytes);

                        let keep_amount = core::cmp::max(INFLATE_WINDOW, unread_bytes);
                        let slide_amount =
                            decoder.current_dest_offset().saturating_sub(keep_amount);

                        if slide_amount > 0 {
                            deflate_buf.copy_within(slide_amount..decoder.current_dest_offset(), 0);
                            decoder.slide_window(slide_amount);
                            processed_bytes -= slide_amount;
                        } else {
                            // the same call would stop at the same place again
                            return Err(PngDecodeErrors::GenericStatic(
                                "Image data is larger than the image",
                            ));
                        }
                    }

                    DecodeStatus::Finished => {
                        let (status, is_complete) = extract_callback(
                            self,
                            deflate_buf,
                            &mut processed_bytes,
                            decoder.current_dest_offset(),
                            final_out,
                        )?;

                        if is_final_chunk || is_complete || status == ProcessingStatus::Stop {
                            return Ok(());
                        }

                        finished = true;
                        break 'decoding;
                    }

                    DecodeStatus::Error(e) => {
                        // The inflate limit is set to exactly the number of bytes the image
                        // needs. A stream that carries surplus data after the last row (which
                        // libpng only warns about) trips it. If every byte the image needs was
                        // already produced, the surplus is irrelevant: extract the remaining
                        // rows and finish normally.
                        if let DecodeErrorStatus::OutputLimitExceeded(limit, _) = e.error {
                            if !self.options.strict_mode() && decoder.decoded_bytes() >= limit {
                                extract_callback(
                                    self,
                                    deflate_buf,
                                    &mut processed_bytes,
                                    decoder.current_dest_offset(),
                                    final_out,
                                )?;
                                warn!("Image data has more bytes than the image needs");
                                return Ok(());
                            }
                        }
                        return Err(PngDecodeErrors::ZlibDecodeErrors(e));
                    }
                    DecodeStatus::InputBackReferenceTooSmall { .. } => {
                        return Err(PngDecodeErrors::Generic(
                            "Back reference longer than bytes decoded".to_string(),
                        ));
                    }
                }
            }
        }
    }
}
impl<T> PngDecoder<T>
where
    T: ZByteReaderTrait,
{
    fn adam7_dimensions(&self, pass: usize) -> Result<(usize, usize), PngDecodeErrors> {
        if let Some(info) = self.frame_info().as_ref() {
            let h = info.height;
            let w = info.width;

            let pass_w = (w
                .saturating_sub(XORIG[pass])
                .saturating_add(XSPC[pass])
                .saturating_sub(1))
                / XSPC[pass];
            let pass_h = (h
                .saturating_sub(YORIG[pass])
                .saturating_add(YSPC[pass])
                .saturating_sub(1))
                / YSPC[pass];

            return Ok((pass_w, pass_h));
        }

        Err(PngDecodeErrors::Generic(format!(
            "No frame found for frame {}",
            self.current_frame
        )))
    }
    fn calculate_pass_row_size(&self, pass_w: usize) -> usize {
        let bpp =
            usize::from(self.png_info.color.num_components()) * usize::from(self.png_info.depth);
        let row_bits = pass_w * bpp;
        let row_bytes = row_bits.div_ceil(8);
        row_bytes + 1 // +1 for the filter byte
    }
    #[allow(clippy::too_many_arguments)]
    fn scatter_interlaced_row(
        &self, pass: usize, pass_y: usize, pass_w: usize, post_processed_row: &[u8],
        final_image_out: &mut [u8], num_components: usize, width: usize,
    ) -> Result<(), PngDecodeErrors> {
        let bpp = num_components
            * if self.png_info.depth == 16 && !self.options.png_get_strip_to_8bit() {
                2
            } else {
                1
            };

        // We only need to find where the row starts once.
        let out_y = pass_y * YSPC[pass] + YORIG[pass];
        let row_start_idx = out_y
            .checked_mul(width)
            .and_then(|x| x.checked_mul(bpp))
            .ok_or(PngDecodeErrors::GenericStatic("Overflowed interlace pass"))?;

        // Slicing here restricts the memory window, helping the compiler elide inner bounds checks.
        let out_row_slice = &mut final_image_out[row_start_idx..];
        let x_orig_bytes = XORIG[pass] * bpp;

        // Pass 7 (Index 6) has XSPC = 1. Pixels are strictly contiguous
        // We bypass the loop entirely.
        if pass == 6 {
            let total_bytes = pass_w * bpp;
            out_row_slice[x_orig_bytes..x_orig_bytes + total_bytes]
                .copy_from_slice(&post_processed_row[..total_bytes]);
            return Ok(());
        }

        let x_spc_bytes = XSPC[pass] * bpp;
        let src_pixels = &post_processed_row[..pass_w * bpp];

        let out_space = &mut out_row_slice[x_orig_bytes..];

        macro_rules! scatter {
            ($b_size:expr) => {
                // check that x_spc_bytes is more than b_size
                // this elides 2 bounds check 1. That x_spc_bytes is not zero,
                // 2. that the copy on out chunk will succeed correctly
                if { $b_size } <= x_spc_bytes {
                    let mut src_iter = src_pixels.chunks_exact($b_size);
                    let mut out_chunks = out_space.chunks_exact_mut(x_spc_bytes);
                    for (out_chunk, src_pixel) in out_chunks.by_ref().zip(src_iter.by_ref()) {
                        out_chunk[..$b_size].copy_from_slice(src_pixel);
                    }
                    // the last pixel of a pass can end less than a stride before the row end
                    if let Some(src_pixel) = src_iter.next() {
                        out_chunks.into_remainder()[..$b_size].copy_from_slice(src_pixel);
                    }
                }
            };
        }

        match bpp {
            1 => scatter!(1),
            2 => scatter!(2),
            3 => scatter!(3),
            4 => scatter!(4),
            6 => scatter!(6),
            8 => scatter!(8),
            _ => unreachable!(),
        }

        Ok(())
    }

    fn extract_rows_interlaced(
        &mut self, deflate_buf: &[u8], processed_bytes: &mut usize, decode_dest: usize,
        final_out: &mut [u8], width: usize, state: &mut InterlaceState,
    ) -> Result<ProcessingStatus, PngDecodeErrors> {
        let num_components = self.colorspace().unwrap().num_components();
        let will_post_process = self.will_post_process();

        while (decode_dest - *processed_bytes) >= state.row_size && !state.is_complete {
            let in_stride = &deflate_buf[*processed_bytes..*processed_bytes + state.row_size];
            let filter_byte = in_stride[0];
            let raw = &in_stride[1..];

            // 1. Ping-pong buffer split (Required for interlaced so we have a contiguous prev_row)
            let midpoint = state.raw_buffers.len() / 2;
            let (half_a, half_b) = state.raw_buffers.split_at_mut(midpoint);

            let curr_idx = state.current_row_idx % 2;
            let (prev_row_full, curr_row_full) =
                if curr_idx == 0 { (&*half_b, half_a) } else { (&*half_a, half_b) };

            let prev_row = &prev_row_full[..state.width_stride];
            let curr_row = &mut curr_row_full[..state.width_stride];

            // 2. Un-filter
            let is_first_row = state.current_row_idx == 0;
            self.apply_filter(
                filter_byte,
                prev_row,
                raw,
                curr_row,
                is_first_row,
                state.filter_components,
            )?;

            // 3. Post-process & Scatter
            if will_post_process {
                // SLOW PATH: Needs color/depth conversion before scattering
                let dest_slice = &mut state.post_processed_row[..state.out_chunk_size];
                self.post_process_row_direct(curr_row, dest_slice, state.pass_w)?;

                self.scatter_interlaced_row(
                    state.current_pass,
                    state.current_row_idx,
                    state.pass_w,
                    dest_slice,
                    final_out,
                    num_components,
                    width,
                )?;
            } else {
                // FAST PATH: No post-processing needed.
                // Skip `post_processed_row` entirely and scatter directly from `curr_row`.
                let valid_curr_row = curr_row.get(..state.out_chunk_size).unwrap();

                self.scatter_interlaced_row(
                    state.current_pass,
                    state.current_row_idx,
                    state.pass_w,
                    valid_curr_row,
                    final_out,
                    num_components,
                    width,
                )?;
            }

            *processed_bytes += state.row_size;
            state.current_row_idx += 1;

            // 5. Check for pass completion
            if state.current_row_idx == state.pass_h {
                state.current_pass += 1;
                loop {
                    if state.current_pass > 6 {
                        state.is_complete = true;
                        return Ok(ProcessingStatus::Continue);
                    }
                    let dims = self.adam7_dimensions(state.current_pass)?;
                    state.pass_w = dims.0;
                    state.pass_h = dims.1;
                    if state.pass_w > 0 && state.pass_h > 0 {
                        break;
                    }
                    state.current_pass += 1;
                }

                state.row_size = self.calculate_pass_row_size(state.pass_w);
                state.width_stride = state.row_size - 1;

                let bytes_per_pixel =
                    if self.png_info.depth == 16 && !self.options.png_get_strip_to_8bit() {
                        2
                    } else {
                        1
                    };
                state.out_chunk_size = state.pass_w * num_components * bytes_per_pixel;
                state.current_row_idx = 0;
            }
        }
        Ok(ProcessingStatus::Continue)
    }

    fn decode_stream_interlaced(&mut self, final_out: &mut [u8]) -> Result<(), PngDecodeErrors> {
        self.decode_headers_inner()?;

        let w = if let Some(e) = self.frame_info().as_ref() {
            e.width
        } else {
            return Err(PngDecodeErrors::Generic(format!(
                "No frame found for {:?}",
                self.current_frame
            )));
        };
        let will_post_process = self.will_post_process();
        //  Find the first non-empty pass
        let mut start_pass = 0;
        let (mut initial_pass_w, mut initial_pass_h) = self.adam7_dimensions(start_pass)?;

        while initial_pass_w == 0 || initial_pass_h == 0 {
            start_pass += 1;
            if start_pass > 6 {
                return Ok(());
            }
            // Completely empty image
            let dims = self.adam7_dimensions(start_pass)?;
            initial_pass_w = dims.0;
            initial_pass_h = dims.1;
        }

        // --- 2. Initialize State ---
        let bytes_per_pixel = if self.png_info.depth == 16 { 2 } else { 1 };
        let mut filter_components =
            usize::from(self.png_info.color.num_components()) * bytes_per_pixel;
        if self.png_info.depth < 8 {
            filter_components = 1;
        }

        let max_row_size = self.calculate_pass_row_size(w);
        let max_out_chunk = w * self.colorspace().unwrap().num_components() * bytes_per_pixel;

        let initial_row_size = self.calculate_pass_row_size(initial_pass_w);
        let out_bpp = if self.png_info.depth == 16 && !self.options.png_get_strip_to_8bit() {
            2
        } else {
            1
        };
        let initial_out_chunk =
            initial_pass_w * self.colorspace().unwrap().num_components() * out_bpp;

        let raw_buf_size = max_row_size * 2;

        let mut state = InterlaceState {
            current_pass: start_pass,
            pass_w: initial_pass_w,
            pass_h: initial_pass_h,
            current_row_idx: 0,
            row_size: initial_row_size,
            width_stride: initial_row_size - 1,
            out_chunk_size: initial_out_chunk,
            raw_buffers: vec![0; raw_buf_size],
            post_processed_row: vec![0; max_out_chunk * usize::from(will_post_process)],
            filter_components,
            is_complete: false,
        };

        // --- 3. Setup Deflate ---
        // allocations we make, buf_size is generally enough to hold 2 rows, including
        //
        // Furthermore, we split it into 1 allocation of two buffers so that we reduce alloc pressure
        // the buffer is then split into 2 separate buffers and used for first reading the zlib
        // data into temporary buffer and then second for storing decoded bytes from the buffer
        //
        // calculate maximum expected bytes used for interlaced decoding
        // so that we set that up as a limit
        let mut total_expected_bytes: usize = 0;
        // cached interlaced pass sizes
        for p in 0..7 {
            let (pw, ph) = self.adam7_dimensions(p)?;
            if pw > 0 && ph > 0 {
                let row_bytes = self.calculate_pass_row_size(pw);
                total_expected_bytes += ph * row_bytes;
            }
        }
        let (read_size, inflate_size) = buffer_sizes(total_expected_bytes, max_row_size);
        let mut major_buf = vec![0u8; read_size + inflate_size];
        let (byte_buf, deflate_buf) = major_buf.split_at_mut(read_size);

        let mut decoder = zune_inflate::StreamingDecoder::new();
        decoder.set_limit(total_expected_bytes);

        self.process_zlib_stream(
            &mut decoder,
            byte_buf,
            deflate_buf,
            final_out,
            |decoder_ref, def_buf, processed, dest_offset, out| {
                let result = decoder_ref.extract_rows_interlaced(
                    def_buf,
                    processed,
                    dest_offset,
                    out,
                    w,
                    &mut state,
                )?;
                Ok((result, state.is_complete))
            },
        )
    }

    fn calculate_row_size(&self, width: usize) -> usize {
        // 1. Get bits per pixel (components * bit depth)
        let bpp =
            usize::from(self.png_info.color.num_components()) * usize::from(self.png_info.depth);

        // 2. Total bits in a row
        let row_bits = width * bpp;

        // 3. Convert to bytes, rounding up (e.g. 5 bits -> 1 byte)
        let row_bytes = row_bits.div_ceil(8);

        // 4. Add the filter byte
        row_bytes + 1
    }
    fn output_frame_size(&self) -> Result<usize, PngDecodeErrors> {
        let (width, height) = if let Some(e) = self.frame_info().as_ref() {
            (e.width, e.height)
        } else {
            return Err(PngDecodeErrors::Generic(format!(
                "No frame found for {:?}",
                self.current_frame
            )));
        };
        let bytes = if self.png_info.depth == 16 && !self.options.png_get_strip_to_8bit() {
            2
        } else {
            1
        };

        let out_n = self
            .colorspace()
            .ok_or(PngDecodeErrors::GenericStatic("IHDR not decoded"))?
            .num_components();

        let result = width
            .checked_mul(height)
            .ok_or(PngDecodeErrors::GenericStatic("Dimensions overflow"))?
            .checked_mul(out_n)
            .ok_or(PngDecodeErrors::GenericStatic("Dimensions overflow"))?
            .checked_mul(bytes)
            .ok_or(PngDecodeErrors::GenericStatic("Dimensions overflow"))?;

        Ok(result)
    }
    /// Decode a single stream
    pub(crate) fn decode_stream_raw(&mut self) -> Result<Vec<u8>, PngDecodeErrors> {
        self.decode_headers()?;

        // make buffer
        let mut final_out = vec![0u8; self.output_frame_size()?];
        // decode into buffer
        self.decode_stream_into(&mut final_out)?;
        Ok(final_out)
    }
    pub(crate) fn decode_stream_into(&mut self, out: &mut [u8]) -> Result<(), PngDecodeErrors> {
        if self.decoding_state == DecodingState::Done {
            return Err(PngDecodeErrors::GenericStatic("No more frames to produce"));
        }
        if self.png_info.interlace_method == InterlaceMethod::Standard {
            self.decode_stream(out)?;
        } else {
            self.decode_stream_interlaced(out)?;
        }
        if self.frame_info().is_some_and(|frame| frame.is_part_of_seq) {
            self.num_fctl_seen += 1;
        }

        if let Some(last_read_header) = self.non_parsed_header.as_ref() {
            if last_read_header.chunk_type == PngChunkType::IEND {
                trace!("Encountered end of image, so long and thanks for the fish");
                self.seen_iend = true;
                self.decoding_state = DecodingState::Done;
            } else {
                // may be a fCTL chunk
                self.decoding_state = DecodingState::DecodingHeaders;
            }
        } else {
            // The image data ran to the end of the input without a following chunk: there
            // is no further frame. Otherwise more_frames() would stay true and every call
            // would decode the same frame again.
            self.decoding_state = DecodingState::Done;
        }
        Ok(())
    }
}
impl<T> PngDecoder<T>
where
    T: ZByteReaderTrait,
{
    fn decode_stream(&mut self, final_out: &mut [u8]) -> Result<(), PngDecodeErrors> {
        if !self.seen_headers {
            self.decode_headers_inner()?;
        }
        let (width, height) = if let Some(e) = self.frame_info().as_ref() {
            (e.width, e.height)
        } else {
            return Err(PngDecodeErrors::Generic(format!(
                "No frame found for {:?}",
                self.current_frame
            )));
        };
        let num_components = self.colorspace().unwrap().num_components();

        let row_size = self.calculate_row_size(width);
        let width_stride = row_size - 1;
        let bytes_per_channel =
            if self.png_info.depth == 16 && !self.options.png_get_strip_to_8bit() {
                2
            } else {
                1
            };
        let out_chunk_size = width * num_components * bytes_per_channel;

        let will_post_process = self.will_post_process();

        // 2. Setup Single-Allocation Ping-Pong Buffers
        // We allocate exactly enough space for two raw rows side-by-side.
        // This ensures the current and previous rows are right next to each other in cache.
        // But we only allocate it if we will need it, and it is only needed on images we will post process
        // e.g by palettes etc
        let mut raw_buffers = vec![0u8; width_stride * 2 * usize::from(will_post_process)];

        // 3. Setup Deflate Buffers
        let decoder_limit = row_size * height;
        let (read_size, inflate_size) = buffer_sizes(decoder_limit, row_size);
        let mut major_buf = vec![0u8; read_size + inflate_size];
        let (byte_buf, deflate_buf) = major_buf.split_at_mut(read_size);

        let mut decoder = zune_inflate::StreamingDecoder::new();
        decoder.set_limit(decoder_limit);

        let mut current_row_idx = 0;
        let mut final_out_pos = 0;

        self.process_zlib_stream(
            &mut decoder,
            byte_buf,
            deflate_buf,
            final_out,
            |decoder_ref, def_buf, processed, dest_offset, out| {
                let result = decoder_ref.extract_rows(
                    width,
                    def_buf,
                    processed,
                    dest_offset,
                    row_size,
                    &mut current_row_idx,
                    out,
                    &mut final_out_pos,
                    out_chunk_size,
                    &mut raw_buffers,
                )?;
                Ok((result, false))
            },
        )
    }
}
impl<T> PngDecoder<T>
where
    T: ZByteReaderTrait,
{
    #[allow(clippy::too_many_arguments)]
    fn extract_rows(
        &mut self, width: usize, deflate_buf: &[u8], processed_bytes: &mut usize,
        decode_dest: usize, row_size: usize, current_row_idx: &mut usize, final_out: &mut [u8],
        final_out_pos: &mut usize, out_chunk_size: usize, raw_buffers: &mut [u8],
    ) -> Result<ProcessingStatus, PngDecodeErrors> {
        if *final_out_pos >= final_out.len() {
            return Ok(ProcessingStatus::Stop);
        }
        let width_stride = row_size - 1;
        let filter_bpp = usize::from(self.png_info.color.num_components())
            * if self.png_info.depth == 16 { 2 } else { 1 };

        let will_post_process = self.will_post_process();

        while (decode_dest - *processed_bytes) >= row_size {
            // Every row of the image is already written: whatever follows is surplus data
            if *final_out_pos >= final_out.len() {
                return Ok(ProcessingStatus::Stop);
            }
            // Grab the chunk of deflate data for this exact row
            let in_stride = &deflate_buf[*processed_bytes..*processed_bytes + row_size];
            let filter_byte = in_stride[0];
            let raw = &in_stride[1..];
            let is_first_row = *current_row_idx == 0;

            if will_post_process {
                // SLOW PATH: We must use temporary buffers because the previous row
                // in `final_out` has already been transformed, and the PNG filter
                // requires raw, unmodified previous row bytes.
                let (half_a, half_b) = raw_buffers.split_at_mut(width_stride);
                let curr_idx = *current_row_idx % 2;
                let (prev_row, curr_row) =
                    if curr_idx == 0 { (&*half_b, half_a) } else { (&*half_a, half_b) };

                self.apply_filter(
                    filter_byte,
                    prev_row,
                    raw,
                    curr_row,
                    is_first_row,
                    filter_bpp,
                )?;

                let f_len = final_out.len();
                let dest_slice = &mut final_out
                    [*final_out_pos..core::cmp::min(*final_out_pos + out_chunk_size, f_len)];
                // Some specific fuzzed inputs
                if dest_slice.is_empty() {
                    return Ok(ProcessingStatus::Stop);
                }

                self.post_process_row_direct(curr_row, dest_slice, width)?;
            } else {
                // FAST PATH (Zero-Copy): No post-processing needed.
                // We write directly into `final_out`.

                // split_at_mut safely gives us read access to what we've already written,
                // and write access to the remaining space.
                let (finished, remaining) = final_out.split_at_mut(*final_out_pos);
                let dest_slice = if let Some(slice) = remaining.get_mut(..out_chunk_size) {
                    slice
                } else {
                    let msg = "ZLIB PNG bigger than image width and height";
                    if self.options.strict_mode() {
                        return Err(PngDecodeErrors::GenericStatic(msg));
                    }
                    warn!("{}", msg);
                    return Ok(ProcessingStatus::Stop);
                };

                let prev_row = if is_first_row {
                    &[]
                } else {
                    // The previous row is simply the last `out_chunk_size` bytes we just wrote.
                    &finished[finished.len() - out_chunk_size..]
                };

                self.apply_filter(
                    filter_byte,
                    prev_row,
                    raw,
                    dest_slice,
                    is_first_row,
                    filter_bpp,
                )?;
            }

            // Advance all trackers
            *processed_bytes += row_size;
            *final_out_pos += out_chunk_size;
            *current_row_idx += 1;
        }

        Ok(ProcessingStatus::Continue)
    }
}
impl<T> PngDecoder<T> {
    /// Apply PNG unfiltering
    ///
    /// # Arguments
    /// - `filter_byte`: The filter method, bound between 0 and 4
    /// - `prev_row`: The previous unfiltered row (n-1)
    /// - `raw`: The current row (n)
    /// - `current`: Where we will write our current output
    /// - `is_first_row`: Whether the filter is the first row so that we use filters that do not require
    ///   the previous row
    /// - `components`: Number of components in the image
    #[inline]
    fn apply_filter(
        &self, filter_byte: u8, prev_row: &[u8], raw: &[u8], current: &mut [u8],
        is_first_row: bool, components: usize,
    ) -> Result<(), PngDecodeErrors> {
        let use_sse4 = self.options.use_sse41();
        let width_stride = raw.len();

        let mut filter = FilterMethod::from_int(filter_byte)
            .ok_or_else(|| PngDecodeErrors::Generic(format!("Unknown filter {filter_byte}")))?;

        if is_first_row {
            // Match the filters to special filters for the first row.
            // These special filters do not need the previous scanline and treat it as zero.
            match filter {
                FilterMethod::Paeth => filter = FilterMethod::PaethFirst,
                FilterMethod::Up => filter = FilterMethod::None,
                FilterMethod::Average => filter = FilterMethod::AvgFirst,
                _ => {}
            }
        }

        match filter {
            FilterMethod::None => current[..width_stride].copy_from_slice(raw),
            FilterMethod::Average => handle_avg(prev_row, raw, current, components, use_sse4),
            FilterMethod::Sub => handle_sub(raw, current, components, use_sse4),
            FilterMethod::Up => handle_up(prev_row, raw, current),
            FilterMethod::Paeth => handle_paeth(prev_row, raw, current, components, use_sse4),
            FilterMethod::PaethFirst => handle_paeth_first(raw, current, components),
            FilterMethod::AvgFirst => handle_avg_first(raw, current, components),
            FilterMethod::Unknown => unreachable!(),
        }

        Ok(())
    }
}

impl<T> PngDecoder<T>
where
    T: zune_core::bytestream::ZByteReaderTrait,
{
    /// Directly transforms a raw unfiltered row into the final formatted output.
    /// Eliminates all intermediate vectors and 2-pass conversions.
    #[inline]
    pub(crate) fn post_process_row_direct(
        &self, raw_input: &[u8], final_output: &mut [u8], row_width: usize,
    ) -> Result<(), PngDecodeErrors> {
        let info = &self.png_info;
        let n_components = usize::from(info.color.num_components());
        let add_alpha_channel = self.options.png_get_add_alpha_channel() && !info.color.has_alpha();

        let has_trns = self.seen_trns && info.color != PngColor::Palette;
        let is_palette = self.seen_ptle && info.color == PngColor::Palette;

        // --- 1. PALETTE PATH (Fused 1-Pass) ---
        if is_palette {
            if self.palette.is_empty() {
                return Err(PngDecodeErrors::EmptyPalette);
            }
            let plte_entry: &[PLTEEntry; 256] = self.palette[..256].try_into().unwrap();

            // If there's a tRNS chunk for the palette, or we are forcing alpha, it becomes RGBA
            let components = if self.seen_trns || add_alpha_channel { 4 } else { 3 };

            if info.depth < 8 {
                expand_palette_sub_byte(
                    raw_input,
                    final_output,
                    plte_entry,
                    components,
                    info.depth,
                    row_width,
                );
            } else {
                expand_palette(raw_input, final_output, plte_entry, components);
            }
            return Ok(());
        }

        // --- 2. GRAYSCALE SUB-BYTE WITH tRNS OR ADDED ALPHA (Fused 1-Pass) ---
        // If an image is < 8-bit depth, not paletted, but requires an alpha channel,
        // we must expand the bits AND inject the alpha bytes simultaneously.
        if info.depth < 8 && (has_trns || add_alpha_channel) {
            // Pre-calculate the scaled tRNS match value. Without a tRNS chunk (alpha added by
            // png_set_add_alpha_channel) every pixel is opaque.
            let trns_val_scaled = if has_trns {
                let depth_mask = (1_u16 << info.depth) - 1;
                let scale = match info.depth {
                    1 => 0xFF,
                    2 => 0x55,
                    4 => 0x11,
                    _ => 0,
                };
                Some(((self.trns_bytes[0] & 0xFF & depth_mask) as u8) * scale)
            } else {
                None
            };

            let scale = match info.depth {
                1 => 0xFF,
                2 => 0x55,
                4 => 0x11,
                _ => 0,
            };

            let mut out_idx = 0;
            let mut px_processed = 0;
            let pixels_per_byte = (8 / info.depth) as usize;

            for &in_byte in raw_input {
                if px_processed >= row_width {
                    break;
                }

                for i in 0..pixels_per_byte {
                    if px_processed >= row_width {
                        break;
                    }

                    let shift = 8 - info.depth - (i as u8 * info.depth);
                    let mask = (1 << info.depth) - 1;

                    let raw_val = (in_byte >> shift) & mask;
                    let expanded_luma = raw_val * scale;

                    final_output[out_idx] = expanded_luma;

                    if trns_val_scaled == Some(expanded_luma) {
                        final_output[out_idx + 1] = 0; // Fully transparent
                    } else {
                        final_output[out_idx + 1] = 255; // Fully opaque
                    }

                    out_idx += 2;
                    px_processed += 1;
                }
            }
            return Ok(());
        }

        // --- 3. SUB-BYTE (NO ALPHA/tRNS TRANSFORMS) ---
        if info.depth < 8 {
            expand_bits_to_byte(
                row_width,
                usize::from(info.depth),
                n_components,
                is_palette,
                raw_input,
                final_output,
            );
            return Ok(());
        }

        // --- 4a. 16-BIT tRNS OR ADD ALPHA, STRIPPED TO 8 BITS ---
        // The alpha passes below write 16-bit samples, but `final_output` holds 8-bit ones:
        // keep the high byte of each sample and append the alpha byte here instead.
        if info.depth == 16
            && self.options.png_get_strip_to_8bit()
            && (has_trns || add_alpha_channel)
        {
            let mut trns = [0_u8; 6];
            for (pair, value) in trns.chunks_exact_mut(2).zip(self.trns_bytes) {
                pair.copy_from_slice(&value.to_be_bytes());
            }
            let trns = &trns[..2 * n_components];
            for (in_px, out_px) in raw_input
                .chunks_exact(2 * n_components)
                .zip(final_output.chunks_exact_mut(n_components + 1))
            {
                for (sample, out) in in_px.chunks_exact(2).zip(out_px.iter_mut()) {
                    *out = sample[0];
                }
                out_px[n_components] = if has_trns && in_px == trns { 0 } else { 255 };
            }
            return Ok(());
        }

        // --- 4. 8-BIT / 16-BIT tRNS ---
        if has_trns {
            if info.depth <= 8 {
                expand_trns::<false>(
                    raw_input,
                    final_output,
                    info.color,
                    self.trns_bytes,
                    info.depth,
                );
            } else if info.depth == 16 {
                expand_trns::<true>(
                    raw_input,
                    final_output,
                    info.color,
                    self.trns_bytes,
                    info.depth,
                );
            }
            return Ok(());
        }

        // --- 5. 8-BIT / 16-BIT ADD ALPHA ---
        if add_alpha_channel {
            add_alpha(raw_input, final_output, info.color, self.depth().unwrap());
            return Ok(());
        }

        if self.png_info.depth == 16 && self.options.png_get_strip_to_8bit() {
            // strip 16 bit to 8 bit
            assert_eq!(raw_input.len(), final_output.len() * 2);
            // for stripping, we take two bytes from raw input and output 1 byte, the top byte
            for (raw_in, raw_out) in raw_input.chunks_exact(2).zip(final_output.iter_mut()) {
                *raw_out = raw_in[0];
            }
        }

        Ok(())
    }
}
impl<T> PngDecoder<T>
where
    T: ZByteReaderTrait,
{
    /// Helper to check if we need to run any post-processing at all
    #[inline]
    fn will_post_process(&self) -> bool {
        let add_alpha =
            self.options.png_get_add_alpha_channel() && !self.png_info.color.has_alpha();
        let depth_thing = self.options.png_get_strip_to_8bit() && self.png_info.depth == 16;
        // A PLTE chunk only matters for indexed images. Truecolor images may carry one as a
        // suggested palette (PNG spec 11.2.3), which must not change how they are decoded.
        let palette = self.seen_ptle && self.png_info.color == PngColor::Palette;
        self.seen_trns | palette | (self.png_info.depth < 8) | add_alpha | depth_thing
    }
}

// #[cfg(test)]
// mod tests {
//     use crate::PngDecoder;
//
//     #[test]
//     fn test_hello() {
//         let file =std::fs::File::open("/Users/etemesi/rust/zune-image/crates/zune-png/fuzz/artifacts/decode_buffer/crash-aecfcbe042276408b27784e383d4132d22263b01").unwrap();
//         let data = std::io::BufReader::new(file);
//         let mut decoder = PngDecoder::new(data);
//         decoder.decode_raw().unwrap();
//     }
// }
