//! The named scales.

/// Authoritative musical scale definition shared by `scale_name`, `scale_label`,
/// `named_scale`, `cycle_scale`, `Action::SetKey`, and the Song Properties modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
    pub aliases: &'static [&'static str],
    pub intervals: &'static [i8],
}

pub const NAMED_SCALES: &[ScaleSpec] = &[
    ScaleSpec {
        id: "major",
        label: "Major",
        short_label: "Maj",
        aliases: &["major", "maj", "ionian"],
        intervals: &[0, 2, 4, 5, 7, 9, 11],
    },
    ScaleSpec {
        id: "minor",
        label: "Minor",
        short_label: "Min",
        aliases: &["minor", "min", "aeolian", "natural_minor"],
        intervals: &[0, 2, 3, 5, 7, 8, 10],
    },
    ScaleSpec {
        id: "dorian",
        label: "Dorian",
        short_label: "Dor",
        aliases: &["dorian", "dor"],
        intervals: &[0, 2, 3, 5, 7, 9, 10],
    },
    ScaleSpec {
        id: "phrygian",
        label: "Phrygian",
        short_label: "Phr",
        aliases: &["phrygian", "phr"],
        intervals: &[0, 1, 3, 5, 7, 8, 10],
    },
    ScaleSpec {
        id: "lydian",
        label: "Lydian",
        short_label: "Lyd",
        aliases: &["lydian", "lyd"],
        intervals: &[0, 2, 4, 6, 7, 9, 11],
    },
    ScaleSpec {
        id: "mixolydian",
        label: "Mixolydian",
        short_label: "Mix",
        aliases: &["mixolydian", "mix"],
        intervals: &[0, 2, 4, 5, 7, 9, 10],
    },
    ScaleSpec {
        id: "harmonic_minor",
        label: "Harmonic Minor",
        short_label: "HMn",
        aliases: &["harmonic_minor", "harm", "harmonic"],
        intervals: &[0, 2, 3, 5, 7, 8, 11],
    },
    ScaleSpec {
        id: "melodic_minor",
        label: "Melodic Minor",
        short_label: "MMn",
        aliases: &["melodic_minor", "melodic", "mel"],
        intervals: &[0, 2, 3, 5, 7, 9, 11],
    },
    ScaleSpec {
        id: "major_pentatonic",
        label: "Pentatonic Major",
        short_label: "PMj",
        aliases: &["major_pentatonic", "pentatonic_major", "majpent"],
        intervals: &[0, 2, 4, 7, 9],
    },
    ScaleSpec {
        id: "pentatonic",
        label: "Pentatonic Minor",
        short_label: "PMn",
        aliases: &["pentatonic", "minor_pentatonic", "pentatonic_minor", "pent"],
        intervals: &[0, 3, 5, 7, 10],
    },
    ScaleSpec {
        id: "blues",
        label: "Blues",
        short_label: "Blu",
        aliases: &["blues"],
        intervals: &[0, 3, 5, 6, 7, 10],
    },
    ScaleSpec {
        id: "whole_tone",
        label: "Whole Tone",
        short_label: "WT",
        aliases: &["whole_tone", "wholetone", "whole"],
        intervals: &[0, 2, 4, 6, 8, 10],
    },
    ScaleSpec {
        id: "chromatic",
        label: "Chromatic",
        short_label: "Chr",
        aliases: &["chromatic", "chrom"],
        intervals: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    },
];

pub fn scale_spec(scale: &[i8]) -> Option<&'static ScaleSpec> {
    NAMED_SCALES.iter().find(|s| s.intervals == scale)
}

pub fn scale_name(scale: &[i8]) -> &'static str {
    scale_spec(scale).map_or("custom", |s| s.id)
}

pub fn scale_label(scale: &[i8]) -> &'static str {
    scale_spec(scale).map_or("Custom", |s| s.label)
}

pub fn scale_short_label(scale: &[i8]) -> &'static str {
    scale_spec(scale).map_or("Cst", |s| s.short_label)
}

pub fn named_scale(name: &str) -> Option<Vec<i8>> {
    let norm = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    NAMED_SCALES
        .iter()
        .find(|spec| spec.aliases.contains(&norm.as_str()))
        .map(|spec| spec.intervals.to_vec())
}

pub fn cycle_scale(scale: &[i8], direction: i8) -> &'static ScaleSpec {
    let len = NAMED_SCALES.len() as isize;
    let cur = NAMED_SCALES
        .iter()
        .position(|s| s.intervals == scale)
        .map(|i| i as isize);
    let next = match cur {
        Some(idx) => {
            let step = if direction >= 0 { 1 } else { -1 };
            (idx + step).rem_euclid(len) as usize
        }
        None => {
            if direction >= 0 {
                0
            } else {
                NAMED_SCALES.len() - 1
            }
        }
    };
    &NAMED_SCALES[next]
}
