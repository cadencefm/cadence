//! Shader modules, each made from its sources after the figures it shares with this
//! crate, so a figure both sides use is written once, here in Rust.

use std::fmt::Write;

/// A figure a shader reads as a constant.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Figure {
    Count(u32),
    Real(f32),
}

/// A named figure.
pub(crate) type Named = (&'static str, Figure);

/// What every shape's shader shares.
pub(crate) const SHAPE: &str = include_str!("shaders/shape.wgsl");
/// The corners of a shape's box, as two triangles.
pub(crate) const SHAPE_CORNERS: u32 = 6;
/// What every pass over the whole target shares.
pub(crate) const SCREEN: &str = include_str!("shaders/screen.wgsl");
/// The corners of the one triangle [`SCREEN`] covers the whole target with.
pub(crate) const SCREEN_CORNERS: u32 = 3;

/// A module from its figures and its sources, in order.
pub(crate) fn module(
    device: &wgpu::Device,
    label: &'static str,
    figures: &[Named],
    sources: &[&str],
) -> wgpu::ShaderModule {
    let mut source = String::new();
    for (name, figure) in figures {
        // Writing to a string cannot fail.
        let _ = match figure {
            Figure::Count(count) => writeln!(source, "const {name}: u32 = {count}u;"),
            Figure::Real(real) => writeln!(source, "const {name}: f32 = {real:?};"),
        };
    }
    for part in sources {
        source.push_str(part);
        source.push('\n');
    }
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}
