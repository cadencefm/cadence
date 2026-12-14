//! MIDI note numbers and the names they are written with.

/// Authoritative static display names for all 128 MIDI note numbers (`0..=127`, `C-1..=G9`).
pub const MIDI_NOTE_NAMES: [&str; 128] = [
    "C-1", "C♯-1", "D-1", "E♭-1", "E-1", "F-1", "F♯-1", "G-1", "A♭-1", "A-1", "B♭-1", "B-1", "C0",
    "C♯0", "D0", "E♭0", "E0", "F0", "F♯0", "G0", "A♭0", "A0", "B♭0", "B0", "C1", "C♯1", "D1",
    "E♭1", "E1", "F1", "F♯1", "G1", "A♭1", "A1", "B♭1", "B1", "C2", "C♯2", "D2", "E♭2", "E2", "F2",
    "F♯2", "G2", "A♭2", "A2", "B♭2", "B2", "C3", "C♯3", "D3", "E♭3", "E3", "F3", "F♯3", "G3",
    "A♭3", "A3", "B♭3", "B3", "C4", "C♯4", "D4", "E♭4", "E4", "F4", "F♯4", "G4", "A♭4", "A4",
    "B♭4", "B4", "C5", "C♯5", "D5", "E♭5", "E5", "F5", "F♯5", "G5", "A♭5", "A5", "B♭5", "B5", "C6",
    "C♯6", "D6", "E♭6", "E6", "F6", "F♯6", "G6", "A♭6", "A6", "B♭6", "B6", "C7", "C♯7", "D7",
    "E♭7", "E7", "F7", "F♯7", "G7", "A♭7", "A7", "B♭7", "B7", "C8", "C♯8", "D8", "E♭8", "E8", "F8",
    "F♯8", "G8", "A♭8", "A8", "B♭8", "B8", "C9", "C♯9", "D9", "E♭9", "E9", "F9", "F♯9", "G9",
];

#[inline]
pub const fn midi_note_str(midi: u8) -> &'static str {
    MIDI_NOTE_NAMES[(midi & 0x7F) as usize]
}

pub fn note_name(midi: u8) -> String {
    let idx = usize::from(midi);
    if idx < 128 {
        return midi_note_str(midi).to_owned();
    }
    format!(
        "{}{}",
        pitch_class_name(midi % 12),
        i16::from(midi) / 12 - 1
    )
}

/// Parse a scientific pitch token (`C4`, `F#3`, `Db5`, `C-1`, or bare `C` when `!require_octave`)
/// into a MIDI note number (`0..=127`).
///
/// When `require_octave` is `true`, only explicit scientific octaves (`-1` or single-digit `0..=9`)
/// are accepted so filenames/words like `Cello`, `Brass`, or `A440` never produce false matches.
pub fn parse_scientific_pitch(input: &str, require_octave: bool) -> Option<u8> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut chars = trimmed.chars().peekable();
    let letter = chars.next()?.to_ascii_uppercase();
    let base: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let accidental: i32 = match chars.peek().copied() {
        Some('#' | '♯') => {
            chars.next();
            1
        }
        Some('b' | '♭') => {
            chars.next();
            -1
        }
        _ => 0,
    };
    let rest: String = chars.collect();
    let octave: i32 = if rest.is_empty() {
        if require_octave {
            return None;
        }
        4
    } else if require_octave {
        if rest == "-1" {
            -1
        } else if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            i32::from(rest.as_bytes()[0] - b'0')
        } else {
            return None;
        }
    } else {
        rest.parse().ok()?
    };
    let midi = (octave + 1) * 12 + base + accidental;
    (0..=127).contains(&midi).then_some(midi as u8)
}

pub fn parse_root_midi(input: &str) -> Option<u8> {
    parse_scientific_pitch(input, false)
}

/// Key-neutral chromatic pitch-class display name (`0 = "C"` .. `11 = "B"`).
#[inline]
pub const fn pitch_class_name(pc: u8) -> &'static str {
    const NEUTRAL_NAMES: [&str; 12] = [
        "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
    ];
    NEUTRAL_NAMES[(pc % 12) as usize]
}
