/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

/// What happens to a frame's area after it has been shown, before the next
/// frame is drawn
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash)]
pub enum DisposalMethod {
    /// No disposal specified, treated like [`DisposalMethod::Keep`]
    #[default]
    Unspecified,
    /// Leave the frame in place; the next frame is drawn over it
    Keep,
    /// Clear the frame's area to transparent
    Background,
    /// Restore the frame's area to what it was before the frame was drawn
    Previous
}

impl DisposalMethod {
    /// From the 3 bit field of a graphic control extension. Values 4 to 7 are
    /// reserved and treated as unspecified.
    pub const fn from_u8(value: u8) -> DisposalMethod {
        match value {
            1 => DisposalMethod::Keep,
            2 => DisposalMethod::Background,
            3 => DisposalMethod::Previous,
            _ => DisposalMethod::Unspecified
        }
    }
    /// The 3 bit field written in a graphic control extension
    pub const fn to_u8(self) -> u8 {
        match self {
            DisposalMethod::Unspecified => 0,
            DisposalMethod::Keep => 1,
            DisposalMethod::Background => 2,
            DisposalMethod::Previous => 3
        }
    }
}

/// Information about one frame of a GIF: where it is drawn on the canvas,
/// how long it is shown and how it is disposed of
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct FrameInfo {
    /// Distance of the frame from the canvas' left edge, in pixels
    pub left:              usize,
    /// Distance of the frame from the canvas' top edge, in pixels
    pub top:               usize,
    /// Width of the frame, it can be smaller than the canvas
    pub width:             usize,
    /// Height of the frame, it can be smaller than the canvas
    pub height:            usize,
    /// How long the frame is shown, in hundredths of a second
    pub delay:             u16,
    /// What happens to the frame's area before the next frame is drawn
    pub disposal:          DisposalMethod,
    /// The palette index that is not drawn, leaving the canvas as it was
    pub transparent_index: Option<u8>,
    /// Whether the rows are stored interlaced
    pub interlaced:        bool,
    /// Whether the frame has its own palette instead of the global one
    pub has_local_palette: bool
}
