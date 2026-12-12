# 4 · Mixing, effects and maps

[Sound Rack and samples](03-instruments-and-assets.md) · [Modulation and live values](05-macros-and-modulation.md)

Press `4` to focus the Mixer. To keep the Score above it, tap `Z` → `D` → `3` or search the Action Palette for **Layout: Mix**. Start playback on a busy section. Select a strip and follow the cables in the gutter. Select its destination next. The visible connections change with the selection, so you can follow a path through a large mix without tracing every cable at once.

![Mixer with strip controls, meters and routing gutter](../screenshots/03-mixer.png)

## Work from the source to the master

| Rack | What enters it | Typical job |
|---|---|---|
| **Voice** | Musical events from one or more lanes | A synth, sampler or complete drum kit |
| **Bus** | Audio routed from other racks | Process a group of instruments together |
| **Return** | Parallel sends | Share a delay or reverb between instruments |
| **Master** | The final mix | Set the listening and export level |

The Mixer strip and the Sound Rack show the same inserts, sends and output. Open the rack for detailed controls. A Bus, Return or Master has audio processing controls without a keyboard map or playable zones.

- Drag a fader or pan control. Use `E` over a scalar for a precise value, such as `-3 dB`. Hold `Shift` during a drag for small adjustments. Use `0` to reset a control.
- Use the strip’s mute and solo controls to listen in context. Hover an insert and use `W` to compare the processed and bypassed sound. The same key on a strip acts on mute.
- Click an insert to inspect the effect. Open `Q` on the strip for additions and routing. Press `C` for the contextual add picker. Check the rack name before adding an effect.

## Build a drum bus and a shared echo

1. Open **New Bus / Return Rack** in the palette. Choose a Bus and name it “Drums”. Select the drum Voice Rack and set its output to Drums. Leave the bus feeding Master.
2. If kick and hats share a kit, both already arrive together. For separate compression on just one of them, give that line an independent audio path. A lane solo can isolate its notes, but a rack insert processes the combined audio.
3. Add a compressor to Drums. Watch gain reduction on loud hits. Adjust threshold and release, then match the bypassed level with makeup gain.
4. Create a Return named “Echo” and add a delay. Set a wet mix on the Return. Use **Add Channel Send** from a source rack to Echo and raise its send gradually. The send is post-fader, so lowering the source fader also reduces the feed.
5. Select the source, Return and Master in turn. Follow the gutter and check the output at each point. Buses can feed other buses, but the main output route cannot loop back into itself.

To make a bass part move around the kick, choose **Add Sidechain Duck**. Pick the kick **lane** as trigger and the bass **rack** as destination. Start with a small depth and adjust recovery until the bass comes back between hits. The kick lane can trigger the duck even when it shares a kit with other drums.

## Choose an effect

| Effect | Listen for |
|---|---|
| **EQ** | Remove rumble with the high-pass filter. Move a mid band on the response plot to find a masking frequency, then reduce the boost. |
| **Filter** | Cutoff, resonance and an optional rhythmic envelope. Try it on a return for changing echoes. |
| **Compressor** | Shape the attack and sustain of a group. Compare at equal loudness. |
| **Limiter** | Catch short peaks. Check the gain-reduction meter and listen for flattening transients. |
| **Drive** | Tape, hard clipping or folding for different harmonic colors. |
| **Chorus** | Stereo movement controlled by rate, depth, width and mix. |
| **Delay** | Tempo-related repeats, stereo or ping-pong motion and feedback. |
| **Reverb** | Size, decay and damping for a shared space. |

Each rack can have up to four insert effects and four sends. The project limit is 24 effect devices. Reuse a Return when several parts need the same space.

## Give a filter a groove

![Filter effect with response plot and rhythmic envelope](../screenshots/06-fx-filter-pcf.png)

Focus a Filter effect. Raise its envelope amount from zero and choose **Browse Filter Grooves** in the palette. Play a sustained chord so that a changing cutoff is easy to hear.

- Use `/` to search and the arrows to select a groove. Watch the envelope preview. **Load** keeps the selected groove. Clear any filter and press `Esc` to restore the previous choice.
- Use **Fork** to make an editable project pattern from the selected groove. Change a few breakpoints and listen again. The original bank entry stays available.
- **Save Filter Groove to Bank** stores the current filter pattern as a named groove. **Load Filter Groove Bank** opens File Hub to choose another bank.

## Trace the whole project

Choose **Song Map** with `Z` → `D` → `4`. Use the graph’s mode buttons or `V` over it to choose a view. Click a card to highlight related paths. Open an object with a double-click or `Enter`. Scroll to pan. Use `F` to frame the view again.

**Signal Graph** answers “Where does this sound go?” Follow a lane into its rack, inserts, buses and returns. Look for send, sidechain and modulation connections when a change seems to affect an unexpected strip. Use `C` for connection choices. Check both endpoints before unlinking a cable.

![Signal Graph with rack audio and routing connections](../screenshots/02-signal-graph.png)

**Composition Graph** answers “Which music depends on this?” Follow a source through its transforms to the lanes and Voice Racks that use it. Solid paths follow main inputs. Dashed paths identify side inputs. A single-use unnamed stage can appear inside another card. Select the parent and open its Material Rack for the full chain.

![Composition Graph showing the paths that share a harmonic source](../screenshots/19-composition-graph.png)

## Check levels before export

The mixer uses 32-bit floating-point audio internally. A fader’s unity point is `0 dB`, with about `6 dB` of gain available above it. The narrow and wide meters let you compare levels before and after the fader. A gain-reduction display shows what a compressor or limiter is taking away.

**HOT** means an internal signal exceeded full scale. Follow that path to see whether a later stage reduces it. **CLIP** flags an over-range Master output or a non-finite sample. Lower the responsible level and listen again. Cadence applies no hidden soft limiter after the Master.

Use **Toggle Output Monitor Scope** to inspect the stereo output. Clear peak holds with **Clear Clipped Meters**, then play the loudest section again. For a final file or stems, open **File Hub** → **Export Audio**.

[Next · Modulation and live values](05-macros-and-modulation.md)
