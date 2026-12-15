//! Signal math for Cadence: oscillators, filters, envelopes, delays, gain and
//! pan laws, saturation, dynamics, meters, smoothing and interpolation, and
//! tempo as far as a kernel that keeps time with the song needs it.
//!
//! The same functions answer for the audio thread and for anything that draws
//! a response curve, so sound and picture cannot disagree: a curve is worked out
//! from the coefficients a kernel runs on, or is the kernel's own output narrowed
//! for the picture. The real-time
//! kernels allocate nothing once constructed. The crate depends on nothing:
//! each kernel's settings and modes are defined beside it, and [`bounds`] holds
//! the range each setting is held to.
//!
//! The audio thread runs this crate, so nothing in it stops the program: a value
//! that cannot be used is held to one that can, or handed back as an error.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::indexing_slicing
    )
)]

/// Declares a closed set of modes and lists its members in order.
macro_rules! modes {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$variant_meta:meta])* $variant:ident ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        $vis enum $name {
            $( $(#[$variant_meta])* $variant, )+
        }

        impl $name {
            /// Every member, in declaration order.
            pub const ALL: [Self; [$(Self::$variant),+].len()] = [$(Self::$variant),+];
        }
    };
}

pub mod biquad;
pub mod bounds;
pub mod buffer_edit;
pub mod chorus;
pub mod delay;
pub mod dynamics;
pub mod effect;
pub mod env;
pub mod fade;
pub mod filter;
pub mod finite;
pub mod float;
pub mod gain;
pub mod high_cut;
pub mod interp;
pub mod level;
pub mod lofi;
pub mod meter;
pub mod noise;
pub mod osc;
pub mod peaks;
pub mod pitch;
pub mod rate;
pub mod resample;
pub mod resonator;
pub mod reverb;
pub mod sampler_voice;
pub mod saturate;
pub mod slice;
pub mod smooth;
pub mod taper;
pub mod tempo;

#[cfg(test)]
mod contract_tests;
