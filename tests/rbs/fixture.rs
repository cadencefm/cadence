//! Synthetic clean-room ReBirth 2.0 (`RB40` v4.2 IFF) and ReBirth 1.x (`MThd` + `TinY` SysEx)
//! binary fixture builders for `tests/rbs_import.rs`.

#![allow(dead_code)]

const TICKS_PER_BAR: u32 = 768;

pub fn iff_chunk(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len() + 1);
    out.extend_from_slice(tag);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
    out
}

pub fn iff_cat(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(kind);
    for c in children {
        body.extend_from_slice(c);
    }
    iff_chunk(b"CAT ", &body)
}

pub fn push_vlq(buf: &mut Vec<u8>, mut val: u32) {
    let mut stack = [0u8; 5];
    let mut n = 0usize;
    stack[n] = (val & 0x7F) as u8;
    n += 1;
    val >>= 7;
    while val > 0 {
        stack[n] = ((val & 0x7F) as u8) | 0x80;
        n += 1;
        val >>= 7;
    }
    for i in (0..n).rev() {
        buf.push(stack[i]);
    }
}

pub fn make_trak(events: &[(u32, u8, u8)]) -> Vec<u8> {
    let mut sorted = events.to_vec();
    sorted.sort_by_key(|&(pos, _, _)| pos);
    let mut b = Vec::new();
    b.extend_from_slice(&(sorted.len() as u32).to_be_bytes());
    let mut prev = 0u32;
    for &(pos, ctrl, val) in &sorted {
        let d = pos.saturating_sub(prev);
        prev = pos;
        push_vlq(&mut b, d);
        b.push(ctrl);
        b.push(val);
    }
    iff_chunk(b"TRAK", &b)
}

#[derive(Clone)]
pub struct SyntheticRbs {
    pub bars: u32,
    pub loop_start_bar: u32,
    pub loop_on: bool,
    pub bpm_millis: u32,
    pub shuffle: u8,
    pub song_mode: bool,
    pub mixr: [u8; 64],
    pub dely: [u8; 8],
    pub pcf: [u8; 12],
    pub dist: [u8; 8],
    pub comp: [u8; 8],
    pub tb1: Vec<u8>,
    pub tb2: Vec<u8>,
    pub t808: Vec<u8>,
    pub t909: Vec<u8>,
    pub tracks: [Vec<(u32, u8, u8)>; 9],
}

impl SyntheticRbs {
    pub fn new(bars: u32) -> Self {
        let mut mixr = [0u8; 64];
        mixr[0] = 112;
        for c in 0..4 {
            let b = 16 + 12 * c;
            mixr[b] = 1;
            mixr[b + 1] = 100;
            mixr[b + 2] = 64;
        }

        let mut tb1 = vec![0u8; 1097];
        tb1[0..9].copy_from_slice(&[1, 0, 64, 52, 85, 80, 72, 95, 0]);
        for pat in 0..32 {
            let base = 9 + pat * 34;
            tb1[base + 1] = 16;
            for s in 0..16 {
                tb1[base + 2 + s * 2 + 1] = 0x10;
            }
        }
        let mut tb2 = tb1.clone();
        tb2[0] = 0;

        let mut t808 = vec![0u8; 6238];
        t808[2] = 48;
        for idx in [3, 6, 9, 12, 15, 18, 20, 22, 23, 26, 28] {
            t808[idx] = 100;
        }
        for idx in [4, 5, 7, 8, 10, 13, 16, 25, 27] {
            t808[idx] = 64;
        }
        for pat in 0..32 {
            t808[30 + pat * 194 + 1] = 16;
        }

        let mut t909 = vec![0u8; 6239];
        t909[2] = 40;
        for idx in [3, 7, 11, 14, 17, 20, 21, 22, 25, 27] {
            t909[idx] = 100;
        }
        for idx in [
            4, 5, 6, 8, 9, 10, 12, 13, 15, 16, 18, 19, 23, 24, 26, 28, 29,
        ] {
            t909[idx] = 64;
        }
        for pat in 0..32 {
            t909[31 + pat * 194 + 1] = 16;
        }

        Self {
            bars,
            loop_start_bar: 0,
            loop_on: true,
            bpm_millis: 134_000,
            shuffle: 0,
            song_mode: true,
            mixr,
            dely: [1, 3, 1, 64, 64, 0, 0, 0],
            pcf: [0, 55, 75, 80, 2, 70, 1, 0, 0, 0, 0, 0],
            dist: [0, 70, 20, 0, 0, 0, 0, 0],
            comp: [0, 70, 56, 0, 0, 0, 0, 0],
            tb1,
            tb2,
            t808,
            t909,
            tracks: std::array::from_fn(|i| if i == 0 { Vec::new() } else { vec![(0, 0, 0)] }),
        }
    }

    pub fn set_303_pat_step(&mut self, which: usize, pat: usize, step: usize, note: u8, flags: u8) {
        let buf = if which == 0 {
            &mut self.tb1
        } else {
            &mut self.tb2
        };
        let off = 9 + pat * 34 + 2 + step * 2;
        buf[off] = note;
        buf[off + 1] = flags;
    }

    pub fn set_303_pat_shuffle(&mut self, which: usize, pat: usize, shuffle: bool) {
        let buf = if which == 0 {
            &mut self.tb1
        } else {
            &mut self.tb2
        };
        buf[9 + pat * 34] = u8::from(shuffle);
    }

    pub fn set_808_pat_step(&mut self, pat: usize, step: usize, col: usize, val: u8) {
        self.t808[30 + pat * 194 + 2 + step * 12 + col] = val;
    }

    pub fn set_909_pat_step(&mut self, pat: usize, step: usize, col: usize, val: u8) {
        self.t909[31 + pat * 194 + 2 + step * 12 + col] = val;
    }

    pub fn build(&self, title: &str) -> Vec<u8> {
        let mut head = vec![0u8; 256];
        head[0..9].copy_from_slice(&[0x5B, 0x54, 0x5B, 0x54, 0xBC, 0x04, 0x02, 0x00, 0x00]);

        let mut glob = vec![0u8; 512];
        glob[0] = u8::from(self.song_mode);
        glob[1] = u8::from(self.loop_on);
        glob[2..6].copy_from_slice(&self.bpm_millis.to_be_bytes());
        glob[6..10].copy_from_slice(&(self.loop_start_bar * TICKS_PER_BAR).to_be_bytes());
        glob[10..14].copy_from_slice(&(self.bars * TICKS_PER_BAR).to_be_bytes());
        glob[14] = self.shuffle;
        glob[15..31].copy_from_slice(b"Standard ReBirth");

        let mut usri = vec![0u8; 712];
        let tb = title.as_bytes();
        let n = tb.len().min(40);
        usri[..n].copy_from_slice(&tb[..n]);

        let devl = iff_cat(
            b"DEVL",
            &[
                iff_chunk(b"MIXR", &self.mixr),
                iff_chunk(b"DELY", &self.dely),
                iff_chunk(b"PCF ", &self.pcf),
                iff_chunk(b"DIST", &self.dist),
                iff_chunk(b"COMP", &self.comp),
                iff_chunk(b"303 ", &self.tb1),
                iff_chunk(b"303 ", &self.tb2),
                iff_chunk(b"808 ", &self.t808),
                iff_chunk(b"909 ", &self.t909),
            ],
        );
        let trk_chunks: Vec<Vec<u8>> = self.tracks.iter().map(|t| make_trak(t)).collect();
        let trkl = iff_cat(b"TRKL", &trk_chunks);
        iff_cat(
            b"RB40",
            &[
                iff_chunk(b"HEAD", &head),
                iff_chunk(b"GLOB", &glob),
                iff_chunk(b"USRI", &usri),
                devl,
                trkl,
            ],
        )
    }
}

pub fn pack_7bit_sysex(raw: &[u8; 0x4000]) -> Vec<u8> {
    let mut out = Vec::with_capacity((0x4000 / 7 + 1) * 8 + 8);
    out.extend_from_slice(b"\x00\x00\x66\x00\x01\x01\x00");
    let mut idx = 0usize;
    while idx < raw.len() {
        let mut data7 = [0u8; 7];
        let mut msbs = 0u8;
        for (k, slot) in data7.iter_mut().enumerate() {
            let b = raw.get(idx + k).copied().unwrap_or(0);
            *slot = b & 0x7F;
            if b & 0x80 != 0 {
                msbs |= 1 << (6 - k);
            }
        }
        out.extend_from_slice(&data7);
        out.push(msbs);
        idx += 7;
    }
    out
}

pub fn build_full_v42_showcase_rbs() -> Vec<u8> {
    let mut rbs = SyntheticRbs::new(4);
    rbs.shuffle = 42;
    rbs.mixr[1] = 1;
    rbs.mixr[2] = 1;
    rbs.mixr[16 + 3] = 65;
    rbs.mixr[16 + 4] = 1;
    rbs.pcf[0] = 1;
    rbs.dist[0] = 1;
    rbs.comp[0] = 1;

    rbs.set_303_pat_shuffle(0, 0, true);
    for (s, (note, flags)) in [
        (0, 0x02),
        (3, 0x01),
        (7, 0x00),
        (10, 0x02),
        (12, 0x01),
        (14, 0x00),
    ]
    .into_iter()
    .enumerate()
    {
        rbs.set_303_pat_step(0, 0, s * 2, note, flags);
    }
    rbs.tb2[0] = 1;
    rbs.set_303_pat_step(1, 0, 2, 7, 0x00);
    rbs.set_303_pat_step(1, 0, 6, 10, 0x02);
    rbs.set_303_pat_step(1, 0, 14, 5, 0x01);

    rbs.t808[0] = 1;
    for s in 0..16 {
        if s % 4 == 0 {
            rbs.set_808_pat_step(0, s, 1, 1);
        }
        if s % 8 == 4 {
            rbs.set_808_pat_step(0, s, 2, 1);
        }
        if s % 4 == 2 {
            rbs.set_808_pat_step(0, s, 10, 1);
        } else {
            rbs.set_808_pat_step(0, s, 11, 1);
        }
    }

    rbs.t909[0] = 1;
    rbs.set_909_pat_step(0, 4, 7, 1);
    rbs.set_909_pat_step(0, 12, 7, 1);

    rbs.tracks[0] = vec![(0, 1, 1), (0, 2, 1), (0, 6, 65), (0, 9, 1)];
    rbs.tracks[1] = vec![(0, 0, 1), (0, 1, 0), (0, 3, 35), (64, 3, 110)];
    rbs.tracks[2] = vec![(0, 0, 1), (0, 1, 0)];
    rbs.tracks[3] = vec![(0, 0, 1), (0, 1, 0)];
    rbs.tracks[4] = vec![(0, 0, 1), (0, 1, 0)];
    rbs.tracks[5] = vec![(0, 0, 1)];
    rbs.tracks[6] = vec![(0, 0, 1), (0, 1, 75)];
    rbs.tracks[7] = vec![(0, 0, 1), (0, 1, 55), (0, 3, 75)];
    rbs.tracks[8] = vec![(0, 0, 1)];
    rbs.build("ReBirth 42 Showcase")
}
