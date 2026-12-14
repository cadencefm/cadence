//! The chunks of a RIFF file: a name of four characters, a length, a body, and a byte of
//! padding after a body of odd length.

/// The little-endian number at a place in some bytes, if all four of its bytes are there.
pub(crate) fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

/// One chunk: its name, its body, and where its body starts in the bytes it was found in.
pub(crate) struct Chunk<'a> {
    pub id: [u8; 4],
    pub body: &'a [u8],
    pub at: usize,
}

/// The chunks in some bytes, in order. A chunk whose length runs past the end has what
/// there is of it, and is the last.
pub(crate) struct Chunks<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Chunks<'a> {
    /// The chunks that follow the first `skip` of some bytes.
    pub fn after(bytes: &'a [u8], skip: usize) -> Self {
        Self { bytes, at: skip }
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Chunk<'a>;

    fn next(&mut self) -> Option<Chunk<'a>> {
        let id: [u8; 4] = self
            .bytes
            .get(self.at..self.at.checked_add(4)?)?
            .try_into()
            .ok()?;
        let length = le_u32(self.bytes, self.at + 4)? as usize;
        let at = self.at + 8;
        let end = at.saturating_add(length).min(self.bytes.len());
        self.at = at.saturating_add(length).saturating_add(length & 1);
        let body = &self.bytes[at..end];
        Some(Chunk { id, body, at })
    }
}

/// How many bytes come before the chunks of a RIFF WAVE file.
const HEADER: usize = 12;

/// The chunks of a RIFF WAVE file. None when the bytes are not one.
pub(crate) fn wave(bytes: &[u8]) -> Option<Chunks<'_>> {
    let wave = bytes.len() >= HEADER && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE";
    wave.then(|| Chunks::after(bytes, HEADER))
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
}
