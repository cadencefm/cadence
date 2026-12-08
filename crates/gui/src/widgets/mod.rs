//! Reusable, zero-hardcoded-RGBA immediate-mode layout and studio GPU widget library.

pub mod layout_stack;
pub mod primitives;
pub mod radial_halo;
pub mod studio;

pub use layout_stack::{CardShell, Dock, HStack, ShedRule, SheddingRow, VStack};
pub use radial_halo::{
    compute_radial_layout, draw_marking_ray_overlay, draw_radial_halo, radial_sector_for_ray,
    RadialBloomAnim, RadialLayout, MARKING_RAY_DEADZONE_PX,
};
pub use studio::{
    draw_phase_correlation_bar, find_rising_zero_crossing, GrMeter, MeterOrientation, Oscilloscope,
    StereoMeter,
};
