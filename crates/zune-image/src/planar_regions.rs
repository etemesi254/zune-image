//! Processing images in parallel, in horizontal strips.
//!
//! Each frame is cut into strips of whole rows (about four per thread in rayon's
//! pool), and a function is called on every strip, on several threads at once.
//! Pick the function by what the operation reads:
//!
//! | Function | The operation reads | Gets |
//! |----------|---------------------|------|
//! | [`Image::par_process_regions`] | only the pixel it writes (brightness, gamma, thresholds, ...) | a [`PlanarRegionMut`]: the strip, to change in place |
//! | [`Image::par_process_regions_out_of_place`] | neighbouring pixels, possibly in other strips (blurs, convolutions, ...) | a [`PlanarRegionOut`]: the whole source to read, and the strip of a destination to write |
//! | [`Image::par_process_frame_regions`] | like `par_process_regions`, for a single [`Frame`] | a [`PlanarRegionMut`] |
//!
//! # Indexing
//!
//! Channels are planar: `channels[c]` holds channel `c` only, row after row. A
//! strip starts at row `y_offset` and is `height` rows of `width` samples, so
//! inside a strip the sample for pixel `(x, y)` is at index
//! `(y - y_offset) * width + x`, and iterating with
//! `chunks_exact_mut(width)` gives one row at a time. The source channels of
//! [`PlanarRegionOut::src_channels`] are whole channels, indexed `y * width + x`.
//!
//! The functions are generic over the sample type `T`, which must match the image
//! depth: `u8` for 8 bit, `u16` for 16 bit and `f32` for float images. Otherwise
//! they return [`ChannelErrors::DifferentType`].
//!
//! The function is called concurrently, so it is `Fn + Send + Sync`: it cannot
//! mutate captured variables, other than through atomics or locks. Strips are
//! processed in no particular order.
//!
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::image::Image;
//!
//! let mut image = Image::fill(100_u8, ColorSpace::RGB, 640, 480);
//! // halve every color channel, `true` leaves alpha alone
//! image
//!     .par_process_regions::<u8, _>(true, |region| {
//!         for channel in region.channels.iter_mut() {
//!             for sample in channel.iter_mut() {
//!                 *sample /= 2;
//!             }
//!         }
//!     })
//!     .unwrap();
//! assert!(image.flatten_to_u8()[0].iter().all(|&s| s == 50));
//! ```
use crate::prelude::*;
use crate::channel::{Channel, ChannelErrors};
use crate::frame::Frame;
use crate::image::Image;
use crate::traits::ZuneInts;
use bytemuck::Pod;
use zune_core::colorspace::ColorSpace;

/// A horizontal strip of a frame, for changing in place, see the
/// [module documentation](self).
pub struct PlanarRegionMut<'a, T> {
    /// The image row this strip starts at
    pub y_offset: usize,
    /// The number of rows in this strip
    pub height: usize,
    /// The number of samples in a row, the image width
    pub width: usize,
    /// The strip of each selected channel, `height * width` samples each. The
    /// sample for pixel `(x, y)` is `channels[c][(y - y_offset) * width + x]`.
    pub channels: &'a mut [&'a mut [T]],
}

impl<'a, T> PlanarRegionMut<'a, T> {
    /// Run `op` on this region
    pub fn process_region<F>(&mut self, mut op: F)
    where
        F: FnMut(&mut PlanarRegionMut<'_, T>),
    {
        op(self);
    }
}

// A tiny wrapper to allow passing raw pointers across Rayon threads.
#[derive(Copy, Clone)]
struct ThreadSafePtr<T>(*mut T);
unsafe impl<T> Send for ThreadSafePtr<T> {}
unsafe impl<T> Sync for ThreadSafePtr<T> {}

/// The number of threads regions are spread over: 1 without the `threads` feature
fn num_threads() -> usize {
    #[cfg(feature = "threads")]
    return rayon::current_num_threads();
    #[cfg(not(feature = "threads"))]
    return 1;
}

/// Run `body` for every region index, in parallel with the `threads` feature
fn for_each_region<F: Fn(usize) + Send + Sync>(num_regions: usize, body: F) {
    #[cfg(feature = "threads")]
    {
        use rayon::prelude::*;
        (0..num_regions).into_par_iter().for_each(body);
    }
    #[cfg(not(feature = "threads"))]
    (0..num_regions).for_each(body);
}

// A reasonable upper bound for stack-allocating channel pointers.
const MAX_SUPPORTED_CHANNELS: usize = 16;
// number of available threads + number of available regions
const REGION_DISTRIBUTION_SPLIT: usize = 4;

impl Image {
    /// Run `op` on a single frame in parallel, strip by strip, changing it in place.
    ///
    /// This is [`par_process_regions`](Image::par_process_regions) for one
    /// [`Frame`], e.g. one frame of an animation. As a frame does not know its own
    /// size or colorspace, they are passed in; take them from the image the frame
    /// belongs to.
    ///
    /// `op` gets the first `colorspace.num_components()` channels, without the
    /// alpha channel when `ignore_alpha` is set. Unlike `par_process_regions`, the
    /// image's [channel mask](Image::channel_mask) is not applied, because a frame
    /// has none.
    ///
    /// # Errors
    /// [`ChannelErrors::DifferentType`] if `T` does not match the frame's samples.
    ///
    /// # Panics
    /// If more than 16 channels would be processed.
    ///
    /// # Example
    /// Invert only the first frame of an image:
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    ///
    /// let mut image = Image::fill(200_u8, ColorSpace::RGB, 64, 32);
    /// let (width, height) = image.dimensions();
    /// let colorspace = image.colorspace();
    ///
    /// let first = &mut image.frames_mut()[0];
    /// Image::par_process_frame_regions::<u8, _>(
    ///     first, width, height, colorspace, true,
    ///     |region| {
    ///         for channel in region.channels.iter_mut() {
    ///             channel.iter_mut().for_each(|s| *s = 255 - *s);
    ///         }
    ///     },
    /// )
    /// .unwrap();
    ///
    /// assert!(image.flatten_to_u8()[0].iter().all(|&s| s == 55));
    /// ```
    pub fn par_process_frame_regions<T, F>(
        frame: &mut Frame, width: usize, height: usize, colorspace: ColorSpace, ignore_alpha: bool,
        op: F,
    ) -> Result<(), ChannelErrors>
    where
        T: ZuneInts<T> + Default + Copy + 'static + Pod + Send + Sync,
        F: Fn(&mut PlanarRegionMut<'_, T>) + Send + Sync,
    {
        let mut channels: Vec<&mut Channel> =
            frame.channels_mut(colorspace, ignore_alpha).iter_mut().collect();
        Self::par_process_channel_regions(&mut channels, width, height, op)
    }

    /// Processes the given channels of one frame in parallel.
    fn par_process_channel_regions<T, F>(
        channel_slice: &mut [&mut Channel], width: usize, height: usize, op: F,
    ) -> Result<(), ChannelErrors>
    where
        T: ZuneInts<T> + Default + Copy + 'static + Pod + Send + Sync,
        F: Fn(&mut PlanarRegionMut<'_, T>) + Send + Sync,
    {
        let num_threads = num_threads();
        let target_regions = num_threads * REGION_DISTRIBUTION_SPLIT;
        let lines_per_region = height.div_ceil(target_regions).max(1);
        let num_regions = height.div_ceil(lines_per_region);

        let num_channels = channel_slice.len();
        if num_channels == 0 {
            return Ok(());
        }

        assert!(
            num_channels <= MAX_SUPPORTED_CHANNELS,
            "Image has {} channels, which exceeds the stack buffer limit of {}",
            num_channels,
            MAX_SUPPORTED_CHANNELS
        );

        let mut ptrs = [ThreadSafePtr(core::ptr::null_mut()); MAX_SUPPORTED_CHANNELS];
        let mut lengths = [0usize; MAX_SUPPORTED_CHANNELS];

        for (i, channel) in channel_slice.iter_mut().enumerate() {
            let slice = channel.reinterpret_as_mut::<T>()?;
            ptrs[i] = ThreadSafePtr(slice.as_mut_ptr());
            lengths[i] = slice.len();
        }

        for_each_region(num_regions, |i| {
            let y_offset = i * lines_per_region;
            let current_height = core::cmp::min(lines_per_region, height - y_offset);

            let start_idx = y_offset * width;
            let end_idx = start_idx + (current_height * width);

            let mut current_channels: [&mut [T]; MAX_SUPPORTED_CHANNELS] =
                core::array::from_fn(|_| &mut [] as &mut [T]);

            for c in 0..num_channels {
                let safe_end = core::cmp::min(end_idx, lengths[c]);
                let slice_len = safe_end.saturating_sub(start_idx);
                // safety, `i` will always be unique per chunk

                unsafe {
                    current_channels[c] =
                        core::slice::from_raw_parts_mut(ptrs[c].0.add(start_idx), slice_len);
                }
            }

            let mut region = PlanarRegionMut {
                y_offset,
                height: current_height,
                width,
                channels: &mut current_channels[..num_channels],
            };

            op(&mut region);
        });

        Ok(())
    }

    /// Run `op` on every frame in parallel, strip by strip, changing the image in
    /// place.
    ///
    /// Use it for operations where each output sample depends only on the input
    /// sample(s) at the same position. An operation that reads neighbouring rows
    /// would read rows that another thread is changing, and cannot reach rows of
    /// other strips; use
    /// [`par_process_regions_out_of_place`](Image::par_process_regions_out_of_place)
    /// for those.
    ///
    /// `op` gets the channels selected by the image's
    /// [channel mask](Image::channel_mask), in colorspace order, without the alpha
    /// channel when `ignore_alpha` is set. See the [module
    /// documentation](crate::planar_regions) for how a strip is laid out. Frames are
    /// processed one after another, the strips of each frame in parallel.
    ///
    /// # Errors
    /// [`ChannelErrors::DifferentType`] if `T` does not match the image depth.
    ///
    /// # Panics
    /// If more than 16 channels would be processed.
    ///
    /// # Example
    /// Darken the bottom half of an image. `y_offset` turns a row of the strip into
    /// a row of the image:
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    ///
    /// let mut image = Image::fill(200_u8, ColorSpace::RGB, 64, 100);
    /// let half = image.height() / 2;
    ///
    /// image
    ///     .par_process_regions::<u8, _>(true, |region| {
    ///         for channel in region.channels.iter_mut() {
    ///             for (row, samples) in channel.chunks_exact_mut(region.width).enumerate() {
    ///                 let y = region.y_offset + row;
    ///                 if y >= half {
    ///                     samples.iter_mut().for_each(|s| *s /= 2);
    ///                 }
    ///             }
    ///         }
    ///     })
    ///     .unwrap();
    ///
    /// let pixels = image.flatten_to_u8().remove(0);
    /// let row_len = 64 * 3;
    /// assert!(pixels[..half * row_len].iter().all(|&s| s == 200));
    /// assert!(pixels[half * row_len..].iter().all(|&s| s == 100));
    /// ```
    pub fn par_process_regions<T, F>(
        &mut self, ignore_alpha: bool, op: F,
    ) -> Result<(), ChannelErrors>
    where
        T: ZuneInts<T> + Default + Copy + 'static + Pod + Send + Sync,
        F: Fn(&mut PlanarRegionMut<'_, T>) + Send + Sync,
    {
        let width = self.width();
        let height = self.height();
        let selected = self.masked_channel_indices(ignore_alpha);

        for frame in self.frames.iter_mut() {
            let mut channels: Vec<&mut Channel> = frame
                .channels_vec()
                .iter_mut()
                .enumerate()
                .filter(|(i, _)| selected.contains(i))
                .map(|(_, c)| c)
                .collect();
            Self::par_process_channel_regions(&mut channels, width, height, &op)?;
        }
        Ok(())
    }
}

/// A horizontal strip to write, with the whole source frame to read, for
/// [`Image::par_process_regions_out_of_place`]; see the
/// [module documentation](self).
pub struct PlanarRegionOut<'a, T> {
    /// The image row this strip starts at
    pub y_offset: usize,
    /// The number of rows in this strip
    pub height: usize,
    /// The number of samples in a row, the image width
    pub width: usize,
    /// Every selected channel of the source frame, whole: pixel `(x, y)` is
    /// `src_channels[c][y * width + x]`, for any row, including rows of other
    /// strips
    pub src_channels: &'a [&'a [T]],
    /// The strip of each selected channel of the destination, `height * width`
    /// samples each: pixel `(x, y)` is `dest_channels[c][(y - y_offset) * width + x]`
    pub dest_channels: &'a mut [&'a mut [T]],
}

impl Image {
    /// Run `op` in parallel, strip by strip, reading from this image and writing
    /// into `dest`.
    ///
    /// For operations that read neighbouring pixels, such as blurs, convolutions
    /// and bilateral filters: `op` can read any row of the source, while it writes
    /// only its own strip of the destination, so threads never see each other's
    /// half-written output.
    ///
    /// `dest` must already exist with the same width, height, depth, colorspace and
    /// number of frames as this image; a clone of the source is the usual choice.
    /// The channels to process are the ones `dest`'s [channel
    /// mask](Image::channel_mask) selects, without alpha when `ignore_alpha` is set.
    /// Channels that are not processed keep whatever `dest` held, they are not
    /// copied from the source, which is another reason to start from a clone.
    ///
    /// # Errors
    /// [`ChannelErrors::DifferentType`] if `T` does not match the depth of either
    /// image.
    ///
    /// # Panics
    /// If more than 16 channels would be processed.
    ///
    /// # Example
    /// A vertical 3-tap box blur, which reads the rows above and below each pixel:
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    ///
    /// // rows of 0, 30, 60, 90, ...
    /// let image = Image::from_fn::<u8, _>(8, 6, ColorSpace::Luma, |y, _x, px| {
    ///     px[0] = (y * 30) as u8;
    /// });
    /// let mut blurred = image.clone();
    ///
    /// image
    ///     .par_process_regions_out_of_place::<u8, _>(&mut blurred, false, |region| {
    ///         let (w, h) = (region.width, image.height());
    ///         for (src, dest) in region.src_channels.iter().zip(region.dest_channels.iter_mut()) {
    ///             for row in 0..region.height {
    ///                 let y = region.y_offset + row;
    ///                 // rows above and below, clamped at the image edges
    ///                 let (up, down) = (y.saturating_sub(1), (y + 1).min(h - 1));
    ///                 for x in 0..w {
    ///                     let sum = u32::from(src[up * w + x])
    ///                         + u32::from(src[y * w + x])
    ///                         + u32::from(src[down * w + x]);
    ///                     dest[row * w + x] = (sum / 3) as u8;
    ///                 }
    ///             }
    ///         }
    ///     })
    ///     .unwrap();
    ///
    /// // row 2 is the mean of rows 1, 2 and 3: (30 + 60 + 90) / 3
    /// assert_eq!(blurred.flatten_to_u8()[0][2 * 8], 60);
    /// // row 0 repeats itself above the image: (0 + 0 + 30) / 3
    /// assert_eq!(blurred.flatten_to_u8()[0][0], 10);
    /// ```
    pub fn par_process_regions_out_of_place<T, F>(
        &self,
        dest: &mut Image,
        ignore_alpha: bool,
        op: F,
    ) -> Result<(), ChannelErrors>
    where
        T: ZuneInts<T> + Default + Copy + 'static + Pod + Send + Sync,
        F: Fn(&mut PlanarRegionOut<'_, T>) + Send + Sync,
    {
        let width = self.width();
        let height = self.height();
        // channels selected by the destination's mask
        let selected = dest.masked_channel_indices(ignore_alpha);
        if selected.is_empty() {
            return Ok(());
        }

        let num_threads = num_threads();
        let target_regions = num_threads * REGION_DISTRIBUTION_SPLIT;
        let lines_per_region = height.div_ceil(target_regions).max(1);
        let num_regions = height.div_ceil(lines_per_region);

        for (src_frame, dest_frame) in self.frames.iter().zip(dest.frames.iter_mut()) {
            let src_slice: Vec<&Channel> = selected
                .iter()
                .map(|&i| &src_frame.channels_vec_ref()[i])
                .collect();
            let mut dest_slice: Vec<&mut Channel> = dest_frame
                .channels_vec()
                .iter_mut()
                .enumerate()
                .filter(|(i, _)| selected.contains(i))
                .map(|(_, c)| c)
                .collect();
            let num_channels = src_slice.len();

            // Extract immutable raw pointers for the source (so threads can read anywhere)
            let mut src_ptrs: [Option<&[T]>; MAX_SUPPORTED_CHANNELS] =
                [None; MAX_SUPPORTED_CHANNELS];
            let mut lengths = [0usize; MAX_SUPPORTED_CHANNELS];

            for (i, channel) in src_slice.iter().enumerate() {
                let slice = channel.reinterpret_as::<T>()?;
                src_ptrs[i] = Some(slice);
            }

            // Extract mutable thread-safe pointers for the destination
            let mut dest_ptrs = [ThreadSafePtr(core::ptr::null_mut()); MAX_SUPPORTED_CHANNELS];

            for (i, channel) in dest_slice.iter_mut().enumerate() {
                let slice = channel.reinterpret_as_mut::<T>()?;
                dest_ptrs[i] = ThreadSafePtr(slice.as_mut_ptr());
                lengths[i] = slice.len();
            }

            for_each_region(num_regions, |i| {
                let y_offset = i * lines_per_region;
                let current_height = core::cmp::min(lines_per_region, height - y_offset);

                let start_idx = y_offset * width;
                let end_idx = start_idx + (current_height * width);

                let mut current_src: [&[T]; MAX_SUPPORTED_CHANNELS] =
                    core::array::from_fn(|_| &[] as &[T]);

                let mut current_dest: [&mut [T]; MAX_SUPPORTED_CHANNELS] =
                    core::array::from_fn(|_| &mut [] as &mut [T]);

                for c in 0..num_channels {
                    let safe_end = core::cmp::min(end_idx, lengths[c]);
                    let slice_len = safe_end.saturating_sub(start_idx);

                    unsafe {
                        current_src[c] =
                            if let Some(src_slice) = src_ptrs[c] { src_slice } else { &[] };
                        // Dest is strictly chunked
                        current_dest[c] = core::slice::from_raw_parts_mut(
                            dest_ptrs[c].0.add(start_idx),
                            slice_len,
                        );
                    }
                }

                let mut region = PlanarRegionOut {
                    y_offset,
                    height: current_height,
                    width,
                    src_channels: &current_src[..num_channels],
                    dest_channels: &mut current_dest[..num_channels],
                };

                op(&mut region);
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_planar_regions() {
        let mut img = Image::fill(128_u8, ColorSpace::RGB, 1000, 1000);
        img.par_process_regions::<u8, _>(true, |x| {
            std::println!("{:?},{:?}", x.height, x.y_offset);
        })
        .unwrap();
    }
}
