//! The form a person-given name must have.
use anyhow::{ensure, Result};

/// Validate a human-authored entity name: non-empty after trimming, bounded total character
/// length (`1..=max_chars`, preventing unbounded whitespace-padding payloads), and free of
/// control characters.
pub fn validate_entity_name(name: &str, max_chars: usize, kind: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= max_chars
            && !name.chars().any(char::is_control),
        "{kind} name must be 1..={max_chars} printable characters"
    );
    Ok(())
}
