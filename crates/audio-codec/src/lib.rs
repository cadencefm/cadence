//! Audio files as bytes: a sample decoded from the bytes of its file, and the bytes of a
//! WAV that holds a sample and what is stated of it. It opens no files.
//!
//! What a file states of its sample, which is the key it was recorded at and how far off
//! it, the keys and velocities it plays on, its loop and its slices, is read from a WAV's
//! `smpl`, `inst`, `cue ` and `adtl` chunks, from those a WavPack stream made from a WAV
//! carries, and from an AIFF's `INST` and `MARK`. FLAC, Ogg Vorbis and MP3 have no common
//! place for any of it, and nothing but their audio is read from them.
//!
//! A sample is read at the level its file holds it, and written as 16-bit PCM, where
//! what is past full scale stops at it. A file may be [`MAX_SAMPLE_FILE_BYTES`] long at
//! most. A sample holds as much audio as a file that long holds as [`encode`] writes it,
//! beside the most a sample may state, and no more is read or written: so a sample read
//! is written with whatever is stated of it, and whatever is written is read back.
//! [`restate`] writes what is stated of a sample into its WAV, keeping the file's audio in
//! the form it has and everything else it holds wherever that is not read as the
//! sample's, gives back as it is a file that states it already, and says what the file it
//! gives back states. It refuses a file whose audio only decoding would measure, and one
//! it would make longer than a sample's may be, which it never makes of a WAV that
//! `encode` wrote.

mod aiff;
mod decode;
#[cfg(test)]
mod fixture;
mod pcm;
mod riff;
mod stated;
mod wav;

pub use decode::decode;
pub use wav::{encode, restate, Restated, Unrestated, Unwritten, MAX_SAMPLE_FILE_BYTES, RATES};
