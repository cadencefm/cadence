# cadence-app

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to [crates/app](../crates/app/). Start with the [session contracts](../ARCHITECTURE.md#31-session-ownership-and-coordination). Trace typed requests through the owning state and back to the immutable frame. Cross-check every command-producing or consuming file against the binding review.

## Session boundary

**Integrated, responsibility review open.** Codex, `codex/ownership-review`, base `eae129ac`. The [composition module](../crates/app/src/controller/dispatch/app.rs) owns the only `impl App`. The [public export](../crates/app/src/controller.rs) exposes the type. The session coordinates editor, playback, hardware, asset catalogs, feedback and injected I/O. Private state remains in the declaring module even when the type is re-exported.

| Owner | Private state | What to verify |
|---|---|---|
| [Editor](../crates/app/src/controller/editor/owner.rs) | Workspace, overlays and input | The gesture's tile and subject survive focus changes or the gesture cancels. |
| [Playback](../crates/app/src/controller/dispatch/playback/owner.rs) | Document and live session | A rejected edit preserves the project, performed score, history and take together. |
| [Hardware](../crates/app/src/controller/hardware/owner.rs) | Preferences and capture | Device changes preserve active capture and correctly release held notes. |

**Reconstruction rule.** A method moved onto a prospective owner still needs review. For each failure, determine who has the facts and who is authorized to act. Give read-only projections to readers, typed choices to input and complete operations to owners. Remove parallel decisions. Do not restore direct field visibility, blanket mutable access, general execution callbacks or copies of the former session methods. A broad private coordinator can still duplicate policy. Audit its decisions after narrowing each owner.

- [ ] [`Cargo.toml`](../crates/app/Cargo.toml)
- [ ] [`src/lib.rs`](../crates/app/src/lib.rs)
- [ ] [`src/controller.rs`](../crates/app/src/controller.rs)
- [ ] [`src/controller/dispatch/app.rs`](../crates/app/src/controller/dispatch/app.rs)
- [ ] [`src/controller/dispatch/app/material_tests.rs`](../crates/app/src/controller/dispatch/app/material_tests.rs)
- [ ] [`src/controller/dispatch/playback/owner.rs`](../crates/app/src/controller/dispatch/playback/owner.rs)
- [ ] [`src/controller/editor/owner.rs`](../crates/app/src/controller/editor/owner.rs)
- [ ] [`src/controller/hardware/owner.rs`](../crates/app/src/controller/hardware/owner.rs)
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
- [ ] [`src/controller/dispatch/playback/document/change.rs`](../crates/app/src/controller/dispatch/playback/document/change.rs)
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

### Rebuilding publication

**Integrated on the ownership branch.** The [combined checks](../REFACTOR.md#resolve-the-initiating-subject-and-command) exercise these paths. Remaining verification is recorded per owner.

- [SongEdit](../crates/app/src/controller/dispatch/playback/document/change.rs) plans authored transactions including inherited material, From Here, continuous gestures, rides and generated samples. [Playback](../crates/app/src/controller/dispatch/playback/owner.rs) publishes the document and performance after preparation. The application reconciles decoded media, auditions and the editor only after acceptance. Recheck rejected gestures, undo after local forks, post-edit presentation failure, and retained takes across project boundaries.
- [Material](../crates/app/src/controller/dispatch/material.rs), [rack](../crates/app/src/controller/dispatch/rack.rs) and [mix](../crates/app/src/controller/dispatch/mixer.rs) planning use immutable document data. [Workspace](../crates/app/src/controller/editor/workspace/tiles.rs) resolves the resulting selection and follows the addressed rack. Compare the named operations from each adapter. Verify pinned twins, removal of a viewed object, coalescing and no-op changes. Check state restoration after an effect or module is deleted.
- [Parameters](../crates/app/src/param_ops.rs) binds descriptors to the performance, media and time. [Gestures](../crates/app/src/controller/dispatch/parameters.rs) and [macros](../crates/app/src/controller/dispatch/macros.rs) resolve intent before any write. Verify explicit versus manual entry, sample loop companions, reset, paired axes, retained send focus, driven base edits, live release and CC coalescing.
- [Score gestures](../crates/app/src/controller/dispatch/score.rs) plan pins, repeats, section changes, placement clocks and shared versus local ownership. Compare keyboard, drag, exact entry and preset callers. Verify the same occurrence in pinned and following tiles and preserve pickup, tail, mixed meter and coalescing behavior.
- [Transport](../crates/app/src/controller/dispatch/playback/transport_actions.rs) maps scripted advances into the engine observation path. Verify loop Stop, audition exit, delayed launches, staged changes and take transitions. The staging read API changed, reopening its file check. Test kept playback extension at the undo head and review failure on stopped playback.
- [Save authority](../crates/app/src/controller/dispatch/playback/document/persistence.rs) and [confirmation](../crates/app/src/confirmation.rs) separate approved replacement from suggestions. Check the continuation stays tied to the active File Hub, and rejected save or export leaves a preview intact. Confirm takes against the recorded generation and event count.
- [Audition resolution](../crates/app/src/controller/dispatch/playback/preview.rs) separates the material reader, the preview voice and the active performance. Verify held visits, a failed enqueue, completion across a seek, repeated commands and a successful edit followed by an unavailable audition. Keep [host publication](host.md#audio-midi-and-export) open.
- [Capture gate](../crates/app/src/controller/hardware/capture_session/audio/recording.rs) exposes claim, metering and sealing separately from user-initiated actions. [Punch planning](../crates/app/src/controller/dispatch/recording.rs) derives a single absolute window before transport starts. Check a failed cue, mixed meter, a stale arm or retry, project relocation during a punch, device loss and an unsaved take at exit.
- [Bounce and recording](../crates/app/src/controller/dispatch/bounce.rs) use one generated-sample plan. Verify a failed write retains the buffer. A completed file remains on disk if its intended destination disappears or cannot admit the requested trigger lane. Verify loop ends, metadata, undo, sample focus and unavailable target behavior through [the public capture cases](../tests/integration/audio_recording.rs).
- [App](../crates/app/src/controller/dispatch/app.rs) still has a large routing match. Review the paths from [reply resolution](../crates/app/src/controller/dispatch/app.rs#L1477) and [action execution](../crates/app/src/controller/dispatch/app.rs#L3659) to [authored transactions](../crates/app/src/controller/dispatch/app.rs#L3579). Check that preview suspension, errors and subsequent effects follow the same rules for equivalent operations.

### Input reconstruction

**Combined tests based on eae129ac.** The all-target check and both strict Clippy runs pass. All 777 active app tests passed, followed by the manual projection timing case. Test fixtures exercise commands, immutable views and in-memory storage. The [material submission unit cases](../crates/app/src/controller/dispatch/app/material_tests.rs) exercise the private sheet decision with typed inline bodies. They do not verify entry of those drafts through the UI.

- [Navigation](../crates/app/src/controller/editor/workspace/tiles.rs) resolves a placement in the current visit. Back dismisses a cable or zoom before consuming a trail entry. Browsing away from a local occurrence retains its origin. The visibility switch preserves focus on opening Output. Explicit tile focus selects it. [Mixer](../crates/app/src/controller/editor/workspace/mixer.rs) follows insert, send and duck identities as slots change. [Rack control rebinding](../crates/app/src/controller/editor/workspace/tiles.rs#L1166) reconstructs control rows on chain and send edits. Check this cost on large projects and preserve target identity across pinned siblings and history.
- A named value-mode edit addresses the source. A rack gesture starts with the effective stage before localizing the change. [Publication](../crates/app/src/controller/dispatch/playback/document/change.rs) resolves one transaction including the inherited override. Scope, undo and preservation of existing points pass for both section and visit overrides.
- [Capture forms](../crates/app/src/controller/editor/authoring.rs) resolve the current loop and zone once when opening Bounce or Record. [Macro gestures](../crates/app/src/controller/dispatch/macros.rs) use the same parameter identity at the beginning and continuation of a CC sweep. Staging rejection preserves queued changes at an unaddressable live window. The transport fixture schedules beyond that window so the reported clock cannot land the changes first.

- [MIDI mapping](../crates/app/src/controller/hardware/midi/dispatch.rs) resolves gestures into typed operations. [Controller recording](../crates/app/src/controller/dispatch/midi_recording.rs) plans points and notes separately from device capture. Verify pickup, feedback, active notes at disconnect, transport commands, chord scope after a fork, coalescing and rejection of a point over a live ride.
- [File Hub](../crates/app/src/controller/editor/file_hub/mod.rs) keeps its state while the selected row emits a typed operation. A native [dialog](../crates/app/src/controller/editor/file_hub/dialog.rs) completion goes through command submission. Verify replacement, cancellation, dirty guards, stale responses and current selection through all tabs. [FileLookup](../crates/app/src/host_io.rs) restricts listing and preview code to read-only host operations.
- [Link navigation](../crates/app/src/controller/editor/links.rs) uses typed parameter targets. Verify a link into each module, effect, rack, macro or chain selects its subject, returns through history and survives renaming. Validate the control target against the actual reader on commit. Review the fallback for unavailable or stale controls. Check shared and private edits and rendered control names in the core model.
- [Session integration](../crates/app/src/controller/dispatch/app.rs) now uses typed recovery and quit requests. Review startup preference replacement, input loss, capture completion and post-edit navigation. The retired chain and score control rows had no production constructors. Their unreachable scalar prompts and structure nudge branches were removed. Audit active Score and Material Rack commands for any missing exact-entry routes against the interaction specification.


**In progress.** The [keyboard responder](../crates/app/src/controller/editor/input/responder.rs) projects live focus, chord, composition and learning state. [Workspace commands](../crates/app/src/controller/editor/input/normal.rs) get explicit pointed targets. Verify scope and identity across tile changes and review the remaining split between focused commands and menu commands. Compare one and many disconnects in the [mixer planner](../crates/app/src/controller/dispatch/mixer.rs) for shared sends, modulation, routing and multiple bindings on one macro. One gesture must publish exactly once. Exercise [rack selection](../crates/app/src/controller/editor/workspace/rack.rs) after zone reorder and replacement. Check kit construction with a modified default zone retaining the factory name, an unmodified sampler and a blank modular patch. Verify that pending sample acceptance still checks the exact decoded asset after reselection.

[Selected material](../crates/app/src/controller/dispatch/group.rs) reads the authored project and the addressed musical context. [Voice edits](../crates/app/src/controller/dispatch/group/notes.rs), [phrase edits](../crates/app/src/controller/dispatch/group/phrase.rs) and [stage operations](../crates/app/src/controller/dispatch/group/stage.rs) return typed plans. Rebinding a fork or replacement and restoring a selection have separate effects. [Clipboard](../crates/app/src/controller/dispatch/clipboard.rs) shares range writers with duplication. Verify the keyboard route, a rejected cut leaving the clipboard intact, paste anchoring after a key change, and cue or audition failure after a write. Check [marquee workflows](../crates/app/tests/app_integration/marquee_selection_and_pods.rs) with chords, sub-step repeats, mixed meter and local replacements. Verify that moving or resizing the selected notes retains the selection, a single undo restores the whole group, and quantizing only a chord tone leaves the root gate unchanged. Compare a selected voice and a whole-step selection before accepting the exact scope of Cut.

[Pointer](../crates/app/src/controller/editor/pointer/mod.rs) and [workspace](../crates/app/src/controller/editor/workspace/tiles.rs) requests now enter the same typed command surface as direct actions. The combined pointer suites pass. Verify real pinch and held drags during layout changes. Editor replies should name a requested action or a local interaction result. An input handler cannot execute a document write, take operation, transport change or host call. Resolve the remaining mismatches across the pointer domains, studio, key handling, MIDI and host. Verify matched gestures preserve click or drag identity and that editing a selection produces one undo entry. Check failed commands and stale targets leave the previous subject intact.

[Provenance](../crates/app/src/controller/editor/arrangement.rs) uses the compiled event and held passage. Check source, exception and rack visits with two occurrences of the same definition, including a rejected visit into a full layout. [Viewport operations](../crates/app/src/controller/editor/workspace/zoom.rs) address a specific tile or the focused keyboard target. The focused Fit check passed in the editor. A pointer event must check the displayed tile even if two tiles show the same rack.

[Sampler plans](../crates/app/src/controller/dispatch/sample.rs) use the authored module, resolved buffer and explicit gesture. Verify crop, loop, transient and grid slicing, name and position edits, kit conversion, metadata and destructive processing. Include a cluster of slices near the last beat. Check the new trigger notes are in marker order and use the actual generated zone keys. Recheck duration, sample rate, processing or installation failure, associated WAV metadata, original-file preservation, undo and sample selection in another tile. Check RIFF write authorization and label handling under an audible browser trial.

[Studio commands](../crates/app/src/controller/dispatch/studio.rs) resolve typed operations at invocation. The [authoring planner](../crates/app/src/controller/dispatch/authoring.rs) allocates transaction identities as objects are added. The [material planner](../crates/app/src/controller/dispatch/material.rs) handles both direct creation and drafts with inline side inputs. Compare their validation, labels, history, selected destination and failure recovery. Check that successful creation returns to the intended lens and that rejected drafts retain their inputs. Check requested New, explicit New, authorized discard, recording recovery and quit independently.

[Picker rows](../crates/app/src/controller/editor/picker.rs) now own their typed choices, including device, routing, stage and placement targets. Compare Links, audio and MIDI device operations, launch slots, zone templates and sheet activation. Verify active-row annotations when an ID is absent, repeated filtering and scrolling, digit shortcuts, audition of a replacement and cancellation. Migrate the MIDI target coverage case to exercise the displayed row and selected mapping. Compare the effect picker with cycling a full destination rack, check replacement labels and reject stale rows without changing focus.

[Song properties](../crates/app/src/controller/editor/song_props.rs) now keeps editing state with its sheet. Check the shared exact entry, nudge, tempo and Feel reset paths. Verify the focused control remains stable after editing, title cancellation, pin changes, switching the device and deleting the target in a second input.

[Preset](../crates/app/src/controller/editor/preset_browser.rs) and [groove](../crates/app/src/controller/editor/groove_browser.rs) trials use the same preview owner and typed browser actions. [Sample acceptance](../crates/app/src/controller/dispatch/playback/assets/decoder.rs) checks the selected file and its canonical identity against the decode. The host drains completed decodes, with pending Load or Audition returning through the same typed browser command. Verify same-path reloads, aliases, a changed file or zone, missing destinations, cancellation and failed imports. Keep choice activation, staged previews and scoped branch focus open for keyboard, pointer and control-socket verification.

### Initial compiler evidence

**Compiler inventory at the cut.** `cargo check --offline --locked -p cadence-app --lib --message-format=json` reports 4,702 errors in 127 files and 29 warnings. Of the errors, 401 are private-field access failures (157 playback, 145 editor, 99 hardware) and 3,744 name unavailable methods or associated items. The earliest check after removing the session methods reported 4,240 errors. Further cuts exposed more dependencies. Diagnostics include cascades. They establish neither a defect count nor a completion percentage. The later combined run above supersedes these build results.

| Area, counted by primary diagnostic location | Errors | First decision and evidence required |
|---|---:|---|
| Editor excluding Workspace | 2,214 | [Keyboard](../crates/app/src/controller/editor/input/normal.rs#L101), [picker](../crates/app/src/controller/editor/picker.rs) and [pointer](../crates/app/src/controller/editor/owner.rs#L467) must resolve local input into typed intent. Prove equivalent activation, cancellation and drag lifetime. |
| Dispatch excluding Playback | 648 | [Studio](../crates/app/src/controller/dispatch/studio.rs#L6) and [radial](../crates/app/src/controller/dispatch/menu.rs#L7) still try to run unrelated commands on Editor. Resolve each named operation once. Keep I/O, transport and document authority out of these input paths. |
| Playback | 448 | [Publication](../crates/app/src/controller/dispatch/playback/document/change.rs), [history](../crates/app/src/controller/dispatch/playback/owner.rs) and takes still reach private state. Reject before publication. Verify undo, staged undo, performance landing and retained media. |
| Hardware | 391 | Separate preference decisions, capture and MIDI feedback. Reconnect device inventory, health observation, recording and profile approvals. Verify interrupted recording and release of held input. |
| Views | 227 | Finish [frame projections](../crates/app/src/view/mod.rs#L550) against immutable inputs. Verify a pinned reader never borrows another occurrence's playback position. |
| Workspace | 84 | Cover selection, focus, scroll and pin transitions. An unavailable lens must preserve history, cursor, Follow and MIDI pickup. |
| Drafts and commands | 136 | Finish the catalog, eligibility and [hint review](bindings.md). Check a stale gesture cannot act on a new candidate. |
| Other app modules | 554 | Trace linked entities, parameters, confirmations, sample publication and editing. Eliminate the remaining uses of `Request`, `Write` and `SessionCommand` at their producers. |

**Verification at the initial cut.** The three library checks for core, engine and formats passed, along with 140 debug engine tests. Strict workspace Clippy failed to compile the app library and its test target (4,731 and 8,226 diagnostics respectively). Minimal Clippy failed at the app library (4,731). Workspace testing stopped at compilation (4,702 library errors and 8,208 test-target errors). These builds overlap. Run both Clippy configurations, the full test suite and the live control-socket workflows on the rebuilt editor. A release binary from the base revision cannot verify this change.

**Integrated command surface.** [Command](../crates/app/src/action.rs#L7) carries data to [App::apply](../crates/app/src/controller/dispatch/app.rs#L591). [Cursor movement](../crates/app/src/controller/editor/workspace.rs#L84) and [visits](../crates/app/src/controller/editor/workspace/tiles.rs#L583) resolve targets inside Workspace. [Trail entries](../crates/app/src/controller/editor/workspace/tiles.rs#L1677) compare typed subjects before labeling. Check every public operation against the same owner before retiring the list.

**Trials and publication.** [The coordinator](../crates/app/src/controller/dispatch/app.rs#L3579) runs a closed operation against the authored song. [Editor](../crates/app/src/controller/editor/owner.rs#L62) retains the suspended browser and rack cursor, [Playback](../crates/app/src/controller/dispatch/playback/owner.rs#L225) retains the performance window and [Document](../crates/app/src/controller/dispatch/playback/document/preview.rs#L86) retains the trial and its decoded samples. [Groove selection](../crates/app/src/controller/dispatch/playback/assets.rs#L444) resolves the candidate before cancellation. Check rejection during nested Help, sampler replacement, kept passage growth and an unavailable audio window. Reconnect preset directory changes, explicit supply and relocation to the same publication decision.

**Remaining publication checks.** Typed Undo tries [unstaging](../crates/app/src/controller/dispatch/playback/owner.rs#L773) before suspending a trial. Confirm parity for all inputs. Check delayed approval for [asset publication](../crates/app/src/controller/dispatch/playback/assets/publication.rs), [native choices](../crates/app/src/controller/editor/file_hub/dialog.rs), [bundle reports](../crates/app/src/controller/dispatch/app.rs#L2315) and [profile imports](../crates/app/src/controller/dispatch/app.rs#L2340).

**Remaining authority review.** Keep the file entries open until all adjacent responsibilities are checked.

- [Hover selection](../crates/app/src/controller/editor/input/normal.rs#L115) and [picker completion](../crates/app/src/controller/editor/picker.rs#L2098) can still reach other workspace state. Check that an unchanged pointer cannot redirect an unrelated action after a focus change. Follow stale gestures under the [deferred interaction decision](bindings.md#live-projection-and-stable-identity).
- [Document writes](../crates/app/src/controller/dispatch/playback/document/change.rs) still allow internal callers to assemble edits before dispatch. In particular, review [workflow assembly](../crates/app/src/controller/dispatch/authoring.rs), [quick placement](../crates/app/src/controller/dispatch/group.rs) and [paired controls](../crates/app/src/param_ops.rs#L481). Require one planner per named intent and compare scope, preview rejection, coalescing and undo across callers.

Keep serialization at the host. Check every caller of the [authored operation](../crates/app/src/controller/dispatch/app.rs#L3579), particularly input paths that derive edits from a temporary voice. A rejected plan must preserve the original browser and decoded media.

- [ ] [`src/action.rs`](../crates/app/src/action.rs)
- [ ] [`src/controller/dispatch/macros.rs`](../crates/app/src/controller/dispatch/macros.rs)
- [ ] [`src/controller/dispatch/group.rs`](../crates/app/src/controller/dispatch/group.rs)
- [ ] [`src/controller/dispatch/group/notes.rs`](../crates/app/src/controller/dispatch/group/notes.rs)
- [ ] [`src/controller/dispatch/group/phrase.rs`](../crates/app/src/controller/dispatch/group/phrase.rs)
- [ ] [`src/controller/dispatch/group/stage.rs`](../crates/app/src/controller/dispatch/group/stage.rs)
- [ ] [`src/controller/dispatch/material.rs`](../crates/app/src/controller/dispatch/material.rs)
- [ ] [`src/controller/dispatch/parameters.rs`](../crates/app/src/controller/dispatch/parameters.rs)
- [ ] [`src/controller/dispatch/score.rs`](../crates/app/src/controller/dispatch/score.rs)
- [ ] [`src/controller/dispatch/menu.rs`](../crates/app/src/controller/dispatch/menu.rs)
- [ ] [`src/controller/dispatch/mixer.rs`](../crates/app/src/controller/dispatch/mixer.rs)
- [ ] [`src/controller/dispatch/mod.rs`](../crates/app/src/controller/dispatch/mod.rs)
- [ ] [`src/controller/dispatch/rack.rs`](../crates/app/src/controller/dispatch/rack.rs)
- [ ] [`src/controller/dispatch/sample.rs`](../crates/app/src/controller/dispatch/sample.rs)
- [ ] [`src/controller/dispatch/session.rs`](../crates/app/src/controller/dispatch/session.rs)
- [ ] [`src/controller/dispatch/studio.rs`](../crates/app/src/controller/dispatch/studio.rs)
- [ ] [`src/controller/dispatch/tests.rs`](../crates/app/src/controller/dispatch/tests.rs)
- [ ] [`src/controller/dispatch/playback/transport_actions.rs`](../crates/app/src/controller/dispatch/playback/transport_actions.rs)

## Performance and takes

**Take review based on ecb109d5.** [TakeCursor](../crates/app/src/live_session/takes.rs#L39) owns the bar, scroll and mark. A moving end derives the range from its anchor. A fixed range survives cursor motion. A new journal, load or discard resets the cursor. [Keep](../crates/app/src/live_session/takes.rs#L181) converts the same inclusive endpoints to one-based take bars. It locks the sweep after success. Neither the [frame](../crates/app/src/view/take.rs#L112) nor the [coordinator](../crates/app/src/controller/dispatch/app.rs) assembles a range from optional endpoints. [Feedback](../crates/app/src/feedback.rs#L75) retires the previous navigation message when the next selection has no message. The [workflow](../crates/app/tests/app_integration/take_workflow.rs#L253) checks movement through the anchor, Escape, Keep, mark retention and the effective hints.

[Pending changes](../crates/app/src/live_session/changes.rs#L418) decide which changes can be cancelled. Back attempts cancellation once, then navigates only if nothing was cancelled. [Staging](../crates/app/src/live_session/staging.rs#L133) owns leaving an empty queue from both Jam and Studio. Check command parity during a late landing and automatic loop restart.

**Frame review.** Read the complete [Take projection](../crates/app/src/view/take.rs) and followed its journal summary, badge, bar flags, error text and footer to the Take renderer. Inspected the recording fixture and the sealed 60-bar take. The projection still copies the cached rows and markers into an owned frame. Check cost on an exceptionally long take before changing the cache. Journal retention and write authority are independent open reviews.

**Playback authority from 1bfff087.** Codex moved audition routing into [AuditionRequest](../crates/app/src/controller/dispatch/playback/preview.rs#L49). Rack, zone, sample, preset, note and placement gestures share the same source selection and preview lifetime. The [toggle operation](../crates/app/src/controller/dispatch/playback/preview.rs#L240) owns replacement, cancellation and feedback. The [lane operation](../crates/app/src/controller/dispatch/playback/preview.rs#L898) uses the rack directly for an empty lane and propagates errors when an existing part cannot play. [Jam](../crates/app/src/controller/dispatch/studio.rs#L214) coordinates preview rollback and held-note release. [Take selection](../crates/app/src/controller/dispatch/playback/perform.rs#L838), loading, explicit saves and discard are dispatch operations.

[Mix and bypass targets](../crates/app/src/controller/dispatch/mixer.rs#L9) restrict which subjects can receive each switch. [Keyboard targeting](../crates/app/src/controller/editor/input/normal.rs#L460) shares the mute and solo resolver and supplies a target. Dispatch reads the current value. [Live timing](../crates/app/src/controller/dispatch/material.rs#L2320) owns assignment, cycling, reset, bounds and per-field coalescing for transport, settings, properties and wire requests.

**Integrated checks from 1bfff087.** Formatting and both strict Clippy configurations passed. The workspace passed 1,827 tests plus the projection timing case run separately. The debug engine passed 140, minimal CLI passed 12, release audio passed 11 and both selected Metal suites passed. In the isolated release editor, changing launch timing to two bars from Song Properties, the transport radial or the control socket produced identical project data. A pointer toggle reversed a staged keyboard mute on Bass. Fire left the project clean. Jam entered and exited, keyboard Stop returned a socket-started score audition to the song, and typed Stop released the Reese preview note while retaining its browser trial. Cancel restored the original project and flags. The [timing message](../crates/app/src/controller/dispatch/material.rs#L2391) still formats a one-step tolerance as “1 steps”. Keep pluralization with the feedback review.


`LiveSession` prepares transport, overrides, stage, audition and journal changes. [Staging](../crates/app/src/live_session/staging.rs) owns ordered replacement by target, explicit values versus toggles and bulk flag clears. [Landing](../crates/app/src/live_session/changes.rs#L506) resolves the destination visit and prepares the shared boundary. [History](../crates/app/src/controller/dispatch/playback/document.rs#L1721) consumes a pending target before stepping the document. The [review ring](../crates/app/src/controller/editor/radial/mod.rs#L1071) reads the current queue throughout its lifetime.

Journal mutation, retention, allocation, growth and summary caching live under [TakeSession](../crates/app/src/live_session/takes.rs#L130). Check [take publication](../crates/app/src/controller/dispatch/playback/perform/take_files.rs) with suggested, explicit and native destinations. Check landing, retry and keep across a loop and a failed seal.

- [ ] [`src/live_session.rs`](../crates/app/src/live_session.rs)
- [ ] [`src/live_session/changes.rs`](../crates/app/src/live_session/changes.rs)
- [ ] [`src/live_session/clock.rs`](../crates/app/src/live_session/clock.rs)
- [ ] [`src/live_session/song.rs`](../crates/app/src/live_session/song.rs)
- [ ] [`src/live_session/staging.rs`](../crates/app/src/live_session/staging.rs)
- [ ] [`src/live_session/takes.rs`](../crates/app/src/live_session/takes.rs)
- [ ] [`src/live_session/takes/files.rs`](../crates/app/src/live_session/takes/files.rs)
- [ ] [`src/live_session/takes/summary.rs`](../crates/app/src/live_session/takes/summary.rs)
- [ ] [`src/live_session/tests.rs`](../crates/app/src/live_session/tests.rs)
- [ ] [`src/controller/dispatch/playback/transport.rs`](../crates/app/src/controller/dispatch/playback/transport.rs)
- [ ] [`src/controller/dispatch/playback/perform.rs`](../crates/app/src/controller/dispatch/playback/perform.rs)
- [ ] [`src/controller/dispatch/playback/perform/take_files.rs`](../crates/app/src/controller/dispatch/playback/perform/take_files.rs)
- [ ] [`src/controller/dispatch/playback/overrides.rs`](../crates/app/src/controller/dispatch/playback/overrides.rs)
- [ ] [`src/controller/dispatch/playback/overrides/keep.rs`](../crates/app/src/controller/dispatch/playback/overrides/keep.rs)
- [ ] [`src/controller/dispatch/bounce.rs`](../crates/app/src/controller/dispatch/bounce.rs)
- [ ] [`src/controller/dispatch/bounce/tests.rs`](../crates/app/src/controller/dispatch/bounce/tests.rs)

## MIDI and capture

**Profile authority based on eae129ac.** The picker, reset and named action use [device choice](../crates/app/src/controller/hardware/owner.rs#L631). Hardware validates the profile and decides whether any mappings or a custom profile would be lost. [Review](../crates/app/src/controller/hardware/owner.rs#L568) retains the proposed change and mapping generation. [Confirmation](../crates/app/src/confirmation.rs) issues a single-use approval. Hardware rejects a changed generation before applying it. The integrated MIDI suite covers unknown profiles, cancellation, persistence, mapping removal and clearing. Still verify a changed mapping while a confirmation is open and the physical controller's feedback after approval.

**Note entry from 8d877384.** [Jam and MIDI](../crates/app/src/controller/editor/input/jam.rs#L200) address the attack together. [Recording](../crates/app/src/controller/dispatch/midi_recording.rs#L277) writes at the requested scope. [Source reads](../crates/app/src/controller/editor/workspace/subject.rs#L337) use the same trace as navigation and require an unambiguous clock. A [recorded chord](../crates/app/src/controller/hardware/capture_session/midi.rs#L29) follows the private copy made by its first note. Tests include delayed inputs, local exceptions longer than the period, wrong visits, live overrides, a different Jam lane, rejected writes, a scope change and a [quiet note](../crates/app/src/controller/hardware/midi/tests.rs#L508). Exercise simultaneous controllers, changed routing between attacks and loop reentry with physical MIDI.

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
- [ ] [`src/controller/dispatch/midi_recording.rs`](../crates/app/src/controller/dispatch/midi_recording.rs)
- [ ] [`src/controller/hardware/midi/tests.rs`](../crates/app/src/controller/hardware/midi/tests.rs)
- [ ] [`src/controller/hardware/devices.rs`](../crates/app/src/controller/hardware/devices.rs)
- [ ] [`src/controller/dispatch/recording.rs`](../crates/app/src/controller/dispatch/recording.rs)

## Resources and trials

**Catalog ownership.** [Explicit supply](../crates/app/src/controller/dispatch/playback/assets.rs#L430), [rescan](../crates/app/src/controller/dispatch/app.rs#L615) and [directory changes](../crates/app/src/controller/dispatch/playback/assets.rs#L404) need an integrated publication review. Verify selected preset identity, retained explicit roots, browser reconciliation and invalidation of obsolete decodes on reload and project relocation.

**Catalog completion from b6bcc292.** The [save notification](../crates/app/src/controller/dispatch/playback/assets.rs#L430) is private to catalog publication. Only the successful preset writer can reach it. The [directory transition](../crates/app/src/controller/hardware/preferences.rs#L53) issues the preset root change needed to refresh search results. Duplicates, invalid paths and missing removals cannot request a refresh. Native and typed directory entry return the same change effects.

**Still open.** Review selection when a rescan removes a preset, including under nested sheets, with the [deferred identity work](bindings.md#live-projection-and-stable-identity). Check that no hidden browser can accept an outdated item and that changing the library never transfers a held gesture to another item.

**Generated samples from 8f84dd66.** A [prepared file](../crates/app/src/controller/dispatch/playback/assets/library.rs#L21) accompanies a new sampler assignment through the [ordinary edit transaction](../crates/app/src/controller/dispatch/playback/document.rs#L1525). The [bounce and recording cases](../crates/app/src/controller/dispatch/bounce/tests.rs#L100) both published an extra row before the fix. They now preserve rows, dirty state, audio, Redo and the failed WAV on a decode or live preparation failure. Successful retry publishes one assignment and one additional row. Review the separate [RIFF metadata write](../crates/app/src/controller/editor/sample_deck.rs#L1354), late replacement of file bytes and repeated completion of the same bounce request.

`AssetCatalogs` owns searches, generations and decoded buffers. [SessionSource](../crates/app/src/controller/dispatch/session.rs#L17) prepares the incoming catalog before conversion and [ProjectCatalogs](../crates/app/src/controller/dispatch/playback/assets.rs#L90) supplies the bank for both scores. Check rejected publication and late decode across Open, Undo and Save As. Verify all remaining callers preserve configured, explicit-only and injected catalog semantics.

[Groove export authorization](../crates/app/src/controller/dispatch/playback/document/persistence/groove.rs#L281) checks input, document, bank generation, canonical destination and existing bank contents. Verify file identity between the last read and replacement when another process writes concurrently. Reconcile the [value entry limit](../crates/app/src/controller/editor/value_editor.rs#L1933) with [groove name validation](../crates/core/src/filter_patterns.rs#L175). Verify playback after reopening a song or take whose external slot definitions changed. The file stores slot numbers without bank identity.

- [ ] [`src/controller/dispatch/playback/assets.rs`](../crates/app/src/controller/dispatch/playback/assets.rs)
- [ ] [`src/controller/dispatch/playback/assets/decoder.rs`](../crates/app/src/controller/dispatch/playback/assets/decoder.rs)
- [ ] [`src/controller/dispatch/playback/assets/decoder/tests.rs`](../crates/app/src/controller/dispatch/playback/assets/decoder/tests.rs)
- [ ] [`src/controller/dispatch/playback/assets/library.rs`](../crates/app/src/controller/dispatch/playback/assets/library.rs)
- [ ] [`src/controller/dispatch/playback/assets/waveforms.rs`](../crates/app/src/controller/dispatch/playback/assets/waveforms.rs)
- [ ] [`src/preview_browser.rs`](../crates/app/src/preview_browser.rs)
- [ ] [`src/controller/editor/browser.rs`](../crates/app/src/controller/editor/browser.rs)
- [ ] [`src/controller/editor/preset_browser.rs`](../crates/app/src/controller/editor/preset_browser.rs)
- [ ] [`src/controller/editor/groove_browser.rs`](../crates/app/src/controller/editor/groove_browser.rs)
- [ ] [`src/controller/dispatch/playback/document/persistence/groove.rs`](../crates/app/src/controller/dispatch/playback/document/persistence/groove.rs)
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

[Controls](../crates/app/src/controls.rs) is a read-only projection of the active workspace, parameters and flags. The [row action](../crates/app/src/controller/editor/control.rs) supplies typed intent. [Exact entry](../crates/app/src/controller/editor/value_editor.rs) validates input for preview and returns typed replies directly. Test zone selection changes, removal with ID reuse, stale modules, held note voices, placement spans, MIDI Learn, pin edits and failed writes retaining the input. Check that opening a field releases held notes and leaves preview ownership intact. Verify keyboard, picker and Studio entry after integration. Confirm that all Score controls still have direct typed routes after removing unused rack row cases.

- [ ] [`src/controller/editor/control.rs`](../crates/app/src/controller/editor/control.rs)

Control focus resolves a typed target. The descriptor and edit owner decide supported operations, limits, formatting, nudges and commit. Compare graph reachability in `src/controls.rs:305` with scoped core traversal. Check every parameter family with automation, manual gesture, exact entry, reset, MIDI and playback. Keep trim and effective level distinct.

**Parameter review from 41339bb7.** [Parameter operations](../crates/app/src/param_ops.rs#L80) bind the domain descriptor to the active sampler bounds and use the same conversion for normalized input, native values, paired gestures and MIDI pickup. [Duck fields](../crates/app/src/controls.rs#L67) own their control metadata and edit identity. Check the remaining per-family capability matches, especially availability during an audible trial. A rejected edit must preserve the trial and the next controller position.

- [ ] [`src/controls.rs`](../crates/app/src/controls.rs)
- [ ] [`src/controls/focus.rs`](../crates/app/src/controls/focus.rs)
- [ ] [`src/param_ops.rs`](../crates/app/src/param_ops.rs)
- [ ] [`src/param_ops/score.rs`](../crates/app/src/param_ops/score.rs)
- [ ] [`src/controller/editor/macros.rs`](../crates/app/src/controller/editor/macros.rs)
- [ ] [`src/controller/editor/links.rs`](../crates/app/src/controller/editor/links.rs)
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
- [ ] [`src/controller/editor/verbs.rs`](../crates/app/src/controller/editor/verbs.rs)
- [ ] [`src/commands/hints.rs`](../crates/app/src/commands/hints.rs)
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
- [ ] [`src/controller/dispatch/authoring.rs`](../crates/app/src/controller/dispatch/authoring.rs)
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

**Read boundary.** [FrameProjection](../crates/app/src/view/mod.rs#L550) binds immutable inputs, the live snapshot and query time for a frame. Migrate the remaining readers of session helpers. Check graph traversal, parameter calculations and overlay queries against the domain owners.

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
- [x] [`src/view/take.rs`](../crates/app/src/view/take.rs)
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
