# 3 · Sound Rack and samples

[Score and Material Rack](02-patterns-and-algebra.md) · [Mixing and effects](04-mixing-fx-and-routing.md)

A lane chooses **which Voice Rack plays its notes**. A Voice Rack can live on its own, serve several lanes or handle a whole drum kit. Each note triggers the zones whose key and velocity ranges match. Their signals come together at the rack, then travel through the insert chain and output stage.

Try this in Afterglow during the first Drop, starting at bar 25. Solo the **Snare** lane on the Score and listen to its rhythm. Clear the lane solo, press `4` for the Mixer and solo **EDM Kit**. Now you hear the snare together with the hats, rim and crash sharing that kit. Clear the rack solo when you finish.

## Choose a starting sound

1. Select a lane on the Score. Click its named **Sound Rack** link or press `3`. To keep the Material Rack alongside it, choose **Sound Design** with `Z` → `D` → `2`.
2. Press `Cmd/Ctrl+K` and choose **Browse Rack Presets**. Check the destination rack name before auditioning.
3. Use the left and right arrows to switch categories. Press `/`, type a filter and press `Enter` to finish searching. The up and down arrows select sounds and preview each one through the current song. Scroll the list to look farther down without changing the selected sound.
4. Use **Audition** to hear a test note or the focused zone. **Load** keeps a replacement in one undo step. To cancel, press `Esc` to leave text entry, again to clear any applied filter, then once with the search clear to close. The original patch and its connections return.
5. **Save** opens the preset form for the rack you had before previewing. Load a replacement before saving it as your starting patch.

![Preset browser showing categories, selected sound and patch details](../screenshots/14-preset-browser.png)

Changing a shared rack affects every lane feeding it. To give an existing lane a sound of its own, create a standalone instrument with **New Voice Rack** in the palette. Return to the Score, select the lane and choose **Lane** → **Swap…** in the bar beneath the Score. Choose the new rack and check the name on the Sound Rack link. For a fresh lane with a starter synth, click **+ Lane**.

## Panel

The **Quick** panel gathers controls for performance. Press `Q` there to balance the whole rack, shape its tone, add a module or open **Patch & Routing** → **Preset Browser**. Select a module in the strip to see its controls and display. Right-click its name and choose **Patch & Routing** → **Pin Quick Panel** or **Rename Module**. Use **Bypass Module** to compare the sound with and without the module. The zone’s mandatory **Out** stays active. Press `C` over the Panel or Patchbay to open the module picker.

![Sound Rack panel for Anthem Lead with module controls and signal displays](../screenshots/05-rack-panel.png)

| Module | What to try |
|---|---|
| **VCO** | Change waveform, tune the pitch, then spread several voices with unison and detune. Patch pitch CV, FM or pulse width for movement. |
| **Sampler** | Select audio, set its root pitch and decide whether to play once or loop. |
| **Noise** | Mix white or pink noise under a short envelope for an attack or hat. |
| **Env** | Try an ADSR for sustained playing or Hold/Decay for percussion. |
| **LFO** | Try free-running motion or sync a division to the song. |
| **Filter** | Set a cutoff and resonance. Compare low-pass, high-pass, band-pass and acid responses. |
| **Drive** | Compare tape, clipping and folding at matched output levels. A CV cable can raise Drive from zero or pull it back to a clean signal. Tone starts fully open and rolls off highs in the driven part as you turn it down. Asymmetry leans the wave to one side, which thickens it and moves it off center. [**DC Block**](#sounds-that-sit-off-center) brings it back. |
| **LoFi** | Reduce bit depth or clock rate for different kinds of grit. |
| **Resonator** | Excite a string, bar, membrane or plate with a short noise burst. |
| **VCA** | Control the amplitude of an audio path with a second signal. |
| **Out** | Set the zone’s final level, stereo placement and spread. Every zone needs an Out. It adds no color of its own. Turn on [**DC Block**](#sounds-that-sit-off-center) when a sound sits off center. |

The rack low-pass sits after each zone’s modules. Set **Cutoff** to 20 kHz and **Resonance** to zero to hear the unfiltered rack output. As you open the last 2 kHz of the sweep, low resonance lets the high end return gradually. Raise resonance to keep the filter character at the top of the dial.

## Patchbay

Open **Patchbay** on the same voice. The cables are connections within the selected zone. Select a module to follow its connections. Drag an output to a compatible input. Select the cable amount to change its strength and sign. A negative amount inverts the contribution. Watch the activity indicators while a note plays.

![Sound Rack Patchbay with audio and modulation connections](../screenshots/11-rack-patchbay.png)

For a simple pluck, route a VCO through a Filter and a VCA to Out. Connect an envelope to the VCA’s CV input. Shorten the decay and play a note. Send the envelope to Filter CV as well and raise the amount gradually. The attack now brightens as it gets louder.

An LFO or envelope **module** works inside its voice zone. A rack-level modulator can affect the combined sound after the voices meet. See [Connecting a source](05-macros-and-modulation.md#connect-a-source) for the difference. Feedback connections marked `z-1` pass through a one-sample delay. Start with a small amount and listen for increasing level before adding more. A loop with more gain than loss settles into a loud, saturated drone. The feedback cable starts to bend at +12 dBFS and holds the return to +18 dBFS. Everything outside the loop keeps its level.

### Sounds that sit off center

Lean a Drive with Asymmetry, bias a VCA or ring two oscillators at the same pitch, and the wave no longer swings evenly around zero. That offset is part of the patch. It pushes the next Drive harder on one side, and it can hold a filter or VCA open when you patch it to CV. Cadence leaves it alone.

An offset has no pitch, but it uses up level and can thump when a note starts or stops. If you hear a thump or lose headroom, turn on **DC Block** on the Drive that causes it. It centers what Drive adds and leaves the clean sound under it alone. **DC Block** on Out centers the whole zone, whatever caused the offset, with a gentle roll-off below 20 Hz. Leave that one off for a kick or sub you want untouched all the way down.

## Zones

A zone has its own modules, output and playable range. Use the **Zones** tab to see the key and velocity map and the zone inspector. Select a zone in the map or strip. Adjust the low and high notes and velocity bounds. Set the root note for pitched samples. Use the zone menu to mute or solo a zone.

![A drum kit shown as key and velocity zones](../screenshots/04-rack-zones.png)

- **Drums.** Give the kick, snare and hats separate fixed keys. Assign open and closed hats to the same choke group so a new hit cuts off its predecessor.
- **Velocity switching.** Give two zones the same key range and separate velocity windows. Test both sides of the split.
- **Layering.** Overlap key and velocity ranges to sound up to 32 zones on a note. Each matching layer uses a voice. Play a note to hear the matching layers together. Press `A` in the Sound Rack to inspect just the focused zone, even if it is muted or another zone is soloed. Audition uses a note and velocity inside that zone’s ranges. Your mute and solo settings stay intact.

With the pointer over a zone in **Zones**, press `D` to duplicate it or `R` to rename it. The first character replaces the selected name. `Esc` cancels. Press `C` to open **Add Zone**. To layer another sound, choose **From Preset (New Zone)…**. To change just the selected zone, choose **Load Preset into** followed by its name. Both choices use single-zone presets.

To hear what one part adds to the sound, point at it or select it in any tab and press `W`. A module or insert is bypassed and a zone is muted. **Out** has no bypass, so `W` there mutes the whole rack. `X` removes that part, whether it is a module, cable, zone, insert, send or duck. Undo brings it back.

A Voice Rack can have up to 32 zones. Each zone can contain up to 24 modules and 64 cables.

## Preview a preset before creating a rack

In the new Sound Rack sheet, highlight a preset and press `Shift+A` outside the search field. This works for synth, sampler and kit presets. Press it again to stop. The chooser prepares the samples needed by the preview note in the background. If a file is missing, the sheet identifies it. Changing the selection or closing the sheet cancels pending playback. The song keeps using its own sounds.

## Make your own 909 kit

Try shortening a kick until there is space for the bass between beats. The factory source lets you shape a single instrument and hear it two ways. The synth kit runs your patch on every hit. The sampler kit plays a recording of the same patch.

### Edit the kick

Start in the repository root with the [build tools](../index.md#quick-start) installed. Use the same terminal for the steps below. This creates a private working copy of the source project.

```sh
kit=$(mktemp -d)
mkdir -p "$kit/factory-sources/tr-909"
cp factory-sources/tr-909/project.json "$kit/factory-sources/tr-909/"
cargo run --release -- --sample-roots-only --project "$kit/factory-sources/tr-909/project.json"
```

1. Press `Space`. The source plays one drum at a time. Listen to the tail of the first kick. Press `Home`.
2. Select **BD Hit** on the first lane and press `3`. In **Panel → Quick**, find **BD Decay**. This controls the **Body Env** module. The separate **Click Env** keeps the initial attack.
3. Double-click **BD Decay**, type `145ms` and press `Enter`. The original value is 420 ms. Compare the two lengths using Undo and Redo. Leave the shorter one selected.
4. Save with `Cmd/Ctrl+S` and quit. The copy in the temporary folder holds your edit.

### Build and compare

```sh
cargo run --release --example factory -- rebuild --root "$kit" --kit tr-909
cargo run --release --example factory -- check --root "$kit" --kit tr-909
cargo run --release --example audition -- --root "$kit" --kit tr-909 \
  --compare . --output "$kit/listen"
```

Open `$kit/listen/review.md` to compare the edited kit with the original. The first bar separates the hits. The second brings them together and cuts the open hat short with a closed hat. Compare the space after the first kick in both versions.

Each clip comes with an editable project. Open the following two projects in turn and press `Space` in each.

```sh
cargo run --release -- --sample-roots-only --project "$kit/listen/current/tr-909-synth/project.json"
cargo run --release -- --sample-roots-only --project "$kit/listen/current/tr-909/project.json"
```

In **Sound Rack → Zones**, select **BD** (MIDI 36). The synth has your envelope. The sampler has the shorter WAV. Both use the same groove, with closed hat on 42 and open hat on 46. Live noise can vary between strikes. Listen for the same attack and decay.

Keep the folder if you want to build on the sound. Copy the source and the generated `presets` and `factory-samples` folders together to a permanent location. You can also move an individual listening project with its own sample folder. For other source projects see [the kit export options](08-cli-scripting-and-live-ctl.md#import-a-song-or-build-a-kit).

## Load and slice a sample

Focus the intended sampler or zone and open **Sample Browser** with `Cmd/Ctrl+B`. Check the destination in the browser. When a zone holds several samplers, select the module you want first. Use `/` for a filename filter and the arrows to move. **Audition** plays the chosen file with the same sampler level as a slice preview. Full files and slices use the sampler’s output stage and end fade. **Load** applies it to the indicated target. If the waveform is still loading, wait for the pending selection to finish before changing rows.

Use `5` to open the **Sample** lens. Its overview locates the visible part of a long waveform. Pan with the trackpad and pinch to zoom. The lower brackets set the playable crop. Use the loop tags to set the repeating region. Slice labels sit along the top, so even a cue at the very start is separate from the crop bracket. Listen across the loop seam and try zero-crossing snap where available.

A **One-Shot** sample plays through, however short its note is, so one trigger can start a whole recording. A drum hit rings through when a loop starts over or the song jumps to another section, so the last snare before a change keeps its full length. A recording that lasts longer than the loop or section it’s leaving stops there, so it never piles up on itself or plays over the next part. Pausing, stopping or playing from somewhere new stops every recording the song was playing. Echoes and reverb always ring out. A sample you start from a key keeps going, because your playing doesn’t depend on the transport. Press `Shift+Space` to pause the song and fade out everything that’s sounding, that sample included. The echoes and reverb still ring out.

Pitch a bright sample up an octave or two and compare it with **Anti-Alias** on and off. On keeps cymbals and vocals clean as they rise. Off lets their treble fold back down as gritty, metallic tones that move against the note. Each note uses the setting it starts with, so you can switch while the song plays. Neither setting changes a sample played at its own pitch and sample rate.

![Sample lens with waveform, overview, crop, loop and slice markers](../screenshots/18-sample-deck.png)

1. For a recorded break, try **Auto-Slice Sample Transients**. Adjust sensitivity and minimum gap to avoid double hits. For even divisions use **Grid-Slice Sample Regions**.
2. Move a slice marker or use `C` at the cursor to split manually. Select a slice, press `A` to audition it and `R` to name the cue.
3. Choose **Slice Sample to Rack Kit**. The first 32 markers inside the crop map to keys starting at C2 (MIDI 36). Choose **New Rack Kit + Slice Notes Node** to create a playable sequence on a new lane, **New Rack Kit Only** to play the kit yourself, or **Replace Current Rack with Sliced Kit** to change every lane using that rack.

### Editing a file

Trim, Normalize, Reverse and Fade write a new WAV and switch the sampler to it. Undo restores the original file reference, crop, loop and cues. The new file is 32-bit float, so it keeps the finest detail and any peaks above full scale. Reverse a recording twice and you have the same audio again. A file edited from a 16-bit recording takes twice the space. If you need only part of it, set the crop first and choose **Trim Sample Crop to New WAV** before processing the shorter file.

**Write Sample RIFF Cue/Loop Metadata** updates the source WAV in place. The audio frames stay intact. This writes root, loop and cue information to disk, outside the project’s undo history. Work on a copy if you need the original metadata.

## Bounce and move a project

Use `T` → **Record & Bounce** → **Bounce…**. Choose **Bar range** for a passage of the arrangement, **Lane** for an isolated line through its instrument and effects, or **Node** for a Notes output through the active instrument. Choose **New Sampler**, **Replace Zone** or **New Zone + MIDI** and check whether to create a lane before committing. A bounce captures the audio in 32-bit float, so a layer that runs hot keeps its peaks and you can turn it down later. [Freezing material](02-patterns-and-algebra.md#choose-the-scope-before-editing) captures the musical result for further note editing.

Add sample and preset directories in **Settings**. Use **Reload External Presets** or **Reload Project Samples** after adding files. When moving the project, open **File Hub** → **Save & Bundle**. Save a portable bundle to collect the project and its referenced samples. Check **Inspect Sample Assets & Readiness** after reopening the copy.

[Next · Mixing, effects and maps](04-mixing-fx-and-routing.md)
