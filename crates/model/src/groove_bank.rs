//! Which groove bank a song plays with.

use cadence_sound::filter_grooves::BankFingerprint;
use std::path::Path;

/// The most bytes the path of a bank has.
pub const MAX_GROOVE_BANK_PATH_LEN: usize = 512;

/// The groove bank a song was made with: where its file is, counted from the song's
/// own folder or a preset folder, and what its grooves came to when the song was last
/// saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrooveBankRef {
    path: String,
    fingerprint: BankFingerprint,
}

/// Why a path does not say where a bank is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreferable {
    /// Empty, or longer than [`MAX_GROOVE_BANK_PATH_LEN`] bytes.
    Length,
    /// Holds a character that cannot be printed.
    Unprintable,
    /// Counted from the root of a disk, not from a folder the song knows.
    Absolute,
}

impl GrooveBankRef {
    /// A reference to the bank at `path`, which is relative and printable.
    pub fn new(path: &str, fingerprint: BankFingerprint) -> Result<Self, Unreferable> {
        let path = path.trim();
        if path.is_empty() || path.len() > MAX_GROOVE_BANK_PATH_LEN {
            return Err(Unreferable::Length);
        }
        if path.chars().any(char::is_control) {
            return Err(Unreferable::Unprintable);
        }
        if Path::new(path).is_absolute() || path.starts_with(['/', '\\']) {
            return Err(Unreferable::Absolute);
        }
        Ok(Self {
            path: path.to_owned(),
            fingerprint,
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn fingerprint(&self) -> BankFingerprint {
        self.fingerprint
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_sound::filter_grooves::GrooveBank;

    #[test]
    fn a_bank_is_referred_to_by_a_relative_printable_path() {
        let fingerprint = GrooveBank::empty().fingerprint();
        let kept = GrooveBankRef::new(" presets/filter_grooves.json ", fingerprint).unwrap();
        assert_eq!(kept.path(), "presets/filter_grooves.json");
        assert_eq!(kept.fingerprint(), fingerprint);
        let long = "g".repeat(MAX_GROOVE_BANK_PATH_LEN + 1);
        let refused = [
            ("", Unreferable::Length),
            ("  ", Unreferable::Length),
            (long.as_str(), Unreferable::Length),
            ("a\nb.json", Unreferable::Unprintable),
            ("/etc/grooves.json", Unreferable::Absolute),
            ("\\grooves.json", Unreferable::Absolute),
        ];
        for (path, why) in refused {
            assert_eq!(GrooveBankRef::new(path, fingerprint), Err(why), "{path:?}");
        }
    }
}
