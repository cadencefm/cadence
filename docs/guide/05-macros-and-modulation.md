# 5 · Modulation and live values

[Mixing and effects](04-mixing-fx-and-routing.md) · [Devices and settings](06-devices-audio-and-midi.md)

Choose the clock that should drive the change. A delay throw might happen once in a song. A cutoff accent might follow every note of a reusable phrase. A slow pan might keep moving even when the pitches change. These need different connections.

## Connect a source

Keep the source and destination visible in separate tiles. Pin one tile if selecting the other would change its contents. Start dragging on the source shown below. Move over a compatible dial or fader, check the target label, then release. A drop on empty space makes no connection. Undo a completed connection with `Cmd/Ctrl+Z`.

| Drag from | Drop on | Result |
|---|---|---|
| **Normalized Values** in the Bank, or a normalized stage, side input, monitor header or Patchbay node in Material Rack | An automatable parameter, including a macro | A project modulation that follows song time |
| A **Macro** assignment handle | An automatable sound or score control | A macro binding with an adjustable range |
| A rack **LFO** or **Env** modulator pill or its add-link control | An output, send or insert-effect parameter on the **same rack** | A rack modulation link |
| A voice **LFO** or **Env** module pill | A control on another module with a compatible CV input in the **same zone** | A Patchbay cable to the underlying input |

**Try a delay throw.** Put a Return with delay in your mix and add a send from the lead. Open a normalized Values curve alongside the Mixer. Start the curve low, raise it for the final note and bring it down again. Drag the curve’s stage chip onto the lead’s send amount. Play through the transition and watch the send. If the gesture has no valid target, check that you picked normalized values and that the destination accepts automation.

**Try a pluck.** In Sound Rack, drag the Env module pill onto a compatible Filter cutoff control in that zone. Inspect the new CV cable in Patchbay. Change the cable amount to scale or invert the movement. A second tile can show another part of the same rack, but it does not let a voice cable cross a zone boundary.

You can also open the control’s context menu and inspect its binding choices. **Add Global Modulation** in the palette gives a form for choosing a target and a normalized source. Structural changes such as replacing a module, changing graph inputs or changing a pattern’s underlying period need an edit.

## Build a performance macro

Open **Macros** from `G` → `E` or search for it in the Action Palette. A project provides eight slots, **M1** through **M8**, each with up to sixteen bindings. A project macro can span several racks.

![Project macros and their target ranges](../screenshots/07-macros-deck.png)

1. Pick an unused slot and name it “Lift”.
2. Drag its assignment handle to a filter cutoff. Add a second binding to a reverb send.
3. Adjust the ends of each range. Keep the cutoff within the useful range of the sound. Set a small send range so the tail does not wash out the mix.
4. Try **Invert Binding** on the send. As the sound gets brighter it now gets drier.
5. Sweep the macro across its whole range. Check both extremes as well as the middle. A MIDI control can learn **Lift** as a single destination.

A macro can also drive musical decisions such as lane dynamics or transform velocity. Sound changes can be heard immediately. A change that alters the event stream follows the project’s live edit timing.

## Make an accent travel with a phrase

Use **Add Control Transform** in the Material Rack’s context or the Action Palette. Choose a normalized side curve and the name of a sound control. Each note samples the curve at its onset, including its fractional timing. This lets a different filter setting travel with each hit when the placement moves.

A named Quick Panel pin is a useful target. Cadence also recognizes rack parameters, uniquely named module controls and qualified names such as `Filter.cutoff`. A name that works on one rack can be ambiguous on another. Inspect the project’s control warnings after changing presets or routing the phrase to another instrument.

## Pin a value to a section

Search the palette for “pin parameter” and the section name. Choose the shared section entry for every chorus or the instance entry with the appropriate bar number for one visit. Pick a target and set its value. This is a musical override. A tile’s **Pin** button only keeps a view in place.

If a written value seems to have no effect, check the higher-priority sources in order.

1. A **live value** from a performance adjustment.
2. A **direct modulation** driven by a project curve.
3. A **visit value**, then a **shared section value**.
4. A **macro binding** mapped through its range.
5. The **written value** of the control.

Rack output gain has an additional rule. Its direct modulation scales the fader trim. A curve can fade the strip to silence while the fader still shows the level you chose. Check ducking and rack modulation as well when tracing a level change.

## Ride, release or keep

Moving a driven control can create a temporary **live value**. Listen over the existing automation before deciding what to write. Look for the live indicator on the affected control. If **Air** reads 62% live over **Base 46%**, the written value is still 46%. Press `0` on that dial to release the ride.

| Action Palette command | What happens |
|---|---|
| **Release All Live Values** | Return control to the underlying written values and curves |
| **Keep Live Value** | Write the focused adjustment into its driving curve at the current position or into the constant when undriven |
| **Keep All Live Values** | Commit the active adjustments together |
| **Flatten Live Value to Constant** | Remove the direct modulation on the target and write a constant |

Check the other consumers before keeping a point on a shared curve. They will hear the change too. If your goal is to capture a continuous knob performance, use [MIDI recording](06-devices-audio-and-midi.md) instead.

[Next · Devices and settings](06-devices-audio-and-midi.md)
