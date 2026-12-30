# 4 · Mixing, effects and maps

[Sound Rack and samples](03-instruments-and-assets.md) · [Modulation and live values](05-macros-and-modulation.md)

Press `4` to focus the Mixer. To keep the Score above it, tap `Z` → `D` → `3` or search the Action Palette for **Layout: Mix**.

Try Afterglow’s first Drop at bar 25. Select **Anthem Lead** and follow its cables in the gutter. The main signal goes to **Music**, with parallel sends to **Echo** and **Hall**. Hover over another strip for a faint preview of its connections. Select **Music** to see its inputs and follow its output to Master. An arrow at the edge points toward a strip outside the current view.

![Mixer with strip controls, meters and routing gutter](../screenshots/03-mixer.png)

## Work from the source to the master

| Rack | What enters it | Typical job |
|---|---|---|
| **Voice** | Musical events from one or more lanes | A synth, sampler or complete drum kit |
| **Bus** | Audio routed from other racks | Process a group of instruments together |
| **Return** | Parallel sends | Share a delay or reverb between instruments |
| **Master** | The final mix | Set the listening and export level |

Double-click a strip’s name to open its Sound Rack. The Mixer strip and the rack share the same inserts and output. A Bus, Return or Master has audio processing controls without a keyboard map or playable zones.

- Drag a fader, pan control or send level. Hold `Shift` during a drag for small adjustments. Double-click a fader or press `E` over it for a precise value such as `-3 dB`. Press `0` to reset a control. If you have a [live adjustment](05-macros-and-modulation.md#ride-release-or-keep), the first reset releases it.
- Point anywhere on a strip and press `W` to mute it or `S` to solo it. Master has mute only. Over an insert, `W` bypasses that effect instead. Over an empty Mixer header, neither key changes the sound. Use `F` over the Mixer to reset its view. These quick gestures preserve focus and selection. Click the strip to select it.
- Click an insert to select it. Double-click the insert to open its controls.
- Right-click the strip’s name for **Add Chain FX** and **Routing & Sends**. Right-clicking a dial or fader opens that parameter’s controls instead. Press `C` over the Mixer to open the add picker for the selected rack.

## Solo a group with one effect

Play Afterglow’s first Drop. Point at each strip name and press `S` to toggle its solo.

1. Solo **Drums**. You hear the drums with their Echo and Hall sends.
2. Add **Echo**. The direct drums stay audible alongside their echoes. Hall drops out. Club Kick stays in the mix even though it has no Echo send.
3. Turn off **Drums**, leaving **Echo** soloed. You hear only Echo, now fed by the whole unmuted mix.

Soloing a bus includes its inputs. Soloing several returns lets you hear those effects together. Muting a soloed return silences it and takes it out of the return selection. With no active return solos, the other unmuted returns pass normally.

## Build a drum bus and a shared echo

Afterglow already has a Drums bus and an Echo return. To build your own, start with a song that has at least one drum Voice Rack.

1. Open **New Bus / Return Rack** in the palette. Choose a Bus and name it “Drums”. Right-click the drum Voice Rack’s strip name, choose **Routing & Sends** → **Route Output** and select Drums. Leave the bus feeding Master.
2. Right-click Drums and choose **Add Chain FX** → **Compressor**. Watch gain reduction on loud hits. Adjust threshold and release, then match the bypassed level with makeup gain. A rack insert processes the combined audio of its zones. To compress the kick separately from the hats, give it a [Voice Rack of its own](03-instruments-and-assets.md#choose-a-starting-sound).
3. Create a Return named “Echo” and add a delay. Set its mix fully wet. On a source strip, choose **Routing & Sends** → **Add Send**, choose Echo and raise the send gradually.
4. Lower the source fader and listen to the echo fall with it. Pan the source and listen again. Sends tap the signal after the fader and before the strip’s pan control, so you can pan the Return independently.
5. Select the source, Return and Master in turn. Follow the gutter and check the output at each point. Buses can feed other buses as long as the path never loops back. Returns feed Master directly.

To make a bass part move around the kick, choose **Add Sidechain Duck**. Pick the kick **lane** as trigger and the bass **rack** as destination. Start with a small depth and adjust recovery until the bass comes back between hits. The kick lane can trigger the duck even when it shares a kit with other drums.

## Choose an effect

| Effect | Listen for |
|---|---|
| **EQ** | Remove rumble with the high-pass filter. Move a mid band on the response plot to find a masking frequency, then reduce the boost. |
| **Filter** | Cutoff, resonance and an optional rhythmic envelope. Try it on a return for changing echoes. |
| **Compressor** | Shape the attack and sustain of a group. Compare at equal loudness. |
| **Limiter** | Catch short peaks. Check the gain-reduction meter and listen for flattening transients. |
| **Drive** | Tape, hard clipping or folding. Set Drive to zero to hear just the output trim blended by Mix. Set Mix to zero for the original signal. Tone shapes the driven part only. Turn it fully clockwise to open the filter completely. New instances start fully open. **DC Block** centers a wave that [Asymmetry has pushed to one side](03-instruments-and-assets.md#sounds-that-sit-off-center). |
| **Chorus** | Stereo movement controlled by rate, depth, width and mix. Turn Tone down for a darker, older chorus behind a bright sound. |
| **Delay** | Tempo-related repeats, stereo or ping-pong motion and feedback. Fully open, Tone gives you repeats as bright as the original. Turn it down and each repeat is darker than the last, so the echoes sink behind the part that made them. |
| **Reverb** | Size and Decay set the space. Turn Damping down and the highs die away first, as they do in a soft-furnished room. Fully open, they ring as long as everything else. |

Each rack can have up to four insert effects. Voice Racks and buses can each send to up to four distinct Returns. The project limit is 24 effect devices. Reuse a Return when several parts need the same space.

## Give a filter a groove

![Filter effect with response plot and rhythmic envelope](../screenshots/06-fx-filter-pcf.png)

In Iron Circuit, double-click **Pad Gate** on the **Gate Pad** strip. This is a Filter insert. For a new Filter, lower the cutoff and raise **Env Amount** from zero. Choose **Browse Filter Grooves** in the palette. Play a sustained chord so that a changing cutoff is easy to hear.

- Use `/` to search, `Enter` to finish the search and the arrows to preview a groove. Clear any search and press `Esc` to restore the previous choice.
- **Load** points the Filter at the bank groove. **Fork** copies the highlighted groove into editable project material and binds it to the Filter. Change a few points and listen again. The original bank entry stays available.
- **Save Filter Groove to Bank** stores the Filter’s current pattern as a named groove. To save a previewed change, load or fork it first. Using **Save** directly in the browser restores the Filter’s previous pattern before opening the save form.

## Trace the whole project

Choose **Song Map** with `Z` → `D` → `4`. Use the graph’s mode buttons or `V` over it to choose a view. Click a card to highlight related paths. Open an object with a double-click or `Enter`. Scroll to pan. Use `F` to frame the view again.

To hear what a card contributes, point at it while the song plays. `S` solos a lane and `W` mutes it. Over an effect, or a transform that can be skipped, `W` bypasses it. Stop the song and press `A` to hear a phrase alone on the instrument that plays it. During playback `A` adds it to the mix at the next launch boundary. Press `A` again to stop it.

**Signal Graph** answers “Where does this sound go?” Follow a lane into its rack, inserts, buses and returns. Look for send, sidechain and modulation connections when a change seems to affect an unexpected strip. Use `C` for connection choices. Check both endpoints before unlinking a cable.

![Signal Graph with rack audio and routing connections](../screenshots/02-signal-graph.png)

**Composition Graph** answers “Which music depends on this?” Follow a source through its transforms to the lanes and Voice Racks that use it. Solid paths follow main inputs. Dashed paths identify side inputs. A single-use unnamed stage can appear inside another card. Select the parent and open its Material Rack for the full chain.

![Composition Graph showing the paths that share a harmonic source](../screenshots/19-composition-graph.png)

## Check levels before export

The mixer uses 32-bit floating-point audio internally. A fader’s unity point is `0 dB`, with about `6 dB` of gain available above it. The narrow and wide meters let you compare levels before and after the fader. A gain-reduction display shows what a compressor or limiter is taking away.

**HOT** means an internal signal exceeded full scale. Follow that path to see whether a later stage reduces it. **CLIP** flags an over-range Master output or a non-finite sample. Lower the responsible level and listen again. Cadence applies no hidden soft limiter after the Master.

Use **Toggle Output Monitor Scope** to inspect the stereo output. The monitor has no mute or solo switch. To mute the whole mix, point at the **Master** strip in the Mixer and press `W`. Clear peak holds with **Clear Clipped Meters**, then play the loudest section again.

## Export a mix or stems

Open **File Hub** → **Export Audio**. Use the up and down arrows to select a row. Press `E` to edit options, then use the left and right arrows to change values. Check the time range, sample rate, bit depth and destination before choosing the render action. If a mix or stems from an earlier export are there already, you can [keep both](01-quick-tour.md#save-and-share).

- **Master Stereo WAV** writes a single stereo file. Choose the full song, the current loop region or a custom number of bars from the start.
- **Master + Voice Rack Stems** writes `00-Master.wav` and individual Voice Rack renders into a directory. Muting a rack or a bus above it excludes that rack’s stem. Lanes sharing a Voice Rack share its stem. Shared compressors and other effects can respond differently to an isolated part, so summing the stems can sound different from the Master file.
- **Active Take** replays the recorded performance into a separate stereo WAV with two extra bars for effect tails. Changing back to an arrangement range restores the previous export mode and destination. To keep the performance editable, also [save the take](07-performing-and-takes.md#capture-a-take).

### Choose a bit depth

Pick the depth for where the file goes next. Cadence remembers your choice for the next export, along with the sample rate. The rates include the one your audio device is running at.

- **24-bit** suits most mixes and is the starting choice. Its noise floor is far below anything you will hear.
- **32-bit float** keeps everything, including peaks above `0 dB`. Use it for stems and for a mix that someone else will master, because they can turn it down without losing a peak.
- **16-bit** is for CDs and for players that need it. Leave **Dither** on to let reverb tails and fades sink smoothly into a very faint hiss. Without it they turn grainy and then cut off. Turn it off for a sound you will bring back into a sampler and want silent between hits.

Peaks above `0 dB` clip in a 16-bit or 24-bit file. If the Master has gone over since you last cleared its **CLIP** light, the Export tab warns you before you render. Afterwards **Last export** shows the true peak and how far over it went. For stems it names the loudest one, because a part can go over by itself even when the full mix doesn’t. Turn the Master down by that much and export again, or choose 32-bit float.

[Next · Modulation and live values](05-macros-and-modulation.md)
