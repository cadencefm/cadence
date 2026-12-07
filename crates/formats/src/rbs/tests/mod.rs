//! Modular unit & integration tests for clean-room ReBirth `.rbs` (`RB40` IFF + `1.x` SMF)
//! parsing and `cadence_core::graph::Project` conversion.

mod containers_and_parsers;
mod sections_and_automation;
mod synths_drums_and_fx;

use super::*;

pub(super) fn chunk(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len() + 1);
    out.extend_from_slice(tag);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
    out
}

pub(super) fn cat(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(kind);
    for c in children {
        body.extend_from_slice(c);
    }
    chunk(b"CAT ", &body)
}

pub(super) fn make_trak(events: &[(u32, u8, u8)]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&(events.len() as u32).to_be_bytes());
    let mut prev = 0u32;
    for &(pos, ctrl, val) in events {
        let d = pos - prev;
        prev = pos;
        let mut stack = [0u8; 5];
        let mut n = 0;
        let mut v = d;
        stack[n] = (v & 0x7F) as u8;
        n += 1;
        v >>= 7;
        while v > 0 {
            stack[n] = ((v & 0x7F) as u8) | 0x80;
            n += 1;
            v >>= 7;
        }
        for i in (0..n).rev() {
            b.push(stack[i]);
        }
        b.push(ctrl);
        b.push(val);
    }
    chunk(b"TRAK", &b)
}

pub(super) fn build_synthetic_rbs_42() -> Vec<u8> {
    let mut head = vec![0u8; 256];
    head[0..9].copy_from_slice(&[0x5B, 0x54, 0x5B, 0x54, 0xBC, 0x04, 0x02, 0x00, 0x00]);

    let mut glob = vec![0u8; 512];
    glob[0] = 1; // song_mode
    glob[1] = 1; // loop_on
    glob[2..6].copy_from_slice(&136_000u32.to_be_bytes());
    glob[6..10].copy_from_slice(&0u32.to_be_bytes());
    glob[10..14].copy_from_slice(&(4 * TICKS_PER_BAR).to_be_bytes());
    glob[14] = 48; // shuffle
    glob[15..31].copy_from_slice(b"Standard ReBirth");

    let mut usri = vec![0u8; 712];
    usri[0..14].copy_from_slice(b"Acid Test 1998");

    let mut mixr = vec![0u8; 64];
    mixr[0] = 110;
    mixr[1] = 1; // Master Compressor
    mixr[2] = 1; // PCF on 303#1
    for c in 0..4 {
        let b = 16 + 12 * c;
        mixr[b] = 1;
        mixr[b + 1] = 105;
        mixr[b + 2] = 64;
        mixr[b + 3] = if c == 0 { 60 } else { 0 };
        mixr[b + 4] = u8::from(c == 0);
    }

    let dely = [1u8, 3, 1, 70, 64, 0, 0, 0];
    let pcf = [1u8, 55, 85, 75, 2, 70, 1, 0, 0, 0, 0, 0];
    let dist = [1u8, 80, 20, 0, 0, 0, 0, 0];
    let comp = [1u8, 70, 50, 0, 0, 0, 0, 0];

    let mut tb1 = vec![0u8; 1097];
    tb1[0..9].copy_from_slice(&[1, 0, 64, 48, 105, 95, 75, 110, 0]);
    tb1[9] = 1; // shuffle ON
    tb1[10] = 16;
    for s in 0..16 {
        let off = 11 + s * 2;
        tb1[off] = [0, 0, 12, 0, 3, 0, 7, 10, 0, 0, 12, 0, 5, 7, 3, 0][s];
        tb1[off + 1] = if s % 4 == 0 {
            0x02 // accent
        } else if s % 4 == 2 {
            0x01 // slide
        } else {
            0x00
        };
    }

    let mut tb2 = vec![0u8; 1097];
    tb2[10] = 16;
    for s in 0..16 {
        tb2[11 + s * 2 + 1] = 0x10; // rest
    }

    let mut t808 = vec![0u8; 6238];
    t808[0] = 1;
    t808[3] = 115;
    t808[6] = 100;
    t808[26] = 95;
    t808[28] = 90;
    t808[31] = 16;
    for s in 0..16 {
        let off = 32 + s * 12;
        if s % 4 == 0 {
            t808[off + 1] = 1; // BD
        }
        if s % 8 == 4 {
            t808[off + 2] = 1; // SD
        }
        if s % 4 == 2 {
            t808[off + 10] = 1; // OH
        } else {
            t808[off + 11] = 1; // CH
        }
    }

    let mut t909 = vec![0u8; 6239];
    t909[0] = 0;
    t909[32] = 16;

    let trkl = cat(
        b"TRKL",
        &[
            make_trak(&[(0, 1, 1), (0, 2, 1), (0, 6, 110), (0, 9, 1)]),
            make_trak(&[
                (0, 0, 1),
                (0, 1, 0),
                (0, 3, 30),
                (32, 3, 75),
                (64, 3, 120),
                (96, 3, 45),
            ]),
            make_trak(&[(0, 0, 0)]),
            make_trak(&[(0, 0, 1), (0, 1, 0)]),
            make_trak(&[(0, 0, 0)]),
            make_trak(&[(0, 0, 1)]),
            make_trak(&[(0, 0, 1), (0, 1, 80)]),
            make_trak(&[(0, 0, 1), (0, 1, 55), (0, 3, 75), (0, 4, 2)]),
            make_trak(&[(0, 0, 1)]),
        ],
    );

    let devl = cat(
        b"DEVL",
        &[
            chunk(b"MIXR", &mixr),
            chunk(b"DELY", &dely),
            chunk(b"PCF ", &pcf),
            chunk(b"DIST", &dist),
            chunk(b"COMP", &comp),
            chunk(b"303 ", &tb1),
            chunk(b"303 ", &tb2),
            chunk(b"808 ", &t808),
            chunk(b"909 ", &t909),
        ],
    );

    cat(
        b"RB40",
        &[
            chunk(b"HEAD", &head),
            chunk(b"GLOB", &glob),
            chunk(b"USRI", &usri),
            devl,
            trkl,
        ],
    )
}

pub(super) fn pack_7bit_sysex(raw: &[u8; 0x4000]) -> Vec<u8> {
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

pub(super) fn push_vlq(buf: &mut Vec<u8>, mut val: u32) {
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
