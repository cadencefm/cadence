# 1 · Quick Tour

Change a melody in two places at once. Then write a phrase of your own and turn it into a pickup.

> Upgrading? [Check project compatibility](#project-compatibility) before opening older songs.

## Open a song

Launch Cadence with no project, or run `cargo run --release` from a source checkout. **Material Sketch** opens with a five-note tune called **Motif**. Press `Space` to play. Count four bars. When the kick and bass come in, listen for the same tune changing pitch and moving across the stereo field. This second part is called **Moving**.

If playback is silent, click the audio device in the upper row and choose a working output. See [Devices and settings](06-devices-audio-and-midi.md).

## Edit at the pointer

Keep one hand on the mouse or trackpad and the other near `W A S D`. Try dropping out the melody for a beat.

1. Tap `Z` → `D` → `3` to see the **Score** above the **Mixer**. These are three successive taps. Letters need no Shift. Press `1` to focus the Score.
2. While the bass is playing, move the pointer over the name **Saw** in the Mixer. You don’t need to click. Tap `W` to mute the lead, then `W` again to bring it back.
3. Look at the Score. Your selection is still there. Clicking a strip would have selected it. Pointing let you make a quick change without leaving the phrase.

Each view in a tile is called a **lens**. In Studio, many keys act on the object you point at. Use `S` to solo a strip or `Q` to see the choices for a particular object. `Q` works like right-click. It selects the object and opens its menu. After you focus a lens with a key, a parked pointer stays out of the way until you move it again.

## Change both phrases

1. Tap `Z` → `D` → `1` for **Compose**. Click **Motif** in the first four bars of the Lead lane. The **Material Rack** below the Score shows its five notes.
2. Drag the body of the first note up a few rows. Press `Home` then `Space` and listen through the change at bar five. Both passages pick up your edit. The second still follows the harmony and pans from side to side.
3. Click **Moving** in the Score. Follow the stages in the Material Rack back to **Motif**. That one set of notes feeds both passages. Undo the pitch change with `Cmd/Ctrl+Z` (Cmd on macOS, Ctrl elsewhere).

## Follow the lead and launch a variation

Select **Moving** again if needed. Try replacing the moving line with the original tune for a few beats.

1. Click **Sound Rack · Saw** in the Material Rack to inspect the instrument that plays this part. Press `Esc` to return to the phrase.
2. Tap `G` then `W` to open **Bank**. You can also search for **Open Bank** in the Action Palette (`Cmd/Ctrl+K`).
3. During playback in the Motion section, click **1 Motif** in the Lead launch row. Listen for the original phrase at the next launch boundary. Press `Alt+X` (Option+X on macOS) to release the override and hear the Score resume at the current song position.

To look up the route again, open Help with `?`, then press `/` and search for “Bank”. See [Performance and takes](07-performing-and-takes.md) to launch several changes together or keep a performance.

## Make a groove

Try a five-note run that leaves room for an answer. Press `Home` to stop. Start a blank song with `Cmd/Ctrl+Shift+N`, saving any work you want to keep. For a blank song at launch use `cargo run --release -- --empty`.

1. Tap `Z` → `D` → `1` for **Compose**. Click **+ Lane**. The new lane comes with a playable synth. Double-click inside the first bar of the lane to place an empty phrase.
2. Press `2` for the Material Rack. Press `C` to open **Phrase Bloom**, then `1` for sixteenth notes. Tap `A R D R W` in order. Watch the line leap up, dip and climb to the octave. Press `Esc` to leave Bloom.
3. Drag the right edge of the phrase in the Score across four bars. Press `Home` then `Space`. Hear how the five notes repeat at the start of each bar. [Turn the run into a pickup](02-patterns-and-algebra.md#turn-the-run-into-a-pickup) or keep it as it is.
4. Add another lane. Double-click its first bar, then double-click empty cells in the piano roll to answer the run. Try two low notes on beats three and four. If you kept the pickup, answer it on beats one and two instead. Drag a note’s right edge to hold it longer. Extend the new phrase across the same four bars and play from the start.
5. Switch to **Mix** with `Z` → `D` → `3`. Point at each instrument strip in turn and tap `W` twice. Adjust the faders until you can hear both lines clearly.

For an exact-length part, a particular existing rack or a custom start and phase, use `Cmd/Ctrl+N` and choose **Placed lane**. Its property sheet lets you configure the objects together. `Enter` accepts a field, `Shift+Tab` goes back, and `Cmd/Ctrl+Enter` commits valid values. `Esc` cancels the pending operation.

## Save and share

`Cmd/Ctrl+S` saves the active document. `Cmd/Ctrl+Shift+S` opens Save As. With **Take** focused it saves the take, and with **Devices → MIDI** focused it saves the controller profile, so check the row before you press `Enter`. Use **File Hub** with `Cmd/Ctrl+F` or `Cmd/Ctrl+O`. Outside text entry, `1` through `5` select **Quick Open**, **Browse**, **Save & Bundle**, **Import** and **Export Audio**. Use a portable bundle when the song depends on external samples. Check the missing-file count before sharing. `Cmd/Ctrl+Shift+E` opens audio export.

Undo and redo stay within the open project. Starting, opening or importing a project gives it a fresh history. **Save As** keeps your edits available to undo and makes the new file the destination for subsequent saves. Undoing back to the saved music clears the unsaved marker if the mute and solo settings also match.

If another file already has the name you chose, Cadence asks before touching it. Press `Enter` to keep both, and yours is saved under the next free name, such as `night-drive-2.json`. Press `Y` to replace the other file, which can’t be undone, or `Esc` to go back and change the name. Bundles, sounds, takes, controller profiles and audio exports ask the same way. When you keep both and the browser already lists a sound with that name, yours becomes *Warm Bass 2*, so you can tell the two apart.

When Cadence asks about unsaved changes, press `Enter` or `S` to save and continue. The song that opens at launch, a blank project and an imported song open **Save As** until you save a native project. If you’re loading a take, the save applies to the current take. Press `Esc` to cancel or `Y` to discard and continue.

Cadence remembers the window size when you quit normally. On macOS, choose **Zoom** to maximize the window on your current desktop. Full screen is a separate setting.

Open **Settings** with `Cmd/Ctrl+,` to change the theme, font, interface scale or startup workspace.

![Score, Mixer and Output in Studio Light](../screenshots/10-studio-light.png)

## Jump straight to an editor

Press one of these keys in Studio, with no menu open. The shortcuts work in any layout. In Phrase Bloom the number row sets duration. In Jam it selects sections or launch slots. Press `Esc` until you return to Studio to use the lens shortcuts.

| `1` | `2` | `3` | `4` | `5` |
|---|---|---|---|---|
| Score | Material Rack | Sound Rack | Mixer | Sample |

For example, press `4` to focus the Mixer. To see it together with the Score, use the **Mix** layout with `Z` → `D` → `3`. These are three successive taps. Tap letters without Shift unless indicated.

## Read the header and footer

The **upper row** shows the song title and marks unsaved changes. Click the active audio device to open **Devices → Audio**. DSP load tells you how busy the audio engine is. The stereo meter shows output level. In Auto mode it disappears while the larger Output monitor is visible and returns when you maximize another tile. Check this row for audio alerts.

The **lower row** contains Play/Pause, the current position, BPM and time signature. Wider windows also show key and loop information. Watch the recording and live indicators here before starting a take.

Use **+ Tile** in the header to add another lens, **Follow** to track playback and **?** for Help. At the bottom of the window, click a breadcrumb to return to a recent destination. The status area gives feedback about the current action. **Palette** opens command search. All three share one footer row.

## Listen to one part

Before editing a song from the examples folder, use **Save As** (`Cmd/Ctrl+Shift+S`) to work on a copy.

Open **Afterglow** for this example. In **File Hub** (`Cmd/Ctrl+O`), choose **Quick Open** for examples and recent projects or **Browse** to find `examples/afterglow/project.json`. Alternatively, close the editor and run these commands from the repository root to fetch the audio and open the project.

```sh
git lfs pull
cargo run --release -- --project examples/afterglow/project.json
```

![Score and Material Rack with the Output monitor visible](../screenshots/01-arrange.png)

1. Tap `Z` → `D` → `1` to apply **Compose**, or click **Palette** and search for **Layout: Compose**. The **Score** shows the song over time. The **Material Rack** shows the music behind a selection.
2. Press `Space` to play. Watch the position display and the playhead. Press `Home` to stop and return to the start. To hear one moment, middle-click it on the Score and the song plays from there.
3. Find the **Lead** lane. Select one of its colored spans, called a **placement**. Its name identifies the material it plays. Look at the stage strip in the Material Rack. A single source might be the whole phrase. A longer strip shows the operations that produce it.
4. Select a source stage, then select a later stage. Compare the notes that enter and leave the operation. Use the monitor pin on a stage to keep its result visible while you inspect another.
5. Click **Sound Rack** beside the placement or in the Material Rack. The button names the instrument when space allows. Press `Esc` to return to the stage and step you were inspecting. To work on music and sound side by side, use `Z` → `D` → `2` for **Sound Design**. Select a module, move a dial and undo with `Cmd/Ctrl+Z`.

If a sampler alone is silent, search for **Inspect Sample Assets & Readiness**. See [Devices and settings](06-devices-audio-and-midi.md).

## Find an action

Open the **Action Palette** with `Cmd/Ctrl+K` or the backtick key. Type “loop” to see transport actions, or “hook” to find named music in Afterglow. Use the arrow keys and `Enter` or click a row. Exact titles and title prefixes rank ahead of partial matches. The palette also searches shortcut labels, categories and descriptions. Press `Esc` to close it.

![Action Palette showing matching commands and song objects](../screenshots/16-action-palette.png)

Tap a menu key to leave its wheel open. Hold the key, aim at an action and release for a quick gesture. Return to the center before releasing to cancel. A petal with a submenu leads to more choices. Use the center to go back.

| Key | Menu | Useful for |
|---|---|---|
| `Q` or right-click | Context | Change the pointed note, placement, cable or dial |
| `G` | Go | Open a lens, find files or reach session settings |
| `T` | Transport | Cue playback, loop a section, arm a take, record or bounce audio |
| `Z` | Layout | Pin, maximize, close, switch layouts or change zoom |
| `V` | Lens | Change the view within a lens, such as Placements to Lane Roll |

`?` opens Help. Switch tabs with `Tab` or the left and right arrows. Press `/` and type to search. `Esc` clears the search before closing Help.

## Arrange the workspace

Tap `Z` to open Layout, then `D` for **Layout Presets**. Pick a preset by number or click its name. The same four commands appear when you search for “layout” in the Action Palette.

| Key sequence | Action Palette command | What stays in view |
|---|---|---|
| `Z` → `D` → `1` | **Layout: Compose** | Score and Material Rack |
| `Z` → `D` → `2` | **Layout: Sound Design** | Material Rack and Sound Rack. An empty project can show the Bank until you add a Voice Rack. |
| `Z` → `D` → `3` | **Layout: Mix** | Score and Mixer |
| `Z` → `D` → `4` | **Layout: Song Map** | Project graph alongside Score and Material Rack |

`G` → `W` opens Bank. `G` → `E` leads to Macros, the graph, Take, Devices and Output. Press `Tab` or `Shift+Tab` to cycle tile focus.

Choose **Mix**. If **Output** is hidden, tap `G` → `E` → `5` to show it. The same sequence hides it again. Click its waveform to focus it. Double-click the title bar to maximize it, then double-click again to restore the split. Drag the title bar to dock the monitor beside the Mixer. Maximize the Mixer and watch the compact stereo meter return to the header in Auto mode.

- **Manage a tile.** Focus the tile first. Use `Z` → `Z` to maximize or restore the focused tile, `Z` → `W` to pin or unpin it, and `Z` → `X` to close it. `Z` → `S` keeps only the current tile.
- **Split and rearrange.** Use **+ Tile** or a tile’s add control. Drag its header to a docking target to place it beside a neighbor or swap positions. Drag a boundary to resize both tiles.
- **Keep a reference.** Pin the first Material Rack on a phrase. Open another one that follows selection. Choose a different placement in the Score and compare the two. A pinned tile still edits the music it shows. [Edit scope](02-patterns-and-algebra.md#choose-the-scope-before-editing) determines which uses change.
- **Change scale.** Scroll or use two fingers to pan the view under the pointer. `Shift` with the wheel pans sideways. Pinch or use `Cmd/Ctrl` with the wheel for horizontal zoom. Use `Alt` with the wheel or pinch for vertical zoom in lenses that support it. `F` fits or resets the current view. In Mixer, Bank and Macros, you can zoom or scroll one tile without disturbing another. Try pinning a Mixer to a bus while a second Mixer follows your selection.
- **Follow playback.** The global header’s **Follow** button controls whether the viewport moves with playback. Tile **Follow** controls which selection a lens displays.

## More actions at the pointer

Try `A` to audition, `W` to mute or bypass, `S` to solo, `E` or `=` for an exact value, `0` to reset and `R` to rename. `D` duplicates where supported and `X` removes the targeted item. Check the target before editing. Right-click for the actions available there.

Drag a dial to change it, hold `Shift` for fine control or `Alt`-click to reset. Use `Cmd/Ctrl+Z` to undo and `Cmd/Ctrl+Shift+Z` to redo. `Esc` unwinds the current interaction. For a performance keyboard, toggle **Jam** with `Cmd/Ctrl+J`.

## Project compatibility

Cadence v0.3.6 uses **project format 3** and opens songs and takes from v0.3.5. Going back is different. An older build refuses a song or take that has settings it doesn’t know, such as **DC Block**, so keep a copy of any song you may want to open there. Projects, bundles, recovery snapshots and takes containing earlier project formats cannot be opened or automatically converted. This includes v0.2.0 files and format 2 saves from development branches.

Before changing builds, back up the original files, recordings and referenced samples together. Keep the executable or exact source revision that wrote them. Use that build to [render a mix or stems](08-cli-scripting-and-live-ctl.md#render-audio) or [render a take](07-performing-and-takes.md#capture-a-take). Changing the version number in a file does not update its contents.

[Next · Score and Material Rack](02-patterns-and-algebra.md)
