/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
#![allow(dead_code, unused_imports)] // when building for no_std
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use zune_core::colorspace::ColorSpace;

use crate::error::PngDecodeErrors;
use crate::PngInfo;

/// `num_frames` indicates the total number of frames in the animation. This must equal the number of `fcTL` chunks. 0 is not a valid value.
/// 1 is a valid value for a single-frame APNG.
/// If this value does not equal the actual number of frames it should be treated as an error.
//
// `num_plays` indicates the number of times that this animation should play;
// if it is 0, the animation should play indefinitely.
// If nonzero, the animation should come to rest on the final frame at the end of the last play.
#[derive(Copy, Clone)]
pub struct ActlChunk {
    pub num_frames: u32,
    pub num_plays: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisposeOp {
    /// No disposal is done on this frame before rendering the next;
    None,
    /// The frame's region of the output buffer is to be
    /// cleared to fully transparent black before rendering the next frame.
    Background,
    /// The frame's region of the output buffer is
    /// to be reverted to the previous contents before rendering the next frame.
    Previous,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlendOp {
    /// all color components of the frame, including alpha,
    /// overwrite the current contents of the frame's output buffer region.
    Source,
    /// Frame should be composited onto the output buffer
    /// based on its alpha, using a simple OVER operation as described
    /// in the "Alpha Channel Processing" section of the PNG specification [PNG-1.2]
    Over,
}

impl BlendOp {
    pub fn from_int(int: u8) -> Result<BlendOp, PngDecodeErrors> {
        match int {
            0 => Ok(BlendOp::Source),
            1 => Ok(BlendOp::Over),
            _ => Err(PngDecodeErrors::GenericStatic("Unknown blend operation")),
        }
    }
}

impl DisposeOp {
    pub fn from_int(int: u8) -> Result<DisposeOp, PngDecodeErrors> {
        match int {
            0 => Ok(DisposeOp::None),
            1 => Ok(DisposeOp::Background),
            2 => Ok(DisposeOp::Previous),
            _ => Err(PngDecodeErrors::GenericStatic("Unknown blend operation")),
        }
    }
}

/// Describes a single frame
#[derive(Clone, Copy, Debug)]
pub struct FrameInfo {
    /// Sequence number of frame. If image isn't an APNG, it is usually
    /// set to zero
    pub seq_number: i32,
    /// Width of the frame, If image isn't an APNG, it matches the width of
    /// the image
    pub width: usize,
    /// Height of frame. If image isn't an APNG, it matches the height of the image
    pub height: usize,
    /// X position at which to render the following frame, if image isn't APNG, set to zero
    pub x_offset: usize,
    /// Y position at which to render the following frame, if image isn't APNG, set to zero
    pub y_offset: usize,
    /// Frame delay fraction numerator
    pub delay_num: u16,
    /// Frame delay fraction denominator
    pub delay_denom: u16,
    /// Type of frame area disposal to be done after rendering this frame
    pub dispose_op: DisposeOp,
    /// Type of frame area rendering for this frame
    pub blend_op: BlendOp,
    /// Whether the frame is supposed to be part of the
    /// animation sequence.
    ///
    /// If an image contains standard IDAT chunks, this is what is to be
    /// displayed in case the decoder doesn't support apng but here
    /// it is usually the first frame
    pub is_part_of_seq: bool,
}

/// Represents a single frame
pub struct SingleFrame {
    /// If none, indicates data is IDAT, hence
    /// should be decoded as such
    pub fctl_info: FrameInfo,
}

impl SingleFrame {
    /// Create a new frame
    pub fn new(fctl_info: FrameInfo) -> SingleFrame {
        SingleFrame { fctl_info }
    }
}

/// Composite one APNG frame onto `output`. **Deprecated**: use [`ApngContext`].
///
/// This function works as it did in zune-png 0.5.2, so existing code keeps
/// compiling and producing the same frames, but it cannot render APNGs correctly
/// and will be removed in 0.6:
///
/// - The APNG specification disposes of a frame (`dispose_op`) *after* it is
///   shown, before the next frame is drawn, and only within that frame's region.
///   This function applies the *current* frame's disposal *before* drawing it,
///   and `DisposeOp::Background` clears the whole canvas.
/// - `DisposeOp::Previous` needs the canvas as it was before the frame was
///   drawn. `prev_frame` is the previous *output*, which is a different image once
///   frames have been composited.
/// - Only 8 bit images are handled.
///
/// Getting this right needs state carried from one frame to the next, which a
/// free function does not have. [`ApngContext`] keeps that state.
///
/// # Migrating
///
/// Create one [`ApngContext`] before the frame loop, and replace the call:
///
/// ```text
/// // before
/// let mut background: Option<Vec<u8>> = None;
/// while decoder.more_frames() {
///     decoder.decode_headers()?;
///     let frame = decoder.frame_info().unwrap();
///     let pixels = decoder.decode_raw()?;
///     post_process_image(&info, colorspace, &frame, &pixels,
///                        background.as_deref(), &mut output, None)?;
///     background = Some(output.clone());
/// }
///
/// // after
/// let mut context = ApngContext::<u8>::new(&info, colorspace);
/// while decoder.more_frames() {
///     decoder.decode_headers()?;
///     let frame = decoder.frame_info().unwrap();
///     let pixels = decoder.decode_raw()?;
///     context.process_frame(&frame, &pixels, &mut output)?;
/// }
/// ```
///
/// The context keeps the previous frame and the backup canvas itself, so the
/// `background` copy goes away, and it reads the gamma from `info`.
///
/// # Errors
/// If the frame does not fit in the image, `current_frame` is too small, a
/// `DisposeOp::Previous` frame gets no `prev_frame`, or a `BlendOp::Over` frame
/// belongs to an image without alpha (this panicked before 0.5.3).
#[deprecated(
    since = "0.5.3",
    note = "renders many APNGs incorrectly and will be removed in 0.6; use ApngContext::process_frame, see the post_process_image docs for how to migrate"
)]
#[cfg(feature = "std")]
pub fn post_process_image(
    info: &PngInfo, colorspace: ColorSpace, frame_info: &FrameInfo, current_frame: &[u8],
    prev_frame: Option<&[u8]>, output: &mut [u8], gamma: Option<f32>
) -> Result<(), PngDecodeErrors> {
    let nc = colorspace.num_components();
    //
    // check invariants
    if frame_info.x_offset + frame_info.width > info.width {
        return Err(PngDecodeErrors::GenericStatic(
            "Frame X offset + frame width larger than image width"
        ));
    }
    if frame_info.y_offset + frame_info.height > info.height {
        return Err(PngDecodeErrors::GenericStatic(
            "Frame y offset + frame height larger than image height"
        ));
    }
    // current frame matches the image frame
    let frame_dims = frame_info.height * frame_info.width * nc;

    // ensure we can have at least enough space to write output
    if current_frame.len() < frame_dims {
        let msg = format!(
            "Current frame dimensions ({}) less than  expected dimensions ({})",
            current_frame.len(),
            frame_dims
        );
        return Err(PngDecodeErrors::Generic(msg));
    }

    match frame_info.dispose_op {
        DisposeOp::None => {} // do nothing
        DisposeOp::Background => {
            // APNG_DISPOSE_OP_BACKGROUND: the frame's region of the output buffer
            // is to be cleared to fully transparent black before rendering the next frame.
            // for line_stride in output
            //     .chunks_exact_mut(info.width * nc)
            //     .skip(frame_info.y_offset)
            //     .take(frame_info.width)
            // {
            //     let start_frame = frame_info.x_offset * nc;
            //     let end_frame = (frame_info.x_offset + frame_info.width) * nc;
            //
            //     line_stride[start_frame..end_frame].fill(0);
            // }
            // // Also zero out the area around the frame
            // //
            // //{
            // // zero out top area
            // for line_stride in output
            //     .chunks_exact_mut(info.width * nc)
            //     .take(frame_info.y_offset)
            // {
            //     line_stride.fill(0);
            // }
            output.fill(0);
            //
            //     // zero out area around frame
            //     for line_stride in output
            //         .chunks_exact_mut(info.width * nc)
            //         .skip(frame_info.y_offset)
            //         .take(frame_info.width)
            //     {
            //         line_stride[..].fill(0);
            //     }
            // }
        }
        DisposeOp::Previous => {
            // copy background if possible
            if let Some(data) = prev_frame {
                if output.len() != data.len() {
                    return Err(PngDecodeErrors::GenericStatic(
                        "Previous frame does not match output length"
                    ));
                }
                output.copy_from_slice(data);
            } else if frame_info.seq_number > 1 {
                return Err(PngDecodeErrors::GenericStatic(
                    "A frame whose DisposeOp is Previous did not get a previous frame"
                ));
            }
        } // blend
    }
    // deal with gamma
    let gamma_value = gamma.unwrap_or(2.2);
    let gamma_inv = 1.0 / gamma_value;

    // iterate by a width stride
    for (src_width, h) in current_frame.chunks_exact(frame_info.width * nc).zip(
        output
            .chunks_exact_mut(info.width * nc)
            .skip(frame_info.y_offset)
            .take(frame_info.height)
    ) {
        // move to the x offset
        let h_x = &mut h[frame_info.x_offset * nc..(frame_info.x_offset + frame_info.width) * nc];

        // now blend
        match frame_info.blend_op {
            BlendOp::Source => {
                // overwrite
                h_x.copy_from_slice(src_width);
            }
            BlendOp::Over => {
                // carry out alpha blending, we do the alpha bending in linear colorspace
                //
                if !colorspace.has_alpha() {
                    return Err(PngDecodeErrors::GenericStatic("Image doesn't have alpha but requests blending using over which requires alpha"));
                }
                // pre-calculate the gamma samples
                let mut gamma_values = [0.0; 256];
                let mut inv_gamma_values = [0.0; 256];
                let max_sample = 255.0;

                for (i, (item, c)) in gamma_values
                    .iter_mut()
                    .zip(inv_gamma_values.iter_mut())
                    .enumerate()
                {
                    let gam = (i as f32) / max_sample;
                    let linfg = f32::powf(gam, gamma_inv);
                    let inv_fg = f32::powf(gam, gamma_value);
                    *c = inv_fg;
                    *item = linfg;
                }

                for (src_comp, dst_comp) in src_width.chunks_exact(nc).zip(h_x.chunks_exact_mut(nc))
                {
                    let alpha = *src_comp.last().unwrap();
                    let foreground_alpha = f32::from(alpha) / 255.0;
                    let dst_alpha = 1.0 - foreground_alpha;

                    let max_sample = 255.0;

                    if alpha == 0 {
                        /*
                         * Foreground image is transparent here.
                         * If the background image is already in the frame
                         * buffer, there is nothing to do.
                         */
                        continue;
                    }

                    for (a, b) in src_comp.iter().zip(dst_comp).take(nc - 1) {
                        // convert to floating point, undo gamma encoding
                        let linfg = gamma_values[usize::from(*a)];
                        let linbg = gamma_values[usize::from(*b)];
                        // composite
                        let commpix = linfg * foreground_alpha + linbg * dst_alpha;
                        // gamma encode for storage
                        // NB: (cae): This function becomes quite expensive.
                        // I'm not sure if memoization may help us here.
                        //  Anyone with tricks??
                        let gamout = f32::powf(commpix, gamma_value);
                        // scale up and output to b
                        let pix = (gamout * max_sample + 0.5) as u8;
                        *b = pix;
                    }
                }
            }
        }
    }
    Ok(())
}

pub trait PixelDepth: Copy + PartialEq {
    const MAX_FLOAT: f32;

    fn zero() -> Self;
    fn is_transparent(self) -> bool;
    fn is_opaque(self) -> bool;
    fn to_f32(self) -> f32;
    fn from_linear(val: f32) -> Self;
}
impl PixelDepth for u8 {
    const MAX_FLOAT: f32 = 255.0;

    fn zero() -> Self {
        0
    }
    fn is_transparent(self) -> bool {
        self == 0
    }
    fn is_opaque(self) -> bool {
        self == 255
    }
    fn to_f32(self) -> f32 {
        self as f32
    }

    fn from_linear(val: f32) -> Self {
        (val * Self::MAX_FLOAT + 0.5).clamp(0.0, Self::MAX_FLOAT) as u8
    }
}

impl PixelDepth for u16 {
    const MAX_FLOAT: f32 = 65535.0;

    fn zero() -> Self {
        0
    }
    fn is_transparent(self) -> bool {
        self == 0
    }
    fn is_opaque(self) -> bool {
        self == 65535
    }
    fn to_f32(self) -> f32 {
        self as f32
    }

    fn from_linear(val: f32) -> Self {
        (val * Self::MAX_FLOAT + 0.5).clamp(0.0, Self::MAX_FLOAT) as u16
    }
}
/// Composites the frames of an animated PNG into complete images, one after another.
///
/// An APNG frame often covers only part of the image and is drawn on top of what
/// the earlier frames left behind, after the previous frame has been disposed of
/// (left alone, cleared, or reverted). The context carries what that needs from
/// one frame to the next: the previous frame's position and disposal, and a copy
/// of the canvas for `DisposeOp::Previous`.
///
/// Create one context per animation, before the frame loop, and call
/// [`process_frame`](Self::process_frame) once per frame, in order, with the same
/// output canvas every time. After each call the canvas holds the complete image
/// for that frame.
///
/// `T` is the sample type: `u8` for 8 bit images and `u16` for 16 bit images,
/// matching what [`PngDecoder::decode`](crate::PngDecoder::decode) returns.
///
/// Requires the `std` feature, for the gamma calculations.
///
/// # Example
///
/// ```no_run
/// use zune_core::bytestream::ZCursor;
/// use zune_core::result::DecodingResult;
/// use zune_png::{ApngContext, PngDecoder};
///
/// let data = std::fs::read("animated.png").unwrap();
/// let mut decoder = PngDecoder::new(ZCursor::new(&data));
/// decoder.decode_headers().unwrap();
///
/// let info = decoder.info().unwrap().clone();
/// let colorspace = decoder.colorspace().unwrap();
/// let canvas_len = info.width * info.height * colorspace.num_components();
///
/// // one context and one canvas for the whole animation; a 16 bit image
/// // needs an `ApngContext<u16>` and a `u16` canvas instead
/// let mut context = ApngContext::<u8>::new(&info, colorspace);
/// let mut canvas = vec![0_u8; canvas_len];
///
/// while decoder.more_frames() {
///     decoder.decode_headers().unwrap();
///     // read the frame information before decoding the frame
///     let frame = decoder.frame_info().unwrap();
///     if let DecodingResult::U8(pixels) = decoder.decode().unwrap() {
///         context.process_frame(&frame, &pixels, &mut canvas).unwrap();
///         // `canvas` is the complete image for this frame; it is shown for
///         // frame.delay_num / frame.delay_denom seconds
///     }
/// }
/// ```
pub struct ApngContext<T: PixelDepth> {
    width: usize,
    height: usize,
    colorspace: ColorSpace,
    nc: usize,
    canvas_backup: Vec<T>,
    prev_frame_info: Option<FrameInfo>,
    // Cached calculations
    gamma_values: Option<Vec<f32>>,
    gamma_value: f32,
}

impl<T: PixelDepth> ApngContext<T>
where
    usize: From<T>,
    FrameInfo: Clone,
{
    /// A context for an animation, before its first frame.
    ///
    /// # Arguments
    ///
    /// * `info`: The image information, from [`PngDecoder::info`](crate::PngDecoder::info)
    ///   after the headers are decoded. The canvas size and the gamma come from it;
    ///   without a gAMA chunk, a file gamma of 1/2.2 is assumed.
    /// * `colorspace`: The image colorspace, from
    ///   [`PngDecoder::colorspace`](crate::PngDecoder::colorspace).
    ///
    /// This allocates the backup canvas, one canvas worth of samples.
    #[cfg(feature = "std")]
    pub fn new(info: &PngInfo, colorspace: ColorSpace) -> Self {
        let nc = colorspace.num_components();
        // `info.gamma` is the file gamma from the gAMA chunk (about 0.45455 for
        // images encoded for a 2.2 display); assume that when there is none
        let gamma_value = info.gamma.unwrap_or(1.0 / 2.2);

        let canvas_backup = vec![T::zero(); info.width * info.height * colorspace.num_components()];

        Self {
            width: info.width,
            height: info.height,
            colorspace,
            nc,
            canvas_backup,
            prev_frame_info: None,
            gamma_values: None,
            gamma_value,
        }
    }

    /// Converts a single APNG frame into a fully composited image on the provided canvas.
    ///
    /// This function performs the following operations in the correct specification order:
    /// 1. **Disposal**: Modifies the output canvas based on the *previous* frame's disposal operation
    ///    (e.g., clearing it to background or reverting it to the backup state).
    /// 2. **Backup**: If the *current* frame requests `DisposeOp::Previous`, it snapshots the canvas internally.
    /// 3. **Blending**: Composites the *current* frame's raw pixels onto the canvas using its blend operation.
    /// 4. **State Update**: Stores the current frame's info internally to be used as the previous frame on the next call.
    ///
    /// In the case of alpha compositing (`BlendOp::Over`), blending is performed in linear space.
    /// The code matches the specification at [Alpha Channel Processing](https://www.w3.org/TR/2003/REC-PNG-20031110/#13Alpha-channel-processing).
    ///
    /// # Arguments
    ///
    /// * `frame_info`: The `FrameInfo` for the *current* frame being processed.
    /// * `current_frame`: The decoded pixels of the current frame, `frame_info.width *
    ///   frame_info.height * colorspace.num_components()` samples, e.g. from
    ///   [`PngDecoder::decode`](crate::PngDecoder::decode).
    /// * `output`: The canvas, exactly `info.width * info.height *
    ///   colorspace.num_components()` samples. Pass the same canvas for every frame.
    ///
    /// # Returns
    /// `Ok(())` when `output` holds the complete image for this frame.
    ///
    /// # Errors
    /// - The frame has a zero width or height, or does not fit inside the image.
    /// - `current_frame` has fewer samples than the frame, or `output` is not the
    ///   size of the canvas.
    /// - The frame uses `BlendOp::Over` but the image has no alpha channel.
    ///
    /// See the [type documentation](ApngContext) for an example.
    #[cfg(feature = "std")]
    pub fn process_frame(
        &mut self, frame_info: &FrameInfo, current_frame: &[T], output: &mut [T],
    ) -> Result<(), PngDecodeErrors> {
        if frame_info.width == 0 || frame_info.height == 0 {
            return Err(PngDecodeErrors::GenericStatic(
                "Frame width and height must be greater than zero"
            ));
        }
        // the canvas is backed up and restored whole, so it must be exactly the
        // canvas size
        if output.len() != self.canvas_backup.len() {
            return Err(PngDecodeErrors::Generic(format!(
                "Output of {} samples is not the size of the canvas, {} samples",
                output.len(),
                self.canvas_backup.len()
            )));
        }
        let expected_size = frame_info.width * frame_info.height * self.colorspace.num_components();
        if expected_size > output.len() {
            return Err(PngDecodeErrors::Generic(format!(
                "Output buffer of {} samples is smaller than the frame's {}",
                output.len(),
                expected_size
            )));
        }

        // 1. DISPOSAL (Applies to the PREVIOUS frame's state)
        if let Some(prev_info) = &self.prev_frame_info {
            match prev_info.dispose_op {
                DisposeOp::None => {} // Do nothing
                DisposeOp::Background => {
                    // Clear ONLY the exact bounding box of the previous frame
                    for line_stride in output
                        .chunks_exact_mut(self.width * self.nc)
                        .skip(prev_info.y_offset)
                        .take(prev_info.height)
                    {
                        let start = prev_info.x_offset * self.nc;
                        let end = (prev_info.x_offset + prev_info.width) * self.nc;
                        line_stride[start..end].fill(T::zero());
                    }
                }
                DisposeOp::Previous => {
                    // Restore the canvas state from the backup buffer
                    if output.len() != self.canvas_backup.len() {
                        return Err(PngDecodeErrors::GenericStatic(
                            "Backup canvas size does not match output length",
                        ));
                    }

                    for (out_line, backup_line) in output
                        .chunks_exact_mut(self.width * self.nc)
                        .skip(prev_info.y_offset)
                        .take(prev_info.height)
                        .zip(
                            self.canvas_backup
                                .chunks_exact(self.width * self.nc)
                                .skip(prev_info.y_offset)
                                .take(prev_info.height),
                        )
                    {
                        let start = prev_info.x_offset * self.nc;
                        let end = (prev_info.x_offset + prev_info.width) * self.nc;
                        out_line[start..end].copy_from_slice(&backup_line[start..end]);
                    }
                }
            }
        }

        // 2. BACKUP (If the current frame requires DisposeOp::Previous on the next loop)
        if frame_info.dispose_op == DisposeOp::Previous {
            self.canvas_backup.copy_from_slice(output);
        }

        // 3. BOUNDS CHECKING
        if frame_info.x_offset + frame_info.width > self.width {
            return Err(PngDecodeErrors::GenericStatic(
                "Frame X offset + width larger than image width",
            ));
        }
        if frame_info.y_offset + frame_info.height > self.height {
            return Err(PngDecodeErrors::GenericStatic(
                "Frame y offset + height larger than image height",
            ));
        }

        let frame_dims = frame_info.height * frame_info.width * self.nc;
        if current_frame.len() < frame_dims {
            return Err(PngDecodeErrors::Generic(format!(
                "Current frame dimensions ({}) less than expected ({})",
                current_frame.len(),
                frame_dims
            )));
        }

        // 4. BLENDING
        for (src_width, h) in current_frame.chunks_exact(frame_info.width * self.nc).zip(
            output
                .chunks_exact_mut(self.width * self.nc)
                .skip(frame_info.y_offset)
                .take(frame_info.height),
        ) {
            let h_x = &mut h
                [frame_info.x_offset * self.nc..(frame_info.x_offset + frame_info.width) * self.nc];

            match frame_info.blend_op {
                BlendOp::Source => {
                    h_x.copy_from_slice(src_width);
                }
                BlendOp::Over => {
                    if !self.colorspace.has_alpha() {
                        return Err(PngDecodeErrors::GenericStatic(
                            "Image needs alpha for BlendOp::Over",
                        ));
                    }
                    // this will require gamma lut, lets build it
                    if self.gamma_values.is_none() {
                        let gamma_inv = 1.0 / self.gamma_value;

                        let max_sample = T::MAX_FLOAT;
                        let table_size = (max_sample + 1.0) as usize;
                        let mut gamma_values = vec![0.0; table_size];

                        for (i, item) in gamma_values.iter_mut().enumerate() {
                            let gam = (i as f32) / max_sample;
                            *item = f32::powf(gam, gamma_inv);
                        }
                        self.gamma_values = Some(gamma_values);
                    }

                    for (src_comp, dst_comp) in src_width
                        .chunks_exact(self.nc)
                        .zip(h_x.chunks_exact_mut(self.nc))
                    {
                        let src_a_u8 = src_comp[self.nc - 1];

                        if src_a_u8.is_transparent() {
                            continue;
                        }

                        if src_a_u8.is_opaque() {
                            dst_comp.copy_from_slice(src_comp);
                            continue;
                        }

                        let foreground_alpha = src_a_u8.to_f32() / T::MAX_FLOAT;
                        let dst_alpha_u8 = dst_comp[self.nc - 1];
                        let background_alpha = dst_alpha_u8.to_f32() / T::MAX_FLOAT;

                        let out_alpha =
                            foreground_alpha + background_alpha * (1.0 - foreground_alpha);

                        if let Some(gamma_values) = self.gamma_values.as_ref() {
                            if out_alpha > 0.0 {
                                for (a, b) in
                                    src_comp.iter().zip(dst_comp.iter_mut()).take(self.nc - 1)
                                {
                                    // Use the cached lookup table!
                                    let linfg = gamma_values[usize::from(*a)];
                                    let linbg = gamma_values[usize::from(*b)];

                                    let commpix = (linfg * foreground_alpha
                                        + linbg * background_alpha * (1.0 - foreground_alpha))
                                        / out_alpha;

                                    let gamout = f32::powf(commpix, self.gamma_value);

                                    *b = T::from_linear(gamout);
                                }
                                // Write the final calculated alpha back to destination
                                dst_comp[self.nc - 1] = T::from_linear(out_alpha);
                            } else {
                                dst_comp.fill(T::zero());
                            }
                        }
                    }
                }
            }
        }

        // 5. STATE UPDATE
        // Store the current frame as the previous frame for the next iteration
        self.prev_frame_info = Some(*frame_info);

        Ok(())
    }
}
