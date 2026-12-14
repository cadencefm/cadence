//! Audio files as bytes: a sample decoded from the bytes of its file, and the bytes of a
//! WAV that holds a sample and what is stated of it. It opens no files.

mod decode;
#[cfg(test)]
mod fixture;
mod riff;
mod stated;
mod wav;

pub use decode::{decode, Cause, Undecoded};
pub use wav::{encode, restate, Unwritten, MAX_SAMPLE_FILE_BYTES, RATES};
