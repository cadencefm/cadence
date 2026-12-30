# 6 · Devices and settings

[Modulation and live values](05-macros-and-modulation.md) · [Performance and takes](07-performing-and-takes.md)

Click the active audio device in the upper header row to open **Devices → Audio**. You can also tap `G` → `E` → `4` for Devices or search the Action Palette for **Devices · Audio** or **Devices · MIDI**. With Devices focused, `V` → `W` opens Audio and `V` → `E` opens MIDI. Click a row or select it and press `Enter` to activate it.

## Set up playback

![Devices showing audio interface, input and monitoring controls](../screenshots/12-devices-audio.png)

1. Choose **Output**. Start with the system default or select your interface. Play a song and check the Master and device meters.
2. Start with the device’s preferred **Sample Rate**. Choose a **Buffer Size** the interface supports. A smaller buffer reduces delay. If playback crackles or the overload indicator appears, increase it and play the same passage again.
3. The device list refreshes in the background. Choose **Rescan Devices** to check immediately, or **Restart Audio** if the stream has stopped. **Audio Panic** clears sounding voices and effect tails.

**Active Stream** describes the audio stream Cadence supplies to the system. On macOS you may see 32-bit float here while Audio MIDI Setup shows a 32-bit integer device. Both can be correct. Check the rate and channel count on both sides. In release builds, Auto targets 512 frames at 48 kHz and 1,024 at 96 kHz when supported. Both work out to about 10.7 ms per callback. The displayed buffer time covers one buffer only.

For playback troubleshooting, watch the DSP load and audio alerts in the upper row while the loudest section plays. Check the xrun count in Devices if audio breaks up. If the Master meter moves but nothing reaches your headphones, check the output device. If a particular part is missing, check its lane, rack and sample readiness.

## Record audio

Select **Input** and choose **Stereo (1+2)**, **Mono (Ch 1)** or **Mono (Ch 2)** under **Input Mode**. Check for activity on the incoming meters. Leave **Input Monitor** off if your interface already feeds the input to your headphones. **Auto (Armed)** monitors while the recorder is armed or recording. **On** monitors continuously.

Start with `T` → `R` → `E` for **Record Dialog…** or search for **Record Audio Input Dialog**. Check **Change target** first. Opening the dialog from a focused sampler or a multi-zone rack can preselect an existing zone. Choose **New Sampler** for an independent recording.

| Choice | When to use it |
|---|---|
| **Quantized (Transport)** | Start at the loop start or cursor bar when stopped. During playback, punch in on the launch boundary or the next loop start for an open-length loop recording. |
| **1-Bar Count-in** | Leave one bar of lead-in before the punch. Check the displayed punch position. |
| **Free (No Transport)** | Start immediately without starting transport. Stop manually. |
| **Length (bars)** | For transport recording, choose 1–64 bars or clear the field for **Open / Loop**. A loop supplies the duration. Without a loop, stop manually. |
| **Change target** | Create a sampler, replace the selected zone’s sample or add a zone where offered. |
| **Place in Arrange** | Add a trigger on the Score when creating a new sampler. |

Choose **Record now**. The shortcut `T` → `R` → `R` toggles **Record Audio**. From idle it uses the current target and quantized defaults. While waiting for the punch it cancels the arm. During recording it stops and finalizes the WAV.

Wait for the 24-bit WAV to finish writing. Transport recording compensates for estimated round-trip latency, including effects that delay the mix. A recording of a loop or a set number of bars lasts exactly that long, so it repeats in time. Free recording leaves the start untrimmed. Inspect the attack against the beat in **Sample**. Use **Latency Trim** to correct a consistent offset on subsequent transport recordings. Keep the audio with the project using **File Hub → Save & Bundle**.

## Connect a MIDI controller

![Devices showing MIDI ports, profile and controller mappings](../screenshots/13-devices-midi.png)

Choose **MIDI** and select an input. Play a key and watch the MIDI monitor. Select an output if the controller accepts feedback. Try a profile before creating individual mappings.

The port list refreshes automatically. If you unplug the input, held notes stop within a few seconds, when your computer reports that it has gone. If a port disappears, Cadence reconnects when exactly one port with that name returns. Input and output reconnect independently. A controller can take a few seconds to start up after you plug it in. Its lights and display come back once it is ready. On a Mac, that works however quickly you plug it back in. Choose **Off** to stop using a port, or press `R` to rescan immediately. If Cadence reports dropped MIDI input during recording, listen back to that passage before relying on it. Cadence releases held hardware notes at the gap, but it cannot recover messages the device stream lost.

- **Generic MIDI** gives you a starting point for your own bindings. It sends nothing to the controller.
- **Standard CC** maps eight focused controls, three lane outputs and Master gain. It matches the knobs and faders of a MiniLab 3 in its Arturia program, and other controllers can be set to send the same numbers. CC 74 is the first focused control. CCs 105–109 toggle the loop, stop, play or pause, toggle MIDI recording and tap tempo, respectively. It sends nothing to the controller.
- **Arturia MiniLab 3 (DAW)** adds display and pad feedback. In DAW mode, choose the controller’s input and feedback output. On the tested macOS setup both ports were named **Minilab3 MIDI**. Turn the knob below the display to navigate controls and press it to confirm. The four faders control the racks playing the first three lanes and Master. Lanes sharing a rack share its fader.

Try **Afterglow** with the Macros lens focused (`G` → `E` → `1`). The first of the eight knobs controls **Filter Lift**. Focus a Sound Rack or effect and the same knobs can address its controls instead. Learn a target directly to keep a knob on one parameter. With **Pickup** enabled, move an absolute knob slowly toward the displayed software value to take control without a jump.

### Learn a knob or pad

1. In Studio, point to an automatable control and press `M`. The hovered control takes precedence over the focused selection. You can also use **MIDI Learn** from a binding menu or the Action Palette.
2. Check the target in the status line. Move one knob, play one pad or send a pitch bend. The next compatible message supplies the input for that target.
3. Test the mapping. To cancel while armed, press `M` again or `Esc`. To unlearn a user mapping, arm Learn on that target and press `X`.
4. In **Devices → MIDI**, `C` opens the mapping target picker. A mapping row can be selected for re-learning. `W` inverts the focused mapping where supported. `R` rescans ports.

Use **Save Active MIDI Profile** in File Hub or the palette to keep everything you’ve learned with the profile. Press `Enter` to save it to your own controllers, ready for every song. Learn some more and save again to update the same file. If you type the name of another controller’s file, Cadence [asks before touching it](01-quick-tour.md#save-and-share). Keep both, and yours joins the list as a controller of its own. Use **Load Custom MIDI Profile** to import one.

### Add your controller to the list

Give a controller its own profile and every song starts with its knobs where you expect them. A profile is one text file. Put it in the `controllers` folder beside your [settings file](08-cli-scripting-and-live-ctl.md#connect-to-the-running-editor), which on macOS is `~/Library/Application Support/cadence/controllers`. Create the folder if it isn’t there.

The quickest start is to learn a few controls on **Generic MIDI**, then choose **Save Active MIDI Profile** and press `Enter`. That makes `my_controller.midi.json` in the folder, and the new controller is in use at once. Give it a `"name"` of your own in a text editor whenever you like. You can also write one by hand. This one, saved as `studio_keys.midi.json`, puts two knobs on the first two focused controls and a button on play.

```json
{
  "name": "Studio Keys",
  "mappings": [
    { "source": { "kind": "cc", "cc": 20 }, "target": { "kind": "focused_macro", "slot": 0 } },
    { "source": { "kind": "cc", "cc": 21 }, "target": { "kind": "focused_macro", "slot": 1 } },
    { "source": { "kind": "cc", "cc": 41 }, "mode": "trigger", "target": { "kind": "transport", "action": "play_pause" } }
  ]
}
```

Open the **Profile** picker in **Devices → MIDI** and choose **Studio Keys**. Turn the first knob and watch the control it moves. The picker reads the folder each time you open it. Edit the file while the song plays, open the picker and your change is live. If a slip makes the file unreadable, the status line says what is wrong, your controls keep working as they last did, and saving leaves the file for you to fix.

- Cadence knows a profile by its file name. To change one that came with Cadence, choose it, learn over it and save. Yours takes its place. Delete your file to bring the original back. If yours is in use, its controls stay until you choose another profile or restart Cadence. The profiles that came with it are `standard_cc.midi.json` and `minilab3_daw.midi.json`.
- To answer only one MIDI channel, add `"channel"` to a source. Files count channels from 0, so channel 1 is `0`.
- If your controller’s pads light up when they are sent notes, add `"feedback": "standard_cc_note"`. Leave it out for a synth, which would play those notes.

### Record MIDI notes and automation

Focus an editable **Notes** or **Variation** stage in Material Rack. Check which phrases use that stage before recording into it. Choose **Toggle MIDI Note + CC Recording** in the Action Palette. Check the recording indicator before playing.

- With playback stopped, each note writes the current step and advances the cursor.
- During playback, notes land on the current step of the pattern. The first attack replaces the step’s contents. Further pitches played on that same step form a chord.
- Move a mapped continuous control during playback to record automation. Cadence writes into an existing normalized Values curve when possible, or creates one for the target. Other readers of a shared curve hear the edits too. Check the resulting curve and listen through the pass.
- Run **Toggle MIDI Note + CC Recording** again when finished. Verify that playing the controller no longer writes notes.

This switch is independent of **Record Audio**, which writes a WAV, and **Arm Take**, which captures a performance over the song.

### Play through virtual MIDI ports

On macOS or Linux, run `cadence-midi --name CadenceTest` in a terminal. From the repository, use `cargo run --bin cadence-midi -- --name CadenceTest`. Leave the terminal open. When it prints `READY CadenceTest`, open **Devices → MIDI** and choose **CadenceTest** for both input and output. You can also start the editor with `cadence --midi-in CadenceTest --midi-out CadenceTest`.

Open Afterglow, choose **Standard CC**, then select the Lead lane in Score. Leave MIDI recording off to audition without writing notes. Paste these commands into the controller terminal to play middle C for half a second and send a midpoint value to the first focused control.

```text
on 1 60 96
wait 500
off 1 60
cc 1 74 64
```

Channels run from 1 to 16. Notes, controllers and program numbers run from 0 to 127. Use a velocity of 1 to 127 for `on`. With Pickup active, send values near the current macro position first. Run `cadence-midi --help` for pitch bend, program change and transport commands.

For automation, keep standard input open, wait for the editor to connect, then send one command per line. `OK` acknowledges each command locally. Independent `FEEDBACK` lines show the bytes received from the editor in hexadecimal. Choose **Arturia MiniLab 3 (DAW)** to see them, since Standard CC sends nothing back. Read both kinds of lines while sending commands. A malformed script exits with an error. Use `quit` or close standard input to release held notes and remove both ports.

To hear what a loose cable does to a held note, press a key with `on 1 60 96`, then type `unplug`. The note stops when Cadence notices. Type `plug 3000` to plug the controller back in. It then ignores everything for three seconds, about as long as a MiniLab 3 takes to start. With the MiniLab 3 profile, the display and lights come back as `FEEDBACK` lines.

### Save a performance from your controller

Catch an idea while it is still in your hands, then hear that same performance through other sounds. `cadence-midi-log` listens to your controller alongside Cadence and writes down every key, pad, knob and bend with its original timing.

Start with the controller connected and a lane or rack selected, so that you hear yourself. Work in a terminal, in the folder where you want to keep the file.

1. Run `cadence --list-midi` and find your controller under **MIDI Input Ports**.
2. Run `cadence-midi-log first-idea.txt --midi-in Minilab3`, with any part of your controller’s name in place of `Minilab3`. When it prints `RECORDING`, play. Cadence keeps responding as usual.
3. Press `Enter` in the terminal to finish. A chord you are still holding lasts until then. The recorder prints `SAVED` with the length and the number of messages.
4. Run `cadence-midi` in the same folder. In **Devices → MIDI**, choose **Cadence Virtual** as the input. Leave MIDI recording off to listen without writing notes.
5. Type `play first-idea.txt` in the terminal. Listen for the push and pull you played. Select another lane or rack and type it again. Press `Enter` during a replay to stop it and release its keys.
6. To play the controller again, choose it as the input in **Devices → MIDI**. Then type `quit` in the terminal.

From the repository, put `cargo run --` in place of `cadence`, `cargo run --bin cadence-midi-log --` in place of `cadence-midi-log`, and `cargo run --bin cadence-midi` in place of `cadence-midi`. Replaying needs macOS or Linux.

Each line of the file is a time in milliseconds from the first thing you played, followed by a command that `cadence-midi` understands.

```text
at 0.000 on 1 60 96
at 512.250 off 1 60
```

Open it in a text editor to change a note or a velocity. If the good part starts late, delete the lines before it and the replay starts there. Typing `play` checks the whole file first and names any line it cannot read, before you hear anything.

The file keeps played time. It does not know the song’s tempo or bar lines.

Other devices can come and go while you record. If the controller itself is unplugged and stays that way, the recording ends within a few seconds, along with any keys you were holding, and keeps what arrived. If messages are lost, the recorder says how many, marks the place in the file and releases the keys that were down, as Cadence does. It leaves out aftertouch, which Cadence does not use, and tells you how many messages that was. It never replaces an existing file. If you stop before playing anything, it says so and saves no file, so the name stays free.

## Set studio defaults

Open **Settings** with `Cmd/Ctrl+,`. Click a row or move with the arrows. Use `Tab` and `Shift+Tab` to jump between groups. Use the left and right arrows to adjust a value. `0` resets a supported row. `R` puts every setting back to its default, after asking. `Cmd/Ctrl+S` in Settings saves the configuration.

Preferences are shared across projects. Launch with a separate [configuration path](08-cli-scripting-and-live-ctl.md#connect-to-the-running-editor) for a test setup. If Cadence reports an unreadable configuration, it starts with defaults and suppresses automatic writes. Copy the original file before saving replacement settings.

![Settings with the Midnight Neon theme](../screenshots/17-settings-neon.png)

| Setting | What to check |
|---|---|
| Appearance | Choose Cadence Dark, Midnight Neon or Studio Light, select a font family and set interface scale from 85% to 150%. This changes the whole interface. Zoom inside a lens to see more music. |
| Workspace | **Startup Layout** controls which preset opens at launch. To change the current workspace, close Settings and use `Z` → `D` → `1`–`4` or search for “layout” in the palette. |
| Monitoring | **Top-Bar Stereo Meter** has Auto, Always and Off choices. Auto shows the compact meter only when the Output monitor is hidden. Output Monitor and Score Lane Meters have their own switches. |
| Transport | Set viewport follow and whether to arm performance takes automatically. |
| New Project | Choose the tempo, root and scale for blank projects. Use Song Properties to change the song already open. |
| Live Timing (Project) | Set launch quantization, edit timing and late tolerance for the current project. |
| Asset directories | Add or remove sample and preset locations. If typing a path, the first `Esc` cancels the entry and leaves Settings open. |

[Next · Performance and takes](07-performing-and-takes.md)
