# Ownership review

**Feature freeze in effect.** Work on safety, correctness, ownership, consolidation and verification. Hold feature additions, interaction redesigns, cosmetic work and release preparation. A missing or inaccurate command hint is a correctness defect.

**Active owner — Document and persistence.** Save, recovery, takes, bundles, import and groove export have [behavioral evidence](#protect-saved-work). Next review the lifetime of previews and file-dialog requests across command dispatch, then remaining writers including Rack presets, MIDI profiles, WAVs and stems. Keep the ownership review open until the [App](refactor/app.md#document-and-persistence) and [host](refactor/host.md#startup-host-io-and-recovery) handoffs are resolved.

This is a temporary working record for the checkout at [682e5f9e](https://github.com/cadencefm/cadence/commit/682e5f9e9e192b163e8a419ec51ba169b851f2c5) and subsequent changes. [Architecture](ARCHITECTURE.md) and [specifications](docs/spec/) describe stable contracts. [Issues](https://github.com/cadencefm/cadence/issues) track public work. Record local implementation decisions, open risks, ownership and verification here. Keep API declarations, key assignments and numeric values with their code owners.

## Coverage

The baseline included 517 Rust files. The current inventory includes 524. Each list also includes relevant manifests and supporting inputs. A file can participate in several workflows. Review the complete file in its home list and reference that entry from other work.

| File list | Current Rust files | Decisions to follow across owners |
| --- | ---: | --- |
| [App](refactor/app.md) | 229 | Authored versus audible state, input routing, workspace, edits, capture, catalogs and projections |
| [Core](refactor/core.md) | 79 | Valid domain values, musical time, graph evaluation, parameter precedence, DSP and storage primitives |
| [Formats](refactor/formats.md) | 31 | Bounded conversion, validation, references, resource roots and lossless persistence |
| [Engine](refactor/engine.md) | 32 | Real-time publication, voice lifetime, routing, recording, devices and offline equivalence |
| [GUI](refactor/gui.md) | 110 | Display and input from one frame, geometry, command visibility and hit identity |
| [Host, tools, examples and integration](refactor/host.md) | 43 | File authority, hardware and protocol adapters, factory inputs, public workflows and verification |
| [Bindings and hints](refactor/bindings.md) | Cross-cutting | Every responder, effective gesture, displayed action, activation path and lifetime |

## Working method

1. **Claim one owner and one decision.** Record the reviewer, base revision, files and shared interfaces in the relevant section. Coordinate dependencies before parallel edits. Work through every file in the group, including inline tests, macros, feature gates and platform paths. Follow calls into other crates immediately when they decide the same thing.
2. **Review every responsibility.** Identify authoritative state, allowed readers and writers, inputs, outputs, validity, failure, cancellation and lifetime. Trace construction, mutation, history, projection and external effects. Check sibling variants, hidden defaults, unit conversion, duplicated matches, bounds, copies, stale references, unbounded work and real-time reachability. Apply the [binding review](refactor/bindings.md) to every producer and consumer.
3. **Make competing implementations impossible where Rust permits.** Prefer a private owner method for mandatory transitions, a pure function for a shared calculation, a validated type for units and invariants, and an exhaustive enum for closed choices. Use a trait for genuinely interchangeable implementations. Keep translations at the edge. Name policy at its owner. Leave obvious arithmetic local. Delete redundant paths and migrate their callers together.
4. **Verify the consequence.** Record the original reproduction or risk, then exercise acceptance and rejection through public interfaces. Inspect the saved bytes, heard result, rendered frame or actual user action as appropriate. Include affected sibling routes and the combined [verification gates](AGENTS.md#4-verification-gates-before-completing-work). Carry hardware limitations and pending checks forward.
5. **Update the ledger in the change.** A blank box means open, including partial review. Append a short note to the group for each outstanding decision. Check a file only after reading it in full, resolving its ownership defects and verifying affected consumers. A sound file needs only the review evidence. A single fix, green suite or file count cannot close a group. Track moves, deletions and additions with Git's file list and diff. Reopen affected entries when a contract changes.

**A working reproduction and a closed ownership review are separate decisions.** For each finding record the file and symbol, reviewer and revision, owning transition, consumers, consequence, evidence and any remaining bypass. A repaired behavior can be recorded as verified while the file and subsystem stay open. For every temporary exception, name the responsible owner and the condition for deleting it. Revisit all open dependencies before retiring a group.

## Work order and open evidence

Each item is a starting point for the indicated owner. Continue through the rest of its file list even when the reported example works. Line references describe the baseline. Update the linked operation when it moves.

### Protect saved work

Codex reviewed the following decisions on `codex/ownership-review` from 682e5f9e. Evidence pertains to the indicated workflows. The boxes track the remaining structural work.

- [ ] **Durable state.** [Document](crates/app/src/document/persistence.rs#L143) supplies the committed graph, score, media, flags and persistence identity. [RecoverySync](src/host/recovery.rs#L26) accepts the durable read. The visible editor auditioned Reese over Saw, muted Lead, cancelled and muted Bass. Both recovery files retained the original rack at revision zero. The second included both mutes and matched the subsequent Save. [Disk tests](src/host/recovery.rs#L151) cover retry, replacement, exit, unopened recovery and conflicting sample names. **Still open** — review preview lifetime during all concurrent edits, save failure paths and recovery when external banks or catalog-only samples are unavailable.
- [ ] **First Save.** [Document decides authority](crates/app/src/document/persistence.rs#L58). [File Hub](crates/app/src/file_hub/mod.rs#L294) retains an approved continuation only for the original sheet. [Startup tests](tests/integration/cli.rs#L99) and [interactive cases](crates/app/tests/app_integration/file_hub_and_assets.rs#L59) cover collisions, rejection, retry and same-song Undo after Save As. Verified an existing suggestion stayed intact in the visible editor. **Still open** — review all remaining producers of file dialog requests, delayed file chooser identity, aliases and separate asset write policies.
- [ ] **Named takes.** [Retention](crates/core/src/store.rs#L677) verifies automatic journal identity. Two isolated CLI sessions sharing the project directory kept a named save byte-identical after 21 subsequent seals. The 20 managed journals remained and the named save rendered 42,353 frames at 24 kHz. [Tests](crates/app/tests/app_integration/take_workflow.rs#L603) include replacement, failed cleanup and retry. **Still open** — review remote discard authority, unsupported filesystems and the remaining take selection and arming boundary. See [#88](https://github.com/cadencefm/cadence/issues/88) and [#83](https://github.com/cadencefm/cadence/issues/83).
- [ ] **Bundle publication.** [Disk](crates/formats/src/bundle.rs#L51) and [memory](crates/app/src/host_io.rs#L491) publish the same prepared media plan. File Hub collected all nine Afterglow samples. A second save refused the occupied folder and preserved every file. The relocated bundle and original rendered byte-identical eight-bar WAVs at 48 kHz. [Tests](tests/integration/asset_readiness.rs#L59) cover preview, missing sources and colliding names. **Still open** — test removable volumes, abrupt termination and replacement of source media during a copy.
- [ ] **Incoming assets.** [Session preparation](crates/app/src/apply/session.rs#L17) resolves incoming resources before conversion. [Synthetic ReBirth](tests/rbs_import.rs#L292) produced the same PCM at 12 kHz through CLI, typed import, File Hub and history with different preceding kits, samples and automated filter banks. [Directory checks](tests/integration/external_presets.rs#L46) cover explicit roots and preset rescans. **Still open** — review explicit preset identity, rejected edits during preview and the parallel import metadata and disabled-format paths. See [#92](https://github.com/cadencefm/cadence/issues/92).
- [ ] **Groove files.** [File Hub](crates/app/src/file_hub/browse.rs#L198) recognized a two-slot bank named `nightfall.json`. Exporting the Music Filter wrote only its requested groove, preserved the external file and left the graph at revision zero. [Approval checks](crates/app/src/groove_browser/export.rs#L281) reject stale input and changed banks. [Bank reload](tests/integration/asset_readiness.rs#L165) preserves the active table on a corrupt default. **Still open** — close the competing writer interval on existing files and resolve external slot identity across project, bundle and take replay. Keep broader bank features deferred.

### Resolve the initiating subject and command

- [ ] **Audition.** A repeated degree-one phrase in C under a D visit should play MIDI 62 on rack 10. [Enter](crates/app/src/preview.rs#L876) played MIDI 60 on another reader's rack 11 while navigation opened rack 10. Use the [workspace occurrence](crates/app/src/workspace/subject.rs#L101) and voice order for audition, editing and navigation. Check unanchored definitions, pinned twins and invalidated targets.
- [ ] **Focus and targeting.** Review [target selection and focus transfer](refactor/bindings.md#target-selection-and-focus-transfer) together. Fit can activate the tile under the pointer. With the pointer stationary over Bass and focus switched to Material Rack, [pinch and wheel](crates/gui/src/pointer/scroll.rs#L106) also targeted different subjects for the next mute. Resolve the common ownership question before changing individual verbs.
- [ ] **Staging.** After changing tempo and staging a mute, keyboard Undo unstaged while [palette Undo](crates/app/src/palette.rs#L1514) reverted tempo. [Clear all](crates/app/src/perform.rs#L270) reported success while the staged mute still fired. Review could fire directly and a missing lane was accepted. Trace validation, effective state, promised action, landing and take recording together.
- [ ] **Every binding and hint.** Complete the [context matrix](refactor/bindings.md) alongside each subsystem, including intentionally unbound and shadowed actions. Confirm the user sees the right action and that invoking it reaches the same owner. Do this before treating any UI adapter as reviewed.
- [ ] **MIDI.** MiniLab CC28 at neutral moved the selection. Learned CC107 changed Waveform and started playback. Compare [matching](crates/app/src/midi/mod.rs#L262) and [dispatch](crates/app/src/midi/dispatch.rs#L327) with core decoding. Verify priority on the learned channel, unaffected channels, pickup, remembered loops and held notes during loss. See [#85](https://github.com/cadencefm/cadence/issues/85) and [#86](https://github.com/cadencefm/cadence/issues/86).
- [ ] **Recording.** At 44.1 kHz in and 96 kHz out, 44,100 captured frames showed 0.5 seconds in the [header](crates/app/src/view/mod.rs#L820) and 1.0 in [Devices](crates/app/src/view/midi.rs#L949). Verify one input clock. Compare compensation during arming and finalization with a known impulse. The audible timing discrepancy remains unproven. See [#84](https://github.com/cadencefm/cadence/issues/84).

### Complete every subsystem

- [ ] Finish the [session and owner review](refactor/app.md) one responsibility at a time. Keep necessary cross-owner publication in the facade. Make competing access paths inaccessible to siblings.
- [ ] Complete the core, formats and engine inventories, following every public query and mutation into its consumers. In particular compare graph traversal, parameter precedence, effective clocks and DSP math.
- [ ] Complete GUI, host, tool, fixture and integrated reviews. Verify actual user workflows after the affected structural changes. Record unresolved product questions separately from defects.

## Initial findings

Partial work on the review branch. These checks leave the containing files open.

- [Normalization](crates/app/src/action.rs#L20) supplies the operation and displayed target for palette, picker and radial. Header inspection confirmed PCM16 for master, take export and Voice Rack stems. Recording writes PCM24. Host export uses the core stereo RMS calculation.
- [Radial eligibility](crates/app/src/radial/mod.rs#L857) uses the typed petal role. Direct and nested menus retain exact entry and reset. Keyboard and pointer attempts to bind the binding target stay in the same ring.
- [Mixer strips](crates/app/src/workspace/mixer.rs#L9) borrow channels in one order. [Dynamics selection](crates/app/src/view/mixer.rs#L50) compares current reduction, held reduction and limiter priority. Scrolling preserves a neighbor on each side once two interior positions fit. HOT and reduction readouts use half a tenth of a dB. This affects near-tie selection and near-zero labels only. Audio gain and clip detection are unchanged.
- The [scrolled Mixer capture](crates/gui/tests/gpu/mixer_and_metering.rs#L222) previously showed an Effect. Verify actual Mixer focus, selected strip, scroll and viewport dimensions before comparing dark and light frames. The [compressor peak label](crates/gui/src/decks/effect/mod.rs#L373) can still truncate at 1440 × 860. Leave text fit for the shared geometry review.

## Branch checkpoints and retirement

Commit each verified implementation and its review evidence on this feature branch. Push the branch and compare the remote head with the local commit. The first integrated implementation checkpoint is [9b1d2978](https://github.com/cadencefm/cadence/commit/9b1d2978ef8b7a00d0d14e68c4e593d185cfb78d).

Retire this ledger when every file and applicable interaction has evidence, destructive cases are safe, competing decisions have been consolidated, and the combined workflows pass. Review remaining risks and any requested deferrals explicitly with the maintainer. Keep durable contracts in the architecture and specs and outstanding product work in Issues. Before opening a pull request into main, remove this file, its companion lists and the temporary freeze instruction in AGENTS together. Keep the standing engineering rules. No line-count, file-size or match-arm target governs completion.
