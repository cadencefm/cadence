# cadence-formats

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to [crates/formats](../crates/formats/). Follow [protocols and persistence](../docs/spec/protocols.md). Keep serde at the edge. Construction returns validated domain values, warnings and errors without borrowing a running session.

## Native data and DTOs

Use one bounded decode and validation path for projects, configuration, profiles, presets, takes and groove banks. Trace each DTO through both directions, including nested IDs and overrides. Exercise non-finite, oversize, malformed and incomplete data. Verify flags and authored structure survive round trips without silent defaults.

- [ ] [`Cargo.toml`](../crates/formats/Cargo.toml)
- [ ] [`src/lib.rs`](../crates/formats/src/lib.rs)
- [ ] [`src/dto/config.rs`](../crates/formats/src/dto/config.rs)
- [ ] [`src/dto/inspect.rs`](../crates/formats/src/dto/inspect.rs)
- [ ] [`src/dto/mod.rs`](../crates/formats/src/dto/mod.rs)
- [ ] [`src/dto/project.rs`](../crates/formats/src/dto/project.rs)
- [ ] [`src/dto/rack.rs`](../crates/formats/src/dto/rack.rs)
- [ ] [`src/dto/take.rs`](../crates/formats/src/dto/take.rs)
- [ ] [`src/config.rs`](../crates/formats/src/config.rs)
- [ ] [`src/project.rs`](../crates/formats/src/project.rs)
- [ ] [`src/take.rs`](../crates/formats/src/take.rs)
- [ ] [`src/presets.rs`](../crates/formats/src/presets.rs)
- [ ] [`src/filter_grooves.rs`](../crates/formats/src/filter_grooves.rs)
- [ ] [`src/midi_profile.rs`](../crates/formats/src/midi_profile.rs)

## Assets and classification

The [bundle planner](../crates/core/src/assets/bundle.rs#L62) supplies one validated graph and unique media list to disk and virtual storage. [Disk publication](../crates/formats/src/bundle.rs#L36) uses the same [staged folder](../crates/core/src/store.rs#L358) as stems. The [failure and race cases](../crates/formats/tests/persistence_codecs.rs#L480) verify refusal of a nonempty or linked directory, a source vanishing mid-export, oversize input, retry and two writers. Verify behavior on filesystems that cannot rename over an empty folder. Review source replacement during copying and directory durability on power loss.


Rack and MIDI codecs accept explicit exclusive creation or authorized replacement. Verify closure across writer failures, including content modified after review and a library rescan following a successful save.
Content-based [metadata inspection](../crates/formats/src/preview.rs#L40) serves File Hub and [preset discovery](../crates/formats/src/presets.rs#L130). Verify deferred files past the listing budget, rejected formats and stale cached preset identity. Preserve relative paths, RIFF metadata, duplicate names, missing resources and relocation.

- [ ] [`src/bundle.rs`](../crates/formats/src/bundle.rs)
- [ ] [`src/preview.rs`](../crates/formats/src/preview.rs)
- [ ] [`src/resources.rs`](../crates/formats/src/resources.rs)
- [ ] [`src/samples.rs`](../crates/formats/src/samples.rs)

## External conversion

Feature-gated ReBirth parsing and calibration consume an explicit incoming asset context. Trace IFF and SMF bounds, imported pattern slots, effects, automation and gain trims. Compare CLI and in-session import under two different previous projects. Use synthetic fixtures with distinctive presets and grooves. Keep provenance and unresolved resources visible.

- [ ] [`src/rbs/automation.rs`](../crates/formats/src/rbs/automation.rs)
- [ ] [`src/rbs/calibration.rs`](../crates/formats/src/rbs/calibration.rs)
- [ ] [`src/rbs/controls.rs`](../crates/formats/src/rbs/controls.rs)
- [ ] [`src/rbs/convert.rs`](../crates/formats/src/rbs/convert.rs)
- [ ] [`src/rbs/mod.rs`](../crates/formats/src/rbs/mod.rs)
- [ ] [`src/rbs/model.rs`](../crates/formats/src/rbs/model.rs)
- [ ] [`src/rbs/parse_iff.rs`](../crates/formats/src/rbs/parse_iff.rs)
- [ ] [`src/rbs/parse_smf.rs`](../crates/formats/src/rbs/parse_smf.rs)
- [ ] [`src/rbs/patterns.rs`](../crates/formats/src/rbs/patterns.rs)
- [ ] [`src/rbs/sections.rs`](../crates/formats/src/rbs/sections.rs)
- [ ] [`src/rbs/tests.rs`](../crates/formats/src/rbs/tests.rs)

## Persistence evidence

Check identity, rejection, recovery and round trips through public codecs. Pair with actual host reads and writes, including failed and cancelled operations.

- [ ] [`tests/persistence_codecs.rs`](../crates/formats/tests/persistence_codecs.rs)
- [ ] [`tests/project_identity.rs`](../crates/formats/tests/project_identity.rs)
- [ ] [`tests/rack_mod_trigger.rs`](../crates/formats/tests/rack_mod_trigger.rs)
