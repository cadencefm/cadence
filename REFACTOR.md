# Subsystem Ownership Closure Plan

**Feature freeze in effect.** Limit work to correctness, compile-time encapsulation, single-source consolidation, and verification. Hold feature additions, interaction redesigns, cosmetic work, and release preparation until the open closures below are retired. A missing or inaccurate command hint is a correctness defect.

[`ARCHITECTURE.md`](ARCHITECTURE.md) and [`docs/spec/`](docs/spec/lenses-and-interaction.md) hold durable target contracts. [GitHub Issues](https://github.com/cadencefm/cadence/issues) tracks public product work and defects. This file tracks only active structural closures, their compile-time invariants, remaining verification risks, and retirement criteria. Delete this file and the temporary freeze bullet in [`AGENTS.md`](AGENTS.md) once all closures are signed off.

---

## Closed Architectural Spines

- [x] **Capability-scoped `App` facade & wire isolation** (`crates/app/src/ops.rs`, `crates/app/src/controller/dispatch/app.rs`, `src/host/protocol/wire.rs`): `App` exposes domain-scoped entry points (`view`, `live`, `author`, `hardware`, `session`, `pointer_*`, `key`, `studio`, `browser`, `open_menu`). Omnibus `Action`, `App::apply`, and internal RPC dispatch do not exist; wire JSON decoding lives solely in `src/host/protocol/wire.rs`.
- [x] **Least-privilege editor & pointer boundaries** (`crates/app/src/controller/editor/`, `crates/gui/src/pointer/`): Editor handlers emit narrow domain outcome enums (`ConfirmOutcome`, `FileHubOutcome`, `PickerOutcome`, `BrowserOutcome`, `SoundOutcome`, `SampleOutcome`, `ScoreOutcome`, `MixerOutcome`, `RadialOutcome`, `KeyOutcome`) instead of a universal reply channel. GUI drag drivers (`crates/gui/src/pointer/motion/*.rs`) are pure and never borrow `&mut App`.
- [x] **Single authoritative parameter precedence resolver** (`crates/core/src/material/eval.rs`, `crates/core/src/material/compile.rs`, `crates/app/src/view/live_params.rs`): One `Project::resolve_dynamic_param_at` / `Project::resolve_param_with` ladder (`OutGainMode`, `ParamTime`) serves evaluation, compilation, and live UI readouts.
- [x] **MIDI channel & user-vs-profile routing precedence** (`crates/core/src/midi_map.rs`, `crates/app/src/controller/hardware/midi/mod.rs`, `crates/app/src/controller/hardware/preferences/store.rs`): `MidiSource::overlaps` and `Surface::routes` give user mappings priority over profile defaults and exact-channel mappings priority over omni defaults, preventing learned CC overlaps from double-dispatching.
- [x] **Explicit non-toggle palette & transport radial actions** (`crates/app/src/commands/available.rs`, `crates/app/src/controller/editor/radial/leaders.rs`): Frozen labels (`Stop Preview`, `Pause Playback`, `Play Song`, `Arm/Disarm Take`, `Enter/Leave Jam`) bind explicit idempotent commands (`StudioCommand::SetPlayback`, `StudioCommand::EnterJam`, `TransportCommand::SetTakeArmed`) so state changes while a menu is open cannot invert intent.
- [x] **Projected confirmation & File Hub buttons and shortcut hints** (`crates/app/src/confirmation.rs`, `crates/app/src/controller/editor/file_hub/mod.rs`, `crates/app/src/commands/hints.rs`, `crates/gui/src/overlays/authoring.rs`, `crates/gui/src/overlays/file_hub.rs`): `Choices::button_views` and `file_hub::action_views` project ordered buttons, keycap shortcuts from `CONFIRM_BINDINGS` / `CommandView::hints`, and index-matched activation into `OverlayView::Confirm` and `FileHubView`.
- [x] **Compile-time clip, color, font-token, and engine RT panic locks** (`Cargo.toml`, `crates/engine/src/lib.rs`, `crates/gui/src/display.rs`, `crates/gui/src/theme.rs`): `DisplayList::push_clip`/`pop_clip` are private behind `with_clip`, `Color` fields and `rgb`/`hex` constructors are private to `theme.rs`, all `FontTokens` arithmetic is removed, `[workspace.lints]` is inherited crate-wide, and `cadence-engine` denies non-test `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, and `unreachable`.
- [x] **Single-source overlay hints, bindings parity & projected Jam HUD** (`crates/app/src/commands/`, `crates/app/src/state/settings.rs`, `crates/app/src/controller/editor/file_hub/`, `crates/app/src/view/`, `crates/gui/src/overlays/`): Every overlay sheet projects `CommandView::hints()` and renders through one shared `sheet::draw_footer_hints` helper with zero hardcoded key strings; `ExportRow` is exhaustively typed (blocking `e` on `RenderNow`); Preset Browser and Audition Picker accept lowercase `a`; property sheet hints and literal `/` follow `DraftField::searchable()`; `Settings` `DirEntry` activation edits directory paths inline (`DirectoryEdit::Replace`); and `JamHudView` projects `JamKeyView`/`JamLaneView` directly from `input::NOTE_KEYS` / `midi_note`.
- [x] **GUI text-fit, zoom monotonicity, velocity stems & live synthetic double-click snapshot** (`crates/gui/src/decks/pattern.rs`, `crates/gui/src/decks/effect/`, `crates/gui/src/decks/vis.rs`, `crates/gui/src/widgets/radial_halo.rs`, `crates/gui/src/pointer/mod.rs`, `crates/gui/src/lib.rs`, `src/host/gui.rs`, `src/host/protocol/mod.rs`): `PianoRollPitchLayout::new` scales monotonically across zoom without the `vz ≈ 1.0` discontinuity; subdivided velocity stems group equal-offset chords and target the focused voice; Compressor/Limiter GR headers measure actual text width and color the dB readout; radial petals preserve legible action labels alongside badges; and `apply_synthetic_gesture` / `FrameCapture::apply_pointer_gesture` require `&AudioSnapshot` explicitly with one unified `DoubleClick` `same_sheet` guard (deleting the duplicate split in `src/host/gui.rs`).
- [x] **Canonical core DAG walker, sheet occlusion, trace/clock parity & fixed-capacity RT retirement** (`crates/core/src/material/`, `crates/core/src/arrangement_view.rs`, `crates/core/src/playback/`, `crates/app/src/controls.rs`, `crates/app/src/view/live_params.rs`, `crates/engine/src/mix_engine.rs`, `crates/engine/src/audio/`): One scope-aware `Project::visit_note_dag_in` + `Project::lane_root_nodes` replaces 7 parallel DAG walkers across `core` and `app`; `check_control_warnings` validates mutually-exclusive `Every`/`Concat` branches independently; `sheets.rs` shares `lane_sheet_layers` and matches `(silence_id, silence_instance)` within `[0, song_steps)`; `eval.rs` and `live.rs` delegate to `placement_step_source` without carrying over feel across occluded steps; `inspect_event`, `ClockMap::visit`, and `trace_source_tree` agree on section key/harmony, `Placement.context` pickups, `Swing`/`Ratchet` carry-over, and `(effective_id, at)` multi-clock parents; and `RetiredEffectSink` enforces statically bounded zero-alloc, zero-drop RT effect eviction.
- [x] **Explicit filter groove bank identity & offline portability ([#92](https://github.com/cadencefm/cadence/issues/92))** (`crates/core/src/filter_patterns.rs`, `crates/core/src/mixer/`, `crates/core/src/assets/bundle.rs`, `crates/core/src/take.rs`, `crates/formats/src/`, `crates/app/src/`, `src/host/`): `Project.groove_bank` (`GrooveBankRef` relative path + FNV-1a fingerprint) anchors active project groove banks across reopen and warns explicitly on content drift or absence; `PortableBundle` embeds `presets/filter_grooves.json` and `TakeHeader.filter_grooves` snapshots the active bank for deterministic offline renders and take replay; and all bank-less silent fallback methods on `EffectParam`, `EffectDevice`, `MixerParamTarget`, and `CompiledMixerTarget` are removed so callers pass `&FilterGrooveCatalog` explicitly.
- [x] **Atomic TOCTOU replacement authority & case-insensitive alias hardening ([#83](https://github.com/cadencefm/cadence/issues/83), [#88](https://github.com/cadencefm/cadence/issues/88))** (`crates/core/src/store.rs`, `crates/formats/src/bundle.rs`, `crates/engine/src/audio/render.rs`, `crates/app/src/host_io.rs`, `crates/app/src/confirmation.rs`, `crates/app/src/controller/dispatch/playback/`): `WriteMode::ReplaceMatching(FileIdentity)` enforces locked identity/content verification and symlink-leaf refusal at the storage boundary across project saves (`SaveRequest::Current` + confirm-replace), preset/MIDI profile replacements, groove bank exports, RIFF sample metadata writebacks (plus PCM frame/rate verification), and explicit WAV exports; `App::save_bundle` and `write_sample_metadata` route through `resolve_output_path`; `bundle.rs` syncs nested `samples/` and `presets/` directories; and `HostIo::{paths_equivalent, path_within}` protect case-insensitive aliases (`CONFIG.JSON`, `SONG.JSON`, `<bundled>/PRESETS/...`) even for non-existent components.
- [x] **Host wire float decimal parity & durable state purity ([#90](https://github.com/cadencefm/cadence/issues/90))** (`src/host/protocol/state_json.rs`, `src/host/protocol/listen.rs`, `src/host/script.rs`, `crates/app/src/controller/dispatch/playback/document/persistence.rs`, `crates/app/src/controller/editor/workspace/score.rs`): Single `state_json::to_canonical_value` helper encodes DTOs through UTF-8 JSON bytes so `f32` values preserve `ryu` shortest decimals identically to disk JSON; durable wire/script `ready`, `sample_issues`, `required_sample_issues`, and `selection.event` derive strictly from `DurableDocument` (isolating active browser preview trials); and `script.rs` supports opt-in `{"approx": ..., "eps": ...}` assertions while keeping plain numbers strictly exact.
- [x] **Two-phase plan-then-commit transactions, multi-edit `from_here` & paired control parity** (`crates/app/src/param_ops.rs`, `crates/app/src/controller/dispatch/`): Authoring planners read `authored_project()` before any preview suspension, and preview suspension/restoration lives strictly at the commit boundary (`App::publish`, non-empty `change_history`, `browse_samples`, and `SavePlan::Write`), preserving active preset/groove previews across `Copy`, `Change::Live` rides, non-bypassable `BypassTarget` mute fallback (deleting duplicate `App::execute_toggle_bypass`), `SaveFilterGroove` outside `GrooveBrowser`, empty undo/redo, and background kept-passage growth (`GrowingKeeps::plan` defers during active trials). `rewrite_edits_from_here` supports multi-edit node batches and only disarms `from_here` when a rewrite executes; `CoalesceKey::remap_material` redirects `ParamPair` and `PointerParamPairDrag`; `Parameters::pair` enforces `param_is_disabled_in_ui` and preserves companion edits against live rides; MIDI CC recording routes direct edits through `param_edits`; `submit_sheet` ends auditions non-fallibly without clobbering status; `WriteAndCue` preserves creation status; and `OwnSectionBlock`, `DuplicatePlacement`, and `DragOutcome::MacroPosition` no longer mutate selection before commit.
- [x] **Narrow `Hardware` MIDI/recording outcomes & `Playback` asset/rack helpers** (`crates/app/src/controller/hardware/`, `crates/app/src/controller/dispatch/playback/owner.rs`, `crates/app/src/controller/dispatch/app.rs`): `Hardware` owns MIDI routing/pickup/learn/unlearn (`MidiInputOutcome`/`MidiStep`/`MidiLearnOutcome`/`MidiUnlearnOutcome`, computing pickup strictly against `authored_project()`) and audio recording lifecycle (`RecordingOutcome`), with internal helpers made private to `Hardware`; `Playback` owns sample sync/readiness and rack/zone/preset planners; and `App`'s 20 capability entry points share one `run_session` viewport-sync helper.
- [x] **Pure GUI click submodules & per-deck `Geometry` consolidation** (`crates/gui/src/pointer/click.rs`, `crates/gui/src/pointer/click/*.rs`, `crates/gui/src/chrome.rs`, `crates/gui/src/decks/{mixer.rs,cable_graph.rs,midi.rs}`, `crates/gui/src/overlays/{mod.rs,help.rs}`): All 6 `pointer/click/*.rs` submodules are pure emitters (`ClickStep`) with zero `cadence_app::App` imports or mutable session handles, dispatched solely in `click.rs`; `draw_mixer` computes `MixerGeometry` once via shared `chrome::deck_frame_inner_rect_scaled` and drives every strip paint/hit rect through `StripGeometry`; `cable_graph.rs` and `midi.rs` move min-size guards into scaled design space inside `with_lens_geometry` via `CableGraphGeometry` and `DevicesDeckGeometry`; `midi.rs` unifies 4×2 tile grids (`Grid4x2Geometry`), glass inspector shells (`InspectorShellGeometry`), and wrapped alert/note boxes (`AlertBoxGeometry` backed by `overlays::wrap_text_bounded`).

---

## Open Subsystem Closures

### 1. App Session & Dispatch Decomposition (`crates/app/src/controller/dispatch/`)
- **Owner:** `App` facade (`dispatch/app.rs`), `Playback` (`dispatch/playback/owner.rs`), `Editor` (`editor/owner.rs`), `Hardware` (`hardware/owner.rs`).
- **Remaining invariant work:** Decompose mixed-ownership hubs (`value_editor.rs` reading `authored_project()` and delegating rename validation to `Document`, splitting score/section/lane/placement planners out of `dispatch/material.rs` into `dispatch/score/`, and moving domain-specific picker builders out of generic `picker.rs` to their owning editor modules).
- **Verification:** `ValueInput` stacked over `PresetBrowser` commits against `authored_project()` and restores preview feedback on error.

### 2. Bindings, Hints & Focus Targeting (`crates/app/src/commands/`, `crates/app/src/controller/editor/input/`, `crates/gui/src/overlays/`)
- **Owner:** `CommandView` / `ShortcutIndex` / `Bindings` (`commands/`), `Input` (`editor/input/`), `Workspace` (`editor/workspace/`).
- **Related issue:** [#58](https://github.com/cadencefm/cadence/issues/58)
- **Remaining invariant work:**
  - Complete the focus-vs-pointer target matrix across stationary hover, moving hover, same-kind pinned/following tiles, positioned radials after layout changes, and key-up identity across modifier changes (`crates/gui/src/keys.rs` vs `editor/input/route.rs`).
- **Verification:** Invoke every displayed hint in its claimed context across keyboard, pointer, palette, and radial; verify stale/removed targets cancel without redirecting to a sibling.

### 3. Durable Persistence, Save Authority & Asset Publication (`crates/app/src/controller/dispatch/playback/document/`, `crates/formats/`, `crates/core/src/store.rs`, `src/host/recovery.rs`)
- **Owner:** `Document` (`document/persistence.rs`), `AssetCatalogs` (`playback/assets/`), `store` (`crates/core/src/store.rs`), `RecoverySync` (`src/host/recovery.rs`).
- **Remaining invariant work:**
  - Verify recovery, bundle publication, and stem/WAV export on abrupt exit, vanishing source media mid-copy, unsupported/non-syncing filesystems, and disabled optional formats (`--no-default-features`).
  - Verify real platform native file-chooser cancellation and window-close flows on macOS/Linux/Windows.
- **Verification:** Disk-level integration tests and live host checks covering competing files, rejected replacements, relocation with explicit-only roots, and byte-identical offline renders.

### 4. Recording, Capture & Physical Hardware Verification (`crates/app/src/controller/hardware/`, `crates/engine/src/audio/capture.rs`, `crates/engine/src/midi/`, `src/host/recording.rs`)
- **Owner:** `CaptureSession` (`hardware/capture_session/`), `HostRecorder` (`src/host/recording.rs`), engine audio/MIDI capture (`crates/engine/src/audio/capture.rs`, `crates/engine/src/midi/`).
- **Related issues:** [#84](https://github.com/cadencefm/cadence/issues/84), [#85](https://github.com/cadencefm/cadence/issues/85), [#86](https://github.com/cadencefm/cadence/issues/86)
- **Remaining invariant work:**
  - Verify physical audio loopback latency compensation (`CaptureClock` vs measured impulse), hot-unplug/device change during pre-roll, punch-in, and compensation tail, and re-arm after reconnect.
  - Verify physical MIDI controller (`MiniLab` / `cadence-midi`) end-to-end: relative neutral CC28, learned CC107 shadowing profile defaults on the learned channel while leaving other channels intact, pickup, remembered loops, simultaneous controllers, and held-note release on disconnect.
  - Verify long error paths in recording recovery notices remain inspectable without footer truncation at narrow widths and `150%` scale.
- **Verification:** Automated engine/host capture tests plus documented physical loopback and hardware MIDI controller smoke checks.

### 5. Core Graph Evaluation, Timing & Domain Invariants (`crates/core/src/`)
- **Owner:** Material graph (`material/`), playback clocks (`playback/`, `live.rs`, `timeline.rs`), DSP (`dsp/`), rack & mixer (`rack/`, `mixer/`).
- **Remaining invariant work:**
  - Tighten parse-don't-validate privacy on core domain structs (`RackZone`, `RackPatch`, `Rack`, `OutStrip`, `Key`, `NoteEvent`).
  - Complete per-processor DSP audit (finite output, reset state, extreme sample rates, deterministic seeds, float headroom) and bounded sample-library growth.
- **Verification:** `cargo test --workspace` and `cargo test --release --test audio_invariants`.

### 6. Engine Real-Time Safety & Offline Equivalence (`crates/engine/src/`)
- **Owner:** `AudioRuntime` / `MixerEngine` / `VoicePool` / `render` (`crates/engine/src/`).
- **Remaining invariant work:**
  - Verify voice lifecycle parity between scheduled events and live audition (stealing, retrigger, sustain, release, sampler loop bounds across rate changes) and live vs offline master/stem/bounce/take render equivalence.
- **Verification:** `cargo test -p cadence-engine --lib` (debug stack safety), RT allocation/drop tests, and `cargo test --release --test audio_invariants`.

### 7. GUI Geometry, Scaling, Tokens & Pointer Integrity (`crates/gui/src/`)
- **Owner:** `DisplayList` / `Theme` (`display.rs`, `theme.rs`), shared widgets (`widgets/`), lenses (`decks/`), pointer (`pointer/`).
- **Remaining invariant work:**
  - Verify native trackpad momentum crossing splitters and native window focus loss during active drags/text entry.
- **Verification:** Metal GPU visual inspection across `85%`, `100%`, and `150%` `ui_scale` in dark and light themes (`docs/spec/design-system.md`).

### 8. Host Adapters, Wire Parity & Public Assets (`src/host/`, `tools/`, `examples/`)
- **Owner:** Host session (`src/host/mod.rs`, `ctl.rs`, `mcp.rs`, `script.rs`, `protocol/`), factory tools (`tools/`).
- **Remaining invariant work:**
  - Macro-deduplicate `src/host/protocol/wire.rs` and eliminate `other => Err(...)` wildcards so every new `cadence-app` op requires an explicit wire decision at compile time.
  - Verify CLI config inheritance (`tests/integration/cli.rs`), report-write failure after successful WAV export, and `--no-default-features` minimal builds.
  - Audit factory recipes, example builders, and scripted `.keys.jsonl` inputs against current public command contracts.
- **Verification:** `cargo clippy --no-default-features --all-targets -- -D warnings`, CLI/ctl/MCP integration suites, and isolated example renders.

---

## Deferred Product & Design Work (Post-Freeze)

Track these separately from the freeze closures above; do not expand freeze scope for them:

- **Live projection & stable identity for open menus/fields** ([#66](https://github.com/cadencefm/cadence/issues/66)): Refresh open palette/picker rows in place by typed identity and cancel held gestures or value fields cleanly if their backing target disappears or changes semantics.
- **Audio as Material** ([#80](https://github.com/cadencefm/cadence/issues/80), [#81](https://github.com/cadencefm/cadence/issues/81)): First-class Audio material alongside Notes, Rhythm, and Values (comping alternate takes, interval reads, tempo-synced time-stretch/transpose, direct lane routing without requiring a sampler voice).
- **Toast & persistent fault notification system**: Reserve the footer for navigation, selection, and active prompts; project bounded, inspectable, severity-ordered notifications from `Feedback` for discrete outcomes and long-path/device faults without stealing focus.

---

## Retirement Criteria

Retire this file and remove the freeze clause in [`AGENTS.md`](AGENTS.md) before merging to `main` once:
1. All eight open closures above are verified or explicitly deferred into tracked GitHub Issues with maintainer sign-off.
2. All six verification gates in [`AGENTS.md`](AGENTS.md#4-verification-gates-before-completing-work) pass on the combined tree, including Metal visual inspection across supported scales and themes.
