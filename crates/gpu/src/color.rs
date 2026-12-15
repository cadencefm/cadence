//! The one conversion of a colour into light.
//!
//! A display list's colours are sRGB with straight alpha, as a theme writes them.
//! Everything this crate blends is light: linear red, green and blue, premultiplied
//! by how much of what is beneath it the colour hides. [`Light::of`] is the only place
//! a colour becomes light, and the output shader is the only place light becomes
//! sRGB bytes again, reading the transfer's figures from [`srgb`].

use bytemuck::{Pod, Zeroable};
use cadence_scene::display::Color;

/// The sRGB transfer between light and the values a palette writes (IEC 61966-2-1).
pub(crate) mod srgb {
    /// An encoded value at or under this is light on the straight line from black.
    pub const ENCODED_KNEE: f32 = 0.040_45;
    /// Light at or under this is encoded on the straight line from black: the knee,
    /// as light.
    pub const LINEAR_KNEE: f32 = 0.003_130_8;
    /// How steeply the straight line rises: encoded value per unit of light.
    pub const SLOPE: f32 = 12.92;
    /// The power of the curve above the knee.
    pub const GAMMA: f32 = 2.4;
    /// How far the curve above the knee is lifted, as an encoded value.
    pub const OFFSET: f32 = 0.055;
}

/// Light: linear red, green and blue, premultiplied by how much it hides of what is
/// beneath, and that share.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct Light([f32; 4]);

impl Light {
    /// Gives no light and hides nothing.
    pub(crate) const NONE: Self = Self([0.0; 4]);

    /// A colour as light, or nothing where a channel is not a number. A channel is
    /// read within nothing to one, as a colour is written.
    pub(crate) fn of(color: Color) -> Option<Self> {
        let Color { r, g, b, a } = color;
        if ![r, g, b, a].iter().all(|channel| channel.is_finite()) {
            return None;
        }
        let share = a.clamp(0.0, 1.0);
        Some(Self([
            linear(r) * share,
            linear(g) * share,
            linear(b) * share,
            share,
        ]))
    }
}

/// An encoded value as light.
fn linear(encoded: f32) -> f32 {
    let encoded = encoded.clamp(0.0, 1.0);
    if encoded <= srgb::ENCODED_KNEE {
        encoded / srgb::SLOPE
    } else {
        ((encoded + srgb::OFFSET) / (1.0 + srgb::OFFSET)).powf(srgb::GAMMA)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_and_white_are_no_light_and_all_of_it_and_a_colour_is_premultiplied() {
        let white = Light::of(Color::rgb(255, 255, 255)).map(|light| light.0);
        assert_eq!(white, Some([1.0; 4]));
        let clear = Light::of(Color::rgba(255, 255, 255, 0)).map(|light| light.0);
        assert_eq!(clear, Some([0.0; 4]));
        let Some(Light(half)) = Light::of(Color::rgb(255, 0, 0).faded(0.5)) else {
            panic!("a red is light");
        };
        assert_eq!(half, [0.5, 0.0, 0.0, 0.5]);
    }

    #[test]
    fn the_straight_line_and_the_curve_meet_at_the_knee() {
        let below = linear(srgb::ENCODED_KNEE);
        let above = ((srgb::ENCODED_KNEE + srgb::OFFSET) / (1.0 + srgb::OFFSET)).powf(srgb::GAMMA);
        assert!((below - above).abs() < 1e-6, "{below} against {above}");
        assert!((below - srgb::LINEAR_KNEE).abs() < 1e-6);
    }

    #[test]
    fn mid_grey_is_a_fifth_of_the_light_of_white() {
        let grey = linear(128.0 / 255.0);
        assert!((grey - 0.215_861).abs() < 1e-5, "{grey}");
    }

    #[test]
    fn a_colour_with_a_channel_that_is_not_a_number_is_no_light() {
        let mut color = Color::rgb(10, 20, 30);
        color.g = f32::NAN;
        assert_eq!(Light::of(color), None);
        color.g = 0.5;
        color.a = f32::INFINITY;
        assert_eq!(Light::of(color), None);
    }
}
