//! Lines read with a bound: a line longer than the bound is read to its end and set
//! aside, so that the next line is read whole however long this one was.

use std::io::{self, BufRead};

/// One line read, without its newline.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Whole(Vec<u8>),
    /// The line is longer than the bound. What there was of it was set aside.
    TooLong,
    /// There is nothing more to read.
    End,
}

/// The next line, at most `limit` bytes. A last line with no newline is a line.
pub fn read(reader: &mut impl BufRead, limit: usize) -> io::Result<Line> {
    let mut line = Vec::new();
    let mut over = false;
    let mut any = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            return Ok(match (any, over) {
                (false, _) => Line::End,
                (true, true) => Line::TooLong,
                (true, false) => Line::Whole(line),
            });
        }
        any = true;
        let (part, ended) = match available.iter().position(|&byte| byte == b'\n') {
            Some(end) => (&available[..end], Some(end + 1)),
            None => (available, None),
        };
        if !over && line.len() + part.len() <= limit {
            line.extend_from_slice(part);
        } else {
            over = true;
            line = Vec::new();
        }
        let taken = ended.unwrap_or(available.len());
        reader.consume(taken);
        if ended.is_some() {
            return Ok(if over {
                Line::TooLong
            } else {
                Line::Whole(line)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn lines(bytes: &[u8], limit: usize, chunk: usize) -> Vec<Line> {
        let mut reader = BufReader::with_capacity(chunk, bytes);
        let mut read = Vec::new();
        loop {
            match super::read(&mut reader, limit) {
                Ok(Line::End) => return read,
                Ok(line) => read.push(line),
                Err(error) => panic!("{error}"),
            }
        }
    }

    #[test]
    fn a_line_longer_than_the_bound_is_set_aside_and_the_next_is_read_whole() {
        let bytes = b"abcd\nabcdefgh\n\nxyz";
        for chunk in [1, 3, 64] {
            let read = lines(bytes, 4, chunk);
            let whole = |line: &[u8]| Line::Whole(line.to_vec());
            let expected = [whole(b"abcd"), Line::TooLong, whole(b""), whole(b"xyz")];
            assert_eq!(read, expected, "read {chunk} bytes at a time");
        }
        assert_eq!(lines(b"abcdefgh", 4, 3), [Line::TooLong]);
        assert_eq!(lines(b"", 4, 3), []);
    }
}
