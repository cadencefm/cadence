//! Self-contained synthetic test suite covering both ReBirth 2.0 IFF (v4.0/4.1/4.2) and
//! ReBirth 1.x SMF (`TinY` SysEx) containers, every device/pattern/mixer/effect/automation
//! feature, max-size songs, byte-by-byte truncation, fuzzing, and `cadence-eval` compilation.

use crate::calibration::{
    choice_value, delay_steps, drum_velocities, find_drum_zone_id, find_zone_sampler,
    resolve_tb303_targets, tb303_tune, tr909_flam_offset, TB303_ACCENT_VEL, TB303_NORMAL_VEL,
};
use crate::song::{DelayGrid, DelaySteps, Knob, POS_PER_BAR, TICKS_PER_BAR};
use crate::{import, Chunk, Container, Fault, Version, MAX_BYTES};
use cadence_eval::driven::Moment;
use cadence_eval::walk::Walk;
use cadence_id::{ModulationId, NodeId};
use cadence_model::address::{Address, Target};
use cadence_model::arrangement::SheetRef;
use cadence_model::material::kind::ValueUnit;
use cadence_model::material::node::{Body, Node};
use cadence_model::material::nodes;
use cadence_model::material::transform::Transform;
use cadence_model::project::{Edit, Project};
use cadence_music::curve::{Point, ValueMode};
use cadence_music::time::EndRule;
use cadence_notation::spec::Scale as SpecScale;
use cadence_notation::unit::Kept;
use cadence_sound::control::InstrumentParam;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::instrument::{drum_keys, ModuleKindTag, ModuleParam, ZoneParam};
use cadence_sound::mixer::{
    EffectKindTag, EffectParam, LiveFlags, MixerParam, StripParam, StripRef,
};

// ===========================================================================
// Synthetic IFF (ReBirth 2.0, v4.0 / v4.1 / v4.2) Binary Song Builder
// ===========================================================================

#[derive(Clone, Copy)]
struct Raw303Step {
    note: u8,
    slide: bool,
    accent: bool,
    up: bool,
    down: bool,
    rest: bool,
}

impl Default for Raw303Step {
    fn default() -> Self {
        Self {
            note: 0,
            slide: false,
            accent: false,
            up: false,
            down: false,
            rest: true,
        }
    }
}

#[derive(Clone)]
struct Raw303Pat {
    shuffle: bool,
    length: u8,
    steps: [Raw303Step; 16],
}

impl Default for Raw303Pat {
    fn default() -> Self {
        Self {
            shuffle: false,
            length: 16,
            steps: [Raw303Step::default(); 16],
        }
    }
}

#[derive(Clone)]
struct RawDrumPat {
    shuffle: bool,
    length: u8,
    /// `steps[step][0]` = accent, `steps[step][1..12]` = 11 voices.
    steps: [[u8; 12]; 16],
}

impl Default for RawDrumPat {
    fn default() -> Self {
        Self {
            shuffle: false,
            length: 16,
            steps: [[0; 12]; 16],
        }
    }
}

struct IffSongBuilder {
    version: (u8, u8, u8),
    title: String,
    song_mode: bool,
    loop_on: bool,
    bpm_millis: u32,
    loop_start_bar: u32,
    loop_end_bar: u32,
    shuffle: u8,
    vintage: bool,
    master_level: u8,
    comp_target: u8,
    pcf_target: u8,
    ch_enabled: [bool; 4],
    ch_level: [u8; 4],
    ch_pan: [u8; 4],
    ch_send: [u8; 4],
    ch_dist: [bool; 4],
    delay: [u8; 5],
    pcf: [u8; 7],
    dist: [u8; 3],
    comp: [u8; 3],
    tb303_params: [[u8; 9]; 2],
    tb303_pats: [Vec<Raw303Pat>; 2],
    tr808_params: [u8; 29],
    tr808_pats: Vec<RawDrumPat>,
    tr909_params: [u8; 30],
    tr909_pats: Vec<RawDrumPat>,
    /// Raw `(pos, ctrl, val)` per track `0..9`.
    tracks: [Vec<(u32, u8, u8)>; 9],
}

impl Default for IffSongBuilder {
    fn default() -> Self {
        Self {
            version: (4, 2, 0),
            title: "Synthetic Acid".into(),
            song_mode: true,
            loop_on: true,
            bpm_millis: 132_000,
            loop_start_bar: 0,
            loop_end_bar: 4,
            shuffle: 0,
            vintage: false,
            master_level: 100,
            comp_target: 0,
            pcf_target: 0,
            ch_enabled: [true; 4],
            ch_level: [100; 4],
            ch_pan: [64; 4],
            ch_send: [0; 4],
            ch_dist: [false; 4],
            delay: [1, 3, 1, 80, 64],
            pcf: [0, 70, 64, 40, 5, 90, 1],
            dist: [0, 70, 32],
            comp: [0, 70, 64],
            tb303_params: [
                [1, 0, 64, 50, 80, 60, 70, 64, 0],
                [1, 0, 64, 40, 70, 50, 80, 64, 1],
            ],
            tb303_pats: [
                vec![Raw303Pat::default(); 32],
                vec![Raw303Pat::default(); 32],
            ],
            tr808_params: [
                1, 0, 64, 100, 64, 64, 100, 64, 64, 100, 64, 1, 100, 64, 1, 100, 64, 1, 100, 1,
                100, 1, 100, 100, 64, 100, 100, 100, 100,
            ],
            tr808_pats: vec![RawDrumPat::default(); 32],
            tr909_params: [
                1, 0, 64, 100, 64, 64, 127, 100, 64, 64, 64, 100, 64, 127, 100, 64, 127, 100, 64,
                127, 100, 100, 100, 32, 127, 100, 64, 100, 64, 64,
            ],
            tr909_pats: vec![RawDrumPat::default(); 32],
            tracks: std::array::from_fn(|_| Vec::new()),
        }
    }
}

fn push_iff_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(tag);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    if payload.len() & 1 == 1 {
        out.push(0);
    }
}

fn push_vlq_u32(out: &mut Vec<u8>, mut val: u32) {
    let mut buf = [0u8; 5];
    let mut n = 0usize;
    buf[0] = (val & 0x7F) as u8;
    n += 1;
    val >>= 7;
    while val > 0 {
        buf[n] = ((val & 0x7F) as u8) | 0x80;
        n += 1;
        val >>= 7;
    }
    for i in (0..n).rev() {
        out.push(buf[i]);
    }
}

fn encode_trak_raw(events: &[(u32, u8, u8)]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&(events.len() as u32).to_be_bytes());
    let mut prev_pos: u32 = 0;
    for &(pos, ctrl, val) in events {
        let delta = pos.wrapping_sub(prev_pos);
        push_vlq_u32(&mut payload, delta);
        payload.push(ctrl);
        payload.push(val);
        prev_pos = pos;
    }
    payload
}

impl IffSongBuilder {
    fn new() -> Self {
        Self::default()
    }

    fn build(&self) -> Vec<u8> {
        let mut head = vec![0u8; 10];
        head[0..4].copy_from_slice(b"[T[T");
        head[4] = 0xBC;
        head[5] = self.version.0;
        head[6] = self.version.1;
        head[7] = self.version.2;

        let mut glob = vec![0u8; 483];
        glob[0] = u8::from(self.song_mode);
        glob[1] = u8::from(self.loop_on);
        glob[2..6].copy_from_slice(&self.bpm_millis.to_be_bytes());
        glob[6..10].copy_from_slice(&(self.loop_start_bar * TICKS_PER_BAR).to_be_bytes());
        glob[10..14].copy_from_slice(&(self.loop_end_bar * TICKS_PER_BAR).to_be_bytes());
        glob[14] = self.shuffle;
        glob[482] = u8::from(self.vintage);

        let mut usri = vec![0u8; 41];
        let tbytes = self.title.as_bytes();
        let copy_len = tbytes.len().min(40);
        usri[..copy_len].copy_from_slice(&tbytes[..copy_len]);

        // Build DEVL
        let mut devl_body = Vec::new();
        devl_body.extend_from_slice(b"DEVL");

        // MIXR (64 bytes)
        let mut mixr = vec![0u8; 64];
        mixr[0] = self.master_level;
        if self.version.0 == 4 && self.version.1 == 0 {
            mixr[1] = u8::from(self.comp_target == 1);
            for c in 0..4 {
                let base = 16 + 12 * c;
                mixr[base + 1] = self.ch_level[c];
                mixr[base + 2] = self.ch_pan[c];
                mixr[base + 3] = self.ch_send[c];
                mixr[base + 4] = u8::from(self.ch_dist[c]);
                mixr[base + 5] = u8::from(self.pcf_target == (c as u8 + 1));
                mixr[base + 6] = u8::from(self.comp_target == (c as u8 + 2));
            }
        } else {
            mixr[1] = self.comp_target;
            mixr[2] = self.pcf_target;
            for c in 0..4 {
                let base = 16 + 12 * c;
                mixr[base] = u8::from(self.ch_enabled[c]);
                mixr[base + 1] = self.ch_level[c];
                mixr[base + 2] = self.ch_pan[c];
                mixr[base + 3] = self.ch_send[c];
                mixr[base + 4] = u8::from(self.ch_dist[c]);
            }
        }
        push_iff_chunk(&mut devl_body, b"MIXR", &mixr);
        push_iff_chunk(&mut devl_body, b"DELY", &self.delay);
        push_iff_chunk(&mut devl_body, b"PCF ", &self.pcf);
        push_iff_chunk(&mut devl_body, b"DIST", &self.dist);
        push_iff_chunk(&mut devl_body, b"COMP", &self.comp);

        for unit in 0..2 {
            let mut p = vec![0u8; 1097];
            p[0..9].copy_from_slice(&self.tb303_params[unit]);
            for (q, pat) in self.tb303_pats[unit].iter().enumerate().take(32) {
                let base = 9 + q * 34;
                p[base] = u8::from(pat.shuffle);
                p[base + 1] = pat.length;
                for (s, &st) in pat.steps.iter().enumerate() {
                    let off = base + 2 + s * 2;
                    p[off] = st.note;
                    let mut flags = 0u8;
                    if st.slide {
                        flags |= 0x01;
                    }
                    if st.accent {
                        flags |= 0x02;
                    }
                    if st.up {
                        flags |= 0x04;
                    }
                    if st.down {
                        flags |= 0x08;
                    }
                    if st.rest {
                        flags |= 0x10;
                    }
                    p[off + 1] = flags;
                }
            }
            push_iff_chunk(&mut devl_body, b"303 ", &p);
        }

        let mut p808 = vec![0u8; 6238];
        p808[0..29].copy_from_slice(&self.tr808_params);
        for (q, pat) in self.tr808_pats.iter().enumerate().take(32) {
            let base = 30 + q * 194;
            p808[base] = u8::from(pat.shuffle);
            p808[base + 1] = pat.length;
            for (s, row) in pat.steps.iter().enumerate() {
                let off = base + 2 + s * 12;
                p808[off..off + 12].copy_from_slice(row);
            }
        }
        push_iff_chunk(&mut devl_body, b"808 ", &p808);

        let mut p909 = vec![0u8; 6239];
        p909[0..30].copy_from_slice(&self.tr909_params);
        for (q, pat) in self.tr909_pats.iter().enumerate().take(32) {
            let base = 31 + q * 194;
            p909[base] = u8::from(pat.shuffle);
            p909[base + 1] = pat.length;
            for (s, row) in pat.steps.iter().enumerate() {
                let off = base + 2 + s * 12;
                p909[off..off + 12].copy_from_slice(row);
            }
        }
        push_iff_chunk(&mut devl_body, b"909 ", &p909);

        // Build TRKL
        let mut trkl_body = Vec::new();
        trkl_body.extend_from_slice(b"TRKL");
        for trk in &self.tracks {
            let payload = encode_trak_raw(trk);
            push_iff_chunk(&mut trkl_body, b"TRAK", &payload);
        }

        // Build outer CAT RB40
        let mut rb40 = Vec::new();
        rb40.extend_from_slice(b"RB40");
        push_iff_chunk(&mut rb40, b"HEAD", &head);
        push_iff_chunk(&mut rb40, b"GLOB", &glob);
        push_iff_chunk(&mut rb40, b"USRI", &usri);
        push_iff_chunk(&mut rb40, b"CAT ", &devl_body);
        push_iff_chunk(&mut rb40, b"CAT ", &trkl_body);

        let mut out = Vec::with_capacity(8 + rb40.len());
        out.extend_from_slice(b"CAT ");
        out.extend_from_slice(&(rb40.len() as u32).to_be_bytes());
        out.extend_from_slice(&rb40);
        out
    }

    /// Build a compact valid IFF song (omitting optional chunks or using minimal data) for
    /// fast byte-by-byte truncation testing while still exercising HEAD, GLOB, USRI, DEVL, TRKL.
    fn build_compact(&self) -> Vec<u8> {
        let mut head = vec![0u8; 10];
        head[0..4].copy_from_slice(b"[T[T");
        head[4] = 0xBC;
        head[5] = self.version.0;
        head[6] = self.version.1;
        head[7] = self.version.2;

        let mut glob = vec![0u8; 483];
        glob[0] = u8::from(self.song_mode);
        glob[1] = u8::from(self.loop_on);
        glob[2..6].copy_from_slice(&self.bpm_millis.to_be_bytes());
        glob[6..10].copy_from_slice(&(self.loop_start_bar * TICKS_PER_BAR).to_be_bytes());
        glob[10..14].copy_from_slice(&(self.loop_end_bar * TICKS_PER_BAR).to_be_bytes());
        glob[14] = self.shuffle;
        glob[482] = u8::from(self.vintage);

        let mut devl_body = Vec::new();
        devl_body.extend_from_slice(b"DEVL");
        let mut mixr = vec![0u8; 64];
        mixr[0] = self.master_level;
        for c in 0..4 {
            let base = 16 + 12 * c;
            mixr[base] = 1;
            mixr[base + 1] = 100;
            mixr[base + 2] = 64;
        }
        push_iff_chunk(&mut devl_body, b"MIXR", &mixr);
        push_iff_chunk(&mut devl_body, b"DELY", &self.delay);
        push_iff_chunk(&mut devl_body, b"DIST", &self.dist);
        push_iff_chunk(&mut devl_body, b"PCF ", &self.pcf);
        push_iff_chunk(&mut devl_body, b"COMP", &self.comp);

        let mut trkl_body = Vec::new();
        trkl_body.extend_from_slice(b"TRKL");
        push_iff_chunk(
            &mut trkl_body,
            b"TRAK",
            &encode_trak_raw(&[(0, 0, 100), (16, 0, 80)]),
        );

        let mut rb40 = Vec::new();
        rb40.extend_from_slice(b"RB40");
        push_iff_chunk(&mut rb40, b"HEAD", &head);
        push_iff_chunk(&mut rb40, b"GLOB", &glob);
        push_iff_chunk(&mut rb40, b"CAT ", &devl_body);
        push_iff_chunk(&mut rb40, b"CAT ", &trkl_body);

        let mut out = Vec::with_capacity(8 + rb40.len());
        out.extend_from_slice(b"CAT ");
        out.extend_from_slice(&(rb40.len() as u32).to_be_bytes());
        out.extend_from_slice(&rb40);
        out
    }
}

// ===========================================================================
// Synthetic SMF (ReBirth 1.x `TinY` SysEx) Binary Song Builder
// ===========================================================================

struct SmfSongBuilder {
    version: (u8, u8, u8),
    title: String,
    song_mode: bool,
    loop_on: bool,
    bpm_millis: u32,
    loop_start_bar: u32,
    loop_len_bars: u32,
    master_level: u8,
    pcf_target_v1: u8,
    dist_chan: u8,
    ch_enabled: [bool; 3],
    ch_level: [u8; 3],
    ch_pan: [u8; 3],
    ch_send: [u8; 3],
    delay_enabled: bool,
    delay_steps: u8,
    delay_straight: bool,
    delay_fb: u8,
    delay_pan: u8,
    dist_enabled: bool,
    dist_amount: u8,
    pcf_enabled: bool,
    pcf_params: [u8; 6],
    tb303_muted: [bool; 2],
    tb303_pat: [u8; 2],
    tb303_knobs: [[u8; 7]; 2],
    tb303_pats: [Vec<Raw303Pat>; 2],
    tr808_muted: bool,
    tr808_pat: u8,
    tr808_knobs: [u8; 27],
    tr808_pats: Vec<RawDrumPat>,
    /// MIDI CC tracks 2..=5: `(pos, cc, val)`.
    cc_tracks: [Vec<(u32, u8, u8)>; 4],
}

impl Default for SmfSongBuilder {
    fn default() -> Self {
        let mut tr808_knobs = [100u8; 27];
        tr808_knobs[0] = 64; // accent
        tr808_knobs[8] = 0; // LT signed tom tune (0 -> 64)
        tr808_knobs[9] = 1; // LT primary
        tr808_knobs[11] = 0; // MT signed tom tune
        tr808_knobs[12] = 1; // MT primary
        tr808_knobs[14] = 0; // HT signed tom tune
        tr808_knobs[15] = 1; // HT primary
        tr808_knobs[17] = 1; // RS primary
        tr808_knobs[19] = 1; // CP primary
        Self {
            version: (3, 1, 0),
            title: "ReBirth 1.5 Acid".into(),
            song_mode: true,
            loop_on: true,
            bpm_millis: 128_000,
            loop_start_bar: 0,
            loop_len_bars: 4,
            master_level: 100,
            pcf_target_v1: 3, // off
            dist_chan: 3,     // off
            ch_enabled: [true; 3],
            ch_level: [100; 3],
            ch_pan: [64; 3],
            ch_send: [0; 3],
            delay_enabled: true,
            delay_steps: 3,
            delay_straight: true,
            delay_fb: 70,
            delay_pan: 64,
            dist_enabled: false,
            dist_amount: 60,
            pcf_enabled: false,
            pcf_params: [70, 50, 40, 3, 80, 1],
            tb303_muted: [false, false],
            tb303_pat: [0, 0],
            tb303_knobs: [[64, 50, 80, 60, 70, 64, 0], [64, 40, 70, 50, 80, 64, 1]],
            tb303_pats: [
                vec![Raw303Pat::default(); 32],
                vec![Raw303Pat::default(); 32],
            ],
            tr808_muted: false,
            tr808_pat: 0,
            tr808_knobs,
            tr808_pats: vec![RawDrumPat::default(); 32],
            cc_tracks: std::array::from_fn(|_| Vec::new()),
        }
    }
}

fn pack_7bit_sysex(block: &[u8]) -> Vec<u8> {
    let mut packed = Vec::with_capacity(block.len().div_ceil(7) * 8);
    let mut i = 0;
    while i < block.len() {
        let mut msbs = 0u8;
        let mut chunk = [0u8; 7];
        for (k, slot) in chunk.iter_mut().enumerate() {
            let b = block.get(i + k).copied().unwrap_or(0);
            *slot = b & 0x7F;
            if b & 0x80 != 0 {
                msbs |= 1 << (6 - k);
            }
        }
        packed.extend_from_slice(&chunk);
        packed.push(msbs);
        i += 7;
    }
    packed
}

fn push_smf_track(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(b"MTrk");
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
}

impl SmfSongBuilder {
    fn new() -> Self {
        Self::default()
    }

    fn build(&self) -> Vec<u8> {
        let mut block = vec![0u8; 0x3300];
        block[0] = 0xBC;
        block[1] = self.version.0;
        block[2] = self.version.1;
        block[3] = self.version.2;
        block[5..9].copy_from_slice(b"TinY");
        block[9] = self.master_level;
        block[10..14].copy_from_slice(&self.loop_start_bar.to_be_bytes());
        block[14..18].copy_from_slice(&self.loop_len_bars.to_be_bytes());
        block[0x12] = u8::from(self.song_mode);
        block[0x2A..0x2E].copy_from_slice(&self.bpm_millis.to_be_bytes());
        block[0x2E] = u8::from(self.loop_on);
        block[0x2F] = (self.delay_steps & 0x7F) | if self.delay_straight { 0x80 } else { 0 };
        block[0x33] = self.delay_fb;
        block[0x34] = self.delay_pan;
        block[0x35] = u8::from(self.delay_enabled);
        block[0x36] = self.dist_amount;
        block[0x37] = self.dist_chan;
        block[0x38] = u8::from(self.dist_enabled);
        block[0x39..0x3F].copy_from_slice(&self.pcf_params);
        block[0x3F] = u8::from(self.pcf_enabled);
        block[0x40] = self.pcf_target_v1;

        for c in 0..3 {
            let r = 0x100 + 32 * c;
            block[r + 2] = self.ch_level[c];
            block[r + 3] = self.ch_pan[c];
            block[r + 4] = self.ch_send[c];
            block[r + 0x17] = u8::from(self.ch_enabled[c]);
        }

        // Two TB-303 units
        for j in 0..2 {
            let r = 0x100 + 32 * j;
            let p = 352 + 4096 * j;
            block[r + 1] = self.tb303_pat[j];
            block[r + 5] = u8::from(self.tb303_muted[j]);
            block[p + 16..p + 23].copy_from_slice(&self.tb303_knobs[j]);
            for (q, pat) in self.tb303_pats[j].iter().enumerate().take(32) {
                let len_nibble = (pat.length.saturating_sub(1)) & 0x0F;
                let lb = r + 7 + (q / 2);
                if q % 2 == 0 {
                    block[lb] = (block[lb] & 0x0F) | (len_nibble << 4);
                } else {
                    block[lb] = (block[lb] & 0xF0) | len_nibble;
                }
                for (s, &st) in pat.steps.iter().enumerate() {
                    let so = p + 30 + 68 * q + 4 * s;
                    block[so] = st.note;
                    let mut flags = 0u8;
                    if st.slide {
                        flags |= 0x01;
                    }
                    if st.accent {
                        flags |= 0x02;
                    }
                    if st.up {
                        flags |= 0x04;
                    }
                    if st.down {
                        flags |= 0x08;
                    }
                    block[so + 2] = flags;
                    block[so + 3] = u8::from(st.rest);
                }
            }
        }

        // TR-808 unit
        let r = 0x140usize;
        let p = 8544usize;
        block[r + 1] = self.tr808_pat;
        block[r + 5] = u8::from(self.tr808_muted);
        block[p + 16..p + 43].copy_from_slice(&self.tr808_knobs);
        for (q, pat) in self.tr808_pats.iter().enumerate().take(32) {
            let len_nibble = (pat.length.saturating_sub(1)) & 0x0F;
            let lb = r + 7 + (q / 2);
            if q % 2 == 0 {
                block[lb] = (block[lb] & 0x0F) | (len_nibble << 4);
            } else {
                block[lb] = (block[lb] & 0xF0) | len_nibble;
            }
            let po = p + 48 + 64 * q;
            for (s, row) in pat.steps.iter().enumerate() {
                for (voice, &cell) in row.iter().enumerate() {
                    let v = u8::from(cell != 0);
                    let idx = s + 16 * voice;
                    let shift = 6 - 2 * (idx % 4);
                    block[po + idx / 4] |= (v & 0x03) << shift;
                }
            }
        }

        let tbytes = self.title.as_bytes();
        let copy_len = tbytes.len().min(40);
        block[0x3160..0x3160 + copy_len].copy_from_slice(&tbytes[..copy_len]);

        // Pack SysEx payload
        let packed = pack_7bit_sysex(&block);
        let mut sysex_data = Vec::with_capacity(7 + packed.len() + 1);
        sysex_data.extend_from_slice(b"\x00\x00\x66\x00\x01\x01\x00");
        sysex_data.extend_from_slice(&packed);
        sysex_data.push(0xF7);

        let mut trk0 = Vec::new();
        trk0.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);

        let mut trk1 = Vec::new();
        trk1.push(0x00); // delta 0
        trk1.push(0xF0);
        push_vlq_u32(&mut trk1, sysex_data.len() as u32);
        trk1.extend_from_slice(&sysex_data);
        trk1.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);

        let mut out = Vec::new();
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes()); // format 1
        out.extend_from_slice(&6u16.to_be_bytes()); // 6 tracks (0..=5)
        out.extend_from_slice(&8u16.to_be_bytes()); // ticks per quarter
        push_smf_track(&mut out, &trk0);
        push_smf_track(&mut out, &trk1);

        for cc_list in &self.cc_tracks {
            let mut trk = Vec::new();
            let mut prev = 0u32;
            let mut emitted_status = false;
            for &(pos, cc, val) in cc_list {
                push_vlq_u32(&mut trk, pos.saturating_sub(prev));
                if !emitted_status {
                    trk.push(0xB0);
                    emitted_status = true;
                }
                trk.push(cc);
                trk.push(val);
                prev = pos;
            }
            trk.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
            push_smf_track(&mut out, &trk);
        }
        out
    }
}

// ===========================================================================
// Helper assertions & PRNG
// ===========================================================================

macro_rules! eval_score {
    ($project:expr) => {{
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new($project.parts(), &grooves);
        walk.song(&LiveFlags::default())
            .expect("imported project must compile with cadence-eval")
    }};
}

fn find_rack<'a>(project: &'a Project, name: &str) -> &'a cadence_sound::mixer::Rack {
    project
        .mixer()
        .racks()
        .iter()
        .find(|r| r.name().as_str() == name)
        .unwrap_or_else(|| panic!("missing rack '{name}'"))
}

struct XorShift64(u64);
impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound.max(1)
    }
    fn next_u8(&mut self) -> u8 {
        self.next_u64() as u8
    }
}

// ===========================================================================
// 1. Container / Version Detection, NotASong & Fault Classification
// ===========================================================================

#[test]
fn rejects_non_song_and_oversized_inputs() {
    assert_eq!(import(&[]), Err(Fault::NotASong));
    assert_eq!(import(b"hello world"), Err(Fault::NotASong));
    assert_eq!(import(b"FORM\x00\x00\x00\x04AIFF"), Err(Fault::NotASong));
    assert_eq!(import(b"CAT \x00\x00\x00\x04FOOB"), Err(Fault::NotASong));

    // Plain format-0 MIDI file -> NotASong
    let mut plain_fmt0 = Vec::new();
    plain_fmt0.extend_from_slice(b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x00\x60");
    push_smf_track(&mut plain_fmt0, &[0x00, 0xFF, 0x2F, 0x00]);
    assert_eq!(import(&plain_fmt0), Err(Fault::NotASong));

    // Plain format-1 MIDI file without TinY SysEx -> NotASong
    let mut plain_fmt1 = Vec::new();
    plain_fmt1.extend_from_slice(b"MThd\x00\x00\x00\x06\x00\x01\x00\x02\x00\x60");
    push_smf_track(&mut plain_fmt1, &[0x00, 0xFF, 0x2F, 0x00]);
    push_smf_track(
        &mut plain_fmt1,
        &[0x00, 0x90, 0x3C, 0x64, 0x00, 0xFF, 0x2F, 0x00],
    );
    assert_eq!(import(&plain_fmt1), Err(Fault::NotASong));

    // Oversized input -> TooLarge
    let huge = vec![0u8; MAX_BYTES + 1];
    assert_eq!(
        import(&huge),
        Err(Fault::TooLarge {
            bytes: MAX_BYTES + 1,
            max: MAX_BYTES,
        })
    );
}

#[test]
fn detects_iff_versions_and_rejects_unsupported_or_missing_chunks() {
    for ver in [(4, 0, 0), (4, 1, 0), (4, 2, 0), (4, 2, 3)] {
        let mut b = IffSongBuilder::new();
        b.version = ver;
        let project = import(&b.build()).expect("supported v4.0..4.2 IFF song should import");
        assert_eq!(project.song().title.as_str(), "Synthetic Acid");
    }

    for bad_ver in [(3, 9, 0), (4, 3, 0), (5, 0, 0)] {
        let mut b = IffSongBuilder::new();
        b.version = bad_ver;
        assert_eq!(
            import(&b.build()),
            Err(Fault::UnsupportedVersion {
                container: Container::Iff,
                version: Version {
                    major: bad_ver.0,
                    minor: bad_ver.1,
                    revision: bad_ver.2,
                },
            })
        );
    }

    // Missing GLOB chunk
    let mut body = Vec::new();
    body.extend_from_slice(b"RB40");
    push_iff_chunk(&mut body, b"HEAD", b"[T[T\xBC\x04\x02\x00\x00\x00");
    let mut no_glob = Vec::new();
    no_glob.extend_from_slice(b"CAT ");
    no_glob.extend_from_slice(&(body.len() as u32).to_be_bytes());
    no_glob.extend_from_slice(&body);
    assert_eq!(
        import(&no_glob),
        Err(Fault::Missing {
            container: Container::Iff,
            chunk: Chunk::Glob,
        })
    );

    // Unsupported SMF major version (>= 4)
    let mut smf = SmfSongBuilder::new();
    smf.version = (4, 0, 0);
    assert_eq!(
        import(&smf.build()),
        Err(Fault::UnsupportedVersion {
            container: Container::Smf,
            version: Version {
                major: 4,
                minor: 0,
                revision: 0,
            },
        })
    );
}

#[test]
fn every_choice_slug_resolves_through_its_spec() {
    let checks: [(&cadence_notation::spec::Spec<'_>, &str); 10] = [
        (ModuleParam::Waveform.spec(), "saw"),
        (ModuleParam::Waveform.spec(), "pulse"),
        (ModuleParam::FilterMode.spec(), "low_pass"),
        (ModuleParam::FilterMode.spec(), "acid_low_pass"),
        (EffectParam::FilterMode.spec(), "low_pass"),
        (EffectParam::FilterMode.spec(), "band_pass"),
        (ModuleParam::EnvMode.spec(), "adsr"),
        (ModuleParam::TriggerMode.spec(), "one_shot"),
        (EffectParam::DelayMode.spec(), "stereo"),
        (EffectParam::DriveMode.spec(), "hard_clip"),
    ];
    for (spec, slug) in checks {
        let kept = spec
            .kept(Kept::Name(slug))
            .unwrap_or_else(|e| panic!("slug '{slug}' refused: {e}"));
        assert_eq!(choice_value(spec, slug), kept);
    }
    assert!(ZoneParam::VoiceMode.spec().kept(Kept::Name("mono")).is_ok());
}

// ===========================================================================
// 2. Version Quirks (v4.0, v4.1, v4.2 vintage, 1.x SMF)
// ===========================================================================

#[test]
fn version_specific_quirks_4_0_4_1_4_2_and_1x() {
    // 1. v4.0: MIXR per-channel PCF/Comp flags, Track 0 remap, pre-4.2 tom tune, vintage ignored
    let mut b40 = IffSongBuilder::new();
    b40.version = (4, 0, 0);
    b40.vintage = true; // must be ignored pre-4.2
    b40.pcf = [1, 70, 64, 40, 5, 90, 1];
    b40.comp = [1, 80, 50];
    b40.pcf_target = 1; // 303A
    b40.comp_target = 1; // Master
    b40.tr808_params[10] = 0; // pre-4.2 LT tune: (0/2)+32 = 32 -> (32-64)/16 = -2.0 st
    b40.tb303_params[0][6] = 64; // decay knob = 64
                                 // v4.0 Track 0: move PCF to channel 1 (303B: ctrl = 4 + 8*1 + 5 = 17, val = 1) at pos 32,
                                 // and clear channel 0 at same pos 32 (ctrl = 4 + 8*0 + 5 = 9, val = 0 -> must be dropped!)
    b40.tracks[0].push((32, 17, 1));
    b40.tracks[0].push((32, 9, 0));
    let p40 = import(&b40.build()).expect("v4.0 import");

    let rack_303a = find_rack(&p40, "TB-303 A");
    let rack_303b = find_rack(&p40, "TB-303 B");
    assert!(rack_303a
        .strip()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Filter));
    assert!(rack_303b
        .strip()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Filter));
    assert!(p40
        .mixer()
        .master()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Compressor));

    // Pre-4.2 LT tune = -2.0 semitones
    let rack_808 = find_rack(&p40, "TR-808");
    let inst_808 = rack_808.instrument().unwrap();
    let (lt_zid, lt_zone) = inst_808
        .zones()
        .iter()
        .find(|(_, z)| z.keys().low() == drum_keys::LT)
        .unwrap();
    let smp_id = lt_zone
        .graph()
        .modules()
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Sampler)
        .unwrap()
        .id;
    let lt_coarse = inst_808
        .param(InstrumentParam::Module {
            zone: *lt_zid,
            module: smp_id,
            param: ModuleParam::CoarseTune,
        })
        .unwrap();
    assert!((lt_coarse - (-2.0)).abs() < 1e-3);

    // Compare TB-303 decay in v4.0 (vintage ignored) vs v4.2 (vintage = true)
    let mut b42 = IffSongBuilder::new();
    b42.version = (4, 2, 0);
    b42.vintage = true;
    b42.tb303_params[0][6] = 64;
    let p42 = import(&b42.build()).expect("v4.2 vintage import");
    let decay_of = |p: &Project| {
        let inst = find_rack(p, "TB-303 A").instrument().unwrap();
        let t = resolve_tb303_targets(inst).unwrap();
        inst.param(InstrumentParam::Module {
            zone: t.zone,
            module: t.filter_env,
            param: ModuleParam::Decay,
        })
        .unwrap()
    };
    let d40 = decay_of(&p40);
    let d42 = decay_of(&p42);
    assert!((d42 / d40 - 0.72).abs() < 0.01);

    // 2. v4.1: channel enabled is always true even if MIXR byte is 0
    let mut b41 = IffSongBuilder::new();
    b41.version = (4, 1, 0);
    b41.loop_end_bar = 4;
    b41.ch_enabled = [false, false, false, false];
    b41.tr808_params[10] = 64; // pre-4.2 LT tune: (64/2)+32 = 64 -> 0 st
    b41.tracks[3].push((32, 10, 127)); // pre-4.2 TRAK LT tune: (127/2)+32 = 95 -> +2 st (not +4 st!)
    let p41 = import(&b41.build()).expect("v4.1 import");
    assert!(find_rack(&p41, "TB-303 A").strip().gain() > 0.5);
    let r808_41 = find_rack(&p41, "TR-808");
    let inst808_41 = r808_41.instrument().unwrap();
    let lt_zone_41 = find_drum_zone_id(inst808_41, drum_keys::LT).unwrap();
    let lt_smp_41 = find_zone_sampler(inst808_41.zone(lt_zone_41).unwrap()).unwrap();
    let lt_addr_41 = Address::Instrument {
        rack: r808_41.id(),
        param: InstrumentParam::Module {
            zone: lt_zone_41,
            module: lt_smp_41,
            param: ModuleParam::CoarseTune,
        },
    };
    let grooves = GrooveBank::empty();
    let mut walk41 = Walk::new(p41.parts(), &grooves);
    let lt_val_41 = walk41.value(lt_addr_41, Moment::Step(16)).unwrap().unwrap();
    assert!(
        (lt_val_41 - 2.0).abs() < 0.1,
        "pre-4.2 IFF TRAK 808 LT tune 127 must map to +2 st, got {lt_val_41}"
    );

    // 2b. Invalid MIXR comp_target / pcf_target codes resolve to Off (never clamped to Drum909)
    let mut bad_tgt = IffSongBuilder::new();
    bad_tgt.comp = [1, 80, 50];
    bad_tgt.comp_target = 99;
    bad_tgt.pcf = [1, 60, 80, 90, 12, 75, 0];
    bad_tgt.pcf_target = 99;
    let p_bad_tgt = import(&bad_tgt.build()).expect("invalid MIXR targets resolve to Off");
    let r909_bad = find_rack(&p_bad_tgt, "TR-909");
    assert!(r909_bad.strip().chain().is_empty());
    assert!(p_bad_tgt.mixer().master().chain().is_empty());

    // 3. ReBirth 1.x SMF: omits TR-909, auto-enables vintage, decodes signed tom tune & note>12
    let mut smf = SmfSongBuilder::new();
    smf.tb303_knobs[0][4] = 64; // decay knob 64 -> must match v4.2 vintage decay!
    smf.tr808_knobs[8] = (-64i8) as u8; // (-64/2)+64 = 32 -> -2.0 st
    smf.tb303_pats[0][0].steps[0] = Raw303Step {
        note: 14, // > 12 -> note = 2 (D), up = true -> +14 st above C2 (MIDI 50)
        rest: false,
        ..Default::default()
    };
    smf.tr808_pats[0].steps[0][1] = 1; // BD on step 0
    smf.cc_tracks[0].push((16, 17, 110)); // 303A cutoff automation via MIDI CC 17
    smf.cc_tracks[3].push((16, 7, 50)); // Master level automation via Track 5 CC 7
    let p1x = import(&smf.build()).expect("1.x SMF import");
    assert_eq!(p1x.song().title.as_str(), "ReBirth 1.5 Acid");
    assert_eq!(p1x.arrangement().lanes().len(), 3);
    assert!(p1x
        .mixer()
        .racks()
        .iter()
        .all(|r| r.name().as_str() != "TR-909"));
    assert!((decay_of(&p1x) - d42).abs() < 0.5);
    let inst808_1x = find_rack(&p1x, "TR-808").instrument().unwrap();
    let lt_zone_1x = find_drum_zone_id(inst808_1x, drum_keys::LT).unwrap();
    let lt_smp_1x = find_zone_sampler(inst808_1x.zone(lt_zone_1x).unwrap()).unwrap();
    assert_eq!(
        inst808_1x.param(InstrumentParam::Module {
            zone: lt_zone_1x,
            module: lt_smp_1x,
            param: ModuleParam::CoarseTune,
        }),
        Some(-2.0)
    );

    // Verify SMF 303 note > 12 compiled to MIDI 50 (36 + 14) on step 0
    let score = eval_score!(&p1x);
    let lane_a = p1x.arrangement().lanes()[0].id;
    let ev = score
        .events_in(0)
        .find(|e| e.lane() == Some(lane_a))
        .expect("303A note on step 0");
    assert_eq!(ev.tones().lead().pitch.get(), 50);
}

// ===========================================================================
// 3. Devices, Knobs, Patterns, Effects, Delay Triplet Snapping & Automation
// ===========================================================================

#[test]
fn delay_straight_and_triplet_snapping_never_refuses() {
    // All 32 straight 16th lengths are exact listed values
    for s in 1..=32u8 {
        let d = delay_steps(DelaySteps::clamped(s), DelayGrid::Sixteenth);
        assert!((d - f32::from(s)).abs() < 1e-4);
        assert!(EffectParam::Time.spec().check(d).is_ok());
    }
    // Exact listed triplets land identically; unlisted triplets snap to a valid listed value
    let exact_1 = delay_steps(DelaySteps::clamped(1), DelayGrid::EighthTriplet);
    assert!((exact_1 - (4.0 / 3.0)).abs() < 1e-3);
    let exact_3 = delay_steps(DelaySteps::clamped(3), DelayGrid::EighthTriplet);
    assert!((exact_3 - 4.0).abs() < 1e-3);

    let SpecScale::Listed(listed) = EffectParam::Time.spec().scale() else {
        panic!("EffectParam::Time must have Listed scale");
    };
    for s in 1..=32u8 {
        let snapped = delay_steps(DelaySteps::clamped(s), DelayGrid::EighthTriplet);
        assert!(
            EffectParam::Time.spec().check(snapped).is_ok(),
            "triplet steps={s} snapped to invalid {snapped}"
        );
        // Verify it snapped to the nearest entry in `listed`
        let raw = (f32::from(s) * (4.0 / 3.0)).clamp(0.5, 32.0);
        let nearest = listed
            .iter()
            .copied()
            .min_by(|a, b| (a - raw).abs().total_cmp(&(b - raw).abs()))
            .unwrap();
        assert!((snapped - nearest).abs() < 1e-5);
    }
}

#[test]
fn full_feature_song_devices_effects_patterns_sections_and_automation() {
    let mut b = IffSongBuilder::new();
    b.title = "Full Acid Spec".into();
    b.bpm_millis = 140_000;
    b.loop_on = true;
    b.loop_start_bar = 4;
    b.loop_end_bar = 12;
    b.shuffle = 80; // Global shuffle active

    // Routing: Echo send on 303A starting at 0 (automated up later), Dist on 303A,
    // PCF on 303B (BandPass, pattern 12), Compressor on Master & switching to 808.
    b.ch_level = [110, 95, 120, 100];
    b.ch_pan = [32, 96, 64, 80];
    b.ch_send = [0, 64, 0, 20];
    b.ch_dist = [true, false, false, false];
    b.dist = [1, 90, 64];
    b.pcf = [1, 60, 80, 90, 12, 75, 0]; // mode 0 = BandPass
    b.pcf_target = 2; // 303B
    b.comp = [1, 80, 50];
    b.comp_target = 1; // Master
    b.delay = [1, 5, 0, 90, 48]; // triplet 5 (unlisted -> snapped cleanly!)

    // TB-303 A: Pattern 0 (C2, D2 slide->E2, F2 accent, rest; last step 15 slid)
    // TB-303 A: Pattern 1 (exact +5 semitone transposition of Pattern 0 -> Transform::Transpose!)
    // TB-303 B: Pattern 0 (identical content to 303A Pattern 0 -> shared node!)
    b.tb303_pats[0][0].shuffle = true;
    b.tb303_pats[0][0].steps[0] = Raw303Step {
        note: 0,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][0].steps[1] = Raw303Step {
        note: 2,
        slide: true,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][0].steps[2] = Raw303Step {
        note: 4,
        accent: true,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][0].steps[15] = Raw303Step {
        note: 7,
        slide: true,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][1] = b.tb303_pats[0][0].clone();
    for st in &mut b.tb303_pats[0][1].steps {
        if !st.rest {
            st.note += 5; // exact +5 st transposition
        }
    }
    b.tb303_pats[1][0] = b.tb303_pats[0][0].clone();
    // Unplaced non-empty bank slot (A3) to verify Pass 2 launch slot population
    b.tb303_pats[0][2].steps[0] = Raw303Step {
        note: 12,
        up: true,
        rest: false,
        ..Default::default()
    };

    // TR-808: LT hit on step 0, RS hit on step 4, CP hit on step 8, global accent on step 0
    // Static AltOnly on RS -> CL (ctrl 19 = 0), Dynamic on LT -> LC (starts Primary 1, switches to Alt 0 at bar 4)
    b.tr808_params[11] = 1; // LT primary initially
    b.tr808_params[19] = 0; // RS always Alt (CL)
    b.tr808_params[5] = 40; // BD decay < 0.72 -> splices Decay Env + VCA
    b.tr808_pats[0].steps[0][0] = 1; // Accent
    b.tr808_pats[0].steps[0][3] = 1; // LT / LC
    b.tr808_pats[0].steps[4][6] = 1; // RS / CL
    b.tr808_pats[0].steps[8][7] = 1; // CP

    // TR-909: BD normal on step 0, SD accent on step 4, SD flam on step 8
    b.tr909_params[29] = 96; // flam interval
    b.tr909_pats[0].steps[0][1] = 1; // BD normal
    b.tr909_pats[0].steps[4][2] = 2; // SD accent
    b.tr909_pats[0].steps[8][2] = 3; // SD flam

    // Song-mode automation events across 12 bars (pos 0..384):
    // Track 0 (Mixer): master fade, 303A mute toggle + level ramp + send ramp from 0,
    // 303B pan sweep, Comp retarget to 808 at bar 4, Dist channel toggle
    b.tracks[0].extend_from_slice(&[
        (0, 0, 100),
        (128, 0, 70),  // Master level
        (64, 5, 0),    // 303A mute off at bar 2
        (128, 5, 1),   // 303A unmute at bar 4
        (160, 6, 60),  // 303A level move
        (128, 8, 90),  // 303A Echo send ramp from 0 -> must have created send!
        (128, 13, 20), // 303B Pan sweep
        (128, 1, 4),   // Comp target -> 808 (code 4)
        (128, 2, 3),   // PCF target -> 808 (code 3)
        (192, 9, 0),   // 303A Dist off at bar 6
    ]);
    // Track 1 (303A): switch pattern 0 -> 1 at bar 4, cutoff sweep, wave switch,
    // plus wrapping 32-bit backward delta (events out of pos order!)
    b.tracks[1].extend_from_slice(&[
        (128, 1, 1),  // Pattern A2 (+5 st transposition) at bar 4
        (64, 3, 120), // Cutoff sweep at bar 2 (backward delta from 128!)
        (128, 8, 1),  // Waveform -> Pulse at bar 4
    ]);
    // Track 3 (808): dynamic LT->LC switch at bar 4, BD tone & LT tune & SD snappy automation
    b.tracks[3].extend_from_slice(&[
        (128, 11, 0),   // LT -> LC at bar 4
        (128, 4, 20),   // BD tone sweep
        (128, 10, 100), // LT/LC tune sweep
        (128, 8, 20),   // SD snappy sweep
    ]);
    // Track 4 (909): BD attack, flam interval change at bar 8
    b.tracks[4].extend_from_slice(&[(128, 5, 10), (256, 29, 20)]);
    // Track 5 (Delay): time switch, feedback ramp, pan sweep, disable at bar 8
    b.tracks[5].extend_from_slice(&[
        (128, 1, 6),  // 6 steps
        (128, 2, 1),  // straight 16ths
        (128, 3, 40), // feedback
        (128, 4, 96), // pan
        (256, 0, 0),  // disable at bar 8
    ]);
    // Track 6 (Dist): amount & shape sweep
    b.tracks[6].extend_from_slice(&[(64, 1, 120), (64, 2, 110)]);
    // Track 7 (PCF): cutoff & mode switch while on 303B
    b.tracks[7].extend_from_slice(&[(64, 1, 110), (64, 6, 1)]);
    // Track 8 (Comp): threshold sweep
    b.tracks[8].extend_from_slice(&[(64, 2, 90), (192, 2, 30)]);

    let project = import(&b.build()).expect("full feature song import");
    assert_eq!(project.song().bars.get(), 12);
    assert_eq!(project.song().end, EndRule::Loop);
    assert!(project.song().groove_bank.is_none());

    // Mixer layout: 4 voice racks + Synths + Drums + Echo = 7 racks
    assert_eq!(project.mixer().racks().len(), 7);
    let r_303a = find_rack(&project, "TB-303 A");
    let r_303b = find_rack(&project, "TB-303 B");
    let r_808 = find_rack(&project, "TR-808");
    let r_909 = find_rack(&project, "TR-909");
    let r_synths = find_rack(&project, "Synths");
    let r_drums = find_rack(&project, "Drums");
    let r_echo = find_rack(&project, "Echo");

    assert_eq!(r_303a.output(), StripRef::Rack(r_synths.id()));
    assert_eq!(r_303b.output(), StripRef::Rack(r_synths.id()));
    assert_eq!(r_808.output(), StripRef::Rack(r_drums.id()));
    assert_eq!(r_909.output(), StripRef::Rack(r_drums.id()));

    // 303A send to Echo exists even though initial send was 0, because it ramps up!
    assert!(r_303a.send(r_echo.id()).is_some());

    // Dynamic FX attached only where active
    assert!(r_303a
        .strip()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Drive));
    assert!(r_303b
        .strip()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Filter));
    assert!(r_808
        .strip()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Filter));
    assert!(r_808
        .strip()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Compressor));
    assert!(project
        .mixer()
        .master()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Compressor));
    assert!(r_echo
        .strip()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Delay));

    // TR-808 zones: 11 primary (with RS replaced in-place by CL!) + 1 dynamic alt (LC) = 12 zones
    let inst_808 = r_808.instrument().unwrap();
    assert_eq!(inst_808.zones().len(), 12);
    let rs_slot = inst_808
        .zones()
        .iter()
        .find(|(_, z)| z.keys().low() == drum_keys::RS)
        .unwrap();
    assert_eq!(rs_slot.1.name().as_str(), "CL");
    assert!(inst_808
        .zones()
        .iter()
        .any(|(_, z)| z.keys().low() == drum_keys::LC && z.name().as_str() == "LC"));
    // BD decay < 0.72 spliced a Decay Env -> Decay VCA pair
    let (_, bd_zone) = inst_808
        .zones()
        .iter()
        .find(|(_, z)| z.keys().low() == drum_keys::BD)
        .unwrap();
    assert!(bd_zone
        .graph()
        .modules()
        .iter()
        .any(|m| m.kind.tag() == ModuleKindTag::Env));
    // Automated LT CoarseTune cleared static Fine cents to 0.0
    let (lt_zid, lt_zone) = inst_808
        .zones()
        .iter()
        .find(|(_, z)| z.keys().low() == drum_keys::LT)
        .unwrap();
    let lt_smp = lt_zone
        .graph()
        .modules()
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Sampler)
        .unwrap()
        .id;
    assert_eq!(
        inst_808.param(InstrumentParam::Module {
            zone: *lt_zid,
            module: lt_smp,
            param: ModuleParam::Fine,
        }),
        Some(0.0)
    );

    // Transpose & Swing nodes materialized cleanly
    assert!(project.nodes().iter().any(|n| matches!(
        n.body(),
        Body::Apply {
            transform: Transform::Transpose { semitones: 5 },
            ..
        }
    )));
    assert!(project.nodes().iter().any(|n| matches!(
        n.body(),
        Body::Apply {
            transform: Transform::Swing { .. },
            ..
        }
    )));

    // Pass 2 populated unplaced slot A3 into lane 0 launchpad
    assert!(project.arrangement().lanes()[0].launch.len() >= 3);

    // Sections detected with loop boundary at bar 4 (step 64)
    assert!(project.arrangement().sections().len() >= 2);
    assert!(project
        .arrangement()
        .instances()
        .iter()
        .any(|inst| inst.start == 64));

    // Master Gain & 303A Gain automated -> static strip gain is 1.0!
    assert_eq!(project.mixer().master().gain(), 1.0);
    assert_eq!(r_303a.strip().gain(), 1.0);
    assert!(project.modulations().len() >= 15);

    // Compile with cadence-eval and verify step-exact musical output!
    let score = eval_score!(&project);
    let lane_303a = project.arrangement().lanes()[0].id;
    let lane_808 = project.arrangement().lanes()[2].id;
    let lane_909 = project.arrangement().lanes()[3].id;

    // 303A Bar 0 (steps 0..16):
    // step 0: C2 (36), normal vel, gate 0.52, offset 0.0
    let s0 = score
        .events_in(0)
        .find(|e| e.lane() == Some(lane_303a))
        .unwrap();
    assert_eq!(s0.tones().lead().pitch.get(), 36);
    assert!((s0.tones().lead().velocity.as_f32() - TB303_NORMAL_VEL).abs() < 1e-3);
    assert!((s0.tones().lead().gate.as_f32() - 0.52).abs() < 1e-3);
    assert!(s0.start().steps().abs() < 1e-4);

    // step 1 (odd step, shuffled!): D2 (38), slid into note -> gate 1.52, swung offset > 0.2
    let s1 = score
        .events_in(1)
        .find(|e| e.lane() == Some(lane_303a))
        .unwrap();
    assert_eq!(s1.tones().lead().pitch.get(), 38);
    assert!((s1.tones().lead().gate.as_f32() - 1.52).abs() < 1e-3);
    let expected_swing = (80.0 / 127.0) * 0.36;
    assert!((s1.start().steps() - expected_swing).abs() < 0.01);

    // step 2: E2 (40), accented -> TB303_ACCENT_VEL
    let s2 = score
        .events_in(2)
        .find(|e| e.lane() == Some(lane_303a))
        .unwrap();
    assert_eq!(s2.tones().lead().pitch.get(), 40);
    assert!((s2.tones().lead().velocity.as_f32() - TB303_ACCENT_VEL).abs() < 1e-3);

    // 303A Bar 4 (step 64): transposed +5 semitones -> F2 (41)
    let s64 = score
        .events_in(64)
        .find(|e| e.lane() == Some(lane_303a))
        .unwrap();
    assert_eq!(s64.tones().lead().pitch.get(), 41);

    // TR-808 dynamic LT -> LC switch: step 0 plays LT (38), step 64 plays LC (47)!
    let d0 = score
        .events_in(0)
        .find(|e| e.lane() == Some(lane_808))
        .unwrap();
    assert_eq!(d0.tones().lead().pitch.get(), drum_keys::LT);
    let d64 = score
        .events_in(64)
        .find(|e| e.lane() == Some(lane_808))
        .unwrap();
    assert_eq!(d64.tones().lead().pitch.get(), drum_keys::LC);

    // TR-909 normal BD on step 0, accented SD on step 4, flam SD (2 events: offset 0.0 + calibrated offset) on step 8!
    let vels = drum_velocities(Knob::clamped(64));
    let k0 = score
        .events_in(0)
        .find(|e| e.lane() == Some(lane_909))
        .unwrap();
    assert_eq!(k0.tones().lead().pitch.get(), drum_keys::BD);
    assert!((k0.tones().lead().velocity.as_f32() - vels.normal).abs() < 1e-3);

    let k4 = score
        .events_in(4)
        .find(|e| e.lane() == Some(lane_909))
        .unwrap();
    assert_eq!(k4.tones().lead().pitch.get(), drum_keys::SD);
    assert!((k4.tones().lead().velocity.as_f32() - vels.accent).abs() < 1e-3);

    let flam_evs: Vec<_> = score
        .events_in(8)
        .filter(|e| e.lane() == Some(lane_909))
        .collect();
    assert_eq!(flam_evs.len(), 2);
    assert!(flam_evs[0].start().steps().abs() < 1e-4);
    assert!((flam_evs[0].tones().lead().velocity.as_f32() - vels.flam_grace_normal).abs() < 1e-3);
    let expected_flam = tr909_flam_offset(Knob::clamped(96), 140.0);
    assert!((flam_evs[1].start().steps() - expected_flam).abs() < 1e-3);
    assert!((flam_evs[1].tones().lead().velocity.as_f32() - vels.normal).abs() < 1e-3);

    // Evaluate automated 303A gain via Walk: muted at bar 2 (step 32), audible at bar 0 & bar 4!
    let grooves = GrooveBank::empty();
    let mut walk = Walk::new(project.parts(), &grooves);
    let g_addr = Address::Mixer(MixerParam::Strip {
        strip: StripRef::Rack(r_303a.id()),
        param: StripParam::Gain,
    });
    assert!(walk.value(g_addr, Moment::Step(0)).unwrap().unwrap() > 0.8);
    assert!(walk.value(g_addr, Moment::Step(32)).unwrap().unwrap() < 0.01);
    assert!(walk.value(g_addr, Moment::Step(64)).unwrap().unwrap() > 0.8);
}

#[test]
fn cross_bar_tb303_slide_lookahead_and_pattern_mode() {
    // 1. Cross-bar TB-303 slide into Rest (tie 1.65) and into Stop (trim 1.05)
    let mut b = IffSongBuilder::new();
    b.loop_on = false;
    b.loop_end_bar = 0;
    // Pattern 0: step 0 = note (so internal wrap assumes Next=Note -> gate 1.52), step 15 = note + slide
    b.tb303_pats[0][0].steps[0] = Raw303Step {
        note: 0,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][0].steps[15] = Raw303Step {
        note: 3,
        slide: true,
        rest: false,
        ..Default::default()
    };
    // Pattern 1: step 0 = REST, step 1 = note, step 15 = note + slide (ends at unlooped song stop!)
    b.tb303_pats[0][1].steps[1] = Raw303Step {
        note: 5,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][1].steps[15] = Raw303Step {
        note: 7,
        slide: true,
        rest: false,
        ..Default::default()
    };
    b.tracks[1].push((POS_PER_BAR, 1, 1)); // switch to Pattern 1 at bar 1 (step 16)
    let project = import(&b.build()).expect("cross-bar slide import");
    assert_eq!(project.song().bars.get(), 2);
    assert_eq!(project.song().end, EndRule::Stop);

    let score = eval_score!(&project);
    let lane_a = project.arrangement().lanes()[0].id;
    // Step 15 slides into Pattern 1's step 0 (Rest) -> adjusted gate 1.65!
    let s15 = score
        .events_in(15)
        .find(|e| e.lane() == Some(lane_a))
        .unwrap();
    assert!((s15.tones().lead().gate.as_f32() - 1.65).abs() < 1e-3);
    // Step 31 slides into unlooped song end (Stop) -> adjusted gate 1.05!
    let s31 = score
        .events_in(31)
        .find(|e| e.lane() == Some(lane_a))
        .unwrap();
    assert!((s31.tones().lead().gate.as_f32() - 1.05).abs() < 1e-3);

    // 2. Pattern mode ignores Song-Mode track events and always builds 4 bars
    let mut pm = IffSongBuilder::new();
    pm.song_mode = false;
    pm.loop_end_bar = 16;
    pm.tb303_pats[0][0].steps[0] = Raw303Step {
        note: 0,
        rest: false,
        ..Default::default()
    };
    pm.tracks[1].push((POS_PER_BAR, 3, 127)); // should be ignored in pattern mode
    let proj_pm = import(&pm.build()).expect("pattern mode import");
    assert_eq!(proj_pm.song().bars.get(), 4);
    assert!(proj_pm.modulations().is_empty());
}

#[test]
fn odd_length_pattern_preserves_polyrhythmic_phase_and_sections_deduplicate() {
    let mut b = IffSongBuilder::new();
    b.loop_end_bar = 16;
    // Odd 5-step TB-303 pattern across 16 bars, plus repeating 4-bar ABAB drum structure
    b.tb303_pats[0][0].length = 5;
    b.tb303_pats[0][0].steps[0] = Raw303Step {
        note: 0,
        rest: false,
        ..Default::default()
    };
    b.tr808_pats[0].steps[0][1] = 1; // BD
    b.tr808_pats[1].steps[4][2] = 1; // SD
                                     // Bars 0..4: 808 on pat 0; Bars 4..8: 808 disabled (Break); Bars 8..12: 808 on pat 0; Bars 12..16: 808 disabled
    b.tracks[3].extend_from_slice(&[
        (4 * POS_PER_BAR, 0, 0),
        (8 * POS_PER_BAR, 0, 1),
        (12 * POS_PER_BAR, 0, 0),
    ]);

    let project = import(&b.build()).expect("odd length + repeated sections import");
    // Repeated spans deduplicate: 4 instances backed by fewer unique Section definitions
    assert_eq!(project.arrangement().instances().len(), 4);
    assert!(project.arrangement().sections().len() < 4);

    // Verify 5-step pattern lands on steps 0, 5, 10, 15, 20...
    let score = eval_score!(&project);
    let lane_a = project.arrangement().lanes()[0].id;
    for s in [0usize, 5, 10, 15, 20, 25] {
        assert!(
            score.events_in(s).any(|e| e.lane() == Some(lane_a)),
            "5-step pattern expected note at step {s}"
        );
    }
    // Verify no Song sheet item violates OnSong rules
    for item in project.arrangement().song().iter() {
        assert!(!item.is_silence());
        assert!(item.start() >= 0);
    }
    // Verify section sheets hold lifted items cleanly
    let sec_items: usize = project
        .arrangement()
        .items()
        .filter(|(sheet, _)| matches!(sheet, SheetRef::Section(_)))
        .count();
    assert!(sec_items > 0);
}

// ===========================================================================
// 4. Max-Size Song (1000 Bars)
// ===========================================================================

#[test]
fn imports_and_compiles_max_size_1000_bar_song() {
    let mut b = IffSongBuilder::new();
    b.title = "Max Length 1000 Bars".into();
    b.loop_on = true;
    b.loop_start_bar = 0;
    b.loop_end_bar = 1000;
    b.tb303_pats[0][0].steps[0] = Raw303Step {
        note: 0,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][1].steps[4] = Raw303Step {
        note: 7,
        rest: false,
        ..Default::default()
    };
    b.tr808_pats[0].steps[0][1] = 1;
    b.tr909_pats[0].steps[8][2] = 3;

    // Emit pattern switching & automation across all 1000 bars (pos 0..31968)
    for bar in (0..1000u32).step_by(8) {
        let pos = bar * POS_PER_BAR;
        b.tracks[1].push((pos, 1, ((bar / 8) % 2) as u8));
        b.tracks[1].push((pos, 3, ((bar * 3) % 128) as u8));
        b.tracks[0].push((pos, 6, (60 + (bar % 60)) as u8));
    }

    let project = import(&b.build()).expect("1000-bar song must import cleanly");
    assert_eq!(project.song().bars.get(), 1000);
    let score = eval_score!(&project);
    assert_eq!(score.steps(), 16_000);
}

// ===========================================================================
// 5. Truncation at EVERY Single Byte (Both IFF and SMF)
// ===========================================================================

#[test]
fn truncation_at_every_byte_of_iff_song_gives_fault_and_never_panics() {
    let b = IffSongBuilder::new();
    let bytes = b.build_compact();
    assert!(import(&bytes).is_ok(), "full compact IFF song must import");

    for len in 0..bytes.len() {
        let res = import(&bytes[..len]);
        assert!(
            res.is_err(),
            "IFF truncated at byte {len}/{} unexpectedly succeeded",
            bytes.len()
        );
    }
}

#[test]
fn truncation_at_every_byte_of_smf_song_gives_fault_and_never_panics() {
    let mut b = SmfSongBuilder::new();
    b.cc_tracks[0].push((0, 17, 64));
    b.cc_tracks[0].push((16, 17, 100));
    b.cc_tracks[3].push((16, 7, 90));
    let bytes = b.build();
    assert!(import(&bytes).is_ok(), "full SMF song must import");

    // Verify every single byte boundary of the SMF song (including every MThd, MTrk,
    // packed SysEx group, and CC byte) faults without panicking.
    for len in 0..bytes.len() {
        let res = import(&bytes[..len]);
        assert!(
            res.is_err(),
            "SMF truncated at byte {len}/{} unexpectedly succeeded",
            bytes.len()
        );
    }
}

// ===========================================================================
// 6. Random & Mutated Fuzzing (Never Panics; Every Ok Accepted by Model + Eval)
// ===========================================================================

#[test]
fn random_and_mutated_fuzzing_never_panics_and_always_validates() {
    let mut rng = XorShift64(0xCAFE_BABE_1234_5678);

    // A. Pure random byte blobs + magic-prefixed blobs
    for i in 0..300usize {
        let len = rng.next_usize(1024);
        let mut blob: Vec<u8> = (0..len).map(|_| rng.next_u8()).collect();
        if i % 3 == 1 && blob.len() >= 12 {
            blob[0..4].copy_from_slice(b"CAT ");
            blob[8..12].copy_from_slice(b"RB40");
        } else if i % 3 == 2 && blob.len() >= 4 {
            blob[0..4].copy_from_slice(b"MThd");
        }
        if let Ok(project) = import(&blob) {
            reverify_project(&project);
        }
    }

    // B. Mutated valid IFF (4.0, 4.1, 4.2) and SMF (1.x) songs
    let mut iff42 = IffSongBuilder::new();
    iff42.tb303_pats[0][0].steps[0].rest = false;
    iff42.tracks[0].push((16, 6, 80));
    iff42.tracks[1].push((16, 3, 90));

    let mut iff40 = IffSongBuilder::new();
    iff40.version = (4, 0, 0);
    iff40.tracks[0].push((16, 9, 1));

    let mut smf1x = SmfSongBuilder::new();
    smf1x.tb303_pats[0][0].steps[0].rest = false;
    smf1x.cc_tracks[0].push((16, 17, 80));

    let seeds = [iff42.build(), iff40.build(), smf1x.build()];
    for seed in &seeds {
        for _ in 0..200 {
            let mut mutated = seed.clone();
            let mutations = 1 + rng.next_usize(6);
            for _ in 0..mutations {
                let idx = rng.next_usize(mutated.len());
                mutated[idx] ^= 1u8.wrapping_shl(rng.next_usize(8) as u32);
            }
            if let Ok(project) = import(&mutated) {
                reverify_project(&project);
            }
        }
    }

    // C. Malicious TRAK count = u32::MAX must reject immediately without OOM or looping
    let mut bomb = Vec::new();
    bomb.extend_from_slice(b"RB40");
    push_iff_chunk(&mut bomb, b"HEAD", b"[T[T\xBC\x04\x02\x00\x00\x00");
    push_iff_chunk(&mut bomb, b"GLOB", &vec![0u8; 483]);
    let mut trkl = Vec::new();
    trkl.extend_from_slice(b"TRKL");
    push_iff_chunk(&mut trkl, b"TRAK", &u32::MAX.to_be_bytes());
    push_iff_chunk(&mut bomb, b"CAT ", &trkl);
    let mut wrapped = Vec::new();
    wrapped.extend_from_slice(b"CAT ");
    wrapped.extend_from_slice(&(bomb.len() as u32).to_be_bytes());
    wrapped.extend_from_slice(&bomb);
    assert_eq!(
        import(&wrapped),
        Err(Fault::Truncated {
            container: Container::Iff,
            chunk: Some(Chunk::Trak),
        })
    );
}

fn reverify_project(project: &Project) {
    // Re-run full `Project::new` invariant check and `cadence-eval` compilation.
    let rebuilt = Project::new(
        project.song().clone(),
        project.nodes().clone(),
        project.mixer().clone(),
        project.arrangement().clone(),
        project.modulations().clone(),
        project.macros().clone(),
    );
    assert!(
        rebuilt.is_ok(),
        "returned project failed Project::new re-validation: {:?}",
        rebuilt.err()
    );
    let _ = eval_score!(project);
}

#[test]
fn channel_mute_and_level_automation_inserts_hold_anchors_and_ramps() {
    let mut b = IffSongBuilder::new();
    b.loop_end_bar = 8;
    b.ch_enabled[0] = true;
    b.ch_level[0] = 100;
    b.tb303_pats[0][0].steps[0].rest = false;
    // Mute at bar 2 (step 32), unmute at bar 4 (step 64), and ramp level at bar 6 (step 96)
    b.tracks[0].extend_from_slice(&[
        (2 * POS_PER_BAR, 5, 0),
        (4 * POS_PER_BAR, 5, 1),
        (6 * POS_PER_BAR, 6, 40),
    ]);
    let project = import(&b.build()).expect("mute+level import");
    let r_303a = find_rack(&project, "TB-303 A");
    let target = cadence_model::address::Target::Param(Address::Mixer(MixerParam::Strip {
        strip: StripRef::Rack(r_303a.id()),
        param: StripParam::Gain,
    }));
    let modulation = project
        .modulations()
        .moving(target)
        .expect("303A gain modulation");
    let Body::Values { mode, points, .. } = project.nodes().get(modulation.node).unwrap().body()
    else {
        panic!("expected Values node");
    };
    assert_eq!(*mode, ValueMode::Ramp);
    // Forced pre-step hold anchor at step 31 holds full level right up to the mute at step 32!
    assert!(points.iter().any(|p| p.step == 31 && p.value > 0.7));
    assert!(points.iter().any(|p| p.step == 32 && p.value == 0.0));
    // And at step 63 holds 0.0 right up to the unmute at step 64!
    assert!(points.iter().any(|p| p.step == 63 && p.value == 0.0));
    assert!(points.iter().any(|p| p.step == 64 && p.value > 0.7));
}

#[test]
fn inner_iff_and_smf_chunk_truncation_and_malformed_framing_fault_cleanly() {
    fn wrap_rb40(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(b"RB40");
        for &(tag, payload) in chunks {
            push_iff_chunk(&mut body, tag, payload);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"CAT ");
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(&body);
        out
    }

    let valid_head = b"[T[T\xBC\x04\x02\x00\x00\x00";
    let valid_glob = vec![0u8; 483];

    // 1. Truncated HEAD, bad HEAD magic, missing HEAD, truncated GLOB
    assert_eq!(
        import(&wrap_rb40(&[
            (b"HEAD", b"[T[T\xBC\x04\x02"),
            (b"GLOB", &valid_glob)
        ])),
        Err(Fault::Truncated {
            container: Container::Iff,
            chunk: Some(Chunk::Head),
        })
    );
    assert_eq!(
        import(&wrap_rb40(&[
            (b"HEAD", b"XXXX\xBC\x04\x02\x00\x00\x00"),
            (b"GLOB", &valid_glob)
        ])),
        Err(Fault::Malformed {
            container: Container::Iff,
            chunk: Some(Chunk::Head),
        })
    );
    assert_eq!(
        import(&wrap_rb40(&[(b"GLOB", &valid_glob)])),
        Err(Fault::Missing {
            container: Container::Iff,
            chunk: Chunk::Head,
        })
    );
    assert_eq!(
        import(&wrap_rb40(&[(b"HEAD", valid_head), (b"GLOB", &[0u8; 100])])),
        Err(Fault::Truncated {
            container: Container::Iff,
            chunk: Some(Chunk::Glob),
        })
    );

    // 2. Truncated DEVL inner chunks: MIXR, DELY, PCF , DIST, COMP, 303 , 808 , 909
    let devl_cases: [(&[u8; 4], usize, Chunk); 8] = [
        (b"MIXR", 63, Chunk::Mixr),
        (b"DELY", 4, Chunk::Dely),
        (b"PCF ", 6, Chunk::Pcf),
        (b"DIST", 2, Chunk::Dist),
        (b"COMP", 2, Chunk::Comp),
        (b"303 ", 100, Chunk::Tb303),
        (b"808 ", 100, Chunk::Tr808),
        (b"909 ", 100, Chunk::Tr909),
    ];
    for (tag, short_len, expected_chunk) in devl_cases {
        let mut devl = Vec::new();
        devl.extend_from_slice(b"DEVL");
        push_iff_chunk(&mut devl, tag, &vec![0u8; short_len]);
        let bytes = wrap_rb40(&[
            (b"HEAD", valid_head),
            (b"GLOB", &valid_glob),
            (b"CAT ", &devl),
        ]);
        assert_eq!(
            import(&bytes),
            Err(Fault::Truncated {
                container: Container::Iff,
                chunk: Some(expected_chunk),
            }),
            "short {tag:?} must fault"
        );
    }

    // 3. TRAK truncated header, truncated mid-VLQ, truncated mid-event, and >5-byte VLQ
    let trak_cases: [(&[u8], Fault); 4] = [
        (
            &[0x00, 0x01],
            Fault::Truncated {
                container: Container::Iff,
                chunk: Some(Chunk::Trak),
            },
        ),
        (
            // count = 1, 2-byte continuation VLQ hitting EOF (plus 2 dummy bytes to pass count<=max)
            &[0, 0, 0, 1, 0x80, 0x80, 0x80],
            Fault::Truncated {
                container: Container::Iff,
                chunk: Some(Chunk::Trak),
            },
        ),
        (
            // count = 1, 2-byte VLQ leaving only 1 byte for (ctrl, val)
            &[0, 0, 0, 1, 0x81, 0x00, 0x03],
            Fault::Truncated {
                container: Container::Iff,
                chunk: Some(Chunk::Trak),
            },
        ),
        (
            // count = 1, 6-byte VLQ -> Malformed
            &[0, 0, 0, 1, 0x81, 0x81, 0x81, 0x81, 0x81, 0x00, 0x00, 0x00],
            Fault::Malformed {
                container: Container::Iff,
                chunk: Some(Chunk::Trak),
            },
        ),
    ];
    for (payload, expected) in trak_cases {
        let mut trkl = Vec::new();
        trkl.extend_from_slice(b"TRKL");
        push_iff_chunk(&mut trkl, b"TRAK", payload);
        let bytes = wrap_rb40(&[
            (b"HEAD", valid_head),
            (b"GLOB", &valid_glob),
            (b"CAT ", &trkl),
        ]);
        assert_eq!(import(&bytes), Err(expected));
    }

    // 4. Trailing partial chunk header inside RB40 -> Truncated
    let mut partial_rb40 = Vec::new();
    partial_rb40.extend_from_slice(b"RB40");
    push_iff_chunk(&mut partial_rb40, b"HEAD", valid_head);
    push_iff_chunk(&mut partial_rb40, b"GLOB", &valid_glob);
    partial_rb40.extend_from_slice(b"USRI"); // 4 trailing bytes (< 8 byte chunk header)
    let mut wrapped_partial = Vec::new();
    wrapped_partial.extend_from_slice(b"CAT ");
    wrapped_partial.extend_from_slice(&(partial_rb40.len() as u32).to_be_bytes());
    wrapped_partial.extend_from_slice(&partial_rb40);
    assert_eq!(
        import(&wrapped_partial),
        Err(Fault::Truncated {
            container: Container::Iff,
            chunk: None,
        })
    );

    // 4b. Odd-sized chunk missing its trailing EA IFF-85 pad byte -> Truncated
    let mut unpadded = Vec::new();
    unpadded.extend_from_slice(b"RB40");
    push_iff_chunk(&mut unpadded, b"HEAD", valid_head);
    unpadded.extend_from_slice(b"GLOB");
    unpadded.extend_from_slice(&(valid_glob.len() as u32).to_be_bytes());
    unpadded.extend_from_slice(&valid_glob); // 483 bytes, odd, omitting the 1-byte pad
    let mut wrapped_unpadded = Vec::new();
    wrapped_unpadded.extend_from_slice(b"CAT ");
    wrapped_unpadded.extend_from_slice(&(unpadded.len() as u32).to_be_bytes());
    wrapped_unpadded.extend_from_slice(&unpadded);
    assert_eq!(
        import(&wrapped_unpadded),
        Err(Fault::Truncated {
            container: Container::Iff,
            chunk: Some(Chunk::Glob),
        })
    );

    // 5. SMF inner faults: hdr_len < 6, bad MTrk tag, truncated SysEx TinY block, running status with none, >5-byte VLQ
    assert_eq!(
        import(b"MThd\x00\x00\x00\x04\x00\x01\x00\x01\x00\x08"),
        Err(Fault::Malformed {
            container: Container::Smf,
            chunk: Some(Chunk::MThd),
        })
    );
    let mut bad_mtrk = Vec::new();
    bad_mtrk.extend_from_slice(b"MThd\x00\x00\x00\x06\x00\x01\x00\x01\x00\x08XXXX\x00\x00\x00\x00");
    assert_eq!(
        import(&bad_mtrk),
        Err(Fault::Malformed {
            container: Container::Smf,
            chunk: Some(Chunk::MTrk),
        })
    );
    // Truncated TinY SysEx (< 0x3300 unpacked bytes) inside valid MTrk
    let mut short_tiny = vec![0u8; 64];
    short_tiny[0] = 0xBC;
    short_tiny[1] = 3;
    short_tiny[5..9].copy_from_slice(b"TinY");
    let packed = pack_7bit_sysex(&short_tiny);
    let mut sysex = Vec::new();
    sysex.extend_from_slice(b"\x00\x00\x66\x00\x01\x01\x00");
    sysex.extend_from_slice(&packed);
    let mut trk1 = vec![0x00, 0xF0];
    push_vlq_u32(&mut trk1, sysex.len() as u32);
    trk1.extend_from_slice(&sysex);
    let mut short_smf = Vec::new();
    short_smf.extend_from_slice(b"MThd\x00\x00\x00\x06\x00\x01\x00\x02\x00\x08");
    push_smf_track(&mut short_smf, &[0x00, 0xFF, 0x2F, 0x00]);
    push_smf_track(&mut short_smf, &trk1);
    assert_eq!(
        import(&short_smf),
        Err(Fault::Truncated {
            container: Container::Smf,
            chunk: Some(Chunk::SysEx),
        })
    );
    // Orphan running status byte inside MTrk
    let mut orphan_rs = Vec::new();
    orphan_rs.extend_from_slice(b"MThd\x00\x00\x00\x06\x00\x01\x00\x02\x00\x08");
    push_smf_track(&mut orphan_rs, &[0x00, 0xFF, 0x2F, 0x00]);
    push_smf_track(&mut orphan_rs, &[0x00, 0x40, 0x7F]);
    assert_eq!(
        import(&orphan_rs),
        Err(Fault::Malformed {
            container: Container::Smf,
            chunk: Some(Chunk::MTrk),
        })
    );
}

#[test]
fn tb303_tune_table_octave_down_and_swung_cross_bar_slide_exception() {
    let mut b = IffSongBuilder::new();
    b.title = "   \x01\x02  ".into(); // blank/control title -> fallback "ReBirth Song"
    b.bpm_millis = 0; // out-of-range BPM -> clamped safely to spec min
    b.loop_on = false;
    b.loop_end_bar = 0;
    b.shuffle = 100; // swing_amount = (100/127)*0.36
    b.tb303_params[0][2] = 0; // Tune 0 -> -12.0 st
    b.tb303_params[1][2] = 64; // Tune 64 (deadzone 52..=75) -> 0.0 st
                               // Pattern 0 (shuffled!): step 0 = C1 (down=true -> MIDI 24), step 15 (odd, swung!) = G2 slide -> stops at song end!
    b.tb303_pats[0][0].shuffle = true;
    b.tb303_pats[0][0].steps[0] = Raw303Step {
        note: 0,
        down: true,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][0].steps[15] = Raw303Step {
        note: 7,
        slide: true,
        rest: false,
        ..Default::default()
    };
    b.tracks[1].push((0, 1, 0));

    let project = import(&b.build()).expect("tb303 tune/down/swung slide import");
    assert_eq!(project.song().title.as_str(), "ReBirth Song");
    assert_eq!(project.song().tempo.as_f32(), 20.0);

    let inst_a = find_rack(&project, "TB-303 A").instrument().unwrap();
    let ta = resolve_tb303_targets(inst_a).unwrap();
    assert_eq!(
        inst_a.param(InstrumentParam::Module {
            zone: ta.zone,
            module: ta.vco,
            param: ModuleParam::Tune,
        }),
        Some(-12.0)
    );
    let inst_b = find_rack(&project, "TB-303 B").instrument().unwrap();
    let tb = resolve_tb303_targets(inst_b).unwrap();
    assert_eq!(
        inst_b.param(InstrumentParam::Module {
            zone: tb.zone,
            module: tb.vco,
            param: ModuleParam::Tune,
        }),
        Some(0.0)
    );

    let score = eval_score!(&project);
    let lane_a = project.arrangement().lanes()[0].id;
    let s0 = score
        .events_in(0)
        .find(|e| e.lane() == Some(lane_a))
        .unwrap();
    assert_eq!(s0.tones().lead().pitch.get(), 24); // C1 (36 - 12)

    // Step 15 is odd & swung AND adjusted via Play.exceptions to Stop gate (1.05):
    // must keep BOTH adjusted gate 1.05 AND swing micro-offset!
    let s15 = score
        .events_in(15)
        .find(|e| e.lane() == Some(lane_a))
        .unwrap();
    assert!((s15.tones().lead().gate.as_f32() - 1.05).abs() < 1e-3);
    let expected_swing = (100.0 / 127.0) * 0.36;
    assert!((s15.start().steps() - expected_swing).abs() < 0.01);

    // Verify exact TB-303 center tune deadzone edges (52..=75 -> 0 st, 51 -> -1 st, 76 -> +1 st)
    assert_eq!(tb303_tune(Knob::clamped(51)), -1.0);
    assert_eq!(tb303_tune(Knob::clamped(52)), 0.0);
    assert_eq!(tb303_tune(Knob::clamped(75)), 0.0);
    assert_eq!(tb303_tune(Knob::clamped(76)), 1.0);
}

#[test]
fn smf_1x_full_midi_cc_and_running_status_coverage() {
    let mut b = SmfSongBuilder::new();
    b.loop_len_bars = 8;
    b.dist_enabled = true;
    b.dist_chan = 0; // 303A
    b.pcf_enabled = true;
    b.pcf_target_v1 = 1; // 303B
    b.ch_send = [20, 40, 0];
    b.tb303_pats[0][0].steps[0].rest = false;
    b.tr808_pats[0].steps[0][1] = 1;
    b.tr808_pats[0].steps[0][3] = 1;

    // Exercise all Track 2..5 MIDI CCs: level, pan, send, pattern, enable, 303 knobs+wave,
    // 808 accent/voice knobs/signed tom tune/selectors, master level, dist, delay, PCF
    b.cc_tracks[0].extend_from_slice(&[
        (16, 7, 80),   // 303A level
        (16, 10, 100), // 303A pan
        (16, 12, 90),  // 303A send
        (32, 16, 120), // 303A tune
        (32, 18, 110), // 303A res
        (32, 19, 100), // 303A env mod
        (32, 20, 40),  // 303A decay
        (32, 21, 120), // 303A accent
        (32, 22, 1),   // 303A wave -> Pulse
    ]);
    b.tr808_knobs[8] = (-64i8) as u8; // static LT tune: (-64/2)+64 = 32 -> -2.0 st
    b.cc_tracks[2].extend_from_slice(&[
        (16, 16, 110), // 808 accent (emits 0xB0 status)
        (16, 17, 70),  // 808 BD level (running status)
        (16, 24, 64),  // 808 LT signed tom tune (running status): (64/2)+64 = 96 -> +2.0 st
        (32, 25, 0),   // 808 LT -> LC selector switch (running status)
    ]);
    b.cc_tracks[3].extend_from_slice(&[
        (16, 7, 60),   // Master level
        (16, 16, 110), // Dist amount
        (32, 17, 1),   // Dist -> 303B
        (48, 18, 0),   // Dist disable
        (16, 19, 6),   // Delay steps
        (16, 20, 100), // Delay feedback
        (16, 21, 30),  // Delay pan
        (32, 22, 0),   // Delay disable
        (16, 23, 0),   // Delay triplet mode
        (16, 24, 110), // PCF cutoff
        (16, 25, 90),  // PCF res
        (16, 26, 100), // PCF env amt
        (16, 27, 10),  // PCF env pat
        (16, 28, 30),  // PCF env decay
        (16, 29, 0),   // PCF BandPass
        (32, 30, 0),   // PCF disable
        (48, 31, 2),   // PCF target -> 808
    ]);

    let project = import(&b.build()).expect("full SMF 1.x CC import");
    assert_eq!(project.arrangement().lanes().len(), 3);
    assert!(project.modulations().len() >= 15);

    // Verify running-status CC 24 signed 808 LT tune (+2 st at step 8, not 0 st) and
    // running-status 303A wave switch to Pulse at step 16 via cadence-eval Walk.
    let r_808 = find_rack(&project, "TR-808");
    let inst_808 = r_808.instrument().unwrap();
    let lt_zone = find_drum_zone_id(inst_808, drum_keys::LT).unwrap();
    let lt_smp = find_zone_sampler(inst_808.zone(lt_zone).unwrap()).unwrap();
    let lt_addr = Address::Instrument {
        rack: r_808.id(),
        param: InstrumentParam::Module {
            zone: lt_zone,
            module: lt_smp,
            param: ModuleParam::CoarseTune,
        },
    };
    let r_303a = find_rack(&project, "TB-303 A");
    let t_303a = resolve_tb303_targets(r_303a.instrument().unwrap()).unwrap();
    let wave_addr = Address::Instrument {
        rack: r_303a.id(),
        param: InstrumentParam::Module {
            zone: t_303a.zone,
            module: t_303a.vco,
            param: ModuleParam::Waveform,
        },
    };
    let grooves = GrooveBank::empty();
    let mut walk = Walk::new(project.parts(), &grooves);
    let lt_step8 = walk.value(lt_addr, Moment::Step(8)).unwrap().unwrap();
    assert!(
        (lt_step8 - 2.0).abs() < 0.1,
        "1.x running-status CC 24 signed tom tune 64 must map to +2 st, got {lt_step8}"
    );
    let pulse_val = choice_value(ModuleParam::Waveform.spec(), "pulse");
    let wave_step16 = walk.value(wave_addr, Moment::Step(16)).unwrap().unwrap();
    assert!(
        (wave_step16 - pulse_val).abs() < 1e-3,
        "running-status 303A CC 22 must switch waveform to Pulse at step 16, got {wave_step16}"
    );

    let score = eval_score!(&project);
    let lane_808 = project.arrangement().lanes()[2].id;
    // Before step 16 (pos 32): LT (38); at step 16+: LC (47)!
    assert!(score
        .events_in(0)
        .any(|e| e.lane() == Some(lane_808) && e.tones().lead().pitch.get() == drum_keys::LT));
    assert!(score
        .events_in(16)
        .any(|e| e.lane() == Some(lane_808) && e.tones().lead().pitch.get() == drum_keys::LC));
}

#[test]
fn dominant_bed_emits_section_silence_and_drum_kit_choke_groups_hold() {
    let mut b = IffSongBuilder::new();
    b.loop_end_bar = 16;
    b.tr808_pats[0].steps[0][1] = 1; // BD
                                     // Bars 0..4, 4..8, 12..16 play 808 pat 0 (3 of 4 spans = strict majority DominantBed).
                                     // Bars 8..12 disable 808 for bars 8..10 (leading silence), re-enable for bar 10..11,
                                     // and disable for bar 11..12 (trailing silence) -> must emit BOTH leading and trailing
                                     // Item::Silence inside the Break section.
                                     // Use 303A switching at bar 4 (transposed by +7 semitones!) so there are 4 distinct spans
                                     // AND TB-303 Transform::Transpose node reuse is also exercised.
    b.tb303_pats[0][0].steps[0].rest = false;
    b.tb303_pats[0][0].steps[0].note = 0; // C
    b.tb303_pats[0][0].steps[4].rest = false;
    b.tb303_pats[0][0].steps[4].note = 3; // D#
    b.tb303_pats[0][1].steps[0].rest = false;
    b.tb303_pats[0][1].steps[0].note = 7; // G (+7 st)
    b.tb303_pats[0][1].steps[4].rest = false;
    b.tb303_pats[0][1].steps[4].note = 10; // A# (+7 st)
    b.tracks[1].extend_from_slice(&[
        (4 * POS_PER_BAR, 1, 1),
        (8 * POS_PER_BAR, 1, 0),
        (12 * POS_PER_BAR, 1, 1),
    ]);
    b.tracks[3].extend_from_slice(&[
        (8 * POS_PER_BAR, 0, 0),  // bar 8..10 OFF (leading silence)
        (10 * POS_PER_BAR, 0, 1), // bar 10..11 ON
        (11 * POS_PER_BAR, 0, 0), // bar 11..12 OFF (trailing silence)
        (12 * POS_PER_BAR, 0, 1), // bar 12..16 ON (bed)
    ]);

    let project = import(&b.build()).expect("dominant bed + silence import");
    let section_silences: Vec<(i32, u32)> = project
        .arrangement()
        .items()
        .filter_map(|(sheet, it)| {
            (matches!(sheet, SheetRef::Section(_)) && it.is_silence())
                .then_some((it.start(), it.length()))
        })
        .collect();
    assert!(
        section_silences.contains(&(0, 32)) && section_silences.contains(&(48, 16)),
        "DominantBed break must emit both leading (0..32) and trailing (48..64) Section Silence, got {section_silences:?}"
    );

    // Transposed duplicate melody reuses a single base Notes node via Transform::Transpose(+7).
    let has_transpose = project.nodes().iter().any(|n| {
        matches!(
            n.body(),
            Body::Apply {
                transform: Transform::Transpose { semitones: 7 },
                ..
            }
        )
    });
    assert!(
        has_transpose,
        "transposed TB-303 pattern must share its base via Transform::Transpose"
    );

    // Verify TR-808 & TR-909 CH/OH choke group 1 and non-hat zones unchoked
    for kit_name in ["TR-808", "TR-909"] {
        let inst = find_rack(&project, kit_name).instrument().unwrap();
        for (_, z) in inst.zones() {
            let key = z.keys().low();
            if key == drum_keys::CH || key == drum_keys::OH {
                assert!(
                    z.choke_group().is_some(),
                    "{kit_name} hat key {key} must choke"
                );
            } else {
                assert!(
                    z.choke_group().is_none(),
                    "{kit_name} key {key} must not choke"
                );
            }
        }
    }

    // Verify silence during bars 8..10 (steps 128..160) & bar 11..12 (steps 176..192),
    // and notes at bar 0, bar 10 (step 160), and bar 12 (step 192) on TR-808 in compiled Score!
    let score = eval_score!(&project);
    let lane_808 = project.arrangement().lanes()[2].id;
    let lane_303a = project.arrangement().lanes()[0].id;
    assert!(score.events_in(0).any(|e| e.lane() == Some(lane_808)));
    assert!(
        !score.events_in(128).any(|e| e.lane() == Some(lane_808)),
        "leading section silence must mask DominantBed at bar 8"
    );
    assert!(
        score.events_in(160).any(|e| e.lane() == Some(lane_808)),
        "TR-808 must sound at bar 10"
    );
    assert!(
        !score.events_in(176).any(|e| e.lane() == Some(lane_808)),
        "trailing section silence must mask DominantBed at bar 11"
    );
    assert!(score.events_in(192).any(|e| e.lane() == Some(lane_808)));
    // Also verify the +7 semitone transposed TB-303 pitch at bar 4 (step 64) vs bar 0 (step 0).
    let p0 = score
        .events_in(0)
        .find(|e| e.lane() == Some(lane_303a))
        .expect("303A note at bar 0")
        .tones()
        .lead()
        .pitch
        .get();
    let p4 = score
        .events_in(64)
        .find(|e| e.lane() == Some(lane_303a))
        .expect("303A transposed note at bar 4")
        .tones()
        .lead()
        .pitch
        .get();
    assert_eq!(p4, p0 + 7);
}

#[test]
fn v40_mixer_drops_unknown_controllers_and_honors_tick0_and_oob_turnoffs() {
    // 1. Unknown v4.0 controllers (ctrl 2, sub == 7 on channels 0..=2 -> 11, 19, 27) must be
    // dropped cleanly without colliding with v4.2 PcfTarget / 808 Pan / 909 Dist.
    let mut b_unknown = IffSongBuilder::new();
    b_unknown.version = (4, 0, 0);
    b_unknown.loop_end_bar = 4;
    b_unknown.pcf = [1, 60, 80, 90, 5, 75, 1];
    b_unknown.dist = [1, 80, 64];
    b_unknown.tracks[0].extend_from_slice(&[
        (32, 2, 3),    // invalid in v4.0 (must not become v4.2 PcfTarget -> 808)
        (32, 11, 1),   // ch0 sub == 7
        (32, 19, 127), // ch1 sub == 7 (must not become v4.2 808 Pan)
        (32, 27, 1),   // ch2 sub == 7 (must not become v4.2 909 Dist)
    ]);
    let p_unknown = import(&b_unknown.build()).expect("v4.0 unknown ctrl import");
    assert!(find_rack(&p_unknown, "TR-808").strip().chain().is_empty());
    assert!(find_rack(&p_unknown, "TR-909").strip().chain().is_empty());
    assert!(
        p_unknown.modulations().is_empty(),
        "spurious v4.0 controllers must emit zero modulations"
    );

    // 2. Tick-0 turn-off (0, 1, 0) when MIXR Master Comp is ON must disable Master Comp,
    // while simultaneous tick-0 turn-on (0, 10, 1) + turn-off (0, 1, 0) still honors turn-on.
    let mut b_tick0_off = IffSongBuilder::new();
    b_tick0_off.version = (4, 0, 0);
    b_tick0_off.comp = [1, 80, 50];
    b_tick0_off.comp_target = 1; // Master ON in MIXR
    b_tick0_off.tracks[0].push((0, 1, 0)); // genuine tick-0 turn-off
    let p_tick0_off = import(&b_tick0_off.build()).expect("v4.0 tick-0 turn-off import");
    assert!(
        p_tick0_off.mixer().master().chain().is_empty(),
        "v4.0 tick-0 turn-off must disable Master Compressor"
    );

    let mut b_tick0_race = IffSongBuilder::new();
    b_tick0_race.version = (4, 0, 0);
    b_tick0_race.comp = [1, 80, 50];
    b_tick0_race.comp_target = 1; // Master ON in MIXR
    b_tick0_race.tracks[0].extend_from_slice(&[
        (0, 10, 1), // ch0 (303A) Comp ON at tick 0
        (0, 1, 0),  // Master Comp OFF at same tick 0 -> dropped by precedence
    ]);
    let p_tick0_race = import(&b_tick0_race.build()).expect("v4.0 tick-0 precedence import");
    assert!(find_rack(&p_tick0_race, "TB-303 A")
        .strip()
        .chain()
        .iter()
        .any(|e| e.kind().tag() == EffectKindTag::Compressor));

    // 3. Out-of-range v4.0 TRAK event (delta 40_000 >= 32_000) must be skipped without
    // poisoning last_comp_pos, so a subsequent valid turn-off (delta 32 -> pos 32) takes effect.
    let mut head = vec![0u8; 10];
    head[0..4].copy_from_slice(b"[T[T");
    head[4] = 0xBC;
    head[5] = 4;
    head[6] = 0;
    head[7] = 0;
    let mut glob = vec![0u8; 483];
    glob[0] = 1; // song_mode
    glob[1] = 1; // loop_on
    glob[2..6].copy_from_slice(&120_000u32.to_be_bytes());
    glob[10..14].copy_from_slice(&(4 * TICKS_PER_BAR).to_be_bytes());
    let mut devl = Vec::new();
    devl.extend_from_slice(b"DEVL");
    let mut mixr = vec![0u8; 64];
    mixr[0] = 100;
    mixr[1] = 1; // v4.0 Master Comp ON
    for c in 0..4 {
        let base = 16 + 12 * c;
        mixr[base + 1] = 100;
        mixr[base + 2] = 64;
    }
    push_iff_chunk(&mut devl, b"MIXR", &mixr);
    push_iff_chunk(&mut devl, b"COMP", &[1, 80, 50]);

    // Raw TRAK 0 with exact deltas: (delta=40_000, ctrl=1, val=1), (delta=32, ctrl=1, val=0)
    let mut trak0 = Vec::new();
    trak0.extend_from_slice(&2u32.to_be_bytes());
    push_vlq_u32(&mut trak0, 40_000);
    trak0.extend_from_slice(&[1, 1]);
    push_vlq_u32(&mut trak0, 32);
    trak0.extend_from_slice(&[1, 0]);
    let mut trkl = Vec::new();
    trkl.extend_from_slice(b"TRKL");
    push_iff_chunk(&mut trkl, b"TRAK", &trak0);

    let mut rb40 = Vec::new();
    rb40.extend_from_slice(b"RB40");
    push_iff_chunk(&mut rb40, b"HEAD", &head);
    push_iff_chunk(&mut rb40, b"GLOB", &glob);
    push_iff_chunk(&mut rb40, b"CAT ", &devl);
    push_iff_chunk(&mut rb40, b"CAT ", &trkl);
    let mut wrapped = Vec::new();
    wrapped.extend_from_slice(b"CAT ");
    wrapped.extend_from_slice(&(rb40.len() as u32).to_be_bytes());
    wrapped.extend_from_slice(&rb40);

    let p_oob = import(&wrapped).expect("v4.0 OOB event skipped cleanly");
    let comp_dev = p_oob
        .mixer()
        .master()
        .chain()
        .iter()
        .find(|e| e.kind().tag() == EffectKindTag::Compressor)
        .expect("Master Comp initially active before step 16");
    let comp_on_target = Target::Param(Address::Mixer(MixerParam::Effect {
        device: comp_dev.id(),
        param: EffectParam::Mix,
    }));
    assert!(
        p_oob.modulations().moving(comp_on_target).is_some(),
        "valid turn-off at pos 32 after skipped OOB event must emit Master Comp bypass modulation"
    );
}

#[test]
fn smf_rejects_non_format1_overflowing_vlq_short_sysex_and_non_tiny_sysex() {
    // 1. Non-format-1 SMF (format 0 and format 2) carrying a valid TinY SysEx -> NotASong
    let valid_smf = SmfSongBuilder::new().build();
    for fmt in [0u16, 2u16] {
        let mut bad_fmt = valid_smf.clone();
        bad_fmt[8..10].copy_from_slice(&fmt.to_be_bytes());
        assert_eq!(import(&bad_fmt), Err(Fault::NotASong));
    }

    // 2. 5-byte SMF VLQ whose 32-bit value overflows (even though byte 5 has bit 7 == 0)
    let mut overflow_vlq = Vec::new();
    overflow_vlq.extend_from_slice(b"MThd\x00\x00\x00\x06\x00\x01\x00\x02\x00\x08");
    push_smf_track(&mut overflow_vlq, &[0x00, 0xFF, 0x2F, 0x00]);
    push_smf_track(
        &mut overflow_vlq,
        &[0x90, 0x80, 0x80, 0x80, 0x00, 0xFF, 0x2F, 0x00],
    );
    assert_eq!(
        import(&overflow_vlq),
        Err(Fault::Malformed {
            container: Container::Smf,
            chunk: Some(Chunk::MTrk),
        })
    );

    // 3. ReBirth SysEx header (00 00 66 .. 01 00) truncated to < 9 unpacked bytes -> Truncated(SysEx)
    let mut short_sysex_data = Vec::new();
    short_sysex_data.extend_from_slice(b"\x00\x00\x66\x00\x01\x01\x00");
    short_sysex_data.extend_from_slice(&pack_7bit_sysex(&[0xBC, 3, 0, 0, 0, b'T', b'i'])); // 7 unpacked bytes
    let mut trk_short = vec![0x00, 0xF0];
    push_vlq_u32(&mut trk_short, short_sysex_data.len() as u32);
    trk_short.extend_from_slice(&short_sysex_data);
    let mut smf_short = Vec::new();
    smf_short.extend_from_slice(b"MThd\x00\x00\x00\x06\x00\x01\x00\x02\x00\x08");
    push_smf_track(&mut smf_short, &[0x00, 0xFF, 0x2F, 0x00]);
    push_smf_track(&mut smf_short, &trk_short);
    assert_eq!(
        import(&smf_short),
        Err(Fault::Truncated {
            container: Container::Smf,
            chunk: Some(Chunk::SysEx),
        })
    );

    // 4. Full-size ReBirth SysEx lacking the 'TinY' signature -> NotASong
    let mut non_tiny = vec![0u8; 0x3300];
    non_tiny[0] = 0xBC;
    non_tiny[1] = 3;
    non_tiny[5..9].copy_from_slice(b"XXXX");
    let mut non_tiny_sysex = Vec::new();
    non_tiny_sysex.extend_from_slice(b"\x00\x00\x66\x00\x01\x01\x00");
    non_tiny_sysex.extend_from_slice(&pack_7bit_sysex(&non_tiny));
    let mut trk_non_tiny = vec![0x00, 0xF0];
    push_vlq_u32(&mut trk_non_tiny, non_tiny_sysex.len() as u32);
    trk_non_tiny.extend_from_slice(&non_tiny_sysex);
    let mut smf_non_tiny = Vec::new();
    smf_non_tiny.extend_from_slice(b"MThd\x00\x00\x00\x06\x00\x01\x00\x02\x00\x08");
    push_smf_track(&mut smf_non_tiny, &[0x00, 0xFF, 0x2F, 0x00]);
    push_smf_track(&mut smf_non_tiny, &trk_non_tiny);
    assert_eq!(import(&smf_non_tiny), Err(Fault::NotASong));
}

#[test]
fn tr909_flam_offset_tracks_bpm_and_flam_knob_numerically() {
    let measure_flam = |bpm_millis: u32, flam_knob: u8| -> f32 {
        let mut b = IffSongBuilder::new();
        b.bpm_millis = bpm_millis;
        b.loop_end_bar = 1;
        b.tr909_params[29] = flam_knob;
        b.tr909_pats[0].steps[0][1] = 3; // BD flam hit (code 3)
        let project = import(&b.build()).expect("909 flam import");
        let score = eval_score!(&project);
        let lane_909 = project.arrangement().lanes()[3].id;
        let hits: Vec<f32> = score
            .events_in(0)
            .filter(|e| e.lane() == Some(lane_909) && e.tones().lead().pitch.get() == drum_keys::BD)
            .map(|e| e.start().steps())
            .collect();
        assert_eq!(hits.len(), 2, "flam must emit grace + delayed main hit");
        hits.into_iter().fold(0.0_f32, f32::max)
    };

    // Hardware TR-909 flam interval spans 10..=42 ms across knob 0..=127.
    // 120 BPM (step = 125 ms): flam = 0 (10 ms) -> 0.080 steps; flam = 127 (42 ms) -> 0.336 steps.
    let tight_120 = measure_flam(120_000, 0);
    assert!(
        (tight_120 - 0.080).abs() < 0.002,
        "120 BPM tightest flam (10 ms) must be ~0.080 steps, got {tight_120}"
    );
    let wide_120 = measure_flam(120_000, 127);
    assert!(
        (wide_120 - 0.336).abs() < 0.002,
        "120 BPM widest flam (42 ms) must be ~0.336 steps, got {wide_120}"
    );
    // 180 BPM (step = 83.333 ms): flam = 0 (10 ms) -> 0.120 steps; flam = 127 (42 ms -> 0.504 clamped to 0.48).
    let tight_180 = measure_flam(180_000, 0);
    assert!(
        (tight_180 - 0.120).abs() < 0.002,
        "180 BPM tightest flam (10 ms) must be ~0.120 steps, got {tight_180}"
    );
    let wide_180 = measure_flam(180_000, 127);
    assert!(
        (wide_180 - 0.48).abs() < 0.002,
        "180 BPM widest flam must clamp to 0.48 steps, got {wide_180}"
    );
}

#[test]
fn mixer_mute_automation_creates_break_section_boundaries() {
    let mut b = IffSongBuilder::new();
    b.loop_end_bar = 16;
    // Constant patterns on all 4 devices for all 16 bars (zero pattern switches!).
    b.tb303_pats[0][0].steps[0].rest = false;
    b.tb303_pats[1][0].steps[0].rest = false;
    b.tr808_pats[0].steps[0][1] = 1;
    b.tr909_pats[0].steps[0][1] = 1;
    // Mute 303A (ctrl 5), 808 (ctrl 17), and 909 (ctrl 23) during bars 8..12, unmute at bar 12.
    b.tracks[0].extend_from_slice(&[
        (8 * POS_PER_BAR, 5, 0),
        (8 * POS_PER_BAR, 17, 0),
        (8 * POS_PER_BAR, 23, 0),
        (12 * POS_PER_BAR, 5, 1),
        (12 * POS_PER_BAR, 17, 1),
        (12 * POS_PER_BAR, 23, 1),
    ]);

    let project = import(&b.build()).expect("mixer mute break import");
    let starts: Vec<u32> = project
        .arrangement()
        .instances()
        .iter()
        .map(|inst| inst.start)
        .collect();
    assert!(
        starts.contains(&128) && starts.contains(&192),
        "mixer mute drop at bars 8..12 must place section boundaries at steps 128 and 192, got {starts:?}"
    );
}

#[test]
fn odd_length_pattern_preserves_restart_phase_across_mid_song_and_section_splits() {
    let mut b = IffSongBuilder::new();
    b.loop_end_bar = 16;

    // 303A: 5-step pattern 0 runs bars 0..8, switches to 16-step pattern 1 at bar 8.
    // Because 808 changes at bars 4, 8, 12, 303A is SectionOwned and its 5-step item is clipped
    // across the bar-4 section boundary (step 64 -> Phase::Restart with offset 64 % 5 = 4).
    b.tb303_pats[0][0].length = 5;
    b.tb303_pats[0][0].steps[0] = Raw303Step {
        note: 0,
        rest: false,
        ..Default::default()
    };
    b.tb303_pats[0][1].length = 16;
    b.tb303_pats[0][1].steps[0] = Raw303Step {
        note: 7,
        rest: false,
        ..Default::default()
    };
    b.tracks[1].push((8 * POS_PER_BAR, 1, 1));

    // TR-808: 5-step pattern 0 (LT/LC on step 0) runs bars 0..4, with LT->LC selector switch
    // mid-song at bar 1 (step 16) splitting the segment -> must keep Phase::Restart offset
    // so LC fires on step 20 (5-step cadence: 0, 5, 10, 15, 20), NOT resetting to step 16!
    b.tr808_pats[0].length = 5;
    b.tr808_pats[0].steps[0][3] = 1; // LT / LC
    b.tr808_pats[1].length = 16;
    b.tr808_pats[1].steps[0][1] = 1; // BD
    b.tracks[3].extend_from_slice(&[
        (POS_PER_BAR, 11, 0),     // LT -> LC at bar 1 (step 16)
        (4 * POS_PER_BAR, 1, 1),  // switch to pat 1 at bar 4 (creates section boundary)
        (8 * POS_PER_BAR, 0, 0),  // break at bar 8
        (12 * POS_PER_BAR, 0, 1), // return at bar 12
    ]);

    let project = import(&b.build()).expect("odd-length split phase import");
    let score = eval_score!(&project);
    let lane_303a = project.arrangement().lanes()[0].id;
    let lane_808 = project.arrangement().lanes()[2].id;

    // 303A across bar-4 section boundary (steps 60..75): exact 5-step grid (60, 65, 70, 75),
    // NOT reset to step 64!
    let hits_303a: Vec<usize> = (60..=75)
        .filter(|&s| score.events_in(s).any(|e| e.lane() == Some(lane_303a)))
        .collect();
    assert_eq!(
        hits_303a,
        vec![60, 65, 70, 75],
        "section-owned 5-step pattern must preserve Restart offset across bar-4 boundary"
    );

    // TR-808 across bar-1 selector switch (steps 15..25): LT at 15, NO reset at 16, LC at 20 & 25!
    assert!(score
        .events_in(15)
        .any(|e| e.lane() == Some(lane_808) && e.tones().lead().pitch.get() == drum_keys::LT));
    assert!(
        !score.events_in(16).any(|e| e.lane() == Some(lane_808)),
        "mid-song selector split must not reset 5-step pattern to step 16"
    );
    assert!(score
        .events_in(20)
        .any(|e| e.lane() == Some(lane_808) && e.tones().lead().pitch.get() == drum_keys::LC));
    assert!(score
        .events_in(25)
        .any(|e| e.lane() == Some(lane_808) && e.tones().lead().pitch.get() == drum_keys::LC));
}

#[test]
fn drum_zone_automation_does_not_splice_modules_when_budget_is_full() {
    // Build a minimal song whose TR-808 BD and SD start with open Tone/Snappy (127) and full
    // Decay (127) (so static build splices neither Filter nor Decay Env), then automate them.
    let mut b = IffSongBuilder::new();
    b.loop_end_bar = 4;
    b.tr808_params[4] = 127; // BD tone fully open (no static filter)
    b.tr808_params[5] = 127; // BD decay full sustain (no static decay env)
    b.tr808_params[7] = 127; // SD tone fully open
    b.tr808_params[8] = 127; // SD snappy fully open
    b.tracks[3].extend_from_slice(&[
        (16, 4, 20), // BD tone drop
        (16, 5, 20), // BD decay drop
        (16, 7, 20), // SD tone drop (SD pair path)
    ]);
    let raw = b.build();
    let song = crate::parse_song(&raw).expect("parse synthetic song");

    let mut clean_b = IffSongBuilder::new();
    clean_b.tr808_params[4] = 127;
    clean_b.tr808_params[5] = 127;
    clean_b.tr808_params[7] = 127;
    clean_b.tr808_params[8] = 127;
    let base = import(&clean_b.build()).expect("clean base project");

    let r_808_id = find_rack(&base, "TR-808").id();
    let bd_zone_id =
        find_drum_zone_id(base.mixer().instrument(r_808_id).unwrap(), drum_keys::BD).unwrap();
    let sd_zone_id =
        find_drum_zone_id(base.mixer().instrument(r_808_id).unwrap(), drum_keys::SD).unwrap();
    for zid in [bd_zone_id, sd_zone_id] {
        let z = base
            .mixer()
            .instrument(r_808_id)
            .unwrap()
            .zone(zid)
            .unwrap();
        assert!(z
            .graph()
            .modules()
            .iter()
            .all(|m| !matches!(m.kind.tag(), ModuleKindTag::Filter | ModuleKindTag::Env)));
    }

    let r_303a_id = find_rack(&base, "TB-303 A").id();
    let r_303b_id = find_rack(&base, "TB-303 B").id();
    let r_909_id = find_rack(&base, "TR-909").id();
    let r_echo_id = find_rack(&base, "Echo").id();
    let delay_id = find_rack(&base, "Echo").strip().chain()[0].id();

    let mut draft = base.draft();
    // Fill `nodes` to `MAX_NODES` so `ModSink::has_budget()` is false.
    let mut next_node_id = NodeId::new(1000).unwrap();
    while draft.parts().nodes.len() < cadence_model::material::nodes::MAX_NODES {
        let nid = next_node_id;
        next_node_id = nid.next().unwrap();
        let node = Node::new(
            nid,
            None,
            Body::Values {
                period: 64,
                mode: ValueMode::Hold,
                unit: ValueUnit::Normalized,
                points: vec![
                    Point {
                        step: 0,
                        value: 0.0,
                    },
                    Point {
                        step: 32,
                        value: 1.0,
                    },
                ],
            },
        )
        .unwrap();
        draft.apply(Edit::Nodes(nodes::Edit::Add(node))).unwrap();
    }

    let fx = crate::convert::build_fx_timelines(&song, 64);
    let routing = crate::automation::AutomationRouting {
        channels: song.channels(),
        rack_ids: &[r_303a_id, r_303b_id, r_808_id, r_909_id],
        echo_id: r_echo_id,
        delay_dev_id: delay_id,
        drive_dev_ids: [None; 4],
        pcf_dev_ids: [None; 4],
        comp_dev_ids: [None; 4],
        master_comp_id: None,
    };
    let mut used_names = std::collections::HashSet::new();
    let mut mod_cursor = Some(ModulationId::new(1000).unwrap());
    let mut node_cursor = Some(next_node_id);
    let mut alloc_node = || {
        let cur = node_cursor?;
        node_cursor = cur.next();
        Some(cur)
    };
    let mut alloc_mod = || {
        let cur = mod_cursor?;
        mod_cursor = cur.next();
        Some(cur)
    };
    crate::automation::apply_song_automations(
        &song,
        &fx,
        &routing,
        &mut draft,
        &mut used_names,
        &mut alloc_node,
        &mut alloc_mod,
    );

    let finished = draft.finish().expect("draft remains valid");
    for zid in [bd_zone_id, sd_zone_id] {
        let z = finished
            .mixer()
            .instrument(r_808_id)
            .unwrap()
            .zone(zid)
            .unwrap();
        assert!(
            z.graph()
                .modules()
                .iter()
                .all(|m| !matches!(m.kind.tag(), ModuleKindTag::Filter | ModuleKindTag::Env)),
            "budget exhaustion must not leave un-driven Filter or Decay Env spliced into drum zone"
        );
    }
}
