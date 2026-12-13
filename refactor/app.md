# cadence-app

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to [crates/app](../crates/app/). Start with the [session contracts](../ARCHITECTURE.md#31-session-ownership-and-coordination). Trace typed requests through the owning state and back to the immutable frame. Cross-check every command-producing or consuming file against the binding review.

## Session boundary

Keep `App` as the public coordinator of publication across owners. At `src/lib.rs:428` its fields are visible to all descendants. Move each decision into its owner and take narrow borrows before isolating the facade in a sibling module. A view, input adapter or single-owner edit should have no access to unrelated session state. Trace the actual call sites of each exported operation. Keep `HostIo` injectable for all external effects.

- [ ] [`Cargo.toml`](../crates/app/Cargo.toml)
- [ ] [`src/lib.rs`](../crates/app/src/lib.rs)
- [ ] [`src/generation.rs`](../crates/app/src/generation.rs)
- [ ] [`src/host_io.rs`](../crates/app/src/host_io.rs)
- [ ] [`src/state.rs`](../crates/app/src/state.rs)
- [ ] [`src/feedback.rs`](../crates/app/src/feedback.rs)

## Document and persistence

`Document` owns the durable project, flags, media context, revision, identity, history and save authority. See [the workflow evidence](../REFACTOR.md#protect-saved-work). The projection in `document/persistence.rs` borrows the authored score and corresponding resolved samples. The browser retains a selection and revision guard. The audible trial lives separately in Document.

**Remaining checks.** Trace every public constructor and project publication through undo, replacement, growth of kept ranges and a queued performance. Check the save acknowledgement after locator rebasing against live playback and take replay. Verify media paths when a volume disappears or a locator cannot be expressed relative to the destination. Check all delayed approvals against the originating document and sheet. File Hub, sample, preset, bundle, groove and export destinations each need an explicit write policy. Keep the section open until every caller routes through its owner.

- [ ] [`src/document.rs`](../crates/app/src/document.rs)
- [ ] [`src/document/identity.rs`](../crates/app/src/document/identity.rs)
- [ ] [`src/document/persistence.rs`](../crates/app/src/document/persistence.rs)
- [ ] [`src/document/preview.rs`](../crates/app/src/document/preview.rs)
- [ ] [`src/confirmation.rs`](../crates/app/src/confirmation.rs)
- [ ] [`src/confirmation/asset.rs`](../crates/app/src/confirmation/asset.rs)
- [ ] [`src/confirmation/asset/tests.rs`](../crates/app/src/confirmation/asset/tests.rs)
- [ ] [`src/file_hub/actions.rs`](../crates/app/src/file_hub/actions.rs)
- [ ] [`src/file_hub/browse.rs`](../crates/app/src/file_hub/browse.rs)
- [ ] [`src/file_hub/dialog.rs`](../crates/app/src/file_hub/dialog.rs)
- [ ] [`src/file_hub/export.rs`](../crates/app/src/file_hub/export.rs)
- [ ] [`src/file_hub/mod.rs`](../crates/app/src/file_hub/mod.rs)

## Typed actions

Keep serialization at the host. Codex from 2ba2a728 consolidated preview routing in [the exhaustive dispatch](../crates/app/src/apply/mod.rs#L139). The shared [authored operation](../crates/app/src/document/preview.rs#L110) also covers direct commits, history, browser acceptance, sample landing and automatic growth. [Rejection](../crates/app/src/preview_browser.rs#L304) preserves the trial and its decoded media. [Rewind](../crates/app/src/live_session/clock.rs#L61) keeps the next take free of the trial. **Open** — split the remaining broad command surface by actual owners. Review edits created before commit outside typed dispatch, particularly [parameter plans](../crates/app/src/document.rs#L1304) that inspect sampler controls. Verify rejected plans cannot copy a control from a temporary voice or publish a stale selection.
- [ ] [`src/action.rs`](../crates/app/src/action.rs)
- [ ] [`src/apply/material.rs`](../crates/app/src/apply/material.rs)
- [ ] [`src/apply/mixer.rs`](../crates/app/src/apply/mixer.rs)
- [ ] [`src/apply/mod.rs`](../crates/app/src/apply/mod.rs)
- [ ] [`src/apply/rack.rs`](../crates/app/src/apply/rack.rs)
- [ ] [`src/apply/session.rs`](../crates/app/src/apply/session.rs)
- [ ] [`src/apply/tests.rs`](../crates/app/src/apply/tests.rs)
- [ ] [`src/apply/transport.rs`](../crates/app/src/apply/transport.rs)

## Performance and takes

`LiveSession` prepares transport, overrides, stage, audition and journal changes. Compare `perform.rs:241,270,960` with `overrides.rs:392`. Validate pending targets, include staged values in bulk actions and distinguish review from fire. Journal mutation, retention, allocation, growth and summary caching live under [TakeSession](../crates/app/src/live_session/takes.rs#L24). Review the remaining exposed marks, cursor, scrolling and arm state separately. Check landing, retry and keep across a loop and a failed seal.

- [ ] [`src/live_session.rs`](../crates/app/src/live_session.rs)
- [ ] [`src/live_session/changes.rs`](../crates/app/src/live_session/changes.rs)
- [ ] [`src/live_session/clock.rs`](../crates/app/src/live_session/clock.rs)
- [ ] [`src/live_session/song.rs`](../crates/app/src/live_session/song.rs)
- [ ] [`src/live_session/takes.rs`](../crates/app/src/live_session/takes.rs)
- [ ] [`src/live_session/takes/files.rs`](../crates/app/src/live_session/takes/files.rs)
- [ ] [`src/live_session/takes/summary.rs`](../crates/app/src/live_session/takes/summary.rs)
- [ ] [`src/live_session/tests.rs`](../crates/app/src/live_session/tests.rs)
- [ ] [`src/transport.rs`](../crates/app/src/transport.rs)
- [ ] [`src/perform.rs`](../crates/app/src/perform.rs)
- [ ] [`src/overrides.rs`](../crates/app/src/overrides.rs)
- [ ] [`src/overrides/keep.rs`](../crates/app/src/overrides/keep.rs)
- [ ] [`src/bounce.rs`](../crates/app/src/bounce.rs)
- [ ] [`src/bounce/tests.rs`](../crates/app/src/bounce/tests.rs)

## MIDI and capture

**Note entry from 8d877384.** [Jam and MIDI](../crates/app/src/input/jam.rs#L200) address the attack together. [Recording](../crates/app/src/midi/record.rs#L277) writes at the requested scope. [Source reads](../crates/app/src/workspace/subject.rs#L337) use the same trace as navigation and require an unambiguous clock. A [recorded chord](../crates/app/src/capture_session/midi.rs#L29) follows the private copy made by its first note. Tests include delayed inputs, local exceptions longer than the period, wrong visits, live overrides, a different Jam lane, rejected writes, a scope change and a [quiet note](../crates/app/src/midi/tests.rs#L508). Exercise simultaneous controllers, changed routing between attacks and loop reentry with physical MIDI.

Capture owns source identity, note lifetimes, recording requests and the input clock. Resolve profile and learned mapping precedence per incoming event before dispatch. Exercise CC28 neutral, CC107 overlaps, loop region restoration, disconnect and keyboard overlap.

**Recording from 8adc2c50.** [Capture](../crates/app/src/capture_session/audio/recording.rs#L45) owns active input and the retained PCM buffer. Restart, project changes, Quit, Panic, retry and discard must preserve unresolved audio. The [progress projection](../crates/app/src/capture_session/audio/progress.rs#L97) serves three consumers. Check [bar progress](../crates/app/src/view/mod.rs#L817) and [target duration](../crates/app/src/view/sample.rs#L185) across cue offsets, short loops and meter changes. Compare the absolute input timeline with the performed song interval and the placement actually committed.

The full progress module review covers the [three frame consumers](../crates/app/src/view/tests.rs#L3861), [late observations](../crates/app/src/view/tests.rs#L3923), sparse data, mono channels, retained audio and the clock before the first block. Inspected both Metal themes. The separate bar and loop calculations remain with their respective projections.

- [ ] [`src/capture_session.rs`](../crates/app/src/capture_session.rs)
- [ ] [`src/capture_session/audio.rs`](../crates/app/src/capture_session/audio.rs)
- [x] [`src/capture_session/audio/progress.rs`](../crates/app/src/capture_session/audio/progress.rs)
- [ ] [`src/capture_session/audio/recording.rs`](../crates/app/src/capture_session/audio/recording.rs)
- [ ] [`src/capture_session/midi.rs`](../crates/app/src/capture_session/midi.rs)
- [ ] [`src/capture_session/notes.rs`](../crates/app/src/capture_session/notes.rs)
- [ ] [`src/midi/deck_ui.rs`](../crates/app/src/midi/deck_ui.rs)
- [ ] [`src/midi/dispatch.rs`](../crates/app/src/midi/dispatch.rs)
- [ ] [`src/midi/feedback.rs`](../crates/app/src/midi/feedback.rs)
- [ ] [`src/midi/learn.rs`](../crates/app/src/midi/learn.rs)
- [ ] [`src/midi/mod.rs`](../crates/app/src/midi/mod.rs)
- [ ] [`src/midi/record.rs`](../crates/app/src/midi/record.rs)
- [ ] [`src/midi/tests.rs`](../crates/app/src/midi/tests.rs)
- [ ] [`src/devices.rs`](../crates/app/src/devices.rs)
- [ ] [`src/recording.rs`](../crates/app/src/recording.rs)

## Resources and trials

**Generated samples from 8f84dd66.** A [prepared file](../crates/app/src/state/assets/library.rs#L21) accompanies a new sampler assignment through the [ordinary edit transaction](../crates/app/src/document.rs#L1509). The [bounce and recording cases](../crates/app/src/bounce/tests.rs#L100) both published an extra row before the fix. They now preserve rows, dirty state, audio, Redo and the failed WAV on a decode or live preparation failure. Successful retry publishes one assignment and one additional row. Review the separate [RIFF metadata write](../crates/app/src/sample_deck.rs#L1354), late replacement of file bytes and repeated completion of the same bounce request.

`AssetCatalogs` owns searches, generations and decoded buffers. [SessionSource](../crates/app/src/apply/session.rs#L17) prepares the incoming catalog before conversion and [ProjectCatalogs](../crates/app/src/state/assets.rs#L89) supplies the bank for both scores. Check rejected publication and late decode across Open, Undo and Save As. Verify all remaining callers preserve configured, explicit-only and injected catalog semantics.

[Groove export authorization](../crates/app/src/groove_browser/export.rs#L281) checks input, document, bank generation, canonical destination and existing bank contents. Verify file identity between the last read and replacement when another process writes concurrently. Reconcile the [value entry limit](../crates/app/src/value_editor.rs#L1933) with [groove name validation](../crates/core/src/filter_patterns.rs#L175). Verify playback after reopening a song or take whose external slot definitions changed. The file stores slot numbers without bank identity.

- [ ] [`src/state/assets.rs`](../crates/app/src/state/assets.rs)
- [ ] [`src/state/assets/decoder.rs`](../crates/app/src/state/assets/decoder.rs)
- [ ] [`src/state/assets/decoder/tests.rs`](../crates/app/src/state/assets/decoder/tests.rs)
- [ ] [`src/state/assets/library.rs`](../crates/app/src/state/assets/library.rs)
- [ ] [`src/state/assets/waveforms.rs`](../crates/app/src/state/assets/waveforms.rs)
- [ ] [`src/preview_browser.rs`](../crates/app/src/preview_browser.rs)
- [ ] [`src/browser.rs`](../crates/app/src/browser.rs)
- [ ] [`src/preset_browser.rs`](../crates/app/src/preset_browser.rs)
- [ ] [`src/groove_browser.rs`](../crates/app/src/groove_browser.rs)
- [ ] [`src/groove_browser/export.rs`](../crates/app/src/groove_browser/export.rs)
- [ ] [`src/groove_browser/tests.rs`](../crates/app/src/groove_browser/tests.rs)
- [ ] [`src/sample_deck.rs`](../crates/app/src/sample_deck.rs)

## Workspace and musical subject

**Focus from 476a8fe1.** [Activation](../crates/app/src/workspace/tiles.rs#L66) resolves a held Material Rack’s instrument immediately. [Repair](../crates/app/src/workspace/focus.rs#L241) consults the focused lens. The normal key dispatcher no longer repairs selection after a view-only action or an unhandled key. In the [two-reader case](../crates/app/tests/app_integration/material_workflow.rs#L1290) the initial Fit correction kept the right note audible while the shared rack selection still changed. Compare the entire selection before and after a viewport action. Switching layouts must also preserve an inspected upstream stage, and closing a rack must preserve the sound selected for reopening.

**Material context from 8d877384.** [Workspace](../crates/app/src/workspace/subject.rs#L154) distinguishes independent, held and expired subjects. [Conductor resolution](../crates/app/src/workspace/subject.rs#L501) respects Own and Follow on pickups. [Audition](../crates/app/src/preview.rs#L770) identifies a definition and its instrument. [Local](../crates/app/src/apply/material.rs#L1569) retains an existing pin. Check [layout rebinding](../crates/app/src/layout.rs#L1545) on move, trim, Undo and Redo. A retained absolute step can slip within a moved placement or fall outside it. Verify the intended local phase and refusal of expired targets before closing.

Workspace owns tile visibility, zoom and hover suppression. Inspect each lens state independently, including same-kind twins and Output. Verify Mixer order and scroll use the same borrowed strips for projection and navigation.

- [ ] [`src/workspace.rs`](../crates/app/src/workspace.rs)
- [ ] [`src/workspace/bank.rs`](../crates/app/src/workspace/bank.rs)
- [ ] [`src/workspace/bloom.rs`](../crates/app/src/workspace/bloom.rs)
- [ ] [`src/workspace/focus.rs`](../crates/app/src/workspace/focus.rs)
- [ ] [`src/workspace/graph.rs`](../crates/app/src/workspace/graph.rs)
- [ ] [`src/workspace/macros.rs`](../crates/app/src/workspace/macros.rs)
- [ ] [`src/workspace/material.rs`](../crates/app/src/workspace/material.rs)
- [ ] [`src/workspace/mixer.rs`](../crates/app/src/workspace/mixer.rs)
- [ ] [`src/workspace/rack.rs`](../crates/app/src/workspace/rack.rs)
- [ ] [`src/workspace/sample.rs`](../crates/app/src/workspace/sample.rs)
- [ ] [`src/workspace/score.rs`](../crates/app/src/workspace/score.rs)
- [ ] [`src/workspace/score/marquee.rs`](../crates/app/src/workspace/score/marquee.rs)
- [ ] [`src/workspace/subject.rs`](../crates/app/src/workspace/subject.rs)
- [ ] [`src/workspace/tiles.rs`](../crates/app/src/workspace/tiles.rs)
- [ ] [`src/workspace/viewport.rs`](../crates/app/src/workspace/viewport.rs)
- [ ] [`src/workspace/zoom.rs`](../crates/app/src/workspace/zoom.rs)
- [ ] [`src/layout.rs`](../crates/app/src/layout.rs)
- [ ] [`src/navigation.rs`](../crates/app/src/navigation.rs)
- [ ] [`src/selection.rs`](../crates/app/src/selection.rs)
- [ ] [`src/follow.rs`](../crates/app/src/follow.rs)
- [ ] [`src/preview.rs`](../crates/app/src/preview.rs)
- [ ] [`src/arrangement.rs`](../crates/app/src/arrangement.rs)

## Authoring and edits

The initiating lens supplies context and the document validates one edit. Trace new, linked and visit-local changes, group selection, note ends and exact input through a single undo. Compare gate snapping at `editing.rs:1324` to `NoteGate`. Verify zone lifetimes across removal, reorder and undo. Compare module creation from presets and empty patches.

- [ ] [`src/editing.rs`](../crates/app/src/editing.rs)
- [ ] [`src/editing/transform.rs`](../crates/app/src/editing/transform.rs)
- [ ] [`src/sections.rs`](../crates/app/src/sections.rs)
- [ ] [`src/clipboard.rs`](../crates/app/src/clipboard.rs)
- [ ] [`src/phrase_bloom.rs`](../crates/app/src/phrase_bloom.rs)
- [ ] [`src/phrase_bloom/ghosts.rs`](../crates/app/src/phrase_bloom/ghosts.rs)
- [ ] [`src/rack.rs`](../crates/app/src/rack.rs)
- [ ] [`src/zones/edit.rs`](../crates/app/src/zones/edit.rs)
- [ ] [`src/zones/mod.rs`](../crates/app/src/zones/mod.rs)
- [ ] [`src/zones/ops.rs`](../crates/app/src/zones/ops.rs)

## Parameter and relationship operations

Control focus resolves a typed target. The descriptor and edit owner decide supported operations, limits, formatting, nudges and commit. Compare graph reachability in `controls.rs:305` with scoped core traversal. Check every parameter family with automation, manual gesture, exact entry, reset, MIDI and playback. Keep trim and effective level distinct.

- [ ] [`src/controls.rs`](../crates/app/src/controls.rs)
- [ ] [`src/controls/focus.rs`](../crates/app/src/controls/focus.rs)
- [ ] [`src/param_ops.rs`](../crates/app/src/param_ops.rs)
- [ ] [`src/param_ops/score.rs`](../crates/app/src/param_ops/score.rs)
- [ ] [`src/macros.rs`](../crates/app/src/macros.rs)
- [ ] [`src/links_ui.rs`](../crates/app/src/links_ui.rs)
- [ ] [`src/value_editor.rs`](../crates/app/src/value_editor.rs)

## Bindings and command projections

Verify every context in the [interaction matrix](bindings.md). One resolution supplies effective keys and hints. Palette, Help, radial builders and feedback only present available verbs. Follow each displayed command through activation and rejection. Retain intentional context and wire scope differences. Check aliases, transient layers and key-up after focus changes. Trace [keyboard targets and focus effects](bindings.md#target-selection-and-focus-transfer) through Workspace and pointer routing.

- [ ] [`src/commands/bindings.rs`](../crates/app/src/commands/bindings.rs)
- [ ] [`src/commands/browser.rs`](../crates/app/src/commands/browser.rs)
- [ ] [`src/commands/catalog.rs`](../crates/app/src/commands/catalog.rs)
- [ ] [`src/commands/dialog.rs`](../crates/app/src/commands/dialog.rs)
- [ ] [`src/commands/help.rs`](../crates/app/src/commands/help.rs)
- [ ] [`src/commands/mod.rs`](../crates/app/src/commands/mod.rs)
- [ ] [`src/commands/performance.rs`](../crates/app/src/commands/performance.rs)
- [ ] [`src/commands/shortcuts.rs`](../crates/app/src/commands/shortcuts.rs)
- [ ] [`src/input/alt.rs`](../crates/app/src/input/alt.rs)
- [ ] [`src/input/decks.rs`](../crates/app/src/input/decks.rs)
- [ ] [`src/input/jam.rs`](../crates/app/src/input/jam.rs)
- [ ] [`src/input/keyboard.rs`](../crates/app/src/input/keyboard.rs)
- [ ] [`src/input/manipulate.rs`](../crates/app/src/input/manipulate.rs)
- [ ] [`src/input/mod.rs`](../crates/app/src/input/mod.rs)
- [ ] [`src/input/normal.rs`](../crates/app/src/input/normal.rs)
- [ ] [`src/input/overlays.rs`](../crates/app/src/input/overlays.rs)
- [ ] [`src/input/parse.rs`](../crates/app/src/input/parse.rs)
- [ ] [`src/input/prefixes.rs`](../crates/app/src/input/prefixes.rs)
- [ ] [`src/input/responder.rs`](../crates/app/src/input/responder.rs)
- [ ] [`src/input/route.rs`](../crates/app/src/input/route.rs)
- [ ] [`src/input/search.rs`](../crates/app/src/input/search.rs)
- [ ] [`src/input/session.rs`](../crates/app/src/input/session.rs)
- [ ] [`src/keys.rs`](../crates/app/src/keys.rs)
- [ ] [`src/verbs.rs`](../crates/app/src/verbs.rs)
- [ ] [`src/hints.rs`](../crates/app/src/hints.rs)
- [ ] [`src/palette.rs`](../crates/app/src/palette.rs)
- [ ] [`src/radial/builders.rs`](../crates/app/src/radial/builders.rs)
- [ ] [`src/radial/exec.rs`](../crates/app/src/radial/exec.rs)
- [ ] [`src/radial/leaders.rs`](../crates/app/src/radial/leaders.rs)
- [ ] [`src/radial/mod.rs`](../crates/app/src/radial/mod.rs)
- [ ] [`src/state/help.rs`](../crates/app/src/state/help.rs)

## Overlays and preferences

The top frame owns choice, focus, text capture, cancellation and typed confirmation results. Review all picker purposes and workflow branches. A row carries the same operation through display and acceptance. Compare chooser, shortcut and direct authoring, including disabled states, stale results, returning from nested sheets and failed configuration writes.

- [ ] [`src/state/overlay_identity.rs`](../crates/app/src/state/overlay_identity.rs)
- [ ] [`src/picker.rs`](../crates/app/src/picker.rs)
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
- [ ] [`src/preferences.rs`](../crates/app/src/preferences.rs)
- [ ] [`src/preferences/store.rs`](../crates/app/src/preferences/store.rs)
- [ ] [`src/state/settings.rs`](../crates/app/src/state/settings.rs)
- [ ] [`src/song_props.rs`](../crates/app/src/song_props.rs)

## Pointer operations

**Viewports from 476a8fe1.** [ViewportTarget](../crates/app/src/pointer/viewport.rs#L32) addresses an active lens or an explicit tile with a scroll surface. [Workspace](../crates/app/src/workspace/viewport.rs#L27) checks explicit addresses before the zoom and pan owners consume them. All pointer consumers, including tests and documentation captures, send typed commands. The [Mixer twins](../crates/app/src/view/mixer.rs#L722) retain distinct chip and bank scroll positions. Verify reused tile IDs after a document replacement and same-kind retargets during a middle drag. Check when programmatic active-lens commands may update a remembered viewport for a closed lens.

A gesture carries its source and target across begin, update, release and cancel. Dispatch semantic intents, including confirmation buttons at `pointer/overlay.rs:393`. Recheck release against current identity. Test tile changes, removed items, duplicate subjects, gesture coalescing and stale overlay stamps. Compare viewport intentions with the GUI adapters.

- [ ] [`src/pointer/binding.rs`](../crates/app/src/pointer/binding.rs)
- [ ] [`src/pointer/control.rs`](../crates/app/src/pointer/control.rs)
- [ ] [`src/pointer/drag.rs`](../crates/app/src/pointer/drag.rs)
- [ ] [`src/pointer/gesture.rs`](../crates/app/src/pointer/gesture.rs)
- [ ] [`src/pointer/graph.rs`](../crates/app/src/pointer/graph.rs)
- [ ] [`src/pointer/lens.rs`](../crates/app/src/pointer/lens.rs)
- [ ] [`src/pointer/material.rs`](../crates/app/src/pointer/material.rs)
- [ ] [`src/pointer/mixer.rs`](../crates/app/src/pointer/mixer.rs)
- [ ] [`src/pointer/mod.rs`](../crates/app/src/pointer/mod.rs)
- [ ] [`src/pointer/ops.rs`](../crates/app/src/pointer/ops.rs)
- [ ] [`src/pointer/overlay.rs`](../crates/app/src/pointer/overlay.rs)
- [ ] [`src/pointer/performance.rs`](../crates/app/src/pointer/performance.rs)
- [ ] [`src/pointer/sample.rs`](../crates/app/src/pointer/sample.rs)
- [ ] [`src/pointer/score.rs`](../crates/app/src/pointer/score.rs)
- [ ] [`src/pointer/scroll.rs`](../crates/app/src/pointer/scroll.rs)
- [ ] [`src/pointer/sound.rs`](../crates/app/src/pointer/sound.rs)
- [ ] [`src/pointer/tests.rs`](../crates/app/src/pointer/tests.rs)
- [ ] [`src/pointer/viewport.rs`](../crates/app/src/pointer/viewport.rs)
- [ ] [`src/pointer/workspace.rs`](../crates/app/src/pointer/workspace.rs)

## Frame and lens projections

Views borrow resolved state. Reuse core evaluation, device clocks and stable IDs. Compare live phase and trim in `view/live_params.rs:179,408` with compile and playback. Compare duration at `view/mod.rs:820` and `view/midi.rs:949`. Verify all overlay actions and hints reach the frame. Review nested Sound Rack, patchbay, graph and Mixer projections for repeated data or policy.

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
