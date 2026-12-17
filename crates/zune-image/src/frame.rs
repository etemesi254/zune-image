/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! A single image frame
//!
//! One or more multiple frames make an image
//! an image with multiple frames is considered an animated image

#![allow(dead_code)]

use crate::prelude::*;
use core::any::TypeId;

use crate::channel::{Channel, ChannelErrors};
use crate::deinterleave::{deinterleave_f32, deinterleave_u16, deinterleave_u8};
use crate::utils::swizzle_channels;
use bytemuck::Pod;
use zune_core::colorspace::ColorSpace;

/// A single image frame
///
/// This represents a simple image frame which contains a group
/// of channels whose metadata is contained by the
/// parent image struct.
///
/// Each channel should have the same size
///
/// Each frame also contains a duration or delay, for animated images,
/// this is how long this particular frame should be shown
#[derive(Eq, PartialEq)]
pub struct Frame {
    pub(crate) channels: Vec<Channel>,
    pub(crate) numerator: usize,
    pub(crate) denominator: usize,
}

/// Byte order used when serializing `u16` samples.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Default)]
pub enum Endianness {
    /// The byte order of the machine the code runs on
    #[default]
    Native,
    /// Most significant byte first
    Big,
    /// Least significant byte first
    Little,
}

impl Clone for Frame {
    fn clone(&self) -> Self {
        #[cfg(feature = "threads")]
        {
            // Differences:
            // Machine: AMD Ryzen 5 4500U, 6 Cores, 8Gb RAM
            //  command
            // cargo bench  --lib frame::benchmarks  --manifest-path /home/caleb/Documents/rust/zune-image/crates/zune-image/Cargo.toml --features benchmarks
            //
            // Results
            //
            // test frame::benchmarks::bench_frame_clone_in_use              ... bench:     969,168.73 ns/iter (+/- 230,475.24)
            // test frame::benchmarks::bench_frame_clone_single_threaded     ... bench:   3,398,499.05 ns/iter (+/- 322,817.40)

            // a threaded implementation of clones, this makes clones faster if we need
            // to copy huge images
            let channels = &self.channels;
            // safeguards to ensure that we justify starting threads
            if channels.len() > 1 && unsafe { channels[0].alias().len() > 1000 } {
                let bit_type = channels[0].type_id();
                let size_of = channels[0].size_of();

                // create new channels
                let mut new_channels =
                    vec![Channel::new_with_capacity_and_type(1, size_of, bit_type); channels.len()];

                // each channel on rayon's thread pool
                rayon::scope(|c| {
                    for (old, new) in channels.iter().zip(new_channels.iter_mut()) {
                        c.spawn(|_| {
                            let old_alias = unsafe { old.alias() };
                            // make enough space to fit the new array
                            unsafe {
                                // Safety: This is only unsafe since we are reallocating the
                                // old array
                                new.realloc(old_alias.len());
                                // Safety: We have guaranteed the new array has this size
                                // and we double in the function (capacity >=len)
                                new.set_len(old_alias.len());
                            }
                            let new_alias = unsafe { new.alias_mut() };

                            assert_eq!(old_alias.len(), new_alias.len());
                            // now copy
                            new_alias.copy_from_slice(old_alias);
                        });
                    }
                });
                return Frame {
                    channels: new_channels,
                    numerator: self.numerator,
                    denominator: self.denominator,
                };
            }
        }
        Frame {
            channels: self.channels.clone(),
            numerator: self.numerator,
            denominator: self.denominator,
        }
    }
}
impl Frame {
    /// Create a new frame with default duration of 0
    ///
    /// # Arguments
    ///
    /// * `channels`:  Image channels for this frame
    ///
    /// # Examples
    ///
    /// ```
    /// use zune_image::channel::Channel;
    /// use zune_image::frame::Frame;
    /// // create a group of channels, this should
    /// // represent de-interleaved/single channel image contents
    /// let channel = vec![Channel::new::<u8>();3];
    /// // create a new frame  
    /// let frame = Frame::new(channel);
    ///
    /// ```
    pub fn new(channels: Vec<Channel>) -> Frame {
        Frame {
            channels,
            numerator: 1,
            denominator: 1,
        }
    }
    /// Create a new frame from a slice of f32 pixels
    ///
    /// # Arguments
    /// - Colorspace: The colorspace of the pixels
    /// - numerator: Delay numerator
    /// - denominator: Delay denominator
    ///
    /// # Returns
    ///  A new frame
    ///
    /// # Panics
    /// Panics in case the pixels aren't evenly divided by expected number of components on the colorspace
    pub fn from_f32(
        pixels: &[f32], colorspace: ColorSpace, numerator: usize, denominator: usize,
    ) -> Frame {
        let channels = deinterleave_f32(pixels, colorspace).unwrap();

        Frame {
            channels,
            numerator,
            denominator,
        }
    }
    /// Create a new frame from a slice of u16 pixels
    ///
    /// # Arguments
    /// - Colorspace: The colorspace of the pixels
    /// - numerator: Delay numerator
    /// - denominator: Delay denominator
    ///
    /// # Returns
    ///  A new frame
    ///
    /// # Panics
    ///- Panics in case the pixels aren't evenly divided by expected number of components on the colorspace
    pub fn from_u16(
        pixels: &[u16], colorspace: ColorSpace, numerator: usize, denominator: usize,
    ) -> Frame {
        let channels = deinterleave_u16(pixels, colorspace).unwrap();
        Frame {
            channels,
            numerator,
            denominator,
        }
    }

    /// Create a new frame from a slice of u8 pixels
    ///
    /// # Arguments
    /// - Colorspace: The colorspace of the pixels
    /// - numerator: Delay numerator
    /// - denominator: Delay denominator
    ///
    /// # Returns
    ///  A new frame
    ///
    /// # Panics
    ///  In case the pixels aren't evenly divided by expected number of components on the colorspace
    pub fn from_u8(
        pixels: &[u8], colorspace: ColorSpace, numerator: usize, denominator: usize,
    ) -> Frame {
        let channels = deinterleave_u8(pixels, colorspace).unwrap();
        Frame {
            channels,
            numerator,
            denominator,
        }
    }

    /// Return a mutable reference to the vector of
    /// channels for this frame
    ///
    ///
    /// # Examples
    ///
    ///  Popping the last channel from this frame
    ///
    /// ```
    /// use zune_image::channel::Channel;
    /// use zune_image::frame::Frame;
    ///
    /// let channel = vec![Channel::new::<u8>();4];
    /// let mut frame = Frame::new(channel);
    /// frame.channels_vec().pop();
    ///
    /// // length changed from 4 to 3 since we removed
    /// // the last channel
    /// assert_eq!(frame.channels_vec().len(),3);
    /// ```
    pub fn channels_vec(&mut self) -> &mut Vec<Channel> {
        &mut self.channels
    }

    /// Create a new frame with specified duration
    ///
    /// # Arguments
    ///
    /// * `channels`:  Channels for this frame
    /// * `duration`:  How long we wait for transition of this frame to another frame
    ///
    /// returns: Frame, with the duration
    ///
    /// # Examples
    ///
    /// ```
    /// use zune_image::channel::Channel;
    /// use zune_image::frame::Frame;
    /// let channels = vec![Channel::new::<u8>();3];
    /// // create a new frame
    /// let frame = Frame::new_with_duration(channels,60,1);
    ///
    /// ```
    pub fn new_with_duration(
        channels: Vec<Channel>, numerator: usize, denominator: usize,
    ) -> Frame {
        Frame {
            channels,
            numerator,
            denominator,
        }
    }

    /// Returns a reference to the channels in this frame
    ///
    /// # Arguments
    ///
    /// * `colorspace`:  The colorspace of the  frame, this is gotten from the image metadata
    ///   that contains this frame
    ///
    /// * `ignore_alpha`: Whether to ignore the alpha channel.
    ///   If the colorspace has an alpha component, the last channel
    ///   will be ignored as it is assumed to be the alpha channel
    ///
    /// returns: `&[Channel]`: References to the channels
    ///
    /// Also see [get_channels_mut](Self::channels_mut) which returns a
    /// mutable reference to the channels
    pub fn channels_ref(&self, colorspace: ColorSpace, ignore_alpha: bool) -> &[Channel] {
        // check if alpha channel is present in colorspace
        if ignore_alpha && colorspace.has_alpha() {
            self.separate_color_and_alpha_ref(colorspace).unwrap().0
        } else {
            &self.channels[0..colorspace.num_components()]
        }
    }
    /// All channels of the frame, without needing the colorspace.
    ///
    /// Unlike [`channels_ref`](Self::channels_ref), this cannot leave out alpha.
    pub fn channels_vec_ref(&self) -> &[Channel] {
        &self.channels
    }
    /// Return a  mutable reference to the underlying channels
    /// # Arguments
    ///
    /// * `colorspace`:  The colorspace of the  frame, this is gotten from the image metadata
    ///   that contains this frame
    ///
    /// * `ignore_alpha`: Whether to ignore the alpha channel.
    ///   If the colorspace has an alpha component, the last channel
    ///   will be ignored as it is assumed to be the alpha channel
    ///
    /// returns: `&[Channel]`: References to the channels
    ///
    pub fn channels_mut(&mut self, colorspace: ColorSpace, ignore_alpha: bool) -> &mut [Channel] {
        // check if alpha channel is present in colorspace
        if ignore_alpha && colorspace.has_alpha() {
            self.separate_color_and_alpha_mut(colorspace).unwrap().0
        } else {
            &mut self.channels[0..colorspace.num_components()]
        }
    }
    /// Push a new channel to the end of the channels
    ///
    /// # Arguments
    /// - channel: The channel to be pushed. The length should be equal to other channels length
    ///
    pub fn push(&mut self, channel: Channel) {
        self.channels.push(channel)
    }

    /// Insert a channel into the specified
    /// index
    ///
    /// # Arguments
    ///
    /// * `index`: The index to which we are inserting the
    ///   channel
    /// * `channel`: The channel to insert at that specific index
    ///
    pub fn insert(&mut self, index: usize, channel: Channel) {
        self.channels.insert(index, channel)
    }

    /// Flatten the image
    ///
    /// This converts the planar channels into interleaved format, e.g.
    /// converting channels in format `RRRRR,GGGGG,BBBBBB` into `R,G,B,R,G,B,R,G,B`
    ///
    /// # Returns
    /// - Ok(mem) -  A vector containing the image
    /// - Err(e) - An error occurred trying to represent the image as type `T`
    ///
    #[allow(clippy::uninit_vec)]
    pub fn flatten<T: Clone + Default + 'static + Copy + Pod>(&self) -> Vec<T> {
        let out_pixels = match self.channels.len() {
            0 => vec![],

            1..=4 => {
                // channel length is in bytes, output length is in elements of `T`
                let size = (self.channels[0].len() / size_of::<T>())
                    .checked_mul(self.channels.len())
                    .expect("Overflowed an int");

                // safety: We check that all those buffers are initialized
                // with the assert after
                //
                // Reason: Speeds up operations on x86 that can use simd instructions now to improve speeds
                let mut output = Vec::with_capacity(size);
                unsafe {
                    output.set_len(size);
                }
                let bytes_written = swizzle_channels(self.channels.as_ref(), &mut output).unwrap();
                assert_eq!(bytes_written, size);
                output
            }
            // panics, all the way down
            n => {
                let mut channels_ref = Vec::with_capacity(self.channels.len());
                for channel in &self.channels {
                    channels_ref.push(channel.reinterpret_as::<T>().unwrap());
                }
                let mut output = vec![T::default(); channels_ref.len() * channels_ref[0].len()];
                for (pos, pixel) in output.chunks_exact_mut(n).enumerate() {
                    for (channel, out_p) in channels_ref.iter().zip(pixel) {
                        *out_p = channel[pos];
                    }
                }
                output
            }
        };

        out_pixels
    }
    /// Flatten the image into a vector
    ///
    /// This converts the planar channels into interleaved format, e.g.
    /// converting channels in format `RRRRR,GGGGG,BBBBBB` into `R,G,B,R,G,B,R,G,B`
    ///
    /// # Returns
    /// - Ok(size) -  Bytes written to the memory location
    /// - Err(e) - An error occurred trying to represent the image as type `T`
    ///
    pub fn flatten_into<T: Clone + Default + 'static + Copy + Pod>(
        &self, into: &mut [T],
    ) -> Result<usize, ChannelErrors> {
        swizzle_channels(&self.channels, into)
    }

    /// convert `u16` channels  to a certain endian
    ///
    ///  # Arguments
    /// - Colorspace of the image
    ///
    /// # Returns
    ///  - A vector with each two bytes representing a u16 value but
    ///
    /// # Panics
    /// If channel isn't storing the u16 as it's internal  type
    fn u16_to_an_endian<const BIG_ENDIAN: bool>(
        &self, into: &mut [u8],
    ) -> Result<usize, ChannelErrors> {
        // confirm all channels are in u16
        for channel in &self.channels {
            if channel.type_id() != TypeId::of::<u16>() {
                // wrong type id, that's an error
                return Err(ChannelErrors::DifferentType(
                    channel.type_id(),
                    TypeId::of::<u16>(),
                ));
            }
        }
        let length = self.channels[0].len() * self.channels.len();
        if into.len() < length {
            return Err(ChannelErrors::BufferTooSmall {
                expected: length,
                actual: into.len(),
            });
        }

        let endian_det = |x: u16| {
            if BIG_ENDIAN {
                x.to_be_bytes()
            } else {
                x.to_le_bytes()
            }
        };
        match self.channels.len() {
            1 => self.channels[0]
                .reinterpret_as::<u16>()?
                .iter()
                .zip(into.chunks_exact_mut(2))
                .for_each(|(x, y)| y.copy_from_slice(&endian_det(*x))),

            2 => {
                let luma_channel = self.channels[0].reinterpret_as::<u16>()?;
                let alpha_channel = self.channels[1].reinterpret_as::<u16>()?;

                for ((out, luma), alpha) in into
                    .chunks_exact_mut(4)
                    .zip(luma_channel)
                    .zip(alpha_channel)
                {
                    out[0..2].copy_from_slice(&(endian_det(*luma)));
                    out[2..4].copy_from_slice(&(endian_det(*alpha)));
                }
            }
            3 => {
                let c1 = self.channels[0].reinterpret_as::<u16>()?;
                let c2 = self.channels[1].reinterpret_as::<u16>()?;
                let c3 = self.channels[2].reinterpret_as::<u16>()?;

                for (((out, first), second), third) in
                    into.chunks_exact_mut(6).zip(c1).zip(c2).zip(c3)
                {
                    out[0..2].copy_from_slice(&(endian_det(*first)));
                    out[2..4].copy_from_slice(&(endian_det(*second)));
                    out[4..6].copy_from_slice(&(endian_det(*third)));
                }
            }
            4 => {
                let c1 = self.channels[0].reinterpret_as::<u16>()?;
                let c2 = self.channels[1].reinterpret_as::<u16>()?;
                let c3 = self.channels[2].reinterpret_as::<u16>()?;
                let c4 = self.channels[3].reinterpret_as::<u16>()?;

                for ((((out, first), second), third), fourth) in
                    into.chunks_exact_mut(8).zip(c1).zip(c2).zip(c3).zip(c4)
                {
                    out[0..2].copy_from_slice(&endian_det(*first));
                    out[2..4].copy_from_slice(&endian_det(*second));
                    out[4..6].copy_from_slice(&endian_det(*third));
                    out[6..8].copy_from_slice(&endian_det(*fourth));
                }
            }
            // panics, all the way down
            n => {
                let mut channels_ref = Vec::with_capacity(self.channels.len());
                for channel in &self.channels {
                    channels_ref.push(channel.reinterpret_as::<u16>()?);
                }
                for (pos, pixel) in into.chunks_exact_mut(n * 2).enumerate() {
                    for (channel, out_p) in channels_ref.iter().zip(pixel.chunks_exact_mut(2)) {
                        out_p.copy_from_slice(&endian_det(channel[pos]));
                    }
                }
            }
        }
        Ok(length)
    }

    /// Write the samples of a 16 bit frame into `into` as interleaved bytes in
    /// the given byte order, e.g. `R G B R G B ...` with two bytes per sample.
    ///
    /// # Returns
    /// The number of bytes written.
    ///
    /// # Errors
    /// If the channels are not `u16`, or `into` is shorter than
    /// `samples * 2` bytes.
    pub fn u16_to_u8_endian_into(
        &self, endianness: Endianness, into: &mut [u8],
    ) -> Result<usize, ChannelErrors> {
        match endianness {
            Endianness::Native => {
                #[cfg(target_endian = "little")]
                {
                    self.u16_to_an_endian::<false>(into)
                }
                #[cfg(target_endian = "big")]
                {
                    self.u16_to_an_endian::<true>(into)
                }
            }
            Endianness::Big => self.u16_to_an_endian::<true>(into),
            Endianness::Little => self.u16_to_an_endian::<false>(into),
        }
    }
    /// Like [`u16_to_u8_endian_into`](Self::u16_to_u8_endian_into), returning a new
    /// vector
    pub fn u16_to_u8_endian(&self, endianness: Endianness) -> Result<Vec<u8>, ChannelErrors> {
        for channel in &self.channels {
            if channel.type_id() != TypeId::of::<u16>() {
                // wrong type id, that's an error
                return Err(ChannelErrors::DifferentType(
                    channel.type_id(),
                    TypeId::of::<u16>(),
                ));
            }
        }
        let length = self.channels[0].len() * self.channels.len();
        let mut output = vec![0; length];
        self.u16_to_u8_endian_into(endianness, &mut output)?;
        Ok(output)
    }

    /// Overwrite the current image channels with new channels
    ///
    /// # Argument
    /// - channels: Image channels that will overwrite the current ones
    ///
    pub fn set_channels(&mut self, channels: Vec<Channel>) {
        self.channels = channels;
    }

    /// Returns color channels and alpha components separated from each other or
    /// `None` if the information presented is invalid
    ///
    /// # Arguments
    ///
    /// * `color_space`: The frame colorspace, should be derived from the
    ///   image from which this frame is part of, otherwise bad things will happen
    ///
    /// # Returns
    ///  - `Some(&[Channel], &Channel)`: If colorspace has alpha and number of components for the
    ///    colorspace matches the frame channel length.
    ///    The return type is (color channels, alpha channel_
    /// - `None`: If the colorspace has no alpha or if the number of components for colorspace doesn't match
    ///   frames length
    ///
    pub fn separate_color_and_alpha_ref(
        &self, color_space: ColorSpace,
    ) -> Option<(&[Channel], &Channel)> {
        if !color_space.has_alpha() {
            return None;
        }
        if color_space.num_components() != self.channels.len() {
            return None;
        }
        let position = color_space.alpha_position()?;

        // alpha is either first (ARGB) or last (RGBA, BGRA, LumaA)
        let (src_color_channels, src_alpha_channel) = if position == 0 {
            let (alpha, color) = self.channels.split_at(1);
            (color, &alpha[0])
        } else {
            let (color, alpha) = self.channels.split_at(position);
            (color, &alpha[0])
        };

        Some((src_color_channels, src_alpha_channel))
    }

    /// Returns a mutable reference to color channels and alpha components separated from each other or
    /// `None` if the information presented is invalid
    ///
    /// # Arguments
    ///
    /// * `color_space`: The frame colorspace, should be derived from the
    ///   image from which this frame is part of, otherwise bad things will happen
    ///
    /// # Returns
    ///  - `Some(&[Channel], &Channel)`: If colorspace has alpha and number of components for the
    ///    colorspace matches the frame channel length.
    ///    The return type is (color channels, alpha channel_
    /// - `None`: If the colorspace has no alpha or if the number of components for colorspace doesn't match
    ///   frames length
    ///
    pub fn separate_color_and_alpha_mut(
        &mut self, color_space: ColorSpace,
    ) -> Option<(&mut [Channel], &mut Channel)> {
        if !color_space.has_alpha() {
            return None;
        }
        if color_space.num_components() != self.channels.len() {
            return None;
        }
        let position = color_space.alpha_position()?;

        // alpha is either first (ARGB) or last (RGBA, BGRA, LumaA)
        let (src_color_channels, src_alpha_channel) = if position == 0 {
            let (alpha, color) = self.channels.split_at_mut(1);
            (color, &mut alpha[0])
        } else {
            let (color, alpha) = self.channels.split_at_mut(position);
            (color, &mut alpha[0])
        };

        Some((src_color_channels, src_alpha_channel))
    }

    /// The numerator of the frame's display duration, which is
    /// `numerator / denominator` seconds
    pub const fn numerator(&self) -> usize {
        self.numerator
    }
    /// The denominator of the frame's display duration, which is
    /// `numerator / denominator` seconds
    pub const fn denominator(&self) -> usize {
        self.denominator
    }
}

#[allow(unused_imports)]
#[cfg(test)]
mod tests {
    use crate::prelude::*;
    #[test]
    fn u16_to_u8_endian_writes_interleaved_bytes() {
        use zune_core::colorspace::ColorSpace;

        use super::{Endianness, Frame};

        // two LumaA pixels
        let frame = Frame::from_u16(&[0x0102, 0x0304, 0x0506, 0x0708], ColorSpace::LumaA, 1, 1);
        assert_eq!(
            frame.u16_to_u8_endian(Endianness::Big).unwrap(),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(
            frame.u16_to_u8_endian(Endianness::Little).unwrap(),
            [2, 1, 4, 3, 6, 5, 8, 7]
        );
        // a larger buffer is fine, a smaller one is an error
        let mut big = [0; 10];
        assert_eq!(frame.u16_to_u8_endian_into(Endianness::Big, &mut big).unwrap(), 8);
        assert_eq!(&big[..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
        let mut small = [0; 7];
        assert!(frame.u16_to_u8_endian_into(Endianness::Big, &mut small).is_err());
    }

    use core::num::{NonZeroU32, NonZeroUsize};

    use zune_core::colorspace::ColorSpace;

    use crate::channel::Channel;
    use crate::frame::{Endianness, Frame};
    use crate::image::Image;

    #[test]
    fn test_conversion_to_native_endian() {
        // test that native endian conversion works for us

        let mut channel = Channel::new::<u16>();
        channel.push(50000_u16);

        let frame = Frame::new(vec![channel]);
        let frame_data = frame.u16_to_u8_endian(Endianness::Native).unwrap();

        assert_eq!(&frame_data, &[80, 195]);
    }
    #[test]
    fn test_conversion_to_big_endian() {
        // test that native endian conversion works for us

        let mut channel = Channel::new::<u16>();
        channel.push(50000_u16);

        let frame = Frame::new(vec![channel]);
        let frame_data = frame.u16_to_u8_endian(Endianness::Big).unwrap();

        assert_eq!(&frame_data, &[195, 80]);
    }
    #[test]
    fn test_conversion_to_little_endian() {
        // test that native endian conversion works for us

        let mut channel = Channel::new::<u16>();
        channel.push(50000_u16);

        let frame = Frame::new(vec![channel]);
        let frame_data = frame.u16_to_u8_endian(Endianness::Little).unwrap();

        assert_eq!(&frame_data, &[80, 195]);
    }
    #[test]
    fn test_color_separation_rgba() {
        let image = Image::fill(0f32, ColorSpace::RGBA, 10, 10);
        let (colors, _) = image.frames[0]
            .separate_color_and_alpha_ref(ColorSpace::RGBA)
            .unwrap();
        assert_eq!(colors.len(), 3);
    }
    #[test]
    fn test_color_separation_argb() {
        let image = Image::fill(0f32, ColorSpace::ARGB, 10, 10);
        let (colors, _) = image.frames[0]
            .separate_color_and_alpha_ref(ColorSpace::ARGB)
            .unwrap();
        assert_eq!(colors.len(), 3);
    }
    #[test]
    fn test_color_separation_luma_a() {
        let image = Image::fill(0f32, ColorSpace::LumaA, 10, 10);
        let (colors, _) = image.frames[0]
            .separate_color_and_alpha_ref(ColorSpace::LumaA)
            .unwrap();
        assert_eq!(colors.len(), 1);
    }

    #[test]
    fn test_multiband() {
        let image = Image::fill(
            0_u8,
            ColorSpace::MultiBand(NonZeroU32::new(5).unwrap()),
            100,
            100,
        );
        let output = image.flatten_to_u8();
        assert_eq!(output[0].len(), 100 * 100 * 5);
    }
    #[test]
    fn test_multiband_iteration() {
        const BAND: usize = 6;
        let mut image = Image::fill(
            0_u8,
            ColorSpace::MultiBand(NonZeroU32::new(BAND as u32).unwrap()),
            100,
            100,
        );
        image
            .channels_mut(false)
            .iter_mut()
            .enumerate()
            .for_each(|(pos, c)| c.fill(pos as u8).unwrap());

        let output = image.flatten_to_u8();
        for pix_group in output[0].chunks_exact(BAND) {
            assert_eq!(pix_group, &[0, 1, 2, 3, 4, 5]);
        }
    }
}

#[cfg(feature = "benchmarks")]
#[cfg(test)]
mod benchmarks {
    extern crate test;

    use crate::channel::Channel;
    use crate::frame::Frame;

    #[bench]
    fn bench_frame_clone_in_use(b: &mut test::Bencher) {
        let width = 2000;
        let height = 2000;
        let c1 = vec![Channel::new_with_length::<u8>(width * height); 3];
        let frame = Frame::new(c1);

        b.iter(|| {
            let _ = frame.clone();
        });
    }
    #[bench]
    fn bench_frame_clone_single_threaded(b: &mut test::Bencher) {
        // emulation of single thread execution
        let width = 2000;
        let height = 2000;
        let c1 = vec![Channel::new_with_length::<u8>(width * height); 3];
        b.iter(|| {
            let _ = c1.clone();
        });
    }
}

#[cfg(test)]
mod alpha_split_tests {
    use zune_core::colorspace::ColorSpace;

    use crate::channel::Channel;
    use crate::frame::Frame;

    fn frame(n: usize) -> Frame {
        // channel i is filled with the value i
        let channels = (0..n).map(|i| Channel::from_elm(4, i as u8)).collect();
        Frame::new(channels)
    }
    fn first(c: &Channel) -> u8 {
        c.reinterpret_as::<u8>().unwrap()[0]
    }

    #[test]
    fn alpha_is_separated_for_every_layout() {
        for (cs, alpha_index) in [
            (ColorSpace::RGBA, 3),
            (ColorSpace::BGRA, 3),
            (ColorSpace::ARGB, 0),
            (ColorSpace::LumaA, 1),
        ] {
            let mut f = frame(cs.num_components());
            let (color, alpha) = f.separate_color_and_alpha_ref(cs).unwrap();
            assert_eq!(first(alpha), alpha_index, "{cs:?}");
            assert!(color.iter().all(|c| first(c) != alpha_index), "{cs:?}");
            assert_eq!(color.len(), cs.num_components() - 1);

            let (color, alpha) = f.separate_color_and_alpha_mut(cs).unwrap();
            assert_eq!(first(alpha), alpha_index, "{cs:?}");
            assert!(color.iter().all(|c| first(c) != alpha_index), "{cs:?}");
        }
        assert!(frame(3).separate_color_and_alpha_ref(ColorSpace::RGB).is_none());
    }
}
