# Cadence User Guide

A kick and a clap can play the same drum kit. A four-bar melody can appear in eight places, pass through a different rhythm in the intro and play an octave higher in the final drop. Cadence keeps these relationships editable.

Start with the [Quick Tour](01-quick-tour.md) to hear a song, follow a phrase through its processing and make a new part. The guide assumes you are working in the native editor. **Cmd** on macOS and **Ctrl** on other platforms are written as **Cmd/Ctrl**. A sequence such as `G` → `W` means tap one key, then the other. Letters in key labels need no Shift unless stated.

## Play with both hands

Point with the mouse or trackpad. Keep the other hand near `W A S D`. While a phrase plays, point at a different Mixer strip and tap `W` to mute it. Tap again to bring it back. You can keep working on the same phrase. [Try this in Material Sketch](01-quick-tour.md#edit-at-the-pointer).

To sketch a tune without a MIDI controller, try [Phrase Bloom](02-patterns-and-algebra.md#write-a-phrase-by-ear). Your fingers choose how far the melody moves from its last note. Press `Esc` to leave Bloom and drag any note you want to change. [Why Cadence?](../why-cadence.md) tells the story behind that hand position.

## Three views of one part

| Musical question | Where to look | What to try |
|---|---|---|
| Where does it play? | **Score** | Choose a lane and a particular visit to a section. Move or resize a placement and check the result in the evaluated overview. |
| What produces these notes? | **Material Rack** | Follow the selected placement upstream to a note source, a rhythm or a control curve. Compare the output of two stages. |
| How does it sound? | **Sound Rack** | Follow the lane to a Voice Rack, choose a zone, trace its cables and listen through the inserts and output. |

A **placement** schedules the output of a composition graph. A **lane** sends that output to a Voice Rack. Several lanes can share a rack, and several placements can share material. This is why editing one note can change many passages, while moving one placement can leave them all intact.

A **lens** is an editor or monitor in a tile. Keep the Score visible, pin a Material Rack to a phrase you want to compare, and let a second tile follow your selection. Pinning only changes what the lens shows. Check the **edit scope** to see which passages a change will affect.

## Jump to a lens

In Studio with menus closed, press one of the number keys below to change the focused lens. In Phrase Bloom the number keys set duration. In Jam they choose sections or launch slots. Press `Esc` until you return to Studio before using the lens keys.

| `1` | `2` | `3` | `4` | `5` |
|---|---|---|---|---|
| Score | Material Rack | Sound Rack | Mixer | Sample |

For reusable phrases and live launch slots, tap `G` → `W` to open **Bank**.

To arrange several lenses at once, tap `Z` → `D` for **Layout Presets**, then `1` for Compose, `2` for Sound Design, `3` for Mix or `4` for Song Map. You can also click **Palette** in the footer and search for “layout”.

## Choose a task

| Task | Chapter |
|---|---|
| Open a project, create a part, arrange tiles, find commands or save a song | [1 · Quick Tour](01-quick-tour.md) |
| Build a phrase, follow harmony, compare visits, change one repeat or trace a missing hit | [2 · Score and Material Rack](02-patterns-and-algebra.md) |
| Design a sound, patch a synth, split a kit, audition presets or slice audio | [3 · Sound Rack and samples](03-instruments-and-assets.md) |
| Trace a signal, mix buses and returns, add effects or shape a filter groove | [4 · Mixing, effects and maps](04-mixing-fx-and-routing.md) |
| Connect curves and controllers, bind a macro, pin a value or keep a performance adjustment | [5 · Modulation and live values](05-macros-and-modulation.md) |
| Select an interface, record audio, learn a MIDI control or change appearance | [6 · Devices and settings](06-devices-audio-and-midi.md) |
| Launch clips, stage a change, keep a live override or save a take | [7 · Performance and takes](07-performing-and-takes.md) |
| Render a song, automate a session or connect to a running editor | [8 · CLI and remote control](08-cli-scripting-and-live-ctl.md) |

## Find a command while playing

Click **Palette** in the footer, press `Cmd/Ctrl+K` or tap the backtick key to open the **Action Palette**. Search for a song object by name or a task such as “browse presets”. Press `?` for Help, then `/` to filter its entries. Use `Q` or right-click for actions on the object under the pointer. `G` opens navigation, `T` opens transport and capture, `Z` opens layout tools, and `V` shows options for the current lens.

## Songs worth exploring

From a source checkout, open a project under `examples/` using File Hub or the `--project` option.

| Project | Listen for |
|---|---|
| **[Meridian](../spec/arrangement-space-figure.html)** · `meridian/project.json` | One chord feeds a pad and an arp. [Keep three bars of the performance](07-performing-and-takes.md#keep-the-live-lead-in-meridian) to compare them with the written lead. |
| **Material Sketch** · `material-sketch/project.json` | One five-note tune heard two ways, over kick and bass. It opens when you launch Cadence without a project. |
| **Afterglow** · `afterglow/project.json` | The masked lead in Hook Tease, the full hook in the first Drop, the arp derived from chords and separate drum lanes feeding one kit. |
| **Shared Ground** · `shared-ground/project.json` | Reused verses and choruses with pickups and different local edits. |
| **Iron Circuit** · `iron-circuit/project.json` | Drum zones, acid filtering, nested buses and rhythmic effects. |
| **Glass Cathedral** · `glass-cathedral/project.json` | Unequal periods, Euclidean rhythms and seeded curves. |
| **Drum Machines** · `drum-machines/project.json` | Three synthesized drum kits trading grooves, then playing together. |
| **Fivefold Live** · `fivefold-live/project.json` | A live set with a recorded take you can render again. |
| **Signal Garden** · `material-lab/project.json` | A compact composition you can rebuild from a script. |
| **Midnight Pulse** · `midnight-pulse/project.json` | Song harmony and feel across recurring sections. |

For a worked example of two parts sharing one chord, see [Material Rack and Sound Rack](../spec/arrangement-space.md#material-rack-and-sound-rack).
