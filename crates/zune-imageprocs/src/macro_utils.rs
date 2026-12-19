#[doc(hidden)]
#[macro_export]
macro_rules! simd_fn {
    (
        $(#[$meta:meta])*
        fn $name:ident $(<$($gen:tt)*>)? (
            $($arg:ident : $argty:ty),* $(,)?
        ) $body:block
    ) => {
        $(#[$meta])*
       pub (crate) fn $name $(<$($gen)*>)? (
            $($arg : $argty),*
        ) {
            #[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2"))]
            {
                if x86_feature!("avx2") {
                    #[target_feature(enable = "avx2")]
                    fn inner $(<$($gen)*>)? (
                        $($arg : $argty),*
                    ) {
                        $body
                    }

                    return unsafe {
                        inner($($arg),*)
                    };
                }
            }

            #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
            {
                if aarch64_feature!("neon") {
                    #[target_feature(enable = "neon")]
                    fn inner $(<$($gen)*>)? (
                        $($arg : $argty),*
                    ) {
                        $body
                    }

                    return unsafe {
                        inner($($arg),*)
                    };
                }
            }

            #[inline(always)]
            fn fallback $(<$($gen)*>)? (
                $($arg : $argty),*
            ) {
                $body
            }

            fallback($($arg),*)
        }
    };
}

/// Run `$body` with `$T` as the type of the samples of `$depth`, a
/// [`BitType`](zune_core::bit_depth::BitType). For operations that do the same
/// for every depth.
///
/// Returns an error from the surrounding function if there is no such type,
/// `$name` is the operation in its message.
macro_rules! for_depth {
    ($depth:expr, $name:expr, $T:ident => $body:expr) => {
        match $depth {
            zune_core::bit_depth::BitType::U8 => {
                type $T = u8;
                $body
            }
            zune_core::bit_depth::BitType::U16 => {
                type $T = u16;
                $body
            }
            zune_core::bit_depth::BitType::F32 => {
                type $T = f32;
                $body
            }
            d => {
                return Err(zune_image::errors::ImageErrors::ImageOperationNotImplemented(
                    $name, d,
                ))
            }
        }
    };
}
pub(crate) use for_depth;
