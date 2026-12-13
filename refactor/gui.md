# cadence-gui

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to [crates/gui](../crates/gui/). Follow the [design system](../docs/spec/design-system.md) and [interaction contracts](../docs/spec/lenses-and-interaction.md). The renderer receives FrameView and Theme. Inputs use frame identity, HitMap and typed operations. UI review here concerns correctness and ownership.

**Window bridge based on eae129ac.** [Window input](../crates/gui/src/lib.rs) submits typed keys and `StudioCommand::Quit` for native close. The editor restored a maximized 3456 × 2104 backing surface at scale 2 with an isolated configuration. The [integrated checks](../REFACTOR.md#resolve-the-initiating-subject-and-command) regenerated 258 GPU frames. Inspected the Mixer fader at 85%, 100% and 150% in dark and light, with a shared hover and focus frame. Check native capture, held keyboard notes and focus loss with active text entry.

The window reports a batch of [visible pane capacities](../crates/gui/src/layout.rs). Hover observations distinguish remeasurement from physical contact. Verify focus loss with a held Jam note or key pie, then verify redraw, keyboard focus and pointer target on return across scales and hidden sibling tiles.

## Window and frame integration

**Take input based on ecb109d5.** [Keyboard translation](../crates/gui/src/keys.rs) and [bar-card clicks](../crates/gui/src/pointer/click/selection.rs#L346) send the same normalized modifier flags. The app resolves extend versus replace. Inspected the regenerated Metal recording frame with bars 2–4 highlighted. The [Take viewport](../crates/gui/src/decks/take.rs#L155) recenters on a cursor move. Re-read the visible bar before each hit in the [live case](bindings.md#evidence). Check focus after a native pointer update during scripted input.

**Shutdown from 8adc2c50.** [GUI dispatch](../crates/gui/src/lib.rs#L855) uses the completed host result, including asynchronous continuation outcomes. Test the real system chooser and window termination while recording and after a failed save. Check that no queued command executes after an approved terminal result.

Translate physical input once and preserve held identity on release. Verify native versus scripted events, stationary hover, window focus changes, scale changes, visible tiles and measured capacities. Follow actual response hints from the active frame into header, status or overlay presentation. Compare session commands with visual feedback and check [target selection separately from focus transfer](bindings.md#target-selection-and-focus-transfer).

- [ ] [`Cargo.toml`](../crates/gui/Cargo.toml)
- [ ] [`src/lib.rs`](../crates/gui/src/lib.rs)
- [ ] [`src/keys.rs`](../crates/gui/src/keys.rs)
- [ ] [`src/layout.rs`](../crates/gui/src/layout.rs)
- [ ] [`src/metrics.rs`](../crates/gui/src/metrics.rs)
- [ ] [`src/chrome.rs`](../crates/gui/src/chrome.rs)
- [ ] [`src/chrome/header.rs`](../crates/gui/src/chrome/header.rs)
- [ ] [`src/headless.rs`](../crates/gui/src/headless.rs)

## Display and GPU

Restrict clip changes and color construction to their owners (`display.rs:744`, `theme.rs:17`). Review painter order, clipping and hit shapes together. Validate host memory layouts against shaders, textureless font outlines, glyph fallback, scale and headless rendering. Check font packaging and attribution with the renderer.

- [ ] [`src/display.rs`](../crates/gui/src/display.rs)
- [ ] [`src/hit.rs`](../crates/gui/src/hit.rs)
- [ ] [`src/theme.rs`](../crates/gui/src/theme.rs)
- [ ] [`src/icon.rs`](../crates/gui/src/icon.rs)
- [ ] [`src/font.rs`](../crates/gui/src/font.rs)
- [ ] [`src/gpu/bloom.wgsl`](../crates/gui/src/gpu/bloom.wgsl)
- [ ] [`src/gpu/mod.rs`](../crates/gui/src/gpu/mod.rs)
- [ ] [`src/gpu/scope.wgsl`](../crates/gui/src/gpu/scope.wgsl)
- [ ] [`src/gpu/sdf_quad.wgsl`](../crates/gui/src/gpu/sdf_quad.wgsl)
- [ ] [`src/gpu/slug.wgsl`](../crates/gui/src/gpu/slug.wgsl)
- [ ] [`assets/fonts/IntelOneMono-Bold.ttf`](../crates/gui/assets/fonts/IntelOneMono-Bold.ttf)
- [ ] [`assets/fonts/IntelOneMono-OFL.txt`](../crates/gui/assets/fonts/IntelOneMono-OFL.txt)
- [ ] [`assets/fonts/IntelOneMono-Regular.ttf`](../crates/gui/assets/fonts/IntelOneMono-Regular.ttf)
- [ ] [`assets/fonts/JetBrainsMono-Bold.ttf`](../crates/gui/assets/fonts/JetBrainsMono-Bold.ttf)
- [ ] [`assets/fonts/JetBrainsMono-Regular.ttf`](../crates/gui/assets/fonts/JetBrainsMono-Regular.ttf)
- [ ] [`assets/fonts/OFL.txt`](../crates/gui/assets/fonts/OFL.txt)

## Shared widgets

Widgets own geometry and visual thresholds. Views supply actual values, addresses and labels. Inspect repeated dial, meter, pill, capsule and list algorithms. Compare `radial_halo.rs:364` with the pattern halo. Verify the same hit, drag and bounded value across different lens hosts and scales.

- [ ] [`src/widgets/layout_stack.rs`](../crates/gui/src/widgets/layout_stack.rs)
- [ ] [`src/widgets/mod.rs`](../crates/gui/src/widgets/mod.rs)
- [ ] [`src/widgets/param_pill_strip.rs`](../crates/gui/src/widgets/param_pill_strip.rs)
- [ ] [`src/widgets/primitives.rs`](../crates/gui/src/widgets/primitives.rs)
- [ ] [`src/widgets/radial_halo.rs`](../crates/gui/src/widgets/radial_halo.rs)
- [ ] [`src/widgets/rotary_dial.rs`](../crates/gui/src/widgets/rotary_dial.rs)
- [ ] [`src/widgets/studio.rs`](../crates/gui/src/widgets/studio.rs)

## Score and composition

Score projects evaluated occurrences, explicit silences and stable references. Material Rack, Orbit and the maps preserve musical scope and route actions through the same source. Check a pickup, merged inputs, overlapping uses, zoom and a pinned sibling. Test `pattern.rs:76` with 1,200 logical pixels and 20 rows. Increasing zoom must preserve or increase row height.

- [ ] [`src/decks/mod.rs`](../crates/gui/src/decks/mod.rs)
- [ ] [`src/decks/arrange/mod.rs`](../crates/gui/src/decks/arrange/mod.rs)
- [ ] [`src/decks/arrange/overview.rs`](../crates/gui/src/decks/arrange/overview.rs)
- [ ] [`src/decks/arrange/placements.rs`](../crates/gui/src/decks/arrange/placements.rs)
- [ ] [`src/decks/arrange/roll.rs`](../crates/gui/src/decks/arrange/roll.rs)
- [ ] [`src/decks/bank.rs`](../crates/gui/src/decks/bank.rs)
- [ ] [`src/decks/composition.rs`](../crates/gui/src/decks/composition.rs)
- [ ] [`src/decks/material_rack.rs`](../crates/gui/src/decks/material_rack.rs)
- [ ] [`src/decks/orbit.rs`](../crates/gui/src/decks/orbit.rs)
- [ ] [`src/decks/pattern.rs`](../crates/gui/src/decks/pattern.rs)
- [ ] [`src/decks/cable_graph.rs`](../crates/gui/src/decks/cable_graph.rs)
- [ ] [`src/decks/graph.rs`](../crates/gui/src/decks/graph.rs)

## Sound and performance

**Recording input open from eae129ac.** [Sample deck GPU fixtures](../crates/gui/tests/gpu/sample_deck.rs) use the same arm and peak handoff as the device host. Verify the accepted arm, sample preview and audio meter after rebuilding the workspace.

The projected rack, device and parameter own identity. Compare instrument pods, bus cards, patchbay, effects, Mixer, Sample, Output, Macros, Devices and Take with the same control selected. Check bypass, eligibility, meter units and effective values. Verify display, hit geometry and viewport capacity together at small and large scales.

- [ ] [`src/decks/effect/drive.rs`](../crates/gui/src/decks/effect/drive.rs)
- [ ] [`src/decks/effect/dynamics.rs`](../crates/gui/src/decks/effect/dynamics.rs)
- [ ] [`src/decks/effect/eq.rs`](../crates/gui/src/decks/effect/eq.rs)
- [ ] [`src/decks/effect/filter.rs`](../crates/gui/src/decks/effect/filter.rs)
- [ ] [`src/decks/effect/mod.rs`](../crates/gui/src/decks/effect/mod.rs)
- [ ] [`src/decks/effect/reverb.rs`](../crates/gui/src/decks/effect/reverb.rs)
- [ ] [`src/decks/effect/time.rs`](../crates/gui/src/decks/effect/time.rs)
- [ ] [`src/decks/instrument/bus.rs`](../crates/gui/src/decks/instrument/bus.rs)
- [ ] [`src/decks/instrument/cards.rs`](../crates/gui/src/decks/instrument/cards.rs)
- [ ] [`src/decks/instrument/mod.rs`](../crates/gui/src/decks/instrument/mod.rs)
- [ ] [`src/decks/instrument/panel.rs`](../crates/gui/src/decks/instrument/panel.rs)
- [ ] [`src/decks/instrument/patchbay.rs`](../crates/gui/src/decks/instrument/patchbay.rs)
- [ ] [`src/decks/instrument/tests.rs`](../crates/gui/src/decks/instrument/tests.rs)
- [ ] [`src/decks/instrument/visuals/mod.rs`](../crates/gui/src/decks/instrument/visuals/mod.rs)
- [ ] [`src/decks/instrument/visuals/plots.rs`](../crates/gui/src/decks/instrument/visuals/plots.rs)
- [ ] [`src/decks/instrument/zones.rs`](../crates/gui/src/decks/instrument/zones.rs)
- [ ] [`src/decks/macros.rs`](../crates/gui/src/decks/macros.rs)
- [ ] [`src/decks/midi.rs`](../crates/gui/src/decks/midi.rs)
- [ ] [`src/decks/mixer.rs`](../crates/gui/src/decks/mixer.rs)
- [ ] [`src/decks/output.rs`](../crates/gui/src/decks/output.rs)
- [ ] [`src/decks/sample.rs`](../crates/gui/src/decks/sample.rs)
- [ ] [`src/decks/sound_link.rs`](../crates/gui/src/decks/sound_link.rs)
- [ ] [`src/decks/take.rs`](../crates/gui/src/decks/take.rs)
- [ ] [`src/decks/vis.rs`](../crates/gui/src/decks/vis.rs)

## Sheets and HUDs

**Recording recovery from 8adc2c50.** The 1300 × 780 live confirmation showed Retry Save, Discard Recording and Cancel. The [footer](../crates/gui/src/chrome.rs#L190) kept the recovery reminder visible, but a long absolute directory truncated the cause of the write failure. During the text-fit review, verify the reason and destination are both accessible at narrow widths and increased scale.

Follow the [entire binding review](bindings.md) for overlays, including split browsers, confirmation and Jam. Inspect `overlays/mod.rs:192` and each sheet projection before individual paint functions. All controls consume resolved commands and labels. Verify hidden, disabled and stale entries cannot activate. Check Jam lane identity and overflow against `decks/mod.rs:180` and `overlays/hud.rs:330,442,631`.

- [ ] [`src/overlays/authoring.rs`](../crates/gui/src/overlays/authoring.rs)
- [ ] [`src/overlays/browser.rs`](../crates/gui/src/overlays/browser.rs)
- [ ] [`src/overlays/file_hub.rs`](../crates/gui/src/overlays/file_hub.rs)
- [ ] [`src/overlays/groove_browser.rs`](../crates/gui/src/overlays/groove_browser.rs)
- [ ] [`src/overlays/help.rs`](../crates/gui/src/overlays/help.rs)
- [ ] [`src/overlays/hud.rs`](../crates/gui/src/overlays/hud.rs)
- [ ] [`src/overlays/mod.rs`](../crates/gui/src/overlays/mod.rs)
- [ ] [`src/overlays/palette.rs`](../crates/gui/src/overlays/palette.rs)
- [ ] [`src/overlays/preset_browser.rs`](../crates/gui/src/overlays/preset_browser.rs)
- [ ] [`src/overlays/settings.rs`](../crates/gui/src/overlays/settings.rs)
- [ ] [`src/overlays/sheet.rs`](../crates/gui/src/overlays/sheet.rs)
- [ ] [`src/overlays/song_props.rs`](../crates/gui/src/overlays/song_props.rs)
- [ ] [`src/overlays/split_browser.rs`](../crates/gui/src/overlays/split_browser.rs)

## Pointer routing

[Rack and effect cell clicks](../crates/gui/src/pointer/click.rs), [double-clicks](../crates/gui/src/pointer/click/activate.rs) and [resets](../crates/gui/src/pointer/click/controls.rs) send a row intent. Verify a stale addressed row is inert, a discrete parameter wraps only when eligible, opening and resetting a field agree across every initiator, and that focus stays with the addressed lens. Check identity as well as index when a visible list reorders. Keep [controller routing](app.md#parameter-and-relationship-operations) open until verified.

**Pointer integration based on eae129ac.** The [pointer controller](../crates/gui/src/pointer/mod.rs) submits commands and drag boundaries to the typed application entry. The pointer, GPU and synthetic gesture suites passed. The live Mixer identified the selected Music send as Echo at 24%. Confirm that focus movement and stale hits cannot redirect pending commands. Recheck Play, Follow and meter clearing across chrome, menus and key input.

**Cursor routing from b6bcc292.** The combined run caught a vertical lane selection suspending horizontal Follow. [The pointer workflow](../crates/gui/src/pointer/tests.rs#L3545) exercises that distinction. Pointer, hover and keyboard lane selection submit the same typed cursor move. Explicit time movement retains independent Follow policy.

**Material gestures from 8d877384.** [The projected step](../crates/app/src/view/pattern.rs#L493) supplies the velocity stem's voice, gate and value for drawing and hit testing. Codex reviewed the complete [gesture test module](../crates/gui/src/pointer/tests/material_gestures.rs#L10) at 476a8fe1. Its two synthetic projects exercise a root above its lower chord tone, the selected tone, a [change of occurrence](../crates/gui/src/pointer/tests/material_gestures.rs#L88) during a drag and exact restoration by Undo. The separate renderer and event handlers remain open for native pointer capture and grouped selections over subdivided onsets. The [subdivision path](../crates/gui/src/decks/pattern.rs#L2058) still draws one primary stem per onset.

**Viewports from 476a8fe1.** [Wheel and pinch](../crates/gui/src/pointer/scroll.rs#L175) resolve the actual hit independently of hover. Middle drag holds its original address. [Fractional deltas](../crates/gui/src/pointer/scroll.rs#L114) stay with the surface that received them. The control socket no longer supplies a synthetic Move before zoom. Verify native momentum crossing splitters and same-kind retargets during a pan.

Keep click, drag, viewport, wheel, pinch, marking and double-click subject resolution consistent. At [the synthetic second click](../crates/gui/src/pointer/mod.rs#L778) a default audio snapshot replaces the live one. Refresh via the host with the actual frame. Check overlays, capture loss and stale targets with native events and the bridge.

- [ ] [`src/pointer/binding.rs`](../crates/gui/src/pointer/binding.rs)
- [ ] [`src/pointer/click.rs`](../crates/gui/src/pointer/click.rs)
- [ ] [`src/pointer/click/activate.rs`](../crates/gui/src/pointer/click/activate.rs)
- [ ] [`src/pointer/click/controls.rs`](../crates/gui/src/pointer/click/controls.rs)
- [ ] [`src/pointer/click/materials.rs`](../crates/gui/src/pointer/click/materials.rs)
- [ ] [`src/pointer/click/radial.rs`](../crates/gui/src/pointer/click/radial.rs)
- [ ] [`src/pointer/click/selection.rs`](../crates/gui/src/pointer/click/selection.rs)
- [ ] [`src/pointer/click/workspace.rs`](../crates/gui/src/pointer/click/workspace.rs)
- [ ] [`src/pointer/drag.rs`](../crates/gui/src/pointer/drag.rs)
- [ ] [`src/pointer/geometry.rs`](../crates/gui/src/pointer/geometry.rs)
- [ ] [`src/pointer/lens_hit.rs`](../crates/gui/src/pointer/lens_hit.rs)
- [ ] [`src/pointer/marquee.rs`](../crates/gui/src/pointer/marquee.rs)
- [ ] [`src/pointer/mod.rs`](../crates/gui/src/pointer/mod.rs)
- [ ] [`src/pointer/motion.rs`](../crates/gui/src/pointer/motion.rs)
- [ ] [`src/pointer/motion/control.rs`](../crates/gui/src/pointer/motion/control.rs)
- [ ] [`src/pointer/motion/material.rs`](../crates/gui/src/pointer/motion/material.rs)
- [ ] [`src/pointer/motion/sample.rs`](../crates/gui/src/pointer/motion/sample.rs)
- [ ] [`src/pointer/motion/score.rs`](../crates/gui/src/pointer/motion/score.rs)
- [ ] [`src/pointer/motion/workspace.rs`](../crates/gui/src/pointer/motion/workspace.rs)
- [ ] [`src/pointer/patch.rs`](../crates/gui/src/pointer/patch.rs)
- [ ] [`src/pointer/promote.rs`](../crates/gui/src/pointer/promote.rs)
- [ ] [`src/pointer/scroll.rs`](../crates/gui/src/pointer/scroll.rs)
- [ ] [`src/pointer/tests.rs`](../crates/gui/src/pointer/tests.rs)
- [ ] [`src/pointer/tests/list_tiles.rs`](../crates/gui/src/pointer/tests/list_tiles.rs)
- [x] [`src/pointer/tests/material_gestures.rs`](../crates/gui/src/pointer/tests/material_gestures.rs)
- [ ] [`src/pointer/tests/patch_cable.rs`](../crates/gui/src/pointer/tests/patch_cable.rs)
- [ ] [`src/pointer/tests/sheet_gestures.rs`](../crates/gui/src/pointer/tests/sheet_gestures.rs)

## Display and interaction evidence

**Command setup from c64ec17e.** Codex migrated GPU and pointer fixtures to public typed navigation. [The Sample GPU workflow](../crates/gui/tests/gpu/sample_deck.rs#L343) opens Process WAV through the focused Sample radial. It used to render a duplicate picker reachable only through setup code.

Verify scene and hit behavior together. Use real GPU captures in both polarities at 85%, 100% and 150%. Inspect readable actions and actual state after activation. Document whether a physical device or a synthetic event drove the workflow.

- [ ] [`tests/gpu.rs`](../crates/gui/tests/gpu.rs)
- [ ] [`tests/gpu/arrange_and_graph.rs`](../crates/gui/tests/gpu/arrange_and_graph.rs)
- [ ] [`tests/gpu/capture.rs`](../crates/gui/tests/gpu/capture.rs)
- [ ] [`tests/gpu/common.rs`](../crates/gui/tests/gpu/common.rs)
- [ ] [`tests/gpu/fx.rs`](../crates/gui/tests/gpu/fx.rs)
- [ ] [`tests/gpu/mixer_and_metering.rs`](../crates/gui/tests/gpu/mixer_and_metering.rs)
- [ ] [`tests/gpu/patterns_and_overlays.rs`](../crates/gui/tests/gpu/patterns_and_overlays.rs)
- [ ] [`tests/gpu/rack_and_zones.rs`](../crates/gui/tests/gpu/rack_and_zones.rs)
- [ ] [`tests/gpu/sample_deck.rs`](../crates/gui/tests/gpu/sample_deck.rs)
- [ ] [`tests/gpu/shaders.rs`](../crates/gui/tests/gpu/shaders.rs)
- [ ] [`tests/gpu/staging_macros_devices.rs`](../crates/gui/tests/gpu/staging_macros_devices.rs)
- [ ] [`tests/gpu_slug.rs`](../crates/gui/tests/gpu_slug.rs)
- [ ] [`tests/pointer_hit_dispatch.rs`](../crates/gui/tests/pointer_hit_dispatch.rs)
- [ ] [`tests/pointer_hit_dispatch/lens_sources.rs`](../crates/gui/tests/pointer_hit_dispatch/lens_sources.rs)
- [ ] [`tests/pointer_hit_dispatch/sample_markers.rs`](../crates/gui/tests/pointer_hit_dispatch/sample_markers.rs)
