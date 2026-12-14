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

use crate::material::{Id, Node, NodeBody, TransformOp, ValuePoint, ValueUnit};
use crate::params::ValueMode;
use anyhow::{ensure, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Maximum addressable groove bank slots (`0..=127`, aligned with 7-bit MIDI and
/// stable normalized `EffectParam::EnvPattern` modulation coordinates).
pub const FILTER_ENV_PATTERN_COUNT: usize = 128;
pub const MAX_FILTER_ENV_STEPS: usize = 64;
pub const MAX_FILTER_GROOVES_BYTES: u64 = 512 * 1024;
pub const DEFAULT_GROOVE_BANK_FILE: &str = "filter_grooves.json";
pub const CUSTOM_GROOVE_BANK_FILE: &str = "custom.grooves.json";
pub const MAX_GROOVE_BANK_PATH_LEN: usize = 512;

/// Explicit reference to a project's external filter groove bank file and content identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrooveBankRef {
    /// Portable relative locator (e.g. `presets/filter_grooves.json` or `presets/custom.grooves.json`).
    pub path: String,
    /// Deterministic 64-bit FNV-1a hex fingerprint of the bank's canonical groove definitions.
    pub fingerprint: String,
}

impl GrooveBankRef {
    pub fn validate(&self) -> Result<()> {
        let trimmed = self.path.trim();
        ensure!(
            !trimmed.is_empty() && trimmed.len() <= MAX_GROOVE_BANK_PATH_LEN,
            "Groove bank path must be 1..={MAX_GROOVE_BANK_PATH_LEN} bytes"
        );
        ensure!(
            !trimmed.chars().any(char::is_control),
            "Groove bank path must not contain control characters"
        );
        let p = Path::new(trimmed);
        ensure!(
            !p.is_absolute() && !trimmed.starts_with('/') && !trimmed.starts_with('\\'),
            "Groove bank path must be relative, got '{trimmed}'"
        );
        let fp = self.fingerprint.as_bytes();
        ensure!(
            fp.len() == 16 && fp.iter().all(|b| b.is_ascii_hexdigit()),
            "Groove bank fingerprint must be 16 hex characters, got '{}'",
            self.fingerprint
        );
        Ok(())
    }
}

/// Whether a JSON path follows a recognizable Filter Groove Bank naming convention
/// (`filter_grooves.json`, `*.grooves.json`, or `*filter_groove*.json`).
pub fn is_filter_groove_bank_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower == DEFAULT_GROOVE_BANK_FILE
        || lower.ends_with(".grooves.json")
        || (lower.ends_with(".json") && lower.contains("filter_groove"))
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
#[derive(Clone, Debug, PartialEq, Eq)]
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
        crate::params::validate_entity_name(&self.name, 80, &format!("Filter groove {}", self.id))?;
        crate::params::validate_entity_name(
            &self.category,
            40,
            &format!("Filter groove {} category", self.id),
        )?;
        Ok(())
    }

    pub fn compile(&self) -> CompiledFilterPattern {
        if self.steps.is_empty() {
            let mut out = CompiledFilterPattern::neutral();
            out.resolution = match self.resolution {
                8 | 16 | 32 => self.resolution,
                _ => 16,
            };
            out.smooth_attack = self.smooth_attack;
            return out;
        }
        let mut steps = [0u8; MAX_FILTER_ENV_STEPS];
        let len = usize::from(self.length)
            .min(self.steps.len())
            .clamp(1, MAX_FILTER_ENV_STEPS);
        for (dst, &src) in steps[..len].iter_mut().zip(&self.steps[..len]) {
            *dst = src.min(127);
        }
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

    /// Convert this groove's step contour into an editable literal Cadence `Values(Normalized)`
    /// node (`Ramp` when `smooth_attack` is true, `Hold` when snappy).
    pub fn to_node(&self, id: Id) -> Node {
        let (len, points) = if self.steps.is_empty() {
            (
                1usize,
                vec![ValuePoint {
                    step: 0,
                    value: 1.0,
                }],
            )
        } else {
            let len = usize::from(self.length)
                .min(self.steps.len())
                .clamp(1, MAX_FILTER_ENV_STEPS);
            let points = self.steps[..len]
                .iter()
                .enumerate()
                .map(|(step, &vel)| ValuePoint {
                    step: step as u32,
                    value: f32::from(vel.min(127)) / 127.0,
                })
                .collect();
            (len, points)
        };
        let name = strip_groove_id_prefix(&self.name).to_string();
        Node::named(
            id,
            if name.is_empty() {
                format!("Groove {:02}", self.id)
            } else {
                name
            },
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: len as u32,
                mode: if self.smooth_attack {
                    ValueMode::Ramp
                } else {
                    ValueMode::Hold
                },
                points,
            },
        )
    }

    /// Convert this groove into project node(s) that preserve exact timing & step values
    /// across `compile_filter_node` for ALL resolutions (`8`, `16`, and `32`):
    /// - `16th`: 1 editable literal `Values(Normalized)` node (`base_id`).
    /// - `8th` / `32nd`: editable literal `Values(Normalized)` (`base_id`) + `TimeScale` wrapper
    ///   (`1/2` for 8th, `2/1` for 32nd) at `wrapper_id`.
    ///
    /// Returns `(nodes_to_add, bound_node_id)`.
    pub fn to_project_nodes(
        &self,
        base_id: Id,
        wrapper_id: Id,
        base_name: String,
        wrapper_name: Option<String>,
    ) -> (Vec<Node>, Id) {
        let mut base = self.to_node(base_id);
        base.name = Some(base_name.clone());
        match self.resolution {
            8 | 32 => {
                let (num, den, suffix) = if self.resolution == 32 {
                    (2, 1, "1/32")
                } else {
                    (1, 2, "1/8")
                };
                let wrap_name = wrapper_name.unwrap_or_else(|| format!("{base_name} {suffix}"));
                let wrapper = Node::named(
                    wrapper_id,
                    wrap_name,
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num, den },
                        bypassed: false,
                        main: base_id,
                        side: Vec::new(),
                    },
                );
                (vec![base, wrapper], wrapper_id)
            }
            _ => (vec![base], base_id),
        }
    }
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
    warnings: Vec<String>,
}

impl Default for FilterGrooveCatalog {
    fn default() -> Self {
        Self::empty()
    }
}

impl FilterGrooveCatalog {
    /// Search in priority order, keeping errors from earlier roots available
    /// even when a later source can supply a usable bank.
    pub fn discover_with(
        roots: &[PathBuf],
        mut read: impl FnMut(&Path) -> Option<Result<Self>>,
        fallback: impl FnOnce() -> Self,
    ) -> Self {
        let mut warnings = Vec::new();
        for root in roots {
            let candidate = root.join(DEFAULT_GROOVE_BANK_FILE);
            match read(&candidate) {
                Some(Ok(catalog)) => return catalog.with_warnings(warnings),
                Some(Err(error)) => warnings.push(format!("{}: {error:#}", candidate.display())),
                None => {}
            }
        }
        let mut catalog = fallback();
        warnings.append(&mut catalog.warnings);
        catalog.with_warnings(warnings)
    }

    /// Resolve a project's explicit [`GrooveBankRef`] first (verifying its content fingerprint
    /// and surfacing explicit warnings on drift or absence), falling back to root discovery.
    pub fn discover_for_project(
        bank_ref: Option<&GrooveBankRef>,
        asset_base: &Path,
        roots: &[PathBuf],
        mut read: impl FnMut(&Path) -> Option<Result<Self>>,
        fallback: impl FnOnce() -> Self,
    ) -> Self {
        let mut warnings = Vec::new();
        if let Some(reference) = bank_ref {
            let mut candidates = Vec::with_capacity(roots.len() + 1);
            let rel = Path::new(&reference.path);
            candidates.push(asset_base.join(rel));
            for root in roots {
                let candidate = root.join(rel);
                if !candidates.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
            let mut saw_error = false;
            for candidate in &candidates {
                match read(candidate) {
                    Some(Ok(mut catalog)) => {
                        let actual = catalog.fingerprint();
                        if actual != reference.fingerprint {
                            warnings.push(format!(
                                "Project groove bank '{}' changed since save (expected {}, found {})",
                                reference.path, reference.fingerprint, actual
                            ));
                        }
                        warnings.append(&mut catalog.warnings);
                        return catalog.with_warnings(warnings);
                    }
                    Some(Err(error)) => {
                        saw_error = true;
                        warnings.push(format!("{}: {error:#}", candidate.display()));
                    }
                    None => {}
                }
            }
            if !saw_error {
                warnings.push(format!(
                    "Project groove bank '{}' was not found",
                    reference.path
                ));
            }
        }
        let mut catalog = Self::discover_with(roots, read, fallback);
        warnings.append(&mut catalog.warnings);
        catalog.with_warnings(warnings)
    }

    /// Deterministic 64-bit FNV-1a hex fingerprint of this bank's canonical sorted grooves.
    pub fn fingerprint(&self) -> String {
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash = OFFSET;
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(PRIME);
            }
        };
        mix(&(self.grooves.len() as u64).to_le_bytes());
        for g in &self.grooves {
            mix(&[g.id, g.resolution, u8::from(g.smooth_attack)]);
            mix(&(g.name.len() as u32).to_le_bytes());
            mix(g.name.as_bytes());
            mix(&(g.category.len() as u32).to_le_bytes());
            mix(g.category.as_bytes());
            mix(&(g.steps.len() as u32).to_le_bytes());
            mix(&g.steps);
        }
        format!("{hash:016x}")
    }

    /// Extract sorted unique groove definitions matching `slots` from this bank.
    pub fn referenced_grooves(&self, slots: impl IntoIterator<Item = u8>) -> Vec<FilterEnvPreset> {
        let mut ids: Vec<u8> = slots.into_iter().collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .filter_map(|id| self.get(id).cloned())
            .collect()
    }

    /// Empty catalog: every lookup returns [`CompiledFilterPattern::neutral`].
    pub fn empty() -> Self {
        Self {
            grooves: Vec::new(),
            slot_to_index: [None; FILTER_ENV_PATTERN_COUNT],
            compiled: Arc::from([]),
            source_path: None,
            warnings: Vec::new(),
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
            warnings: Vec::new(),
        })
    }

    /// Diagnostics recorded for corrupt or unreadable `filter_grooves.json` files skipped during discovery.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn with_source_path(mut self, path: PathBuf) -> Self {
        self.source_path = Some(path);
        self
    }

    pub fn with_warnings(mut self, warnings: Vec<String>) -> Self {
        self.warnings = warnings;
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

    /// Empty compiled groove bank when compiling without an external groove catalog.
    pub fn empty_compiled() -> Arc<[CompiledFilterPattern]> {
        Arc::from([])
    }

    /// Step a raw groove slot index (`0..=127`) by `delta` when no catalog is loaded.
    #[inline]
    pub fn step_slot_id(current_id: u8, delta: isize) -> u8 {
        let max = (FILTER_ENV_PATTERN_COUNT - 1) as isize;
        (isize::from(current_id) + delta).clamp(0, max) as u8
    }

    /// Step from `current_id` by `delta` strictly across the catalog's loaded groove IDs
    /// (clamped to first/last loaded groove; falls back to `0..=127` when catalog is empty).
    pub fn step_id(&self, current_id: u8, delta: isize) -> u8 {
        if self.grooves.is_empty() {
            return Self::step_slot_id(current_id, delta);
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledFilterPattern {
    /// Steps per 4/4 bar (`8`, `16`, or `32`).
    pub resolution: u8,
    /// Active step count (`1..=64`).
    pub length: u8,
    /// Smooth sweep slew vs. snappy trigger attack.
    pub smooth_attack: bool,
    /// Velocity slots (`0` = rest/decay, `1..=127` = trigger level).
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

    /// Resolve a groove (`0..=127`) from an explicit compiled groove bank slice,
    /// falling back gracefully to [`Self::neutral`] when absent.
    pub fn from_bank(bank: &[CompiledFilterPattern], id: u8) -> Self {
        bank.get(usize::from(id))
            .copied()
            .unwrap_or_else(Self::neutral)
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

    /// Active slice of step velocities (`len == self.length`).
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
        let pos = if song_step_16th.is_finite() {
            song_step_16th.max(0.0)
        } else {
            0.0
        };
        let pat_pos = (pos * self.steps_per_sixteenth()).floor() as u64;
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
    fn empty_catalog_falls_back_gracefully_to_neutral_pulse() {
        let catalog = FilterGrooveCatalog::empty();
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

    #[test]
    fn sparse_and_large_custom_banks_validate_and_step_cleanly() {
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

        let saved = FilterGrooveCatalog::from_grooves(grooves.clone()).unwrap();
        assert_eq!(saved.len(), 56);
        assert_eq!(saved.next_available_id(), Some(55));
        assert_eq!(saved.compiled(54).length, 8);
        assert_eq!(saved.compiled(55), CompiledFilterPattern::neutral());
        assert_eq!(saved.compiled(119), CompiledFilterPattern::neutral());
        assert_eq!(saved.compiled(120).resolution, 8);
        assert_eq!(saved.compiled(120).active_steps(), &[30, 80, 127, 60]);

        // Sparse stepping jumps cleanly over empty gap 55..=119.
        assert_eq!(saved.step_id(54, 1), 120);
        assert_eq!(saved.step_id(120, -1), 54);
        assert_eq!(saved.step_id(80, 1), 120);
        assert_eq!(saved.step_id(80, -1), 54);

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
    fn empty_steps_and_high_velocities_compile_and_convert_to_node_safely() {
        let empty = FilterEnvPreset {
            id: 3,
            name: "Empty".into(),
            category: "Test".into(),
            resolution: 16,
            length: 4,
            smooth_attack: false,
            steps: Vec::new(),
        };
        assert_eq!(empty.compile(), CompiledFilterPattern::neutral());
        let node = empty.to_node(42);
        let NodeBody::Values { period, points, .. } = node.body else {
            panic!("expected Values node");
        };
        assert_eq!(period, 1);
        assert_eq!(points.len(), 1);

        let loud = FilterEnvPreset {
            id: 4,
            name: "Loud".into(),
            category: "Test".into(),
            resolution: 16,
            length: 2,
            smooth_attack: true,
            steps: vec![255, 200],
        };
        let compiled = loud.compile();
        assert_eq!(compiled.steps[0], 127);
        assert_eq!(compiled.steps[1], 127);
        let NodeBody::Values { points, .. } = loud.to_node(43).body else {
            panic!("expected Values node");
        };
        assert!((points[0].value - 1.0).abs() < 1e-6);
        assert!((points[1].value - 1.0).abs() < 1e-6);
    }
}
