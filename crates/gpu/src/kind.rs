//! The kinds of shape the device draws, and what one instance of each holds.
//!
//! A display list's quad is one quad instance; its stroke is a stroke part for each
//! segment of the line and of the room beneath it; its text is a glyph instance for
//! each glyph with an outline. [`Kind::spec`] is the one table of how each kind is
//! handed to the device.

use crate::color::{text_weight, Light};
use crate::outline::{BANDS, HEADER_MASK, HEADER_SHIFT};
use crate::shader::{Figure, Named};
use bytemuck::{Pod, Zeroable};

/// A kind of instance, each drawn by its own shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Quad,
    Stroke,
    Glyph,
}

/// How a kind is handed to the device.
pub(crate) struct Spec {
    pub(crate) label: &'static str,
    pub(crate) source: &'static str,
    /// The figures its shader shares with this crate.
    pub(crate) figures: &'static [Named],
    /// How an instance lies in its buffer.
    pub(crate) stride: u64,
    pub(crate) attributes: &'static [wgpu::VertexAttribute],
    /// How many read-only storage buffers this kind reads, bound in order.
    pub(crate) storage: u32,
    /// Which shader stages read those storage buffers.
    pub(crate) storage_stages: wgpu::ShaderStages,
}

impl Kind {
    pub(crate) const ALL: [Self; 3] = [Self::Quad, Self::Stroke, Self::Glyph];
    pub(crate) const COUNT: usize = Self::ALL.len();

    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn spec(self) -> Spec {
        match self {
            Self::Quad => Spec {
                label: "cadence.quad",
                source: include_str!("shaders/quad.wgsl"),
                figures: &[],
                stride: size_of::<QuadInstance>() as u64,
                attributes: &QUAD_ATTRIBUTES,
                storage: 0,
                storage_stages: wgpu::ShaderStages::NONE,
            },
            Self::Stroke => Spec {
                label: "cadence.stroke",
                source: include_str!("shaders/stroke.wgsl"),
                figures: &[
                    ("LINE", Figure::Count(Part::Line as u32)),
                    ("UNDER", Figure::Count(Part::Under as u32)),
                ],
                stride: size_of::<StrokeInstance>() as u64,
                attributes: &STROKE_ATTRIBUTES,
                storage: 2,
                storage_stages: wgpu::ShaderStages::VERTEX_FRAGMENT,
            },
            Self::Glyph => Spec {
                label: "cadence.glyph",
                source: include_str!("shaders/glyph.wgsl"),
                figures: &[
                    ("BANDS", Figure::Count(BANDS)),
                    ("HEADER_SHIFT", Figure::Count(HEADER_SHIFT)),
                    ("HEADER_MASK", Figure::Count(HEADER_MASK)),
                    ("TEXT_LUMA_R", Figure::Real(text_weight::LUMA_R)),
                    ("TEXT_LUMA_G", Figure::Real(text_weight::LUMA_G)),
                    ("TEXT_LUMA_B", Figure::Real(text_weight::LUMA_B)),
                    ("TEXT_GAMMA", Figure::Real(text_weight::GAMMA)),
                ],
                stride: size_of::<GlyphInstance>() as u64,
                attributes: &GLYPH_ATTRIBUTES,
                storage: 2,
                storage_stages: wgpu::ShaderStages::FRAGMENT,
            },
        }
    }
}

/// An instance of one kind.
pub(crate) trait Instance: Pod {
    const KIND: Kind;
}

/// A rounded rectangle, in the frame's pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct QuadInstance {
    /// Left, top, width and height.
    pub(crate) rect: [f32; 4],
    /// The fill's light at the edge it runs from, and at the edge it runs to.
    pub(crate) start: Light,
    pub(crate) finish: Light,
    pub(crate) border: Light,
    /// Each corner's radius, from the top left round to the bottom left.
    pub(crate) corners: [f32; 4],
    /// The border's width, the spacing of the hatch's lines and their width
    /// (nothing where it is not hatched), and the glow.
    pub(crate) form: [f32; 4],
    /// The way the fill runs, as a step of one: down or across.
    pub(crate) run: [f32; 2],
}

impl Instance for QuadInstance {
    const KIND: Kind = Kind::Quad;
}

const QUAD_ATTRIBUTES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Float32x4,
    2 => Float32x4,
    3 => Float32x4,
    4 => Float32x4,
    5 => Float32x4,
    6 => Float32x2,
];

/// Which part of a stroke an instance draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// A segment of the line.
    Line,
    /// The room between a segment and the floor.
    Under,
}

/// What every segment of one stroke part shares, stored once per stroke part and
/// read by index from a storage buffer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct StrokeInfo {
    pub(crate) light: Light,
    /// Half the line's width, the floor, the glow, and unused.
    pub(crate) form: [f32; 4],
    /// Where the line's first point lies in `points`, how many segments it has,
    /// which [`Part`] this is, and unused.
    pub(crate) span: [u32; 4],
}

/// One segment of a stroke's line, or of the room beneath it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct StrokeInstance {
    /// Where the segment's first point lies in `points`, its stroke part's index in
    /// `strokes`, how many neighbouring segments to weigh behind it, and how many
    /// ahead of it (wrapping around the ends where the stroke is closed).
    pub(crate) place: [u32; 4],
}

impl Instance for StrokeInstance {
    const KIND: Kind = Kind::Stroke;
}

const STROKE_ATTRIBUTES: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![
    0 => Uint32x4,
];

/// One glyph, placed in the frame's pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct GlyphInstance {
    /// Where its origin falls.
    pub(crate) origin: [f32; 2],
    /// Where one em to the right of the origin lies from it, and one em above.
    pub(crate) across: [f32; 2],
    pub(crate) up: [f32; 2],
    /// Its outline's bounds in ems: left, bottom, right and top.
    pub(crate) rect: [f32; 4],
    pub(crate) light: Light,
    /// Where its bands start.
    pub(crate) bands: u32,
    pub(crate) glow: f32,
}

impl Instance for GlyphInstance {
    const KIND: Kind = Kind::Glyph;
}

const GLYPH_ATTRIBUTES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    0 => Float32x2,
    1 => Float32x2,
    2 => Float32x2,
    3 => Float32x4,
    4 => Float32x4,
    5 => Uint32,
    6 => Float32,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_place_and_its_attributes_fill_its_stride() {
        for (at, kind) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(kind.index(), at);
            let spec = kind.spec();
            let filled: u64 = spec.attributes.iter().map(|each| each.format.size()).sum();
            assert_eq!(filled, spec.stride, "{}", spec.label);
        }
    }
}
