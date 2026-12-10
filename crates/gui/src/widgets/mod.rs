//! Reusable, zero-hardcoded-RGBA immediate-mode layout and studio GPU widget library.

pub(crate) mod layout_stack;
pub(crate) mod param_pill_strip;
pub(crate) mod primitives;
pub(crate) mod radial_halo;
pub(crate) mod rotary_dial;
pub(crate) mod studio;

pub use layout_stack::{
    compute_grouped_scroll_y, draw_vertical_scrollbar, layout_grouped_rows,
    layout_grouped_rows_custom, layout_grouped_rows_custom_with_scroll,
    layout_grouped_rows_with_scroll, CardShell, Dock, GroupedListItem, GroupedListLayout, HStack,
    ShedRule, SheddingRow, VStack,
};
pub use param_pill_strip::{
    compact_dial_center_value, draw_param_pill_strip, draw_pod_control_grid,
    param_knob_grid_height, param_knob_min_col_width, param_pill_strip_height, pill_scroll_window,
    pod_control_grid_metrics, PodGridMetrics,
};
pub use radial_halo::{
    compute_radial_layout, draw_marking_ray_overlay, draw_radial_halo, radial_sector_for_ray,
    RadialBloomAnim, RadialLayout, MARKING_RAY_DEADZONE_PX,
};
pub use rotary_dial::{
    draw_rotary_dial, rotary_arc_point, sample_rotary_arc, RotaryDialSpec, ROTARY_ARC_START_RAD,
    ROTARY_ARC_SWEEP_RAD,
};
pub use studio::{
    draw_phase_correlation_bar, find_rising_zero_crossing, GrMeter, MeterOrientation, Oscilloscope,
    StereoMeter,
};
