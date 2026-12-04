//! External rhythmic filter envelope groove bank (`presets/filter_grooves.json`)
//! and fixed-size zero-allocation trigger grids for Cadence's unified `Filter` effect.
//!
//! Supports 8th-, 16th-, and 32nd-note step resolutions, variable pattern lengths
//! (`1..=64`, including odd-meter polyrhythms), per-step velocity accents (`0..=127`),
//! and snappy vs. smooth-attack sweep contours — usable both standalone in any Cadence
//! track (alongside custom project `Node` bindings) and with user-supplied external
//! groove banks of up to 128 slots (`0..=127`, matching 7-bit MIDI & stable modulation
//! coordinates).
//!
//! Zero groove patterns are compiled into the binary. If `presets/filter_grooves.json`
//! is missing or deleted — or if a project references a groove ID not present in the
//! loaded bank — lookups degrade gracefully to a neutral 1-step pulse
//! ([`CompiledFilterPattern::neutral`]) without aliasing onto another groove.

use crate::config::UserConfig;
use crate::graph::{
    NoteSpan, NotesSpec, PitchSpec, MAX_BARS_PER_PATTERN, MAX_DUR_TICKS, MIN_DUR_TICKS,
    TICKS_PER_STEP,
};
use crate::store;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Maximum addressable groove bank slots (`0..=127`, aligned with 7-bit MIDI and
/// stable normalized `EffectParam::EnvPattern` modulation coordinates).
pub const FILTER_ENV_PATTERN_COUNT: usize = 128;
pub const MAX_FILTER_ENV_STEPS: usize = 64;
pub const MAX_FILTER_GROOVES_BYTES: u64 = 512 * 1024;
/// 7-bit MIDI velocity threshold (`108` ≈ `0.85 * 127`) distinguishing accented filter steps.
pub const ACCENT_MIDI_THRESHOLD: u8 = 108;

/// Whether a JSON path follows a recognizable Filter Groove Bank naming convention
/// (`filter_grooves.json`, `*.grooves.json`, `*-grooves.json`, `*_grooves.json`,
/// or `*filter_groove*.json`).
pub fn is_filter_groove_bank_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower == "filter_grooves.json"
        || lower.ends_with(".grooves.json")
        || lower.ends_with("-grooves.json")
        || lower.ends_with("_grooves.json")
        || (lower.ends_with(".json") && lower.contains("filter_groove"))
}

mod serde_steps {
    use super::MAX_FILTER_ENV_STEPS;
    use serde::{de, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        steps: &[u8; MAX_FILTER_ENV_STEPS],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        steps.as_slice().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[u8; MAX_FILTER_ENV_STEPS], D::Error> {
        let vec = <Vec<u8> as serde::Deserialize>::deserialize(deserializer)?;
        if vec.len() > MAX_FILTER_ENV_STEPS {
            return Err(de::Error::invalid_length(
                vec.len(),
                &"at most 64 filter envelope steps",
            ));
        }
        let mut out = [0u8; MAX_FILTER_ENV_STEPS];
        out[..vec.len()].copy_from_slice(&vec);
        Ok(out)
    }
}

/// Strip an optional leading numeric slot prefix (`"08 Dotted Bounce"` -> `"Dotted Bounce"`).
pub fn strip_groove_id_prefix(name: &str) -> &str {
    let trimmed = name.trim();
    if let Some((head, tail)) = trimmed.split_once(char::is_whitespace) {
        let tail = tail.trim_start();
        if !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()) && !tail.is_empty() {
            return tail;
        }
    }
    trimmed
}

/// Format a groove name with its 2-digit slot ID (`"24 My Groove"`), avoiding duplicate prefixes.
pub fn format_groove_name_with_id(id: u8, raw_name: &str) -> String {
    let base = strip_groove_id_prefix(raw_name);
    format!("{id:02} {base}")
}

/// Return the lowest unused groove ID in `0..FILTER_ENV_PATTERN_COUNT`, if any slot is free.
pub fn next_available_id(grooves: &[FilterEnvPreset]) -> Option<u8> {
    let mut used = [false; FILTER_ENV_PATTERN_COUNT];
    for g in grooves {
        if let Some(slot) = used.get_mut(usize::from(g.id)) {
            *slot = true;
        }
    }
    used.iter().position(|&taken| !taken).map(|idx| idx as u8)
}

/// Validate and insert or replace a groove by `groove.id`, keeping `grooves` sorted by `id`.
pub fn upsert_groove(grooves: &mut Vec<FilterEnvPreset>, groove: FilterEnvPreset) -> Result<()> {
    groove.validate()?;
    if let Some(existing) = grooves.iter_mut().find(|g| g.id == groove.id) {
        *existing = groove;
    } else {
        ensure!(
            grooves.len() < FILTER_ENV_PATTERN_COUNT,
            "Filter groove bank is full ({FILTER_ENV_PATTERN_COUNT} grooves maximum)"
        );
        grooves.push(groove);
    }
    grooves.sort_by_key(|g| g.id);
    Ok(())
}

/// One rhythmic envelope groove definition loaded from external `filter_grooves.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterEnvPreset {
    pub id: u8,
    pub name: String,
    pub category: String,
    /// Steps per 4/4 bar (`8`, `16`, or `32`).
    pub resolution: u8,
    /// Active step count (`1..=64`).
    pub length: u8,
    /// True for smooth wah/ramp contours that slew smoothly between consecutive steps;
    /// false for crisp percussive rhythmic gate/filter triggers.
    pub smooth_attack: bool,
    /// Per-step trigger velocities (`0` = hold/decay without retrigger, `1..=127` = trigger height).
    pub steps: Vec<u8>,
}

impl FilterEnvPreset {
    /// Neutral 1-step fallback groove used whenever `filter_grooves.json` is absent or an ID is missing.
    pub fn neutral(id: u8) -> Self {
        Self {
            id,
            name: format!("{id:02} Neutral Pulse"),
            category: "Neutral".into(),
            resolution: 16,
            length: 1,
            smooth_attack: false,
            steps: vec![127],
        }
    }

    /// Build a validated [`FilterEnvPreset`] directly from a [`CompiledFilterPattern`].
    pub fn from_compiled(
        id: u8,
        name: impl Into<String>,
        category: impl Into<String>,
        compiled: CompiledFilterPattern,
    ) -> Result<Self> {
        let len = usize::from(compiled.length).clamp(1, MAX_FILTER_ENV_STEPS);
        let steps = compiled.steps[..len]
            .iter()
            .map(|&v| v.min(127))
            .collect::<Vec<u8>>();
        let preset = Self {
            id,
            name: name.into().trim().to_string(),
            category: category.into().trim().to_string(),
            resolution: match compiled.resolution {
                8 | 16 | 32 => compiled.resolution,
                _ => 16,
            },
            length: len as u8,
            smooth_attack: compiled.smooth_attack,
            steps,
        };
        preset.validate()?;
        Ok(preset)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            usize::from(self.id) < FILTER_ENV_PATTERN_COUNT,
            "Filter groove id {} must be 0..={}",
            self.id,
            FILTER_ENV_PATTERN_COUNT - 1
        );
        ensure!(
            matches!(self.resolution, 8 | 16 | 32),
            "Filter groove {} resolution {} must be 8, 16, or 32",
            self.id,
            self.resolution
        );
        ensure!(
            (1..=MAX_FILTER_ENV_STEPS as u8).contains(&self.length),
            "Filter groove {} length {} must be 1..={MAX_FILTER_ENV_STEPS}",
            self.id,
            self.length
        );
        ensure!(
            self.steps.len() == usize::from(self.length),
            "Filter groove {} steps length {} must match declared length {}",
            self.id,
            self.steps.len(),
            self.length
        );
        ensure!(
            self.steps.iter().all(|&v| v <= 127),
            "Filter groove {} step velocities must be 0..=127",
            self.id
        );
        let name = self.name.trim();
        ensure!(
            !name.is_empty()
                && name.chars().count() <= 80
                && !self.name.chars().any(char::is_control),
            "Filter groove {} name must be 1..=80 printable characters",
            self.id
        );
        let category = self.category.trim();
        ensure!(
            !category.is_empty()
                && category.chars().count() <= 40
                && !self.category.chars().any(char::is_control),
            "Filter groove {} category must be 1..=40 printable characters",
            self.id
        );
        Ok(())
    }

    pub fn compile(&self) -> CompiledFilterPattern {
        let len = usize::from(self.length)
            .min(self.steps.len())
            .min(MAX_FILTER_ENV_STEPS);
        if len == 0 {
            return CompiledFilterPattern::neutral();
        }
        let mut steps = [0u8; MAX_FILTER_ENV_STEPS];
        steps[..len].copy_from_slice(&self.steps[..len]);
        CompiledFilterPattern {
            resolution: match self.resolution {
                8 | 16 | 32 => self.resolution,
                _ => 16,
            },
            length: len as u8,
            smooth_attack: self.smooth_attack,
            steps,
        }
    }

    /// Materialize this rhythmic filter groove into an editable rational `960 PPQ` [`NotesSpec`]
    /// on the [`TICKS_PER_STEP`] grid, preserving normal vs. accented step velocities
    /// ([`ACCENT_MIDI_THRESHOLD`]).
    pub fn to_notes_spec(&self) -> NotesSpec {
        let len = usize::from(self.length)
            .min(self.steps.len())
            .clamp(1, MAX_FILTER_ENV_STEPS);
        let slot_ticks = match self.resolution {
            8 => TICKS_PER_STEP * 2,
            32 => TICKS_PER_STEP / 2,
            _ => TICKS_PER_STEP,
        };
        let ticks_per_bar = 16 * TICKS_PER_STEP;
        let total_ticks = (len as u32).saturating_mul(slot_ticks).max(slot_ticks);
        let length_bars = total_ticks
            .div_ceil(ticks_per_bar)
            .clamp(1, u32::from(MAX_BARS_PER_PATTERN)) as u16;
        let dur_tick = ((slot_ticks * 3) / 4).clamp(MIN_DUR_TICKS, MAX_DUR_TICKS);

        let mut events = Vec::new();
        for (idx, &raw_vel) in self.steps[..len].iter().enumerate() {
            if raw_vel == 0 {
                continue;
            }
            let vel_u8 = raw_vel.min(127);
            let velocity = (f32::from(vel_u8) / 127.0).clamp(0.0, 1.0);
            let start_tick = (idx as u32).saturating_mul(slot_ticks);
            events.push(
                NoteSpan::new(start_tick, dur_tick, PitchSpec::Trigger).with_velocity(velocity),
            );
        }

        NotesSpec {
            length_bars,
            events,
            ..NotesSpec::default()
        }
    }
}

/// On-disk schema for `presets/filter_grooves.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterGrooveFile {
    pub version: u32,
    pub grooves: Vec<FilterEnvPreset>,
}

/// Runtime catalog of external rhythmic filter grooves (`presets/filter_grooves.json`).
///
/// Supports up to [`FILTER_ENV_PATTERN_COUNT`] (`128`) grooves indexed by explicit `id` (`0..=127`).
/// Missing IDs degrade cleanly to [`CompiledFilterPattern::neutral`] / [`FilterEnvPreset::neutral`]
/// rather than aliasing onto neighboring slots.
#[derive(Clone, Debug)]
pub struct FilterGrooveCatalog {
    grooves: Vec<FilterEnvPreset>,
    slot_to_index: [Option<u8>; FILTER_ENV_PATTERN_COUNT],
    compiled: Arc<[CompiledFilterPattern]>,
    source_path: Option<PathBuf>,
}

impl Default for FilterGrooveCatalog {
    fn default() -> Self {
        Self::empty()
    }
}

impl FilterGrooveCatalog {
    /// Empty catalog: every lookup returns [`CompiledFilterPattern::neutral`].
    pub fn empty() -> Self {
        Self {
            grooves: Vec::new(),
            slot_to_index: [None; FILTER_ENV_PATTERN_COUNT],
            compiled: Arc::from([]),
            source_path: None,
        }
    }

    pub fn from_grooves(mut grooves: Vec<FilterEnvPreset>) -> Result<Self> {
        ensure!(
            grooves.len() <= FILTER_ENV_PATTERN_COUNT,
            "Filter groove bank contains {} grooves (maximum {FILTER_ENV_PATTERN_COUNT})",
            grooves.len()
        );
        let mut seen = [false; FILTER_ENV_PATTERN_COUNT];
        for g in &grooves {
            g.validate()?;
            let id = usize::from(g.id);
            ensure!(!seen[id], "Duplicate filter groove id {}", g.id);
            seen[id] = true;
        }
        grooves.sort_by_key(|g| g.id);

        let mut slot_to_index = [None; FILTER_ENV_PATTERN_COUNT];
        let bank_len = grooves
            .last()
            .map_or(0, |last| usize::from(last.id) + 1)
            .min(FILTER_ENV_PATTERN_COUNT);
        let mut compiled = vec![CompiledFilterPattern::neutral(); bank_len];

        for (idx, g) in grooves.iter().enumerate() {
            let slot = usize::from(g.id);
            slot_to_index[slot] = Some(idx as u8);
            compiled[slot] = g.compile();
        }
        Ok(Self {
            grooves,
            slot_to_index,
            compiled: Arc::from(compiled),
            source_path: None,
        })
    }

    /// Parse and validate a `filter_grooves.json` payload directly from memory.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() as u64 <= MAX_FILTER_GROOVES_BYTES,
            "Filter groove bank exceeds {MAX_FILTER_GROOVES_BYTES} byte limit"
        );
        let doc: FilterGrooveFile =
            serde_json::from_slice(bytes).context("Parsing filter grooves JSON")?;
        ensure!(
            doc.version == 1,
            "Unsupported filter grooves version {}",
            doc.version
        );
        Self::from_grooves(doc.grooves)
    }

    /// Validate, sort, and serialize a multi-groove bank to pretty JSON bytes with trailing newline.
    pub fn serialize_grooves(grooves: &[FilterEnvPreset]) -> Result<Vec<u8>> {
        let validated = Self::from_grooves(grooves.to_vec())?;
        let doc = FilterGrooveFile {
            version: 1,
            grooves: validated.grooves,
        };
        let mut bytes = serde_json::to_vec_pretty(&doc).context("Serializing filter grooves")?;
        bytes.push(b'\n');
        ensure!(
            bytes.len() as u64 <= MAX_FILTER_GROOVES_BYTES,
            "Serialized filter groove bank exceeds {MAX_FILTER_GROOVES_BYTES} byte limit"
        );
        Ok(bytes)
    }

    pub fn load_file(path: &Path) -> Result<Self> {
        let bytes = store::read_bounded(path, MAX_FILTER_GROOVES_BYTES)?;
        let catalog = Self::parse_bytes(&bytes)
            .with_context(|| format!("Parsing filter grooves {}", path.display()))?;
        Ok(catalog.with_source_path(path.to_path_buf()))
    }

    /// Validate and persist `grooves` atomically to `path` via temp-file + fsync + rename.
    pub fn save_file(path: &Path, grooves: &[FilterEnvPreset]) -> Result<Self> {
        let bytes = Self::serialize_grooves(grooves)?;
        store::write_atomic_bytes(path, MAX_FILTER_GROOVES_BYTES, &bytes)?;
        let catalog = Self::from_grooves(grooves.to_vec())?;
        Ok(catalog.with_source_path(path.to_path_buf()))
    }

    /// Search `roots` in priority order for `filter_grooves.json` or any matching
    /// groove bank file ([`is_filter_groove_bank_path`]).
    /// Never fails if no valid bank is present; returns [`Self::empty`].
    pub fn load_from_roots(roots: &[PathBuf]) -> Self {
        for root in roots {
            let canonical = root.join("filter_grooves.json");
            if canonical.is_file() {
                if let Ok(catalog) = Self::load_file(&canonical) {
                    return catalog;
                }
            }
            let Ok(entries) = std::fs::read_dir(root) else {
                continue;
            };
            let mut candidates: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|de| de.path()))
                .filter(|p| {
                    p.file_name().and_then(|s| s.to_str()).is_some_and(|n| {
                        !n.eq_ignore_ascii_case("filter_grooves.json")
                            && is_filter_groove_bank_path(p)
                    }) && p.is_file()
                })
                .collect();
            candidates.sort();
            for candidate in candidates {
                if let Ok(catalog) = Self::load_file(&candidate) {
                    return catalog;
                }
            }
        }
        Self::empty()
    }

    /// Discover `filter_grooves.json` across default preset roots cleanly.
    pub fn discover(project_path: Option<&Path>, config: &UserConfig) -> Self {
        let roots = config.default_preset_roots(&[], project_path);
        Self::load_from_roots(&roots)
    }

    pub fn with_source_path(mut self, path: PathBuf) -> Self {
        self.source_path = Some(path);
        self
    }

    pub fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }

    pub fn len(&self) -> usize {
        self.grooves.len()
    }

    pub fn is_empty(&self) -> bool {
        self.grooves.is_empty()
    }

    pub fn grooves(&self) -> &[FilterEnvPreset] {
        &self.grooves
    }

    /// O(1) lock-free lookup table indexed by groove `id` (`0..=max_id`), with neutral fill
    /// for sparse gaps so RT `Mixer::resolve_filter_groove(id)` is zero-alloc and O(1).
    pub fn compiled_bank(&self) -> Arc<[CompiledFilterPattern]> {
        Arc::clone(&self.compiled)
    }

    /// O(1) lookup of an explicitly defined groove by `id`.
    pub fn get(&self, id: u8) -> Option<&FilterEnvPreset> {
        let idx = self.slot_to_index.get(usize::from(id)).copied().flatten()?;
        self.grooves.get(usize::from(idx))
    }

    pub fn contains(&self, id: u8) -> bool {
        self.get(id).is_some()
    }

    /// Look up groove `id`, returning [`FilterEnvPreset::neutral`] if absent from the bank.
    pub fn preset(&self, id: u8) -> FilterEnvPreset {
        self.get(id)
            .cloned()
            .unwrap_or_else(|| FilterEnvPreset::neutral(id))
    }

    /// Look up compiled groove `id`, returning [`CompiledFilterPattern::neutral`] if absent.
    pub fn compiled(&self, id: u8) -> CompiledFilterPattern {
        self.compiled
            .get(usize::from(id))
            .copied()
            .unwrap_or_else(CompiledFilterPattern::neutral)
    }

    /// Step from `current_id` by `delta` strictly across the catalog's loaded groove IDs
    /// (clamped to first/last loaded groove; falls back to `0..=127` when catalog is empty).
    pub fn step_id(&self, current_id: u8, delta: isize) -> u8 {
        if self.grooves.is_empty() {
            return (isize::from(current_id) + delta)
                .clamp(0, (FILTER_ENV_PATTERN_COUNT - 1) as isize) as u8;
        }
        if delta == 0 {
            return current_id;
        }
        if let Some(idx) = self
            .slot_to_index
            .get(usize::from(current_id))
            .copied()
            .flatten()
        {
            let next = (isize::from(idx) + delta).clamp(0, (self.grooves.len() - 1) as isize);
            return self.grooves[next as usize].id;
        }
        // `current_id` is absent from the loaded bank (e.g. gap or higher ID from another bank):
        // step cleanly onto the neighboring loaded groove in the requested direction.
        let ins = self.grooves.partition_point(|g| g.id < current_id);
        let next = if delta > 0 {
            let offset = delta.unsigned_abs().saturating_sub(1);
            ins.saturating_add(offset).min(self.grooves.len() - 1)
        } else {
            let back = delta.unsigned_abs();
            ins.saturating_sub(back).min(self.grooves.len() - 1)
        };
        self.grooves[next].id
    }

    pub fn next_available_id(&self) -> Option<u8> {
        next_available_id(&self.grooves)
    }

    pub fn find_by_name(&self, query: &str) -> Option<u8> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return None;
        }
        self.grooves
            .iter()
            .find(|g| g.name.to_ascii_lowercase().contains(&needle))
            .map(|g| g.id)
    }
}

/// Fixed-size zero-allocation trigger grid consumed on the real-time audio thread
/// (either copied from an external groove bank snapshot or compiled from any project `Pattern`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompiledFilterPattern {
    /// Steps per 4/4 bar (`8`, `16`, or `32`).
    pub resolution: u8,
    /// Active step count (`1..=64`).
    pub length: u8,
    /// Smooth sweep slew vs. snappy trigger attack.
    pub smooth_attack: bool,
    /// Velocity slots (`0` = rest/decay, `1..=127` = trigger level).
    #[serde(with = "serde_steps")]
    pub steps: [u8; MAX_FILTER_ENV_STEPS],
}

impl Default for CompiledFilterPattern {
    fn default() -> Self {
        Self::neutral()
    }
}

impl CompiledFilterPattern {
    /// Neutral 1-step pulse fallback (zero external files, zero allocations).
    pub const fn neutral() -> Self {
        let mut steps = [0u8; MAX_FILTER_ENV_STEPS];
        steps[0] = 127;
        Self {
            resolution: 16,
            length: 1,
            smooth_attack: false,
            steps,
        }
    }

    /// Silent pattern (`steps = [0; 64]`) used when a filter envelope is driven exclusively
    /// by sample-accurate event triggers.
    pub const fn silent() -> Self {
        Self {
            resolution: 16,
            length: 1,
            smooth_attack: false,
            steps: [0u8; MAX_FILTER_ENV_STEPS],
        }
    }

    /// Number of pattern steps per 16th-note transport step (`0.5`, `1.0`, or `2.0`).
    #[inline]
    pub fn steps_per_sixteenth(self) -> f64 {
        match self.resolution {
            8 => 0.5,
            32 => 2.0,
            _ => 1.0,
        }
    }

    /// Active slice of step velocities (`1..=MAX_FILTER_ENV_STEPS`).
    #[inline]
    pub fn active_steps(&self) -> &[u8] {
        let len = usize::from(self.length).clamp(1, MAX_FILTER_ENV_STEPS);
        &self.steps[..len]
    }

    /// Resolve absolute pattern step, wrapped slot index, and trigger velocity (`0..=127`)
    /// at fractional 16th-note song position `song_step_16th`.
    #[inline]
    pub fn step_at(&self, song_step_16th: f64) -> (u64, usize, u8) {
        let len = usize::from(self.length).clamp(1, MAX_FILTER_ENV_STEPS);
        let pat_pos = (song_step_16th.max(0.0) * self.steps_per_sixteenth()).floor() as u64;
        let slot = (pat_pos % len as u64) as usize;
        (pat_pos, slot, self.steps[slot])
    }

    /// Lightweight deterministic preview of `(active_slot, env_level_0_to_1)` at `song_step_16th`
    /// for UI visualizers so the GPU Filter Deck matches the real-time DSP sweep exactly.
    pub fn preview_envelope(&self, song_step_16th: f64, bpm: f64, decay_ms: f32) -> (usize, f32) {
        crate::dsp::env::RhythmicEnv::eval_at(self, song_step_16th, bpm, decay_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_filter_grooves_file_falls_back_gracefully_to_neutral_pulse() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = FilterGrooveCatalog::load_from_roots(&[dir.path().to_path_buf()]);
        assert!(catalog.is_empty());
        assert_eq!(catalog.compiled(0), CompiledFilterPattern::neutral());
        assert_eq!(catalog.compiled(42), CompiledFilterPattern::neutral());
        assert_eq!(catalog.compiled(127), CompiledFilterPattern::neutral());
        let fallback = catalog.preset(12);
        assert_eq!(fallback.length, 1);
        assert_eq!(fallback.resolution, 16);
        assert_eq!(fallback.steps, vec![127]);
        assert!(fallback.name.contains("12"));
        assert_eq!(catalog.find_by_name("swell"), None);
    }

    fn synthetic_24_groove_bank() -> Vec<FilterEnvPreset> {
        let resolutions = [8u8, 16, 32];
        (0u8..24)
            .map(|id| {
                let length = if id % 5 == 0 { 7 } else { 8 };
                let steps = (0..length)
                    .map(|s| ((usize::from(id) * 19 + usize::from(s) * 29 + 31) % 127 + 1) as u8)
                    .collect();
                FilterEnvPreset {
                    id,
                    name: format!("{id:02} Groove"),
                    category: "Synthetic".into(),
                    resolution: resolutions[usize::from(id) % 3],
                    length,
                    smooth_attack: id % 2 == 0,
                    steps,
                }
            })
            .collect()
    }

    #[test]
    fn filter_grooves_json_validates_and_never_aliases_missing_ids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("filter_grooves.json");
        FilterGrooveCatalog::save_file(&path, &synthetic_24_groove_bank()).unwrap();
        let catalog = FilterGrooveCatalog::load_file(&path).expect("load filter_grooves.json");
        assert_eq!(catalog.len(), 24);
        assert_eq!(catalog.source_path(), Some(path.as_path()));

        let mut seen_res = [false; 3]; // 8, 16, 32
        let mut has_smooth = false;
        let mut has_snappy = false;
        let mut has_odd_len = false;

        for (idx, preset) in catalog.grooves().iter().enumerate() {
            assert_eq!(usize::from(preset.id), idx);
            assert!(matches!(preset.resolution, 8 | 16 | 32));
            match preset.resolution {
                8 => seen_res[0] = true,
                16 => seen_res[1] = true,
                32 => seen_res[2] = true,
                _ => unreachable!(),
            }
            if preset.smooth_attack {
                has_smooth = true;
            } else {
                has_snappy = true;
            }
            if preset.length % 2 == 1 {
                has_odd_len = true;
            }
            assert!((1..=MAX_FILTER_ENV_STEPS as u8).contains(&preset.length));
            assert_eq!(preset.steps.len(), usize::from(preset.length));
            assert!(preset.steps.iter().any(|&v| v > 0));
            assert!(preset.steps.iter().all(|&v| v <= 127));
            let compiled = catalog.compiled(preset.id);
            assert_eq!(compiled.length, preset.length);
            assert_eq!(compiled.resolution, preset.resolution);
            assert_eq!(compiled.smooth_attack, preset.smooth_attack);
            assert_eq!(compiled.active_steps(), preset.steps.as_slice());
        }
        assert!(seen_res.iter().all(|&b| b), "must cover 8th, 16th, 32nd");
        assert!(has_smooth && has_snappy, "must cover smooth & snappy");
        assert!(has_odd_len, "must cover odd polymetric lengths");

        // Missing IDs (e.g. 24, 54, 127) must degrade cleanly to neutral (never alias onto slot 23!).
        assert!(!catalog.contains(24));
        assert!(!catalog.contains(54));
        assert_eq!(catalog.compiled(24), CompiledFilterPattern::neutral());
        assert_eq!(catalog.compiled(54), CompiledFilterPattern::neutral());
        assert_eq!(catalog.compiled(127), CompiledFilterPattern::neutral());
        assert_eq!(catalog.preset(54), FilterEnvPreset::neutral(54));
        assert_eq!(catalog.next_available_id(), Some(24));

        // Bank-aware stepping stays strictly inside loaded groove IDs (0..=23).
        assert_eq!(catalog.step_id(0, -1), 0);
        assert_eq!(catalog.step_id(0, 1), 1);
        assert_eq!(catalog.step_id(23, 1), 23);
        assert_eq!(catalog.step_id(20, 5), 23);
        assert_eq!(catalog.step_id(54, -1), 23);
        assert_eq!(catalog.step_id(54, 1), 23);
    }

    #[test]
    fn sparse_and_large_custom_banks_load_persist_and_step_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let user_root = dir.path().join("user");
        let fallback_root = dir.path().join("fallback");
        std::fs::create_dir_all(&user_root).unwrap();
        std::fs::create_dir_all(&fallback_root).unwrap();

        // Build a 60-slot custom bank (0..=54 + sparse slot 120) proving >55 slots work cleanly.
        let mut grooves: Vec<FilterEnvPreset> = (0u8..55)
            .map(|id| FilterEnvPreset {
                id,
                name: format!("{id:02} Custom Slot"),
                category: "External".into(),
                resolution: if id % 3 == 0 { 32 } else { 16 },
                length: 8,
                smooth_attack: id % 2 == 1,
                steps: vec![127, 0, 90, 0, 110, 0, 75, 0],
            })
            .collect();
        grooves.push(FilterEnvPreset {
            id: 120,
            name: "120 High Slot".into(),
            category: "Sparse".into(),
            resolution: 8,
            length: 4,
            smooth_attack: true,
            steps: vec![30, 80, 127, 60],
        });

        let user_path = user_root.join("filter_grooves.json");
        let saved = FilterGrooveCatalog::save_file(&user_path, &grooves).unwrap();
        assert_eq!(saved.len(), 56);
        assert_eq!(saved.next_available_id(), Some(55));
        assert_eq!(saved.compiled(54).length, 8);
        assert_eq!(saved.compiled(55), CompiledFilterPattern::neutral());
        assert_eq!(saved.compiled(119), CompiledFilterPattern::neutral());
        assert_eq!(saved.compiled(120).resolution, 8);
        assert_eq!(saved.compiled(120).active_steps(), &[30, 80, 127, 60]);

        // Sparse stepping jumps cleanly over empty gap 55..=119!
        assert_eq!(saved.step_id(54, 1), 120);
        assert_eq!(saved.step_id(120, -1), 54);
        assert_eq!(saved.step_id(80, 1), 120);
        assert_eq!(saved.step_id(80, -1), 54);

        // User root overrides fallback root cleanly via load_from_roots precedence.
        FilterGrooveCatalog::save_file(
            &fallback_root.join("filter_grooves.json"),
            &synthetic_24_groove_bank(),
        )
        .unwrap();
        let resolved = FilterGrooveCatalog::load_from_roots(&[user_root, fallback_root]);
        assert_eq!(resolved.len(), 56);
        assert_eq!(resolved.preset(54).name, "54 Custom Slot");
        assert_eq!(resolved.preset(120).name, "120 High Slot");

        // Duplicate IDs and out-of-range IDs (>= 128) are rejected cleanly.
        let mut dup = vec![FilterEnvPreset::neutral(3), FilterEnvPreset::neutral(3)];
        assert!(FilterGrooveCatalog::from_grooves(dup.clone()).is_err());
        dup.pop();
        let mut bad_id = FilterEnvPreset::neutral(128);
        assert!(bad_id.validate().is_err());
        bad_id.id = 127;
        assert!(bad_id.validate().is_ok());

        // upsert_groove replaces existing IDs and inserts new IDs sorted.
        upsert_groove(&mut grooves, FilterEnvPreset::neutral(55)).unwrap();
        assert_eq!(grooves.len(), 57);
        assert_eq!(next_available_id(&grooves), Some(56));
    }

    #[test]
    fn all_grooves_round_trip_through_from_compiled_identically() {
        let catalog = FilterGrooveCatalog::from_grooves(synthetic_24_groove_bank()).unwrap();
        for groove in catalog.grooves() {
            let compiled = groove.compile();
            let rebuilt =
                FilterEnvPreset::from_compiled(groove.id, &groove.name, &groove.category, compiled)
                    .unwrap();
            assert_eq!(rebuilt, *groove);
        }
    }

    #[test]
    fn empty_steps_preset_compiles_to_neutral_without_panicking() {
        let empty = FilterEnvPreset {
            id: 7,
            name: "Empty".into(),
            category: "Custom".into(),
            resolution: 16,
            length: 4,
            smooth_attack: false,
            steps: Vec::new(),
        };
        assert_eq!(empty.compile(), CompiledFilterPattern::neutral());
    }

    #[test]
    fn compile_context_resolves_custom_filter_grooves_without_global_state() {
        use crate::eval::{compile_execution_plan_with_context, CompileContext};
        use crate::graph::Project;

        let custom = FilterGrooveCatalog::from_grooves(vec![FilterEnvPreset {
            id: 9,
            name: "Custom Sweep".into(),
            category: "Custom".into(),
            resolution: 16,
            length: 4,
            smooth_attack: true,
            steps: vec![10, 50, 90, 127],
        }])
        .unwrap();

        let proj = Project::new("Groove Context");
        let default_plan =
            compile_execution_plan_with_context(&proj, None, 48_000, &CompileContext::default())
                .unwrap();
        let ctx = CompileContext::with_filter_grooves(&custom);
        let custom_plan = compile_execution_plan_with_context(&proj, None, 48_000, &ctx).unwrap();

        assert_eq!(
            default_plan.score.mixer.filter_grooves.get(9).copied(),
            None
        );
        let resolved = custom_plan
            .score
            .mixer
            .filter_grooves
            .get(9)
            .copied()
            .expect("slot 9 populated from explicit CompileContext");
        assert_eq!(resolved.active_steps(), &[10, 50, 90, 127]);
        assert!(resolved.smooth_attack);
        assert_eq!(resolved.resolution, 16);
    }

    #[test]
    fn groove_bank_filename_patterns_discovery_and_notes_spec_conversion() {
        use crate::config::UserConfig;
        use crate::graph::{PitchSpec, TICKS_PER_STEP};
        use std::path::Path;

        for matching in [
            "filter_grooves.json",
            "presets/filter_grooves.json",
            "synth.grooves.json",
            "acid-pcf-grooves.json",
            "custom_grooves.json",
            "pack_filter_groove_v1.json",
        ] {
            assert!(
                is_filter_groove_bank_path(Path::new(matching)),
                "expected {matching} to match groove bank naming"
            );
        }
        for non_matching in ["lead_preset.json", "grooves.txt", "project.json"] {
            assert!(
                !is_filter_groove_bank_path(Path::new(non_matching)),
                "expected {non_matching} not to match groove bank naming"
            );
        }

        let roots = UserConfig::builtin_preset_roots();
        assert!(
            roots.iter().any(|p| p == Path::new("presets")),
            "builtin_preset_roots must include relative ./presets: {roots:?}"
        );

        let dir = tempfile::tempdir().unwrap();
        let bank = FilterGrooveFile {
            version: 1,
            grooves: vec![FilterEnvPreset {
                id: 5,
                name: "Syncopated Accent".into(),
                category: "Acid".into(),
                resolution: 16,
                length: 4,
                smooth_attack: false,
                steps: vec![80, 0, ACCENT_MIDI_THRESHOLD, 127],
            }],
        };
        let bank_path = dir.path().join("acid-pcf-grooves.json");
        std::fs::write(&bank_path, serde_json::to_vec_pretty(&bank).unwrap()).unwrap();

        let catalog = FilterGrooveCatalog::load_from_roots(&[dir.path().to_path_buf()]);
        let loaded = catalog
            .get(5)
            .expect("discovered groove 5 from *-grooves.json");
        assert_eq!(loaded.name, "Syncopated Accent");

        let spec = loaded.to_notes_spec();
        assert_eq!(spec.length_bars, 1);
        assert_eq!(spec.events.len(), 3);
        assert_eq!(spec.events[0].start_tick, 0);
        assert_eq!(spec.events[0].dur_tick, (TICKS_PER_STEP * 3) / 4);
        assert_eq!(spec.events[0].notes, vec![PitchSpec::Trigger]);
        assert!(
            spec.events[0].velocity < 0.85,
            "unaccented hit below threshold must stay below accent velocity: {}",
            spec.events[0].velocity
        );
        assert_eq!(spec.events[1].start_tick, 2 * TICKS_PER_STEP);
        assert!(
            spec.events[1].velocity > spec.events[0].velocity && spec.events[1].velocity >= 0.85,
            "hit at ACCENT_MIDI_THRESHOLD must map to accented velocity: {}",
            spec.events[1].velocity
        );
        assert_eq!(spec.events[2].start_tick, 3 * TICKS_PER_STEP);
        assert!((spec.events[2].velocity - 1.0).abs() < 1e-5);
    }
}
