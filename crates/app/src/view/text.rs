//! Text in measured monospace cells. Font metrics and pixel bounds belong to the frontend.

/// Split text on explicit newlines, word boundaries and path separators without allocating.
pub fn for_each_wrapped_mono_line<'a>(
    text: &'a str,
    max_cols: usize,
    max_lines: usize,
    mut emit: impl FnMut(usize, &'a str),
) {
    let max_cols = max_cols.max(1);
    let max_lines = max_lines.max(1);
    let mut emitted = 0_usize;
    let mut paragraph_start = 0;
    for raw_para in text.split('\n') {
        if emitted >= max_lines {
            break;
        }
        if raw_para.is_empty() {
            emit(paragraph_start, "");
            paragraph_start += 1;
            emitted += 1;
            continue;
        }
        let mut rest = raw_para;
        while !rest.is_empty() && emitted < max_lines {
            let start = paragraph_start + raw_para.len() - rest.len();
            let mut split_byte = rest.len();
            let mut last_space_byte: Option<usize> = None;
            let mut last_delim_byte: Option<usize> = None;
            for (count, (byte_idx, ch)) in rest.char_indices().enumerate() {
                if ch == ' ' {
                    last_space_byte = Some(byte_idx);
                }
                if count == max_cols {
                    split_byte = byte_idx;
                    break;
                }
                if matches!(ch, '|' | '/' | ',' | ':' | '-') {
                    last_delim_byte = Some(byte_idx + ch.len_utf8());
                }
            }
            if split_byte == rest.len() {
                emit(start, rest);
                emitted += 1;
                break;
            }
            if let Some(sp) = last_space_byte.filter(|&sp| sp > 0) {
                emit(start, &rest[..sp]);
                emitted += 1;
                rest = rest[sp + 1..].trim_start_matches(' ');
            } else {
                let cut = last_delim_byte.unwrap_or(split_byte);
                emit(start, &rest[..cut]);
                emitted += 1;
                rest = &rest[cut..];
            }
        }
        paragraph_start += raw_para.len() + 1;
    }
    if emitted == 0 {
        emit(0, "");
    }
}

/// Inspect and Assets use rendered rows for every scroll gesture. Without a
/// measured frontend, each report entry occupies one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InspectionViewport {
    columns: usize,
    visible: usize,
}

impl Default for InspectionViewport {
    fn default() -> Self {
        Self::new(usize::MAX, 1)
    }
}

impl InspectionViewport {
    pub fn new(columns: usize, visible: usize) -> Self {
        Self {
            columns: columns.max(1),
            visible: visible.clamp(1, isize::MAX as usize),
        }
    }

    pub(crate) fn page(self) -> isize {
        const UNMEASURED_PAGE: isize = 12;
        if self == Self::default() {
            UNMEASURED_PAGE
        } else {
            self.visible as isize
        }
    }

    // Keep source byte positions so resizing or capturing at another width
    // can preserve the first visible fragment, even within one long path.
    fn visit(self, lines: &[String], mut visit: impl FnMut(usize, &str, &str)) {
        let mut base = 0;
        for line in lines {
            let body = line.trim_start_matches(' ');
            let indent = &line[..(line.len() - body.len()).min(self.columns / 3)];
            for_each_wrapped_mono_line(
                body,
                self.columns - indent.len(),
                usize::MAX,
                |offset, part| {
                    visit(base + offset, indent, part);
                },
            );
            base += line.len() + 1;
        }
    }

    pub(crate) fn last_start(self, lines: &[String]) -> usize {
        let mut count = 0usize;
        self.visit(lines, |_, _, _| count += 1);
        count.saturating_sub(self.visible)
    }

    pub(crate) fn reflow(self, lines: &[String], from: Self, scroll: usize) -> usize {
        if scroll == 0 || from == self {
            return scroll;
        }
        let mut offset = 0;
        let mut count = 0usize;
        from.visit(lines, |pos, _, _| {
            if count == scroll {
                offset = pos;
            }
            count += 1;
        });
        let bottom = scroll >= count.saturating_sub(from.visible);
        let mut start = 0;
        let mut rows = 0usize;
        self.visit(lines, |pos, _, _| {
            if pos <= offset {
                start = rows;
            }
            rows += 1;
        });
        let last = rows.saturating_sub(self.visible);
        if bottom {
            last
        } else {
            start.min(last)
        }
    }

    /// The renderer can request a narrower or wider capture without changing
    /// the scroll position of the live window.
    pub fn window(self, lines: &[String], from: Self, scroll: usize) -> (Vec<String>, usize) {
        let mut rows = Vec::new();
        self.visit(lines, |_, indent, part| {
            rows.push(format!("{indent}{part}"))
        });
        let start = self
            .reflow(lines, from, scroll)
            .min(rows.len().saturating_sub(self.visible));
        (rows, start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_continuation_of_one_asset_path_is_reachable_and_reflows_in_place() {
        let lines = vec!["  études/one/two/three/four/five/six/seven/eight/kick.wav".to_owned()];
        let narrow = InspectionViewport::new(9, 2);
        let wide = InspectionViewport::new(15, 2);
        let (rows, _) = narrow.window(&lines, narrow, 0);
        assert!(rows.len() > 4);
        assert_eq!(
            rows.iter().map(|row| row.trim_start()).collect::<String>(),
            lines[0].trim_start()
        );
        for offset in 0..=narrow.last_start(&lines) {
            let (_, start) = narrow.window(&lines, narrow, offset);
            assert_eq!(start, offset);
        }
        let (wide_rows, start) = wide.window(&lines, narrow, 3);
        assert!(wide_rows[start].contains(rows[3].trim_start()));
        let (_, bottom) = wide.window(&lines, narrow, narrow.last_start(&lines));
        assert_eq!(bottom + 2, wide_rows.len());
    }
}
