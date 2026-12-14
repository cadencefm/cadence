//! Signal math for Cadence: oscillators, filters, envelopes, delays, gain and
//! pan laws, saturation, dynamics, meters, interpolation and quantisation.
//!
//! The same functions answer for the audio thread and for anything that draws
//! a response curve, so sound and picture cannot disagree. The real-time
//! kernels allocate nothing once constructed. The crate depends on nothing:
//! each kernel's settings and modes are defined beside it, and [`bounds`] holds
//! the range each setting is held to.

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
pub mod chorus;
pub mod delay;
pub mod dynamics;
pub mod effect;
pub mod env;
pub mod filter;
pub mod gain;
pub mod lofi;
pub mod math;
pub mod meter;
pub mod noise;
pub mod osc;
pub mod resample;
pub mod resonator;
pub mod reverb;
pub mod sampler_voice;
pub mod saturate;
pub mod slice;

#[cfg(test)]
mod contract_tests;
