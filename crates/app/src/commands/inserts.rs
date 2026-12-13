//! Insert metadata is exhaustive over the effects that the signal graph supports.
//! Each surface keeps its own order and mnemonic constraints.
use cadence_core::mixer::EffectKindTag;

#[derive(Clone, Copy)]
pub(crate) struct Insert {
    pub(crate) kind: EffectKindTag,
    pub(crate) description: &'static str,
    palette: u8,
    radial: (u8, char),
    sheet: (u8, char),
}

impl Insert {
    fn new(kind: EffectKindTag) -> Self {
        use EffectKindTag::*;
        let (palette, radial, sheet, description) = match kind {
            Eq => (
                3,
                (0, 'e'),
                (0, 'e'),
                "3-band parametric equalizer with high-pass filter and sweepable mid Q",
            ),
            Filter => (
                2,
                (1, 'f'),
                (1, 'f'),
                "Resonant SVF / Acid 303 filter with rhythmic envelope",
            ),
            Compressor => (
                4,
                (2, 'c'),
                (2, 'c'),
                "Feed-forward bus compressor with gain reduction metering",
            ),
            Drive => (
                5,
                (3, 'd'),
                (4, 'd'),
                "Waveshaper distortion, saturation and overdrive with tone filter",
            ),
            Chorus => (
                6,
                (4, 'w'),
                (6, 'h'),
                "Modulated stereo BBD-style chorus widener",
            ),
            Delay => (1, (5, 't'), (5, 't'), "Tempo-synced ping-pong stereo delay"),
            Reverb => (
                0,
                (6, 'r'),
                (7, 'r'),
                "Algorithmic stereo reverb with coprime FDN delays",
            ),
            Limiter => (7, (7, 's'), (3, 'l'), "Lookahead brickwall peak limiter"),
        };
        Self {
            kind,
            description,
            palette,
            radial,
            sheet,
        }
    }

    fn ordered(rank: impl Fn(&Self) -> u8) -> impl Iterator<Item = Self> {
        let mut choices: [Self; EffectKindTag::ALL.len()] =
            std::array::from_fn(|i| Self::new(EffectKindTag::ALL[i]));
        choices.sort_unstable_by_key(rank);
        choices.into_iter()
    }

    pub(super) fn palette() -> impl Iterator<Item = Self> {
        Self::ordered(|entry| entry.palette)
    }

    pub(crate) fn radial() -> impl Iterator<Item = (char, EffectKindTag)> {
        Self::ordered(|entry| entry.radial.0).map(|entry| (entry.radial.1, entry.kind))
    }

    pub(crate) fn sheet() -> impl Iterator<Item = (char, Self)> {
        Self::ordered(|entry| entry.sheet.0).map(|entry| (entry.sheet.1, entry))
    }
}
