//! The key and choke group a drum voice goes on, read from what its channel is called.

/// Map standard drum voice names (`BD`, `SD`, `CH`, `OH`, `Kick`, `Snare`, etc.)
/// to canonical MIDI note and default choke group, falling back to the next free
/// note in `36..=127` when a voice name is unrecognized or already taken.
pub fn infer_mapping(channel_name: &str, used_notes: &[u8]) -> (u8, Option<u8>) {
    let lower = channel_name.trim().to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let has = |tok: &str| tokens.contains(&tok);

    let mapped = if has("bd") || has("kick") || has("bassdrum") {
        Some((BD, None))
    } else if has("sd") || has("snare") {
        Some((SD, None))
    } else if has("rs") || has("rim") || has("rimshot") {
        Some((RS, None))
    } else if has("cp") || has("clap") || has("handclap") {
        Some((CP, None))
    } else if has("lt") || (has("low") && has("tom")) {
        Some((LT, None))
    } else if has("mt") || (has("mid") && has("tom")) {
        Some((MT, None))
    } else if has("ht") || ((has("hi") || has("high")) && has("tom")) {
        Some((HT, None))
    } else if has("ch") || (has("closed") && has("hat")) {
        Some((CH, Some(1)))
    } else if has("oh") || (has("open") && has("hat")) {
        Some((OH, Some(1)))
    } else if has("cb") || has("cowbell") || has("cr") || has("crash") {
        Some((CB_OR_CR, None))
    } else if has("cy") || has("cymbal") || has("rd") || has("ride") {
        Some((CY_OR_RD, None))
    } else if has("lc") || (has("low") && has("conga")) {
        Some((LC, None))
    } else if has("mc") || (has("mid") && has("conga")) {
        Some((MC, None))
    } else if has("hc") || ((has("hi") || has("high")) && has("conga")) {
        Some((HC, None))
    } else if has("cl") || has("clave") || has("claves") {
        Some((CL, None))
    } else if has("ma") || has("maraca") || has("maracas") {
        Some((MA, None))
    } else {
        None
    };

    if let Some((midi, choke)) = mapped {
        if !used_notes.contains(&midi) {
            return (midi, choke);
        }
    }
    for candidate in 36u8..=127 {
        if !used_notes.contains(&candidate) {
            return (candidate, None);
        }
    }
    (60, None)
}
