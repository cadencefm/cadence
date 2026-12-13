# Binding and hint review

[Ownership review](../REFACTOR.md) · [App files](app.md) · [GUI files](gui.md) · [Host files](host.md) · [Input contract](../ARCHITECTURE.md#input-and-command-ownership)

**Open across the editor.** Review every bound action, every place a user can discover it and every adapter that can invoke it. [Issue 58](https://github.com/cadencefm/cadence/issues/58) covers part of this work. The reported dialogs are examples of a wider break between resolution and presentation.

## One action through the whole system

1. Start with the [responder stack](../crates/app/src/input/responder.rs#L11), the current [overlay](../crates/app/src/state.rs#L87), [lens](../crates/app/src/layout.rs#L140), mode, field, selection, pending chord and captured gesture. Include conditional, disabled, intercepted and unbound actions. Distinguish physical key identity, text, logical key and command.
2. Follow the effective binding to a typed intent with an explicit subject. The relevant domain owner decides eligibility, effects, undo, cancellation and failure. Different actions can deliberately share a gesture in disjoint contexts. A shortcut collision in one context needs a single precedence decision.
3. Trace the inverse query from that same intent and context to the actual label or absence of a label. Start at [ShortcutIndex](../crates/app/src/commands/shortcuts.rs#L20) and [the binding tables](../crates/app/src/commands/bindings.rs). Account for aliases, modifiers, platform spelling, radial paths and repeatability. Presentation receives a ready label. It must never guess the key from a character, title, index, color or input device.
4. Follow that result through the [frame](../crates/app/src/view/mod.rs#L298) to the visible command surface. Inspect the rendered result and invoke it. Confirm the same typed operation through every other applicable route. Also start from every displayed hint and run it in the context it claims. Discoverability can live in a contextual footer, button, palette or Help. Avoid a static shortcut list in each lens.
5. Change context while held, during text entry and after stacking a second sheet. Check release, invalidation, cancel, restored focus and repeat. Confirm a change to a binding propagates to all its consumers. Never require a mouse-only command to invent a keyboard shortcut.

## Target selection and focus transfer

**Fit reproduced in the release editor from 8d877384.** Open a shared 16-step phrase on two lanes and two visits. Pin the D visit on Supersaw in Local. Open the C visit on Anthem Lead in a following tile. Focus Local, then move over the C editor. The scope stays Local until [Fit](../crates/app/src/input/normal.rs#L1017) changes it to Definition even though both entire phrases fit. Enter then meters only Anthem Lead. Repeat this check with focus reversed and compare keyboard, wheel, pinch and radial targets before closing the viewport decision.

**Musical subjects from 8d877384.** [Enter, the destination link, Sound Rack and Back](../crates/app/tests/app_integration/material_workflow.rs#L1106) agree on a pinned visit while Score points elsewhere. The phrase plays the definition through that instrument. [Local](../crates/app/tests/app_integration/material_workflow.rs#L1274) keeps the addressed visit with either an implicit or explicit placement. Still compare stationary hover, moving hover and a positioned radial with a different focused tile. Verify the next command, current hints and disabled actions after a target disappears.

**Open policy decision.** A user reported that pressing Fit with tile A active and the pointer over B fits B and activates it. [The binding](../crates/app/src/commands/bindings.rs#L143) leads to [the normal handler](../crates/app/src/input/normal.rs#L388) and [an explicit hover-to-focus transfer](../crates/app/src/input/normal.rs#L1017) before fitting. By comparison, [keyboard zoom and reset](../crates/app/src/workspace/zoom.rs#L261) start with the focused lens. [Pointer viewport dispatch](../crates/app/src/pointer/viewport.rs#L57) reads ambient hover for several operations. The [layout radial](../crates/app/src/radial/leaders.rs#L335) calls a reset “Fit / Reset Zoom”. Check which lenses distinguish fitting content from restoring default scale or resetting pan.

The [interaction spec](../docs/spec/lenses-and-interaction.md#32-trackpad-scroll--zoom-ergonomics) calls for fitting the active viewport. It also gives the hovered Mixer, Bank or Macros tile both zoom axes, and distinguishes hover-first entity verbs from pointer zoom anchors. Establish a common rule for four independent decisions. Which responder can consume this action? Which tile and subject does it address? What point anchors a spatial change? May the action change focus or selection? Resolve the address and permitted focus effect in Workspace before dispatch. Never focus a tile merely to make an operation addressable.

Candidate for evaluation, pending review of all command families. Keyboard viewport actions use the focused tile. Pointer gestures address their originating tile without implicitly claiming keyboard focus. Explicit navigation and activation may transfer focus. Contextual entity verbs can use a valid hover under the agreed precedence. A positioned radial may have an explicit subject. Hints, palette and feedback must describe the same resolution. Document the agreed product rule in the interaction spec when settled. Avoid a key-specific exception.

- [ ] For each family, compare focus A with pointer over A, B, an inert header or blank space. Try stationary redraw, real movement, click, wheel and pinch after keyboard navigation.
- [ ] Repeat with distinct lenses and same-kind twins, pinned and following, overlaid and maximized, and after the target changes or closes. Compare direct keys, chords, palette, global and contextual radials, explicit pointer and remote routes.
- [ ] Record focused tile, addressed tile, selection, viewport and status before and after. Verify the next edit acts on the intended subject. Include unsupported actions and stale targets. A rejected command must not claim a successful zoom or redirect to an unrelated tile.

## Known failures and verification targets

**Recording from 8adc2c50.** [Confirmation](../crates/app/src/confirmation.rs#L81) resolves the default acceptance of a failed write to Retry Save. Explicit confirmation discards the current buffer and Cancel keeps it. Verify pointer, keyboard and displayed choices in a narrow window, especially when a previous sheet is visible. Confirm hints still belong to the wider projection review.

**File actions from 2ba2a728.** [SaveRow](../crates/app/src/file_hub/mod.rs#L252) supplies Save destinations to presentation, action and chooser. The [Export table](../crates/app/src/file_hub/actions.rs#L195) still addresses rows numerically. [File Hub status](../crates/app/src/file_hub/mod.rs#L594) and [row descriptions](../crates/app/src/view/overlays.rs#L284) still embed key labels. [Browser aliases](../crates/app/src/commands/browser.rs#L84) accept both cases for sample audition and only uppercase for presets. Resolve intended scope, then compare displayed hints to dispatch in every submode. The [sounding trial test](../crates/app/src/preview_browser.rs#L358) invokes the current preset binding.

- **Missing projection.** [App::hints](../crates/app/src/hints.rs#L746) builds lists for [File Hub](../crates/app/src/hints.rs#L398), [sample, preset and groove browsers](../crates/app/src/hints.rs#L539) and other contexts. Its direct callers in this checkout are tests. [ChromeView](../crates/app/src/view/mod.rs#L337), [overlay projections](../crates/app/src/view/overlays.rs#L131) and [sheet dispatch](../crates/gui/src/overlays/mod.rs#L192) lack a shared way to present that list. Other consumers such as palette shortcuts already have independent projections. Verify actual visibility while browsing, filtering and editing. Checking the computed list alone misses this bug.
- **Destructive confirmation, partial.** [Choices](../crates/app/src/confirmation.rs#L75) now supply eligibility to the [shortcut resolver](../crates/app/src/commands/shortcuts.rs#L187), [computed hints](../crates/app/src/hints.rs#L333), [frame](../crates/app/src/view/overlays.rs#L1264), [keyboard](../crates/app/src/input/responder.rs#L165) and [pointer](../crates/app/src/pointer/overlay.rs#L393). Both inputs submit typed responses. Dirty New now offers the same Save action in controller hints and on the button. **Still open** — shortcut labels are absent from rendered dialogs. Check the full matrix of Save, Save As, Discard and Cancel on New, Open, Import and Quit. Include replacement, unsaved Take, disabled actions and button identity after an intervening state change. Trace other overlay buttons that still synthesize keys.
- **Commands with different effects.** [Palette Undo](../crates/app/src/palette.rs#L1514) and the [keyboard](../crates/app/src/input/route.rs#L129) undo different things during staging. Review can fire immediately. Verify each alias against the queue, flags, history, status and sound. Compare [radial badges](../crates/app/src/radial/builders.rs#L629) with [dialog assignments](../crates/app/src/commands/dialog.rs#L25).
- **Field eligibility.** [Property hints](../crates/app/src/hints.rs#L515) describe filtering even where slash is literal text. [Settings hints](../crates/app/src/hints.rs#L649) and [row actions](../crates/app/src/state/settings.rs#L300) disagree about folder commands. Compare fields in browse, edit, search and invalid states.
- **Performance mapping.** The [Jam drawing code](../crates/gui/src/overlays/hud.rs#L506) reconstructs the [keyboard mapping](../crates/app/src/input/keyboard.rs#L6). Compare lane keys, accidentals, accent, octave and bank changes across keyboard and HUD. [Lane layer handling](../crates/app/src/input/responder.rs#L217) can precede chord lookup while [HUD clicks](../crates/app/src/pointer/performance.rs#L38) follow a separate route.
- **Source-review hypotheses to reproduce.** Compare [platform translation](../crates/gui/src/keys.rs#L68) with [release](../crates/app/src/input/route.rs#L34) for comma held across Shift and M held across Cmd. Verify the original note stops. Try a pending lane followed by a modified chord or a pie key. Compare Phrase Bloom rest entry with armed Learn and [unlearn](../crates/app/src/commands/bindings.rs#L169). Check composed characters, AltGr, dead keys and [scripted text](../crates/app/src/keys.rs#L183) interrupted by a closing field. Record native and simulated outcomes separately.

## Coverage by context

Keep each row open until every applicable verb and submode has evidence. Expand any row into outstanding cases as they surface. Add newly discovered responders and consumers during file review. Keep the actual mapping in the command owner.

- [ ] Native keys, platform command translation, text composition, key-up, repeat, lost focus, emergency stop, close and global chords.
- [ ] Studio direct lens keys, transport, edit, history, selection, clipboard, prefixes, alternate commands, layout and mode transitions.
- [ ] Targeting and focus matrix above, including Fit, zoom, reset, scrolling, entity verbs, selection, activation and navigation.
- [ ] Score with Form, Placements, Overview, Roll, selection ranges, silence and inherited or visit-local scope.
- [ ] Material Rack including every node editor, transforms, branching, Phrase Bloom, ghost voices and audition.
- [ ] Bank, Orbit and both maps including navigation, selection and return under Pin and Follow.
- [ ] Sound Rack including every rack role, zones, modules, quick controls, patchbay, inserts and modulation.
- [ ] Mixer, Output and every Effect kind including detail rows, bypass, sends and selection changes.
- [ ] Sample, Macros, Devices and Take including absent targets, active Learn, capture and unsaved performances.
- [ ] Jam, staging, lane layer, bank switching, held notes, hardware feedback and HUD actions.
- [ ] All target rings and [leaders](../crates/app/src/radial/mod.rs#L103) including Go, Transport, Window, Lens, Stage and Interpolation. Include children, overflow, disabled petals, marking, sculpt, reset, binding, exact entry and back.
- [ ] Every confirmation kind, including exits with both a dirty project and an unsaved take.
- [ ] File Hub Quick, Browse, Import, Save and Export, including paths, numbers, option rows, search, native dialogs and results.
- [ ] Sample, preset and groove browsers including categories, reload, audition, bank selection, preview, accept and cancel.
- [ ] Every picker purpose and workflow sheet, including nested authoring, choice, folder, reference, numeric, text and search states.
- [ ] Value input, inline rename, Settings, Song Properties, Help, Inspect, Assets, event provenance, search and returning to a parent frame.
- [ ] Palette static and dynamic actions, aliases, shortcut badges and Help contexts. Verify before and after the palette itself takes focus.
- [ ] All feedback channels including prompts, errors, status, contextual hints, footer, visible button actions and inline badges. Verify actual presentation at supported scales and constrained widths.
- [ ] Native pointer and simulated gestures, hover, drag, drop, scroll, pinch, double-click and marking. Include cancellation on stale identity.
- [ ] MIDI Learn, profile versus user assignments, live recording, held inputs, feedback and reconnect. Distinguish deliberate multi-action mappings from accidental double dispatch.
- [ ] Script, CLI, ctl, MCP, typed actions and example key sequences. Preserve intentional differences such as finite scripted presses and held physical notes.

## Evidence

For each checked group, record the revision, contexts, commands exercised, effective route, rendered surface, resulting state and any intentional differences. Include one intercepted or unavailable case wherever a responder changes the outcome. Link a behavioral test or reproducible editor session. Report missing hardware coverage explicitly. No group has completed that review yet.

Partial evidence from the [Metal confirmation fixture](../crates/gui/tests/gpu/mixer_and_metering.rs#L489) on the review branch. Dirty Quit rendered Save & Quit, Discard & Quit and Cancel. The dialog and footer showed no shortcut labels, even in this case where the hint builder includes Save. Check the same distinction on dirty New and Open as part of the review.
