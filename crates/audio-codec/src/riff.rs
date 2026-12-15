//! The chunks of a RIFF or an IFF file: a name of four characters, a length, a body, and
//! a byte of padding after a body of odd length. RIFF, which a WAV is, gives its numbers
//! little-endian; IFF, which an AIFF is, gives them big-endian.

use std::ops::Range;

/// The little-endian number at a place in some bytes, if all four of its bytes are there.
pub(crate) fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

/// The little-endian number at a place in some bytes, if both its bytes are there.
pub(crate) fn le_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let raw: [u8; 2] = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(raw))
}

/// The big-endian number at a place in some bytes, if all four of its bytes are there.
pub(crate) fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(raw))
}

/// The big-endian number at a place in some bytes, if both its bytes are there.
pub(crate) fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let raw: [u8; 2] = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(raw))
}

/// One chunk: its name, its body, and where its body starts among the bytes of the file
/// it was found in.
#[derive(Clone, Copy)]
pub(crate) struct Chunk<'a> {
    pub id: [u8; 4],
    pub body: &'a [u8],
    pub at: usize,
    /// Whether all of it is there, its padding too.
    pub whole: bool,
}

impl<'a> Chunk<'a> {
    /// Where its body is among the bytes of the file.
    pub fn body_range(&self) -> Range<usize> {
        self.at..self.at + self.body.len()
    }

    /// The RIFF chunks in its body after the first `skip` bytes of it, each placed where
    /// it is among the bytes of the file.
    pub fn inner(&self, skip: usize) -> Chunks<'a> {
        Chunks {
            bytes: self.body,
            at: skip,
            base: self.at,
            length: le_u32,
        }
    }
}

/// The chunks in some bytes, in order. A chunk whose length runs past the end has what
/// there is of it, and is the last.
#[derive(Clone)]
pub(crate) struct Chunks<'a> {
    bytes: &'a [u8],
    at: usize,
    /// Where the bytes begin among those of the file they are in.
    base: usize,
    length: fn(&[u8], usize) -> Option<u32>,
}

impl<'a> Chunks<'a> {
    /// The RIFF chunks that follow the first `skip` of some bytes.
    pub fn after(bytes: &'a [u8], skip: usize) -> Self {
        Self {
            bytes,
            at: skip,
            base: 0,
            length: le_u32,
        }
    }

    /// Where the bytes after the chunks walked so far are among the bytes of the file.
    /// Once the walk is over, these are the bytes at the end that are too few to be a
    /// chunk.
    pub fn rest(&self) -> Range<usize> {
        let at = self.at.min(self.bytes.len());
        self.base + at..self.base + self.bytes.len()
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Chunk<'a>;

    fn next(&mut self) -> Option<Chunk<'a>> {
        let begins = self.at;
        let id: [u8; 4] = self
            .bytes
            .get(begins..begins.checked_add(4)?)?
            .try_into()
            .ok()?;
        let length = (self.length)(self.bytes, begins + 4)? as usize;
        let at = begins + 8;
        let end = at.saturating_add(length).min(self.bytes.len());
        self.at = at.saturating_add(length).saturating_add(length & 1);
        Some(Chunk {
            id,
            body: self.bytes.get(at..end).unwrap_or_default(),
            at: self.base + at,
            whole: self.at <= self.bytes.len(),
        })
    }
}

/// How many bytes come before the chunks of a RIFF WAVE or an IFF AIFF file.
pub(crate) const HEADER: usize = 12;

/// How many bytes a chunk with a body of `length` takes: its name, its length, its body,
/// and the padding an odd length needs.
pub(crate) const fn chunk_bytes(length: usize) -> usize {
    8 + length + length % 2
}

/// The chunks of a RIFF WAVE file. None when the bytes are not one.
pub(crate) fn wave(bytes: &[u8]) -> Option<Chunks<'_>> {
    let wave = bytes.len() >= HEADER && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE";
    wave.then(|| Chunks::after(bytes, HEADER))
}

/// The chunks of an AIFF file, plain or compressed (AIFF-C). None when the bytes are not
/// one.
pub(crate) fn aiff(bytes: &[u8]) -> Option<Chunks<'_>> {
    let form = bytes.len() >= HEADER && &bytes[0..4] == b"FORM";
    let aiff = form && matches!(&bytes[8..12], b"AIFF" | b"AIFC");
    aiff.then_some(Chunks {
        bytes,
        at: HEADER,
        base: 0,
        length: be_u32,
    })
}

/// Begins a chunk whose body is to be `length` bytes long: its name and its length.
pub(crate) fn open(out: &mut Vec<u8>, id: &[u8; 4], length: usize) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(length as u32).to_le_bytes());
}

/// Writes a chunk: its name, its length, its body, and the padding an odd length needs.
pub(crate) fn write(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    open(out, id, body.len());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

/// Bytes to be written, in order: some kept from the file they are made from, by where
/// they are in it, and some made.
#[derive(Default)]
pub(crate) struct Pieces {
    pieces: Vec<Piece>,
    length: usize,
}

enum Piece {
    Kept(Range<usize>),
    Made(Vec<u8>),
}

impl Pieces {
    /// How many bytes they are.
    pub fn len(&self) -> usize {
        self.length
    }

    /// Bytes of the file, by where they are in it.
    pub fn keep(&mut self, kept: Range<usize>) {
        if kept.is_empty() {
            return;
        }
        self.length += kept.len();
        match self.pieces.last_mut() {
            Some(Piece::Kept(last)) if last.end == kept.start => last.end = kept.end,
            _ => self.pieces.push(Piece::Kept(kept)),
        }
    }

    /// Bytes made.
    pub fn make(&mut self, made: &[u8]) {
        if made.is_empty() {
            return;
        }
        self.length += made.len();
        match self.pieces.last_mut() {
            Some(Piece::Made(last)) => last.extend_from_slice(made),
            _ => self.pieces.push(Piece::Made(made.to_vec())),
        }
    }

    /// Others after these.
    pub fn append(&mut self, others: Self) {
        for piece in others.pieces {
            match piece {
                Piece::Kept(kept) => self.keep(kept),
                Piece::Made(made) => self.make(&made),
            }
        }
    }

    /// A chunk of this name whose body is these, with the padding an odd length needs.
    pub fn chunk(&mut self, id: &[u8; 4], body: Self) {
        let length = body.len();
        self.make(id);
        self.make(&(length as u32).to_le_bytes());
        self.append(body);
        if length % 2 == 1 {
            self.make(&[0]);
        }
    }

    /// A chunk as it was found, byte for byte. One cut off before its end is written with
    /// the body it has and the length of that, so that what follows is not read as part
    /// of it.
    pub fn copy(&mut self, chunk: &Chunk<'_>) {
        let padded = chunk.body.len() + chunk.body.len() % 2;
        match chunk.whole {
            true => self.keep(chunk.at - 8..chunk.at + padded),
            false => {
                let mut body = Self::default();
                body.keep(chunk.body_range());
                self.chunk(&chunk.id, body);
            }
        }
    }

    /// The bytes, those kept taken from `file`.
    pub fn assemble(self, file: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.length);
        self.write_into(file, &mut out);
        out
    }

    /// The bytes after those already in `out`, those kept taken from `file`.
    pub fn write_into(self, file: &[u8], out: &mut Vec<u8>) {
        for piece in self.pieces {
            match piece {
                Piece::Kept(kept) => out.extend_from_slice(file.get(kept).unwrap_or_default()),
                Piece::Made(made) => out.extend_from_slice(&made),
            }
        }
    }
}

/// How long a RIFF WAVE file of some chunks is, when that is a length such a file can
/// state.
pub(crate) fn wave_length(chunks: usize) -> Option<usize> {
    let length = chunks.checked_add(HEADER)?;
    u32::try_from(length - 8).ok().map(|_| length)
}

/// Begins a RIFF WAVE file that is to be `length` bytes long.
pub(crate) fn begin_wave(length: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(length);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((length - 8) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_are_read_in_order_past_the_padding_of_an_odd_one() {
        let mut bytes = Vec::new();
        write(&mut bytes, b"odd ", b"abc");
        write(&mut bytes, b"even", b"abcd");
        write(&mut bytes, b"none", b"");
        assert_eq!(bytes.len(), 12 + 12 + 8);
        assert_eq!(
            bytes.len(),
            chunk_bytes(3) + chunk_bytes(4) + chunk_bytes(0)
        );
        let read: Vec<_> = Chunks::after(&bytes, 0)
            .map(|chunk| (chunk.id, chunk.body.to_vec(), chunk.at))
            .collect();
        let expected = [
            (*b"odd ", b"abc".to_vec(), 8),
            (*b"even", b"abcd".to_vec(), 20),
            (*b"none", Vec::new(), 32),
        ];
        assert_eq!(read, expected);
    }

    #[test]
    fn a_chunk_that_runs_past_the_end_has_what_there_is_and_is_the_last() {
        let mut bytes = Vec::new();
        write(&mut bytes, b"long", b"abcdef");
        bytes.truncate(8 + 4);
        let read: Vec<_> = Chunks::after(&bytes, 0)
            .map(|chunk| (chunk.id, chunk.body.to_vec()))
            .collect();
        assert_eq!(read, [(*b"long", b"abcd".to_vec())]);
        // A name with no length after it is no chunk, and a length of all ones ends the walk.
        assert_eq!(Chunks::after(b"name\x01\x00", 0).count(), 0);
        let endless = Chunks::after(b"name\xff\xff\xff\xffbody", 0);
        assert_eq!(
            endless.map(|chunk| chunk.body.len()).collect::<Vec<_>>(),
            [4]
        );
    }

    #[test]
    fn a_chunk_is_copied_as_it_was_found_and_one_cut_off_is_closed() {
        // An odd chunk whose padding is not nothing, a whole one, then too few bytes to
        // be a chunk.
        let mut bytes = b"odd \x03\x00\x00\x00abc!".to_vec();
        write(&mut bytes, b"even", b"abcd");
        bytes.extend_from_slice(b"tail");
        let mut chunks = Chunks::after(&bytes, 0);
        let mut copied = Pieces::default();
        for chunk in chunks.by_ref() {
            assert!(chunk.whole);
            copied.copy(&chunk);
        }
        assert_eq!(&bytes[chunks.rest()], b"tail");
        copied.keep(chunks.rest());
        assert_eq!(copied.len(), bytes.len());
        assert_eq!(copied.assemble(&bytes), bytes);

        // One that runs past the end, or whose padding is not there, is written with
        // what it has.
        for cut in [&b"long\x09\x00\x00\x00abcd"[..], b"odd \x03\x00\x00\x00abc"] {
            let chunk = Chunks::after(cut, 0).next().unwrap();
            assert!(!chunk.whole);
            let mut closed = Pieces::default();
            closed.copy(&chunk);
            let closed = closed.assemble(cut);
            let read: Vec<_> = Chunks::after(&closed, 0).map(|c| c.body.to_vec()).collect();
            assert_eq!(read, [chunk.body.to_vec()]);
            assert_eq!(closed.len(), chunk_bytes(chunk.body.len()));
        }
    }

    #[test]
    fn the_chunks_inside_one_are_placed_where_they_are_in_the_file() {
        let mut list = b"adtl".to_vec();
        write(&mut list, b"labl", b"\x01\x00\x00\x00A\x00");
        list.extend_from_slice(b"xy");
        let mut file = b"head".to_vec();
        write(&mut file, b"LIST", &list);
        let outer = Chunks::after(&file, 4).next().unwrap();
        assert_eq!(outer.body_range(), 12..12 + list.len());
        let mut inner = outer.inner(4);
        let note = inner.next().unwrap();
        assert_eq!(&file[note.body_range()], b"\x01\x00\x00\x00A\x00");
        assert!(inner.next().is_none());
        assert_eq!(&file[inner.rest()], b"xy");

        // Pieces made and kept, joined where they meet.
        let mut pieces = Pieces::default();
        pieces.keep(0..2);
        pieces.keep(2..4);
        pieces.make(b"-");
        pieces.keep(4..4);
        pieces.make(b"-");
        let mut body = Pieces::default();
        body.keep(note.body_range());
        pieces.chunk(b"labl", body);
        assert_eq!(pieces.len(), 4 + 2 + 8 + 6);
        let made = pieces.assemble(&file);
        assert_eq!(made[..6], *b"head--");
        assert_eq!(
            Chunks::after(&made, 6).next().map(|c| c.body),
            Some(note.body)
        );
    }

    #[test]
    fn a_wave_file_is_known_by_its_header() {
        let mut file = begin_wave(wave_length(12).unwrap());
        write(&mut file, b"data", b"abcd");
        assert_eq!(file.len(), 24);
        assert_eq!(le_u32(&file, 4), Some(16));
        let chunks: Vec<_> = wave(&file)
            .unwrap()
            .map(|chunk| (chunk.id, chunk.at))
            .collect();
        assert_eq!(chunks, [(*b"data", 20)]);
        assert!(wave(b"RIFF\x04\x00\x00\x00AVI ").is_none());
        assert!(wave(b"RIFF").is_none());
        assert_eq!(wave_length(usize::MAX), None);
        assert_eq!(wave_length(u32::MAX as usize), None);
        assert_eq!(
            wave_length(u32::MAX as usize - 4),
            Some(u32::MAX as usize + 8)
        );
    }

    #[test]
    fn an_aiff_is_known_by_its_header_and_gives_its_lengths_big_endian() {
        let mut file = b"FORM\x00\x00\x00\x1aAIFC".to_vec();
        file.extend_from_slice(b"odd \x00\x00\x00\x03abc\x00");
        file.extend_from_slice(b"even\x00\x00\x00\x02ab");
        let chunks: Vec<_> = aiff(&file)
            .unwrap()
            .map(|chunk| (chunk.id, chunk.body.to_vec()))
            .collect();
        assert_eq!(
            chunks,
            [(*b"odd ", b"abc".to_vec()), (*b"even", b"ab".to_vec())]
        );
        assert!(aiff(b"FORM\x00\x00\x00\x04ILBM").is_none());
        assert!(aiff(&file[..11]).is_none());
        assert!(wave(&file).is_none());
    }
}
