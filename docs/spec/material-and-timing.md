# Material Graph, Typed Edits & Single-Clock Timing

This specification defines Cadence's authoritative domain schema (`Project`, `VERSION = 2`), retained node algebra, meter and bar mapping (`TimeSignature` & `BarMap`), atomic mutation invariants, single-clock timeline semantics, and flat executable score compilation (`ScoreWindow`). Every type, constant, and bound below is verified directly against `crates/core/src/`.

> **Related specifications:** [Arrangement Space](arrangement-space.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Decks & Interaction](decks-and-interaction.md) · [Protocols & Persistence](protocols.md) · [Design Decisions](../design-decisions.md)

---

## 1. Authoring Document Schema (`Project`, `VERSION = 2`)

Retained musical definitions — not flattened audio clips or compiled note lists — are Cadence's saved source of truth (`crates/core/src/material/types.rs`). The on-disk JSON document (`crates/core/src/material/codec.rs`) flattens `Project` alongside optional sibling `flags: LiveFlags` (omitted when empty), with `#[serde(deny_unknown_fields)]` enforced on every domain type and zero legacy converters.

```text
Document JSON
├── version: 2                         (material::VERSION = 2)
├── title: String                      (1..=120 printable chars)
├── bpm: f64                           (TEMPO_BPM = 20.0..=300.0)
├── time_signature: TimeSignature      (required { numerator, denominator }, <= MAX_STEPS_PER_BAR)
├── root_midi: u8                      (0..=127)
├── scale: Vec<i8>                     (1..=12 strictly ascending offsets in 0..=11, scale[0] == 0)
├── bars: usize                        (1..=MAX_BARS)
├── harmony?: Id                       (Values(Degrees) node followed by context, omitted when unset)
├── feel?: f32                         (SWING_AMOUNT = 0.0..=0.45, omitted when unset)
├── nodes: Vec<Node>                   (flat shared DAG: { id, name?: String, body: NodeBody })
├── instruments: Vec<InstrumentInstance> (each owns one unified `rack: RackPatch` + `channel`)
├── lanes: Vec<Lane>                   (owns `instrument`, `voice: VoiceSlots`, `launch`, `placements`)
├── sections: Vec<Section>             ({ id, name, length_steps, conductor, values, items })
├── instances: Vec<SectionInstance>    ({ id, section, start_step, conductor, values, overrides })
├── mixer: MixerGraph                  ({ master: MasterChannel, channels: Vec<Channel> })
├── ducks: Vec<Duck>                   (lane-triggered sidechain envelopes via `source_lane`)
├── modulations: Vec<Modulation>       ({ id, name, target: ParamAddress, node: Id })
├── macros?: Vec<MacroControl>         (up to 8 Project Macros `M1..M8`, omitted when empty)
├── timing?: LiveTiming                (launch/edit boundaries & late tolerance, omitted if default)
├── end: EndRule                       ("loop" | "stop" | "continue")
└── flags?: LiveFlags                  (live lane/channel mute & solo — saved, never undone)
```

### Unified Eurorack Modular Rack Hierarchy & Parameter Addressing

Every `InstrumentInstance { id, name, rack: RackPatch, channel }` uses one unified Eurorack modular instrument architecture (`Rack -> Zones -> Modules [Panel] + Patchbay`) defined in `crates/core/src/rack/`. Single-sound synths and samplers are 1-zone Racks; drum kits and multisamples are N-zone Racks with key/velocity splits and choke groups:

```text
RackPatch (bus gain_db/pan/tune_semitones/cutoff_hz/resonance + panel_pins: Vec<PanelPin>)
└── zones: Vec<RackZone> (1..=32; stable id, key/vel splits, choke_group, VoiceSettings)
    ├── modules: Vec<RackModule> (1..=24; 11 orthogonal ModuleKind variants, <= 4 Resonators, exactly 1 Out)
    └── cables: Vec<PatchCable>  (0..=64; OutPort::Out -> InPort::{In,Cv,PitchCv,FmIn,PwCv,TrigIn}, bipolar amount)
```

All `Edit::SetParam` actions, global `Modulation`s, `MacroBinding`s, section/instance pinned `values`, MIDI Learn, MIDI CC recording, and `PerformanceState.live_values` target one unified 12-variant `ParamAddress` (`crates/core/src/params.rs`, `crates/core/src/rack/params.rs`):

- **`InstrumentParam` (4 scopes):** `Rack { param: RackParam }`, `Zone { zone: u16, param: ZoneParam }`, `Module { zone: u16, module: u16, param: ModuleParam }`, and `Cable { zone: u16, cable: u16 }`.
- **All 12 `ParamAddress` variants & `AddressClass` (`Sound` / `Score` / `Structural`):**
  - **Sound (7):** `Rack`, `Zone`, `Module`, `Cable`, `Channel`, `Send`, `Effect` (`from_instrument()` / `as_instrument()` / `is_automatable()`; non-automatable `ZoneParam::{VoiceMode, Legato}` and `ModuleParam::{LoopMode, LoopXfade, OneShot}` classify as `AddressClass::Structural`).
  - **Score (4):** `Node { node, param: NodeParam }` (`Transpose`, `Velocity`, `SwingAmount`, `RatchetCount`, `ShiftSteps`, `ChanceProb`, `ArpRate`, `RangeLow`, `RangeHigh`, `DegreeOffset`, `NotesVel`, `NotesGate`), `Lane { lane, slot: VoiceSlotParam }` (`Transpose`, `Dynamics`, `Feel`), `Song { slot: ConductorSlotParam }` (`Tempo`, `Feel`), and `Section { section, slot: ConductorSlotParam }`.
  - **Macro (1):** `Macro { index }` — `Project::address_class` classifies a macro as `AddressClass::Score` if any binding targets a `Score` address, and `AddressClass::Sound` otherwise.
- **Interactive Rack path resolution (`InstrumentParam::parse_for_rack`):** Resolves `<zone>.<module>.<param>` (e.g. `z1.filter.cutoff`, `BD.body_vco.tune`), `<zone>.cable.<id>` / `<zone>.c<id>` (and `c<id>` / `cable.<id>` on 1-zone Racks), `rack.<param>` / `bus.<param>`, `<zone>.<zone_param>`, `<module>.<param>` (on 1-zone Racks), and unambiguous shorthand checking curated `panel_pins` first, then unique module parameters (disambiguating multiple `Env`s toward the primary audio-path lifetime envelope), then zone/rack parameters.
- **`TransformOp::Control` 4-tier deterministic resolution (`resolve_control_for_rack`):**
  1. Matching curated `panel_pins` label (case-insensitive, automatable only).
  2. Rack-level parameter name (`RackParam::parse`) or explicit unpinned cable ID (`cN` / `cableN`, reporting `ControlResolveError::Ambiguous` if multiple zones share that ID).
  3. Unique matching automatable `ModuleParam` across all zones and modules (`Ambiguous` if more than one matches).
  4. Qualified `ModuleName.param`, `ZoneName.cN` / `zN.cN`, `ZoneName.param` / `zN.param`, `rack.param` / `bus.param`, or `zN.ModuleName.param` (automatable only).
  `Project::check_control_warnings()` checks every reachable non-bypassed `TransformOp::Control` against its lane instrument and emits structured `ControlWarning` records tagged by `ControlWarningKind::{DuplicateTarget, ExceedsMaxLinks, Unresolved, Ambiguous}`.

### Live State Separation (`LiveFlags`)

`LiveFlags` (`muted_lanes`, `solo_lanes`, `muted_channels`, `solo_channels`, `master_muted`) persists alongside `Project` so workspaces reopen as left, while mutating `LiveFlags` never enters undo history and never increments the authored song revision. Unknown or deleted lane/channel IDs are rejected by `Project::validate_flags` and pruned on save via `Project::prune_flags`.

### Authoritative Workspace & Domain Bounds

| Constant | Value | Source | Meaning |
| --- | --- | --- | --- |
| `VERSION` | `2` | `material/types.rs` | Exact authoring schema version (zero legacy converters) |
| `MAX_STEPS_PER_BAR` | `64` | `music.rs` | Maximum 16th-note steps per bar for any valid `TimeSignature` |
| `MAX_BARS` | `2048` | `material/types.rs` | Maximum arrangement length (`MAX_BARS * MAX_STEPS_PER_BAR = 131_072` max step bound) |
| `MAX_NODES` | `4096` | `material/types.rs` | Maximum nodes in `Project.nodes` |
| `MAX_LITERAL_STEPS` | `1024` | `material/types.rs` | Maximum stored steps for `Notes`, `Rhythm`, `Euclidean`, `FreezeNode`, `preview_node` |
| `MAX_DEPTH` | `32` | `material/types.rs` | Maximum root-to-leaf DAG depth (enforced per path, memoized by `(Id, depth)`) |
| `MAX_INSTRUMENTS` | `16` | `material/types.rs` | Maximum instrument instances |
| `MAX_LANES` | `32` | `material/types.rs` | Maximum arrangement lanes |
| `MAX_LANE_LAUNCHABLES` / `MAX_LAUNCHABLES` | `32` / `512` | `material/types.rs` | Launchable slots per lane and total across all lanes |
| `MAX_PLACEMENTS` | `4096` | `material/types.rs` | Maximum total placements/items across Song, Section, and Instance sheets |
| `MAX_LINKS` | `16` | `material/types.rs` | Maximum unique resolved `TransformOp::Control` locks per note chain |
| `MAX_GLOBAL_MODULATIONS` | `256` | `material/types.rs` | Maximum global `Modulation` relationships |
| `MAX_SECTIONS` / `MAX_SECTION_INSTANCES` | `256` / `1024` | `material/types.rs` | Maximum `Section` definitions and `SectionInstance` placements |
| `MAX_TRANSACTION_EDITS` | `16_384` | `material/types.rs` | Maximum `Edit` operations per atomic transaction |
| `MAX_DERIVED_OFFSET` | `1_048_576` | `material/types.rs` | Maximum `\|offset_steps\|` on `Placement` or `Launchable` |
| `MAX_CHORD_TONES` | `5` | `music.rs` | Extra stacked voices per `NoteEvent` (up to 6 simultaneous notes) |
| `MIN_GATE_STEPS` / `MAX_GATE_STEPS` | `0.05` / `64.0` | `music.rs` | Note and chord-tone gate duration bounds in 16th-note steps |
| `MAX_RETRIGGER` | `8` | `music.rs` | Maximum sub-slot retriggers per `NoteEvent` (`1..=8`) |
| `MIN_DEGREE` / `MAX_DEGREE` | `-127` / `128` | `music.rs` | Scale degree bounds covering full MIDI `0..=127` in any scale |
| `MAX_ZONES` / `MAX_CHOKE_GROUPS` | `32` / `8` | `rack/types.rs` | Key/velocity zones and choke groups per `RackPatch` |
| `MAX_MODULES_PER_ZONE` / `MAX_RESONATORS_PER_ZONE` / `MAX_CABLES_PER_ZONE` | `24` / `4` / `64` | `rack/types.rs` | Modules, modal resonators, and patch cables per `RackZone` |
| `MAX_PANEL_PINS` | `16` | `rack/types.rs` | Curated Quick Panel performance pins (`PanelPin`) per `RackPatch` |
| `MAX_PROJECT_MACROS` / `MAX_MACRO_BINDINGS` | `8` / `16` | `macros.rs` | Project Macros `M1..M8` (`0..8`) and bindings per Macro (`MAX_MACRO_NAME_LEN = 32`) |
| `MAX_BOUNDARY_BARS` / `MAX_LATE_TOLERANCE` | `64` / `4` | `material/set.rs` | Maximum `Boundary::Bars` span and late-tolerance steps |
| `LIVE_RING_BARS` / `LIVE_RING_STEPS` | `64` / `1024` | `material/live.rs` | Sliding ring compilation window length |
| `MAX_PROJECT_BYTES` | `16 MiB` | `crates/app/src/lib.rs` | Bounded project JSON file size limit |

### Musical Primitives, Meter (`TimeSignature` & `BarMap`), Sheets & Context

**Note events (`music.rs`).** Each `NoteEvent` inside `NodeBody::Notes`, `NodeBody::Variation`, or `Placement.exceptions` encodes:

- `step: u32` (`0..length_steps` on `Notes`),
- `offset: f32` (finite fractional sub-step position in `[0.0, 1.0)`, omitted in JSON when `0.0`),
- `pitch: Pitch` (flat JSON: `degree` + optional `accidental`, OR `midi`; never both or neither),
- `velocity: f32` (`0.0..=1.0`, default `DEFAULT_VELOCITY = 0.8`),
- `gate: f32` (`MIN_GATE_STEPS..=MAX_GATE_STEPS` = `0.05..=64.0`, default `DEFAULT_GATE = 0.75`),
- `condition: StepCondition { turn, every }` (`1 <= turn <= every <= 16`, default `1:1` = `ALWAYS`, omitted when `ALWAYS`),
- `probability: f32` (`0.0..=1.0`, default `1.0`, omitted when `1.0`),
- `retrigger: u8` (`1..=MAX_RETRIGGER` = `1..=8`, default `1`, omitted when `1`), and
- `chord: Vec<ChordTone>` (up to `MAX_CHORD_TONES = 5`, each carrying its own `pitch`, `velocity`, and `gate`).

A `StepChange { step: u32, events: Vec<NoteEvent> }` replaces an entire step slot in a `Variation` or `Placement.exceptions`; empty `events` represents an explicit rest.

| `Pitch` | Flat JSON fields | Meaning |
| --- | --- | --- |
| `Degree { degree: i16, accidental: i8 }` (`-127..=128`, `-6..=6`) | `"degree": 3, "accidental": 0` (`accidental` optional) | Scale degree of the active key. Follows key, `Follow`, inherited harmony, `Transpose`, `RangeFold`, and voice `transpose`. |
| `Midi(u8)` (`0..=127`) | `"midi": 36` | Fixed MIDI note (e.g., drum kit pads). Never re-pitched by key, harmony, transpose, or range folding. |

`Pitch::midi(root_midi, scale)` (`music::pitch_midi`) is the single degree-to-MIDI resolver, where degree `1` is tonic (`root_midi + scale[0]`) and degree `0` is the scale tone immediately below tonic. All **13** built-in named scales live in one authoritative `music::NAMED_SCALES` table: `major`, `minor`, `dorian`, `phrygian`, `lydian`, `mixolydian`, `harmonic_minor`, `melodic_minor`, `major_pentatonic`, `pentatonic`, `blues`, `whole_tone`, and `chromatic`.

A Rack is a **kit** (`RackPatch::is_kit`) when it has multiple single-key pad zones (`low_midi == high_midi` on every zone) or carries a non-empty `kit_name` with a single zone; notes written for a kit default to `Pitch::Midi`.

**Meter & variable bar mapping (`TimeSignature` & `BarMap` in `music.rs`, `material/meter.rs`).**
- `TimeSignature { numerator: u8, denominator: u8 }` validates `denominator ∈ {2, 4, 8, 16}`, `1 <= numerator <= 32`, and `steps_per_bar() <= MAX_STEPS_PER_BAR` (`64`), with 14 built-in `TimeSignature::PRESETS` (`2/4`, `3/4`, `4/4`, `5/4`, `6/4`, `7/4`, `3/8`, `5/8`, `6/8`, `7/8`, `9/8`, `12/8`, `7/16`, `11/16`).
- **Compound `/8` beat grouping:** `is_compound()` is true when `denominator == 8 && numerator >= 6 && numerator % 3 == 0` (`6/8`, `9/8`, `12/8`, …), grouping beats by dotted quarter (`steps_per_beat() = 6`). Simple meters and odd `/8` meters (`3/8`, `5/8`, `7/8`) group beats by `16 / denominator` steps per beat (`2` for `/8`, `4` for `/4`, `8` for `/2`, `1` for `/16`).
- **`BarMap::for_project(project)`:** Uses zero-allocation `O(1)` `BarMap::Uniform(TimeSignature)` when no placed section/instance overrides `project.time_signature`. When any placed section or instance sets `ConductorSlots.time_signature` to a different meter, `BarMap::Variable { default, bars: Vec<BarSpan>, tail_start }` partitions `[0, ∞)` into exact contiguous `BarSpan { bar, start_step, length_steps, meter }` entries, truncating a preceding bar and starting a fresh downbeat on mid-bar meter transitions. `Project::arrangement_steps()` (`bar_map().bar_start(self.bars)`), canonical `BBB.B.S` readouts (`BarMap::format_pos`), bar/beat snapping, and live `Boundary::{Beat, Bar, Bars}` quantization all compose `BarMap`.

**Sheets (`crates/core/src/material/sheets.rs`).**
- `Project::sheets()` is the single resolver deciding which block (`Played { kind: PlayedKind::{Play, Silence}, from, until, sheet: Sheet::{Song, Section, Instance}, instance, item_phase }`) occupies every step of every lane.
- Precedence from highest to lowest beneath the Live sheet: section instances in **descending `instance.start_step`** order, layering each instance's `Sheet::Instance` overrides (`SectionInstance.overrides`) ahead of its `Sheet::Section` items (`Section.items`), and finally `Sheet::Song` (`Lane.placements`). Both `Item::Play` and `Item::Silence` occlude lower layers, and all spans clip to `[0, arrangement_steps)`.
- Block IDs are globally unique across Song, Section, and Instance sheets. `Project::block(id, view)` resolves any block on song coordinates with its `Home::{Song, Section(InstanceAt), Instance(InstanceAt)}`, while `Project::put_block`, `Project::put_block_clock`, and `Project::put_silence` construct the exact edit writing back to that home. `Item::placed` and `Item::from_placed` are inverses preserving `context`, `voice`, and `exceptions`.

**Conductor & voice context (`crates/core/src/material/eval.rs`, `compile.rs`).**
- `EvalContext { root_midi, scale, harmony, song_step, live_values }` supplies the active key, inherited harmony degree shift, song clock for driven score parameters, and active normalized live values. `Project::definition_context()` evaluates a node standalone (song key, harmony `0`, `song_step: None`).
- **`ConductorAnchor`:** `Project::conductor_owner(song_step, context, owner)` maps `ContextMode::{Follow, Own, Instance(Id)}` to `ConductorAnchor::{Song, Instance(InstanceAt)}`:
  - `key`, `harmony`, and conductor `feel` resolve from `ConductorAnchor` (`Instance.conductor → Section.conductor → Project` defaults, with section/instance dynamic overrides applied ahead of written slots for `feel`). Section/instance harmony reads at `(song_step as i64 - instance.start_step as i64).max(0)`, clamping negative pickup offsets to step `0`.
  - `tempo` (`Project::tempo_at`) and `time_signature` (`Project::time_signature_at`) resolve strictly by `song_step`, never anchored per placement.
- **Voice context (`VoiceSlots`):** `transpose` adds (`lane + placement`, applied to degree pitches after the chain); `dynamics` multiplies (`lane * placement`, clamped `0.0..=1.0`); `feel` resolves `placement.voice.feel → lane.voice.feel (with ParamAddress::Lane dynamic overrides) → conductor feel` and delays odd 16th steps on the song grid via `Project::sounding_events` (carrying `offset + feel >= 1.0` cleanly onto the next step).
- **`Project::inheritance(node)`:** Non-bypassed `TransformOp::Follow` opts out of inherited harmony; non-bypassed `TransformOp::Swing` opts out of inherited feel. Bypassed stages do not opt out.
- **Recording in context (`App::pitch_sounding_at`):** Notes recorded during playback are spelled in the key at `song_step`, subtracting inherited harmony and voice transpose so playback matches what was played; notes entered while stopped spell in the song key; kits always record fixed `Pitch::Midi`.

---

## 2. Node Algebra & Pure Evaluation

Every `Node { id: Id, name: Option<String>, body: NodeBody }` lives in `Project.nodes`. Validation resolves a static signature `(NodeType, period: u64)` for every node, rejecting missing references, cycles, type mismatches, non-positive periods, and depth `>= MAX_DEPTH`.

**Pointer lifecycle:** `Project::pointer_counts()` counts every incoming reference across Song/Section/Instance placements, `Lane.launch`, node inputs (`main`, `side`, `base`), Song/Section/Instance `harmony`, `Modulation.node`, `FilterPatch.env_node_id`, and `Boundary::Cycle { node }`. Unnamed nodes with `0` pointers are garbage-collected to a fixed point at transaction commit (`Project::gc_unnamed_nodes`). Unnamed nodes with `<= 1` pointer satisfy `Project::is_inline_node` and render inline inside their consumer.

### Node Output Types (`NodeType`)

- `NodeType::Notes` — polyphonic note events with sub-step offsets and per-note control locks.
- `NodeType::Rhythm` — boolean trigger gates (preserving fractional sub-step offsets when derived from temporal operators).
- `NodeType::Values(ValueUnit::Degrees)` — integral scale-degree offsets (`-63..=63`, `ValueMode::Hold` only).
- `NodeType::Values(ValueUnit::Normalized)` — continuous or stepped control values (`0.0..=1.0`, `ValueMode::Hold` or `ValueMode::Ramp`).

### All 7 `NodeBody` Variants

#### Sources & Variations (6)

| `NodeBody` Variant | Fields & Bounds | Output Type | Natural Period |
| --- | --- | --- | --- |
| `Notes` | `length_steps: 1..=1024`, `events: Vec<NoteEvent>` (`ev.step < length_steps`) | `Notes` | `length_steps * lcm(ev.condition.every)` |
| `Rhythm` | `steps: Vec<bool>` (`1..=1024`) | `Rhythm` | `steps.len()` |
| `Values` | `unit`, `period: 1..=MAX_BARS*MAX_STEPS_PER_BAR`, `mode` (`Hold`/`Ramp`), sorted unique `points` (`1..=period`) | `Values(unit)` | `period` |
| `SeededValues` | `unit`, `period: 1..=MAX_BARS*MAX_STEPS_PER_BAR`, `seed: u64`, `min <= max` | `Values(unit)` | `period` (SplitMix64 hash, `Hold`) |
| `Euclidean` | `pulses: u16`, `steps: u16`, `rotation: i16` (`0 <= pulses <= steps <= 1024`) | `Rhythm` | `steps` (Bjorklund/Bresenham predicate) |
| `Variation` | `base: Id` (`Notes`), `changes: Vec<StepChange>` (unique `step < base_period`) | `Notes` | `base_period * lcm(change.ev.condition.every)` |

*Note:* `NodeBody::is_literal()` returns `true` for `Notes`, `Rhythm`, `Values`, and `Euclidean` (all resizable via `Edit::ResizeNode`). `SeededValues` is frozen via `Edit::FreezeNode` before editing individual breakpoints.

#### `NodeBody::Apply { op: TransformOp, bypassed: bool, main: Id, side: Vec<Id> }` — All 18 `TransformOp` Variants

| `TransformOp` | Input Types (`main`, `side`) | Parameters & Bounds | Bypass | Output Type & Period | Semantics |
| --- | --- | --- | --- | --- | --- |
| `Follow` | `Notes`, `Values(Degrees)` | — | Yes | `Notes`, `lcm(p_m, p_s)` | Shifts degree pitches & chord tones by rounded degree curve sampled at `time + offset` |
| `Mask` | `Notes`, `Rhythm \| Notes` | — | Yes | `Notes`, `lcm(p_m, p_s)` | Passes `main` events only on steps where `side[0]` is active |
| `Transpose` | `Notes` | `semitones: -96..=96` | Yes | `Notes`, `p` | Chromatically transposes degree pitches via `midi_to_degree`; fixed MIDI notes pass through |
| `Velocity` | `Notes` | `scale: 0.0..=2.0` | Yes | `Notes`, `p` | Multiplies note & chord-tone velocities by `scale`, clamped `0.0..=1.0` |
| `Shape` | `Notes`, 1–2 `Values(Norm)` | — | Yes | `Notes`, `lcm` | Multiplies velocity by `side[0]` (clamped `0.01..=1.0`) and optional gate by `side[1] * 2.0` |
| `Control` | `Notes`, `Values(Norm)` | `target: String` (`1..=120` chars) | Yes | `Notes`, `lcm(p_m, p_s)` | Attaches `(target, val)` sampled at `time + offset`; resolved at compile time via `resolve_control_for_rack` |
| `NotesFromValues` | `Values(Degrees)`, `Rhythm \| Notes` | `degree_offset: -63..=63`, `velocity`, `gate` | No | `Notes`, `lcm(p_m, p_s)` | Emits notes on every rhythm sub-step offset with `degree = round(val) + degree_offset + 1` |
| `TimeScale` | Any | `num: 1..=16`, `den: 1..=16` | No | Same, `max(1, lcm(p*den, num)/num)` | Compresses (`num > den`) or expands (`num < den`) timing & scales gate by `den/num` |
| `Swing` | `Notes` | `amount: 0.0..=0.45` | Yes | `Notes`, `lcm(p, 2)` | Delays odd steps by `amount`, carrying `offset + amount >= 1.0` into the next even step |
| `Ratchet` | `Notes` | `count: 1..=8` | Yes | `Notes`, `p` | Subdivides each hit into `count` retriggers (`5%` taper floored at `0.5×`, `gate / count`, with next-step carry) |
| `Shift` | Any | `steps: -64..=64` | Yes | Same, `p` | Rotates node in time (`source(time - steps)`) |
| `Reverse` | Any | — | Yes | Same, `p` | Exact period involution (`Reverse(Reverse(x)) == x`), mirroring fractional `offset > 0` to `1.0 - offset` |
| `Chance` | `Notes \| Rhythm` | `probability: 0.0..=1.0`, `seed: u32` | Yes | Same, `p` | Deterministic per-hit gate via `det_hash(seed, node_id, time, i) < probability` |
| `Every` | Two same-type nodes | `interval: 2..=64` | No | Same, `lcm(p_m * interval, p_s)` | Evaluates `side[0]` on every `interval`-th cycle of `main` (`cycle mod interval == interval - 1`) |
| `Arp` | `Notes` | `mode: ArpMode`, `rate: 1..=4` | Yes | `Notes`, `p` | Collects pitches held at `time` (lookback up to `min(p, 65)` steps), steps `Up`/`Down`/`UpDown`/`Random` at `rate`/step |
| `RangeFold` | `Notes` | `low_midi <= high_midi <= 127`, span `>= 11` | Yes | `Notes`, `p` | Octave-folds degree pitches & chord tones into `[low_midi, high_midi]` |
| `Concat` | Any + `0..=15` same-type | — | No | Same, `sum(p_i)` | Sequences `main` followed by `side[..]` end-to-end (max 16 inputs total) |
| `Stack` | `Notes \| Rhythm` + `0..=15` same-type | — | No | Same, `lcm(p_i)` | Layers `main` and `side[..]` simultaneously (merged events sorted by `offset`, or OR for `Rhythm`) |

When `bypassed == true` (permitted iff `op.can_bypass()`), validation evaluates the node's signature as `(main_type, main_period)` and evaluation forwards straight to `main`.

**Scalar bounds, direct nudging & chain helpers (`material/types.rs`, `material/eval.rs`).** Authoritative range constants (`TIME_SCALE_FACTOR`, `SWING_AMOUNT`, `RATCHET_COUNT`, `CHANCE_PROBABILITY`, `EVERY_INTERVAL`, `ARP_RATE`, `TRANSPOSE_SEMITONES`, `DEGREE_OFFSET`, `VELOCITY_SCALE`, `TEMPO_BPM`, `SHIFT_STEPS`) are shared by validation, `ParamAddress` normalization, and `NodeBody::nudged(direction, coarse)`. `NodeBody::main_source()` (`main` for `Apply`, `base` for `Variation`), `NodeBody::with_main_source(id)`, `Project::chain(id)` (source first), `Project::derives_from(candidate, ancestor)`, `Project::extract_rhythm`, and `Project::extract_contour` operate uniformly over the DAG.

### Pure Stateless Evaluation (`crates/core/src/evaluate.rs`, `material/eval*.rs`)

Offline rendering, sliding-ring live compilation, and UI projections all evaluate through `cadence_core::evaluate`:

- **`det_hash(seed: u32, node_id: Id, step: i64, salt: u32) -> f32`:** Pure stateless SplitMix64 finalizer mapping `(seed, node_id, step, salt)` deterministically into `[0.0, 1.0)`. Querying any step in any order produces bit-identical output.
- **`EvaluatedEvent { offset: f32, event: NoteEvent, controls: Vec<(String, f32)> }`:** Every `Notes` evaluation at integer step `time` yields `0`, `1`, or many events sorted ascending by `offset ∈ [0.0, 1.0)`, expanding `NoteEvent.retrigger` across the event's slot span `[ev.offset, next_offset)`.
- **Per-query memoization (`EvalMemo`):** Caches static signatures by `node_id` and dynamic `node_values`, `notes`, and `rhythm_offsets` by `(node_id, time, ctx.song_step)` so shared diamond DAGs avoid exponential work while driven `NodeParam`s remain exact at every song step.
- **Value interpolation (`eval_value_points`):** `ValueMode::Hold` latches the prior breakpoint; `ValueMode::Ramp` linearly interpolates across wrapped period boundaries at arbitrary `f64` step time. `Project::value_mode` propagates `Ramp` through `Shift`, `Reverse`, `TimeScale`, `Every`, and `Concat`. `Project::strictly_periodic_period` detects whether a subgraph has a strict finite repeat period (no active `Chance`, `Arp(Random)`, or `NoteEvent.probability < 1.0`).

---

## 3. Atomic Typed Edits & Structural Invariants

All persistent document mutations enter through `Edit` transactions (`Project::apply_transaction_validated` / `apply_transaction_with_flags` in `crates/core/src/material/mutate.rs`):

1. **Copy-on-write atomicity:** Up to `MAX_TRANSACTION_EDITS` (`16_384`) edits execute against a cloned candidate `Project`. Any validation failure discards the candidate; the active document is untouched.
2. **Monotonic stable IDs:** Entity IDs (`Id = u64`) are allocated monotonically by `Document` and never recycled across undo/redo.
3. **Automatic unnamed-node GC & dangling-reference cleanup:** After applying edits in a transaction, `gc_unnamed_nodes_collecting()` collects all unnamed 0-pointer nodes to a fixed point and prunes any `Modulation`s, section/instance `values`, and `MacroBinding`s targeting collected nodes. Removing a `SectionInstance` or `Section` resets any `ContextMode::Instance(id)` references back to `ContextMode::Follow` (`reset_instance_context_refs`).
4. **Unified modular Rack instrument mutations:**
   - `Edit::CreateInstrument`, `Edit::UpdateInstrumentMeta`, `Edit::UpdateRackPatch`, `Edit::RemoveInstrument`, plus granular atomic Rack edits: `AddRackZone`, `RemoveRackZone`, `ReorderRackZone`, `AddRackModule`, `RemoveRackModule`, `RenameRackModule`, `ConnectCable`, `DisconnectCable`, `SetCableAmount`, `PinPanelControl`, and `UnpinPanelControl`.
   - Every Rack holds `1..=32` zones with unique nonzero `id: u16`; every zone holds `1..=24` modules with **exactly one mandatory `Out` module** (`AddRackModule` and `RemoveRackModule` protect its singularity) and `0..=64` validated `PatchCable`s with finite amounts inside `cable_amount_range(target_kind, to_port)`.
   - Removing zones, modules (severing attached cables), or cables immediately runs `prune_stale_instrument_refs`, pruning invalid `panel_pins`, `modulations`, `sections[*].values`, `instances[*].values`, and `macros[*].bindings`. Transaction commit additionally runs `Project::prune_macro_bindings()` whenever nodes, instruments, lanes, sections, channels, or effects are modified.
5. **Typed channel & effect edits (mixer invariance):**
   - `CreateChannel`, `UpdateChannelMeta`, `RemoveChannel`, `AddEffect`, `RemoveEffect`, `MoveEffect`, and `UpdateEffect` (enforcing `std::mem::discriminant(&existing.kind) == std::mem::discriminant(&incoming)` when `kind` is `Some`).
   - Channel strip `gain`/`pan` and send updates route through `Edit::SetParam`, and transaction pre-state checks (`check_channel_kind_invariance`, `check_effect_kind_invariance`) reject delete-and-recreate kind swaps within one transaction.
6. **Placement, sheet, exception & asset portability invariants:**
   - Items on the same lane may not overlap within `Lane.placements`, within one `Section.items`, or within one `SectionInstance.overrides`. Song placements require `start_step >= 0` and reject `PhaseMode::Section`.
   - Multiple lanes may share one `InstrumentInstance`; events arrive ordered by `(step_slot, offset, inst_idx, lane_order)`.
   - `Placement.exceptions` must have unique relative steps `< length_steps` and unconditional `StepCondition::ALWAYS` events.
   - Every `SamplerModule.path` across every zone (iterated via one SPOT `RackPatch::sampler_modules()`) must be project-relative or a catalog label — absolute filesystem paths are rejected.

---

## 4. Single-Clock Timeline & Live Performance

### Pure Timeline Mapping (`crates/core/src/timeline.rs`)

One monotonic transport clock (`u64` 16th-note steps) drives both arrangement playback and live performance via `Timeline`, an ordered non-empty list of `Segment` transitions:

```rust
pub struct Segment {
    pub from: u64,                  // transport step where this mapping takes effect
    pub song: u64,                  // song step aligned with `from`
    pub region: Option<(u64, u64)>, // optional loop (start, length) in song steps
    pub end: EndRule,               // Loop | Stop | Continue
}
```

- **`song_step(transport, song_length)`:** Computes `raw = song + (transport - from)`. If `region = Some((start, len))` with `len > 0` and `raw >= start`, wraps into `start + (raw - start) % len`. Otherwise, once `raw >= song_length`: `EndRule::Loop` wraps `raw % song_length`, while `EndRule::Stop` and `EndRule::Continue` return `None`.
- **`song_step_unbounded(transport)`:** Evaluates without wrapping or stopping at `song_length`, used when `Keep` extends the song past its current end.
- **`pass_end` & `stop_at`:** Compute the exact transport step where an active loop/song pass finishes or where `EndRule::Stop` parks playback before any later remap.
- **`remap`, `cancel_after`, `prune_before`:** O(log n) lookup via `partition_point`; superseded history is pruned to keep memory bounded.

### Boundaries & Late Tolerance (`crates/core/src/material/set.rs`, `crates/core/src/live.rs`)

Live changes (`Change::{Song, Flags, Launch, Timeline, Release, ReleaseAll, LiveValue}`) land on quantized `Boundary` steps (except `LiveValue`, which takes effect immediately via `Performance::set_live_value`):

| `Boundary` Variant | Boundary Source | Notes |
| --- | --- | --- |
| `Now` | `None` (immediate) | Lands on `next_step` |
| `Beat` | `BarMap::prev_and_next_beat` | Honors active section meter and compound `/8` (`6`-step) beats |
| `Bar` | `BarMap::prev_and_next_bar_group(_, 1)` | Default launch boundary (`LiveTiming::default()`) |
| `Bars { count }` | `BarMap::prev_and_next_bar_group(_, count)` | `count ∈ 1..=64` |
| `Cycle { node }` | `Project::node_period(node)` | Next start of the referenced node's full repeat period |

`LiveTiming` also configures `edits: EditTiming` (`Now` default, or `Launch` so score edits during playback queue onto the launch boundary) and `late_tolerance_steps: u32` (`0..=4`, default `1`).

**Late-tolerance rule (`Performance::boundary`):** While stopped, every change lands immediately at `next_step`. While playing, `Boundary::previous_and_upcoming(project, next_step)` yields `(previous, upcoming)` where `upcoming >= next_step`. If `next_step > 0 && upcoming > next_step` (never snapping backward when already on an exact boundary) and `next_step - previous <= late_tolerance_steps` (with `previous != upcoming`), the change snaps back onto `previous`; otherwise it queues at `upcoming`.

### Live Overrides, Staging & Sliding Ring Compilation (`crates/core/src/material/live.rs`)

- **Lane overrides (`Override { lane, entry: Launchable, anchor }`):** Launching a node overrides only that lane; other lanes (including lanes targeting the same instrument) continue playing. `Override::pattern_time_in` supports all three `PhaseMode`s (`Song` follows the timeline's song step, `Section` counts from the covering section instance's origin, and `Restart` counts from `step - anchor`).
- **Ordering invariants:** Queued `Change::Song` and `Change::Flags` never overtake one another (`at = at.max(last)`). A new `Launch`/`Release` replaces any pending launch/release on the same lane; `ReleaseAll` clears pending launches/releases; a new `Timeline` remap replaces any pending remap. Channel mute/solo updates (`Performance::apply_channel_flags`) apply immediately without disturbing pending lane launches or remaps.
- **Staging (`StagedChange`):** Collects `Launch`, `Release`, `Mute`, `Solo`, and `JumpSection` gestures and fires them atomically on one boundary (or discards them).
- **Sliding ring window:** `Performance::compile` aligns `base = statics.bar_map().snap_bar_down(next_step.saturating_sub(1))` and compiles `[base, base + LIVE_RING_STEPS)` (`1024` steps) into a `ScoreWindow` carrying `live_window = Some(LiveWindow { start, end, stop_at })`. `Performance::needs_extension()` triggers recompile whenever `next_step < base` (rewind) or `next_step >= base + LIVE_RING_STEPS / 2` (forward horizon).
- **Transient `Audition`:** Compiles onto the same ring (`solo: true` when parked, or replacing only the auditioned instrument when playing), synthesizing `AUDITION_INSTRUMENT_ID` when the project has no instruments. Auditions are never authored, recorded in takes, or written by `Keep`.

---

## 5. Flat `ScoreWindow` Compilation & Parameter Resolution Precedence

### Flat Executable `ScoreWindow` (`crates/core/src/score.rs`, `material/compile.rs`)

Both song compilation (`Project::compile_with_live`) and sliding-ring compilation (`Project::compile_live_steps_with_audition`) emit one flat `ScoreWindow`:

- **`time_signature: TimeSignature` & `bpm: f64`** — base song meter and tempo.
- **`instruments: Vec<ScoreInstrument>`** — dense `0..MAX_INSTRUMENTS` array where each `ScoreInstrument { id, name, rack: RackPatch, compiled_zones: Vec<CompiledZoneGraph>, channel }` carries Kahn topologically sorted `CompiledZoneGraph` programs compiled *after* static macro overrides.
- **`events: Vec<ScoreEvent>` & `step_ranges: Vec<(u32, u32)>`** — flattened hits sorted by `(step_slot, offset, inst_idx, lane_order)` for O(1) zero-alloc lookup via `step_events(abs_step)`. Each `ScoreEvent` carries `inst_idx`, `lane_id: Option<Id>` (for lane-triggered sidechain ducks), fractional `offset ∈ [0.0, 0.9999]`, resolved MIDI note, velocity, gate, inline `[ResolvedChordTone; MAX_CHORD_TONES]`, and `(lock_start, lock_len)` slice bounds into `locks: Vec<ParamLock>`.
- **`step_bpm: Vec<f64>`** — per-step effective BPM aligned 1:1 with `step_ranges` (populated via `Project::tempo_at`, or cleared to empty when every slot equals `self.bpm` so uniform BPM sound-only patches take effect immediately). `ScoreWindow::bpm_at(step_slot)` reads `step_bpm` with fallback to `self.bpm`.
- **`mod_lanes: Vec<ModLane>`** — sparse per-step normalized (`0.0..=1.0`) instrument curves enforcing the **Value Rule**: unmodulated parameters have no lane, keeping base Rack parameters directly authoritative.
- **`mixer: Mixer`** — validated channel strips, inserts, sends, ducks (`Duck.source_lane`), `LiveFlags`, pre-compiled `Filter` trigger grids (`filter_env_triggers` compiled via `Project::compile_filter_node` for `FilterPatch.env_node_id`), compiled external filter groove bank snapshot (`filter_grooves`), and `MixerAutomation` lanes.
- **`required_instrument_ids` & `provenance: Vec<EventOrigin>`** — sorted unique instrument IDs that fire events (for sample readiness checks) and origin records `(song_step, lane, placement, node, instrument, pattern_time, local_exception)`.

### Fast Sound-Only Patch Path (`Project::sound_patch_compatible` & `Project::patch_score_sound`)

When `Project::sound_patch_compatible` confirms only sound-only state changed (Rack/mixer/effect parameters, sound-only static macros, or uniform `bpm` with no dynamic section/driven tempo overrides), `Project::patch_score_sound` skips node evaluation entirely and calls `ScoreWindow::with_sound_updates(bpm, instruments, mixer)`. It re-applies static macros, recompiles every `ScoreInstrument`'s `compiled_zones` (so `CompiledCable.amount` reflects static macro overrides), and re-synthesizes any `ChannelSend` entries required by existing automated `MixerParamTarget::Send` lanes.

### Exact 5-Tier Unified Parameter Precedence

Compilation (`Project::resolve_param_at` & `ScoreBuilder::write_sound_automation` in `crates/core/src/material/compile.rs`) and UI live projection (`crates/app/src/view/live_params.rs`) share the exact same 5-tier precedence across all Sound, Score, and Macro addresses (independent of `project.modulations` ordering):

1. **Tier 1 — Live value (`PerformanceState.live_values`):** Active live override heard immediately across all steps until released or kept.
2. **Tier 2 — Direct `Modulation` (`Project::driver(address)`):** Normalized `Values` node evaluated on the song clock.
3. **Tier 3 — Covering section/instance pinned value (`Project::section_value_at`):** `SectionInstance.values` wins over `Section.values` for steps inside that instance.
4. **Tier 4 — Project Macro fan-out (`Project::macros`):** Evaluated via `binding.evaluate(x) = (min + (max - min) * x).clamp(0.0, 1.0)` (explicitly supporting inverted `min > max` spans), with highest macro index (`0..8`) winning on target collision.
   - *Static vs dynamic macros:* Static Sound-bound macros (not driven by a modulation, live value, or section value) write directly onto `ScoreInstrument.rack` (before `compile_zones()`) and `Mixer` in `apply_static_macros`. Frame-based `Sampler` controls (`SampleStart`, `SampleEnd`, `LoopStart`, `LoopEnd`, matched via `InstrumentParam::is_frame_based()`) emit a constant `ValueMode::Hold` `ModLane` so the audio engine resolves them against the loaded sample's real `sample.frames`. Dynamic macros (modulated, section-pinned, or live-overridden) fan out per-step into `mod_lanes` / `mixer.automations` (creating missing `ChannelSend` entries for `ParamAddress::Send`).
5. **Tier 5 — Written constant (`Project::read_param_native`):** Authored Rack, Mixer, Node, Lane, Song, or Section value.

#### Multiplicative `ChannelGain` Rule

A `MacroBinding` or section value targeting `ParamAddress::Channel { channel, param: ChannelParam::Gain }` drives the channel's fader trim directly (`MixerParamTarget::Channel { channel, param: ChannelParam::Gain }`, mapped through the `+6 dB` console power taper). By contrast, a direct `Modulation` targeting `ParamAddress::Channel { channel, param: ChannelParam::Gain }` (and any live value overriding it) compiles to the internal target `MixerParamTarget::ChannelGainScale { channel }`. In `MixEngine`, channel trim (`gain`), direct level shape (`scale`), and lane-triggered sidechain ducking (`duck`) multiply independently (`gain * scale * duck`), so fader trim adjustments never fight an authored volume envelope or sidechain pump.
