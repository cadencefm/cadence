//! How the JSON of a file is laid out: a value on one line when it fits there, and
//! otherwise each of its parts on a line of its own. A list of nothing but numbers and
//! words that does not fit on one line fills as many as it needs.
//!
//! A note, a point of a curve or a module's parameters is then one line to read and
//! one line of a difference between two versions of a song.

/// The widest a line is made by choice. One value longer than this, a path say, still
/// has its line to itself.
const WIDTH: usize = 100;
const INDENT: usize = 2;

/// Lays out JSON that was written with nothing between its tokens.
pub(crate) fn lay_out(compact: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(compact.len() + compact.len() / 2);
    value(compact, 0, 0, &mut out);
    out.push(b'\n');
    out
}

/// The first token of `text` and what follows it: a bracket, a comma, a colon, a
/// string with its quotes, or a number or a word.
fn token(text: &[u8]) -> (&[u8], &[u8]) {
    let end = match text.first() {
        None => 0,
        Some(b'{' | b'}' | b'[' | b']' | b',' | b':') => 1,
        Some(b'"') => {
            let mut escaped = false;
            let mut bytes = text.iter().enumerate().skip(1);
            let closing = bytes.find(|&(_, &byte)| {
                let closes = byte == b'"' && !escaped;
                escaped = byte == b'\\' && !escaped;
                closes
            });
            closing.map_or(text.len(), |(at, _)| at + 1)
        }
        Some(_) => {
            let ends = |byte: &u8| b"{}[],:\"".contains(byte);
            text.iter().position(ends).unwrap_or(text.len())
        }
    };
    text.split_at(end)
}

/// The tokens of `text`, in order.
fn tokens(mut text: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let (token, rest) = token(text);
        text = rest;
        (!token.is_empty()).then_some(token)
    })
}

/// How many bytes the first value of `text` takes.
fn first_value(text: &[u8]) -> usize {
    let mut depth = 0_usize;
    let mut rest = text;
    while let (token @ [first, ..], after) = token(rest) {
        match first {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        rest = after;
        if depth == 0 || token.is_empty() {
            break;
        }
    }
    text.len() - rest.len()
}

/// Writes a value on one line, with a space after each comma and each colon.
fn inline(text: &[u8], out: &mut Vec<u8>) {
    for token in tokens(text) {
        out.extend_from_slice(token);
        if matches!(token, b"," | b":") {
            out.push(b' ');
        }
    }
}

/// How many characters wide text is.
fn width(text: &[u8]) -> usize {
    let starts_a_character = |byte: &&u8| **byte & 0xC0 != 0x80;
    text.iter().filter(starts_a_character).count()
}

fn new_line(depth: usize, out: &mut Vec<u8>) {
    out.push(b'\n');
    out.resize(out.len() + depth * INDENT, b' ');
}

/// Writes the value `text` starts with, beginning at `column` of a line indented
/// `depth` deep, and gives what follows the value.
fn value<'a>(text: &'a [u8], depth: usize, column: usize, out: &mut Vec<u8>) -> &'a [u8] {
    let (whole, rest) = text.split_at(first_value(text));
    let mut line = Vec::with_capacity(whole.len() + whole.len() / 4);
    inline(whole, &mut line);
    let has_parts = matches!(whole, [b'{' | b'[', _, _, ..]);
    // A comma may follow, and has to fit too.
    if !has_parts || column + width(&line) < WIDTH {
        out.append(&mut line);
    } else if let [b'[', within @ .., b']'] = whole {
        let holds_a_value = |token: &[u8]| matches!(token, [b'{' | b'[', ..]);
        if tokens(within).any(holds_a_value) {
            parts(whole, depth, out);
        } else {
            filled(within, depth, out);
        }
    } else {
        parts(whole, depth, out);
    }
    rest
}

/// Writes a list of numbers and words, given without its brackets, with as many on
/// each line as fit there.
fn filled(within: &[u8], depth: usize, out: &mut Vec<u8>) {
    let start = (depth + 1) * INDENT;
    let mut column = start;
    out.push(b'[');
    new_line(depth + 1, out);
    for token in tokens(within) {
        if token == b"," {
            out.push(b',');
            column += 1;
            continue;
        }
        // The space before it and the comma after it have to fit too.
        if column > start && column + width(token) + 2 > WIDTH {
            new_line(depth + 1, out);
            column = start;
        } else if column > start {
            out.push(b' ');
            column += 1;
        }
        out.extend_from_slice(token);
        column += width(token);
    }
    new_line(depth, out);
    out.push(b']');
}

/// Writes a list or an object with each of its parts on a line of its own.
fn parts(whole: &[u8], depth: usize, out: &mut Vec<u8>) {
    let (open, mut rest) = token(whole);
    out.extend_from_slice(open);
    while let ([first, ..], _) = token(rest) {
        if matches!(first, b'}' | b']') {
            break;
        }
        new_line(depth + 1, out);
        let mut column = (depth + 1) * INDENT;
        if open == b"{" {
            let (name, after) = token(rest);
            let (_colon, after) = token(after);
            out.extend_from_slice(name);
            out.extend_from_slice(b": ");
            column += width(name) + 2;
            rest = after;
        }
        rest = value(rest, depth + 1, column, out);
        if let (b",", after) = token(rest) {
            out.push(b',');
            rest = after;
        }
    }
    new_line(depth, out);
    out.extend_from_slice(token(rest).0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn laid_out(compact: &str) -> String {
        String::from_utf8(lay_out(compact.as_bytes())).unwrap()
    }

    #[test]
    fn a_value_that_fits_is_one_line() {
        let note = r#"{"step":0,"notes":[{"tones":[{"degree":1,"velocity":0.78,"gate":0.68}]}]}"#;
        let line =
            r#"{"step": 0, "notes": [{"tones": [{"degree": 1, "velocity": 0.78, "gate": 0.68}]}]}"#;
        assert_eq!(laid_out(note), format!("{line}\n"));
        assert_eq!(laid_out("[]"), "[]\n");
        assert_eq!(laid_out("12.5"), "12.5\n");
    }

    #[test]
    fn a_value_that_does_not_fit_has_a_line_for_each_part_and_each_part_is_laid_out_the_same() {
        let wide = format!(
            r#"{{"name":"{}","steps":[0,4,8],"rest":{{}}}}"#,
            "a".repeat(90)
        );
        let expected = format!(
            "{{\n  \"name\": \"{}\",\n  \"steps\": [0, 4, 8],\n  \"rest\": {{}}\n}}\n",
            "a".repeat(90)
        );
        assert_eq!(laid_out(&wide), expected);

        // A line is as wide as it may be and no wider, counting the comma after it.
        let fits = format!(r#"["{}","b"]"#, "a".repeat(WIDTH - 2 - 3));
        let lines: Vec<_> = laid_out(&fits).lines().map(str::len).collect();
        assert_eq!(lines, [1, WIDTH, 5, 1]);
    }

    #[test]
    fn a_list_of_numbers_and_words_fills_its_lines() {
        let steps = ["false"; 30].join(",");
        let laid = laid_out(&format!("[{steps}]"));
        let lines: Vec<_> = laid.lines().collect();
        let full = format!("  {},", ["false"; 14].join(", "));
        let rest = format!("  {}", ["false"; 2].join(", "));
        assert_eq!(
            lines,
            ["[", full.as_str(), full.as_str(), rest.as_str(), "]"]
        );
        assert_eq!(full.len(), WIDTH - 1);

        // A list that holds a list or an object has a line for each part.
        let mixed = format!(r#"[[{steps}],"{}"]"#, "a".repeat(40));
        assert_eq!(laid_out(&mixed).lines().count(), 2 + 5 + 1);
    }

    #[test]
    fn what_is_inside_a_string_is_left_as_it_is() {
        let text = r#"{"name":"a, b: [c] {d} \"e\" \\","next":"é, ü"}"#;
        assert_eq!(
            laid_out(text),
            "{\"name\": \"a, b: [c] {d} \\\"e\\\" \\\\\", \"next\": \"é, ü\"}\n"
        );
        // A character of more than one byte is one column wide.
        assert_eq!(width("é, ü".as_bytes()), 4);
    }

    #[test]
    fn a_file_laid_out_holds_what_it_held() {
        let deep = format!(
            r#"{{"a":[{{"b":[1,2,{{"c":"{}"}}],"d":null}},true,-0.5e3],"e":{{"f":[[],[[]]]}}}}"#,
            "x".repeat(120)
        );
        let before: Value = serde_json::from_str(&deep).unwrap();
        let after: Value = serde_json::from_str(&laid_out(&deep)).unwrap();
        assert_eq!(before, after);
    }
}
