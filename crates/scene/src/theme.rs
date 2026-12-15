//! The colours the screen is drawn in.
//!
//! Every colour is a named token of a [`Theme`], and this module is the only place a
//! colour is written. Surfaces follow the design system's five levels of elevation:
//! the recessed well beneath and between the tiles, a tile's body, what is raised on
//! it, a control, and what floats over everything. Structure stays neutral; colour is
//! kept for musical meaning, what has focus, and health.

use crate::display::Color;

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

/// How much of what is beneath a tinted shape covers, where the two polarities need
/// different amounts to read alike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alphas {
    /// An item's body, tinted with its lane's colour.
    pub clip: f32,
    /// A selected item's body.
    pub clip_selected: f32,
    /// The lines a silence or the time past the song's end is hatched with.
    pub hatch: f32,
    /// A scroll's thumb, in muted ink.
    pub thumb: f32,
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
    pub alpha: Alphas,
    pub glow: Glows,
}

impl Theme {
    /// Slate and phosphor, for a dark room.
    pub const DARK: Self = Self {
        surface: Surfaces {
            recessed: hex(0x090D16),
            canvas: hex(0x0C111B),
            header: hex(0x101723),
            card: hex(0x121925),
            control: hex(0x182131),
            glass: hex(0x131C2B),
            scrim: tint(0x05080F, 0.40),
            selection: hex(0x1B2B3F),
        },
        border: Borders {
            hairline: hex(0x263244),
            subtle: hex(0x1A2434),
            focus: hex(0x68DBCD),
            bar: hex(0x324259),
            beat: hex(0x1D283A),
            step: hex(0x141C2B),
        },
        ink: Inks {
            primary: hex(0xE2EAF2),
            secondary: hex(0xA6B6C9),
            muted: hex(0x6D7E94),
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
            clip: 0.18,
            clip_selected: 0.30,
            hatch: 0.35,
            thumb: 0.55,
        },
        glow: Glows {
            playhead: 0.72,
            focus: 0.25,
        },
    };

    /// Daylight studio: slate type on pale surfaces.
    pub const LIGHT: Self = Self {
        surface: Surfaces {
            recessed: hex(0xE1E5EC),
            canvas: hex(0xECEEF2),
            header: hex(0xE5E9F0),
            card: hex(0xF7F8FA),
            control: hex(0xFDFDFE),
            glass: hex(0xFAFBFD),
            scrim: tint(0x161D29, 0.18),
            selection: hex(0xD2E6E9),
        },
        border: Borders {
            hairline: hex(0xBFC8D6),
            subtle: hex(0xD2D8E2),
            focus: hex(0x0E8B7E),
            bar: hex(0xAAB5C7),
            beat: hex(0xC6CFD9),
            step: hex(0xD9DFE8),
        },
        ink: Inks {
            primary: hex(0x182230),
            secondary: hex(0x415064),
            muted: hex(0x6C7B90),
            inverted: hex(0xFAFBFD),
        },
        accent: Accents {
            focus: hex(0x0E8B7E),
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
            hatch: 0.40,
            thumb: 0.50,
        },
        glow: Glows {
            playhead: 0.28,
            focus: 0.10,
        },
    };

    /// The light theme or the dark one.
    pub const fn of(light: bool) -> &'static Self {
        if light {
            &Self::LIGHT
        } else {
            &Self::DARK
        }
    }

    /// The colour of a lane counted `number` in turn, round the palette as often as
    /// it takes.
    pub const fn lane(&self, number: u64) -> Color {
        self.lanes[(number % self.lanes.len() as u64) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How bright a colour looks, from nothing to one.
    fn luma(color: Color) -> f32 {
        0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
    }

    #[test]
    fn a_tile_stands_above_the_well_and_below_its_header_in_both_polarities() {
        for theme in [Theme::DARK, Theme::LIGHT] {
            let surface = theme.surface;
            let ramp = [
                surface.recessed,
                surface.canvas,
                surface.card,
                surface.glass,
            ];
            let steps: Vec<f32> = ramp.iter().map(|&color| luma(color)).collect();
            let lighter = steps.windows(2).all(|pair| pair[0] < pair[1]);
            assert!(lighter, "{steps:?}");
        }
    }

    #[test]
    fn text_reads_against_a_tile_in_both_polarities() {
        for theme in [Theme::DARK, Theme::LIGHT] {
            let canvas = luma(theme.surface.canvas);
            let contrast = |ink: Color| (luma(ink) - canvas).abs();
            assert!(contrast(theme.ink.primary) > contrast(theme.ink.secondary));
            assert!(contrast(theme.ink.secondary) > contrast(theme.ink.muted));
            assert!(contrast(theme.ink.muted) > 0.2);
        }
    }

    #[test]
    fn lanes_take_the_palette_in_turn_and_go_round_it() {
        let theme = Theme::DARK;
        assert_eq!(theme.lane(1), theme.lanes[1]);
        assert_eq!(theme.lane(9), theme.lanes[1]);
        assert_eq!(theme.lane(u64::MAX), theme.lanes[7]);
    }

    #[test]
    fn each_polarity_is_chosen_by_the_appearance() {
        assert_eq!(Theme::of(false), &Theme::DARK);
        assert_eq!(Theme::of(true), &Theme::LIGHT);
    }
}
