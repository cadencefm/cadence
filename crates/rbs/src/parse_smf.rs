//! ReBirth 1.x Standard MIDI File (`MThd` + 7-bit-packed `TinY` SysEx) binary parser.

use crate::song::{
    decode_zstring, read_u16_be, read_u32_be, Channel, DelayEvent, DelayGrid, DelayInit,
    DelaySteps, DistEvent, DistInit, DrumHit808, Knob, MixerChannelInit, MixerEvent, NoteOffset,
    PatternSlot, PcfEvent, PcfInit, PcfMode, PcfTarget, RbsSong, Selector808, SelectorChoice,
    StepCount, Tb303Event, Tb303Knob, Tb303Pattern, Tb303Step, Timed, Tr808Event, Tr808Knob,
    Tr808Pattern, Tr808Step, TrackPos, Waveform303, PATTERN_COUNT,
};
use crate::{Chunk, Container, Fault, Version};

const SMF: Container = Container::Smf;

/// Unpacked ReBirth 1.x `TinY` SysEx payload sizes.
const SYSEX_MIN_BYTES: usize = 0x3300;
const SYSEX_MAX_BYTES: usize = 0x4000;

#[inline]
fn byte_at(slice: &[u8], index: usize, chunk: Chunk) -> Result<u8, Fault> {
    slice.get(index).copied().ok_or(Fault::Truncated {
        container: SMF,
        chunk: Some(chunk),
    })
}

/// Validate the SMF `MThd` header and extract every `MTrk` slice using strictly bounded reads.
fn extract_smf_tracks(bytes: &[u8]) -> Result<Vec<&[u8]>, Fault> {
    if bytes.len() < 14 {
        return Err(Fault::Truncated {
            container: SMF,
            chunk: Some(Chunk::MThd),
        });
    }
    let hdr_len = read_u32_be(bytes, 4).ok_or(Fault::Truncated {
        container: SMF,
        chunk: Some(Chunk::MThd),
    })? as usize;
    if hdr_len < 6 {
        return Err(Fault::Malformed {
            container: SMF,
            chunk: Some(Chunk::MThd),
        });
    }
    let format = read_u16_be(bytes, 8).ok_or(Fault::Truncated {
        container: SMF,
        chunk: Some(Chunk::MThd),
    })?;
    let ntrks = read_u16_be(bytes, 10).ok_or(Fault::Truncated {
        container: SMF,
        chunk: Some(Chunk::MThd),
    })? as usize;

    let mut off = 8usize.checked_add(hdr_len).ok_or(Fault::Malformed {
        container: SMF,
        chunk: Some(Chunk::MThd),
    })?;
    if off > bytes.len() {
        return Err(Fault::Truncated {
            container: SMF,
            chunk: Some(Chunk::MThd),
        });
    }
    if format != 1 {
        return Err(Fault::NotASong);
    }

    // Every `MTrk` header takes at least 8 bytes.
    let max_tracks = (bytes.len() - off) / 8;
    if ntrks > max_tracks {
        return Err(Fault::Truncated {
            container: SMF,
            chunk: Some(Chunk::MTrk),
        });
    }

    let mut tracks = Vec::with_capacity(ntrks);
    for _ in 0..ntrks {
        let hdr_end = off.checked_add(8).ok_or(Fault::Malformed {
            container: SMF,
            chunk: Some(Chunk::MTrk),
        })?;
        let Some(hdr) = bytes.get(off..hdr_end) else {
            return Err(Fault::Truncated {
                container: SMF,
                chunk: Some(Chunk::MTrk),
            });
        };
        if hdr.get(0..4) != Some(b"MTrk") {
            return Err(Fault::Malformed {
                container: SMF,
                chunk: Some(Chunk::MTrk),
            });
        }
        let len = read_u32_be(hdr, 4).ok_or(Fault::Truncated {
            container: SMF,
            chunk: Some(Chunk::MTrk),
        })? as usize;
        off = hdr_end;
        let payload_end = off.checked_add(len).ok_or(Fault::Malformed {
            container: SMF,
            chunk: Some(Chunk::MTrk),
        })?;
        let Some(payload) = bytes.get(off..payload_end) else {
            return Err(Fault::Truncated {
                container: SMF,
                chunk: Some(Chunk::MTrk),
            });
        };
        tracks.push(payload);
        off = payload_end;
    }
    Ok(tracks)
}

/// Read an SMF variable-length quantity (1..=5 bytes, fitting in `u32`).
fn read_smf_vlq(buf: &[u8], cursor: &mut usize) -> Result<u32, Fault> {
    let mut val: u32 = 0;
    for i in 0..5u8 {
        let byte = byte_at(buf, *cursor, Chunk::MTrk)?;
        *cursor += 1;
        if i == 4 && (val > (u32::MAX >> 7) || byte & 0x80 != 0) {
            return Err(Fault::Malformed {
                container: SMF,
                chunk: Some(Chunk::MTrk),
            });
        }
        val = (val << 7) | u32::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            return Ok(val);
        }
    }
    Err(Fault::Malformed {
        container: SMF,
        chunk: Some(Chunk::MTrk),
    })
}

/// Parse a ReBirth 1.x SMF song (`MThd` + 7-bit-packed `TinY` SysEx + MIDI CC tracks).
pub(crate) fn parse(bytes: &[u8]) -> Result<RbsSong, Fault> {
    let midi_tracks = extract_smf_tracks(bytes)?;
    let mut song = RbsSong::new_v1();
    let mut saw_sysex = false;

    for (trk_idx, trk) in midi_tracks.iter().enumerate().skip(1) {
        let mut pos: u32 = 0;
        let mut cursor = 0usize;
        let mut running_status: u8 = 0;

        while cursor < trk.len() {
            let delta = read_smf_vlq(trk, &mut cursor)?;
            pos = pos.saturating_add(delta);

            let first = byte_at(trk, cursor, Chunk::MTrk)?;
            let status = if first & 0x80 != 0 {
                cursor += 1;
                if first < 0xF0 {
                    running_status = first;
                }
                first
            } else if running_status != 0 {
                running_status
            } else {
                return Err(Fault::Malformed {
                    container: SMF,
                    chunk: Some(Chunk::MTrk),
                });
            };

            match status {
                0xFF => {
                    let meta_type = byte_at(trk, cursor, Chunk::MTrk)?;
                    cursor += 1;
                    let len = read_smf_vlq(trk, &mut cursor)? as usize;
                    let end = cursor.checked_add(len).ok_or(Fault::Malformed {
                        container: SMF,
                        chunk: Some(Chunk::MTrk),
                    })?;
                    if end > trk.len() {
                        return Err(Fault::Truncated {
                            container: SMF,
                            chunk: Some(Chunk::MTrk),
                        });
                    }
                    cursor = end;
                    if meta_type == 0x2F {
                        break;
                    }
                }
                0xF0 | 0xF7 => {
                    let len = read_smf_vlq(trk, &mut cursor)? as usize;
                    let end = cursor.checked_add(len).ok_or(Fault::Malformed {
                        container: SMF,
                        chunk: Some(Chunk::MTrk),
                    })?;
                    let Some(data) = trk.get(cursor..end) else {
                        return Err(Fault::Truncated {
                            container: SMF,
                            chunk: Some(Chunk::MTrk),
                        });
                    };
                    cursor = end;
                    if status == 0xF0 && is_rebirth_sysex_header(data) {
                        let packed = data.get(7..).unwrap_or(&[]);
                        if decode_1x_sysex(packed, &mut song)? {
                            saw_sysex = true;
                        }
                    }
                }
                s if (s & 0xF0) == 0xB0 => {
                    let cc = byte_at(trk, cursor, Chunk::MTrk)?;
                    let val = byte_at(trk, cursor + 1, Chunk::MTrk)?;
                    cursor += 2;
                    if let Some(tpos) = TrackPos::try_new(pos) {
                        map_1x_cc(trk_idx, tpos, cc, val, &mut song);
                    }
                }
                s if matches!(s & 0xF0, 0xC0 | 0xD0) => {
                    let _ = byte_at(trk, cursor, Chunk::MTrk)?;
                    cursor += 1;
                }
                s if matches!(s & 0xF0, 0x80 | 0x90 | 0xA0 | 0xE0) => {
                    let _ = byte_at(trk, cursor, Chunk::MTrk)?;
                    let _ = byte_at(trk, cursor + 1, Chunk::MTrk)?;
                    cursor += 2;
                }
                _ => {
                    return Err(Fault::Malformed {
                        container: SMF,
                        chunk: Some(Chunk::MTrk),
                    });
                }
            }
        }
    }

    if !saw_sysex {
        return Err(Fault::NotASong);
    }
    song.tracks.sort_all();
    Ok(song)
}

fn is_rebirth_sysex_header(data: &[u8]) -> bool {
    data.get(0..3) == Some(b"\x00\x00\x66")
        && data.get(4).is_some_and(|&b| b != 0)
        && data.get(5) == Some(&1)
        && data.get(6) == Some(&0)
}

/// Unpack 7-bit-packed SysEx data (7 data bytes + 1 MSB collector byte per 8-byte group).
fn unpack_1x_sysex_block(packed: &[u8]) -> Vec<u8> {
    let groups = (packed.len() / 8).min(SYSEX_MAX_BYTES.div_ceil(7));
    let mut block = Vec::with_capacity((groups * 7).min(SYSEX_MAX_BYTES));
    let mut i = 0usize;
    while block.len() < SYSEX_MAX_BYTES {
        let Some(group) = packed.get(i..i + 8) else {
            break;
        };
        let Some(&msbs) = group.get(7) else {
            break;
        };
        for k in 0..7 {
            if block.len() >= SYSEX_MAX_BYTES {
                break;
            }
            if let Some(&lo) = group.get(k) {
                let bit7 = ((msbs >> (6 - k)) & 1) << 7;
                block.push((lo & 0x7F) | bit7);
            }
        }
        i += 8;
    }
    block
}

/// Decode a ReBirth 1.x `TinY` SysEx block. Returns `Ok(true)` if the block is a valid
/// `TinY` payload, `Ok(false)` if the SysEx is unrelated, or a [`Fault`] if it is a
/// truncated or unsupported-version `TinY` payload.
fn decode_1x_sysex(packed: &[u8], song: &mut RbsSong) -> Result<bool, Fault> {
    let block = unpack_1x_sysex_block(packed);
    if block.len() < 9 {
        return Err(Fault::Truncated {
            container: SMF,
            chunk: Some(Chunk::SysEx),
        });
    }
    if block.get(5..9) != Some(b"TinY") {
        return Ok(false);
    }
    if block.len() < SYSEX_MIN_BYTES {
        return Err(Fault::Truncated {
            container: SMF,
            chunk: Some(Chunk::SysEx),
        });
    }

    if byte_at(&block, 0, Chunk::SysEx)? == 0xBC {
        let ver = Version {
            major: byte_at(&block, 1, Chunk::SysEx)?,
            minor: byte_at(&block, 2, Chunk::SysEx)?,
            revision: byte_at(&block, 3, Chunk::SysEx)?,
        };
        if ver.major >= 4 {
            return Err(Fault::UnsupportedVersion {
                container: SMF,
                version: ver,
            });
        }
        song.version = ver;
    }

    song.song_mode = byte_at(&block, 0x12, Chunk::SysEx)? != 0;
    song.loop_on = byte_at(&block, 0x2E, Chunk::SysEx)? != 0;
    song.bpm_millis = read_u32_be(&block, 0x2A).ok_or(Fault::Truncated {
        container: SMF,
        chunk: Some(Chunk::SysEx),
    })?;
    let start_bar = read_u32_be(&block, 10).ok_or(Fault::Truncated {
        container: SMF,
        chunk: Some(Chunk::SysEx),
    })?;
    let len_bars = read_u32_be(&block, 14).ok_or(Fault::Truncated {
        container: SMF,
        chunk: Some(Chunk::SysEx),
    })?;
    song.loop_start_bar = start_bar;
    song.loop_end_bar = start_bar.saturating_add(len_bars);
    song.shuffle = Knob::ZERO;

    song.mixer.master_level = Knob::clamped(byte_at(&block, 9, Chunk::SysEx)?);
    song.mixer.comp_target = crate::song::CompTarget::Off;
    song.mixer.pcf_target = PcfTarget::from_v1_code(byte_at(&block, 0x40, Chunk::SysEx)?);

    let dist_chan = byte_at(&block, 0x37, Chunk::SysEx)?;
    for ch in Channel::V1_CHANNELS {
        let c = ch.index();
        let r = 0x100 + 32 * c;
        if let Some(slot) = song.mixer.channels.get_mut(c) {
            *slot = MixerChannelInit {
                enabled: byte_at(&block, r + 0x17, Chunk::SysEx)? != 0,
                level: Knob::clamped(byte_at(&block, r + 2, Chunk::SysEx)?),
                pan: Knob::clamped(byte_at(&block, r + 3, Chunk::SysEx)?),
                delay_send: Knob::clamped(byte_at(&block, r + 4, Chunk::SysEx)?),
                dist_on: dist_chan == c as u8,
            };
        }
    }

    let delay_packed = byte_at(&block, 0x2F, Chunk::SysEx)?;
    song.delay = DelayInit {
        enabled: byte_at(&block, 0x35, Chunk::SysEx)? != 0,
        steps: DelaySteps::clamped(delay_packed & 0x7F),
        grid: DelayGrid::from_flag(u8::from(delay_packed & 0x80 != 0)),
        feedback: Knob::clamped(byte_at(&block, 0x33, Chunk::SysEx)?),
        pan: Knob::clamped(byte_at(&block, 0x34, Chunk::SysEx)?),
    };
    song.dist = DistInit {
        enabled: byte_at(&block, 0x38, Chunk::SysEx)? != 0,
        amount: Knob::clamped(byte_at(&block, 0x36, Chunk::SysEx)?),
        shape: Knob::ZERO,
    };
    song.pcf = PcfInit {
        enabled: byte_at(&block, 0x3F, Chunk::SysEx)? != 0,
        cutoff: Knob::clamped(byte_at(&block, 0x39, Chunk::SysEx)?),
        resonance: Knob::clamped(byte_at(&block, 0x3A, Chunk::SysEx)?),
        env_amount: Knob::clamped(byte_at(&block, 0x3B, Chunk::SysEx)?),
        env_pattern: Knob::clamped(byte_at(&block, 0x3C, Chunk::SysEx)?),
        env_decay: Knob::clamped(byte_at(&block, 0x3D, Chunk::SysEx)?),
        mode: PcfMode::from_flag(byte_at(&block, 0x3E, Chunk::SysEx)?),
    };

    // Two TB-303 units.
    for (j, dev) in song.tb303.iter_mut().enumerate() {
        let r = 0x100 + 32 * j;
        let p = 352 + 4096 * j;
        dev.enabled = byte_at(&block, r + 5, Chunk::SysEx)? == 0;
        dev.pattern = PatternSlot::clamped(byte_at(&block, r + 1, Chunk::SysEx)?);
        dev.tune = Knob::clamped(byte_at(&block, p + 16, Chunk::SysEx)?);
        dev.cutoff = Knob::clamped(byte_at(&block, p + 17, Chunk::SysEx)?);
        dev.resonance = Knob::clamped(byte_at(&block, p + 18, Chunk::SysEx)?);
        dev.env_mod = Knob::clamped(byte_at(&block, p + 19, Chunk::SysEx)?);
        dev.decay = Knob::clamped(byte_at(&block, p + 20, Chunk::SysEx)?);
        dev.accent = Knob::clamped(byte_at(&block, p + 21, Chunk::SysEx)?);
        dev.waveform = Waveform303::from_flag(byte_at(&block, p + 22, Chunk::SysEx)?);

        for q in 0..PATTERN_COUNT {
            let len_byte = byte_at(&block, r + 7 + (q / 2), Chunk::SysEx)?;
            let len_raw = if q % 2 == 0 {
                (len_byte >> 4) + 1
            } else {
                (len_byte & 0x0F) + 1
            };
            let mut steps = [Tb303Step::default(); 16];
            for (s, step) in steps.iter_mut().enumerate() {
                let so = p + 30 + 68 * q + 4 * s;
                let mut note_raw = byte_at(&block, so, Chunk::SysEx)?;
                let f = byte_at(&block, so + 2, Chunk::SysEx)?;
                let mut up = f & 0x04 != 0;
                if note_raw > 12 {
                    note_raw = note_raw.saturating_sub(12);
                    up = true;
                }
                *step = Tb303Step {
                    note: NoteOffset::clamped(note_raw),
                    slide: f & 0x01 != 0,
                    accent: f & 0x02 != 0,
                    up,
                    down: f & 0x08 != 0,
                    rest: byte_at(&block, so + 3, Chunk::SysEx)? != 0,
                };
            }
            if let Some(slot) = dev.patterns.get_mut(q) {
                *slot = Tb303Pattern {
                    shuffle: false,
                    length: StepCount::clamped(len_raw),
                    steps,
                };
            }
        }
    }

    // TR-808 unit.
    let r = 0x140usize;
    let p = 8544usize;
    let dev = &mut song.tr808;
    dev.enabled = byte_at(&block, r + 5, Chunk::SysEx)? == 0;
    dev.pattern = PatternSlot::clamped(byte_at(&block, r + 1, Chunk::SysEx)?);
    dev.accent = Knob::clamped(byte_at(&block, p + 16, Chunk::SysEx)?);

    const V1_808_KNOBS: [(usize, Tr808Knob, bool); Tr808Knob::COUNT] = [
        (17, Tr808Knob::BdLevel, false),
        (18, Tr808Knob::BdTone, false),
        (19, Tr808Knob::BdDecay, false),
        (20, Tr808Knob::SdLevel, false),
        (21, Tr808Knob::SdTone, false),
        (22, Tr808Knob::SdSnappy, false),
        (23, Tr808Knob::LtLevel, false),
        (24, Tr808Knob::LtTune, true),
        (26, Tr808Knob::MtLevel, false),
        (27, Tr808Knob::MtTune, true),
        (29, Tr808Knob::HtLevel, false),
        (30, Tr808Knob::HtTune, true),
        (32, Tr808Knob::RsLevel, false),
        (34, Tr808Knob::CpLevel, false),
        (36, Tr808Knob::CbLevel, false),
        (37, Tr808Knob::CyLevel, false),
        (38, Tr808Knob::CyTone, false),
        (39, Tr808Knob::CyDecay, false),
        (40, Tr808Knob::OhLevel, false),
        (41, Tr808Knob::OhDecay, false),
        (42, Tr808Knob::ChLevel, false),
    ];
    for (off, knob, is_tom_tune) in V1_808_KNOBS {
        let raw = byte_at(&block, p + off, Chunk::SysEx)?;
        let val = if is_tom_tune {
            Knob::from_1x_signed_tom(raw)
        } else {
            Knob::clamped(raw)
        };
        if let Some(slot) = dev.knobs.get_mut(knob.index()) {
            *slot = val;
        }
    }
    const V1_808_SELECTORS: [(usize, Selector808); 5] = [
        (25, Selector808::LowTom),
        (28, Selector808::MidTom),
        (31, Selector808::HighTom),
        (33, Selector808::Rimshot),
        (35, Selector808::Clap),
    ];
    for (off, sel) in V1_808_SELECTORS {
        if let Some(slot) = dev.selectors.get_mut(sel.index()) {
            *slot = SelectorChoice::from_flag(byte_at(&block, p + off, Chunk::SysEx)?);
        }
    }

    for q in 0..PATTERN_COUNT {
        let len_byte = byte_at(&block, r + 7 + (q / 2), Chunk::SysEx)?;
        let len_raw = if q % 2 == 0 {
            (len_byte >> 4) + 1
        } else {
            (len_byte & 0x0F) + 1
        };
        let mut steps = [Tr808Step::default(); 16];
        let po = p + 48 + 64 * q;
        for (s, step) in steps.iter_mut().enumerate() {
            let ac_byte = byte_at(&block, po + s / 4, Chunk::SysEx)?;
            let ac_shift = 6 - 2 * (s % 4);
            step.accent = ((ac_byte >> ac_shift) & 0x03) != 0;
            for (v, cell) in step.voices.iter_mut().enumerate() {
                let idx = s + 16 * (v + 1);
                let byte = byte_at(&block, po + idx / 4, Chunk::SysEx)?;
                let shift = 6 - 2 * (idx % 4);
                *cell = DrumHit808::from_flag((byte >> shift) & 0x03);
            }
        }
        if let Some(slot) = dev.patterns.get_mut(q) {
            *slot = Tr808Pattern {
                shuffle: false,
                length: StepCount::clamped(len_raw),
                steps,
            };
        }
    }

    if let Some(raw_title) = block.get(0x3160..0x3160 + 41) {
        song.title = decode_zstring(raw_title);
    }
    Ok(true)
}

/// Map ReBirth 1.x SMF MIDI CCs (tracks 2..=5) onto typed automation tracks.
fn map_1x_cc(midi_track: usize, pos: TrackPos, cc: u8, val: u8, song: &mut RbsSong) {
    match midi_track {
        2..=4 => {
            let Some(ch) = Channel::from_index(midi_track - 2) else {
                return;
            };
            match cc {
                7 => song.tracks.mixer.push(Timed {
                    pos,
                    event: MixerEvent::ChannelLevel(ch, Knob::clamped(val)),
                }),
                10 => song.tracks.mixer.push(Timed {
                    pos,
                    event: MixerEvent::ChannelPan(ch, Knob::clamped(val)),
                }),
                12 => song.tracks.mixer.push(Timed {
                    pos,
                    event: MixerEvent::ChannelSend(ch, Knob::clamped(val)),
                }),
                14 => {
                    let slot = PatternSlot::clamped(val);
                    match ch {
                        Channel::SynthA => song.tracks.tb303[0].push(Timed {
                            pos,
                            event: Tb303Event::Pattern(slot),
                        }),
                        Channel::SynthB => song.tracks.tb303[1].push(Timed {
                            pos,
                            event: Tb303Event::Pattern(slot),
                        }),
                        Channel::Drum808 => song.tracks.tr808.push(Timed {
                            pos,
                            event: Tr808Event::Pattern(slot),
                        }),
                        Channel::Drum909 => {}
                    }
                }
                15 => {
                    let enabled = val != 0;
                    match ch {
                        Channel::SynthA => song.tracks.tb303[0].push(Timed {
                            pos,
                            event: Tb303Event::Enable(enabled),
                        }),
                        Channel::SynthB => song.tracks.tb303[1].push(Timed {
                            pos,
                            event: Tb303Event::Enable(enabled),
                        }),
                        Channel::Drum808 => song.tracks.tr808.push(Timed {
                            pos,
                            event: Tr808Event::Enable(enabled),
                        }),
                        Channel::Drum909 => {}
                    }
                }
                16..=22 if midi_track <= 3 => {
                    let ev = match cc {
                        16 => Tb303Event::Knob(Tb303Knob::Tune, Knob::clamped(val)),
                        17 => Tb303Event::Knob(Tb303Knob::Cutoff, Knob::clamped(val)),
                        18 => Tb303Event::Knob(Tb303Knob::Resonance, Knob::clamped(val)),
                        19 => Tb303Event::Knob(Tb303Knob::EnvMod, Knob::clamped(val)),
                        20 => Tb303Event::Knob(Tb303Knob::Decay, Knob::clamped(val)),
                        21 => Tb303Event::Knob(Tb303Knob::Accent, Knob::clamped(val)),
                        _ => Tb303Event::Waveform(Waveform303::from_flag(val)),
                    };
                    if let Some(track) = song.tracks.tb303.get_mut(midi_track - 2) {
                        track.push(Timed { pos, event: ev });
                    }
                }
                16..=42 if midi_track == 4 => {
                    if let Some(ev) = decode_1x_808_cc(cc, val) {
                        song.tracks.tr808.push(Timed { pos, event: ev });
                    }
                }
                _ => {}
            }
        }
        5 => match cc {
            7 => song.tracks.mixer.push(Timed {
                pos,
                event: MixerEvent::MasterLevel(Knob::clamped(val)),
            }),
            16 => song.tracks.dist.push(Timed {
                pos,
                event: DistEvent::Amount(Knob::clamped(val)),
            }),
            17 => {
                for ch in Channel::ALL {
                    let on = ch.index() < 3 && val == ch.index() as u8;
                    song.tracks.mixer.push(Timed {
                        pos,
                        event: MixerEvent::ChannelDist(ch, on),
                    });
                }
            }
            18 => song.tracks.dist.push(Timed {
                pos,
                event: DistEvent::Enable(val != 0),
            }),
            19 => song.tracks.delay.push(Timed {
                pos,
                event: DelayEvent::Steps(DelaySteps::clamped(val)),
            }),
            20 => song.tracks.delay.push(Timed {
                pos,
                event: DelayEvent::Feedback(Knob::clamped(val)),
            }),
            21 => song.tracks.delay.push(Timed {
                pos,
                event: DelayEvent::Pan(Knob::clamped(val)),
            }),
            22 => song.tracks.delay.push(Timed {
                pos,
                event: DelayEvent::Enable(val != 0),
            }),
            23 => song.tracks.delay.push(Timed {
                pos,
                event: DelayEvent::Grid(DelayGrid::from_flag(val)),
            }),
            24 => song.tracks.pcf.push(Timed {
                pos,
                event: PcfEvent::Cutoff(Knob::clamped(val)),
            }),
            25 => song.tracks.pcf.push(Timed {
                pos,
                event: PcfEvent::Resonance(Knob::clamped(val)),
            }),
            26 => song.tracks.pcf.push(Timed {
                pos,
                event: PcfEvent::EnvAmount(Knob::clamped(val)),
            }),
            27 => song.tracks.pcf.push(Timed {
                pos,
                event: PcfEvent::EnvPattern(Knob::clamped(val)),
            }),
            28 => song.tracks.pcf.push(Timed {
                pos,
                event: PcfEvent::EnvDecay(Knob::clamped(val)),
            }),
            29 => song.tracks.pcf.push(Timed {
                pos,
                event: PcfEvent::Mode(PcfMode::from_flag(val)),
            }),
            30 => song.tracks.pcf.push(Timed {
                pos,
                event: PcfEvent::Enable(val != 0),
            }),
            31 => song.tracks.mixer.push(Timed {
                pos,
                event: MixerEvent::PcfTarget(PcfTarget::from_v1_code(val)),
            }),
            _ => {}
        },
        _ => {}
    }
}

fn decode_1x_808_cc(cc: u8, val: u8) -> Option<Tr808Event> {
    match cc {
        16 => Some(Tr808Event::Accent(Knob::clamped(val))),
        17 => Some(Tr808Event::Knob(Tr808Knob::BdLevel, Knob::clamped(val))),
        18 => Some(Tr808Event::Knob(Tr808Knob::BdTone, Knob::clamped(val))),
        19 => Some(Tr808Event::Knob(Tr808Knob::BdDecay, Knob::clamped(val))),
        20 => Some(Tr808Event::Knob(Tr808Knob::SdLevel, Knob::clamped(val))),
        21 => Some(Tr808Event::Knob(Tr808Knob::SdTone, Knob::clamped(val))),
        22 => Some(Tr808Event::Knob(Tr808Knob::SdSnappy, Knob::clamped(val))),
        23 => Some(Tr808Event::Knob(Tr808Knob::LtLevel, Knob::clamped(val))),
        24 => Some(Tr808Event::Knob(
            Tr808Knob::LtTune,
            Knob::from_1x_signed_tom(val),
        )),
        25 => Some(Tr808Event::Selector(
            Selector808::LowTom,
            SelectorChoice::from_flag(val),
        )),
        26 => Some(Tr808Event::Knob(Tr808Knob::MtLevel, Knob::clamped(val))),
        27 => Some(Tr808Event::Knob(
            Tr808Knob::MtTune,
            Knob::from_1x_signed_tom(val),
        )),
        28 => Some(Tr808Event::Selector(
            Selector808::MidTom,
            SelectorChoice::from_flag(val),
        )),
        29 => Some(Tr808Event::Knob(Tr808Knob::HtLevel, Knob::clamped(val))),
        30 => Some(Tr808Event::Knob(
            Tr808Knob::HtTune,
            Knob::from_1x_signed_tom(val),
        )),
        31 => Some(Tr808Event::Selector(
            Selector808::HighTom,
            SelectorChoice::from_flag(val),
        )),
        32 => Some(Tr808Event::Knob(Tr808Knob::RsLevel, Knob::clamped(val))),
        33 => Some(Tr808Event::Selector(
            Selector808::Rimshot,
            SelectorChoice::from_flag(val),
        )),
        34 => Some(Tr808Event::Knob(Tr808Knob::CpLevel, Knob::clamped(val))),
        35 => Some(Tr808Event::Selector(
            Selector808::Clap,
            SelectorChoice::from_flag(val),
        )),
        36 => Some(Tr808Event::Knob(Tr808Knob::CbLevel, Knob::clamped(val))),
        37 => Some(Tr808Event::Knob(Tr808Knob::CyLevel, Knob::clamped(val))),
        38 => Some(Tr808Event::Knob(Tr808Knob::CyTone, Knob::clamped(val))),
        39 => Some(Tr808Event::Knob(Tr808Knob::CyDecay, Knob::clamped(val))),
        40 => Some(Tr808Event::Knob(Tr808Knob::OhLevel, Knob::clamped(val))),
        41 => Some(Tr808Event::Knob(Tr808Knob::OhDecay, Knob::clamped(val))),
        42 => Some(Tr808Event::Knob(Tr808Knob::ChLevel, Knob::clamped(val))),
        _ => None,
    }
}
