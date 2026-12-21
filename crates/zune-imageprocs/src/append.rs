//! Stitch the images on the stack together side by side or top to bottom.
//!
//! See [`Append`].
use crate::macro_utils::for_depth;
use crate::prelude::*;
use zune_core::bit_depth::BitType;
use zune_image::channel::Channel;
use zune_image::errors::ImageErrors;
use zune_image::frame::Frame;
use zune_image::image::Image;
use zune_image::traits::{OperationColorValues, OperationsTrait};

/// Direction to append the images
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AppendDirection {
    /// Stitch images side-by-side (Left to Right)
    Horizontal,
    /// Stitch images top-to-bottom
    Vertical,
}

/// Append filter
///
/// Takes all images on the stack and stitches them together in order, leaving a single
/// image. They must have the same depth and colorspace. Images smaller than the largest
/// are aligned to the top (or left), and the space left over is zero.
///
/// With animated images the result is animated too, with the frames, delays and loop count
/// of the longest one. Images with fewer frames repeat their last one, so still images are
/// on every frame.
pub struct Append {
    direction: AppendDirection,
}

impl Append {
    /// Create an append operation that stitches the images on the stack
    /// in the given `direction`.
    #[must_use]
    pub fn new(direction: AppendDirection) -> Self {
        Append { direction }
    }
}

impl OperationsTrait for Append {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // joins whole images
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Append"
    }
    
    fn execute_impl(&self, _image: &mut Image) -> Result<(), ImageErrors> {
        Err(ImageErrors::GenericStr(
            "Append requires multiple images; it must be called via execute_multiple",
        ))
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Any
    }
    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn execute_multiple(&self, images: &mut Vec<Image>) -> Result<(), ImageErrors> {
        if images.len() < 2 {
            return Err(ImageErrors::GenericStr(
                "Append requires at least two images in the pipeline",
            ));
        }


        {
            // Validate against the first image
            let first = &images[0];
            let depth = first.depth();
            let colorspace = first.colorspace();

            for img in &images[1..] {
                if img.depth() != depth {
                    return Err(ImageErrors::GenericStr(
                        "Image depths do not match for append",
                    ));
                }
                if img.colorspace() != colorspace {
                    return Err(ImageErrors::GenericStr(
                        "Image colorspaces do not match for append",
                    ));
                }
            }
        }
        if images.iter().any(|i| i.frames_len() == 0) {
            return Err(ImageErrors::GenericStr("Image has no frames for append"));
        }
        // Take all images out
        let imgs: Vec<Image> = core::mem::take(images);
        let first = &imgs[0];
        // the result has the frames of the longest image, or the first of the longest
        let timing = imgs.iter().fold(first, |longest, img| {
            if img.frames_len() > longest.frames_len() {
                img
            } else {
                longest
            }
        });

        let depth = first.depth();
        let colorspace = first.colorspace();

        // Compute final dimensions
        let (new_width, new_height) = match self.direction {
            AppendDirection::Horizontal => {
                let width = imgs.iter().map(|i| i.dimensions().0).sum();
                let height = imgs.iter().map(|i| i.dimensions().1).max().unwrap();
                (width, height)
            }
            AppendDirection::Vertical => {
                let width = imgs.iter().map(|i| i.dimensions().0).max().unwrap();
                let height = imgs.iter().map(|i| i.dimensions().1).sum();
                (width, height)
            }
        };

        let bit_type = depth.bit_type();

        let mut new_frames = Vec::new();

        for (frame_idx, frame) in timing.frames_ref().iter().enumerate() {
            let mut new_channels = Vec::new();

            for ch_idx in 0..colorspace.num_components() {
                // Channel lengths are in bytes
                let new_dims = new_width * new_height * depth.size_of();
                let mut out_channel = Channel::new_with_bit_type(new_dims, bit_type);

                for_depth!(bit_type, self.name(), T => append_many::<T>(
                    &imgs,
                    frame_idx,
                    ch_idx,
                    out_channel.reinterpret_as_mut()?,
                    new_width,
                    self.direction,
                )?);

                new_channels.push(out_channel);
            }

            new_frames.push(Frame::new_with_duration(
                new_channels,
                frame.numerator(),
                frame.denominator(),
            ));
        }

        let mut result = Image::new_frames(new_frames, depth, new_width, new_height, colorspace);
        result
            .metadata_mut()
            .set_loop_count(timing.metadata().loop_count());
        images.push(result);

        Ok(())
    }
}


fn append_many<T: Default + zune_image::channel::Pod>(
    imgs: &[Image],
    frame_idx: usize,
    ch_idx: usize,
    out: &mut [T],
    new_width: usize,
    direction: AppendDirection,
) -> Result<(), ImageErrors> {
    let mut offset_x = 0;
    let mut offset_y = 0;

    for img in imgs {
        let (w, h) = img.dimensions();

        // images with fewer frames repeat their last one
        let frame = &img.frames_ref()[frame_idx.min(img.frames_len() - 1)];
        let channel = &frame.channels_ref(img.colorspace(), false)[ch_idx];
        let data: &[T] = channel.reinterpret_as()?;

        match direction {
            AppendDirection::Horizontal => {
                for y in 0..h {
                    let out_row = &mut out[(y * new_width + offset_x)
                        ..(y * new_width + offset_x + w)];
                    let src_row = &data[(y * w)..((y + 1) * w)];
                    out_row.copy_from_slice(src_row);
                }
                offset_x += w;
            }
            AppendDirection::Vertical => {
                for y in 0..h {
                    let out_row = &mut out[((offset_y + y) * new_width)
                        ..((offset_y + y) * new_width + w)];
                    let src_row = &data[(y * w)..((y + 1) * w)];
                    out_row.copy_from_slice(src_row);
                }
                offset_y += h;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use zune_core::colorspace::ColorSpace;
    use zune_image::frame::Frame;
    use zune_image::image::Image;

    use super::AppendDirection;
    use crate::FilterExt;

    fn still(value: u8) -> Image {
        Image::fill(value, ColorSpace::Luma, 1, 1)
    }

    /// An animation of one pixel, frame `i` shown for `i + 1` hundredths of a second
    fn animation(values: &[u8]) -> Image {
        let mut image = still(values[0]);
        image.frames_mut()[0].set_duration(1, 100);
        for (i, value) in values.iter().enumerate().skip(1) {
            let frame = Frame::from_u8(&[*value], ColorSpace::Luma, i + 1, 100);
            image.push_frame(frame).unwrap();
        }
        image.metadata_mut().set_loop_count(Some(3));
        image
    }

    #[test]
    fn still_images_are_repeated_on_every_frame() {
        let animated = || animation(&[1, 2, 3]);
        for (joined, expected) in [
            (animated().append(&[still(9)], AppendDirection::Horizontal), [[1, 9], [2, 9], [3, 9]]),
            (still(9).append(&[animated()], AppendDirection::Vertical), [[9, 1], [9, 2], [9, 3]]),
            (animated().append(&[animated()], AppendDirection::Vertical), [[1, 1], [2, 2], [3, 3]]),
        ] {
            let joined = joined.unwrap();
            assert_eq!(joined.flatten_to_u8(), expected);
            let delays: Vec<_> =
                joined.frames_ref().iter().map(|f| (f.numerator(), f.denominator())).collect();
            assert_eq!(delays, [(1, 100), (2, 100), (3, 100)]);
            assert_eq!(joined.metadata().loop_count(), Some(3));
        }
    }

    #[test]
    fn shorter_animations_repeat_their_last_frame() {
        let (two, three) = (animation(&[1, 2]), animation(&[5, 6, 7]));
        let joined = two.clone().append(&[three.clone()], AppendDirection::Horizontal).unwrap();
        assert_eq!(joined.flatten_to_u8(), [[1, 5], [2, 6], [2, 7]]);
        let joined = three.append(&[two], AppendDirection::Horizontal).unwrap();
        assert_eq!(joined.flatten_to_u8(), [[5, 1], [6, 2], [7, 2]]);
    }
}
