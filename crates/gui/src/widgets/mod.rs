//! Reusable, zero-hardcoded-RGBA immediate-mode layout and studio GPU widget library.

pub(crate) mod layout_stack;
pub(crate) mod param_pill_strip;
pub(crate) mod primitives;
pub(crate) mod radial_halo;
pub(crate) mod studio;

pub use layout_stack::{
    compute_grouped_scroll_y, draw_vertical_scrollbar, layout_grouped_rows,
    layout_grouped_rows_custom, CardShell, Dock, GroupedListItem, GroupedListLayout, HStack,
    ShedRule, SheddingRow, VStack,
};
pub use param_pill_strip::{draw_param_pill_strip, param_pill_strip_height, pill_scroll_window};
pub use radial_halo::{
    compute_radial_layout, draw_marking_ray_overlay, draw_radial_halo, radial_sector_for_ray,
    RadialBloomAnim, RadialLayout, MARKING_RAY_DEADZONE_PX,
};
pub use studio::{
    draw_phase_correlation_bar, find_rising_zero_crossing, GrMeter, MeterOrientation, Oscilloscope,
    StereoMeter,
};
