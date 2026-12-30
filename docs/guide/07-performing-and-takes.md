# 7 · Performance and takes

[Devices and settings](06-devices-audio-and-midi.md) · [CLI and remote control](08-cli-scripting-and-live-ctl.md)

A **launch** temporarily changes what a lane plays. A **take** records a performance so you can revisit it. **Keep** writes a musical choice back into the Score. Try them separately before a set.

## Prepare a lane

1. Open **Bank** with `G` → `W`. The material list contains reusable ideas. The Launchpad rows show the choices available to each lane.
2. Point to a lane in the Launchpad and press `C`. Choose a Notes pattern or add a new one. With no lanes yet, `C` creates a playable lane first.
3. Use `R` over an occupied launch slot to edit its phase and offset. For a fill, try **Restart**. For a bass pattern that should continue in time with the song, try **Song**.
4. Press `Space`. Select a slot and press `Enter` to launch it on the selected boundary. `Shift+Enter` launches immediately. To hear the underlying placement again, release the lane override.

A live launch leaves the authored placement in place. A lane can have several choices but only its current override is heard. Releasing the override hands the lane back to the Score at the current song position.

## Play with the keyboard or Jam display

Toggle Jam with `Cmd/Ctrl+J`. Use the on-screen controls or play the keys below. Press `Esc` to close a pending lane choice and again to leave Jam.

![Jam keyboard and live lane controls](../screenshots/09-jam-perform.png)

| Jam keys | Action |
|---|---|
| `1 2 3 4 5 6 7 8 9 0` | Jump to the corresponding section in the current bank |
| `Q W E R T Y U I O P` | Choose a lane. Follow with `1` through `9` to launch a slot. Repeat the lane key to toggle the lane. |
| `Z S X D C V G B H N J M ,` | Play a chromatic octave from C to the next C on the focused instrument. Hold Shift to accent a letter key. |
| `<` and `>` | Lower or raise the keyboard octave |
| `Tab` and `Shift+Tab` | Move between banks of ten lanes and sections |
| `Space`, `Backspace`, `Home` | Play or pause, cancel the latest pending change, stop and return to the start |
| `Shift+Space` | Pause and fade every sounding note and sample |

For example, press `Q` then `2` for the first lane’s second slot. Press `W` then `1` for the next lane’s first slot. A lane key followed by a piano note lets you focus that instrument and play it.

Cut to silence without losing your place. `Space` pauses the song, but a chord you’re holding or a long sample you launched by hand plays on. `Shift+Space` pauses the song and lets go of those too. Held notes take their own release, samples fade, and the echoes and reverb ring out into the quiet. A rack patched to feed itself can ring for as long as you like. Press `Shift+Space` again to fade that too. Press `Space` to carry on from the same spot. The same keys work in Studio. To put it on a pad, open **Devices** → **MIDI**, press `C` and choose **Transport · Pause & Fade**.

## Perform from Studio

Use `Alt` (Option on macOS) with a performance key while the studio workspace has focus. This lets you change a line while watching the Score or Mixer.

| Gesture | Result |
|---|---|
| `Alt+1` through `Alt+0` | Jump to a section |
| `Alt+Q` through `Alt+P`, then a digit | Focus a lane and launch a slot |
| `Alt+M` or `Alt+S` | Toggle mute or solo on the focused lane or mixer rack |
| `Alt+Shift+M` or `Alt+Shift+S` | Clear lane mutes or solos |
| `Alt+X` or `Alt+Shift+X` | Release the focused override or all lane overrides |
| `Alt+C` or `Alt+Shift+C` | Keep the focused override or all active overrides. In Take, `Alt+C` keeps the selected range. |

### Launch together

Open **Song Properties** and check **Launch Quantize**, **Live Edit Timing** and **Late Tolerance**. A boundary can be immediate, a beat, a bar, a group of bars or the cycle of a particular pattern. A cycle boundary is useful when a five-step sequence should finish its pass before a replacement begins. Late tolerance lets a launch close to a boundary land without a full extra wait.

1. Press `Alt+Enter` to start staging.
2. Queue a bass launch, a percussion change and a section jump. Check the pending changes.
3. Press `Alt+Enter` again to open the staging menu. Choose **Fire on Boundary** to apply the group together or **Discard Staged** to remove it. `Esc` leaves the menu without firing. In Jam, `Enter` fires the staged changes.

When a combination sounds right, keep the active overrides. Cadence splits the kept spans at section boundaries where needed. Look for local visit overrides in the Score. Keeping a lane and keeping a manually ridden parameter are different operations. See [Ride, release or keep](05-macros-and-modulation.md#ride-release-or-keep).

## Capture a take

Use `T` → **Record & Bounce** → **Arm Take** before playback. Check the lower header row for the take indicator, then start playing, launch a few patterns and move an automated control. Stop playback and check the **Take** lens with `G` → `E` → `3`. For automatic arming, turn on **Auto-Record Takes** in Settings.

![Take timeline with a selected range of performance bars](../screenshots/15-take-deck.png)

- **Review.** Click a bar, then Shift-click another bar to extend a range. Cards follow the recorded meter and loop restarts. A recording can begin or end with a partial bar. Check the highlighted span. `Esc` clears the marks.
- **Keep.** Press `Enter` on a selection or choose **Commit Take** from the Take menu. Song passages keep their original positions. A loop unfolds its passes in order starting at the Score cursor’s bar. If the arrangement already matches, the editor leaves your undo history alone. Otherwise one Undo restores the previous arrangement.
- **Save.** In **File Hub** → **Save & Bundle**, choose the take row. A `.take.jsonl` file stores the performance separately from the project. Keep the matching song and assets with it. Cadence also holds on to your 20 newest recordings in the [session folder](08-cli-scripting-and-live-ctl.md#check-a-project) and clears older ones, so save any take you want to keep under a name of your own. Those are never cleared. When a confirmation appears, check whether it names the take or the project.
- **Reopen.** Choose a saved take through File Hub. Use **Discard Take** only when you are done with the current performance.

**What Keep writes.** A take can replay launches, edits and live control changes. Keep writes the selected musical passages as placements and visit overrides, including gaps and silences within a bar. When a pickup overlaps the previous section, the visit that played the pickup owns those steps. For an editable curve, [record MIDI CC](06-devices-audio-and-midi.md) as you play. To keep a single adjustment, use [Keep Live Value](05-macros-and-modulation.md#ride-release-or-keep).

**If Keep cannot reproduce a passage**, it leaves the Score and take intact. This can happen when unfolding a loop would change its notes under different harmony, a replacement would disconnect automation, or the take has no recorded Score timeline. Save the take and render it to WAV to preserve the performance. Interactive review supports up to 65,536 bar cards. Longer takes can still render offline.

If you see **Save failed**, keep Cadence open. Choose **Save Take…** in the Take lens, select a writable location in File Hub and save again. Your performance stays in memory while you retry. Closing File Hub leaves it there. You can also discard it deliberately. Save before starting another armed recording or quitting.

A take contains timed musical changes. For an audio recording of a microphone or external instrument, use [Record Audio](06-devices-audio-and-midi.md#record-audio). To make a WAV from an existing performance, render it against the matching project. This example allows two extra bars for the release of the sound and effects.

```sh
cargo run --release -- \
  --project examples/fivefold-live/project.json \
  --take examples/fivefold-live/takes/set.take.jsonl \
  --take-tail-bars 2 --render fivefold-set.wav
```

## Keep the live lead in Meridian

1. [Play the interactive score](../spec/arrangement-space-figure.html). Listen for the higher lead in bars 11–13. The recording includes a launch, so opening the written project alone gives you a different lead there.
2. Open `examples/meridian/project.json` and save a working copy. In File Hub, browse to `examples/meridian/takes/lead.take.jsonl` and open it.
3. In **Take**, select bar 11, then Shift-click bar 13. Press `Enter`. The lead now plays an octave higher for that span. The Silence on Hats in bar 14 remains in place.
4. Play through the transition. Undo to hear the original and redo to bring back the launch. Saving the Score keeps the new placements. Keep the journal if you also want to replay the performance.

[Next · CLI and remote control](08-cli-scripting-and-live-ctl.md)
