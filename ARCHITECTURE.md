# Cadence Architecture

This document and the specifications describe the target design. The [user guide](docs/guide/README.md) describes the workflows available in the editor.

## Musical intent

Cadence lets a musician develop one idea into a family of related parts, play variations against the song and decide what to keep. A musician can draw notes on an empty lane without first building a graph. That phrase can later supply a pad, an arpeggio and an answering voice without losing its identity.

Keep the Score as the stable time axis. The Material Rack explains how an event was composed. The Sound Rack and Mixer explain how it sounds. Orbit compares cycles. Map exposes project-wide relationships. Each is a projection of the same music, independently pinnable beside the others. No layout, graph position or open editor determines musical ownership.

Use four questions to evaluate a workflow across pointer, keyboard, controller and remote operations.

1. **What am I hearing here?** Identify the exact visit, lane, placement, clock and destination, including the cause of a rest.
2. **What else would change?** Resolve affected uses and controls before committing. Let the musician compare a trial against the original in the same passage.
3. **Can I get there and back?** Follow a cause or destination and restore the initiating lens, musical position and view. Keep pinned comparisons intact.
4. **Can I keep what I played?** Preserve the heard timing and editable relationships. Identify any part the chosen edit cannot reproduce before writing it.

All subsystem specifications under [`docs/spec/`](docs/spec/) align to this baseline:

- **[Arrangement Space](docs/spec/arrangement-space.md)** — Musical model of shared definitions, timed uses, conductor and voice context, and the two racks.
- **[Material & Timing](docs/spec/material-and-timing.md)** — Authoritative domain model, bounds, single-clock timeline, parameter addressing, and score compilation.
- **[DSP & Audio Engine](docs/spec/dsp-and-audio-engine.md)** — Pure DSP library, unified Rack-as-Channel audio architecture, studio processors, PDC, 32-bit float headroom, and RT execution contract.
- **[Lenses & Interaction](docs/spec/lenses-and-interaction.md)** — Modeless Studio + Jam interaction, BSP tiled Lenses, hover/pointer direct manipulation, dwell-free radials, Phrase Bloom, composable overlays, and MIDI/recording workflows.
- **[Design System](docs/spec/design-system.md)** — UI visual language, quiet-structure hierarchy, textureless `Slug` typography, `ui_scale` contract, widget anatomy, and GUI theme token discipline.
- **[Protocols & Persistence](docs/spec/protocols.md)** — Edge disk codecs (native JSON/JSONL, presets, bundles, external song formats) and host wire interfaces (`--script`, `--stdio`, `--ctl`, `cadence mcp`).

---

## 1. Six Orthogonal Systems & Workspace Firewalls

Cadence is structured as **six orthogonal systems** with strict one-way dependencies, mapped onto a **6-crate Cargo workspace** so illegal dependencies fail to compile:

```mermaid
flowchart TD
    S1["1. Authored Song Domain\nPure algebraic Project · Unified Rack-as-Channel\nEntityRef · ParamRef & ParamSpec · Atomic EditTx"]
    S2["2. Evaluation, Compilation & RT Audio\nStateless Evaluator · ScoreWindow · Pure DSP\nLock-free Sub-block Engine · PDC · 32-bit Float"]
    S3["3. Live Performance, Audition & Capture\nSingle-Clock Transport · Overrides & Staging\nUnified Audition · Armed Takes · MIDI & Audio Capture"]
    S4["4. Workspace, Lenses & Interaction\nSelf-Contained Lenses · Focus/Hover Context\nComposable OverlayStack · Pure Commands & PointerOps"]
    S5["5. Visual Scene & GPU Presentation\nShared Scene Widgets · Complete Theme Tokens\nScoped DisplayList & HitMap · Textureless Slug + wgpu"]
    S6["6. Edge Codecs & Host Shell\nAll serde DTOs (Disk & External Formats · Wire RPC/CTL/MCP)\nUnified HostSession · OS/Hardware Bridge"]

    S2 --> S1
    S3 --> S1
    S3 --> S2
    S4 --> S1
    S4 --> S2
    S4 --> S3
    S5 --> S4
    S6 --> S1
    S6 --> S2
    S6 --> S3
    S6 --> S4
    S6 --> S5
```

### Workspace Crate Boundaries

```mermaid
flowchart LR
    Core["cadence-core\nDomain · Evaluator · Score\nPure DSP · Audio Codecs\n(ZERO serde)"]
    Engine["cadence-engine\nSub-block RT Audio\nVoice & Rack Router · PDC\n(ZERO serde)"]
    App["cadence-app\nPure Headless Controller\nLenses · Overlays · FrameView\n(ZERO serde / ZERO I/O)"]
    Gui["cadence-gui\nwgpu · Textureless Slug\nTheme Tokens · HitMap · Pointer\n(ZERO serde)"]
    Formats["cadence-formats\nDisk Persistence DTOs\nExternal Importers/Exporters\n(owns disk serde)"]
    Host["cadence (bin)\nCLI · HostSession · CoreHostIo\nWire RPC / --ctl / MCP · HW I/O\n(owns wire serde)"]

    Engine --> Core
    App --> Core
    Gui --> App
    Formats --> Core
    Host --> App
    Host --> Engine
    Host --> Formats
    Host --> Gui
    Host --> Core
```

| Crate | Owns | Hard Firewall (Forbidden Dependencies) |
| :--- | :--- | :--- |
| **`crates/core`** (`cadence-core`) | Pure musical domain algebra, validated domain primitives, stateless node evaluator, flat `ScoreWindow` compiler, **all pure composable DSP**, sample/RIFF binary codecs, and bounded atomic byte I/O helpers. | Zero `serde` / `serde_json`, zero audio/MIDI/OS-windowing backends, zero GUI, zero third-party song-format importers. |
| **`crates/engine`** (`cadence-engine`) | Real-time lock-free audio orchestration, voice pool, Rack/bus router with PDC, CPAL/midir streaming, SPSC capture/monitor/tap rings, and deterministic parallel offline WAV/stem rendering. | Zero `serde`, zero duplicated DSP math (composes `cadence-core::dsp` exclusively), zero RT heap allocations, locks, unbounded channels, or panics. |
| **`crates/app`** (`cadence-app`) | Pure zero-I/O headless session controller: `Document` undo/coalescing, live performance/audition/take state, BSP Lens layout, self-contained Lens controllers, composable `OverlayStack`, pure Rust commands & pointer ops, MIDI/recording coordination, and immutable `FrameView` projection. | Zero `serde` / `serde_json`, zero `cadence-formats`, zero direct filesystem/env/audio/MIDI/GPU access (all external I/O passes through typed domain methods on `HostIo`). |
| **`crates/gui`** (`cadence-gui`) | Native `wgpu`/`winit` GPU renderer, textureless `Slug` vector text (`skrifa` outlines + WGSL shaders), semantic `&Theme` token system, shared scene widgets, 3-layer painter-ordered `DisplayList`, co-emitted `HitMap`, and pointer controller. | Zero `serde`, zero domain mutation outside `App` pointer/command entry points, zero peeking into internal `App`/`Project` state beyond `FrameView` + `HitMap`, zero raw RGBA literals outside `theme.rs`. |
| **`crates/formats`** (`cadence-formats`) | **All on-disk persistence and external song-format codecs:** native Cadence project, bundle, preset, filter-groove, MIDI-profile, config, and `.take.jsonl` `serde` DTOs, plus feature-gated third-party importers/exporters (e.g., clean-room ReBirth `.rbs`, future `.mid` SMF). | Zero runtime hooks into `core`, `engine`, `app`, or `gui`; constructs strictly validated public `cadence-core` domain values at the codec boundary. |
| **`src/`** (`cadence`) | Thin host binary: CLI, unified `HostSession` driver across interactive GUI and headless modes, `HostIo` implementation bridging `cadence-formats` to `cadence-app`, native dialogs, hardware audio/MIDI host threads, and the **wire RPC / `--ctl` / `cadence mcp` protocol codec**. | Zero domain rules, DSP math, or layout logic; translates wire DTOs cleanly onto pure `cadence-app` / `cadence-engine` operations. |

---

## 2. Core Architectural Pillars

### 2.1 Two-Axis Material Rack & Sound Rack Architecture
The [Material Rack and Sound Rack](docs/spec/arrangement-space.md#material-rack-and-sound-rack) meet on the Score. A placement determines when the musical output plays and its lane determines which instrument receives it.

A material output is the unit of reuse. A placement specifies one use of that output in the Score. Its heard result is a projection of the graph in context. It binds a time interval, phase and destination lane. Evaluation supplies the transport clock, conductor, section visit, lane values and placement exceptions to produce the event stream heard there. Literal notes and a computed phrase obey the same placement contract. Choosing an upstream editor changes the inspected stage without changing the placed output or its occurrence.

The clock and ownership of a parameter determine what happens when the phrase moves. Per-note articulation moves with the material. A section-relative change follows its visit. A song-time ride on a return stays at the same song position. These independent choices share typed parameter descriptors and editing controls.

- **Horizontal axis — Material Racks (composition graphs over Time / Sections):**
  - Saved songs store a flat, shared DAG of addressable `Node`s (5 source generators, live sparse `Variation`s, and 18 composable `TransformOp`s), reusable `Section`s and `SectionInstance`s, layered sheets (`Song → Section → Instance → Live`), scoped `node_overrides` (allowing visit-local edits to shared upstream nodes to propagate cleanly across all consuming branches inside that visit without cloning chains), and inherited Conductor/Voice context.
  - A **Material Rack** is a Lens projection gathered upstream from any `Node` output (optionally anchored at a `(visit, lane, placement, step)`), never a walled container — so one shared node can simultaneously be placed directly on one lane and serve as an intermediate stage in another lane's chain.
  - Material evaluation is a **pure, stateless, random-access function** of `(score_time, EvalContext) -> Events | Rhythm | Values`, supporting exact stage-level provenance (`trace_step`) and `Compare` overlays with zero audio-path overhead.
- **Vertical axis — Sound Racks (Unified Rack-as-Channel signal graphs over Lanes):**
  - Every audio/CV signal strip in Cadence is a **`Sound Rack`** (`Rack`) terminating in a mandatory **`Out` strip** (gain with `+6 dB` console headroom, unity-normalized equal-power stereo balance, mute/solo live flags, sends, output target, lane-triggered ducking, metering):
    - **Voice Racks (instruments)** hold `1..=32` polyphonic/monophonic `Zone`s summing into a rack-level stereo processor/modulator chain and terminal `Out`. Multiple arrangement `Lane`s may target the same Voice Rack.
    - **Bus, Return, and Master Racks** hold `0` voice zones: routed or sent stereo audio feeds straight into the same rack-level processor/modulator graph and terminates in `Out`.
  - **The Mixer Lens is a view, not a separate domain engine:** It projects every Sound Rack's terminal `Out` strip, sends, meters, quick processor summary, and selective routing wires side by side.
- **Keep pure composition and stateful DSP distinct in `core`/`engine`:** Material Racks and Sound Racks share one UX/controller vocabulary (`Panel | Patchbay`, clickable stage strip + full-width focused editor, `Bypass`, `Uses`, terminal `Out`, `Follow | Pin`) and one typed-port `CableGraph` renderer, while remaining strictly separate Rust types in `cadence-core` and `cadence-engine` connected at three explicit bridges: `Lane → Voice Rack` (compiled note events), `TransformOp::Control` (per-note control locks traveling with the motif), and song-clock `Modulation` (`Values` driving any `ParamRef`).

Expose [musical controls](docs/spec/arrangement-space.md#musical-controls-on-an-output) on a reusable output through typed bindings. A placement can vary the inputs of one use. Its context travels down that evaluation path, leaving other readers of a shared upstream node independent. Keep stored definitions, supplied inputs and evaluated events distinct.

Recorded audio follows the same distinction between reusable source and timed use. The document owns references and edits. The host owns files and decoding. The engine renders prepared media through the same routing and timing as the rest of the Score. See [recorded audio](docs/spec/dsp-and-audio-engine.md#6-recorded-audio-in-the-score).

#### Factory sounds and musical examples

The factory library uses the same instruments, projects and renderer as a musician. Each sound has one editable source. A generated kit can be the starting point for a user's own patch. Editing the source project is how a contributor changes the library.

| Owner | Musical decision |
| --- | --- |
| Sound Rack | The authored patch defines the voice, its response to pitch and velocity, and its internal dynamics. A drum voice lives in its source project. A standalone synth can be authored directly as a preset. |
| Project | The Score and Material supply the triggering performance. The project supplies the conductor, mixer settings and routing. A showcase can customize the instruments it embeds. |
| Kit renderer | The host prepares samples and playable zones from the same source voices. It uses the ordinary score compiler, mixer, DSP and file codecs. Each path accounts for each gain once. |
| Factory recipe | A recipe identifies a source, rate, owned outputs and a starting trim for the assembled pair. Check and rebuild use the same recipe. The factory tool stages, checks and publishes generated files. CI runs the tool. |

An audition plays the same Material through each candidate Sound Rack. Review isolated notes and chords in the intended register, then listen with other parts playing. A sound can keep its expressive transients, velocity response and relative place in the mix. The library has no common normalization target.

Reproducibility is scoped to a specified build and its inputs. Fix the assets, patches, initial state, random seeds, clock, ordered actions, rendering options and execution environment. Repeating the performance must reproduce the authored state, musical decisions and output. When DSP or sound design changes, regenerate dependent content and review the result by ear. See the [generation contract](docs/spec/protocols.md#factory-kit-generation) and [verification procedure](docs/verification.md#factory-content-and-repeatability).

### 2.2 Edge Quarantine of `serde` & Pure Rust Internal Operations
- **`serde` lives strictly in System 6 (`cadence-formats` for disk files; `src/host/protocol` for wire RPC/CTL/MCP).**
- Internal domain structs (`cadence-core`), audio runtime telemetry (`cadence-engine`), controller commands/pointer operations (`cadence-app`), and scene views (`cadence-gui`) are **pure Rust types**.
- Internal controller flows never construct serialized wire RPC enums or carry JSON patch quirks (`Option<Option<T>>`, `#[serde(untagged)]`, RPC query variants). Wire DTOs deserialize at the host edge (`#[serde(deny_unknown_fields)]`), convert via `TryFrom<Dto> -> Result<Domain>`, and dispatch onto pure Rust controller methods and transactional `Edit` commits.
- **`HostIo` speaks domain types:** `cadence-app` requests typed domain snapshots (`Project`, `InstrumentPreset`, `UserConfig`, `ImportedProject`) from `HostIo`; the production host delegates serialization to `cadence-formats`, while in-memory tests store pure domain values directly without touching JSON.

### 2.3 Single Point of Truth for Domain Math & Parameters
- **Pure DSP SPOT (`cadence-core::dsp`):** Every oscillator, filter, envelope, waveshaper, dynamics gain computer, spatial processor, meter ballistic, pan law, fader taper, dB conversion, waveform peak/RMS binning, and PCM quantization lives once in `cadence-core::dsp` and is composed by both `cadence-engine` and `cadence-app` visualizers.
- **Universal `EntityRef` and `ParamRef` / `ParamSpec`:**
  - One closed **`EntityRef`** identifies any addressable object in a song (Song, Section, Instance, Node, Lane, Placement, Rack, Zone, Module, Cable, Pin, Send, Duck, Macro) so generic verbs (`Rename`, `Delete`, `Duplicate`, `Bypass`, `Mute`, `Solo`, `Audition`, `Inspect`, `Links`) are implemented once rather than across N×M per-entity functions.
  - One closed **`ParamRef`** paired with a single authoritative **`ParamSpec`** contract (range, taper/law, unit, default, parse, format, normalize/denormalize, nudge, reset, capabilities: automatable vs. structural) powers inspectors, inline value entry, radial sculpt/bind petals, MIDI Learn, Live CC recording, Macros, Modulations, and Section/Instance value pins.
- **Single 5-Tier Parameter Precedence:** One pure resolver computes effective parameter values (`Live Ride → Direct Modulation → Section/Instance Pin → Macro Fan-Out → Written Constant`) for both score compilation and live UI readouts, preserving the strict **Value Rule** (unmodulated parameters read native values directly with zero normalize/denormalize round-trips).

### 2.4 Real-Time Audio Safety & 32-Bit Float Headroom
- **Unclipped 32-bit float internal chain:** Zero hidden post-master saturation or soft-clipping. Internal float buses latch informational `hot` (`> 1.0`); `clipped` fires strictly on Master post-fader `> 1.0` or non-finite samples anywhere. Clamping to `[-1.0, 1.0]` happens strictly at the final DAC conversion and PCM WAV export boundaries.
- **Zero audio-thread allocations, locks, or panics:** Event-split 64-frame sub-blocks, pre-sized off-RT retirement queues, lock-free atomics isolated on 128-byte cache lines, heap-boxed large structs for debug stack safety, and zero locks/allocations in both audio data and stream error callbacks.
- **Single engine across all outputs:** Real-time playback, live speaker tap, bounce resampling, parallel offline WAV/stem export, and replayable `.take.jsonl` rendering run through the same evaluation, compilation, and DSP pipeline.

---

## 3. Target Subsystem Architecture for `cadence-app` & `cadence-gui`

Core and engine stay compact because their abstractions are narrow and compiler-checked. To eliminate god-structs, giant `match` monoliths, and scattered magic numbers in the controller and renderer, `cadence-app` and `cadence-gui` organize around **five strict subsystem contracts**:

### 3.1 Session ownership and coordination
**`App` is the public session facade.** It accepts intents, coordinates independent owners, and returns outcomes. A controller owns the state, rules and transitions for its subsystem. Give each operation the narrowest receiver that can enforce its invariants. A view of one rack takes that rack and a read-only context. A selection change takes a typed target and a workspace. Neither needs unrestricted mutable access to the session.

Group owners by the transitions they must coordinate. **Playback** prepares the authored document and live performance together before publishing a change. **Editor** coordinates input, workspace and overlays so a gesture keeps its intended subject. **Hardware** coordinates capture and preferences across device changes. Each group keeps its fields private inside its own module. Peers request an operation or read a projection. Only the facade coordinates work that spans groups, such as replacing a song and releasing its held notes.

| Sub-Controller | Exclusive Ownership |
| :--- | :--- |
| **`Document`** | Authored `Project`, `LiveFlags`, checked monotonic identity allocation, atomic edit batches, reference pruning, undo/redo history with explicit gesture coalescing, dirty tracking, and compiled `ScoreWindow` invalidation. |
| **`LiveSession`** | Single authoritative transport clock (`Timeline`), live lane overrides, live parameter rides, staging buffer, unified mutually exclusive **`Audition`** state machine (`ScoreAudition` vs. `VoiceAudition`), and armed `TakeSession`. |
| **`CaptureSession`** | MIDI connection state per direction, held notes and their original destinations across Jam keys and MIDI channels, profile selection, 1-key `MidiLearn` across all `ParamRef` families, live note/CC/macro recording, smart macro feedback, and 24-bit audio input monitoring/recording. |
| **`Workspace`** | BSP tiling tree of freely dockable, pinnable, zoomable **Lenses**, tile-local selection, measured viewport capacity, hover lifetime, workspace presets (`Compose`, `Sound Design`, `Mix`, `Song Map`), navigation trail, and `Follow`/`Pin` synchronization. |
| **`OverlayStack`** | Ordered stack of active transient/modal overlays (radials, popovers, sheets, pickers, confirms) with uniform input routing, Escape unwinding, dirty/unsaved confirmation guards, and automatic `PreviewSession` rollback. |
| **`AssetCatalogs`** | Sample library, decode requests, waveform cache, preset catalog and groove bank. Only the current request may publish a result, audition it or complete a pending action. Cancellation, reload and project changes invalidate previous requests, including requests for the same path. Directory scans and path resolution use the injected host. Rebasing replaces only project-local roots. |
| **`Preferences`** | Validated user configuration, settings adjustments and resets, MIDI mappings, pending writes and automatic save policy. The host persists a complete validated value. A failed write stays pending. The Settings overlay owns navigation and draft input. |
| **`Input`** | Keyboard mode and modifier state, Jam layers and gesture lifetime. Capture owns the sounding destinations of Jam keys. A Bank tile owns its accepted filter. The active search overlay owns the draft text. A press captures the source tile and subject. Release resolves the destination against the visible frame. |
| **`Feedback`** | Lifetime and restoration of transient messages, radial prompts and preview feedback. Capture owns hardware faults and recording state. Dismissing a prompt can reveal a fault but cannot clear it. |

#### Designing a controller boundary

Rust module privacy sets the write boundary. Put an owner and its private fields in a dedicated module. A private field on a crate-root type remains accessible to every descendant module. `pub(crate)` protects the crate boundary only. Keep sibling components outside the owner’s module, expose read-only projections, and give callers operations that express intent. A method returning an unrestricted mutable borrow delegates the entire invariant to its caller.

Keep the public session type in a private module and re-export it where callers expect it. Apply the same rule to its child controllers. A coordinating function may borrow several owners when a transition spans them. An individual planner receives only the inputs for its decision. A command carries data. It cannot supply a callback with access to the session. Reserve a separate crate for an independent contract or a dependency boundary that the module tree cannot express.

Each operation has one decision point. The input layer identifies the gesture and subject. The receiving owner resolves validity and policy from its own state. The session coordinates the resulting effects across owners. Renderers display the resulting state. A controller cannot independently infer whether another controller should accept an operation from a copy of its state.

**Command authority and capability isolation.** `App` exposes domain-scoped capability entry points (`view`, `live`, `author`, `hardware`, `session`, domain-narrow `pointer_*` entries, and interactive `key`/`studio`/`browser`/`open_menu` entries) rather than an omnibus dispatcher. Each editor sub-handler (`confirm`, `file_hub`, `picker`, `browser`, `radial`, `sound`, `sample`, `score`, `mixer`, `keys`) returns its own narrow domain outcome enum so it cannot invoke unrelated session capabilities at compile time. Compound edits carry a typed plan specifying their scope and the work that must be published together. Only the session facade coordinates cross-owner publication or advances document history. Session queries and device observations use separate read-only and telemetry interfaces.

The host (`src/host/protocol/wire.rs`) owns wire names, defaults, JSON serialization, and validation of external representations, decoding directly into the typed capability domains (`ViewOp`, `LiveOp`, `SongOp`, `HardwareOp`, `SessionOp`). A new variant, field, or incompatible payload leaves an exhaustive match incomplete until the wire boundary is updated.

**Frame projection.** All lenses in a frame share an immutable session, an audio snapshot and the same live query time. A builder can consult these values throughout rendering. It cannot change selection, publish an edit or obtain a mutable controller.

| Decision | Single owner | What a caller supplies |
|---|---|---|
| Focus, pin, dock, maximize and restore | Workspace and its private layout | Tile identity and intended change. Pin captures the subject used for projection. A missing target cannot redirect an action to a sibling. |
| Which viewport changes | Addressed lens | A tile and gesture. A graph page resolves its own cursor and bounds from the displayed topology. |
| Whether an output meter belongs in the header | Chrome projection using layout visibility and the meter preference | An immutable layout and audio snapshot. Membership of the tile tree is a different query from visibility on screen. |
| Which edit consumes an undo entry | Document | Typed edits and gesture identity. Only the document installs a prepared project and its matching compiled score. A growing kept passage may continue its own revision until a different edit intervenes. |
| Which rack receives a material action | Workspace musical context | The initiating lens, stage and occurrence. An explicit placement identifies the lane. Only an unanchored graph needs to rank candidate readers. |
| Which parameter an action addresses | Focused control resolver | An intent to inspect, automate or learn. Resolve the exact control first and apply the parameter descriptor's capabilities. A stale cable or sampler cannot become an unrelated module's control. |
| Which lens opens | Workspace navigation | A lens kind or explicit subject. Direct keys, pointer, palette, host and radial routes request the same operation. Opening an existing monitor is idempotent. Toggling visibility is a distinct intent. |
| Which shortcut to display | Command bindings | A typed action and its input context. The owner returns a formatted shortcut or no hint. Only this owner resolves precedence, modifiers, aliases and radial paths. |
| Which sample becomes ready | Asset catalog | A decoded buffer and a complete module key. Readiness changes for that key only. Take export uses the same host loader without replacing the playing bank. |

- Keep representation and mutation private to the owner. Expose named transitions that perform all related changes together. Restoring focus, for example, resolves a valid subject, updates the cursor, and invalidates only selections whose subject or scope changed.
- Pass a shared borrow for queries and split disjoint mutable borrows for orchestration. Keep a draft or gesture local to its owner. A controller returns typed edits or effects for another owner to apply. It does not borrow its parent, use `Deref` to expose unrelated fields, or retain a second copy of authoritative state.
- Use exhaustive enums for closed sets of commands, ports and owners. Use traits for interchangeable behavior with a real shared contract, such as host I/O or DSP processors. Keep mandatory checks in the owner because a trait implementor can override a default method. Prefer a regular function on a borrowed value for one algorithm. Keep owners independently constructible for behavioral tests.
- Name a single operation for each musical action. A pointer gesture, radial command, MIDI binding, palette entry and host action that promise the same result converge before validation, identity allocation and history. Distinct intentions such as a globally addressed host edit and a visit-local editor gesture carry explicit scope.
- The document checks references and resolves inherited edits. The live session prepares its matching playback window before publication. History advances only after both preparations succeed. The take records accepted changes at their audible boundary. One accepted gesture produces one history entry, including generated identities, rewiring and linked controls. Rejection leaves the original graph and history intact. Derived projections and controller selection never become a second persistence model.

#### Hearing a change before committing

An [in-context trial](docs/spec/lenses-and-interaction.md#trying-a-change-in-the-mix) and a [take selection](docs/spec/material-and-timing.md#keeping-a-performance) both lead to a candidate edit. The workspace supplies the musical subject. The live session owns the take, its recorded timeline and the prepared playback window. The document resolves the legal scope and affected references. The renderer and wire interface consume the resulting projections. Neither reconstructs an edit from displayed labels or a list of sounding notes.

Preview leaves the authored project, history and saved takes intact. A change of scope recomputes the candidate and its consequences. Accept publishes the checked edit through the normal transaction path as one undo step. Cancel releases only the preview. If the source document, referenced objects or captured interval change, invalidate the candidate before acceptance. Never apply it to the new selection or restore an old snapshot over intervening edits.

#### Durable project state

`Document` retains the authored graph and compiled score during a trial. A durable read pairs them with the matching media and current persistable flags. Save, recovery, project inspection over the wire and arrangement export consume this read. Live audition, meters and focused inspection can follow the trial. Changes to saved flags or resolved media can invalidate a persistence snapshot without advancing musical history. The host owns scheduling, atomic publication and retry. Only a successful save establishes the next save destination.

Resolve an edit against the authored song before reading its targets. While the edit is pending, retain the browser, its selection, the sounding window and the matching decoded samples. Rejection returns to the same trial. Acceptance publishes the new sound and retires the trial together. Rewinding during a trial preserves the authored starting point of the next take.

An external operation carries its subject and its authority together. The session issues one native chooser request for the current interaction. The host can display it and return a selection or cancellation once. The session checks the originating sheet, source and destination again before publication. The [persistence contracts](docs/spec/protocols.md#file-choices-and-output-authority) define which writers can replace files.

A location for resolving media carries no implicit permission to replace a file. Document distinguishes an opened destination from a suggested one. An overlay holds the action that a successful save may resume. The active confirmation supplies the same eligible choices to input, hint lookup and button projection. See [project persistence](docs/spec/protocols.md#project-saves-and-recovery).

#### Resource ownership and publication

An incoming song supplies its own asset base. Session search preferences and explicit directory overrides survive a song change. Resolved files and bindings belong to the song that selected them. Startup, interactive Open, external import and history prepare the matching score and live window before publishing a new context. A preset rescan leaves the active filter bank alone.

The durable project supplies the sampler identities and resolved media for a portable bundle. The planner owns local filenames and the rewritten graph. Storage publishes these as a unit. A failed publication leaves the destination intact.

A bounce captures the compiled score and the decoded audio that passed readiness together. Reassigning an instrument or reloading a file cannot change a queued render. The host owns the written file. The sample library publishes its browser entry only when the document and live session accept the sampler assignment. [Generated audio](docs/spec/dsp-and-audio-engine.md#6-recorded-audio-in-the-score) follows this contract for bounces, recordings and processed copies.

Exporting a groove writes an artifact. Applying a groove changes a Filter binding. Loading a bank changes the session lookup table shared by bank-driven filters. Each operation owns its own effects and approval. A successful export alone can never authorize either of the other operations.

#### Identity across deferred work

An authored ID locates an object within its owner. A delayed operation must also establish that the same owner and object have been present continuously. Names, list positions and matching field values cannot establish continuity. The owner supplies an opaque handle when accepting the intent and checks it again before applying the result. These handles stay in memory.

- The document allocates zone numbers within each rack. Undo restores the musical content and preserves the allocation high-water mark. Reordering and renaming preserve an existing zone. Removing it, instantiating a different patch or crossing a document boundary ends its lifetime. Undo cannot reactivate a pending request.
- Capture accepts a completion only for the exact request it armed. The shared sample destination resolves against the authored document after ending any temporary audition. If the target has expired, preserve the written WAV and report its path. Leave the project, sample catalog and history untouched.
- The engine owns the [recording clock](docs/spec/dsp-and-audio-engine.md#6-recorded-audio-in-the-score) and the gate around the live input stream. The host drains the ring and hands the sealed buffer to Capture before writing. Capture owns that buffer until the host publishes the file or the musician confirms discard. A retry grants one new write attempt against the same sound. A terminal Quit takes effect only after all required host operations succeed.
- A lens owns the context behind its projected controls. A sheet owns its mapping from rows to actions. A delayed click must identify the original context and the intended item through release and activation. See [pointer gestures](docs/spec/lenses-and-interaction.md#binding-and-release).

#### Publishing edits and performance changes

An authored revision and the performance heard at a transport step can differ intentionally. A quantized song edit belongs to the document immediately and reaches the performance at its musical boundary. The live window must already include that transition before the document accepts the edit.

1. `Document` validates the candidate project, allocates any new identities locally and prepares its arrangement score. Live mute and solo changes prepare flags and a matching score without creating an undo entry.
2. `LiveSession` stages the corresponding performance and compiles the next window. The candidate shares immutable queued edits until a write requires a private queue. A mixed control gesture, a recorded CC point and its ride release, or one staged group must succeed together.
3. Publish the prepared values before recording newly audible transitions. The take records the starting state and each accepted transition once. A rejected candidate preserves history, pending actions, staging, the last playable window and the journal. Observed hardware time continues independently.
4. A kept passage can extend only its own current revision. Growth waits for the original placement to land and keeps the same undo entry. Each extension reaches the take at the corresponding performance step. A failed extension leaves the previous interval available for retry.
5. Prepare replacement scores before changing documents, crossing document boundaries in history or installing a recovered snapshot. A failed take write keeps the performance available for explicit recovery. See [take persistence](docs/spec/protocols.md#take-persistence-and-recovery).

Capture tracks each keyboard key or MIDI channel and note separately. Every press can retrigger. Shared pitches on one rack sound until their last owner releases. The host publishes attacks and releases in order, including when several actions merge into one outcome. Losing the MIDI stream releases its claims while a physical keyboard hold survives. Account for dropped input events at their position in the stream. Recording remains visibly incomplete after a gap.

The host enumerates hardware away from the GUI and audio callback. Capture owns the distinction between an intentionally disabled MIDI port, a connected port and a missing port that may return. A lost input releases its held notes against their original racks. Feedback reflects the active output connection. The standalone `cadence-midi` controller exercises this contract through the operating system with the same messages a physical controller can send.

### 3.2 Self-Contained Lenses & `FocusContext` / `HoverContext`
- The workspace centers on **five primary Lenses** (**`Score`**, **`Material Rack`**, **`Sound Rack`**, **`Mixer`**, **`Map`**) plus focused utility Lenses (`Orbit`, `Sample`, `Macros`, `Launchpad`, `Take`, `Devices`, `Output`).
- Each open tiled **Lens** **owns its own typed viewport, scroll, zoom, tab, edit scope, and selection state**. Switching focus between tiles changes only the active tile ID — **never unpacking or repacking focused state into global `App` fields**.
- Lenses expose a uniform **`FocusContext` / `HoverContext`** query carrying `(visit/occurrence, lane, entity: Option<EntityRef>, param: Option<ParamRef>, step, musical_scope)` so `Follow`/`Pin`, cross-highlighting (`Uses N`, `Compare`, `Trace step`), and global verbs (`Rename`, `Delete`, `Audition`, `Reset`, `Bind`, `MIDI Learn`, `Quantize`) compose cleanly without deck-specific switch ladders.

#### Input and command ownership

A binding maps an input gesture to a semantic action. The binding resolver also answers the inverse query for the current responder. A consumer requests the hint for a verb such as `FocusDeck(DeckKind::Pattern)`. It never needs the character, key code, modifier spelling or radial tag. Contextual hints omit intercepted actions. The palette resolves its invoking context before taking focus. Help names the context it documents. A missing binding yields no label.

Commands shared by shortcuts, the palette and radial menus have one identity. A context-sensitive operation such as Save As resolves the same destination for its shortcut and its execution. A menu entry can supply a captured subject and a label. The operation determines its consequences, including whether the menu should warn about destructive effects. Typed host actions and hardware controls enter the same subsystem operation when they request the same change.

Interactive surfaces project current values and available commands. Selection follows the command and its subject across refreshes. If the target or meaning changes during a gesture, cancel that gesture. Submit the resolved intent to its owner. A later change of focus cannot redirect it.

The active overlay owns its input. Only its top frame can accept, cancel or dismiss that interaction. A result can return only to the exact frame that requested it, even if the user opens an identical sheet in the meantime. Closing a frame restores the suspended context, including any eligible preview. An audition or a held note releases its original destination even if focus has moved.

A tile can retain its ID while changing subject or lens. Navigation retires the previous hover. Redrawing under a stationary pointer cannot reclaim keyboard focus. A held marking gesture belongs to one opening of one ring. Hover updates preserve that identity. Entering a child, returning to a parent or reopening an identical menu invalidates the old release.

#### Occurrence, selection and hardware context

A placement retains its identity across the audible segments created by Silence, pickup overlaps and conductor changes. A lens binds to an occurrence and a clock as well as a node. Graph navigation preserves this context. A pin freezes the inspection target. Edit scope determines the recipients. Opening Sound Rack or Mixer from a pinned Material Rack follows that occurrence’s destination even when Score is on another use of the same source. A gesture addresses the initiating tile and precise voice, including repeated pitches at different offsets. Group changes use one bounded delta across the selected voices and commit together.

Workspace resolves the addressed Material Rack once for each operation. A held occurrence supplies the reader, conductor and instrument for projection, audition and input. Only a definition opened independently can choose among readers. A lost occurrence cannot silently change the write scope or redirect sound. Core owns the musical clock and pitch calculations shared by playback and recording. Capture owns the identity and lifetime of each attack.

Every viewport operation resolves a concrete tile before changing its state. Keyboard framing follows focus. Pointer gestures carry the hit tile, lens and relevant subarea directly. Neither route may transfer focus to deliver a viewport change. A gesture on a sheet belongs to that opening of the sheet. Pointer motion alone restores hover targeting after keyboard navigation.

The GUI reports capacity for each visible tile using the same scaled geometry as painting and hit testing. Hidden siblings retain their position. Mixer pins hold the addressed rack, Bank tiles keep their own filter and launch cursor, and each Macros tile owns its dial and binding selection. Transport and authored controls remain shared.

A step query borrows the song and the musical context of the addressed Lens. Copying, transposing or moving a phrase resolves source and destination pitches at their respective steps, including across a conductor change. Reading an arbitrary step never moves the editing cursor. The Lens owns the bounded cursor, voice, source, marquee and pitch range locked for an edit. A change of subject or edit scope invalidates incompatible selection state.

The header has two stable rows. Navigation history occupies a fixed region of the footer. Direct lens keys keep their meaning independently of the workspace presets. The detailed interaction rules live in [Lenses and interaction](docs/spec/lenses-and-interaction.md) and [Design system](docs/spec/design-system.md). Active audio metadata comes from the running device and snapshot. Only the engine reports stateful modulator signals, callback load and overruns. A stopped score preview can predict a deterministic curve without claiming a measured value.

### 3.3 Composable `OverlayStack` Primitives (Zero Bespoke Modal Loops)
Everyday creation is **zero-modal** (direct clicks, double-click to create/place, inline `+ Lane` / `+ New`, compact single-line `InlineRename`). Every remaining overlay composes from **three reusable primitives** on `OverlayStack` instead of per-modal state machines or flattened multi-pane draft wizards:

1. **`FilterPicker<T>`:** Searchable filter list with category tabs, keyboard + wheel/pointer scroll, and optional revision-guarded **`PreviewSession`** (transactional live audio preview with guaranteed zero-trace rollback on cancel, rejecting stale rollback if revision diverged). Powers Action Palette, Preset Browser, Groove Browser, Sample Browser, Entity/Param Pickers, and File Hub browsing.
2. **`PropertySheet` / `InlineEntry`:** Driven directly by `ParamSpec` / typed field descriptors (scalar, toggle, choice, entity reference, validated text) — sharing the exact same parsing, validation, and formatting rules as inline controls. Powers Song Properties, Settings, inline exact value/rename entry, and compact configuration sheets (e.g., Export/Bounce/Record).
3. **`OverlayCard` / `Confirm`:** Lightweight non-scrolling cards (`Confirm` with target-aware save/discard actions — distinguishing project saves from take saves — `Help`, `Inspect`, and `Radial` marking menus).

### 3.4 Complete `Theme` Token Surface & Shared Scene Primitives (`cadence-gui`)
- **All visual tokens live exclusively on `&Theme`:**
  - `surface` (L0–L4 elevation), `glass`, `border`, `text`, `accent`, `meter`, `tracks` (zero hardcoded RGBA anywhere else).
  - **`font: FontTokens`** — scaled 6-step ramp (`title`, `body`, `small`, `caption`, `micro`, `nano`); **arithmetic on font sizes (`font.small - 1.5`) is forbidden**.
  - **`space: SpaceTokens`** — scaled spacing rhythm (`xs`, `sm`, `md`, `lg`, `gap`, `row_h`, `pill_h`) derived from `UiMetrics` (never inventing freehand `3.5`/`4.5`/`6.0 * s` formulas per file).
  - **`radii`, `stroke`, `glow`, and semantic tint/dim helpers** — polarity-aware across `CadenceDark`, `MidnightNeon`, and `StudioLight` (replacing arbitrary `dimmed(c, 0.37)` and freehand alpha/glow floats).
- **Shared scene primitives live once in `crates/gui/src/widgets/`:** `RotaryDial`, `Pill` / `PillStrip`, `ControlRow` / `ScrollList`, `StereoMeter` / `GrMeter`, `Oscilloscope` / `SampleWaveform`, `ResponsePlot`, `TimeGrid`, `CableGraph`, `OverlaySheet`, and `RadialHalo`. Lenses compose these primitives rather than re-drawing raw quads or re-implementing dials, meters, or grouped-list rows.
- **One scaled `Geometry` per Lens:** Each complex Lens computes one `Geometry::compute(area, theme)` struct shared by rendering and co-emitted `HitMap` regions so measurement, rendering, and hit-testing cannot drift across `85%`–`150%` `ui_scale`.
- **3-layer `DisplayList` with scoped clipping:** `Base → BaseFloat → Overlay` emitted in exact painter's order. Clip stack manipulation is exposed strictly through a scoped `dl.with_clip(rect, |dl| ...)` closure so unbalanced clips are impossible to construct.

### 3.5 Strict `FrameView` + `HitMap` → Domain Pointer Boundary
Domain-specific pointer operations (`MaterialOp`, `ScoreOp`, `MixerOp`, `ChainOp`, `ControlOp`, `DragOp`, `LensOp`, `PerformanceOp`, `OverlayOp`) enter `App` through matching narrow `pointer_*` methods rather than a single catch-all dispatcher. Graph, voice, and sample controls that refer to a projected row or waveform bind to a `LensSource` from the originating frame. The hit map records one handle per visible source. The controller re-checks the source, current subject, and gesture lifetime on dispatch; sample edits bind the decoded audio identity as well. Each drag handler (`pointer/motion/*.rs`) is pure — it takes motion, the frame, and the hit map without borrowing `&mut App` and emits narrow step intents for the pointer coordinator to dispatch. The session boundary owns gesture history, error feedback, viewport synchronization, and follow policy. A target resolved during hover is provisional; drop targets are re-resolved on release and validated against the live document before accepting an edit.

- `cadence-gui` renders from immutable `(&FrameView, &Theme)` and co-emits typed `HitTarget` regions into `HitMap`.
- Pointer click, hover, scroll, and drag handlers are **modular per-domain handlers** that read **strictly from `FrameView` + `HitMap`** — without reaching into the session or document for additional decisions.
- All interaction constants (drag sensitivities, deadzones, slop, zoom step, snap thresholds) live in one authoritative table (scaled by `ui_scale` for screen-space distances) and all musical/parameter bounds come directly from `cadence-core` domain constants.
- Every state mutation flows through domain-scoped `App` entry points (`pointer_*`, `view`, `live`, `studio`) with explicit `begin_drag`/`end_drag` bracketing for undo coalescing.

---

## 4. Rust ownership and type contracts

Each invariant has an owner. Callers receive the smallest interface that lets them request a valid transition or read its result. Cargo limits the crates in scope and Rust checks visibility, types and exhaustiveness at each call site.

1. **Cargo firewalls.** Keep normal dependencies within the [workspace crate boundaries](#workspace-crate-boundaries). The engine owns hardware backends. Test fixtures can use development dependencies without giving production code access to them.
2. **Parse, don't validate (validated newtypes & structural types):** Encode invariants in types (`Bpm`, `EntityName<N>`, `TimeSignature`, `NoteGate`, mandatory `out: OutStrip` field on every `Rack`) with private fields and fallible constructors at the edge so invalid values cannot propagate through memory or require scattered defensive clamps.
3. **Encapsulation through private fields & scoped APIs:** Make low-level escape hatches private (`DisplayList::push_clip`/`pop_clip` private behind `with_clip`; `Color::rgb`/`rgba` private to `theme.rs`; `Document` mutations private behind validated `commit`; `App` sub-controller internals private behind cohesive methods).
4. **Choose the narrowest contract.** Use inherent methods for an owner’s invariants, generic functions for shared algorithms, and traits for polymorphism. Required trait methods enforce the interface. Seal a trait when only its defining module may implement it. Closed command families use exhaustive enums.
5. **Exhaustive `match` without silent `_ =>` catch-alls:** On closed domain enums (`ParamRef`, `EntityRef`, `ModuleKind`, `EffectKind`, `TransformOp`, `ConfirmAction`), match exhaustively so introducing a new variant forces every consumer (compiler, undo coalescer, MIDI feedback, radial builder, visualizer) to handle it explicitly.
6. **Single metadata tables for sibling variants:** Drive range, unit, formatting, parsing, nudging, and capability queries from one declarative table per enum (`ParamSpec`, `ChoiceEnum`, `Binding<Command>`) instead of duplicating parallel `match` arms across files.
7. **Runtime contracts.** Box large audio structures (`MixerEngine`, voice pools, delay lines and active effects). Exercise allocation and drop behavior on the audio thread, processor and voice combinations, and signal integrity. Check rendering at 85%, 100% and 150% scale in dark and light themes.
