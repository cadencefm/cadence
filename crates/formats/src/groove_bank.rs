//! The groove bank's file: the patterns a song's filters follow, each in its slot.

use cadence_model::store::Fault;
use cadence_sound::filter_grooves::GrooveBank;

/// The groove bank the bytes of a groove bank's file hold.
pub fn decode(bytes: &[u8]) -> Result<GrooveBank, Fault> {
    let _ = bytes;
    todo!("read a groove bank's file")
}

/// A groove bank as the bytes of its file.
pub fn encode(bank: &GrooveBank) -> Vec<u8> {
    let _ = bank;
    todo!("write a groove bank's file")
}
