//! The colours the screen is drawn in.
//!
//! Every colour is a named token of a [`Theme`], and this module is the only place a
//! colour is written or blended: a painter names a token, or asks the theme for what
//! it derives, such as an item's fill. Surfaces follow the design system's five levels
//! of elevation, each lighter than the one beneath it in every theme: the recessed
//! well beneath and between the tiles, a tile's body, what is raised on it, a control,
//! and what floats over everything. Structure stays neutral; colour is kept for
//! musical meaning, what has focus, and health. Every ink reads at 4.5 to 1 or more
//! on every surface and fill text is set on.

use crate::display::Color;
use cadence_view::frame::ThemeName;

/// A colour from the six hexadecimal digits a palette writes.
const fn hex(rgb: u32) -> Color {
    Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// A colour from its hexadecimal digits, covering `share` of what is beneath it.
const fn tint(rgb: u32, share: f32) -> Color {
    let opaque = hex(rgb);
    Color { a: share, ..opaque }
}

/// The five levels of elevation, from the bottom up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surfaces {
    /// Level 0: beneath and between the tiles, and the wells a canvas is drawn in.
    pub recessed: Color,
    /// Level 1: a tile's body and the rails docked in it.
    pub canvas: Color,
    /// Level 2: the studio's bars and a tile's header.
    pub header: Color,
    /// Level 2: a card resting on a tile.
    pub card: Color,
    /// Level 3: a control at rest: a pill, a dial's cap.
    pub control: Color,
    /// Level 4: what floats over everything: a sheet, a radial, a popover.
    pub glass: Color,
    /// What dims the rest while an overlay is open.
    pub scrim: Color,
    /// Behind what is selected.
    pub selection: Color,
}

/// Lines that give structure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Borders {
    pub hairline: Color,
    pub subtle: Color,
    /// What nothing sounds in is hatched with: a silence, the time past the song's
    /// end. Quiet enough that muted text reads over it.
    pub hatch: Color,
    /// The rim of what has focus or is selected.
    pub focus: Color,
    /// A timeline's line at each bar.
    pub bar: Color,
    /// A timeline's line at each beat.
    pub beat: Color,
    /// A timeline's line at each step.
    pub step: Color,
}

/// What text is set in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inks {
    pub primary: Color,
    pub secondary: Color,
    pub muted: Color,
    /// On an accent.
    pub inverted: Color,
}

/// Colour that carries meaning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accents {
    /// What has focus, and what is on.
    pub focus: Color,
    pub playhead: Color,
    pub edit: Color,
    /// A fault, or what destroys.
    pub alert: Color,
    pub modulation: Color,
}

/// A level meter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meters {
    /// At the bottom of the scale.
    pub floor: Color,
    /// At the top of the scale.
    pub top: Color,
    /// Past the top.
    pub over: Color,
    /// Where there is no level.
    pub track: Color,
}

/// How much of what is beneath a tinted shape covers, where the polarities need
/// different amounts to read alike.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Alphas {
    /// An item's body, tinted with its lane's colour.
    clip: f32,
    /// A selected item's body.
    clip_selected: f32,
    /// A scroll's thumb, in muted ink.
    thumb: f32,
}

/// How much what glows blooms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glows {
    pub playhead: f32,
    pub focus: f32,
}

/// Every colour the screen is drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub surface: Surfaces,
    pub border: Borders,
    pub ink: Inks,
    pub accent: Accents,
    pub meter: Meters,
    /// The colours lanes are told apart by, taken in turn.
    pub lanes: [Color; 8],
    alpha: Alphas,
    pub glow: Glows,
}

impl Theme {
    /// Slate and phosphor, for a dark room.
    pub const CADENCE_DARK: Self = Self {
        surface: Surfaces {
            recessed: hex(0x090D16),
            canvas: hex(0x0C111B),
            header: hex(0x101723),
            card: hex(0x121925),
            control: hex(0x182131),
            glass: hex(0x1C2638),
            scrim: tint(0x05080F, 0.40),
            selection: hex(0x1B2B3F),
        },
        border: Borders {
            hairline: hex(0x263244),
            subtle: hex(0x1A2434),
            hatch: tint(0x324259, 0.30),
            focus: hex(0x68DBCD),
            bar: hex(0x324259),
            beat: hex(0x1D283A),
            step: hex(0x141C2B),
        },
        ink: Inks {
            primary: hex(0xE2EAF2),
            secondary: hex(0xA6B6C9),
            muted: hex(0x8392A4),
            inverted: hex(0x0B101A),
        },
        accent: Accents {
            focus: hex(0x68DBCD),
            playhead: hex(0x8ADB94),
            edit: hex(0xFFB347),
            alert: hex(0xF78D89),
            modulation: hex(0xBCA3F4),
        },
        meter: Meters {
            floor: hex(0x8ADB94),
            top: hex(0xF3C068),
            over: hex(0xF78D89),
            track: hex(0x0B1019),
        },
        lanes: [
            hex(0x68DBCD),
            hex(0x56B6E2),
            hex(0xF3C068),
            hex(0xBCA3F4),
            hex(0x8ADB94),
            hex(0xF78D89),
            hex(0x7FA8F7),
            hex(0xE6A3D7),
        ],
        alpha: Alphas {
            clip: 0.12,
            clip_selected: 0.22,
            thumb: 0.55,
        },
        glow: Glows {
            playhead: 0.72,
            focus: 0.25,
        },
    };

    /// Ink-blue surfaces and neon signal, for a darker room.
    pub const MIDNIGHT_NEON: Self = Self {
        surface: Surfaces {
            recessed: hex(0x05060C),
            canvas: hex(0x070810),
            header: hex(0x0B0D1A),
            card: hex(0x0E1020),
            control: hex(0x12152C),
            glass: hex(0x161A34),
            scrim: tint(0x020308, 0.78),
            selection: hex(0x1E1B3A),
        },
        border: Borders {
            hairline: hex(0x2B2748),
            subtle: hex(0x1B1A33),
            hatch: tint(0x3B3363, 0.25),
            focus: hex(0x3DF5E6),
            bar: hex(0x3B3363),
            beat: hex(0x222040),
            step: hex(0x141428),
        },
        ink: Inks {
            primary: hex(0xF0F4FF),
            secondary: hex(0xB4B8DC),
            muted: hex(0x7E84A9),
            inverted: hex(0x070810),
        },
        accent: Accents {
            focus: hex(0x3DF5E6),
            playhead: hex(0x5CFFA0),
            edit: hex(0xFFAE2B),
            alert: hex(0xFF5577),
            modulation: hex(0xFF5CE1),
        },
        meter: Meters {
            floor: hex(0x5CFFA0),
            top: hex(0xFFD154),
            over: hex(0xFF5577),
            track: hex(0x080914),
        },
        lanes: [
            hex(0x3DF5E6),
            hex(0xFF5CE1),
            hex(0xFFD154),
            hex(0x47A8FF),
            hex(0x5CFFA0),
            hex(0xFF5577),
            hex(0xA47CFF),
            hex(0xFF934F),
        ],
        alpha: Alphas {
            clip: 0.12,
            clip_selected: 0.20,
            thumb: 0.55,
        },
        glow: Glows {
            playhead: 0.85,
            focus: 0.25,
        },
    };

    /// Daylight studio: slate type on pale surfaces.
    pub const STUDIO_LIGHT: Self = Self {
        surface: Surfaces {
            recessed: hex(0xE1E5EC),
            canvas: hex(0xECEEF2),
            header: hex(0xF3F5F8),
            card: hex(0xF7F8FA),
            control: hex(0xFDFDFE),
            glass: hex(0xFFFFFF),
            scrim: tint(0x161D29, 0.18),
            selection: hex(0xD2E6E9),
        },
        border: Borders {
            hairline: hex(0xBFC8D6),
            subtle: hex(0xD2D8E2),
            hatch: tint(0xAAB5C7, 0.18),
            focus: hex(0x0D8276),
            bar: hex(0xAAB5C7),
            beat: hex(0xC6CFD9),
            step: hex(0xD9DFE8),
        },
        ink: Inks {
            primary: hex(0x182230),
            secondary: hex(0x415064),
            muted: hex(0x5A6678),
            inverted: hex(0xFAFBFD),
        },
        accent: Accents {
            focus: hex(0x0D8276),
            playhead: hex(0x1F8A4C),
            edit: hex(0xC96200),
            alert: hex(0xC9363D),
            modulation: hex(0x7B42BC),
        },
        meter: Meters {
            floor: hex(0x1F8A4C),
            top: hex(0xC97A0C),
            over: hex(0xC9363D),
            track: hex(0xD5DCE6),
        },
        lanes: [
            hex(0x0E8B7E),
            hex(0x1D6FB8),
            hex(0xB86A08),
            hex(0x7B42BC),
            hex(0x1F8A4C),
            hex(0xC9363D),
            hex(0x3B5EC4),
            hex(0xA63D85),
        ],
        alpha: Alphas {
            clip: 0.22,
            clip_selected: 0.36,
            thumb: 0.50,
        },
        glow: Glows {
            playhead: 0.28,
            focus: 0.10,
        },
    };

    /// The theme a frame names.
    pub const fn named(name: ThemeName) -> &'static Self {
        match name {
            ThemeName::CadenceDark => &Self::CADENCE_DARK,
            ThemeName::MidnightNeon => &Self::MIDNIGHT_NEON,
            ThemeName::StudioLight => &Self::STUDIO_LIGHT,
        }
    }

    /// The colour of a lane counted `number` in turn, round the palette as often as
    /// it takes.
    pub const fn lane(&self, number: u64) -> Color {
        self.lanes[(number % self.lanes.len() as u64) as usize]
    }

    /// An item's body on a lane counted `number` in turn: the lane's colour over what
    /// lies beneath, stronger where the item is selected.
    pub const fn clip(&self, number: u64, selected: bool) -> Color {
        let share = if selected {
            self.alpha.clip_selected
        } else {
            self.alpha.clip
        };
        faded(self.lane(number), share)
    }

    /// A scroll's thumb.
    pub const fn thumb(&self) -> Color {
        faded(self.ink.muted, self.alpha.thumb)
    }
}

/// `color` covering `share` of what is beneath it.
const fn faded(color: Color, share: f32) -> Color {
    Color {
        a: color.a * share,
        ..color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEMES: [Theme; 3] = [
        Theme::CADENCE_DARK,
        Theme::MIDNIGHT_NEON,
        Theme::STUDIO_LIGHT,
    ];

    /// One sRGB channel as linear light (IEC 61966-2-1).
    fn linear(channel: f32) -> f32 {
        let channel = channel.clamp(0.0, 1.0);
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }

    /// Linear light encoded back as an sRGB channel.
    fn encoded(light: f32) -> f32 {
        let light = light.clamp(0.0, 1.0);
        if light <= 0.003_130_8 {
            light * 12.92
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        }
    }

    /// How much light a colour gives, as WCAG measures it.
    fn luminance(color: Color) -> f32 {
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    /// `top` laid over an opaque `under` in linear light, as the renderer blends it.
    fn over(top: Color, under: Color) -> Color {
        let share = top.a.clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| encoded(linear(a) * share + linear(b) * (1.0 - share));
        Color {
            r: mix(top.r, under.r),
            g: mix(top.g, under.g),
            b: mix(top.b, under.b),
            a: 1.0,
        }
    }

    /// The WCAG contrast ratio between two opaque colours.
    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn each_level_of_elevation_is_lighter_than_the_one_beneath_it_in_every_theme() {
        for theme in THEMES {
            let surface = theme.surface;
            for raised in [surface.header, surface.card] {
                let ramp = [
                    surface.recessed,
                    surface.canvas,
                    raised,
                    surface.control,
                    surface.glass,
                ];
                let steps: Vec<f32> = ramp.iter().map(|&color| luminance(color)).collect();
                let lighter = steps.windows(2).all(|pair| pair[0] < pair[1]);
                assert!(lighter, "{steps:?}");
            }
        }
    }

    fn reads(text: Color, under: Color) {
        let ratio = contrast(text, under);
        assert!(ratio >= 4.5, "{text:?} on {under:?}: {ratio}");
    }

    #[test]
    fn text_reads_at_four_and_a_half_to_one_or_more_on_everything_it_is_set_on() {
        for theme in THEMES {
            let (surface, ink) = (theme.surface, theme.ink);
            // Any ink, on any surface, and on a hatched silence.
            let surfaces = [
                surface.recessed,
                surface.canvas,
                surface.header,
                surface.card,
                surface.control,
                surface.glass,
                surface.selection,
                over(theme.border.hatch, surface.canvas),
            ];
            for under in surfaces {
                for text in [ink.primary, ink.secondary, ink.muted] {
                    reads(text, under);
                }
            }
            // An item's name, in primary ink, on its body at rest and selected.
            for number in 0..theme.lanes.len() as u64 {
                for selected in [false, true] {
                    reads(
                        ink.primary,
                        over(theme.clip(number, selected), surface.canvas),
                    );
                }
            }
            // What is on, in inverted ink.
            reads(ink.inverted, theme.accent.focus);
        }
    }

    #[test]
    fn inks_fall_from_primary_to_muted_in_every_theme() {
        for theme in THEMES {
            let canvas = theme.surface.canvas;
            let ink = theme.ink;
            let ratios = [ink.primary, ink.secondary, ink.muted].map(|ink| contrast(ink, canvas));
            assert!(ratios[0] > ratios[1] && ratios[1] > ratios[2], "{ratios:?}");
        }
    }

    #[test]
    fn lanes_take_the_palette_in_turn_and_go_round_it() {
        let theme = Theme::CADENCE_DARK;
        assert_eq!(theme.lane(1), theme.lanes[1]);
        assert_eq!(theme.lane(9), theme.lanes[1]);
        assert_eq!(theme.lane(u64::MAX), theme.lanes[7]);
    }

    #[test]
    fn a_selected_item_is_tinted_more_strongly_than_one_at_rest_in_its_lanes_colour() {
        for theme in THEMES {
            let (rest, selected) = (theme.clip(3, false), theme.clip(3, true));
            let hue = theme.lane(3);
            assert_eq!((rest.r, rest.g, rest.b), (hue.r, hue.g, hue.b));
            assert!(0.0 < rest.a && rest.a < selected.a && selected.a < 1.0);
        }
    }

    #[test]
    fn fading_keeps_what_a_colour_already_lets_through() {
        let glass = tint(0x808080, 0.5);
        assert_eq!(faded(glass, 0.5).a, 0.25);
        assert_eq!(faded(glass, 1.0), glass);
    }

    #[test]
    fn blending_over_an_opaque_surface_mixes_in_linear_light() {
        let half = over(faded(hex(0xFFFFFF), 0.5), hex(0x000000));
        assert!((luminance(half) - 0.5).abs() < 1e-5, "{half:?}");
    }

    #[test]
    fn each_theme_is_chosen_by_its_name() {
        assert_eq!(Theme::named(ThemeName::CadenceDark), &Theme::CADENCE_DARK);
        assert_eq!(Theme::named(ThemeName::MidnightNeon), &Theme::MIDNIGHT_NEON);
        assert_eq!(Theme::named(ThemeName::StudioLight), &Theme::STUDIO_LIGHT);
    }
}
