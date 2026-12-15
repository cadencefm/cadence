//! Glyph outlines as the text shader reads them.
//!
//! A glyph's outline is quadratic curves in ems, y up, read once from its face's
//! font with `skrifa` the first time it is drawn and kept from then on. Its box is
//! cut into [`BANDS`] bands across and as many up; each band lists the curves a ray
//! through it can meet, furthest along the ray first, so the shader weighs a few
//! curves for each texel and stops early. Curves and bands only grow, so what the
//! device already holds of them never changes.

use crate::Unavailable;
use bytemuck::{Pod, Zeroable};
use cadence_scene::text::{font, Face, Family};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

/// How many bands a glyph's box is cut into across, and as many up.
pub(crate) const BANDS: u32 = 8;
/// A band's header: where its list of curves starts, counted from the glyph's first
/// band, below this many bits, and how many curves it lists above them.
pub(crate) const HEADER_SHIFT: u32 = 16;
pub(crate) const HEADER_MASK: u32 = (1 << HEADER_SHIFT) - 1;
/// How far past its band's edges a curve is listed too, in ems, so a ray the
/// shader's rounding puts in the next band still meets it: far over that rounding,
/// far under a pixel at any size text is drawn.
const BAND_SEAM_EM: f32 = 1.0 / 4096.0;
/// How far a quadratic curve may stray from the cubic it stands for, in ems.
const CUBIC_TOLERANCE_EM: f32 = 1.0 / 16384.0;
/// How many times a cubic is halved at most before its halves are taken as
/// quadratics whatever they stray: a cubic of an em halved this often strays by a
/// small fraction of a pixel.
const CUBIC_HALVINGS: u8 = 6;
/// How a quadratic's control point stands to a cubic's: the quadratic with this
/// point meets the cubic at both ends and in the middle, and strays from it by at
/// most the cubic's third difference over this figure.
const CUBIC_STRAY_DIVISOR: f32 = 36.0;
/// The printable characters of ASCII, looked up in a table rather than a map.
const TABLED: std::ops::Range<u32> = 0x20..0x7f;
/// How many characters the table holds for each face.
const TABLED_COUNT: usize = (TABLED.end - TABLED.start) as usize;

/// One curve: its first point and its control point, then its last point, in ems.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct Curve {
    from_via: [f32; 4],
    to: [f32; 4],
}

impl Curve {
    fn new(from: [f32; 2], via: [f32; 2], to: [f32; 2]) -> Self {
        Self {
            from_via: [from[0], from[1], via[0], via[1]],
            to: [to[0], to[1], 0.0, 0.0],
        }
    }

    fn points(&self) -> [[f32; 2]; 3] {
        let [x0, y0, x1, y1] = self.from_via;
        [[x0, y0], [x1, y1], [self.to[0], self.to[1]]]
    }

    /// The least and the most of one axis over its three points.
    fn extent(&self, axis: usize) -> (f32, f32) {
        let points = self.points();
        let values = points.map(|point| point[axis]);
        (
            values[0].min(values[1]).min(values[2]),
            values[0].max(values[1]).max(values[2]),
        )
    }
}

/// A glyph as text is set with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glyph {
    /// How far the pen moves past it, in ems.
    pub(crate) advance: f32,
    /// Its outline, where it has one with any area.
    pub(crate) outline: Option<Outlined>,
}

/// Where a glyph's outline is among the curves and bands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Outlined {
    /// Its bounds in ems: left, bottom, right and top.
    pub(crate) rect: [f32; 4],
    /// Where its band headers start.
    pub(crate) bands: u32,
}

/// The faces in one order, so each has a place in the tables.
const FACES: [(Family, Face); 4] = [
    (Family::IntelOne, Face::Regular),
    (Family::IntelOne, Face::Bold),
    (Family::JetBrains, Face::Regular),
    (Family::JetBrains, Face::Bold),
];

/// A face's place in [`FACES`].
const fn slot(family: Family, face: Face) -> usize {
    let family = match family {
        Family::IntelOne => 0,
        Family::JetBrains => 2,
    };
    let face = match face {
        Face::Regular => 0,
        Face::Bold => 1,
    };
    family + face
}

/// A face's union glyph extents and widest advance, in ems, for culling before
/// outlines are read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FaceExtents {
    /// Union `[min_x, min_y, max_x, max_y]` across every glyph in the face.
    pub(crate) bounds: [f32; 4],
    /// Maximum advance width of any glyph in the face.
    pub(crate) max_advance: f32,
}

/// The outlines of every glyph drawn so far, in every face.
///
/// The cache is keyed by `(face, GlyphId)` in a fixed-length table sized to each
/// embedded font's `maxp` glyph count (with an ASCII character fast-path pointing
/// into the same outlines). Every character a face lacks maps to `GlyphId::NOTDEF`
/// and shares one outline, so the cache and its GPU buffers are strictly bounded
/// by the finite glyph tables of the four embedded fonts (a few thousand glyphs
/// and a few megabytes at most, well below any WebGPU storage-binding limit).
pub(crate) struct Outlines {
    /// Each face's font, in the order of [`FACES`].
    fonts: Vec<FontRef<'static>>,
    /// Each face's union glyph extents, when its font states them.
    extents: [Option<FaceExtents>; FACES.len()],
    /// Fast-path table for printable ASCII characters, backed by `by_id`.
    tabled: [[Option<Glyph>; TABLED_COUNT]; FACES.len()],
    /// Outlines indexed directly by `GlyphId`, one slice per face.
    by_id: Vec<Vec<Option<Glyph>>>,
    curves: Vec<Curve>,
    bands: Vec<u32>,
}

impl Outlines {
    /// Reads every face's font, or says which could not be read.
    pub(crate) fn new() -> Result<Self, Unavailable> {
        let read = |(family, face): (Family, Face)| {
            FontRef::new(font(family, face)).map_err(|_| Unavailable::Font(family, face))
        };
        let fonts: Vec<FontRef<'static>> = FACES.into_iter().map(read).collect::<Result<_, _>>()?;
        let mut extents = [None; FACES.len()];
        let mut by_id = Vec::with_capacity(FACES.len());
        for (slot, font) in fonts.iter().enumerate() {
            let metrics = font.metrics(Size::unscaled(), LocationRef::default());
            let em = f32::from(metrics.units_per_em.max(1));
            if let (Some(b), Some(max_w)) = (metrics.bounds, metrics.max_width) {
                extents[slot] = Some(FaceExtents {
                    bounds: [b.x_min / em, b.y_min / em, b.x_max / em, b.y_max / em],
                    max_advance: max_w / em,
                });
            }
            let glyph_count = (metrics.glyph_count as usize).max(1);
            by_id.push(vec![None; glyph_count]);
        }
        Ok(Self {
            fonts,
            extents,
            tabled: [[None; TABLED_COUNT]; FACES.len()],
            by_id,
            curves: Vec::new(),
            bands: Vec::new(),
        })
    }

    /// A face's union glyph extents and widest advance in ems, when its font states
    /// them.
    pub(crate) fn extents(&self, family: Family, face: Face) -> Option<FaceExtents> {
        self.extents[slot(family, face)]
    }

    /// A character's advance width in ems, without reading or caching its outline.
    pub(crate) fn advance(&self, family: Family, face: Face, ch: char) -> f32 {
        let slot = slot(family, face);
        let code = u32::from(ch);
        if TABLED.contains(&code) {
            if let Some(glyph) = self.tabled[slot][(code - TABLED.start) as usize] {
                return glyph.advance;
            }
        }
        let font = &self.fonts[slot];
        let id = font.charmap().map(ch).unwrap_or(GlyphId::NOTDEF);
        if let Some(&Some(glyph)) = self.by_id[slot].get(id.to_u32() as usize) {
            return glyph.advance;
        }
        let location = LocationRef::default();
        let em = f32::from(font.metrics(Size::unscaled(), location).units_per_em.max(1));
        font.glyph_metrics(Size::unscaled(), location)
            .advance_width(id)
            .unwrap_or_default()
            / em
    }

    /// A character's glyph in a face, its outline read the first time its glyph ID
    /// is asked for.
    pub(crate) fn glyph(&mut self, family: Family, face: Face, ch: char) -> Glyph {
        let slot = slot(family, face);
        let code = u32::from(ch);
        if TABLED.contains(&code) {
            let at = (code - TABLED.start) as usize;
            if let Some(glyph) = self.tabled[slot][at] {
                return glyph;
            }
            let id = self.fonts[slot]
                .charmap()
                .map(ch)
                .unwrap_or(GlyphId::NOTDEF);
            let glyph = self.glyph_by_id(slot, id);
            self.tabled[slot][at] = Some(glyph);
            return glyph;
        }
        let id = self.fonts[slot]
            .charmap()
            .map(ch)
            .unwrap_or(GlyphId::NOTDEF);
        self.glyph_by_id(slot, id)
    }

    /// Looks up or reads one glyph by its `GlyphId` in `slot`.
    fn glyph_by_id(&mut self, slot: usize, id: GlyphId) -> Glyph {
        let index = id.to_u32() as usize;
        let (index, id) = if index < self.by_id[slot].len() {
            (index, id)
        } else {
            (0, GlyphId::NOTDEF)
        };
        if let Some(glyph) = self.by_id[slot][index] {
            return glyph;
        }
        let glyph = self.read(slot, id);
        self.by_id[slot][index] = Some(glyph);
        glyph
    }

    /// Every curve read so far.
    pub(crate) fn curves(&self) -> &[Curve] {
        &self.curves
    }

    /// Every band read so far: each glyph's headers, then its lists.
    pub(crate) fn bands(&self) -> &[u32] {
        &self.bands
    }

    /// Reads one glyph ID from a face's font.
    fn read(&mut self, slot: usize, id: GlyphId) -> Glyph {
        let font = &self.fonts[slot];
        let location = LocationRef::default();
        let em = f32::from(font.metrics(Size::unscaled(), location).units_per_em.max(1));
        let advance = font
            .glyph_metrics(Size::unscaled(), location)
            .advance_width(id)
            .unwrap_or_default()
            / em;
        let mut pen = Pen::new(em);
        let drawn = font.outline_glyphs().get(id).map(|outline| {
            outline.draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
        });
        let outline = match drawn {
            Some(Ok(_)) => self.band(&pen.curves),
            _ => None,
        };
        Glyph { advance, outline }
    }

    /// Lists a glyph's curves and its bands, or nothing where it has no area or its
    /// bands would not fit their headers.
    fn band(&mut self, curves: &[Curve]) -> Option<Outlined> {
        let mut rect = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for curve in curves {
            for axis in 0..2 {
                let (low, high) = curve.extent(axis);
                rect[axis] = rect[axis].min(low);
                rect[axis + 2] = rect[axis + 2].max(high);
            }
        }
        let span = [rect[2] - rect[0], rect[3] - rect[1]];
        if !(span[0] > 0.0 && span[1] > 0.0) {
            return None;
        }
        let first = u32::try_from(self.curves.len()).ok()?;
        // Across bands are cut up the glyph and hold curves a rightward ray meets;
        // up bands are cut across it and hold those an upward ray meets.
        let lists: Vec<Vec<u32>> = [1, 0]
            .into_iter()
            .flat_map(|cut| (0..BANDS).map(move |band| (cut, band)))
            .map(|(cut, band)| {
                let along = 1 - cut;
                let step = span[cut] / BANDS as f32;
                let low = rect[cut] + step * band as f32 - BAND_SEAM_EM;
                let high = rect[cut] + step * (band + 1) as f32 + BAND_SEAM_EM;
                let mut listed: Vec<u32> = (0..curves.len())
                    .filter(|&at| {
                        let (least, most) = curves[at].extent(cut);
                        // A curve level with the ray is never crossed by it.
                        least < most && most >= low && least <= high
                    })
                    .filter_map(|at| u32::try_from(at).ok()?.checked_add(first))
                    .collect();
                let furthest = |id: &u32| curves[(id - first) as usize].extent(along).1;
                listed.sort_by(|a, b| furthest(b).total_cmp(&furthest(a)).then(a.cmp(b)));
                listed
            })
            .collect();

        let base = u32::try_from(self.bands.len()).ok()?;
        let mut headers = Vec::with_capacity(lists.len());
        let mut offset = lists.len();
        for list in &lists {
            let start = u32::try_from(offset).ok().filter(|&at| at <= HEADER_MASK)?;
            let count = u32::try_from(list.len())
                .ok()
                .filter(|&n| n <= HEADER_MASK)?;
            headers.push(start | count << HEADER_SHIFT);
            offset += list.len();
        }
        self.curves.extend_from_slice(curves);
        self.bands.extend_from_slice(&headers);
        for list in &lists {
            self.bands.extend_from_slice(list);
        }
        Some(Outlined { rect, bands: base })
    }
}

/// Gathers an outline as quadratic curves in ems.
struct Pen {
    units_per_em: f32,
    start: [f32; 2],
    at: [f32; 2],
    curves: Vec<Curve>,
}

impl Pen {
    fn new(units_per_em: f32) -> Self {
        Self {
            units_per_em,
            start: [0.0; 2],
            at: [0.0; 2],
            curves: Vec::new(),
        }
    }

    fn em(&self, x: f32, y: f32) -> [f32; 2] {
        [x / self.units_per_em, y / self.units_per_em]
    }

    /// A curve from where the pen is; one that goes nowhere is left out.
    fn push(&mut self, via: [f32; 2], to: [f32; 2]) {
        let from = self.at;
        if from != to || from != via {
            self.curves.push(Curve::new(from, via, to));
        }
        self.at = to;
    }

    /// A straight line, as a quadratic whose control point is its middle.
    fn straight(&mut self, to: [f32; 2]) {
        let from = self.at;
        self.push(middle(from, to), to);
    }

    /// A cubic, as quadratics that stray from it by no more than the tolerance.
    fn cubic(&mut self, c0: [f32; 2], c1: [f32; 2], c2: [f32; 2], c3: [f32; 2], halvings: u8) {
        let third = [
            c3[0] - 3.0 * c2[0] + 3.0 * c1[0] - c0[0],
            c3[1] - 3.0 * c2[1] + 3.0 * c1[1] - c0[1],
        ];
        let stray = third[0].hypot(third[1]) / CUBIC_STRAY_DIVISOR;
        if stray <= CUBIC_TOLERANCE_EM || halvings >= CUBIC_HALVINGS {
            // The control point of the quadratic that best stands for the cubic.
            let via = [
                (3.0 * (c1[0] + c2[0]) - c0[0] - c3[0]) / 4.0,
                (3.0 * (c1[1] + c2[1]) - c0[1] - c3[1]) / 4.0,
            ];
            self.push(via, c3);
            return;
        }
        let m01 = middle(c0, c1);
        let m12 = middle(c1, c2);
        let m23 = middle(c2, c3);
        let m012 = middle(m01, m12);
        let m123 = middle(m12, m23);
        let split = middle(m012, m123);
        self.cubic(c0, m01, m012, split, halvings + 1);
        self.cubic(split, m123, m23, c3, halvings + 1);
    }
}

fn middle(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let at = self.em(x, y);
        self.start = at;
        self.at = at;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.em(x, y);
        self.straight(to);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let via = self.em(cx0, cy0);
        let to = self.em(x, y);
        self.push(via, to);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let from = self.at;
        let c1 = self.em(cx0, cy0);
        let c2 = self.em(cx1, cy1);
        let to = self.em(x, y);
        self.cubic(from, c1, c2, to, 0);
    }

    fn close(&mut self) {
        let start = self.start;
        if self.at != start {
            self.straight(start);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outlines() -> Outlines {
        match Outlines::new() {
            Ok(outlines) => outlines,
            Err(why) => panic!("the embedded fonts are read: {why}"),
        }
    }

    #[test]
    fn every_face_reads_and_its_figures_advance_alike() {
        let mut outlines = outlines();
        for (at, (family, face)) in FACES.into_iter().enumerate() {
            assert_eq!(slot(family, face), at);
            let zero = outlines.glyph(family, face, '0').advance;
            assert!(zero > 0.0, "{family:?} {face:?}");
            for ch in "123456789.-".chars() {
                assert_eq!(outlines.glyph(family, face, ch).advance, zero, "{ch}");
            }
        }
    }

    #[test]
    fn a_glyph_is_read_once_and_a_space_has_no_outline() {
        let mut outlines = outlines();
        let first = outlines.glyph(Family::IntelOne, Face::Regular, 'A');
        let (curves, bands) = (outlines.curves().len(), outlines.bands().len());
        assert!(first.outline.is_some() && curves > 0);
        let again = outlines.glyph(Family::IntelOne, Face::Regular, 'A');
        assert_eq!(first, again);
        assert_eq!(
            (outlines.curves().len(), outlines.bands().len()),
            (curves, bands)
        );
        assert_eq!(
            outlines.glyph(Family::IntelOne, Face::Regular, ' ').outline,
            None
        );
        let arrow = outlines.glyph(Family::JetBrains, Face::Bold, '→');
        assert!(arrow.outline.is_some() && outlines.curves().len() > curves);
    }

    #[test]
    fn every_curve_a_ray_can_cross_is_listed_in_its_band_furthest_first() {
        for ch in ['A', 'g', '@', '8', 'Q'] {
            // A store of one glyph, so every curve in it is the glyph's.
            let mut outlines = outlines();
            let glyph = outlines.glyph(Family::JetBrains, Face::Regular, ch);
            let Some(Outlined { rect, bands }) = glyph.outline else {
                panic!("{ch} has an outline");
            };
            let headers = &outlines.bands()[bands as usize..];
            let listed = |band: usize| {
                let header = headers[band];
                let start = (header & HEADER_MASK) as usize;
                let count = (header >> HEADER_SHIFT) as usize;
                &headers[start..start + count]
            };
            // Bands across the glyph are cut up it; bands up it are cut across.
            for (first, cut, along) in [(0, 1, 0), (BANDS as usize, 0, 1)] {
                let step = (rect[cut + 2] - rect[cut]) / BANDS as f32;
                for band in 0..BANDS as usize {
                    let list = listed(first + band);
                    for sample in 0..16 {
                        let at = rect[cut] + step * (band as f32 + (sample as f32 + 0.5) / 16.0);
                        for (id, curve) in outlines.curves().iter().enumerate() {
                            let (low, high) = curve.extent(cut);
                            if low < at && at < high {
                                assert!(
                                    list.contains(&(id as u32)),
                                    "{ch}: curve {id}, band {band}"
                                );
                            }
                        }
                    }
                    let furthest: Vec<f32> = list
                        .iter()
                        .map(|&id| outlines.curves()[id as usize].extent(along).1)
                        .collect();
                    assert!(
                        furthest.windows(2).all(|pair| pair[0] >= pair[1]),
                        "{ch}: {furthest:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_cubic_is_drawn_as_quadratics_that_keep_to_it() {
        let mut pen = Pen::new(1.0);
        let (c0, c1, c2, c3) = ([0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]);
        pen.cubic(c0, c1, c2, c3, 0);
        assert!(pen.curves.len() > 1);
        let cubic = |t: f32| {
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            [
                w[0] * c0[0] + w[1] * c1[0] + w[2] * c2[0] + w[3] * c3[0],
                w[0] * c0[1] + w[1] * c1[1] + w[2] * c2[1] + w[3] * c3[1],
            ]
        };
        // Each quadratic's middle lies on the cubic, within the tolerance.
        for curve in &pen.curves {
            let [from, via, to] = curve.points();
            let mid = [
                (from[0] + 2.0 * via[0] + to[0]) / 4.0,
                (from[1] + 2.0 * via[1] + to[1]) / 4.0,
            ];
            let nearest = (0..=4096)
                .map(|step| cubic(step as f32 / 4096.0))
                .map(|p| (p[0] - mid[0]).hypot(p[1] - mid[1]))
                .fold(f32::INFINITY, f32::min);
            assert!(nearest <= 2.0 * CUBIC_TOLERANCE_EM, "{nearest}");
        }
    }

    #[test]
    fn a_thousand_missing_characters_keep_one_outline_and_cache_is_bounded() {
        for (family, face) in FACES {
            let mut outlines = outlines();
            // U+4E00..U+51E8: 1,000 CJK ideographs absent from both monospace faces.
            let first_ch = '\u{4E00}';
            let first = outlines.glyph(family, face, first_ch);
            let (curves, bands) = (outlines.curves().len(), outlines.bands().len());
            assert!(first.outline.is_some() && curves > 0 && bands > 0);
            for offset in 1u32..1000 {
                let ch = char::from_u32(0x4E00 + offset).unwrap();
                let next = outlines.glyph(family, face, ch);
                assert_eq!(next, first, "{family:?} {face:?} U+{:04X}", 0x4E00 + offset);
            }
            assert_eq!(
                (outlines.curves().len(), outlines.bands().len()),
                (curves, bands),
                "{family:?} {face:?} duplicated missing-glyph outlines"
            );
        }

        // Loading every glyph in every embedded face stays bounded well under 16 MiB
        // (far below WebGPU's 128 MiB storage-binding limit).
        let mut all = outlines();
        let total_glyphs: usize = all.by_id.iter().map(Vec::len).sum();
        assert!(total_glyphs > 0 && total_glyphs < 20_000, "{total_glyphs}");
        for slot in 0..FACES.len() {
            let count = all.by_id[slot].len();
            for id in 0..count {
                let _ = all.glyph_by_id(slot, GlyphId::new(id as u32));
            }
        }
        let bytes = all.curves().len() * size_of::<Curve>() + all.bands().len() * size_of::<u32>();
        assert!(
            bytes < 16 * 1024 * 1024,
            "all {total_glyphs} glyphs across all faces took {bytes} bytes"
        );
    }

    #[test]
    fn a_curve_within_the_band_seam_allowance_is_listed_in_the_adjacent_band() {
        let mut outlines = outlines();
        // Unit square [0, 1] x [0, 1] with band 0 covering y in [0, 0.125] and band 1
        // covering y in [0.125, 0.25]. A segment ending 1/8192 em shy of 0.125 sits
        // inside the seam overlap and must still be listed in band 1 so shader
        // rounding cannot miss it.
        let seam = 1.0 / BANDS as f32;
        let near_seam = seam - 1.0 / 8192.0;
        let curves = [
            Curve::new([0.0, 0.0], [0.5, 0.0], [1.0, 0.0]),
            Curve::new([1.0, 0.0], [1.0, 0.5], [1.0, 1.0]),
            Curve::new([1.0, 1.0], [0.5, 1.0], [0.0, 1.0]),
            Curve::new([0.0, 1.0], [0.0, 0.5], [0.0, 0.0]),
            Curve::new([0.2, 0.05], [0.2, 0.08], [0.2, near_seam]),
        ];
        let Some(outlined) = outlines.band(&curves) else {
            panic!("synthetic outline has area");
        };
        let headers = &outlines.bands()[outlined.bands as usize..];
        let band1 = headers[1];
        let start = (band1 & HEADER_MASK) as usize;
        let count = (band1 >> HEADER_SHIFT) as usize;
        let listed = &headers[start..start + count];
        assert!(
            listed.contains(&4),
            "curve ending at {near_seam} (within BAND_SEAM_EM of {seam}) must appear in band 1: {listed:?}"
        );
    }
}
