//! Reusable, zero-hardcoded-RGBA GPU widget library composed across all workspace surfaces.

pub mod bezier_wire;
pub mod chrome_bar;
pub mod jam_hud;
pub mod node_card;
pub mod primitives;
pub mod radial_halo;
pub mod sheet;
pub mod sheet_preview;
pub mod studio;

pub use studio::{
    ControlRow, ControlRowKind, GrMeter, MeterOrientation, Oscilloscope, PlotHandle, ResponsePlot,
    ResponsePlotLayout, StereoMeter,
};
