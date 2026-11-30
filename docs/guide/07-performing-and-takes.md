# Chapter 7 · Live Performance & Armed Takes

> Previous: [Audio Devices, Recording & Hardware MIDI](06-devices-audio-and-midi.md) · **Chapter 7** · Next: [CLI, Headless Rendering, Formats & Remote Control (`--ctl`)](08-cli-scripting-and-live-ctl.md)

Cadence lets you layer **Section** and **Instance** sheets over your song, trace every evaluated note back to its node and context, jam on the **Live** sheet without losing your arrangement, stage synchronized multi-lane transitions, commit improvisations back into the score atomically, and arm a **crash-safe Take journal** (`tr`) whenever you want to capture a set. *(For 24-bit WAV audio input recording via `ta` / `tA` / `ti`, see [Chapter 6 · Audio Devices, Recording & Hardware MIDI](06-devices-audio-and-midi.md).)*

---

## 1. Arrangement Sheets, Sections, Views (`vp` / `vo` / `vr`) & Provenance

Inside the **Arrange deck (`ga` / `Ctrl+a`)**, navigate lanes and bars with `h`/`j`/`k`/`l` (**`H`/`L`** or **`w`/`b`** jump sections, **`f`** folds/unfolds lanes sharing an instrument). Press **`e`** to enter **`EDIT` mode** on Placements (`h`/`l` move start `±4` steps / `H`/`L` `±16`; `j`/`k` move across lanes or reorder lane; `,`/`.` resize `±4` steps / `<`/`>` `±16`; **`s`** toggle `Item::Silence`; **`o`** toggle `§` Section vs. `‡` Instance override; **`c`** capture into section; **`D`** detach section; **`w`** wrap placement chain; `d` duplicate; `x` delete; `r` edit; `Esc` normal), and press **`v`** to switch views:

| Keys | View | Purpose |
|---|---|---|
| **`vp`** | **Placements** | Stacked sheet blocks (`Song`, `§` Section, `‡` Instance, `SILENCE`) and named section bands (`n → t` add, `r` edit, `X` delete, `e` Edit mode move/resize/silence/capture). |
| **`vo`** | **Evaluated Overview** | Multi-lane note overview evaluated directly from retained nodes, chains, and conductor/voice context—zero extra material created. |
| **`vr`** | **Lane Roll** | Full-height pitch roll of the selected lane's evaluated notes. |

### Four Stacked Sheets: `Song → Section (§) → Instance (‡) → Live`

For any lane at a song step, the **highest sheet** that places an item (`Item::Play(Placement)` or `Item::Silence`) wins; where higher sheets say nothing, lower sheets show through:

1. **Song sheet:** The song's own placements (`start_step >= 0`). Anything placed here (like a continuous pad or arp) runs straight across section boundaries unless covered by a section.
2. **Section sheet (`§`):** A **Section** is defined once with a length, **`ConductorSlots`** (`key`, `harmony`, `tempo`, `feel`, `time_signature`), pinned **`Section.values`**, and its own `items`, then placed as one or more disjoint **instances**. Section items may begin before bar 1 (`start_step < 0`, pickups) or extend past the end (tails)—across adjacent instances, an incoming section's pickup always beats the previous section's overhanging tail. When sections override `time_signature`, Arrange scales each bar proportionally on the bar ruler and marks every meter transition with a meter-change pill (e.g., `7/8`, `6/8`).
3. **Instance sheet (`‡`):** Any placed instance can carry local `ConductorSlots`, **`SectionInstance.values`**, and per-lane `overrides` (replacing or silencing what the section plays on that lane for *this instance only*, e.g., Climax fills or modulating the final Chorus up a whole step).
4. **Live sheet:** Active lane launches and live flags performed over the arrangement.

### Working with Sections & `Item::Silence`

With the cursor on any bar in Arrange, use **`n → t`** (create section), **`r`** on a band (edit section / move instance), **`e`** Edit mode (`c` capture, `D` detach, `o` own/revert block, `s` silence lane), the **Fuzzy Action Palette (`:`)**, or typed JSON actions (`create_section`, `place_section`, `move_section_instance`, `unplace_section`, `resize_section`, `set_section_key`, `set_section_harmony`, `set_section_tempo`, `set_section_time_signature`, `set_section_feel`, `set_section_value`, `set_instance_conductor`, `set_instance_value`, `capture_section`, `detach_section`, `own_section_block`, `revert_section_block`, `silence_lane`):

- **Capture Into Section (`e` → `c` or `Action::CaptureSection`):** Moves the song's placements at the cursor into the section (drawn `§ Lead`) without changing what you hear—every other instance immediately plays them too, using `PhaseMode::Section` and `ContextMode::Own` so pickups stay in the section's key and harmony.
- **Edit every instance vs. one instance (`e` → `o`):** Editing a `§` block updates every instance of that section (`in every Verse`). Pressing **`o`** in Arrange Edit mode (or `Action::OwnSectionBlock`) promotes it into that instance's own override (`‡ Lead`, `in this Verse`); `x` or `Action::RevertSectionBlock` restores the shared section block.
- **`Item::Silence` (`e` → `s` or `Action::SilenceLane`):** Silence is explicit content on a higher sheet—a section or instance override can close a Song-sheet pad for a pre-drop breath (or Keep can write a muted lane cleanly over a section).
- **Keeping over a section (`Alt+c`):** Kept live overrides split automatically at section boundaries—writing placements on the Song sheet outside sections and `‡` instance overrides (or `Item::Silence` for muted lanes) inside section instances.
- **Navigating repeated instances:** Number-row jumps (`Alt+1–0` or `1–0` in Jam), **`tl`**, and `Action::LoopSection` jump to the section's **next placed instance** from the playhead (wrapping to its first). The Bank's section chips show placement counts (`Chorus ×2`, or `–` when unplaced).

### Event Provenance (`Enter` in `vo` / `vr`)
In **Evaluated Overview** or **Lane Roll**, jump from note to note with **`w`/`b`** (sections with **`H`/`L`**, pages with `PgUp`/`PgDn`), then press **`Enter`** to open **Event Provenance**:
- Shows the exact node chain, lane, placement, and evaluated times that produced that note (e.g., `Motif` + `Harmony` → `Moving` on `LeadLane`, bar 12, step 5).
- **`j`/`k`**: step through upstream sources · **`s`/`Enter`**: jump straight into that source node · **`o`**: open a one-off `Placement.exceptions` edit at that occurrence · **`i`**: open the lane's instrument.

---

## 2. Performing Over the Arrangement

Your arrangement plays linearly (or loops a section/region) on a single performance clock. Launching a node on a lane places a **live override** onto the Live sheet for that lane—everything else keeps playing the arrangement, and **releasing** the lane hands control right back to the sheets underneath. A launched item reads **Conductor context** (`key`, `harmony`, `tempo`, `feel`) by time from whichever section is underneath it, while inheriting **Voice context** (`transpose`, `dynamics`, local `feel`) from its own lane. Because multiple lanes can share an instrument, overriding one lane leaves sibling lanes on the same instrument untouched.

### Row-Oriented Bank Launchpad (`gb` / `Ctrl+b`)
Press **`gb`** (`Ctrl+b`) to focus the **Bank** deck (`v` toggles between **Launchpad** and **Material Library**; press **`zz`** to expand full-screen). Lanes run vertically as rows (`j`/`k`) and each lane's **launchable node slots** (`Launchable { node, phase, offset_steps }`) run horizontally left-to-right (`h`/`l`) in both docked and zoomed views—matching Arrange with zero axis flip. Add launch slots with **`a`** (`Action::AddLaunchable`) and drop with **`X`** (`Action::DropLaunchable`).

In the **Material Library** (`v`), Cadence lists all named and shared (`2+` pointers) nodes with live pointer counts, marking named 0-pointer nodes as **`unused`** while unnamed single-consumer nodes stay tucked inline inside their consumer.

| Keys in `gb` (Launchpad) | Action |
|---|---|
| `j`/`k` · `h`/`l` · `0`/`$`/`G` | Select lane (rows) and launchable node card (columns) · jump first/last lane |
| `e` … `Esc` (`EDIT` mode) | Reorder lanes vertically with **`j`/`k`** |
| `Enter` *(or `Shift+Enter`)* | Launch selected node as a live override on the next quantization boundary (`Shift+Enter` immediate `at now`) |
| `A` | Audition node |
| `a` / `r` | Add launchable node to lane / edit launch `PhaseMode` & offset |
| `x` / `X` | Release lane override back to the arrangement / drop node from lane launch slots |
| `m` / `s` | Toggle lane mute / solo (queued on the launch boundary while playing) |
| `zz` | Toggle full-screen Launchpad Matrix |

### Jam Mode (`gj` / `Ctrl+Shift+j`) & the Universal `Alt` Live Layer
Press **`gj`** or **`Ctrl+Shift+j`** to toggle **Jam Mode**—framed by a glowing electric **violet** deck border and floating performance HUD (`Esc` or `Ctrl+Shift+j` leaves Jam and releases held notes).

![Afterglow Jam Mode HUD with keyboard layout and Bank Launchpad](../screenshots/09-jam-perform.png)

- **`1–0` (number row):** Jump to Sections 1–10 in the current bank (looping the section automatically if loop is enabled!). Repeated sections cycle to their next instance from the playhead.
- **`q w e r t y u i o p` (lane row):** Open a **Lane Layer** for Lanes 1–10:
  - Press **`1–9`** to launch that lane's launchable node slot (re-launching the active node restarts it).
  - Press the **same lane key again** to toggle the lane override on/off.
  - Press **`Alt+x`** to release, **`Alt+c`** to keep, or any other key to close the layer and act immediately.
- **`z s x d c v g b h n j m ,` (bottom two rows):** 13-key chromatic piano playing the focused lane's instrument (`Shift` accents to `1.0` velocity; **`<`/`>`** shifts octave `0..8`).
- **`Tab` / `Shift-Tab`:** Page between 10-lane / 10-section banks when a project has more than 10 lanes or sections.
- **`Space`** play/pause · **`\`** toggle loop · **`Backspace`** cancel last queued launch/jump · **`Enter`** fire staged scene · **`:` / `Ctrl+Shift+p`** Action Palette or **`?`** Help without leaving Jam.

**Universal `Alt` Live Layer:** `Alt` is dedicated exclusively to live performance across *every* mode (including `NORMAL`, `EDIT`, `INSERT`, forms, and overlays)—Jam is simply this layer locked on:

| Chord | Action |
|---|---|
| `Alt+1`..`Alt+0` | Jump to Section 1–10 |
| `Alt+q`..`Alt+p` | Open Lane 1–10 layer (`1–9` launch, repeat key toggle) |
| `Alt+m` / `Alt+s` | Mute / solo focused lane (or selected channel in Mixer) |
| `Alt+M` / `Alt+S` | Unmute all lanes / clear all lane solos |
| `Alt+x` / `Alt+X` | Release focused lane override / release **all** overrides |
| `Alt+c` / `Alt+C` | **Commit / Keep** focused lane override (or Take selection) / **Keep all** active overrides |
| `Alt+Enter` | Start staging / open finish prompt / fire staged changes |

---

## 3. Quantization Boundaries, Late Tolerance & Live Staging

### Boundaries & Live Timing
Every launch, release, section jump, and lane mute/solo lands cleanly on your chosen **launch boundary** (resolved through `BarMap`, so `beat`, `bar`, and `N bars` respect compound `/8` beats and variable-meter section downbeats):
- Standard grid: **`now`**, **`beat`**, **`bar`**, **`N bars`** (`2 bars`, `4 bars`, `8 bars`, …)
- Polymetric cycle: **`cycle NODE`** — waits for a specific node (even a 5-step or 40-step cycle!) to finish its pass cleanly.

Configure boundaries with **`tq`** (cycle choices), **`tQ`** (pick any project node for `Cycle`), **`tE`** (toggle whether edits during playback land `Now` or follow the launch boundary), inside **Song Properties (`gP`)** or **Settings (`g,`)**, or via typed `Action::SetTiming` (`launch`, `edits`, `late_tolerance_steps`), `Action::Launch`, `Action::Release`, `Action::ReleaseAll`, and `Action::CancelPending`.

**Late tolerance (`gP` → *Late Tolerance*):** If you hit a launch key a sixteenth-note *after* a downbeat, Cadence snaps it gracefully within the `0..4`-step tolerance window so your groove never misses an entire 4-bar cycle over a few milliseconds of human timing.

### Live Staging (`S` or `Alt+Enter`)
Need to launch three new nodes, mute the kick, and jump to the Chorus **all on the exact same downbeat**?
1. Press **`S`** (or **`Alt+Enter`**, or `Action::Stage`) to enter **Staging**.
2. Queue any combination of lane launches, releases, mutes, solos, and a section jump—nothing fires yet (`u` unstages the last gesture).
3. Press **`S`** again (or **`Alt+Enter`** → `Enter`/`S`, or `Action::FinishStaging`) to fire every staged change **atomically on one boundary** (`Esc` or `x` discards).

---

## 4. Growing Keep, Atomic Keep, Live Values & `'` *"From Here"*

When a jam clicks, turn it straight into permanent arrangement structure without stopping playback:

- **Growing Keep (`Alt+c`):** Keeps the focused lane's active override. In Song mode, Cadence writes a placement starting where the override landed (splitting cleanly into `‡` instance overrides inside sections) and **grows it bar-by-bar with the playhead as a single coalesced undo entry** until you release the lane or stop playback (inside a loop region, it commits across the loop span).
- **Atomic Keep (`Alt+C` or `Action::KeepOverride`):** Writes *every* currently active lane override into the arrangement in **one undoable transaction**.
- **Keep Live Values (Palette `:` or `Action::KeepLiveValue` / `KeepAllLiveValues`):** Commit ridden parameter overrides back into the score either as held breakpoints at the current step (`flatten: false`) or flattened straight to written constants (`flatten: true`)—see [Chapter 5](05-macros-and-modulation.md#3-live-values--keeping-what-you-ride).
- **`'` (*"From here"* scoped fork):** Arm `'` right before making a node edit during a set—your edit forks the node and dependent chain from the next quantized bar onward, leaving everything earlier in the song completely untouched.

---

## 5. Explicit Take Arming (`tr`) & Crash-Safe Take Deck (`gt` / `Ctrl+t`)

Take recording is **explicitly armed** by default (**OFF** on launch) so everyday playback never fills session storage with throwaway takes. Press **`tr`** (or run **Arm Take Recording** in the Action Palette `:` / `Action::SetTakeArmed`) whenever you are ready to capture a performance—the top Chrome bar displays an amber **`TAKE ARM`** pill while stopped and switches to a glowing red **`● REC TAKE (N)`** pill (or **`● TAKE CAPPED`** if the in-memory cap is reached) as playback streams every landed launch, section jump, flag change, live value ride, and edit safely off-thread to `<session_dir>/takes/` as compact `.take.jsonl`.

> **Prefer always-on capture?** Open **Settings (`g,`)** and turn on **`Auto-Record Takes`** (`UserConfig::auto_record_takes = true`) to auto-arm take recording whenever you press `Space` (see [Chapter 6](06-devices-audio-and-midi.md)).

Press **`gt`** (`Ctrl+t`) to open the **Take Deck** below Arrange (or `zz` to zoom full-screen):

![Fivefold Live Take Deck showing recorded lane overrides and Visual range marking across bars 14–17](../screenshots/15-take-deck.png)

| Keys in `gt` | Action |
|---|---|
| `tr` | Arm or disarm Take recording (`Action::ToggleTakeArmed` / `SetTakeArmed`) |
| `h`/`l` · `0`/`$`/`G` | Scrub across recorded bars |
| **`v`** (then `h`/`l` · `v`) · `x` / `Esc` | **Visual range mark:** anchor start bar, extend with `h`/`l`, press `v` again to lock range · `x` / `Esc` clears marks |
| `Enter` or `Alt+c` | Keep the marked bar range into your arrangement (`Action::KeepRange`, auto-forking any nodes edited mid-take and splitting cleanly across section boundaries!) |
| `Ctrl+s` / `Ctrl+Shift+s` | Save a permanent portable `.take.jsonl` into your project's `takes/` folder (`Action::SaveTake`) |
| **`X`** | Discard the active unsaved take (`Action::DiscardTake`, confirmation-guarded via `Mode::Confirm` when events exist) |
| `o` (or **File Hub `gf`**) | Reload any saved `.take.jsonl` into the Take Deck (`Action::LoadTake`) to inspect, keep, or export |

### Deterministic Offline Take Rendering
Because a Take stores exact musical transitions and live parameter rides rather than raw audio, you can replay and render any saved `.take.jsonl` offline with sample-accurate determinism:

```sh
cargo run --release -- \
  --project examples/fivefold-live/project.json \
  --take examples/fivefold-live/takes/set.take.jsonl \
  --take-tail-bars 2 \
  --render fivefold-set.wav
```

Explore [**Fivefold Live**](https://github.com/cadencefm/cadence/blob/main/examples/fivefold-live/README.md) (`examples/fivefold-live/perform.keys.jsonl`) for a complete scripted performance set and replayable take.

---

> **Next:** Automate builds, render WAVs & stems, import ReBirth `.rbs` songs, bake factory kits, and control a running GUI session over `--ctl` & `cadence mcp` in [Chapter 8 · CLI, Headless Rendering, Formats & Remote Control (`--ctl`)](08-cli-scripting-and-live-ctl.md).
