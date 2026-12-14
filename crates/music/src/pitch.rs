//! Pitch arithmetic: scale degrees, stepping within a scale, and note names in a key.

/// Inclusive bounds on scale degree values (`-127..=128` covers full MIDI `0..=127`
/// across any `root_midi` and any scale including 12-tone chromatic without clamping).
pub const MIN_DEGREE: i16 = -127;
pub const MAX_DEGREE: i16 = 128;

pub fn pitch_midi(root_midi: u8, scale: &[i8], degree: i16, accidental: i8, semitones: i32) -> u8 {
    if scale.is_empty() {
        return 60;
    }
    let degree_zero = i32::from(degree) - 1;
    let scale_length = scale.len() as i32;
    let octave = degree_zero.div_euclid(scale_length);
    let offset = i32::from(scale[degree_zero.rem_euclid(scale_length) as usize]);
    let pitch = i32::from(root_midi) + offset + i32::from(accidental) + octave * 12 + semitones;
    pitch.clamp(0, 127) as u8
}

pub fn midi_to_degree(
    root_midi: u8,
    scale: &[i8],
    target_midi: u8,
    transpose_semitones: i32,
) -> (i16, i8) {
    if scale.is_empty() {
        return (1, 0);
    }
    let rel = i32::from(target_midi) - i32::from(root_midi) - transpose_semitones;
    let octave = rel.div_euclid(12);
    let pc = rel.rem_euclid(12);
    let scale_len = scale.len() as i32;

    // Pick the nearest unclamped scale tone (checking adjacent octaves for sparse scales),
    // preferring exact matches (`acc == 0`), then smallest |acc|, then sharps over flats.
    let mut best_oct_delta = 0i32;
    let mut best_idx = 0usize;
    let mut best_acc = i32::MAX;
    for oct_delta in -1..=1 {
        for (idx, &s) in scale.iter().enumerate() {
            let acc = pc - (i32::from(s) + oct_delta * 12);
            let better =
                acc.abs() < best_acc.abs() || (acc.abs() == best_acc.abs() && acc > best_acc);
            if better {
                best_oct_delta = oct_delta;
                best_idx = idx;
                best_acc = acc;
            }
        }
    }
    let degree = ((octave + best_oct_delta) * scale_len + best_idx as i32 + 1)
        .clamp(i32::from(MIN_DEGREE), i32::from(MAX_DEGREE)) as i16;
    let accidental = best_acc.clamp(-6, 6) as i8;
    (degree, accidental)
}

/// Authoritative diatonic scale-stepping SPOT: steps `midi` by `degree_delta` scale degrees
/// in `(root_midi, scale)` and clamps cleanly to `0..=127`.
///
/// When `midi` already lies in the scale, advances by exact `degree_delta` scale degrees.
/// When `midi` is chromatic (between two adjacent scale tones), `+1` resolves to the
/// immediately higher scale tone and `-1` resolves to the immediately lower scale tone.
pub fn step_midi_in_scale(midi: u8, degree_delta: i16, root_midi: u8, scale: &[i8]) -> u8 {
    let clamped_midi = midi.min(127);
    if degree_delta == 0 {
        return clamped_midi;
    }
    if scale.is_empty() {
        return (i32::from(clamped_midi) + i32::from(degree_delta)).clamp(0, 127) as u8;
    }

    let root_pc = i32::from(root_midi % 12);
    let m = i32::from(clamped_midi);
    let rel = m - root_pc;
    let oct = rel.div_euclid(12);
    let pc = rel.rem_euclid(12);
    let len = scale.len() as i32;

    let target_idx = if let Some(exact_deg) = scale.iter().position(|&iv| i32::from(iv) == pc) {
        oct * len + exact_deg as i32 + i32::from(degree_delta)
    } else {
        let hi_idx = match scale.iter().position(|&iv| i32::from(iv) > pc) {
            Some(hi_deg) => oct * len + hi_deg as i32,
            None => (oct + 1) * len,
        };
        let lo_idx = hi_idx - 1;
        if degree_delta > 0 {
            lo_idx + i32::from(degree_delta)
        } else {
            hi_idx + i32::from(degree_delta)
        }
    };

    let out_oct = target_idx.div_euclid(len);
    let out_deg = target_idx.rem_euclid(len) as usize;
    let out_midi = out_oct * 12 + root_pc + i32::from(scale[out_deg]);
    out_midi.clamp(0, 127) as u8
}

/// Key-aware enharmonic pitch-class display name (consistent flats `D♭`/`E♭`/`G♭`/`A♭`/`B♭` when
/// `prefers_flats` is true; consistent sharps `C♯`/`D♯`/`F♯`/`G♯`/`A♯` when `prefers_flats` is false).
#[inline]
pub const fn pitch_class_name_in_key(pc: u8, prefers_flats: bool) -> &'static str {
    const SHARP_NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    const FLAT_NAMES: [&str; 12] = [
        "C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B",
    ];
    if prefers_flats {
        FLAT_NAMES[(pc % 12) as usize]
    } else {
        SHARP_NAMES[(pc % 12) as usize]
    }
}

/// True when `(root_midi, scale)` belongs to a flat key signature on the circle of fifths
/// (e.g., `F Major`, `B♭ Major`, `E♭ Major`, `A♭ Major`, `D♭ Major`, `D Minor`, `G Minor`,
/// `C Minor`, `F Minor`, `B♭ Minor`, `E♭ Minor`, `C Phrygian`, `C Dorian`, etc.), so accidentals
/// spell enharmonically with flats (`D♭`, `G♭`) instead of sharps (`C♯`, `F♯`).
pub fn key_prefers_flats(root_midi: u8, scale: &[i8]) -> bool {
    const MAJOR_FIFTHS: [i8; 12] = [0, -5, 2, -3, 4, -1, 6, 1, -4, 3, -2, 5];
    let root_pc = root_midi % 12;
    if matches!(root_pc, 3 | 8 | 10) {
        return true;
    }
    let mut iv_mask = 0_u16;
    for &iv in scale {
        iv_mask |= 1_u16 << (i16::from(iv).rem_euclid(12) as u8);
    }
    let has = |semi: u8| (iv_mask & (1_u16 << semi)) != 0;
    let parent_offset: u8 = if has(3) && !has(4) {
        if has(1) && has(6) && !has(7) {
            1 // Locrian -> relative Major +1 semitone
        } else if has(1) {
            8 // Phrygian -> relative Major +8 semitones
        } else if has(9) && !has(8) {
            10 // Dorian -> relative Major +10 semitones
        } else {
            3 // Aeolian / Harmonic / Melodic / Minor Pentatonic / Blues -> +3 semitones
        }
    } else if has(1) && has(4) {
        8 // Phrygian Dominant -> flat signature family
    } else if has(6) && !has(5) {
        7 // Lydian -> relative Major +7 semitones
    } else if has(10) && !has(11) {
        5 // Mixolydian -> relative Major +5 semitones
    } else {
        0 // Ionian / Major Pentatonic / Chromatic
    };
    let parent_pc = (root_pc + parent_offset) % 12;
    MAJOR_FIFTHS[parent_pc as usize] < 0
}

/// Authoritative sharp-key static display names for all 128 MIDI note numbers (`0..=127`, `C♯`/`D♯`/`F♯`/`G♯`/`A♯`).
pub const MIDI_NOTE_NAMES_SHARP: [&str; 128] = [
    "C-1", "C♯-1", "D-1", "D♯-1", "E-1", "F-1", "F♯-1", "G-1", "G♯-1", "A-1", "A♯-1", "B-1", "C0",
    "C♯0", "D0", "D♯0", "E0", "F0", "F♯0", "G0", "G♯0", "A0", "A♯0", "B0", "C1", "C♯1", "D1",
    "D♯1", "E1", "F1", "F♯1", "G1", "G♯1", "A1", "A♯1", "B1", "C2", "C♯2", "D2", "D♯2", "E2", "F2",
    "F♯2", "G2", "G♯2", "A2", "A♯2", "B2", "C3", "C♯3", "D3", "D♯3", "E3", "F3", "F♯3", "G3",
    "G♯3", "A3", "A♯3", "B3", "C4", "C♯4", "D4", "D♯4", "E4", "F4", "F♯4", "G4", "G♯4", "A4",
    "A♯4", "B4", "C5", "C♯5", "D5", "D♯5", "E5", "F5", "F♯5", "G5", "G♯5", "A5", "A♯5", "B5", "C6",
    "C♯6", "D6", "D♯6", "E6", "F6", "F♯6", "G6", "G♯6", "A6", "A♯6", "B6", "C7", "C♯7", "D7",
    "D♯7", "E7", "F7", "F♯7", "G7", "G♯7", "A7", "A♯7", "B7", "C8", "C♯8", "D8", "D♯8", "E8", "F8",
    "F♯8", "G8", "G♯8", "A8", "A♯8", "B8", "C9", "C♯9", "D9", "D♯9", "E9", "F9", "F♯9", "G9",
];

/// Authoritative flat-key static display names for all 128 MIDI note numbers (`0..=127`, `D♭`/`E♭`/`G♭`/`A♭`/`B♭`).
pub const MIDI_NOTE_NAMES_FLAT: [&str; 128] = [
    "C-1", "D♭-1", "D-1", "E♭-1", "E-1", "F-1", "G♭-1", "G-1", "A♭-1", "A-1", "B♭-1", "B-1", "C0",
    "D♭0", "D0", "E♭0", "E0", "F0", "G♭0", "G0", "A♭0", "A0", "B♭0", "B0", "C1", "D♭1", "D1",
    "E♭1", "E1", "F1", "G♭1", "G1", "A♭1", "A1", "B♭1", "B1", "C2", "D♭2", "D2", "E♭2", "E2", "F2",
    "G♭2", "G2", "A♭2", "A2", "B♭2", "B2", "C3", "D♭3", "D3", "E♭3", "E3", "F3", "G♭3", "G3",
    "A♭3", "A3", "B♭3", "B3", "C4", "D♭4", "D4", "E♭4", "E4", "F4", "G♭4", "G4", "A♭4", "A4",
    "B♭4", "B4", "C5", "D♭5", "D5", "E♭5", "E5", "F5", "G♭5", "G5", "A♭5", "A5", "B♭5", "B5", "C6",
    "D♭6", "D6", "E♭6", "E6", "F6", "G♭6", "G6", "A♭6", "A6", "B♭6", "B6", "C7", "D♭7", "D7",
    "E♭7", "E7", "F7", "G♭7", "G7", "A♭7", "A7", "B♭7", "B7", "C8", "D♭8", "D8", "E♭8", "E8", "F8",
    "G♭8", "G8", "A♭8", "A8", "B♭8", "B8", "C9", "D♭9", "D9", "E♭9", "E9", "F9", "G♭9", "G9",
];

#[inline]
pub const fn midi_note_str_in_key(midi: u8, prefers_flats: bool) -> &'static str {
    let idx = (midi & 0x7F) as usize;
    if prefers_flats {
        MIDI_NOTE_NAMES_FLAT[idx]
    } else {
        MIDI_NOTE_NAMES_SHARP[idx]
    }
}

pub fn note_name_in_key(midi: u8, prefers_flats: bool) -> String {
    let idx = usize::from(midi);
    if idx < 128 {
        return midi_note_str_in_key(midi, prefers_flats).to_owned();
    }
    format!(
        "{}{}",
        pitch_class_name_in_key(midi % 12, prefers_flats),
        i16::from(midi) / 12 - 1
    )
}
