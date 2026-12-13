# cadence-app

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to [crates/app](../crates/app/). Start with the [session contracts](../ARCHITECTURE.md#31-session-ownership-and-coordination). Trace typed requests through the owning state and back to the immutable frame. Cross-check every command-producing or consuming file against the binding review.

## Session boundary

**Ownership review from 41339bb7.** Defining `App` at the crate root let every module reach its fields. [The session facade](../crates/app/src/controller.rs) now composes three controllers and coordinates the asset catalog, feedback and injected `HostIo`. The crate root re-exports the public entry points. Views and drafts can read session projections and request operations without receiving a mutable controller.

| Owner | Private state | What to verify |
|---|---|---|
| [Editor](../crates/app/src/controller/editor.rs) | Workspace, overlays and input | A change of focus, sheet or gesture cannot redirect the next edit. |
| [Playback](../crates/app/src/controller/dispatch/playback.rs) | Document and live session | Accepting or rejecting an edit keeps the authored project, performed score, history and take consistent. |
| [Hardware](../crates/app/src/controller/hardware.rs) | Preferences and capture | Reconfiguration preserves the identity and lifetime of active inputs and held notes. |

**Still open.** Rust privacy also grants access to descendants of the owning module. Check which operations inside each controller still reach across its children, which should accept a narrower receiver and which genuinely coordinate multiple owners. Trace the callers of every newly exposed operation. Verify failure and cancellation across the editor, playback and device handoffs.

The [facade](../crates/app/src/controller.rs#L9) retains injected I/O, assets and feedback. Browser and playback paths both use the catalog. Trace preview, decode completion, cancellation and project replacement into one publication decision. Confirm a stale decode cannot replace the bank of a different project. The host trait is implemented by concrete hosts. Shared ownership of a host no longer requires a parallel implementation forwarding every method.

- [ ] [`Cargo.toml`](../crates/app/Cargo.toml)
- [ ] [`src/lib.rs`](../crates/app/src/lib.rs)
- [ ] [`src/controller.rs`](../crates/app/src/controller.rs)
- [ ] [`src/controller/editor.rs`](../crates/app/src/controller/editor.rs)
- [ ] [`src/controller/dispatch/playback.rs`](../crates/app/src/controller/dispatch/playback.rs)
- [ ] [`src/controller/hardware.rs`](../crates/app/src/controller/hardware.rs)
- [ ] [`src/generation.rs`](../crates/app/src/generation.rs)
- [ ] [`src/host_io.rs`](../crates/app/src/host_io.rs)
- [ ] [`src/state.rs`](../crates/app/src/state.rs)
- [ ] [`src/feedback.rs`](../crates/app/src/feedback.rs)

## Document and persistence

`Document` owns the durable project, flags, media context, revision, identity, history and save authority. See [the workflow evidence](../REFACTOR.md#protect-saved-work). The projection in `src/controller/dispatch/playback/document/persistence.rs` borrows the authored score and corresponding resolved samples. The browser retains a selection and revision guard. The audible trial lives separately in Document.

**Remaining checks.** Trace every public constructor and project publication through undo, replacement, growth of kept ranges and a queued performance. Check the save acknowledgement after locator rebasing against live playback and take replay. Verify media paths when a volume disappears or a locator cannot be expressed relative to the destination. Check all delayed approvals against the originating document and sheet. File Hub, sample, preset, bundle, groove and export destinations each need an explicit write policy. Keep the section open until every caller routes through its owner.

- [ ] [`src/controller/dispatch/playback/document.rs`](../crates/app/src/controller/dispatch/playback/document.rs)
- [ ] [`src/controller/dispatch/playback/document/identity.rs`](../crates/app/src/controller/dispatch/playback/document/identity.rs)
- [ ] [`src/controller/dispatch/playback/document/persistence.rs`](../crates/app/src/controller/dispatch/playback/document/persistence.rs)
- [ ] [`src/controller/dispatch/playback/document/preview.rs`](../crates/app/src/controller/dispatch/playback/document/preview.rs)
- [ ] [`src/confirmation.rs`](../crates/app/src/confirmation.rs)
- [ ] [`src/controller/dispatch/playback/assets/publication.rs`](../crates/app/src/controller/dispatch/playback/assets/publication.rs)
- [ ] [`src/controller/dispatch/playback/assets/publication/tests.rs`](../crates/app/src/controller/dispatch/playback/assets/publication/tests.rs)
- [ ] [`src/controller/editor/file_hub/actions.rs`](../crates/app/src/controller/editor/file_hub/actions.rs)
- [ ] [`src/controller/editor/file_hub/browse.rs`](../crates/app/src/controller/editor/file_hub/browse.rs)
- [ ] [`src/controller/editor/file_hub/dialog.rs`](../crates/app/src/controller/editor/file_hub/dialog.rs)
- [ ] [`src/controller/editor/file_hub/export.rs`](../crates/app/src/controller/editor/file_hub/export.rs)
- [ ] [`src/controller/editor/file_hub/mod.rs`](../crates/app/src/controller/editor/file_hub/mod.rs)

## Typed actions

**Dispatch boundary from 61c7be39.** Codex started by making command implementations inaccessible to their former callers. [App::apply](../crates/app/src/controller/dispatch/mod.rs#L332) accepts a closed command whose contents can be constructed from a public action or an internal request. Only the dispatch subtree can execute [Studio commands](../crates/app/src/controller/dispatch/studio.rs), [radial commands](../crates/app/src/controller/dispatch/menu.rs), [document writes](../crates/app/src/controller/dispatch/playback/document.rs#L785), [history](../crates/app/src/controller/dispatch/playback/document.rs#L1721) or [headless advance](../crates/app/src/controller/dispatch/playback/perform.rs#L560). The editor owns post-edit selection. Receipt of a device observation remains distinct from a request to change playback.

**Combined verification from 61c7be39.** Both strict Clippy configurations, formatting, the release build and 1,827 workspace tests passed. The projection timing case passed separately. Debug engine passed 140, minimal CLI passed 12, release audio passed 11 and both selected Metal suites passed. Inspected a dark live stage and light mixer radial. In the release editor, keyboard, palette and typed Undo all kept a tempo edit when removing a staged mute. Pointer, key and typed Discard dismissed review without publishing the mute. Unstaging preserved the Reese trial. Playback queued Bass and Motion at step 16 and landed both at bar 5. Palette and socket Drive patches matched. An unknown kind left the revision unchanged. The clean project and flags matched after Undo and Stop.

**Navigation review from c64ec17e.** Codex removed the public deck entry points. [Dispatch](../crates/app/src/controller/dispatch/navigation.rs) resolves a lens against its current context. An explicitly named object uses the same [selection action](../crates/app/src/controller/dispatch/mod.rs#L436) from the host, Palette, graph or menu. Opening a lane in Score and inspecting its Sound Rack remain distinct. [Workspace](../crates/app/src/controller/editor/workspace/tiles.rs#L588) admits a named deck before applying its selection and recording one return point. Macro links, graph visits and controls share the addressed macro command. [Public workflows](../crates/app/src/controller/dispatch/tests.rs#L607) use typed commands and real text input.

**Commands from b6bcc292.** Codex migrated cursor, group, clipboard, confirmation, browser and host callers. [App::apply](../crates/app/src/controller/dispatch/mod.rs#L332) admits typed commands. Only the dispatcher can construct their execution context. A sealed command family allows an infallible cursor move, a portable bundle report and an ordinary session outcome to share dispatch. A caller cannot execute a cursor or note field on a bare mutable session.

- [Workspace cursor](../crates/app/src/controller/editor/workspace.rs#L50) resolves the addressed lens. Lane selection preserves horizontal Follow. Deliberate time movement suspends it. Reconciliation after playback or a committed edit keeps its own position. GUI, app, tool and host fixtures use typed commands.
- [Placement visits](../crates/app/src/controller/editor/workspace/tiles.rs#L437) resolve the requested visit, lane and step and admit the destination before publishing cursor, history or Follow changes. A pointer hit must still name the winning block. Explicit Silence can reveal the material underneath. [Post-edit presentation](../crates/app/src/controller/editor/navigation.rs#L9) reports an unavailable lens without asking the caller to repeat a committed edit.
- [Group edits](../crates/app/src/controller/dispatch/group.rs#L37) and [clipboard writes](../crates/app/src/controller/dispatch/clipboard.rs) plan against the authored song. The [Score gesture](../crates/app/src/controller/dispatch/playback/document.rs#L958) and the Material gesture use their respective document scopes. Selection follows a successful edit. [Exact notes](../crates/app/src/controller/editor/editing.rs#L411) retain the originating document, lens, scope, occurrence, node, step and voice.
- [Take publication](../crates/app/src/controller/dispatch/playback/perform/take_files.rs#L34) distinguishes a suggested filename, native selection and explicit host destination. [TakeStamp](../crates/app/src/live_session/takes/files.rs#L19) binds approval and outstanding native file choices to both the performance and its event count. An already prepared render retains its immutable snapshot. [Asset publication](../crates/app/src/controller/dispatch/playback/assets/publication.rs#L115) owns replacement approval. [MIDI profile imports](../crates/app/src/controller/dispatch/session.rs#L219) share the File Hub and native request path. [Bundle saving](../crates/app/src/controller/dispatch/session.rs#L196) returns the actual report through the same operation used by the wire command.

**Remaining authority review.** Keep the file entries open until all adjacent responsibilities are checked.

- [Hover selection](../crates/app/src/controller/editor/input/normal.rs#L115) and [picker completion](../crates/app/src/controller/editor/picker.rs#L2154) can still reach other workspace state. Check that an unchanged pointer cannot redirect an unrelated action after a focus change. Follow stale gestures under the [deferred interaction decision](bindings.md#live-projection-and-stable-identity).
- [Document writes](../crates/app/src/controller/dispatch/playback/document.rs#L785) still allow internal callers to assemble edits before dispatch. In particular, review [workflow assembly](../crates/app/src/drafts/commit.rs#L779), [quick placement](../crates/app/src/controller/editor/arrangement.rs#L622) and [paired controls](../crates/app/src/param_ops.rs#L481). Require one planner per named intent and compare scope, preview rejection, coalescing and undo across callers.

Keep serialization at the host. Codex from 2ba2a728 consolidated preview routing in [the exhaustive dispatch](../crates/app/src/controller/dispatch/mod.rs#L436). The shared [authored operation](../crates/app/src/controller/dispatch/playback/document/preview.rs#L118) also covers direct commits, history, browser acceptance, sample landing and automatic growth. [Rejection](../crates/app/src/preview_browser.rs#L304) preserves the trial and its decoded media. [Rewind](../crates/app/src/live_session/clock.rs#L61) keeps the next take free of the trial. **Open** — split the remaining broad command surface by actual owners. Review edits created before commit outside typed dispatch, particularly [parameter plans](../crates/app/src/controller/dispatch/playback/document.rs#L1355) that inspect sampler controls. Verify rejected plans cannot copy a control from a temporary voice or publish a stale selection.
- [ ] [`src/action.rs`](../crates/app/src/action.rs)
- [ ] [`src/controller/dispatch/macros.rs`](../crates/app/src/controller/dispatch/macros.rs)
- [ ] [`src/controller/dispatch/group.rs`](../crates/app/src/controller/dispatch/group.rs)
- [ ] [`src/controller/dispatch/material.rs`](../crates/app/src/controller/dispatch/material.rs)
- [ ] [`src/controller/dispatch/menu.rs`](../crates/app/src/controller/dispatch/menu.rs)
- [ ] [`src/controller/dispatch/mixer.rs`](../crates/app/src/controller/dispatch/mixer.rs)
- [ ] [`src/controller/dispatch/mod.rs`](../crates/app/src/controller/dispatch/mod.rs)
- [ ] [`src/controller/dispatch/navigation.rs`](../crates/app/src/controller/dispatch/navigation.rs)
- [ ] [`src/controller/dispatch/rack.rs`](../crates/app/src/controller/dispatch/rack.rs)
- [ ] [`src/controller/dispatch/sample.rs`](../crates/app/src/controller/dispatch/sample.rs)
- [ ] [`src/controller/dispatch/session.rs`](../crates/app/src/controller/dispatch/session.rs)
- [ ] [`src/controller/dispatch/studio.rs`](../crates/app/src/controller/dispatch/studio.rs)
- [ ] [`src/controller/dispatch/tests.rs`](../crates/app/src/controller/dispatch/tests.rs)
- [ ] [`src/controller/dispatch/playback/transport_actions.rs`](../crates/app/src/controller/dispatch/playback/transport_actions.rs)

## Performance and takes

**Playback authority from 1bfff087.** Codex moved audition routing into [AuditionRequest](../crates/app/src/controller/dispatch/playback/preview.rs#L49). Rack, zone, sample, preset, note and placement gestures share the same source selection and preview lifetime. The [toggle operation](../crates/app/src/controller/dispatch/playback/preview.rs#L240) owns replacement, cancellation and feedback. The [lane operation](../crates/app/src/controller/dispatch/playback/preview.rs#L898) uses the rack directly for an empty lane and propagates errors when an existing part cannot play. [Jam](../crates/app/src/controller/dispatch/studio.rs#L214) coordinates preview rollback and held-note release. [Take selection](../crates/app/src/controller/dispatch/playback/perform.rs#L838), loading, explicit saves and discard are dispatch operations.

[Mix and bypass targets](../crates/app/src/controller/dispatch/mixer.rs#L9) restrict which subjects can receive each switch. [Keyboard targeting](../crates/app/src/controller/editor/input/normal.rs#L460) shares the mute and solo resolver and supplies a target. Dispatch reads the current value. [Live timing](../crates/app/src/controller/dispatch/material.rs#L2320) owns assignment, cycling, reset, bounds and per-field coalescing for transport, settings, properties and wire requests.

**Integrated checks from 1bfff087.** Formatting and both strict Clippy configurations passed. The workspace passed 1,827 tests plus the projection timing case run separately. The debug engine passed 140, minimal CLI passed 12, release audio passed 11 and both selected Metal suites passed. In the isolated release editor, changing launch timing to two bars from Song Properties, the transport radial or the control socket produced identical project data. A pointer toggle reversed a staged keyboard mute on Bass. Fire left the project clean. Jam entered and exited, keyboard Stop returned a socket-started score audition to the song, and typed Stop released the Reese preview note while retaining its browser trial. Cancel restored the original project and flags. The [timing message](../crates/app/src/controller/dispatch/material.rs#L2391) still formats a one-step tolerance as “1 steps”. Keep pluralization with the feedback review.


`LiveSession` prepares transport, overrides, stage, audition and journal changes. [Staging](../crates/app/src/live_session/staging.rs) owns ordered replacement by target, explicit values versus toggles and bulk flag clears. [Landing](../crates/app/src/live_session/changes.rs#L506) resolves the destination visit and prepares the shared boundary. [History](../crates/app/src/controller/dispatch/playback/document.rs#L1721) consumes a pending target before stepping the document. The [review ring](../crates/app/src/controller/editor/radial/mod.rs#L1071) reads the current queue throughout its lifetime.

Journal mutation, retention, allocation, growth and summary caching live under [TakeSession](../crates/app/src/live_session/takes.rs#L24). Check [take publication](../crates/app/src/controller/dispatch/playback/perform/take_files.rs) with suggested, explicit and native destinations. Review the remaining exposed marks, cursor, scrolling and arm state separately. Check landing, retry and keep across a loop and a failed seal.

- [ ] [`src/live_session.rs`](../crates/app/src/live_session.rs)
- [ ] [`src/live_session/changes.rs`](../crates/app/src/live_session/changes.rs)
- [ ] [`src/live_session/clock.rs`](../crates/app/src/live_session/clock.rs)
- [ ] [`src/live_session/song.rs`](../crates/app/src/live_session/song.rs)
- [x] [`src/live_session/staging.rs`](../crates/app/src/live_session/staging.rs)
- [ ] [`src/live_session/takes.rs`](../crates/app/src/live_session/takes.rs)
- [ ] [`src/live_session/takes/files.rs`](../crates/app/src/live_session/takes/files.rs)
- [ ] [`src/live_session/takes/summary.rs`](../crates/app/src/live_session/takes/summary.rs)
- [ ] [`src/live_session/tests.rs`](../crates/app/src/live_session/tests.rs)
- [ ] [`src/controller/dispatch/playback/transport.rs`](../crates/app/src/controller/dispatch/playback/transport.rs)
- [ ] [`src/controller/dispatch/playback/perform.rs`](../crates/app/src/controller/dispatch/playback/perform.rs)
- [ ] [`src/controller/dispatch/playback/perform/take_files.rs`](../crates/app/src/controller/dispatch/playback/perform/take_files.rs)
- [ ] [`src/controller/dispatch/playback/overrides.rs`](../crates/app/src/controller/dispatch/playback/overrides.rs)
- [ ] [`src/controller/dispatch/playback/overrides/keep.rs`](../crates/app/src/controller/dispatch/playback/overrides/keep.rs)
- [ ] [`src/bounce.rs`](../crates/app/src/bounce.rs)
- [ ] [`src/bounce/tests.rs`](../crates/app/src/bounce/tests.rs)

## MIDI and capture

**Open profile policy.** File-backed MIDI imports now submit one request. [Built-in profile selection](../crates/app/src/controller/hardware/midi/deck_ui.rs#L73) still exposes a direct operation taking a flag for clearing learned mappings. The [typed profile command](../crates/app/src/controller/dispatch/session.rs#L233) and the guarded picker have different mapping policies. Preserve explicit selection and require the exact approved profile when clearing user data.

**Note entry from 8d877384.** [Jam and MIDI](../crates/app/src/controller/editor/input/jam.rs#L200) address the attack together. [Recording](../crates/app/src/controller/hardware/midi/record.rs#L277) writes at the requested scope. [Source reads](../crates/app/src/controller/editor/workspace/subject.rs#L337) use the same trace as navigation and require an unambiguous clock. A [recorded chord](../crates/app/src/controller/hardware/capture_session/midi.rs#L29) follows the private copy made by its first note. Tests include delayed inputs, local exceptions longer than the period, wrong visits, live overrides, a different Jam lane, rejected writes, a scope change and a [quiet note](../crates/app/src/controller/hardware/midi/tests.rs#L508). Exercise simultaneous controllers, changed routing between attacks and loop reentry with physical MIDI.

Capture owns source identity, note lifetimes, recording requests and the input clock. Resolve profile and learned mapping precedence per incoming event before dispatch. Exercise CC28 neutral, CC107 overlaps, loop region restoration, disconnect and keyboard overlap.

**Recording from 8adc2c50.** [Capture](../crates/app/src/controller/hardware/capture_session/audio/recording.rs#L45) owns active input and the retained PCM buffer. Restart, project changes, Quit, Panic, retry and discard must preserve unresolved audio. The [progress projection](../crates/app/src/controller/hardware/capture_session/audio/progress.rs#L97) serves three consumers. Check [bar progress](../crates/app/src/view/mod.rs#L817) and [target duration](../crates/app/src/view/sample.rs#L185) across cue offsets, short loops and meter changes. Compare the absolute input timeline with the performed song interval and the placement actually committed.

The full progress module review covers the [three frame consumers](../crates/app/src/view/tests.rs#L3861), [late observations](../crates/app/src/view/tests.rs#L3923), sparse data, mono channels, retained audio and the clock before the first block. Inspected both Metal themes. The separate bar and loop calculations remain with their respective projections.

- [ ] [`src/controller/hardware/capture_session.rs`](../crates/app/src/controller/hardware/capture_session.rs)
- [ ] [`src/controller/hardware/capture_session/audio.rs`](../crates/app/src/controller/hardware/capture_session/audio.rs)
- [x] [`src/controller/hardware/capture_session/audio/progress.rs`](../crates/app/src/controller/hardware/capture_session/audio/progress.rs)
- [ ] [`src/controller/hardware/capture_session/audio/recording.rs`](../crates/app/src/controller/hardware/capture_session/audio/recording.rs)
- [ ] [`src/controller/hardware/capture_session/midi.rs`](../crates/app/src/controller/hardware/capture_session/midi.rs)
- [ ] [`src/controller/hardware/capture_session/notes.rs`](../crates/app/src/controller/hardware/capture_session/notes.rs)
- [ ] [`src/controller/hardware/midi/deck_ui.rs`](../crates/app/src/controller/hardware/midi/deck_ui.rs)
- [ ] [`src/controller/hardware/midi/dispatch.rs`](../crates/app/src/controller/hardware/midi/dispatch.rs)
- [ ] [`src/controller/hardware/midi/feedback.rs`](../crates/app/src/controller/hardware/midi/feedback.rs)
- [ ] [`src/controller/hardware/midi/learn.rs`](../crates/app/src/controller/hardware/midi/learn.rs)
- [ ] [`src/controller/hardware/midi/mod.rs`](../crates/app/src/controller/hardware/midi/mod.rs)
- [ ] [`src/controller/hardware/midi/record.rs`](../crates/app/src/controller/hardware/midi/record.rs)
- [ ] [`src/controller/hardware/midi/tests.rs`](../crates/app/src/controller/hardware/midi/tests.rs)
- [ ] [`src/controller/hardware/devices.rs`](../crates/app/src/controller/hardware/devices.rs)
- [ ] [`src/controller/dispatch/recording.rs`](../crates/app/src/controller/dispatch/recording.rs)

## Resources and trials

**Catalog ownership from 68db54ec.** Codex removed mutable public catalog setters. [Explicit preset supply](../crates/app/src/controller/dispatch/mod.rs#L179) and [rescan](../crates/app/src/controller/dispatch/playback/assets.rs#L443) enter dispatch. [Preset browser](../crates/app/src/controller/editor/preset_browser.rs#L146) rebuilds its rows and retains the selected ID when available. Project relocation and directory changes preserve explicit sources. The [File Hub](../crates/app/src/controller/editor/file_hub/actions.rs#L44) submits the same groove load action as a remote command. [Bank activation](../crates/app/src/controller/dispatch/playback/assets.rs#L483) rejects unreadable or corrupt input before dismissing a trial. [Playback](../crates/app/src/controller/dispatch/playback.rs#L31) shares a single compiled bank between the document and mixer.

**Catalog completion from b6bcc292.** The [save notification](../crates/app/src/controller/dispatch/playback/assets.rs#L430) is private to catalog publication. Only the successful preset writer can reach it. The [directory transition](../crates/app/src/controller/hardware/preferences.rs#L53) issues the preset root change needed to refresh search results. Duplicates, invalid paths and missing removals cannot request a refresh. Native and typed directory entry return the same change effects.

**Still open.** Review selection when a rescan removes a preset, including under nested sheets, with the [deferred identity work](bindings.md#live-projection-and-stable-identity). Check that no hidden browser can accept an outdated item and that changing the library never transfers a held gesture to another item.

**Generated samples from 8f84dd66.** A [prepared file](../crates/app/src/controller/dispatch/playback/assets/library.rs#L21) accompanies a new sampler assignment through the [ordinary edit transaction](../crates/app/src/controller/dispatch/playback/document.rs#L1525). The [bounce and recording cases](../crates/app/src/bounce/tests.rs#L100) both published an extra row before the fix. They now preserve rows, dirty state, audio, Redo and the failed WAV on a decode or live preparation failure. Successful retry publishes one assignment and one additional row. Review the separate [RIFF metadata write](../crates/app/src/controller/editor/sample_deck.rs#L1354), late replacement of file bytes and repeated completion of the same bounce request.

`AssetCatalogs` owns searches, generations and decoded buffers. [SessionSource](../crates/app/src/controller/dispatch/session.rs#L17) prepares the incoming catalog before conversion and [ProjectCatalogs](../crates/app/src/controller/dispatch/playback/assets.rs#L90) supplies the bank for both scores. Check rejected publication and late decode across Open, Undo and Save As. Verify all remaining callers preserve configured, explicit-only and injected catalog semantics.

[Groove export authorization](../crates/app/src/controller/editor/groove_browser/export.rs#L281) checks input, document, bank generation, canonical destination and existing bank contents. Verify file identity between the last read and replacement when another process writes concurrently. Reconcile the [value entry limit](../crates/app/src/controller/editor/value_editor.rs#L1933) with [groove name validation](../crates/core/src/filter_patterns.rs#L175). Verify playback after reopening a song or take whose external slot definitions changed. The file stores slot numbers without bank identity.

- [ ] [`src/controller/dispatch/playback/assets.rs`](../crates/app/src/controller/dispatch/playback/assets.rs)
- [ ] [`src/controller/dispatch/playback/assets/decoder.rs`](../crates/app/src/controller/dispatch/playback/assets/decoder.rs)
- [ ] [`src/controller/dispatch/playback/assets/decoder/tests.rs`](../crates/app/src/controller/dispatch/playback/assets/decoder/tests.rs)
- [ ] [`src/controller/dispatch/playback/assets/library.rs`](../crates/app/src/controller/dispatch/playback/assets/library.rs)
- [ ] [`src/controller/dispatch/playback/assets/waveforms.rs`](../crates/app/src/controller/dispatch/playback/assets/waveforms.rs)
- [ ] [`src/preview_browser.rs`](../crates/app/src/preview_browser.rs)
- [ ] [`src/controller/editor/browser.rs`](../crates/app/src/controller/editor/browser.rs)
- [ ] [`src/controller/editor/preset_browser.rs`](../crates/app/src/controller/editor/preset_browser.rs)
- [ ] [`src/controller/editor/groove_browser.rs`](../crates/app/src/controller/editor/groove_browser.rs)
- [ ] [`src/controller/editor/groove_browser/export.rs`](../crates/app/src/controller/editor/groove_browser/export.rs)
- [ ] [`src/controller/editor/groove_browser/tests.rs`](../crates/app/src/controller/editor/groove_browser/tests.rs)
- [ ] [`src/controller/editor/sample_deck.rs`](../crates/app/src/controller/editor/sample_deck.rs)

## Workspace and musical subject

**Focus from 476a8fe1.** [Activation](../crates/app/src/controller/editor/workspace/tiles.rs#L66) resolves a held Material Rack’s instrument immediately. [Repair](../crates/app/src/controller/editor/workspace/focus.rs#L241) consults the focused lens. The normal key dispatcher no longer repairs selection after a view-only action or an unhandled key. In the [two-reader case](../crates/app/tests/app_integration/material_workflow.rs#L1290) the initial Fit correction kept the right note audible while the shared rack selection still changed. Compare the entire selection before and after a viewport action. Switching layouts must also preserve an inspected upstream stage, and closing a rack must preserve the sound selected for reopening.

**Material context from 8d877384.** [Workspace](../crates/app/src/controller/editor/workspace/subject.rs#L154) distinguishes independent, held and expired subjects. [Conductor resolution](../crates/app/src/controller/editor/workspace/subject.rs#L501) respects Own and Follow on pickups. [Audition](../crates/app/src/controller/dispatch/playback/preview.rs#L770) identifies a definition and its instrument. [Local](../crates/app/src/controller/dispatch/material.rs#L1569) retains an existing pin. Check [layout rebinding](../crates/app/src/layout.rs#L1545) on move, trim, Undo and Redo. A retained absolute step can slip within a moved placement or fall outside it. Verify the intended local phase and refusal of expired targets before closing.

Workspace owns tile visibility, zoom and hover suppression. Inspect each lens state independently, including same-kind twins and Output. Verify Mixer order and scroll use the same borrowed strips for projection and navigation.

- [ ] [`src/controller/editor/workspace.rs`](../crates/app/src/controller/editor/workspace.rs)
- [ ] [`src/controller/editor/workspace/bank.rs`](../crates/app/src/controller/editor/workspace/bank.rs)
- [ ] [`src/controller/editor/workspace/bloom.rs`](../crates/app/src/controller/editor/workspace/bloom.rs)
- [ ] [`src/controller/editor/workspace/focus.rs`](../crates/app/src/controller/editor/workspace/focus.rs)
- [ ] [`src/controller/editor/workspace/graph.rs`](../crates/app/src/controller/editor/workspace/graph.rs)
- [ ] [`src/controller/editor/workspace/macros.rs`](../crates/app/src/controller/editor/workspace/macros.rs)
- [ ] [`src/controller/editor/workspace/material.rs`](../crates/app/src/controller/editor/workspace/material.rs)
- [ ] [`src/controller/editor/workspace/mixer.rs`](../crates/app/src/controller/editor/workspace/mixer.rs)
- [ ] [`src/controller/editor/workspace/rack.rs`](../crates/app/src/controller/editor/workspace/rack.rs)
- [ ] [`src/controller/editor/workspace/sample.rs`](../crates/app/src/controller/editor/workspace/sample.rs)
- [ ] [`src/controller/editor/workspace/score.rs`](../crates/app/src/controller/editor/workspace/score.rs)
- [ ] [`src/controller/editor/workspace/score/marquee.rs`](../crates/app/src/controller/editor/workspace/score/marquee.rs)
- [ ] [`src/controller/editor/workspace/subject.rs`](../crates/app/src/controller/editor/workspace/subject.rs)
- [ ] [`src/controller/editor/workspace/tiles.rs`](../crates/app/src/controller/editor/workspace/tiles.rs)
- [ ] [`src/controller/editor/workspace/viewport.rs`](../crates/app/src/controller/editor/workspace/viewport.rs)
- [ ] [`src/controller/editor/workspace/zoom.rs`](../crates/app/src/controller/editor/workspace/zoom.rs)
- [ ] [`src/layout.rs`](../crates/app/src/layout.rs)
- [ ] [`src/controller/editor/navigation.rs`](../crates/app/src/controller/editor/navigation.rs)
- [ ] [`src/controller/editor/selection.rs`](../crates/app/src/controller/editor/selection.rs)
- [ ] [`src/controller/dispatch/playback/follow.rs`](../crates/app/src/controller/dispatch/playback/follow.rs)
- [ ] [`src/controller/dispatch/playback/preview.rs`](../crates/app/src/controller/dispatch/playback/preview.rs)
- [ ] [`src/controller/editor/arrangement.rs`](../crates/app/src/controller/editor/arrangement.rs)

## Authoring and edits

The initiating lens supplies context and the document validates one edit. Trace new, linked and visit-local changes, group selection, note ends and exact input through a single undo. Compare gate snapping at `src/controller/editor/editing.rs:1324` to `NoteGate`. Verify zone lifetimes across removal, reorder and undo. Compare module creation from presets and empty patches.

**Exact note entry from b6bcc292.** [Capture and submission](../crates/app/src/controller/editor/editing.rs#L411) share the addressed voice and note property owner. Confirming a field after switching node, occurrence, scope or voice must never write to the replacement. Continue the same review for value points, live parameters and structural targets.

- [ ] [`src/controller/editor/editing.rs`](../crates/app/src/controller/editor/editing.rs)
- [ ] [`src/controller/editor/editing/transform.rs`](../crates/app/src/controller/editor/editing/transform.rs)
- [ ] [`src/controller/dispatch/playback/sections.rs`](../crates/app/src/controller/dispatch/playback/sections.rs)
- [ ] [`src/controller/dispatch/clipboard.rs`](../crates/app/src/controller/dispatch/clipboard.rs)
- [ ] [`src/controller/editor/phrase_bloom.rs`](../crates/app/src/controller/editor/phrase_bloom.rs)
- [ ] [`src/controller/editor/phrase_bloom/ghosts.rs`](../crates/app/src/controller/editor/phrase_bloom/ghosts.rs)
- [ ] [`src/controller/editor/rack.rs`](../crates/app/src/controller/editor/rack.rs)
- [ ] [`src/controller/editor/zones/edit.rs`](../crates/app/src/controller/editor/zones/edit.rs)
- [ ] [`src/controller/editor/zones/mod.rs`](../crates/app/src/controller/editor/zones/mod.rs)
- [ ] [`src/controller/dispatch/zones.rs`](../crates/app/src/controller/dispatch/zones.rs)

## Parameter and relationship operations

Control focus resolves a typed target. The descriptor and edit owner decide supported operations, limits, formatting, nudges and commit. Compare graph reachability in `src/controls.rs:305` with scoped core traversal. Check every parameter family with automation, manual gesture, exact entry, reset, MIDI and playback. Keep trim and effective level distinct.

**Parameter review from 41339bb7.** [Parameter operations](../crates/app/src/param_ops.rs#L80) bind the domain descriptor to the active sampler bounds and use the same conversion for normalized input, native values, paired gestures and MIDI pickup. [Duck fields](../crates/app/src/controls.rs#L67) own their control metadata and edit identity. Check the remaining per-family capability matches, especially availability during an audible trial. A rejected edit must preserve the trial and the next controller position.

- [ ] [`src/controls.rs`](../crates/app/src/controls.rs)
- [ ] [`src/controls/focus.rs`](../crates/app/src/controls/focus.rs)
- [ ] [`src/param_ops.rs`](../crates/app/src/param_ops.rs)
- [ ] [`src/param_ops/score.rs`](../crates/app/src/param_ops/score.rs)
- [ ] [`src/controller/editor/macros.rs`](../crates/app/src/controller/editor/macros.rs)
- [ ] [`src/links_ui.rs`](../crates/app/src/links_ui.rs)
- [ ] [`src/controller/editor/value_editor.rs`](../crates/app/src/controller/editor/value_editor.rs)

## Bindings and command projections

**Catalog review from 03e60457.** Codex replaced the separate palette action enum and execution match. The [command catalog](../crates/app/src/commands/available.rs#L101) binds typed subjects and asks the [shortcut owner](../crates/app/src/commands/shortcuts.rs#L365) for a route. [Search and selection](../crates/app/src/commands/palette.rs#L125) return the chosen command to the [editor](../crates/app/src/controller/editor.rs#L488). [Insert metadata](../crates/app/src/commands/inserts.rs) covers each domain effect and supplies the three presentation orders and mnemonics. The workspace passed 1,827 tests, the timing test passed separately and both Clippy configurations, formatting, 140 engine, 12 minimal CLI and 11 release audio checks passed. Keep [live projection](bindings.md#live-projection-and-stable-identity) open. Compare the focused and hovered target when presenting a key path and verify each subject when external edits change focus.

Verify every context in the [interaction matrix](bindings.md). One resolution supplies effective keys and hints. Palette, Help, radial builders and feedback only present available verbs. Follow each displayed command through activation and rejection. Retain intentional context and wire scope differences. Check aliases, transient layers and key-up after focus changes. Trace [keyboard targets and focus effects](bindings.md#target-selection-and-focus-transfer) through Workspace and pointer routing.

- [ ] [`src/commands/available.rs`](../crates/app/src/commands/available.rs)
- [ ] [`src/commands/inserts.rs`](../crates/app/src/commands/inserts.rs)
- [ ] [`src/commands/palette.rs`](../crates/app/src/commands/palette.rs)
- [ ] [`src/commands/bindings.rs`](../crates/app/src/commands/bindings.rs)
- [ ] [`src/commands/browser.rs`](../crates/app/src/commands/browser.rs)
- [ ] [`src/commands/catalog.rs`](../crates/app/src/commands/catalog.rs)
- [ ] [`src/commands/dialog.rs`](../crates/app/src/commands/dialog.rs)
- [ ] [`src/commands/help.rs`](../crates/app/src/commands/help.rs)
- [ ] [`src/commands/mod.rs`](../crates/app/src/commands/mod.rs)
- [ ] [`src/commands/performance.rs`](../crates/app/src/commands/performance.rs)
- [ ] [`src/commands/shortcuts.rs`](../crates/app/src/commands/shortcuts.rs)
- [ ] [`src/controller/editor/input/alt.rs`](../crates/app/src/controller/editor/input/alt.rs)
- [ ] [`src/controller/editor/input/decks.rs`](../crates/app/src/controller/editor/input/decks.rs)
- [ ] [`src/controller/editor/input/jam.rs`](../crates/app/src/controller/editor/input/jam.rs)
- [ ] [`src/controller/editor/input/keyboard.rs`](../crates/app/src/controller/editor/input/keyboard.rs)
- [ ] [`src/controller/editor/input/manipulate.rs`](../crates/app/src/controller/editor/input/manipulate.rs)
- [ ] [`src/controller/editor/input/mod.rs`](../crates/app/src/controller/editor/input/mod.rs)
- [ ] [`src/controller/editor/input/normal.rs`](../crates/app/src/controller/editor/input/normal.rs)
- [ ] [`src/controller/editor/input/overlays.rs`](../crates/app/src/controller/editor/input/overlays.rs)
- [ ] [`src/controller/editor/input/parse.rs`](../crates/app/src/controller/editor/input/parse.rs)
- [ ] [`src/controller/editor/input/prefixes.rs`](../crates/app/src/controller/editor/input/prefixes.rs)
- [ ] [`src/controller/editor/input/responder.rs`](../crates/app/src/controller/editor/input/responder.rs)
- [ ] [`src/controller/editor/input/route.rs`](../crates/app/src/controller/editor/input/route.rs)
- [ ] [`src/controller/editor/input/search.rs`](../crates/app/src/controller/editor/input/search.rs)
- [ ] [`src/controller/editor/input/session.rs`](../crates/app/src/controller/editor/input/session.rs)
- [ ] [`src/keys.rs`](../crates/app/src/keys.rs)
- [ ] [`src/verbs.rs`](../crates/app/src/verbs.rs)
- [ ] [`src/hints.rs`](../crates/app/src/hints.rs)
- [ ] [`src/controller/editor/radial/builders.rs`](../crates/app/src/controller/editor/radial/builders.rs)
- [ ] [`src/controller/editor/radial/exec.rs`](../crates/app/src/controller/editor/radial/exec.rs)
- [ ] [`src/controller/editor/radial/leaders.rs`](../crates/app/src/controller/editor/radial/leaders.rs)
- [ ] [`src/controller/editor/radial/mod.rs`](../crates/app/src/controller/editor/radial/mod.rs)
- [ ] [`src/state/help.rs`](../crates/app/src/state/help.rs)

## Overlays and preferences

**Opening sheets from c64ec17e.** Codex routed Jam, pointer and public callers through Studio commands for Help, Palette, song properties, settings and browsers. [FileHubTarget](../crates/app/src/controller/editor/file_hub/mod.rs#L413) prepares a single sheet with the correct tab, initial row and preview. The [save owner](../crates/app/src/controller/dispatch/playback/document/persistence.rs#L361) alone supplies a pending continuation. The Sample edit picker existed only in test setup and duplicated the Process WAV radial. The GPU suite now enters the radial. Continue auditing row activation and write ownership separately.

The top frame owns choice, focus, text capture, cancellation and typed confirmation results. Review all picker purposes and workflow branches. A row carries the same operation through display and acceptance. Compare chooser, shortcut and direct authoring, including disabled states, stale results, returning from nested sheets and failed configuration writes.

**Draft review from 41339bb7.** Material and workflow drafts handled search, text replacement and navigation independently. [Shared form input](../crates/app/src/drafts/form.rs#L194) now resolves these gestures, and [workflow text fields](../crates/app/src/drafts/workflow.rs#L261) use the same slot for editing and display. [Source rows](../crates/app/src/drafts/form.rs#L333) list compatible Bank material before inline nodes. [Name and span checks](../crates/app/src/drafts/plan.rs#L386) run against the current project. The [property sheet](../crates/app/src/drafts/property_sheet.rs#L156) returns a typed action. [Editor coordination](../crates/app/src/controller/editor/authoring.rs) handles the sheet's origin, errors, sample folder replies and completion.

The placement picker advertised Audition on the New row even though it had no playable source. [Eligibility and dispatch](../crates/app/src/controller/editor/picker.rs#L2091) now resolve the same filtered row. The [placement picker case](../crates/app/src/controller/editor/picker.rs#L2686) checks New, a playable row and cancellation. Section conductor and cable choices carry the original IDs through filtering. [Creation choices](../crates/app/src/drafts/pattern_choices.rs#L57) pair each shortcut and label with the typed operation that [the editor consumes](../crates/app/src/controller/editor/authoring.rs#L16). Effect creation carries the effect kind directly. Searching for distortion can now add Drive without reparsing a search term as an effect identifier.

**Still open.** Check that changing focus or replacing a pinned tile during a [side input swap](../crates/app/src/controller/editor/picker.rs#L2535) cannot redirect the edit to another scope. Exercise a filtered choice that disappears, invalid input followed by correction and a cancelled sample browser. Confirm the sheet, cursor, navigation origin and next edit all refer to the same subject.

- [ ] [`src/state/overlay_identity.rs`](../crates/app/src/state/overlay_identity.rs)
- [ ] [`src/controller/editor/authoring.rs`](../crates/app/src/controller/editor/authoring.rs)
- [ ] [`src/controller/editor/picker.rs`](../crates/app/src/controller/editor/picker.rs)
- [ ] [`src/drafts/commit.rs`](../crates/app/src/drafts/commit.rs)
- [ ] [`src/drafts/form.rs`](../crates/app/src/drafts/form.rs)
- [ ] [`src/drafts/mod.rs`](../crates/app/src/drafts/mod.rs)
- [ ] [`src/drafts/pattern.rs`](../crates/app/src/drafts/pattern.rs)
- [ ] [`src/drafts/pattern_choices.rs`](../crates/app/src/drafts/pattern_choices.rs)
- [ ] [`src/drafts/pattern_view.rs`](../crates/app/src/drafts/pattern_view.rs)
- [ ] [`src/drafts/plan.rs`](../crates/app/src/drafts/plan.rs)
- [ ] [`src/drafts/property_sheet.rs`](../crates/app/src/drafts/property_sheet.rs)
- [ ] [`src/drafts/workflow.rs`](../crates/app/src/drafts/workflow.rs)
- [ ] [`src/drafts/workflow/choices.rs`](../crates/app/src/drafts/workflow/choices.rs)
- [ ] [`src/drafts/workflow/choices/capture.rs`](../crates/app/src/drafts/workflow/choices/capture.rs)
- [ ] [`src/drafts/workflow/choices/mixer.rs`](../crates/app/src/drafts/workflow/choices/mixer.rs)
- [ ] [`src/drafts/workflow/choices/modulation.rs`](../crates/app/src/drafts/workflow/choices/modulation.rs)
- [ ] [`src/drafts/workflow/choices/score.rs`](../crates/app/src/drafts/workflow/choices/score.rs)
- [ ] [`src/drafts/workflow/choices/sound.rs`](../crates/app/src/drafts/workflow/choices/sound.rs)
- [ ] [`src/drafts/workflow/selection_tests.rs`](../crates/app/src/drafts/workflow/selection_tests.rs)
- [ ] [`src/drafts/workflow_view.rs`](../crates/app/src/drafts/workflow_view.rs)
- [ ] [`src/controller/hardware/preferences.rs`](../crates/app/src/controller/hardware/preferences.rs)
- [ ] [`src/controller/hardware/preferences/store.rs`](../crates/app/src/controller/hardware/preferences/store.rs)
- [ ] [`src/state/settings.rs`](../crates/app/src/state/settings.rs)
- [ ] [`src/controller/editor/song_props.rs`](../crates/app/src/controller/editor/song_props.rs)

## Pointer operations

**Viewports from 476a8fe1.** [ViewportTarget](../crates/app/src/controller/editor/pointer/viewport.rs#L32) addresses an active lens or an explicit tile with a scroll surface. [Workspace](../crates/app/src/controller/editor/workspace/viewport.rs#L27) checks explicit addresses before the zoom and pan owners consume them. All pointer consumers, including tests and documentation captures, send typed commands. The [Mixer twins](../crates/app/src/view/mixer.rs#L722) retain distinct chip and bank scroll positions. Verify reused tile IDs after a document replacement and same-kind retargets during a middle drag. Check when programmatic active-lens commands may update a remembered viewport for a closed lens.

A gesture carries its source and target across begin, update, release and cancel. Dispatch semantic intents, including confirmation buttons at `src/controller/editor/pointer/overlay.rs:393`. Recheck release against current identity. Test tile changes, removed items, duplicate subjects, gesture coalescing and stale overlay stamps. Compare viewport intentions with the GUI adapters.

- [ ] [`src/controller/editor/pointer/binding.rs`](../crates/app/src/controller/editor/pointer/binding.rs)
- [ ] [`src/controller/editor/pointer/control.rs`](../crates/app/src/controller/editor/pointer/control.rs)
- [ ] [`src/controller/editor/pointer/drag.rs`](../crates/app/src/controller/editor/pointer/drag.rs)
- [ ] [`src/controller/editor/pointer/gesture.rs`](../crates/app/src/controller/editor/pointer/gesture.rs)
- [ ] [`src/controller/editor/pointer/graph.rs`](../crates/app/src/controller/editor/pointer/graph.rs)
- [ ] [`src/controller/editor/pointer/lens.rs`](../crates/app/src/controller/editor/pointer/lens.rs)
- [ ] [`src/controller/editor/pointer/material.rs`](../crates/app/src/controller/editor/pointer/material.rs)
- [ ] [`src/controller/editor/pointer/mixer.rs`](../crates/app/src/controller/editor/pointer/mixer.rs)
- [ ] [`src/controller/editor/pointer/mod.rs`](../crates/app/src/controller/editor/pointer/mod.rs)
- [ ] [`src/controller/editor/pointer/ops.rs`](../crates/app/src/controller/editor/pointer/ops.rs)
- [ ] [`src/controller/editor/pointer/overlay.rs`](../crates/app/src/controller/editor/pointer/overlay.rs)
- [ ] [`src/controller/editor/pointer/performance.rs`](../crates/app/src/controller/editor/pointer/performance.rs)
- [ ] [`src/controller/editor/pointer/sample.rs`](../crates/app/src/controller/editor/pointer/sample.rs)
- [ ] [`src/controller/editor/pointer/score.rs`](../crates/app/src/controller/editor/pointer/score.rs)
- [ ] [`src/controller/editor/pointer/scroll.rs`](../crates/app/src/controller/editor/pointer/scroll.rs)
- [ ] [`src/controller/editor/pointer/sound.rs`](../crates/app/src/controller/editor/pointer/sound.rs)
- [ ] [`src/controller/editor/pointer/tests.rs`](../crates/app/src/controller/editor/pointer/tests.rs)
- [ ] [`src/controller/editor/pointer/viewport.rs`](../crates/app/src/controller/editor/pointer/viewport.rs)
- [ ] [`src/controller/editor/pointer/workspace.rs`](../crates/app/src/controller/editor/pointer/workspace.rs)

## Frame and lens projections

**Read boundary from 61c7be39.** [FrameProjection](../crates/app/src/view/mod.rs#L550) binds the read-only session, live snapshot and parameter query time once per frame. The lens builders use this context throughout nested modules and effects. Review remaining shared graph traversal, live parameter calculations and overlay queries for domain policy that belongs outside presentation.

Views borrow resolved state. Reuse core evaluation, device clocks and stable IDs. Compare live phase and trim in `src/view/live_params.rs:179,408` with compile and playback. Compare duration at `src/view/mod.rs:820` and `src/view/midi.rs:949`. Verify all overlay actions and hints reach the frame. Review nested Sound Rack, patchbay, graph and Mixer projections for repeated data or policy.

- [ ] [`src/view/arrange.rs`](../crates/app/src/view/arrange.rs)
- [ ] [`src/view/bank.rs`](../crates/app/src/view/bank.rs)
- [ ] [`src/view/composition.rs`](../crates/app/src/view/composition.rs)
- [ ] [`src/view/effect.rs`](../crates/app/src/view/effect.rs)
- [ ] [`src/view/graph.rs`](../crates/app/src/view/graph.rs)
- [ ] [`src/view/instrument/mod.rs`](../crates/app/src/view/instrument/mod.rs)
- [ ] [`src/view/instrument/patchbay.rs`](../crates/app/src/view/instrument/patchbay.rs)
- [ ] [`src/view/instrument/pods.rs`](../crates/app/src/view/instrument/pods.rs)
- [ ] [`src/view/instrument/visuals.rs`](../crates/app/src/view/instrument/visuals.rs)
- [ ] [`src/view/instrument/zones.rs`](../crates/app/src/view/instrument/zones.rs)
- [ ] [`src/view/interaction.rs`](../crates/app/src/view/interaction.rs)
- [ ] [`src/view/live_params.rs`](../crates/app/src/view/live_params.rs)
- [ ] [`src/view/macros.rs`](../crates/app/src/view/macros.rs)
- [ ] [`src/view/midi.rs`](../crates/app/src/view/midi.rs)
- [ ] [`src/view/mixer.rs`](../crates/app/src/view/mixer.rs)
- [ ] [`src/view/mod.rs`](../crates/app/src/view/mod.rs)
- [ ] [`src/view/orbit.rs`](../crates/app/src/view/orbit.rs)
- [ ] [`src/view/overlays.rs`](../crates/app/src/view/overlays.rs)
- [ ] [`src/view/pattern.rs`](../crates/app/src/view/pattern.rs)
- [ ] [`src/view/sample.rs`](../crates/app/src/view/sample.rs)
- [ ] [`src/view/take.rs`](../crates/app/src/view/take.rs)
- [ ] [`src/view/tests.rs`](../crates/app/src/view/tests.rs)
- [ ] [`src/view/text.rs`](../crates/app/src/view/text.rs)

## App workflow evidence

Use public operations with in-memory inputs. Verify meaningful results, rejected operations, recovery after errors and consistency across routes. Look for assertions that can pass while the user sees or hears a different result. Carry relevant cases through host and GUI verification.

- [ ] [`tests/app_integration.rs`](../crates/app/tests/app_integration.rs)
- [ ] [`tests/app_integration/arrange_pattern_bank_workflows.rs`](../crates/app/tests/app_integration/arrange_pattern_bank_workflows.rs)
- [ ] [`tests/app_integration/arrangement_workflow.rs`](../crates/app/tests/app_integration/arrangement_workflow.rs)
- [ ] [`tests/app_integration/authoring_draft.rs`](../crates/app/tests/app_integration/authoring_draft.rs)
- [ ] [`tests/app_integration/chain_workflow.rs`](../crates/app/tests/app_integration/chain_workflow.rs)
- [ ] [`tests/app_integration/common.rs`](../crates/app/tests/app_integration/common.rs)
- [ ] [`tests/app_integration/deck_workflow.rs`](../crates/app/tests/app_integration/deck_workflow.rs)
- [ ] [`tests/app_integration/devices_audio_deck.rs`](../crates/app/tests/app_integration/devices_audio_deck.rs)
- [ ] [`tests/app_integration/file_hub_and_assets.rs`](../crates/app/tests/app_integration/file_hub_and_assets.rs)
- [ ] [`tests/app_integration/follow_workflow.rs`](../crates/app/tests/app_integration/follow_workflow.rs)
- [ ] [`tests/app_integration/format.rs`](../crates/app/tests/app_integration/format.rs)
- [ ] [`tests/app_integration/links_and_modulations.rs`](../crates/app/tests/app_integration/links_and_modulations.rs)
- [ ] [`tests/app_integration/marquee_selection_and_pods.rs`](../crates/app/tests/app_integration/marquee_selection_and_pods.rs)
- [ ] [`tests/app_integration/material_workflow.rs`](../crates/app/tests/app_integration/material_workflow.rs)
- [ ] [`tests/app_integration/modal_authoring.rs`](../crates/app/tests/app_integration/modal_authoring.rs)
- [ ] [`tests/app_integration/navigation_confirms_and_hints.rs`](../crates/app/tests/app_integration/navigation_confirms_and_hints.rs)
- [ ] [`tests/app_integration/nodes_and_chains.rs`](../crates/app/tests/app_integration/nodes_and_chains.rs)
- [ ] [`tests/app_integration/overlays_and_palette.rs`](../crates/app/tests/app_integration/overlays_and_palette.rs)
- [ ] [`tests/app_integration/pattern_and_mixer_workflows.rs`](../crates/app/tests/app_integration/pattern_and_mixer_workflows.rs)
- [ ] [`tests/app_integration/performance_identity.rs`](../crates/app/tests/app_integration/performance_identity.rs)
- [ ] [`tests/app_integration/robustness.rs`](../crates/app/tests/app_integration/robustness.rs)
- [ ] [`tests/app_integration/sample_catalog.rs`](../crates/app/tests/app_integration/sample_catalog.rs)
- [ ] [`tests/app_integration/sample_deck_and_slicing.rs`](../crates/app/tests/app_integration/sample_deck_and_slicing.rs)
- [ ] [`tests/app_integration/search_and_help.rs`](../crates/app/tests/app_integration/search_and_help.rs)
- [ ] [`tests/app_integration/sections_and_live_values.rs`](../crates/app/tests/app_integration/sections_and_live_values.rs)
- [ ] [`tests/app_integration/signal_graph.rs`](../crates/app/tests/app_integration/signal_graph.rs)
- [ ] [`tests/app_integration/studio_sculpt_and_orbit.rs`](../crates/app/tests/app_integration/studio_sculpt_and_orbit.rs)
- [ ] [`tests/app_integration/take_workflow.rs`](../crates/app/tests/app_integration/take_workflow.rs)
- [ ] [`tests/app_integration/transport_workflow.rs`](../crates/app/tests/app_integration/transport_workflow.rs)
- [ ] [`tests/app_integration/workflow_drafts.rs`](../crates/app/tests/app_integration/workflow_drafts.rs)
- [ ] [`tests/app_integration/workflow_session.rs`](../crates/app/tests/app_integration/workflow_session.rs)
- [ ] [`tests/ghost_projection.rs`](../crates/app/tests/ghost_projection.rs)
- [ ] [`tests/keep_conductor.rs`](../crates/app/tests/keep_conductor.rs)
- [ ] [`tests/keep_range.rs`](../crates/app/tests/keep_range.rs)
- [ ] [`tests/keymap_input.rs`](../crates/app/tests/keymap_input.rs)
- [ ] [`tests/occurrence_workflows.rs`](../crates/app/tests/occurrence_workflows.rs)
