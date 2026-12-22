//! Channel masks: choosing which channels an operation may change.
//!
//! Modelled on ImageMagick's `-channel` setting. A mask names channels by their
//! *role* (red, green, blue, black, alpha), so `ChannelMask::RED` means the red
//! channel whether the image is stored as RGB, BGR or ARGB. For colorspaces without
//! red/green/blue channels the colour bits are positional, as in ImageMagick:
//! `RED` is the first colour channel (gray, cyan, Y, hue), `GREEN` the second and
//! `BLUE` the third.
//!
//! A mask is resolved against a colorspace with [`ChannelMask::positions`], which
//! gives the indices of the selected channels in that colorspace's storage order.
use crate::prelude::*;
use core::fmt;

use zune_core::colorspace::ColorSpace;

/// A set of channels, by role. See the [module docs](self).
#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub struct ChannelMask(u32);

/// The role a stored channel plays, used to resolve a mask.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Role {
    /// The n-th colour channel (0, 1, 2)
    Color(u8),
    Black,
    Alpha,
    /// Extra channel of a multi-band image, by index
    Extra(u8)
}

impl ChannelMask {
    /// No channels
    pub const NONE: ChannelMask = ChannelMask(0);
    /// Red, or the first colour channel (gray, cyan, Y, …)
    pub const RED: ChannelMask = ChannelMask(1 << 0);
    /// Green, or the second colour channel (magenta, Cb, …)
    pub const GREEN: ChannelMask = ChannelMask(1 << 1);
    /// Blue, or the third colour channel (yellow, Cr, …)
    pub const BLUE: ChannelMask = ChannelMask(1 << 2);
    /// Black (the K of CMYK)
    pub const BLACK: ChannelMask = ChannelMask(1 << 3);
    /// Alpha
    pub const ALPHA: ChannelMask = ChannelMask(1 << 4);
    /// Alias of [`RED`](Self::RED) for grayscale images
    pub const GRAY: ChannelMask = Self::RED;
    /// Alias of [`RED`](Self::RED) for CMYK images
    pub const CYAN: ChannelMask = Self::RED;
    /// Alias of [`GREEN`](Self::GREEN) for CMYK images
    pub const MAGENTA: ChannelMask = Self::GREEN;
    /// Alias of [`BLUE`](Self::BLUE) for CMYK images
    pub const YELLOW: ChannelMask = Self::BLUE;
    /// Red, green and blue (or the three colour channels)
    pub const RGB: ChannelMask = ChannelMask(0b0_0111);
    /// Every colour channel, including black, but not alpha
    pub const COLOR: ChannelMask = ChannelMask(0b0_1111);
    /// Every channel the image has
    pub const ALL: ChannelMask = ChannelMask(u32::MAX);

    // extra channels of multi-band images start after alpha
    const EXTRA_SHIFT: u32 = 5;

    /// The mask selecting extra channel `n` of a multi-band image (`0..27`)
    #[must_use]
    pub const fn extra(n: u8) -> ChannelMask {
        ChannelMask(1 << (Self::EXTRA_SHIFT + n as u32))
    }

    /// Whether every channel in `other` is also in `self`
    #[must_use]
    pub const fn contains(self, other: ChannelMask) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether this mask selects every channel
    #[must_use]
    pub const fn is_all(self) -> bool {
        self.0 == u32::MAX
    }

    /// Channels in both masks
    #[must_use]
    pub const fn intersection(self, other: ChannelMask) -> ChannelMask {
        ChannelMask(self.0 & other.0)
    }

    /// Channels in either mask
    #[must_use]
    pub const fn union(self, other: ChannelMask) -> ChannelMask {
        ChannelMask(self.0 | other.0)
    }

    /// Channels in `self` but not in `other`
    #[must_use]
    pub const fn difference(self, other: ChannelMask) -> ChannelMask {
        ChannelMask(self.0 & !other.0)
    }

    fn roles(colorspace: ColorSpace) -> impl Iterator<Item = Role> {
        use Role::{Alpha, Black, Color};
        let fixed: &'static [Role] = match colorspace {
            ColorSpace::RGB | ColorSpace::YCbCr | ColorSpace::HSL | ColorSpace::HSV => {
                &[Color(0), Color(1), Color(2)]
            }
            ColorSpace::RGBA => &[Color(0), Color(1), Color(2), Alpha],
            ColorSpace::BGR => &[Color(2), Color(1), Color(0)],
            ColorSpace::BGRA => &[Color(2), Color(1), Color(0), Alpha],
            ColorSpace::ARGB => &[Alpha, Color(0), Color(1), Color(2)],
            ColorSpace::Luma => &[Color(0)],
            ColorSpace::LumaA => &[Color(0), Alpha],
            ColorSpace::CMYK | ColorSpace::YCCK => &[Color(0), Color(1), Color(2), Black],
            _ => &[]
        };
        let extra = match colorspace {
            ColorSpace::MultiBand(n) => n.get() as usize,
            _ => 0
        };
        fixed
            .iter()
            .copied()
            .chain((0..extra).map(|i| Role::Extra(i as u8)))
    }

    fn selects(self, role: Role) -> bool {
        let bit = match role {
            Role::Color(i) => u32::from(i),
            Role::Black => 3,
            Role::Alpha => 4,
            Role::Extra(i) => Self::EXTRA_SHIFT + u32::from(i)
        };
        bit < 32 && (self.0 >> bit) & 1 == 1
    }

    /// Indices of the selected channels in `colorspace`'s storage order.
    ///
    /// Channels the colorspace does not have are ignored, so `RGBA` on an `RGB`
    /// image selects `[0, 1, 2]`.
    pub fn positions(self, colorspace: ColorSpace) -> impl Iterator<Item = usize> {
        Self::roles(colorspace)
            .enumerate()
            .filter(move |(_, role)| self.selects(*role))
            .map(|(i, _)| i)
    }

    /// Whether the channel stored at `index` in `colorspace` is selected.
    #[must_use]
    pub fn selects_index(self, colorspace: ColorSpace, index: usize) -> bool {
        Self::roles(colorspace)
            .nth(index)
            .is_some_and(|role| self.selects(role))
    }

    /// Whether this mask selects every channel `colorspace` has.
    #[must_use]
    pub fn covers(self, colorspace: ColorSpace) -> bool {
        Self::roles(colorspace).all(|role| self.selects(role))
    }

    /// Parse an ImageMagick-style channel list.
    ///
    /// Accepts names (`red`, `green`, `blue`, `gray`, `cyan`, `magenta`, `yellow`,
    /// `black`, `alpha`, `rgb`, `rgba`, `cmyk`, `cmyka`, `all`), letters combined in
    /// any order (`RB`, `RGBA`, `CMYK`), and channel numbers separated by commas
    /// (`0,2`), case-insensitively.
    ///
    /// # Errors
    /// Returns a message naming the part that was not understood.
    pub fn parse(input: &str) -> Result<ChannelMask, String> {
        let s = input.trim().to_ascii_lowercase();
        let named = match s.as_str() {
            "red" | "gray" | "grey" | "cyan" => Some(Self::RED),
            "green" | "magenta" => Some(Self::GREEN),
            "blue" | "yellow" => Some(Self::BLUE),
            "black" => Some(Self::BLACK),
            "alpha" | "opacity" => Some(Self::ALPHA),
            "rgb" => Some(Self::RGB),
            "rgba" => Some(Self::RGB.union(Self::ALPHA)),
            "cmyk" => Some(Self::COLOR),
            "cmyka" => Some(Self::COLOR.union(Self::ALPHA)),
            "all" => Some(Self::ALL),
            _ => None
        };
        if let Some(mask) = named {
            return Ok(mask);
        }
        if s.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            // channel numbers, as in `-channel 0,2`
            let mut mask = Self::NONE;
            for part in s.split(',') {
                let n: u32 = part
                    .trim()
                    .parse()
                    .map_err(|_| format!("unknown channel number `{part}` in `{input}`"))?;
                if n >= 32 {
                    return Err(format!("channel number {n} is out of range in `{input}`"));
                }
                mask = mask.union(ChannelMask(1 << n));
            }
            return Ok(mask);
        }
        let mut mask = Self::NONE;
        for c in s.chars() {
            mask = mask.union(match c {
                'r' | 'c' => Self::RED,
                'g' | 'm' => Self::GREEN,
                'b' | 'y' => Self::BLUE,
                'k' => Self::BLACK,
                'a' | 'o' => Self::ALPHA,
                _ => return Err(format!("unknown channel `{c}` in `{input}`"))
            });
        }
        if mask == Self::NONE {
            return Err(format!("no channels in `{input}`"));
        }
        Ok(mask)
    }
}

impl Default for ChannelMask {
    fn default() -> Self {
        Self::ALL
    }
}

/// The mask as text that [`ChannelMask::parse`] reads back: `all`, letters such as
/// `RGA`, or channel numbers when it has extra channels
impl fmt::Display for ChannelMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_all() {
            return f.write_str("all");
        }
        if self.0 >> Self::EXTRA_SHIFT != 0 {
            // extra channels have no letter, so list every channel by number
            let mut separator = "";
            for bit in (0..32).filter(|bit| self.0 >> bit & 1 == 1) {
                write!(f, "{separator}{bit}")?;
                separator = ",";
            }
            return Ok(());
        }
        for (bit, letter) in ['R', 'G', 'B', 'K', 'A'].into_iter().enumerate() {
            if self.0 >> bit & 1 == 1 {
                write!(f, "{letter}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for ChannelMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_all() {
            return write!(f, "ChannelMask(ALL)");
        }
        let names = [(Self::RED, 'R'), (Self::GREEN, 'G'), (Self::BLUE, 'B'), (Self::BLACK, 'K'), (Self::ALPHA, 'A')];
        let letters: String = names
            .iter()
            .filter(|(m, _)| self.contains(*m))
            .map(|(_, c)| *c)
            .collect();
        write!(f, "ChannelMask({letters}")?;
        let extra = self.0 >> Self::EXTRA_SHIFT;
        if extra != 0 {
            write!(f, " +extra {extra:#b}")?;
        }
        write!(f, ")")
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use zune_core::colorspace::ColorSpace;

    use super::ChannelMask;

    fn pos(mask: ChannelMask, cs: ColorSpace) -> Vec<usize> {
        mask.positions(cs).collect()
    }

    #[test]
    fn roles_resolve_per_layout() {
        assert_eq!(pos(ChannelMask::RED, ColorSpace::RGB), [0]);
        assert_eq!(pos(ChannelMask::RED, ColorSpace::BGR), [2]);
        assert_eq!(pos(ChannelMask::RED, ColorSpace::ARGB), [1]);
        assert_eq!(pos(ChannelMask::ALPHA, ColorSpace::ARGB), [0]);
        assert_eq!(pos(ChannelMask::GRAY, ColorSpace::LumaA), [0]);
        assert_eq!(pos(ChannelMask::BLACK, ColorSpace::CMYK), [3]);
        assert_eq!(pos(ChannelMask::COLOR, ColorSpace::RGBA), [0, 1, 2]);
        // channels the image lacks are ignored
        assert_eq!(pos(ChannelMask::ALPHA, ColorSpace::RGB), Vec::<usize>::new());
    }

    #[test]
    fn parses_imagemagick_syntax() {
        let rb = ChannelMask::RED.union(ChannelMask::BLUE);
        assert_eq!(ChannelMask::parse("RB").unwrap(), rb);
        assert_eq!(ChannelMask::parse("0,2").unwrap(), rb);
        assert_eq!(ChannelMask::parse("Red").unwrap(), ChannelMask::RED);
        assert_eq!(ChannelMask::parse("RGBA").unwrap(), ChannelMask::RGB.union(ChannelMask::ALPHA));
        assert_eq!(ChannelMask::parse("all").unwrap(), ChannelMask::ALL);
        assert!(ChannelMask::parse("RX").is_err());
        assert!(ChannelMask::parse("").is_err());
    }

    #[test]
    fn display_round_trips() {
        let mixed = ChannelMask::RED.union(ChannelMask::extra(2));
        for mask in [ChannelMask::ALL, ChannelMask::RGB, ChannelMask::ALPHA, mixed] {
            assert_eq!(ChannelMask::parse(&mask.to_string()).unwrap(), mask);
        }
        assert_eq!(ChannelMask::RGB.union(ChannelMask::ALPHA).to_string(), "RGBA");
        assert_eq!(mixed.to_string(), "0,7");
    }

    #[test]
    fn covers() {
        assert!(ChannelMask::RGB.covers(ColorSpace::RGB));
        assert!(!ChannelMask::RGB.covers(ColorSpace::RGBA));
        assert!(ChannelMask::ALL.covers(ColorSpace::CMYK));
    }
}
