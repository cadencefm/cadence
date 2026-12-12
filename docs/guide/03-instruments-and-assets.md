# 3 · Sound Rack and samples

[Score and Material Rack](02-patterns-and-algebra.md) · [Mixing and effects](04-mixing-fx-and-routing.md)

A lane chooses **which Voice Rack plays its notes**. A Voice Rack can live on its own, serve several lanes or handle a whole drum kit. Each note triggers the zones whose key and velocity ranges match. Their signals come together at the rack, then travel through the insert chain and output stage.

To hear the difference between lane and rack changes, open Afterglow, solo a drum lane, then solo its rack instead. The first choice isolates a line of events. The second can include several lines playing the same kit.

## Choose a starting sound

1. Select a lane on the Score and press `3` to focus its Sound Rack. To keep the Material Rack alongside it, choose **Sound Design** with `Z` → `D` → `2`. For a new synth and lane, click **+ Lane**. For a standalone instrument use **New Voice Rack** in the palette.
2. Press `Cmd/Ctrl+K` and choose **Browse Rack Presets**. Check the destination rack name before auditioning.
3. Choose All, Synth, Sampler, Drums, Kit or Modular. Use `/` to filter. The up and down arrows select sounds and preview each one through the current song. Scroll the list to look farther down without changing the selected sound.
4. Use **Audition** to hear a test note or the focused zone. **Load** keeps the selected preset in one undo step. `Esc` first leaves an active filter, then cancels the preview. The original patch and its connections return.
5. **Save** opens the preset form for the rack you had before previewing. Load a replacement before saving it as your starting patch.

![Preset browser showing categories, selected sound and patch details](../screenshots/14-preset-browser.png)

Changing the sound of a shared rack affects every lane feeding it. Create a separate Voice Rack and route a lane to it when only that line should change sound.

## Panel

The **Quick** panel gathers the controls you have pinned for performance. Select a module in the strip to see its own controls and display. Right-click a module to pin it to Quick, bypass it, rename it or add another. Press `C` over a panel to open the module picker.

![Sound Rack panel for Anthem Lead with module controls and signal displays](../screenshots/05-rack-panel.png)

| Module | What to try |
|---|---|
| **VCO** | Change waveform, tune the pitch, then spread several voices with unison and detune. Patch pitch CV, FM or pulse width for movement. |
| **Sampler** | Select audio, set its root pitch and decide whether to play once or loop. |
| **Noise** | Mix white or pink noise under a short envelope for an attack or hat. |
| **Env** | Try an ADSR for sustained playing or Hold/Decay for percussion. |
| **LFO** | Try free-running motion or sync a division to the song. |
| **Filter** | Set a cutoff and resonance. Compare low-pass, high-pass, band-pass and acid responses. |
| **Drive** | Compare tape, clipping and folding at matched output levels. |
| **LoFi** | Reduce bit depth or clock rate for different kinds of grit. |
| **Resonator** | Excite a string, bar, membrane or plate with a short noise burst. |
| **VCA** | Control the amplitude of an audio path with a second signal. |
| **Out** | Set the zone’s final level, stereo placement and spread. Every zone needs an Out. |

## Patchbay

Open **Patchbay** on the same voice. The cables are connections within the selected zone. Select a module to follow its connections. Drag an output to a compatible input. Select the cable amount to change its strength and sign. A negative amount inverts the contribution. Watch the activity indicators while a note plays.

![Sound Rack Patchbay with audio and modulation connections](../screenshots/11-rack-patchbay.png)

For a simple pluck, route a VCO through a Filter and a VCA to Out. Connect an envelope to the VCA’s CV input. Shorten the decay and play a note. Send the envelope to Filter CV as well and raise the amount gradually. The attack now brightens as it gets louder.

An LFO or envelope **module** works inside its voice zone. A rack-level modulator can affect the combined sound after the voices meet. See [Connecting a source](05-macros-and-modulation.md#connect-a-source) for the difference. Feedback connections marked `z-1` pass through a one-sample delay. Start with a small amount and listen for increasing level before adding more.

## Zones

A zone has its own modules, output and playable range. Use the **Zones** tab to see the key and velocity map and the zone inspector. Select a zone in the map or strip. Adjust the low and high notes and velocity bounds. Set the root note for pitched samples. Use the zone menu to rename, duplicate, mute, solo or add a zone.

![A drum kit shown as key and velocity zones](../screenshots/04-rack-zones.png)

- **Drums.** Give the kick, snare and hats separate fixed keys. Assign open and closed hats to the same choke group so a new hit cuts off its predecessor.
- **Velocity switching.** Give two zones the same key range and separate velocity windows. Test both sides of the split.
- **Layering.** Overlap key and velocity ranges to sound several zones at once. Solo each zone to balance it, then check the combined output.

A Voice Rack can have up to 32 zones. Each zone can contain up to 24 modules and 64 cables. Use **R** over the zone or its Rename action to replace a name. The initial name is selected so the first character replaces it. `Esc` cancels.

## Load and slice a sample

Focus the intended sampler or zone and open **Sample Browser** with `Cmd/Ctrl+B`. The destination is shown in the browser. Use `/` for a filename filter and the arrows to move. **Audition** plays the chosen file. **Load** applies it to the indicated target. If the waveform is still loading, wait for the pending selection to finish before changing rows.

Use `5` to open the **Sample** lens. Its overview locates the visible part of a long waveform. Pan with the trackpad and pinch to zoom. The lower brackets set the playable crop. Use the loop tags to set the repeating region. Slice labels sit along the top, so even a cue at the very start is separate from the crop bracket. Listen across the loop seam and try zero-crossing snap where available.

![Sample lens with waveform, overview, crop, loop and slice markers](../screenshots/18-sample-deck.png)

1. For a recorded break, try **Auto-Slice Sample Transients**. Adjust sensitivity and minimum gap to avoid double hits. For even divisions use **Grid-Slice Sample Regions**.
2. Move a slice marker or use `C` at the cursor to split manually. Audition individual slices. Name the important hits before converting the set.
3. Choose **Slice Sample to Rack Kit** to map regions to playable keys. Check the generated zones and root pitches.
4. To produce a processed audio file, use the Sample context menu or search for Trim, Normalize, Reverse or Fade in the palette. **Write Sample RIFF Cue/Loop Metadata** writes markers into a WAV file. Keep a separate source copy if you need the original file unchanged.

## Bounce and move a project

Use `T` → **Record & Bounce** → **Bounce…** to render a lane, material or a range of bars. Choose a new sampler or a zone destination. Check whether to create a lane before committing. A bounce captures audio. [Freezing material](02-patterns-and-algebra.md#choose-the-scope-before-editing) captures the musical result for further note editing.

Add sample and preset directories in **Settings**. Use **Reload External Presets** or **Reload Project Samples** after adding files. When moving the project, open **File Hub** → **Save & Bundle**. Save a portable bundle to collect the project and its referenced samples. Check **Inspect Sample Assets & Readiness** after reopening the copy.

[Next · Mixing, effects and maps](04-mixing-fx-and-routing.md)
