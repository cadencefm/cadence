//! ReBirth 2.0 IFF (`CAT ... RB40`, file versions 4.0, 4.1, and 4.2) binary parser.

use crate::song::{
    decode_zstring, read_u32_be, Channel, CompEvent, CompInit, CompTarget, DelayEvent, DelayGrid,
    DelayInit, DelaySteps, DistEvent, DistInit, DrumHit808, DrumHit909, Knob, MixerChannelInit,
    MixerEvent, NoteOffset, PatternSlot, PcfEvent, PcfInit, PcfMode, PcfTarget, RbsSong,
    Selector808, SelectorChoice, StepCount, Tb303Device, Tb303Event, Tb303Knob, Tb303Pattern,
    Tb303Step, Timed, Tr808Event, Tr808Knob, Tr808Pattern, Tr808Step, Tr909Event, Tr909Knob,
    Tr909Pattern, Tr909Step, TrackPos, Waveform303, PATTERN_COUNT, TICKS_PER_BAR,
};
use crate::{Chunk, Container, Fault, Version};

const IFF: Container = Container::Iff;

const fn chunk_for_tag(tag: &[u8; 4]) -> Option<Chunk> {
    match tag {
        b"HEAD" => Some(Chunk::Head),
        b"GLOB" => Some(Chunk::Glob),
        b"MIXR" => Some(Chunk::Mixr),
        b"DELY" => Some(Chunk::Dely),
        b"PCF " => Some(Chunk::Pcf),
        b"DIST" => Some(Chunk::Dist),
        b"COMP" => Some(Chunk::Comp),
        b"303 " => Some(Chunk::Tb303),
        b"808 " => Some(Chunk::Tr808),
        b"909 " => Some(Chunk::Tr909),
        b"TRAK" => Some(Chunk::Trak),
        _ => None,
    }
}

/// Validate the outer `CAT .... RB40` container header and return the body slice after `"RB40"`.
fn rb40_body(bytes: &[u8]) -> Result<&[u8], Fault> {
    let Some(header) = bytes.get(0..12) else {
        return Err(Fault::Truncated {
            container: IFF,
            chunk: None,
        });
    };
    if header.get(8..12) != Some(b"RB40") {
        return Err(Fault::NotASong);
    }
    let total_size = read_u32_be(header, 4).ok_or(Fault::Truncated {
        container: IFF,
        chunk: None,
    })? as usize;
    if total_size < 4 {
        return Err(Fault::Malformed {
            container: IFF,
            chunk: None,
        });
    }
    let end = 8usize.checked_add(total_size).ok_or(Fault::Malformed {
        container: IFF,
        chunk: None,
    })?;
    let Some(body) = bytes.get(12..end) else {
        return Err(Fault::Truncated {
            container: IFF,
            chunk: None,
        });
    };
    Ok(body)
}

/// Strictly bounded IFF chunk iterator rejecting partial headers, overflow, and truncated payloads.
struct IffChunkIter<'a> {
    buf: &'a [u8],
    off: usize,
    scope: Option<Chunk>,
}

impl<'a> IffChunkIter<'a> {
    const fn new(buf: &'a [u8], scope: Option<Chunk>) -> Self {
        Self { buf, off: 0, scope }
    }
}

impl<'a> Iterator for IffChunkIter<'a> {
    type Item = Result<(&'a [u8; 4], &'a [u8]), Fault>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.off >= self.buf.len() {
            return None;
        }
        let Some(hdr_end) = self.off.checked_add(8) else {
            self.off = self.buf.len();
            return Some(Err(Fault::Malformed {
                container: IFF,
                chunk: self.scope,
            }));
        };
        let Some(hdr) = self.buf.get(self.off..hdr_end) else {
            self.off = self.buf.len();
            return Some(Err(Fault::Truncated {
                container: IFF,
                chunk: self.scope,
            }));
        };
        let Ok(tag): Result<&'a [u8; 4], _> = hdr.get(0..4).unwrap_or(&[]).try_into() else {
            self.off = self.buf.len();
            return Some(Err(Fault::Truncated {
                container: IFF,
                chunk: self.scope,
            }));
        };
        let chunk = chunk_for_tag(tag).or(self.scope);
        let Some(sz) = read_u32_be(hdr, 4).map(|v| v as usize) else {
            self.off = self.buf.len();
            return Some(Err(Fault::Truncated {
                container: IFF,
                chunk,
            }));
        };
        let Some(payload_end) = hdr_end.checked_add(sz) else {
            self.off = self.buf.len();
            return Some(Err(Fault::Malformed {
                container: IFF,
                chunk,
            }));
        };
        let Some(payload) = self.buf.get(hdr_end..payload_end) else {
            self.off = self.buf.len();
            return Some(Err(Fault::Truncated {
                container: IFF,
                chunk,
            }));
        };
        let pad = sz & 1;
        let Some(next_off) = payload_end.checked_add(pad) else {
            self.off = self.buf.len();
            return Some(Err(Fault::Malformed {
                container: IFF,
                chunk,
            }));
        };
        if next_off > self.buf.len() {
            self.off = self.buf.len();
            return Some(Err(Fault::Truncated {
                container: IFF,
                chunk,
            }));
        }
        self.off = next_off;
        Some(Ok((tag, payload)))
    }
}

#[inline]
fn byte_at(slice: &[u8], index: usize, chunk: Chunk) -> Result<u8, Fault> {
    slice.get(index).copied().ok_or(Fault::Truncated {
        container: IFF,
        chunk: Some(chunk),
    })
}

/// Parse a ReBirth 2.0 IFF byte slice (`CAT ... RB40`, versions 4.0, 4.1, and 4.2).
pub(crate) fn parse(bytes: &[u8]) -> Result<RbsSong, Fault> {
    let body = rb40_body(bytes)?;

    let mut version: Option<Version> = None;
    let mut glob: Option<&[u8]> = None;
    let mut title = String::new();
    let mut devl_slice: Option<&[u8]> = None;
    let mut trkl_slice: Option<&[u8]> = None;

    for item in IffChunkIter::new(body, None) {
        let (tag, payload) = item?;
        match tag {
            b"HEAD" => {
                if payload.len() < 10 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Head),
                    });
                }
                if payload.get(0..5) != Some(b"[T[T\xBC") {
                    return Err(Fault::Malformed {
                        container: IFF,
                        chunk: Some(Chunk::Head),
                    });
                }
                let ver = Version {
                    major: byte_at(payload, 5, Chunk::Head)?,
                    minor: byte_at(payload, 6, Chunk::Head)?,
                    revision: byte_at(payload, 7, Chunk::Head)?,
                };
                if ver.major != 4 || ver.minor > 2 {
                    return Err(Fault::UnsupportedVersion {
                        container: IFF,
                        version: ver,
                    });
                }
                version = Some(ver);
            }
            b"GLOB" => {
                if payload.len() < 483 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Glob),
                    });
                }
                glob = Some(payload);
            }
            b"USRI" => {
                let raw = payload.get(0..41).unwrap_or(payload);
                title = decode_zstring(raw);
            }
            b"CAT " => {
                let Some(kind) = payload.get(0..4) else {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: None,
                    });
                };
                let rest = payload.get(4..).unwrap_or(&[]);
                if kind == b"DEVL" {
                    devl_slice = Some(rest);
                } else if kind == b"TRKL" {
                    trkl_slice = Some(rest);
                }
            }
            _ => {}
        }
    }

    let version = version.ok_or(Fault::Missing {
        container: IFF,
        chunk: Chunk::Head,
    })?;
    let glob_payload = glob.ok_or(Fault::Missing {
        container: IFF,
        chunk: Chunk::Glob,
    })?;

    let mut song = RbsSong::new_v2(version);
    song.title = title;
    song.song_mode = byte_at(glob_payload, 0, Chunk::Glob)? != 0;
    song.loop_on = byte_at(glob_payload, 1, Chunk::Glob)? != 0;
    song.bpm_millis = read_u32_be(glob_payload, 2).ok_or(Fault::Truncated {
        container: IFF,
        chunk: Some(Chunk::Glob),
    })?;
    song.loop_start_bar = read_u32_be(glob_payload, 6).ok_or(Fault::Truncated {
        container: IFF,
        chunk: Some(Chunk::Glob),
    })? / TICKS_PER_BAR;
    song.loop_end_bar = read_u32_be(glob_payload, 10).ok_or(Fault::Truncated {
        container: IFF,
        chunk: Some(Chunk::Glob),
    })? / TICKS_PER_BAR;
    song.shuffle = Knob::clamped(byte_at(glob_payload, 14, Chunk::Glob)?);
    song.vintage = version.minor >= 2 && byte_at(glob_payload, 482, Chunk::Glob)? != 0;

    if let Some(devl) = devl_slice {
        parse_devl(devl, &mut song)?;
    }
    if let Some(trkl) = trkl_slice {
        parse_trkl(trkl, &mut song)?;
    }

    Ok(song)
}

fn parse_devl(buf: &[u8], song: &mut RbsSong) -> Result<(), Fault> {
    let is_4_0 = song.version.major == 4 && song.version.minor == 0;
    let is_4_1 = song.version.major == 4 && song.version.minor == 1;
    let pre_4_2 = song.version.minor < 2;

    let mut tb303_seen = 0usize;
    for item in IffChunkIter::new(buf, Some(Chunk::Devl)) {
        let (tag, p) = item?;
        match tag {
            b"MIXR" => parse_mixr(p, is_4_0, is_4_1, song)?,
            b"DELY" => {
                if p.len() < 5 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Dely),
                    });
                }
                song.delay = DelayInit {
                    enabled: byte_at(p, 0, Chunk::Dely)? != 0,
                    steps: DelaySteps::clamped(byte_at(p, 1, Chunk::Dely)?),
                    grid: DelayGrid::from_flag(byte_at(p, 2, Chunk::Dely)?),
                    feedback: Knob::clamped(byte_at(p, 3, Chunk::Dely)?),
                    pan: Knob::clamped(byte_at(p, 4, Chunk::Dely)?),
                };
            }
            b"PCF " => {
                if p.len() < 7 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Pcf),
                    });
                }
                song.pcf = PcfInit {
                    enabled: byte_at(p, 0, Chunk::Pcf)? != 0,
                    cutoff: Knob::clamped(byte_at(p, 1, Chunk::Pcf)?),
                    resonance: Knob::clamped(byte_at(p, 2, Chunk::Pcf)?),
                    env_amount: Knob::clamped(byte_at(p, 3, Chunk::Pcf)?),
                    env_pattern: Knob::clamped(byte_at(p, 4, Chunk::Pcf)?),
                    env_decay: Knob::clamped(byte_at(p, 5, Chunk::Pcf)?),
                    mode: PcfMode::from_flag(byte_at(p, 6, Chunk::Pcf)?),
                };
            }
            b"DIST" => {
                if p.len() < 3 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Dist),
                    });
                }
                song.dist = DistInit {
                    enabled: byte_at(p, 0, Chunk::Dist)? != 0,
                    amount: Knob::clamped(byte_at(p, 1, Chunk::Dist)?),
                    shape: Knob::clamped(byte_at(p, 2, Chunk::Dist)?),
                };
            }
            b"COMP" => {
                if p.len() < 3 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Comp),
                    });
                }
                song.comp = CompInit {
                    enabled: byte_at(p, 0, Chunk::Comp)? != 0,
                    amount: Knob::clamped(byte_at(p, 1, Chunk::Comp)?),
                    threshold: Knob::clamped(byte_at(p, 2, Chunk::Comp)?),
                };
            }
            b"303 " => {
                if p.len() < 1097 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Tb303),
                    });
                }
                if let Some(dev) = song.tb303.get_mut(tb303_seen) {
                    parse_tb303_chunk(p, dev)?;
                    tb303_seen += 1;
                }
            }
            b"808 " => {
                if p.len() < 6238 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Tr808),
                    });
                }
                parse_tr808_chunk(p, pre_4_2, song)?;
            }
            b"909 " => {
                if p.len() < 6239 {
                    return Err(Fault::Truncated {
                        container: IFF,
                        chunk: Some(Chunk::Tr909),
                    });
                }
                parse_tr909_chunk(p, song)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_mixr(p: &[u8], is_4_0: bool, is_4_1: bool, song: &mut RbsSong) -> Result<(), Fault> {
    if p.len() < 64 {
        return Err(Fault::Truncated {
            container: IFF,
            chunk: Some(Chunk::Mixr),
        });
    }
    song.mixer.master_level = Knob::clamped(byte_at(p, 0, Chunk::Mixr)?);
    if is_4_0 {
        song.mixer.comp_target = if byte_at(p, 1, Chunk::Mixr)? != 0 {
            CompTarget::Master
        } else {
            CompTarget::Off
        };
        song.mixer.pcf_target = PcfTarget::Off;
        for ch in Channel::ALL {
            let base = 16 + 12 * ch.index();
            if let Some(slot) = song.mixer.channels.get_mut(ch.index()) {
                *slot = MixerChannelInit {
                    enabled: true,
                    level: Knob::clamped(byte_at(p, base + 1, Chunk::Mixr)?),
                    pan: Knob::clamped(byte_at(p, base + 2, Chunk::Mixr)?),
                    delay_send: Knob::clamped(byte_at(p, base + 3, Chunk::Mixr)?),
                    dist_on: byte_at(p, base + 4, Chunk::Mixr)? != 0,
                };
            }
            if byte_at(p, base + 5, Chunk::Mixr)? != 0 {
                song.mixer.pcf_target = PcfTarget::Channel(ch);
            }
            if byte_at(p, base + 6, Chunk::Mixr)? != 0 {
                song.mixer.comp_target = CompTarget::Channel(ch);
            }
        }
    } else {
        song.mixer.comp_target =
            CompTarget::from_v2_code(byte_at(p, 1, Chunk::Mixr)?.min(5)).unwrap_or(CompTarget::Off);
        song.mixer.pcf_target =
            PcfTarget::from_v2_code(byte_at(p, 2, Chunk::Mixr)?.min(4)).unwrap_or(PcfTarget::Off);
        for ch in Channel::ALL {
            let base = 16 + 12 * ch.index();
            if let Some(slot) = song.mixer.channels.get_mut(ch.index()) {
                *slot = MixerChannelInit {
                    enabled: is_4_1 || byte_at(p, base, Chunk::Mixr)? != 0,
                    level: Knob::clamped(byte_at(p, base + 1, Chunk::Mixr)?),
                    pan: Knob::clamped(byte_at(p, base + 2, Chunk::Mixr)?),
                    delay_send: Knob::clamped(byte_at(p, base + 3, Chunk::Mixr)?),
                    dist_on: byte_at(p, base + 4, Chunk::Mixr)? != 0,
                };
            }
        }
    }
    Ok(())
}

fn parse_tb303_chunk(p: &[u8], dev: &mut Tb303Device) -> Result<(), Fault> {
    dev.enabled = byte_at(p, 0, Chunk::Tb303)? != 0;
    dev.pattern = PatternSlot::clamped(byte_at(p, 1, Chunk::Tb303)?);
    dev.tune = Knob::clamped(byte_at(p, 2, Chunk::Tb303)?);
    dev.cutoff = Knob::clamped(byte_at(p, 3, Chunk::Tb303)?);
    dev.resonance = Knob::clamped(byte_at(p, 4, Chunk::Tb303)?);
    dev.env_mod = Knob::clamped(byte_at(p, 5, Chunk::Tb303)?);
    dev.decay = Knob::clamped(byte_at(p, 6, Chunk::Tb303)?);
    dev.accent = Knob::clamped(byte_at(p, 7, Chunk::Tb303)?);
    dev.waveform = Waveform303::from_flag(byte_at(p, 8, Chunk::Tb303)?);

    for pat_idx in 0..PATTERN_COUNT {
        let base = 9 + pat_idx * 34;
        let mut steps = [Tb303Step::default(); 16];
        for (step_idx, step) in steps.iter_mut().enumerate() {
            let s_off = base + 2 + step_idx * 2;
            let note = NoteOffset::clamped(byte_at(p, s_off, Chunk::Tb303)?);
            let flags = byte_at(p, s_off + 1, Chunk::Tb303)?;
            *step = Tb303Step {
                note,
                slide: flags & 0x01 != 0,
                accent: flags & 0x02 != 0,
                up: flags & 0x04 != 0,
                down: flags & 0x08 != 0,
                rest: flags & 0x10 != 0,
            };
        }
        if let Some(slot) = dev.patterns.get_mut(pat_idx) {
            *slot = Tb303Pattern {
                shuffle: byte_at(p, base, Chunk::Tb303)? != 0,
                length: StepCount::clamped(byte_at(p, base + 1, Chunk::Tb303)?),
                steps,
            };
        }
    }
    Ok(())
}

/// Mapping from `808 ` chunk parameter indices `3..=28` (excluding selectors) to [`Tr808Knob`].
const TR808_PARAM_KNOBS: [(usize, Tr808Knob, bool); Tr808Knob::COUNT] = [
    (3, Tr808Knob::BdLevel, false),
    (4, Tr808Knob::BdTone, false),
    (5, Tr808Knob::BdDecay, false),
    (6, Tr808Knob::SdLevel, false),
    (7, Tr808Knob::SdTone, false),
    (8, Tr808Knob::SdSnappy, false),
    (9, Tr808Knob::LtLevel, false),
    (10, Tr808Knob::LtTune, true),
    (12, Tr808Knob::MtLevel, false),
    (13, Tr808Knob::MtTune, true),
    (15, Tr808Knob::HtLevel, false),
    (16, Tr808Knob::HtTune, true),
    (18, Tr808Knob::RsLevel, false),
    (20, Tr808Knob::CpLevel, false),
    (22, Tr808Knob::CbLevel, false),
    (23, Tr808Knob::CyLevel, false),
    (24, Tr808Knob::CyTone, false),
    (25, Tr808Knob::CyDecay, false),
    (26, Tr808Knob::OhLevel, false),
    (27, Tr808Knob::OhDecay, false),
    (28, Tr808Knob::ChLevel, false),
];

const TR808_PARAM_SELECTORS: [(usize, Selector808); 5] = [
    (11, Selector808::LowTom),
    (14, Selector808::MidTom),
    (17, Selector808::HighTom),
    (19, Selector808::Rimshot),
    (21, Selector808::Clap),
];

fn parse_tr808_chunk(p: &[u8], pre_4_2: bool, song: &mut RbsSong) -> Result<(), Fault> {
    let dev = &mut song.tr808;
    dev.enabled = byte_at(p, 0, Chunk::Tr808)? != 0;
    dev.pattern = PatternSlot::clamped(byte_at(p, 1, Chunk::Tr808)?);
    dev.accent = Knob::clamped(byte_at(p, 2, Chunk::Tr808)?);

    for (idx, knob, is_tom_tune) in TR808_PARAM_KNOBS {
        let raw = byte_at(p, idx, Chunk::Tr808)?;
        let val = if pre_4_2 && is_tom_tune {
            Knob::from_pre_42_tom(raw)
        } else {
            Knob::clamped(raw)
        };
        if let Some(slot) = dev.knobs.get_mut(knob.index()) {
            *slot = val;
        }
    }
    for (idx, sel) in TR808_PARAM_SELECTORS {
        if let Some(slot) = dev.selectors.get_mut(sel.index()) {
            *slot = SelectorChoice::from_flag(byte_at(p, idx, Chunk::Tr808)?);
        }
    }

    for pat_idx in 0..PATTERN_COUNT {
        let base = 30 + pat_idx * 194;
        let mut steps = [Tr808Step::default(); 16];
        for (step_idx, step) in steps.iter_mut().enumerate() {
            let s_off = base + 2 + step_idx * 12;
            step.accent = byte_at(p, s_off, Chunk::Tr808)? != 0;
            for (v, cell) in step.voices.iter_mut().enumerate() {
                *cell = DrumHit808::from_flag(byte_at(p, s_off + 1 + v, Chunk::Tr808)?);
            }
        }
        if let Some(slot) = dev.patterns.get_mut(pat_idx) {
            *slot = Tr808Pattern {
                shuffle: byte_at(p, base, Chunk::Tr808)? != 0,
                length: StepCount::clamped(byte_at(p, base + 1, Chunk::Tr808)?),
                steps,
            };
        }
    }
    Ok(())
}

const TR909_PARAM_KNOBS: [(usize, Tr909Knob); Tr909Knob::COUNT] = [
    (3, Tr909Knob::BdLevel),
    (4, Tr909Knob::BdTune),
    (5, Tr909Knob::BdAttack),
    (6, Tr909Knob::BdDecay),
    (7, Tr909Knob::SdLevel),
    (8, Tr909Knob::SdTune),
    (9, Tr909Knob::SdTone),
    (10, Tr909Knob::SdSnappy),
    (11, Tr909Knob::LtLevel),
    (12, Tr909Knob::LtTune),
    (13, Tr909Knob::LtDecay),
    (14, Tr909Knob::MtLevel),
    (15, Tr909Knob::MtTune),
    (16, Tr909Knob::MtDecay),
    (17, Tr909Knob::HtLevel),
    (18, Tr909Knob::HtTune),
    (19, Tr909Knob::HtDecay),
    (20, Tr909Knob::RsLevel),
    (21, Tr909Knob::CpLevel),
    (22, Tr909Knob::HhLevel),
    (23, Tr909Knob::ChDecay),
    (24, Tr909Knob::OhDecay),
    (25, Tr909Knob::CrLevel),
    (26, Tr909Knob::CrTune),
    (27, Tr909Knob::RdLevel),
    (28, Tr909Knob::RdTune),
];

fn parse_tr909_chunk(p: &[u8], song: &mut RbsSong) -> Result<(), Fault> {
    let Some(dev) = song.tr909.as_mut() else {
        return Ok(());
    };
    dev.enabled = byte_at(p, 0, Chunk::Tr909)? != 0;
    dev.pattern = PatternSlot::clamped(byte_at(p, 1, Chunk::Tr909)?);
    dev.accent = Knob::clamped(byte_at(p, 2, Chunk::Tr909)?);
    dev.flam = Knob::clamped(byte_at(p, 29, Chunk::Tr909)?);

    for (idx, knob) in TR909_PARAM_KNOBS {
        if let Some(slot) = dev.knobs.get_mut(knob.index()) {
            *slot = Knob::clamped(byte_at(p, idx, Chunk::Tr909)?);
        }
    }

    for pat_idx in 0..PATTERN_COUNT {
        // 30 param bytes + 1 reserved byte = patterns begin at offset 31.
        let base = 31 + pat_idx * 194;
        let mut steps = [Tr909Step::default(); 16];
        for (step_idx, step) in steps.iter_mut().enumerate() {
            let s_off = base + 2 + step_idx * 12;
            step.accent = byte_at(p, s_off, Chunk::Tr909)? != 0;
            for (v, cell) in step.voices.iter_mut().enumerate() {
                *cell = DrumHit909::from_byte(byte_at(p, s_off + 1 + v, Chunk::Tr909)?);
            }
        }
        if let Some(slot) = dev.patterns.get_mut(pat_idx) {
            *slot = Tr909Pattern {
                shuffle: byte_at(p, base, Chunk::Tr909)? != 0,
                length: StepCount::clamped(byte_at(p, base + 1, Chunk::Tr909)?),
                steps,
            };
        }
    }
    Ok(())
}

fn parse_trkl(buf: &[u8], song: &mut RbsSong) -> Result<(), Fault> {
    let is_4_0 = song.version.major == 4 && song.version.minor == 0;
    let pre_4_2 = song.version.minor < 2;

    let mut track_idx = 0usize;
    for item in IffChunkIter::new(buf, Some(Chunk::Trkl)) {
        let (tag, payload) = item?;
        if tag != b"TRAK" {
            continue;
        }
        if track_idx < 9 {
            parse_single_trak(payload, track_idx, is_4_0, pre_4_2, song)?;
        }
        track_idx += 1;
    }
    song.tracks.sort_all();
    Ok(())
}

/// Decode one `TRAK` chunk's `(delta_vlq, ctrl, val)` stream into the matching typed track.
fn parse_single_trak(
    payload: &[u8],
    track_idx: usize,
    is_4_0: bool,
    pre_4_2: bool,
    song: &mut RbsSong,
) -> Result<(), Fault> {
    let count = read_u32_be(payload, 0).ok_or(Fault::Truncated {
        container: IFF,
        chunk: Some(Chunk::Trak),
    })? as usize;

    // Every event consumes at least 3 bytes (1-byte VLQ + ctrl + val).
    let max_possible = payload.len().saturating_sub(4) / 3;
    if count > max_possible {
        return Err(Fault::Truncated {
            container: IFF,
            chunk: Some(Chunk::Trak),
        });
    }

    let mut cursor = 4usize;
    let mut abs_pos: u32 = 0;
    let mut last_comp_pos: i64 = 0;
    let mut last_pcf_pos: i64 = 0;

    for _ in 0..count {
        // Up to 5-byte MIDI VLQ keeping low 32 bits (covers wrapping 32-bit backward deltas).
        let mut delta: u32 = 0;
        let mut vlq_bytes = 0u8;
        loop {
            let byte = byte_at(payload, cursor, Chunk::Trak)?;
            cursor += 1;
            vlq_bytes += 1;
            if vlq_bytes > 5 {
                return Err(Fault::Malformed {
                    container: IFF,
                    chunk: Some(Chunk::Trak),
                });
            }
            delta = (delta.wrapping_shl(7)) | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                break;
            }
        }
        let ctrl = byte_at(payload, cursor, Chunk::Trak)?;
        let val = byte_at(payload, cursor + 1, Chunk::Trak)?;
        cursor += 2;

        let candidate_pos = abs_pos.wrapping_add(delta);
        if track_idx == 0 && is_4_0 {
            let remapped = remap_v40_mixer(
                ctrl,
                val,
                candidate_pos,
                &mut last_comp_pos,
                &mut last_pcf_pos,
            );
            let Some(pos) = TrackPos::try_new(candidate_pos) else {
                continue;
            };
            abs_pos = candidate_pos;
            if let Some(ev) = remapped.and_then(|(c, v)| decode_mixer_event(c, v, true)) {
                song.tracks.mixer.push(Timed { pos, event: ev });
            }
            continue;
        }

        let Some(pos) = TrackPos::try_new(candidate_pos) else {
            continue;
        };
        abs_pos = candidate_pos;

        match track_idx {
            0 => {
                if let Some(ev) = decode_mixer_event(ctrl, val, pre_4_2) {
                    song.tracks.mixer.push(Timed { pos, event: ev });
                }
            }
            1 | 2 => {
                if let Some(ev) = decode_tb303_event(ctrl, val) {
                    if let Some(track) = song.tracks.tb303.get_mut(track_idx - 1) {
                        track.push(Timed { pos, event: ev });
                    }
                }
            }
            3 => {
                if let Some(ev) = decode_tr808_event(ctrl, val, pre_4_2) {
                    song.tracks.tr808.push(Timed { pos, event: ev });
                }
            }
            4 => {
                if let Some(ev) = decode_tr909_event(ctrl, val) {
                    song.tracks.tr909.push(Timed { pos, event: ev });
                }
            }
            5 => {
                if let Some(ev) = decode_delay_event(ctrl, val) {
                    song.tracks.delay.push(Timed { pos, event: ev });
                }
            }
            6 => {
                if let Some(ev) = decode_dist_event(ctrl, val) {
                    song.tracks.dist.push(Timed { pos, event: ev });
                }
            }
            7 => {
                if let Some(ev) = decode_pcf_event(ctrl, val) {
                    song.tracks.pcf.push(Timed { pos, event: ev });
                }
            }
            8 => {
                if let Some(ev) = decode_comp_event(ctrl, val) {
                    song.tracks.comp.push(Timed { pos, event: ev });
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Remap ReBirth 4.0 mixer track controller IDs into canonical v4.2 mixer IDs while
/// respecting simultaneous PCF/Compressor switch precedence.
fn remap_v40_mixer(
    ctrl: u8,
    val: u8,
    candidate_pos: u32,
    last_comp_pos: &mut i64,
    last_pcf_pos: &mut i64,
) -> Option<(u8, u8)> {
    match ctrl {
        1 => {
            if val != 0 {
                *last_comp_pos = i64::from(candidate_pos);
                Some((1, 1))
            } else if i64::from(candidate_pos) > *last_comp_pos {
                *last_comp_pos = i64::from(candidate_pos);
                Some((1, 0))
            } else {
                None
            }
        }
        4..=34 => {
            let c = (ctrl - 4) / 8;
            let sub = (ctrl - 4) % 8;
            match sub {
                0 => None, // v4.0 had no per-channel mixer mute switches
                1..=4 => Some((5 + 6 * c + sub, val)),
                5 => {
                    if val != 0 {
                        *last_pcf_pos = i64::from(candidate_pos);
                        Some((2, c + 1))
                    } else if i64::from(candidate_pos) > *last_pcf_pos {
                        *last_pcf_pos = i64::from(candidate_pos);
                        Some((2, 0))
                    } else {
                        None
                    }
                }
                6 => {
                    if val != 0 {
                        *last_comp_pos = i64::from(candidate_pos);
                        Some((1, c + 2))
                    } else if i64::from(candidate_pos) > *last_comp_pos {
                        *last_comp_pos = i64::from(candidate_pos);
                        Some((1, 0))
                    } else {
                        None
                    }
                }
                _ => Some((ctrl, val)),
            }
        }
        _ => Some((ctrl, val)),
    }
}

fn decode_bool(val: u8) -> Option<bool> {
    match val {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn decode_mixer_event(ctrl: u8, val: u8, pre_4_2: bool) -> Option<MixerEvent> {
    match ctrl {
        0 => Some(MixerEvent::MasterLevel(Knob::try_new(val)?)),
        1 => Some(MixerEvent::CompTarget(CompTarget::from_v2_code(val)?)),
        2 => Some(MixerEvent::PcfTarget(PcfTarget::from_v2_code(val)?)),
        5..=28 => {
            let ch = Channel::from_index(usize::from((ctrl - 5) / 6))?;
            let sub = (ctrl - 5) % 6;
            match sub {
                // Per-channel mixer enable/mute switches were introduced in v4.2.
                0 if !pre_4_2 => Some(MixerEvent::ChannelEnable(ch, decode_bool(val)?)),
                1 => Some(MixerEvent::ChannelLevel(ch, Knob::try_new(val)?)),
                2 => Some(MixerEvent::ChannelPan(ch, Knob::try_new(val)?)),
                3 => Some(MixerEvent::ChannelSend(ch, Knob::try_new(val)?)),
                4 => Some(MixerEvent::ChannelDist(ch, decode_bool(val)?)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn decode_tb303_event(ctrl: u8, val: u8) -> Option<Tb303Event> {
    match ctrl {
        0 => Some(Tb303Event::Enable(decode_bool(val)?)),
        1 => Some(Tb303Event::Pattern(PatternSlot::try_new(val)?)),
        2 => Some(Tb303Event::Knob(Tb303Knob::Tune, Knob::try_new(val)?)),
        3 => Some(Tb303Event::Knob(Tb303Knob::Cutoff, Knob::try_new(val)?)),
        4 => Some(Tb303Event::Knob(Tb303Knob::Resonance, Knob::try_new(val)?)),
        5 => Some(Tb303Event::Knob(Tb303Knob::EnvMod, Knob::try_new(val)?)),
        6 => Some(Tb303Event::Knob(Tb303Knob::Decay, Knob::try_new(val)?)),
        7 => Some(Tb303Event::Knob(Tb303Knob::Accent, Knob::try_new(val)?)),
        8 => Some(Tb303Event::Waveform(Waveform303::from_flag(u8::from(
            decode_bool(val)?,
        )))),
        _ => None,
    }
}

fn decode_tr808_event(ctrl: u8, val: u8, pre_4_2: bool) -> Option<Tr808Event> {
    match ctrl {
        0 => Some(Tr808Event::Enable(decode_bool(val)?)),
        1 => Some(Tr808Event::Pattern(PatternSlot::try_new(val)?)),
        2 => Some(Tr808Event::Accent(Knob::try_new(val)?)),
        11 => Some(Tr808Event::Selector(
            Selector808::LowTom,
            SelectorChoice::from_flag(Knob::try_new(val)?.get()),
        )),
        14 => Some(Tr808Event::Selector(
            Selector808::MidTom,
            SelectorChoice::from_flag(Knob::try_new(val)?.get()),
        )),
        17 => Some(Tr808Event::Selector(
            Selector808::HighTom,
            SelectorChoice::from_flag(Knob::try_new(val)?.get()),
        )),
        19 => Some(Tr808Event::Selector(
            Selector808::Rimshot,
            SelectorChoice::from_flag(Knob::try_new(val)?.get()),
        )),
        21 => Some(Tr808Event::Selector(
            Selector808::Clap,
            SelectorChoice::from_flag(Knob::try_new(val)?.get()),
        )),
        _ => {
            let &(_, knob, is_tom_tune) = TR808_PARAM_KNOBS
                .iter()
                .find(|&&(idx, _, _)| idx == usize::from(ctrl))?;
            let mapped = if pre_4_2 && is_tom_tune {
                (val / 2).saturating_add(32)
            } else {
                val
            };
            Some(Tr808Event::Knob(knob, Knob::try_new(mapped)?))
        }
    }
}

fn decode_tr909_event(ctrl: u8, val: u8) -> Option<Tr909Event> {
    match ctrl {
        0 => Some(Tr909Event::Enable(decode_bool(val)?)),
        1 => Some(Tr909Event::Pattern(PatternSlot::try_new(val)?)),
        2 => Some(Tr909Event::Accent(Knob::try_new(val)?)),
        29 => Some(Tr909Event::Flam(Knob::try_new(val)?)),
        _ => {
            let &(_, knob) = TR909_PARAM_KNOBS
                .iter()
                .find(|&&(idx, _)| idx == usize::from(ctrl))?;
            Some(Tr909Event::Knob(knob, Knob::try_new(val)?))
        }
    }
}

fn decode_delay_event(ctrl: u8, val: u8) -> Option<DelayEvent> {
    match ctrl {
        0 => Some(DelayEvent::Enable(decode_bool(val)?)),
        1 => Some(DelayEvent::Steps(DelaySteps::try_new(val)?)),
        2 => Some(DelayEvent::Grid(DelayGrid::from_flag(u8::from(
            decode_bool(val)?,
        )))),
        3 => Some(DelayEvent::Feedback(Knob::try_new(val)?)),
        4 => Some(DelayEvent::Pan(Knob::try_new(val)?)),
        _ => None,
    }
}

fn decode_dist_event(ctrl: u8, val: u8) -> Option<DistEvent> {
    match ctrl {
        0 => Some(DistEvent::Enable(decode_bool(val)?)),
        1 => Some(DistEvent::Amount(Knob::try_new(val)?)),
        2 => Some(DistEvent::Shape(Knob::try_new(val)?)),
        _ => None,
    }
}

fn decode_pcf_event(ctrl: u8, val: u8) -> Option<PcfEvent> {
    match ctrl {
        0 => Some(PcfEvent::Enable(decode_bool(val)?)),
        1 => Some(PcfEvent::Cutoff(Knob::try_new(val)?)),
        2 => Some(PcfEvent::Resonance(Knob::try_new(val)?)),
        3 => Some(PcfEvent::EnvAmount(Knob::try_new(val)?)),
        4 => Some(PcfEvent::EnvPattern(Knob::try_new(val)?)),
        5 => Some(PcfEvent::EnvDecay(Knob::try_new(val)?)),
        6 => Some(PcfEvent::Mode(PcfMode::from_flag(u8::from(decode_bool(
            val,
        )?)))),
        _ => None,
    }
}

fn decode_comp_event(ctrl: u8, val: u8) -> Option<CompEvent> {
    match ctrl {
        0 => Some(CompEvent::Enable(decode_bool(val)?)),
        1 => Some(CompEvent::Amount(Knob::try_new(val)?)),
        2 => Some(CompEvent::Threshold(Knob::try_new(val)?)),
        _ => None,
    }
}
