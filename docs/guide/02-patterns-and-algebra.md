# 2 · Score and Material Rack

[Quick Tour](01-quick-tour.md) · [Sound Rack and samples](03-instruments-and-assets.md)

In Afterglow, find **Arp Shimmer**. The arpeggio gets its pitches from chords, its shape from a pattern of motion, and its sound from **Glass Arp**. You can change any of those ingredients independently. Before making an edit, check which stage is selected, which visit you are hearing and which uses should change.

## Read a placement

A **node** produces notes, rhythm or values over a repeating period. It may read other nodes. The **Material Rack** opens the chain of nodes that feeds a chosen output. A **placement** schedules a Notes output on a lane, whether that output is a hand-written melody or a chain of ten transformations.

On the Score, select a placement. The inline controls let you change its position, length and offset, inspect its scope or **Replace…** its material. Drag the body to move the span or a boundary to resize it. Use an empty area to start a marquee for a group edit. Changing the span determines how much music plays. Changing the source period determines when its pattern repeats.

**Try unequal lengths.** Use `Cmd/Ctrl+N` → **Notes**, give the phrase a name and set its length to five steps. Draw a strong first hit and a softer third hit. Right-click an empty lane and use **Place Existing…** to schedule the phrase across several bars. In 4/4, the second bar begins sixteen steps into the first pass through the song. The five-step loop has already turned three times, so its second step now lands on the downbeat.

Phase controls where the pattern starts counting. A song placement offers **Song** and **Restart**. A section placement or launch slot can also use **Section**. The offset then shifts the read position.

| Phase | Origin | Useful for |
|---|---|---|
| **Song** | Start of the song | Let a loop maintain its pulse through breaks |
| **Section** | Start of the current section visit | Repeat the same relationship to each chorus downbeat |
| **Restart** | Start of this placement | Start a fill at its first note wherever you place it |

A pickup may start before its section. Its placement still belongs to that section. Check **Section** phase if you want the loop to arrive at step one on the downbeat, or **Restart** if you want step one at the pickup.

## See what actually plays

Use `V` over the Score to choose a view.

- **Placements** shows authored spans. Toggle **§ Form** to see the larger structure. Repeated sections can share a definition while carrying different edits on particular visits.
- **Evaluated Overview** shows the notes produced across lanes. **Lane Roll** gives the selected line more pitch detail. Select an event and press `Enter` to inspect where it came from.
- **Compare** helps you hear and see how a selected transformation changed its input.

An empty span lets underlying music through. An explicit **Silence** blocks it. A live launch takes priority over an instance override, an override takes priority over shared section content, and section content takes priority over the underlying Song placement. Check these layers if notes disappear even though the source still contains them.

For circular patterns try **Open Orbit** in the Action Palette. Read the rings clockwise from twelve o’clock. Orbit compares up to six lanes. The header gives the total when more lanes are playing. Select another placement in the Score to bring it into the comparison. Dots mark note onsets and arcs show duration. Watch where cycles line up, then return to the Score to move a pickup or place a transition precisely.

## Follow the chain

![Material Patchbay next to the Sound Rack in Sound Design](../screenshots/20-sound-design.png)

1. Open the Material Rack with `2`. **Panel** presents the selected stage’s own editor. Follow the stage strip from a source through the operations that lead to the placement output.
2. Check the edit scope, then select **+ Stage** to process the current output. In **Source** scope, every consumer of that output receives the new stage. Choose **Visit** to try it on just this pass. The available choices depend on the signal type and any compatible inputs. A mask needs a rhythm or another set of notes. A harmony follower needs a degree curve.
3. Select **Patchbay** to see branches and side inputs. A side input can be shared. Changing the curve itself affects its other readers, while replacing one connection changes the chosen operation.
4. Pin a stage monitor and select another stage. Compare the inputs and result. Try **Trace** to follow the relationship to the Score. For a project-wide view choose **Song Map** with `Z` → `D` → `4`, then select the composition view.
5. Use **Inspect Node Dependencies** in the palette to check where the selected material is used. A name keeps unused material in the Bank. An unnamed stage may be folded into its single reader and is removed when its last reference goes away.

Try this in Afterglow. Select **Arp Shimmer**, open **Chord Cell** in its Material Rack and pin the tile. Select **Lush Pad** on the Score. Both parts use the same source. The Score’s Sound Rack link takes you to **Supersaw**, while the pinned tile still takes you to **Glass Arp**. Selecting an upstream stage follows the clock of the inspected occurrence, so a fourteen-step source can open at step nine when its output is on step 37.

Turn on **Ghosts** in the Notes editor to see what other pitched lanes play alongside the phrase. The faint notes follow the time of the stage you are editing. In a reversed phrase they run backwards. If two branches use the phrase at different offsets, you can see the same accompaniment in two places. Pin the tile to keep that comparison while moving through the Score.

To hear another pass after the current form, open **Orbit**, press `Q` on the section and choose **Append Pass**. This adds a shared visit at the end, leaving the next section in place.

## Choose the scope before editing

The scope controls appear when the selected placement and stage support them.

| Scope | Which music changes? |
|---|---|
| **Source** | The shared definition and its readers, except where a more specific override takes precedence |
| **Section** | Uses of that stage in the shared section, across its visits |
| **Visit** | Uses of the stage during this one instance of the section |
| **Local** | Step exceptions on the selected placement |

Local changes only the placement’s steps. Choose Source, Section or Visit before changing stage properties, bypass or side inputs. A local step exception on a shared section placement can recur with the section. Choose **Visit** when the distinction is *which pass* of the section you hear. **Pin** in a tile header keeps the editor pointed at its subject. A monitor pin keeps a preview visible. Neither changes edit scope.

**Try a variation on the second Build.** Select that visit on the Score and choose an upstream stage in the Material Rack. Select **Visit**, alter its velocity or a note and listen to both Builds. Use **Reset** on an overridden stage to inherit the underlying version again. **Fork Visit** and **Fork Sec** make an explicit copy in the selected scope. Check the scope and visit label before changing shared material.

Use **Vary Node** to keep a base with a small set of step changes. **Fork Selected Node** makes an independent copy of a stage, keeping any input links it already had. **Freeze Node to Literal…** captures the evaluated result over a chosen range. Use Freeze when you want to hand-edit a particular performance of a generated phrase.

## Write notes and curves

In Studio, point at the Material Rack and press `F` to fit a whole source or the local placement. Press `F` again to return to 100%. Try **Filter Lift Arc** in Afterglow. All 1,024 steps fit on one ruler, including the short changes just before a drop. With Follow off, point to a change and pinch or use `Cmd/Ctrl` with the wheel to zoom in there. The smallest window is one step. Zoom in until the note body and its resize handle are distinct for precise gate edits.

Shift-drag a box around notes in the piano roll. Drag the right edge of a selected note to lengthen or shorten the group by the same number of steps. Drag its velocity stem to adjust the selected velocities together. The group stops when the first note reaches a limit, preserving the differences between notes. Dragging an unselected handle changes only that note. One undo restores the entire gesture.

![A Material Rack showing note positions and sub-step timing](../screenshots/08-pattern-substeps.png)

- **Notes.** Draw on the roll, move notes in time and pitch, and drag the gate handle for length. Adjust the velocity marks below. Use `Q` on a note for detailed operations, including timing, condition and quantization. Snap starts, gates or both according to the passage. A fractional offset can put several hits inside a single sixteenth-note step.
- **Phrase Bloom.** On editable Notes, use the Bloom control or press `C`. `W E R T` move up by step, skip, fifth and octave. `S D F G` move down. `A` repeats, `X` rests, `1` through `4` choose duration, `.` toggles dotted duration and `Z` cycles voicings. Press `Esc` to leave the halo before using those keys as studio commands again.
- **Rhythm.** Toggle hits on the step grid. Feed the result into a Mask or use it to trigger Notes From Values.
- **Values.** Place and move breakpoints. Hold sustains each point until the next one. Ramp interpolates between points. Use **Degrees** for scale movement and **Normalized** for velocity, gates, controls or modulation. Follow a consumer to see where the curve is applied.
- **Generators.** Seeded Values repeat a deterministic pattern between bounds. Euclidean spreads a chosen number of pulses across a period, with rotation to move the accents.

## Choose a transformation

| Musical goal | Stages |
|---|---|
| Change pitch | **Follow** adds a degree curve. **Transpose** shifts by semitones. **Range Fold** moves pitches by octaves into a chosen register. Fixed MIDI notes are useful for drums that should stay on their assigned keys. |
| Shape expression | **Velocity** scales the whole line. **Shape** takes a velocity curve and optionally a gate curve. **Control** samples a named sound parameter per note. |
| Select or create hits | **Mask** keeps notes where the side input is active. **Chance** uses seeded probability. **Notes From Values** reads a degree curve on rhythmic triggers. |
| Change timing | **Shift** moves the pattern by steps. **Reverse** reads it backward. **Time Scale** stretches or compresses by a ratio. **Swing** delays alternate sixteenths. |
| Add motion | **Ratchet** subdivides hits. **Arp** turns held chord tones into a line. **Every** substitutes an alternate pattern on a chosen cycle. |
| Combine phrases | **Concat** plays inputs end to end. **Stack** layers Notes or Rhythm inputs. |

## Set harmony and meter

Open **Song Properties** with `Cmd/Ctrl+I`. Set the default key, scale, harmony, tempo, meter and feel. Use `Cmd/Ctrl+N` → **Section** for a reusable span with its own settings. Section and visit values take precedence over inherited song settings.

A placement can **Follow** the conductor at each event, use **Own** to retain its home context across a boundary, or refer to a particular **Instance**. This is useful for anticipating the next harmony in a pickup. Tempo always follows the transport. Lane and placement transposition add, their dynamics multiply, and a local feel overrides inherited feel. An explicit Follow or Swing stage avoids a second application of inherited harmony or swing.

Cadence counts sixteenth-note steps. A 4/4 bar has 16 steps, a 7/8 bar has 14, and a 6/8 bar has 12 grouped into two dotted-quarter beats. When the meter changes, use the ruler and bar positions instead of assuming every bar has sixteen steps.

[Next · Sound Rack and samples](03-instruments-and-assets.md)
