/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! This module encapsulates a single image channel instance
//!
//! The channel is analogous to C/C++ `void *` but comes with some safety
//! measures imposed by it's usage and the Rust interface in general
//!
//! The only unsafe code is marking the 64-byte allocation unit as plain bytes,
//! the conversions between types are checked by `bytemuck`
//!
//! The channel is able to store multiple bit depths but has no internal
//! representation of what upper type it represents,i.e it doesn't distinguish between u8 and u16
//! as separate bit depths.
//! All are seen as u8 to it with the only difference being the latter is twice as big as the former.
//!
use alloc::vec::Vec;
use core::any::TypeId;
use core::fmt::{Debug, Formatter};
use core::mem::{align_of, size_of};

use bytemuck::Zeroable;
pub use bytemuck::Pod;
use zune_core::bit_depth::BitType;

/// Minimum alignment for all types allocated in the channel
///
/// This makes it possible to reinterpret the channel data safely
/// as whatever type we so wish without worry that it would be wrongly
/// misaligned especially on platforms where reading unaligned data is UB
///
///
/// 64 is chosen as it allows us to align to the highest
/// register type supported on machines I'm aware of
/// i.e its for AVX-512, and thenthis transitively means all other types
/// become aligned
pub const MIN_ALIGNMENT: usize = 64;

/// Encapsulates errors that can occur
/// when manipulating channels
#[derive(Copy, Clone)]
pub enum ChannelErrors {
    /// rarely, since all allocations are aligned to 16, but just in case
    UnalignedPointer(usize, usize),
    /// The length of the type does not evenly divide the channel length
    /// Indicating that we are trying to align the channel data to something
    /// that does not evenly divide it
    UnevenLength(usize, usize),
    /// The channel was read as a different type than it stores:
    /// `(stored, requested)` or `(found, expected)`
    DifferentType(TypeId, TypeId),
    /// The output buffer is too small for the data
    BufferTooSmall {
        /// The bytes needed
        expected: usize,
        /// The bytes available
        actual: usize,
    },
}

impl Debug for ChannelErrors {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            ChannelErrors::UnalignedPointer(expected, found) => {
                write!(f, "Channel pointer {expected} is not aligned to {found}")
            }
            ChannelErrors::UnevenLength(length, size_of_1) => {
                write!(
                    f,
                    "Size of {size_of_1} cannot evenly divide length {length}"
                )
            }
            ChannelErrors::DifferentType(expected, found) => {
                write!(f, "Different type id {:?} from expected {:?}. This indicates you are converting a channel
             to a type it wasn't instantiated with", expected, found)
            }
            ChannelErrors::BufferTooSmall { expected, actual } => {
                write!(
                    f,
                    "Buffer too small, expected at least {expected} but got {actual}"
                )
            }
        }
    }
}

/// Encapsulates an image channel
///
/// A channel can be thought as a bag of bits, and has the same semantics
/// as a `Vec<T>`, but you can reinterpret the bits in different kind of ways
///
/// Most of the operations in the channel work by calling
/// `reinterpret` methods, both as reference and as mutable.
#[derive(Clone, Eq)]
pub struct Channel {
    // the storage, `length` bytes of it are in use
    blocks: Vec<Block>,
    length: usize,
    // type id for which the channel was created with
    type_id: TypeId,
}

/// The unit of allocation, it gives every channel an alignment of [`MIN_ALIGNMENT`]
#[derive(Copy, Clone, Eq, PartialEq)]
#[repr(C, align(64))]
struct Block([u8; MIN_ALIGNMENT]);

const _: () = assert!(size_of::<Block>() == MIN_ALIGNMENT && align_of::<Block>() == MIN_ALIGNMENT);

// SAFETY: a byte array with size == alignment, so there is no padding and every
// bit pattern is valid
unsafe impl Zeroable for Block {}
unsafe impl Pod for Block {}

impl PartialEq for Channel {
    fn eq(&self, other: &Self) -> bool {
        self.type_id == other.type_id && self.as_bytes() == other.as_bytes()
    }
}

impl Debug for Channel {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        writeln!(f, "raw_bytes: {:?}", self.as_bytes())
    }
}

impl Channel {
    /// Return the number of elements the
    /// channel can store without reallocating
    ///
    /// It returns the number of raw bytes, not respecting
    /// type stored
    pub fn capacity(&self) -> usize {
        self.blocks.len() * MIN_ALIGNMENT
    }
    /// The bytes stored in the channel, in native endian
    pub fn as_bytes(&self) -> &[u8] {
        &bytemuck::cast_slice(&self.blocks)[..self.length]
    }
    /// Mutable access to the bytes stored in the channel, in native endian
    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut bytemuck::cast_slice_mut(&mut self.blocks)[..self.length]
    }
    /// Return the length of the underlying array
    ///
    /// This returns the raw length, i.e the length
    /// if the array was viewed as a series of one byte representations
    ///
    ///
    /// Meaning if the pointer stored 10 u32's, the length would be 40
    /// since that is `10*4`, the 4 is because `core::mem::size_of::<u32>()` == 4.
    ///
    pub const fn len(&self) -> usize {
        self.length
    }
    /// Return true whether this channel length is zero
    ///
    /// # Example
    /// ```
    /// use zune_image::channel::Channel;
    /// let c = Channel::new::<u8>();
    ///assert!(c.is_empty());
    /// ```
    pub const fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Create a new channel
    ///
    ///
    /// This stores a single plane for an image
    pub fn new<T: 'static + Pod>() -> Channel {
        Self::new_with_capacity::<T>(10)
    }
    /// Create a new channel with the specified length and capacity
    ///
    /// The array is initialized to zero
    ///
    /// # Arguments
    ///  - length: The length of the new channel
    pub fn new_with_length<T: 'static + Pod>(length: usize) -> Channel {
        let mut channel = Channel::new_with_capacity::<T>(length);
        channel.length = length;

        channel
    }
    /// Create a new channel with the specified length and capacity
    ///
    /// and type
    ///
    /// # Arguments
    ///  - length: The new lenghth of the array
    ///  - type_id: The type id of the type this is supposed to store
    ///
    pub fn new_with_length_and_type(length: usize, type_id: TypeId) -> Channel {
        let mut channel = Channel::new_with_capacity_and_type(length, type_id);
        channel.length = length;

        channel
    }

    /// Create a new channel that can store items
    /// of a certain bit type
    ///
    /// # Arguments
    ///
    /// * `length`: The length of the new channel
    /// * `depth`:
    ///
    /// returns: Channel
    ///
    /// # Examples
    ///
    /// ```
    /// use zune_core::bit_depth::BitType;
    /// use zune_image::channel::Channel;
    /// let channel = Channel::new_with_bit_type(0,BitType::U8);
    /// ```
    pub fn new_with_bit_type(length: usize, depth: BitType) -> Channel {
        let t_r = match depth {
            BitType::U8 => TypeId::of::<u8>(),
            BitType::U16 => TypeId::of::<u16>(),
            BitType::F32 => TypeId::of::<f32>(),
            _ => unimplemented!("Bit-depth :{:?}", depth),
        };

        Self::new_with_length_and_type(length, t_r)
    }

    /// Return the type id which gives the representation of the bytes
    /// in the image
    ///
    /// This allows some sort of dynamic type checking
    ///
    /// # Example
    /// ```
    /// use core::any::{Any, TypeId};
    /// use zune_image::channel::Channel;
    /// let channel = Channel::new::<u8>();
    ///
    /// assert_eq!(channel.type_id(),TypeId::of::<u8>());
    /// ```
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }
    /// Create a new channel with the specified capacity
    /// and zero length
    ///
    /// # Example
    /// ```
    /// use zune_image::channel::Channel;
    /// let channel = Channel::new_with_capacity::<u16>(100);    
    /// assert!(channel.is_empty());
    /// ```
    pub fn new_with_capacity<T: 'static + Pod>(capacity: usize) -> Channel {
        Self::new_with_capacity_and_type(capacity, TypeId::of::<T>())
    }

    /// Create a new channel with a specified
    /// capacity and type
    ///
    /// # Arguments
    ///
    /// * `capacity`: The capacity of the new channel
    /// * `type_id`:  The type the channel will be storing
    ///
    /// returns: Channel
    ///
    pub(crate) fn new_with_capacity_and_type(
        capacity: usize, type_id: TypeId,
    ) -> Channel {
        Self {
            blocks: bytemuck::zeroed_vec(capacity.div_ceil(MIN_ALIGNMENT)),
            length: 0,
            type_id,
        }
    }

    ///  
    ///
    /// # Arguments
    ///
    /// * `length`: The length of the items to create
    /// * `elm`:  The element to fill it with
    ///
    /// returns: Channel
    ///
    /// # Examples
    ///
    /// ```
    /// use zune_image::channel::Channel;
    /// let chan = Channel::from_elm(100,90_u16);
    /// assert_eq!(chan.reinterpret_as::<u16>().unwrap(),&[90;100]);
    /// ```
    pub fn from_elm<T>(length: usize, elm: T) -> Channel
    where
        T: Clone + Copy + 'static + Pod,
    {
        // new currently zeroes memory
        let mut new_chan = Channel::new_with_length::<T>(length * size_of::<T>());

        new_chan.fill(elm).unwrap();

        new_chan
    }
    /// Extend this channel with items from data
    ///
    ///
    pub fn extend<T: 'static + Pod>(&mut self, data: &[T]) {
        assert_eq!(
            TypeId::of::<T>(),
            self.type_id,
            "Type Id's do not match, trying to extend the channel
       with a type it wasn't created with"
        );
        self.extend_bytes(bytemuck::cast_slice(data));
    }
    fn extend_bytes(&mut self, data: &[u8]) {
        let start = self.length;
        let end = start.checked_add(data.len()).expect("Channel length overflowed usize");
        if end > self.capacity() {
            // Vec grows by doubling
            self.blocks.resize(end.div_ceil(MIN_ALIGNMENT), Block::zeroed());
        }
        self.length = end;
        self.as_bytes_mut()[start..].copy_from_slice(data);
    }

    /// Reinterpret the channel as being composed of the following type
    ///
    /// The length of the new slice is defined
    /// as size of T over the length of the stored items in the pointer
    pub fn reinterpret_as<T: 'static + Pod>(&self) -> Result<&[T], ChannelErrors> {
        // check if the alignment is correct
        // plus we can evenly divide this
        self.confirm_suspicions::<T>()?;

        Ok(bytemuck::cast_slice(self.as_bytes()))
    }

    /// Reinterpret a slice of `&[u8]` into another type
    pub fn reinterpret_as_mut<T: 'static + Pod>(&mut self) -> Result<&mut [T], ChannelErrors> {
        // Get size of pointer
        // check if the alignment is correct + size evenly divides
        self.confirm_suspicions::<T>()?;

        Ok(bytemuck::cast_slice_mut(self.as_bytes_mut()))
    }

    /// Push a single element to the channel.
    ///
    /// unlike `Vec::push()`, you can push arbitrary types of items
    /// and the data type will be reinterpreted as it's byte representation
    /// and raw byte representations will be copied to the channel.
    ///
    /// # Example
    /// ```
    /// use core::mem::size_of;
    /// use zune_image::channel::Channel;
    /// let mut channel = Channel::new::<u8>();
    /// // push a u8
    /// channel.push::<u8>(123);
    /// // then u16
    /// channel.push::<u16>(12553);
    ///
    /// let len = size_of::<u8>()+size_of::<u16>();
    /// // assert that length matches
    /// assert_eq!(channel.len(),len);
    /// ```
    pub fn push<T: 'static + Pod>(&mut self, elm: T) {
        self.extend_bytes(bytemuck::bytes_of(&elm));
    }

    /// Fill the channel with a specific element
    ///
    /// # Arguments
    ///
    /// * `element`:  The element to fill the channel
    ///
    /// returns: Result<(), ChannelErrors>
    ///
    /// # Examples
    ///
    /// ```
    /// use zune_image::channel::Channel;
    /// let mut channel = Channel::new_with_length::<u16>(100);
    /// channel.fill(100_u16).unwrap();
    /// assert_eq!(channel.reinterpret_as::<u16>().unwrap(),&[100;50]);
    /// ```
    pub fn fill<T>(&mut self, element: T) -> Result<(), ChannelErrors>
    where
        T: Clone + Copy + 'static + Pod,
    {
        // reinterpret to be type T
        let array = self.reinterpret_as_mut()?;
        // Then fill elements
        array.fill(element);

        Ok(())
    }
    /// Confirm that data is aligned and
    ///
    /// the type T can evenly divide length
    fn confirm_suspicions<T: 'static>(&self) -> Result<(), ChannelErrors> {
        // confirm we can evenly divide length
        if !self.length.is_multiple_of(size_of::<T>()) {
            return Err(ChannelErrors::UnevenLength(self.length, size_of::<T>()));
        }
        let converted_type_id = TypeId::of::<T>();

        if converted_type_id != self.type_id {
            return Err(ChannelErrors::DifferentType(
                self.type_id,
                converted_type_id,
            ));
        }

        Ok(())
    }
}

#[allow(unused_imports)]
mod tests {
    use crate::channel::Channel;

    /// check that we cant convert from a type we made
    #[test]
    fn test_wrong_interpretation() {
        let ch = Channel::new::<u8>();
        assert!(ch.reinterpret_as::<u16>().is_err());
    }

    // test that we return for interpretations that match
    #[test]
    fn test_correct_interpretation() {
        let mut ch = Channel::new::<u16>();
        ch.push(70_u16);
        let expected = [70_u16];
        assert_eq!(ch.reinterpret_as::<u16>().unwrap(), expected);
    }

    /// Pushing into a channel whose capacity is too small to grow
    /// by the 3/2 factor must still make room for the element
    #[test]
    fn test_push_grows_small_capacity() {
        let mut ch = Channel::new_with_length::<u8>(1);
        ch.push(7_u8);
        ch.push(8_u8);
        assert!(ch.capacity() >= ch.len());
        assert_eq!(ch.reinterpret_as::<u8>().unwrap(), &[0, 7, 8]);

        let mut ch = Channel::new_with_capacity::<u32>(1);
        ch.push(u32::MAX);
        ch.push(1_u32);
        assert!(ch.capacity() >= ch.len());
        assert_eq!(ch.reinterpret_as::<u32>().unwrap(), &[u32::MAX, 1]);
    }

    /// Data must survive more than one reallocation
    #[test]
    fn test_extend_keeps_data_across_reallocations() {
        let mut ch = Channel::new_with_capacity::<u8>(16);
        let data: alloc::vec::Vec<u8> = (0..=255).cycle().take(1100).collect();
        ch.extend(&data[..100]);
        ch.extend(&data[100..]);
        assert!(ch.capacity() >= ch.len());
        assert_eq!(ch.reinterpret_as::<u8>().unwrap(), &data[..]);
    }

    /// Empty channels can be created, cloned and dropped
    #[test]
    fn test_empty_channel() {
        let mut ch = Channel::new_with_length::<u8>(0);
        assert!(ch.is_empty());
        let ch2 = ch.clone();
        assert_eq!(ch, ch2);
        ch.push(1_u8);
        assert_eq!(ch.reinterpret_as::<u8>().unwrap(), &[1]);
    }

    #[test]
    fn test_clone_works() {
        let mut ch = Channel::new::<u8>();
        ch.extend::<u8>(&[10; 10]);
        // test clone works
        // clone has some special things
        let ch2 = ch.clone();

        assert_eq!(ch, ch2);
    }
}
