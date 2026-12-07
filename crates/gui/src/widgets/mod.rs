//! Reusable, zero-hardcoded-RGBA immediate-mode layout and studio GPU widget library.

pub mod layout_stack;
pub mod primitives;
pub mod studio;

pub use layout_stack::{CardShell, Dock, HStack, ShedRule, SheddingRow, VStack};
pub use studio::{
    draw_phase_correlation_bar, find_rising_zero_crossing, GrMeter, MeterOrientation, Oscilloscope,
    StereoMeter,
};
