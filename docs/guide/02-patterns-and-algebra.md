# 2 · Score and Material Rack

[Quick Tour](01-quick-tour.md) · [Sound Rack and samples](03-instruments-and-assets.md)

## Write a phrase by ear

Try singing a short line. Does the next note repeat, step down or leap up? **Phrase Bloom** lets you enter those moves with one hand. If you’ve already written the [five-note run](01-quick-tour.md#make-a-groove), [try reversing it](#turn-the-run-into-a-pickup).

Start with a [blank song](01-quick-tour.md#make-a-groove) in 4/4. Choose **Compose** (`Z` → `D` → `1`), click **+ Lane** and double-click the first bar of the lane. Press `2` to focus the Material Rack. On the empty Notes stage, press `C` or click **Bloom**.

1. Tap `1` for sixteenth notes. Tap `A` for the starting pitch, then `R` to jump up a fifth.
2. Tap `D` to skip down a third. Tap `R` for another fifth up, then `W` to take the last step up. In the default minor scale the line lands an octave above its starting note.
3. Press `Esc`. Play from the start with `Home` then `Space`. Leave the rest of the bar empty for now.

| Move from the last pitch | Step | Skip | Fifth | Octave |
|---|---|---|---|---|
| Up | `W` | `E` | `R` | `T` |
| Down | `S` | `D` | `F` | `G` |

In Bloom, `A` repeats a pitch and `X` leaves a rest. `1` through `4` choose duration, `.` toggles dotted duration and `Z` cycles voicings. Leave Bloom with `Esc` before using these keys for Studio commands.

## Turn the run into a pickup

What happens if you reverse a phrase that’s mostly silence?

1. Select the phrase you just made. The notes and rests fill one bar even if you extended the placement across several bars. In the Material Rack, choose **Source**, click **+ Stage** and choose **Reverse**. Play from the start again.
2. Let the silence go by. The high note now comes in on step 12 and the line ends on the low note just before the next downbeat. Reverse reads all 16 steps backwards, including the 11 empty ones.
3. Click **Active** in the Reverse panel to bypass it. Play from the start to hear the original entrance. Click **Bypassed** to bring back the pickup. The Notes stage still holds the five notes you played.

Try dragging one of the original notes up or down in the Notes stage. Keep going past the top or bottom to reach another octave, and the lens scrolls along with you. Select Reverse again and find the same change at the opposite end of the bar. You can keep shaping the melody while you listen to it backwards.

## Follow a chord into an arpeggio

Save your sketch before you switch songs. Open [Afterglow](01-quick-tour.md#listen-to-one-part), choose **Compose** with `Z` → `D` → `1` and look at bar 5. Select **Arp Shimmer** on the Arp lane. **Chord Cell** supplies the notes, **Harmony** shifts them, **Sparkle Arp** plays them in sequence and **Arp Accent** shapes their velocity. The instrument is **Glass Arp**. You can change each part of this chain independently.

## Read a placement

A **node** produces notes, rhythm or values over a repeating period. It may read other nodes. The **Material Rack** opens the chain of nodes that feeds a chosen output. A **placement** schedules a Notes output on a lane, whether that output is a hand-written melody or a chain of ten transformations.

Select a placement to see its start, length and scope in the bar below the Score. Drag its body to move it or drag an edge to resize it. Shift-drag a box to select several placements. Use **Replace…** to choose a different output for a musical placement. Changing the span affects how much music plays. Changing the source period affects when it repeats.

**Try unequal lengths.** In [Material Sketch](01-quick-tour.md#open-a-song), **Motif** repeats its five steps across four bars. By the start of bar two, sixteen steps have passed. The phrase has cycled three times, so step two lands on the downbeat. To try this yourself, create a named five-step phrase with `Cmd/Ctrl+N` → **Notes**. Right-click an empty stretch of a lane, choose **Place Existing…** and pick the phrase. Drag the right edge across several bars.

Click **Phase** on the placement bar to cycle the available clocks. The offset shifts the read position relative to that clock. For an exact start, length, phase and offset when placing a phrase, use `Cmd/Ctrl+N` → **Placement**.

A song placement offers **Song** and **Restart**. A section placement or launch slot can also use **Section**.

| Phase | Origin | Useful for |
|---|---|---|
| **Song** | Start of the song | Let a loop maintain its pulse through breaks |
| **Section** | Start of the current section visit | Repeat the same relationship to each chorus downbeat |
| **Restart** | Start of this placement | Start a fill at its first note wherever you place it |

A pickup may start before its section. Its placement still belongs to that section. Check **Section** phase if you want the loop to arrive at step one on the downbeat, or **Restart** if you want step one at the pickup.

## See what actually plays

Focus the Score with `1`. Press `V` to choose **Placements**, **Evaluated Overview** or **Lane Roll**.

- **Placements** shows authored spans. Toggle **§ Form** to see the larger structure. Repeated sections can share a definition while carrying different edits on particular visits.
- **Evaluated Overview** shows the notes produced across lanes. **Lane Roll** gives the selected line more pitch detail. Select an event and press `Enter` to inspect where it came from.

In **Placements**, select a transform in the Material Rack. When **Compare** is available in the Score header, click it to draw the stage’s input and result on the same timeline. This changes the display only.

An empty span lets underlying music through. An explicit **Silence** blocks it. A live launch takes priority over an instance override, an override takes priority over shared section content, and section content takes priority over the underlying Song placement. Check these layers if notes disappear even though the source still contains them.

For circular patterns select a placement and click **Orbit**, or search for **Open Orbit** in the Action Palette. Read the rings clockwise from twelve o’clock. Orbit compares up to six lanes. The header reports how many lanes are represented. A ring previews at most 256 steps, so check the Material Rack for longer periods. Select another placement in the Score to bring it into the comparison. Dots mark note onsets and arcs show duration. Click a part’s label, then drag its phase handle to change the offset. This moves the pattern within its placement. To move the entrance itself, drag the placement on the Score.

## Trace a missing note

Compare two gaps in **Afterglow**. Positions below count bars, beats and sixteenths from one.

- **Lead, 9.4.1.** Select **Hook Tease** at the start of beat four in bar nine. Open **Trace** in the Material Rack. **Afterglow Hook** has a note here, but **Tease Mask** is off in the second half of the bar. The mask removes the onset. To let it through, edit the mask.
- **Arp, 24.3.1.** At the start of beat three in bar 24, look for the hatched **Silence** on the Score. The Build blocks both Arp and Chords for its last half-bar. Changing an arp note cannot make that lane play through the block. Shorten the Silence on the Arp lane to let the underlying phrase through.

Both visits to Build use the same section. Check [edit scope](#choose-the-scope-before-editing) before changing either one.

## Follow the chain

![Material Patchbay next to the Sound Rack in Sound Design](../screenshots/20-sound-design.png)

1. Open the Material Rack with `2`. **Panel** presents the selected stage’s own editor. Follow the stage strip from a source through the operations that lead to the placement output.
2. Choose **Source**, **Section** or **Visit**, then select **+ Stage** to process the current output. The button is hidden in **Local** scope. In **Source** scope, consumers sharing the output inherit the new stage. Choose **Visit** to edit just this pass where available. The available choices depend on the signal type and any compatible inputs. A mask needs a rhythm or another set of notes. A harmony follower needs a degree curve.
3. Select **Patchbay** to see branches and side inputs. A side input can be shared. Changing the curve itself affects its other readers, while replacing one connection changes the chosen operation.
4. Point at an operation in the strip and press `W` to hear the phrase without it. Press `W` again to bring it back. In **Source** scope, every part that uses the operation follows. In **Section** or **Visit** scope, the change stays there. A stage that turns a curve into notes has nothing to skip, and Cadence says so. Point at any stage that makes notes and press `A` to audition the phrase as it sounds at that point. `D` makes an independent copy and opens it.
5. Click the small monitor dot on a stage chip to pin its preview, then select another stage. Widen the tile if the dot is hidden. Compare the inputs and result. Try **Trace** to follow the relationship to the Score. For a project-wide view choose **Song Map** with `Z` → `D` → `4`, then select the composition view.
6. Use **Inspect Node Dependencies** in the palette to check where the selected material is used. A name keeps unused material in the Bank. An unnamed stage may be folded into its single reader and is removed when its last reference goes away.

Try this in Afterglow. Select **Arp Shimmer**, open **Chord Cell** in its Material Rack and pin the tile. Select **Lush Pad** on the Score. Both parts use the same source. The Score’s Sound Rack link takes you to **Supersaw**, while the pinned tile still takes you to **Glass Arp**. Press `Esc` to return to the inspected part. An upstream stage opens at the step its output is reading, even if their periods differ.

Turn on **Ghosts** in the Notes editor to see what other pitched lanes play alongside the phrase. The faint notes follow the time of the stage you are editing. In a reversed phrase they run backwards. If two branches use the phrase at different offsets, you can see the same accompaniment in two places. Pin the tile to keep that comparison while moving through the Score.

To repeat a section, right-click its card in the Score’s **§ Form** row and choose **Append Pass**. This adds a shared visit at the end of the form. The sections already following it stay in place.

## Choose the scope before editing

The scope controls appear when the selected placement and stage support them.

| Scope | Which music changes? |
|---|---|
| **Source** | The shared definition and its readers, except where a more specific override takes precedence |
| **Section** | Uses of that stage in the shared section, across its visits |
| **Visit** | Uses of the stage during this one instance of the section |
| **Local** | Step exceptions on the selected placement |

Local changes only the placement’s steps. Choose Source, Section or Visit before changing stage properties, bypass or side inputs, or before recording notes from a MIDI keyboard. A local step exception on a shared section placement can recur with the section. Choose **Visit** when the distinction is *which pass* of the section you hear. **Pin** in a tile header keeps the editor pointed at its subject. A monitor pin keeps a preview visible. Neither changes edit scope.

**Try a change in the second Build.** Select **Arp 32nd Lift** at bar 41 in Afterglow. Choose **Visit** and adjust the velocity stage. Compare the result with the first Build at bar 17 and the next Drop at bar 49, which also uses Arp 32nd Lift. Editing **Chord Cell** for this visit can change the pad as well, because both branches use that source. Use **Reset** on an overridden stage to inherit the underlying version again. **Fork Visit** and **Fork Sec** make an explicit copy in the selected scope. Check the scope and visit label before changing shared material.

With the stage selected, search the Action Palette for **Vary Node** to keep the base and store only the steps that change. **Fork Selected Node** makes an independent copy of a stage, keeping any input links it already had. **Freeze Node to Literal…** captures the evaluated result over a chosen range. Use Freeze when you want to hand-edit a particular performance of a generated phrase.

## Write notes and curves

In Afterglow, open **Filter Lift Arc** from the Action Palette. Point at the Material Rack and press `F` to fit the whole curve. All 1,024 steps fit on one ruler, including the short changes just before a drop. Press `F` again to return to 100%. With Follow off, point to a change and pinch or use `Cmd/Ctrl` with the wheel to zoom in there. The smallest window is one step.

Select a Notes source. Zoom in until the note body and its resize handle are distinct. Shift-drag a box around notes in the piano roll. Drag the right edge of a selected note to lengthen or shorten the group by the same number of steps. Drag its velocity stem to adjust the selected velocities together. The group stops when the first note reaches a limit, preserving the differences between notes. Dragging an unselected handle changes only that note. One undo restores the entire gesture.

![A Material Rack showing note positions and sub-step timing](../screenshots/08-pattern-substeps.png)

- **Notes.** Double-click an empty cell to add a note or an existing note body to remove it. Drag the body to change time and pitch, or the gate handle to change length. Adjust the velocity marks below. Use `Q` on a note for detailed operations, including timing, condition and quantization. Snap starts, gates or both according to the passage. A fractional offset can put several hits inside a single sixteenth-note step.
- **Rhythm.** Toggle hits on the step grid. Feed the result into a Mask or use it to trigger Notes From Values.
- **Values.** Double-click the canvas to add a breakpoint. Drag a point vertically to change its value or select it and press `Enter` for exact entry. Use `V` to choose interpolation. Hold sustains each point until the next one. Ramp interpolates between points. Use **Degrees** for scale movement and **Normalized** for velocity, gates, controls or modulation. Follow a consumer to see where the curve is applied. Speed up a curve and watch its peaks move between steps. The playhead follows the value at that instant. Dense repeats show a band from the lowest to the highest value when the full range is known.
- **Generators.** Use `Cmd/Ctrl+N` to create **Seeded values** or **Euclidean**. Seeded values repeat a deterministic pattern between bounds. Euclidean spreads a chosen number of pulses across a period. Rotation shifts the accents.

## Choose a transformation

| Musical goal | Stages |
|---|---|
| Change pitch | **Follow** adds a degree curve. **Transpose** shifts by semitones. **Range Fold** moves pitches by octaves into a chosen register. Fixed MIDI notes are useful for drums that should stay on their assigned keys. |
| Shape expression | **Velocity** scales the whole line. **Shape** takes a velocity curve and optionally a gate curve. **Control** samples a curve at each note onset and sends its value to a named sound parameter. |
| Select or create hits | **Mask** keeps notes where the side input is active. **Chance** uses seeded probability. **Notes From Values** reads a degree curve on rhythmic triggers. |
| Change timing | **Shift** moves the pattern by steps. **Reverse** reads it backward. **Time Scale** stretches or compresses by a ratio. **Swing** delays alternate sixteenths. |
| Add motion | **Ratchet** subdivides hits. **Arp** turns held chord tones into a line. **Every** substitutes an alternate pattern on a chosen cycle. |
| Combine phrases | **Concat** plays inputs end to end. **Stack** layers Notes or Rhythm inputs. |

## Set harmony and meter

Open **Song Properties** with `Cmd/Ctrl+I`. Set the default key, scale, harmony, tempo, meter and feel. Use `Cmd/Ctrl+N` → **Section** for a reusable span with its own settings. Section and visit values take precedence over inherited song settings.

Select a musical placement and search for **Set Placement Context** in the Action Palette. **Follow** reads the surrounding key, harmony and feel at each event. **Own** uses the owning visit across a boundary. A specific **Instance** anchors the phrase to that visit. The available choices depend on where the placement lives. This is useful for anticipating the next harmony in a pickup. Tempo and meter always follow song time. Lane and placement transposition add, their dynamics multiply, and a local feel overrides inherited feel. An explicit Follow or Swing stage avoids a second application of inherited harmony or swing.

Cadence counts sixteenth-note steps. A 4/4 bar has 16 steps, a 7/8 bar has 14, and a 6/8 bar has 12 grouped into two dotted-quarter beats. When the meter changes, use the ruler and bar positions instead of assuming every bar has sixteen steps.

[Next · Sound Rack and samples](03-instruments-and-assets.md)
