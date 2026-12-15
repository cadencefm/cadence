//! The faces text is set in, and how much room a line of it takes.
//!
//! Both families are monospaced, so figures line up in columns whatever they say, and
//! a line's width is its count of cells times one advance. A cell holds what a reader
//! takes for one character, a grapheme cluster: a letter with the marks set over it
//! takes one cell, as the marks have no advance of their own, and a line is only ever
//! cut between clusters. [`Font`] is the one owner of a text's width and a line's
//! height: the layout measures with it, a painter places a line's baseline with it, and
//! whatever draws the line draws it where it is told.

use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};
use std::borrow::Cow;
use std::sync::OnceLock;
use unicode_segmentation::UnicodeSegmentation;

/// A family of faces the editor is set in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Family {
    #[default]
    IntelOne,
    JetBrains,
}

/// A weight of a family.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
    #[default]
    Regular,
    Bold,
}

/// The font file of a face, as OpenType.
pub const fn font(family: Family, face: Face) -> &'static [u8] {
    match (family, face) {
        (Family::IntelOne, Face::Regular) => {
            include_bytes!("../assets/fonts/IntelOneMono-Regular.ttf")
        }
        (Family::IntelOne, Face::Bold) => include_bytes!("../assets/fonts/IntelOneMono-Bold.ttf"),
        (Family::JetBrains, Face::Regular) => {
            include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")
        }
        (Family::JetBrains, Face::Bold) => include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    }
}

/// What is written in the place of what a line has no room for.
pub const ELLIPSIS: char = '\u{2026}';

/// A face's measures, each a share of an em.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    face: Face,
    /// How far one character moves the next along.
    advance: f32,
    /// From the baseline up to the top of the tallest letters.
    ascent: f32,
    /// From the baseline down to the bottom of the lowest letters.
    descent: f32,
    /// The room the face asks for between one line and the next.
    gap: f32,
}

impl Font {
    /// The measures a face's font file states.
    pub fn of(family: Family, face: Face) -> Self {
        let font = FontRef::new(font(family, face));
        let font = font.expect("the editor's own fonts are OpenType");
        let metrics = font.metrics(Size::unscaled(), LocationRef::default());
        let em = f32::from(metrics.units_per_em);
        let zero = font.charmap().map('0');
        let zero = zero.expect("the editor's own fonts have figures");
        let glyphs = font.glyph_metrics(Size::unscaled(), LocationRef::default());
        let advance = glyphs.advance_width(zero);
        let advance = advance.expect("the editor's own fonts state every glyph's advance");
        Self {
            face,
            advance: advance / em,
            ascent: metrics.ascent / em,
            descent: -metrics.descent / em,
            gap: metrics.leading / em,
        }
    }

    pub const fn face(&self) -> Face {
        self.face
    }

    /// How wide `text` is set at `size` points to the em: one cell for each grapheme
    /// cluster.
    pub fn width(&self, text: &str, size: f32) -> f32 {
        text.graphemes(true).count() as f32 * self.advance * size
    }

    /// How tall a line is at `size` points to the em: what the face asks for between
    /// one baseline and the next.
    pub fn line(&self, size: f32) -> f32 {
        (self.ascent + self.descent + self.gap) * size
    }

    /// How far below the top of a line its baseline is, with the gap shared above and
    /// below the letters.
    pub fn baseline(&self, size: f32) -> f32 {
        (self.gap / 2.0 + self.ascent) * size
    }

    /// `text` as it fits in `room` points at `size`: whole where it fits, and otherwise
    /// as many whole grapheme clusters of its start as leave room for an ellipsis.
    /// Nothing where not even the ellipsis fits.
    pub fn fitted<'t>(&self, text: &'t str, size: f32, room: f32) -> Cow<'t, str> {
        if self.width(text, size) <= room {
            return Cow::Borrowed(text);
        }
        let cell = self.advance * size;
        let cells = if cell > 0.0 { room / cell } else { 0.0 };
        if !cells.is_finite() || cells < 1.0 {
            return Cow::Borrowed("");
        }
        let kept = (cells.floor() as usize).saturating_sub(1);
        let clusters = text.grapheme_indices(true);
        let end = clusters.map(|(at, _)| at).nth(kept).unwrap_or(text.len());
        let mut shortened = String::with_capacity(end + ELLIPSIS.len_utf8());
        shortened.push_str(&text[..end]);
        shortened.push(ELLIPSIS);
        Cow::Owned(shortened)
    }
}

/// The two faces of the family the editor is set in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Faces {
    regular: Font,
    bold: Font,
}

impl Faces {
    /// The faces of a family, read from its fonts the first time they are asked for.
    pub fn of(family: Family) -> &'static Self {
        static INTEL_ONE: OnceLock<Faces> = OnceLock::new();
        static JETBRAINS: OnceLock<Faces> = OnceLock::new();
        let read = || Self {
            regular: Font::of(family, Face::Regular),
            bold: Font::of(family, Face::Bold),
        };
        match family {
            Family::IntelOne => INTEL_ONE.get_or_init(read),
            Family::JetBrains => JETBRAINS.get_or_init(read),
        }
    }

    /// The bold face where a text is strong, the regular one otherwise.
    pub const fn font(&self, strong: bool) -> &Font {
        if strong {
            &self.bold
        } else {
            &self.regular
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAMILIES: [Family; 2] = [Family::IntelOne, Family::JetBrains];

    #[test]
    fn every_face_of_both_families_states_its_measures() {
        for family in FAMILIES {
            for face in [Face::Regular, Face::Bold] {
                let font = Font::of(family, face);
                assert!(
                    font.advance > 0.3 && font.advance < 1.0,
                    "{family:?} {face:?}"
                );
                assert!(font.ascent > font.descent && font.descent > 0.0);
                assert!(font.gap >= 0.0);
            }
        }
    }

    /// How far a line's glyphs advance at `size`, each by what its face's file states,
    /// as whatever draws the line moves its pen.
    fn drawn_width(family: Family, face: Face, text: &str, size: f32) -> f32 {
        let file = FontRef::new(font(family, face)).expect("an OpenType font");
        let em = f32::from(
            file.metrics(Size::unscaled(), LocationRef::default())
                .units_per_em,
        );
        let glyphs = file.glyph_metrics(Size::unscaled(), LocationRef::default());
        let charmap = file.charmap();
        let advances = text.chars().map(|ch| {
            let glyph = charmap.map(ch).unwrap_or_default();
            glyphs.advance_width(glyph).unwrap_or_default() / em * size
        });
        advances.sum()
    }

    #[test]
    fn a_line_measures_what_its_glyphs_advance_when_it_is_drawn() {
        let line = "Bassline 2 \u{b7} 128.0 BPM \u{2212}4.2 dB d\u{e9}j\u{e0} vu e\u{301}\u{2026}";
        for family in FAMILIES {
            for face in [Face::Regular, Face::Bold] {
                let font = Font::of(family, face);
                for size in [9.0, 11.0, 13.0] {
                    let measured = font.width(line, size);
                    let drawn = drawn_width(family, face, line, size);
                    let off = (measured - drawn).abs();
                    assert!(
                        off < 1e-3,
                        "{family:?} {face:?} at {size}: {measured} {drawn}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_line_is_as_wide_as_its_characters_whatever_they_are() {
        let font = Font::of(Family::IntelOne, Face::Regular);
        let digit = font.width("0", 10.0);
        assert_eq!(font.width("128.0", 10.0), 5.0 * digit);
        assert_eq!(font.width("Wil.", 10.0), 4.0 * digit);
        assert_eq!(font.width("", 10.0), 0.0);
        assert_eq!(font.width("0", 20.0), 2.0 * digit);
    }

    #[test]
    fn a_bold_line_is_as_wide_as_a_regular_one() {
        for family in FAMILIES {
            let regular = Font::of(family, Face::Regular);
            let bold = Font::of(family, Face::Bold);
            assert_eq!(regular.width("Bass", 12.0), bold.width("Bass", 12.0));
        }
    }

    #[test]
    fn a_baseline_sits_between_the_top_and_the_bottom_of_its_line() {
        let font = Font::of(Family::JetBrains, Face::Regular);
        let (line, baseline) = (font.line(12.0), font.baseline(12.0));
        assert!(baseline > line / 2.0 && baseline < line);
        assert!((line - (baseline + font.descent * 12.0 + font.gap * 6.0)).abs() < 1e-4);
    }

    #[test]
    fn a_faces_gap_between_lines_is_shared_above_and_below_the_letters() {
        let spaced = Font {
            gap: 0.25,
            ..Font::of(Family::IntelOne, Face::Regular)
        };
        let above = spaced.baseline(12.0) - spaced.ascent * 12.0;
        let below = spaced.line(12.0) - spaced.baseline(12.0) - spaced.descent * 12.0;
        assert!(
            (above - 1.5).abs() < 1e-5 && (below - 1.5).abs() < 1e-5,
            "{above} {below}"
        );
    }

    #[test]
    fn a_line_with_no_room_for_all_of_it_keeps_its_start_and_ends_in_an_ellipsis() {
        let font = Font::of(Family::IntelOne, Face::Regular);
        let cell = font.width("0", 10.0);
        assert_eq!(font.fitted("Bassline", 10.0, 8.0 * cell), "Bassline");
        assert_eq!(font.fitted("Bassline", 10.0, 5.5 * cell), "Bass\u{2026}");
        assert_eq!(font.fitted("Bassline", 10.0, cell), "\u{2026}");
        assert_eq!(font.fitted("Bassline", 10.0, 0.5 * cell), "");
        assert_eq!(font.fitted("Bassline", 10.0, f32::NAN), "");
    }

    #[test]
    fn a_letter_with_its_marks_takes_one_cell_and_is_never_cut_from_them() {
        let font = Font::of(Family::IntelOne, Face::Regular);
        let cell = font.width("0", 10.0);
        let accented = "e\u{301}e\u{301}e\u{301}";
        assert_eq!(font.width(accented, 10.0), font.width("eee", 10.0));
        assert_eq!(font.width("e\u{301}\u{308}", 10.0), cell);
        assert_eq!(font.fitted(accented, 10.0, 3.0 * cell), accented);
        assert_eq!(font.fitted(accented, 10.0, 2.5 * cell), "e\u{301}\u{2026}");
        assert_eq!(font.width("\r\n\r\n", 10.0), font.width("ab", 10.0));
    }
}
