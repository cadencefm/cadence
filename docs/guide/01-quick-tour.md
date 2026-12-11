# 1 · Quick Tour

Open a song, trace one sound to its source, then make a phrase of your own. This tour uses **Afterglow**, included in the repository.

```sh
cargo run --release -- --project examples/demo/project.json
```

For a blank song use `cargo run --release -- --empty`. If Cadence is already running, open **File Hub** with `Cmd/Ctrl+O`. Choose **Quick Open** for examples and recent projects or **Browse** to find a file.

![Score and Material Rack with the Output monitor visible](../screenshots/01-arrange.png)

## Listen to one part

1. Select **Compose** in the top bar. The **Score** shows the song over time. The **Material Rack** shows the music behind a selection.
2. Press `Space` to play. Watch the position display and the playhead. Press `Home` to stop and return to the start.
3. Find the **Lead** lane. Select one of its colored spans, called a **placement**. Its name identifies the material it plays. Look at the stage strip in the Material Rack. A single source might be the whole phrase. A longer strip shows the operations that produce it.
4. Select a source stage, then select a later stage. Compare the notes that enter and leave the operation. Use the monitor pin on a stage to keep its result visible while you inspect another.
5. Select **Sound Design**. The Sound Rack shows the instrument that receives those notes. Select a module to see its controls. Try a small dial movement and undo it with `Cmd/Ctrl+Z`.

If playback is silent, open the Action Palette and search for **Devices · Audio**. Choose a working output. If a sampler alone is silent, search for **Inspect Sample Assets & Readiness**. See [Devices and settings](06-devices-audio-and-midi.md).

## Find an action

Open the **Action Palette** with `Cmd/Ctrl+K` or the backtick key. Type “loop” to see transport actions, or “hook” to find named music in Afterglow. Use the arrow keys and `Enter` or click a row. Exact titles and title prefixes rank ahead of partial matches. The palette also searches shortcut labels, categories and descriptions. Press `Esc` to close it.

![Action Palette showing matching commands and song objects](../screenshots/16-action-palette.png)

Prefer choosing at the pointer? Tap a menu key to leave its wheel open. Hold the key, aim at an action and release for a quick gesture. Return to the center before releasing to cancel. A petal with a submenu leads to more choices. Use the center to go back.

| Key | Menu | Useful for |
|---|---|---|
| `Q` or right-click | Context | Change the pointed note, placement, cable or dial |
| `G` | Go | Open a lens, find files or reach session settings |
| `T` | Transport | Cue playback, loop a section, arm a take, record or bounce audio |
| `Z` | Layout | Pin, maximize, close, switch layouts or change zoom |
| `V` | Lens | Change the view within a lens, such as Placements to Lane Roll |

`?` opens Help. Switch tabs with `Tab` or the left and right arrows. Press `/` and type to search. `Esc` clears the search before closing Help.

## Arrange the workspace

| Preset | What stays in view |
|---|---|
| **Compose** | Score and Material Rack |
| **Sound Design** | Material Rack and Sound Rack. An empty project can show the Bank until you add a Voice Rack. |
| **Mix** | Score and Mixer |
| **Song Map** | Project graph alongside Score and Material Rack |

Press `1` for Score, `2` for Material Rack, `3` for Sound Rack, `4` for Mixer or `5` for Sample. `G` → `W` opens Bank. `G` → `E` leads to Macros, the graph, Take, Devices and Output. Press `Tab` or `Shift+Tab` to cycle tile focus.

- **Split and rearrange.** Use **+ Tile** or a tile’s add control. Drag its header to a docking target to place it beside a neighbor or swap positions. Drag a boundary to resize both tiles.
- **Keep a reference.** Pin the first Material Rack on a phrase. Open another one that follows selection. Choose a different placement in the Score and compare the two. A pinned tile still edits the music it shows. [Edit scope](02-patterns-and-algebra.md#choose-the-scope-before-editing) determines which uses change.
- **Change scale.** Scroll or use two fingers to pan the view under the pointer. `Shift` with the wheel pans sideways. Pinch or use `Cmd/Ctrl` with the wheel for horizontal zoom. Use `Alt` with the wheel or pinch for vertical zoom in lenses that support it. `F` fits or resets the current view.
- **Follow playback.** The transport’s **Follow** button controls whether the viewport moves with playback. Tile **Follow** controls which selection a lens displays.

## Make a groove

Start a blank song with `Cmd/Ctrl+Shift+N`. Save any changes you want to keep when prompted. Open **Song Properties** with `Cmd/Ctrl+I` and set a tempo and key. Pick the Compose layout.

1. **Make one lane.** Click the create button in the empty Score or **+ Lane**. You get a lane and a playable synth in a single undo step.
2. **Place a phrase.** Double-click an empty bar on the lane. This creates a Notes source and schedules it there. In the Material Rack, draw a short note on the first beat and another on the third. Drag the right edge of a note to lengthen it.
3. **Make it repeat.** Drag the placement’s right edge across several bars. Listen with `Space`. Change the pitch of the first note. Each repeat of the same source now plays the change.
4. **Add a contrasting line.** Add another lane and double-click the same starting bar. Put short notes between the first lane’s hits. Use a different register. Choose **Sound Design**, open **Browse Rack Presets** from the palette and use the arrows to preview sounds. Choose **Load** to keep one or `Esc` to go back.
5. **Add a third part.** Create another lane and draw a held note. Try **+ Stage** on a Notes phrase, choose a velocity or transpose operation and adjust its control. Bypass the stage to compare.
6. **Balance the parts.** Switch to **Mix**. Select one strip, adjust its fader, then select another. The routing gutter follows the selected strip. Listen to the whole mix again after soloing a part.

For an exact-length part, a particular existing rack or a custom start and phase, use `Cmd/Ctrl+N` and choose **Placed lane**. Its property sheet lets you configure the objects together. `Enter` accepts a field, `Shift+Tab` goes back, and `Cmd/Ctrl+Enter` commits valid values. `Esc` cancels the pending operation.

## Edit at the pointer

In **Studio**, the object under the pointer gets first choice of a command. Move the pointer away from an unrelated control if you mean to use the focused selection. Common actions include `A` to audition, `W` to mute or bypass, `S` to solo, `E` or `=` for an exact value, `0` for reset, and `R` for rename or properties. `D` duplicates where supported and `X` removes the targeted item. A context menu shows the actions that make sense for the target.

Drag a dial to change it, hold `Shift` for fine control or `Alt`-click to reset. Use `Cmd/Ctrl+Z` to undo and `Cmd/Ctrl+Shift+Z` to redo. `Esc` unwinds the current interaction. For a performance keyboard, toggle **Jam** with `Cmd/Ctrl+J`.

## Save and share

`Cmd/Ctrl+S` saves the active document. `Cmd/Ctrl+Shift+S` opens Save As. Use **File Hub** with `Cmd/Ctrl+F` or `Cmd/Ctrl+O`. Outside text entry, `1` through `5` select **Quick Open**, **Browse**, **Save & Bundle**, **Import** and **Export Audio**. Use a portable bundle when the song depends on external samples. Check the missing-file count before sharing. `Cmd/Ctrl+Shift+E` opens audio export.

Open **Settings** with `Cmd/Ctrl+,` to change the theme, font, interface scale or startup workspace.

![Score, Mixer and Output in Studio Light](../screenshots/10-studio-light.png)

[Next · Score and Material Rack](02-patterns-and-algebra.md)
