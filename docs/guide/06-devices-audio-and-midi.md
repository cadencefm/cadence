# 6 · Devices and settings

[Modulation and live values](05-macros-and-modulation.md) · [Performance and takes](07-performing-and-takes.md)

Click the active audio device in the upper header row to open **Devices → Audio**. You can also tap `G` → `E` → `4` or search the Action Palette for “Devices”. The **Audio** and **MIDI** tabs share one lens. Choose a tab at the top or use `V`. Click a row or select it and press `Enter` to see the available choices.

## Set up playback

![Devices showing audio interface, input and monitoring controls](../screenshots/12-devices-audio.png)

1. Choose **Output**. Start with the system default or select your interface. Play a song and check the Master and device meters.
2. Start with the device’s preferred **Sample Rate**. Choose a **Buffer Size** the interface supports. A smaller buffer reduces delay. If playback crackles or the overload indicator appears, increase it and play the same passage again.
3. If you connected hardware after launching Cadence, use **Rescan Devices**. Use **Restart Audio** after changing devices if the stream has stopped. **Audio Panic** clears sounding voices and effect tails.

For playback troubleshooting, watch the DSP load and audio alerts in the upper row while the loudest section plays. Check the xrun count in Devices if audio breaks up. If the Master meter moves but nothing reaches your headphones, check the output device. If a particular part is missing, check its lane, rack and sample readiness.

## Record audio

Select **Input** and the correct **Input Mode**. Choose stereo for a pair of channels or mono for a single microphone or instrument input. Check the incoming meters. Leave monitoring off if your interface already sends the input directly to your headphones. **Input Monitor** cycles between Off, Auto and On.

Use `T` → **Record & Bounce**. **Record Audio** starts or stops capture with current settings. **Record Dialog…** offers more control. You can also search for **Record Audio Input Dialog**.

| Choice | When to use it |
|---|---|
| **Synced** | Record against the song’s bar boundaries |
| **Count In** | Leave a lead-in before recording begins |
| **Free** | Start and stop without waiting for a bar |
| **Length** | Choose a fixed number of bars or stop manually |
| **Destination** | Create a sampler, replace material in a target zone or add a zone where offered |
| **Arrange** | Place the result on a lane when you want it scheduled on the Score |

Check the target before starting, particularly when an existing sampler is focused. When you stop, allow the capture to finish. Cadence compensates for latency and writes a 24-bit WAV. Open the result in **Sample** to inspect the attack against the beat. Use **Latency Trim** to correct a consistent offset on subsequent recordings. Include the recording when you bundle the project.

## Connect a MIDI controller

![Devices showing MIDI ports, profile and controller mappings](../screenshots/13-devices-midi.png)

Choose **MIDI** and select an input. Play a key and watch the MIDI monitor. Select an output if the controller accepts feedback. Try a profile before creating individual mappings.

The port list refreshes automatically. Unplugging the input releases held notes. If a port disappears, Cadence reconnects when exactly one port with that name returns. Input and output reconnect independently. Choose **Off** to stop using a port, or press `R` to rescan immediately. If Cadence reports dropped MIDI input during recording, listen back to that passage before relying on it. Cadence releases held hardware notes at the gap, but it cannot recover messages the device stream lost.

- **Generic MIDI** gives you a starting point for your own bindings.
- **Standard CC** maps a common set of knobs, faders and transport controls.
- **MiniLab 3 DAW** provides focused encoders, faders and transport controls, with display and pad feedback through the DAW ports. On macOS, choose **Minilab3 MIDI** for both IN and OUT and use the **Arturia MiniLab 3 (DAW)** profile. In DAW mode, turn the knob below the screen to navigate rows. The display should follow the selection. In Afterglow, the first of the eight small knobs controls **Filter Lift**. With Pickup enabled, move the knob toward the displayed value to take control.

A focused encoder follows the object currently in focus. For a control that should always affect the same parameter, learn it directly. Enable **Pickup** if moving a hardware knob causes an abrupt jump. Turn the knob through the current software value before expecting it to take control.

### Learn a knob or pad

1. In Studio, point to an automatable control and press `M`. The hovered control takes precedence over the focused selection. You can also use **MIDI Learn** from a binding menu or the Action Palette.
2. Check the target in the status line. Move one knob, play one pad or send a pitch bend. The next compatible message supplies the input for that target.
3. Test the mapping. To cancel while armed, press `M` again or `Esc`. To unlearn a user mapping, arm Learn on that target and press `X`.
4. In **Devices → MIDI**, `C` opens the mapping target picker. A mapping row can be selected for re-learning. `W` inverts the focused mapping where supported. `R` rescans ports.

Use **Save Active MIDI Profile** in File Hub or the palette to export the active profile and learned mappings. Use **Load Custom MIDI Profile** to import one.

### Record MIDI notes and automation

Select an editable Notes stage and choose **Toggle MIDI Note + CC Recording** in the Action Palette. Check the recording indicator before playing.

- With playback stopped, play individual notes or a chord for step entry.
- During playback, play along to overdub notes. Move a mapped continuous control to record automation. Check the resulting curve and listen through the pass.
- Run **Toggle MIDI Note + CC Recording** again when finished. Verify that playing the controller no longer writes notes.

This switch is independent of **Record Audio**, which writes a WAV, and **Arm Take**, which captures a performance over the song.

### Play through virtual MIDI ports

On macOS or Linux, run `cadence-midi --name CadenceTest` in a terminal. From the repository, use `cargo run --bin cadence-midi -- --name CadenceTest`. Leave the terminal open. When it prints `READY CadenceTest`, open **Devices → MIDI** and choose **CadenceTest** for both input and output. You can also start the editor with `cadence --midi-in CadenceTest --midi-out CadenceTest`.

Select an instrument lane and choose **Standard CC**. Paste these commands into the controller terminal to play middle C for half a second and move the first macro control.

```text
on 1 60 96
wait 500
off 1 60
cc 1 74 64
```

Channels run from 1 to 16. Notes, controllers and program numbers run from 0 to 127. Use a velocity of 1 to 127 for `on`. With Pickup active, send values near the current macro position first. Run `cadence-midi --help` for pitch bend, program change and transport commands.

For automation, keep standard input open, wait for the editor to connect, then send one command per line. `OK` acknowledges each command locally. Independent `FEEDBACK` lines show the bytes received from the editor in hexadecimal. Read both kinds of lines while sending commands. A malformed script exits with an error. Use `quit` or close standard input to release held notes and remove both ports.

## Set studio defaults

Open **Settings** with `Cmd/Ctrl+,`. Click a row or move with the arrows. Use `Tab` and `Shift+Tab` to jump between groups. Use the left and right arrows to adjust a value. `0` resets a supported row. `Cmd/Ctrl+S` in Settings saves the configuration.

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
