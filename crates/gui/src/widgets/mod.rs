//! Reusable, zero-hardcoded-RGBA GPU widget library composed across all workspace surfaces.

pub mod chrome_bar;
pub mod jam_hud;
pub mod primitives;
pub mod radial_halo;
pub mod sheet;
pub mod sheet_preview;
pub mod studio;

pub use studio::{GrMeter, MeterOrientation, Oscilloscope, StereoMeter};
