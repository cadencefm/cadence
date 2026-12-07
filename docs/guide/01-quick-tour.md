# Chapter 1 · Quick Tour: First 10 Minutes

> [Guide Home](README.md) · **Chapter 1** · Next: [Nodes, Chains & Arrangement Space](02-patterns-and-algebra.md)

This chapter gets you listening, navigating decks, switching themes, controlling transport, and building your first living 3-lane groove from scratch—in under ten minutes.

---

## 1. Launch a Showcase Project

Start Cadence with the built-in **Afterglow** demo or open any showcase directly:

```sh
# Built-in demo (Afterglow)
cargo run --release

# Or open an explicit showcase project
cargo run --release -- --project examples/shared-ground/project.json
cargo run --release -- --project examples/iron-circuit/project.json
```

Press **`Space`** to start playback and **`Space`** again to pause. Press **`Home`** (or **`ts`**) to stop and return to bar 1.

![Cadence 6-Column Causal Starfield, West Score Column, Arrangement Ribbon, and 3 Corner Moons](../screenshots/01b-starfield-fit.png)

### Discover Everything Without Leaving the App
- Press **`:`** or **`Ctrl+Shift+p`** anywhere to open the **Fuzzy Action Palette**—search any deck, layout, workflow, FX, theme, section, node, lane, macro, or instrument by name (`↑`/`↓`/`Tab` select, `Enter` run, `Esc` close).
- Press **`?`** (or **`Ctrl+Shift+/`**) anywhere to open the **tabbed, searchable Help reference** (`H`/`L`, `h`/`l`, or `Tab`/`Shift-Tab` switch tabs across *All*, *Navigate*, *Compose*, *Node Algebra*, *Sound & FX*, *Live & Jam*, and *Files & CLI*; press **`/`** to filter as you type, `Enter` to lock the filter for `j`/`k` scrolling, and `Esc` to clear the filter then close).
- Open the Action Palette (`:` / `Ctrl+Shift+p`) and run **Interactive Tutorial** to walk through the built-in guided tour (`j`/`k` picks a lesson, `Enter` opens its action in the Palette).
- Press **`gP`** (or **`Ctrl+Shift+i`**) to open **Song Properties**—edit song Title, Tempo (BPM), **Time Signature**, Key Root, Scale (all **13** named scales), the Song Harmony and Feel every lane inherits, Length (Bars), End Rule, and Live Timing on the normal `u` undo stack.
- Press **`g,`** (or **`Ctrl+,`**) to configure **Global Settings**—focus **GPU Theme** with `j`/`k`, press **`e`** to enter Edit mode and switch instantly between **Cadence Dark**, **Midnight Neon**, and **Studio Light** with **`h`/`l`**, press **`Esc`** to return to browse, and press **`Ctrl+s`** to save (see [Chapter 6 · Audio Devices, Recording & Hardware MIDI](06-devices-audio-and-midi.md#4-global-settings--gpu-themes-g--ctrl) for all settings and themes).

![Fuzzy Action Palette filtering actions and nodes over the Starfield](../screenshots/12-sheet-palette.png)

![Master Soundstage Lens rendered in the Studio Light GPU theme](../screenshots/13-studio-light.png)

---

## 2. The Unified Modal Keyboard Grammar

Every deck and modal in Cadence follows one consistent keyboard grammar—zero accidental edits while browsing, zero `Alt` chords required for parameter sculpting, and one home-row **`EDIT` mode** everywhere:

| Mode | Trigger | What It Does |
|---|---|---|
| **`NORMAL`** *(default)* | `Esc` from any mode | Pure spatial navigation (**`h j k l`** + Arrows, **`H J K L`** tabs/sections/pages, **`{`/`}`** bars in Pattern, **`w`/`b`** groups/events/breakpoints/cables) plus explicit structural verbs (`Enter`, `a`, `d`, `b`, `r`, `x`/`X`, `&`/`gl`, `m`/`s`, `A`, `P`, `B`). **Never mutates parameters while browsing.** |
| **`EDIT`** | **`e`** *(on any editable deck)* · **`Esc`** → `NORMAL` | Home-row sculpting with zero modifiers: **`h`/`l`** fine (**`H`/`L`** coarse) adjusts knobs, faders, transform parameters, cable amounts, and gates; **`j`/`k`** switches rows or nudges pitches/curve values (**`J`/`K`** reorders `CHAIN` stages, inserts, pins, zones, bindings, or shifts octaves); **`b`** bypasses inserts/transforms; **`Backspace`** resets to default (or releases a live value); **`Enter`** opens exact **Value Entry** (`ValueInput`). Key-repeat coalesces into a single `u` undo entry. |
| **`INSERT`** *(Step Insert)* | **`i`** *(on editable `Notes`)* · **`Esc`** → `NORMAL` | Piano-keyboard step entry (`1–8` scale degrees, `z–,` 13-key chromatic notes, `Shift` accent, `<`/`>` octave, `.` rest) preserving sibling voices on existing chords. |
| **`JAM`** | **`gj`** or **`Ctrl+Shift+j`** *(toggles on/off)* | Live-performance keyboard: `1–0` sections, `q–p` lane layers (`1–9` launchable slots), `z–,` 13-key piano, `<`/`>` octave, **`Tab`/`Shift-Tab`** bank paging when >10 lanes/sections. |
| **Universal `Alt` Live Layer** | Active in **every** mode (incl. `EDIT` & `INSERT`) | Dedicated exclusively to performance: `Alt+1–0` sections, `Alt+q–p` lane layers, `Alt+m/M` mute, `Alt+s/S` solo, `Alt+x/X` release, `Alt+c/C` keep, `Alt+Enter` staging. |

### Universal `/` Search & `&` / `gl` Links
- Across the **Bank**, **Sample Browser (`B`/`gS`)**, **Preset Browser (`P`)**, **Groove Browser (`P` on Filter)**, **File Hub (`gf`)**, **Pickers**, and **Help (`?`)**, pressing **`/`** enters instant search (`↑`/`↓` step matches, `Ctrl+u` clears, `Enter` locks the filter for `j`/`k` navigation, `Esc` clears then closes).
- On any modulatable control row across **Instrument**, **Effect**, **Channel**, **Mixer**, **Placement/Lane**, **Macros**, or a **`Values`** node, press **`&`** (or **`gl`**) to open the **Links** menu—binding Project Macros (`M1–M8`), attaching or editing Global Modulations, or jumping straight to downstream consumers.

---

## 3. Navigate Decks & Layouts

Cadence organizes everything into **decks**. Pinned decks stay anchored (wide decks across the top, tall decks docked on the right), while your **working deck** opens below Arrange and automatically follows your selection until you pin it (`zp`).

### Jump to Any Deck (`g` prefix or `Ctrl+<key>`)

| `g` Prefix | Direct `Ctrl` | Destination |
|---|---|---|
| `ga` / `gp` / `gb` / `gm` | `Ctrl+a` / `Ctrl+p` / `Ctrl+b` / `Ctrl+m` | **Arrange** · **Pattern** · **Bank Launchpad** · **Mixer** |
| `gw` | — | **Sample / Waveform Slicer** *(also `W` from Rack)* |
| `gi` / `gk` / `gt` / `gG` | `Ctrl+i` / `Ctrl+k` / `Ctrl+t` / `Ctrl+g` | **Instrument Rack** · **Project Macros** · **Take Deck** · **Signal / Comp Graph** |
| `gd` / `go` | `Ctrl+d` / `Ctrl+o` | **Devices (`Audio \| MIDI`)** · Toggle 32-bit float **Output** monitor |
| `gj` / `gf` / `gP` / `g,` / `gS` (`B`) | `Ctrl+Shift+j/f/i/,/b` | **Jam** · **File Hub** · **Song Properties** · **Settings** · **Sample Browser** |
| `gl` (`&`) / `gs` / `gg` / `ge` | — | **Links** menu · follow upstream **Source** node · jump to start / end of focused deck |

### Arrange Your Workspace (`z` prefix / `Ctrl+w`)

| Keys | Effect |
|---|---|
| `z1` | **Compose** preset (Arrange + Pattern) |
| `z2` | **Perform** preset (Arrange + Bank Launchpad + Output) |
| `z3` | **Sound Design** preset (Pattern + Instrument + Output) |
| `z4` | **Mix** preset (Arrange + Mixer + Output) |
| `zz` | Zoom the focused deck full-screen (press `zz` again to restore) |
| `zp` · `zx` · `zo` | **Pin/unpin** working deck · **Close** focused deck · **Only** (close others) |
| `zh` `zj` `zk` `zl` | Move focus directionally between visible decks |
| `z=` `z-` `z0` *(or `Ctrl+=`/`-`/`0`)* | Zoom Arrange, Pattern, or Sample timeline horizontally / reset to 100% |
| `Tab` · `Enter` · `Esc` | Cycle visible decks · open/launch/enter exact value · unwind trail (`Backspace` also steps back) |

---

## 4. Transport, Loops, Recording & Timing (`t` prefix)

| Keys | What It Does |
|---|---|
| `Space` | Play / pause transport |
| `Home` or `ts` | Stop and rewind to bar 1 |
| `\` | Toggle the loop: the remembered region, otherwise the section under the Arrange cursor, otherwise the bar under it |
| `tl` | Loop the section under the Arrange cursor (or set explicit `[`/`]` loop brackets in Arrange) |
| `tx` | Clear remembered loop brackets and return to linear song playback |
| `tf` | Toggle viewport follow (auto-pauses when you scroll manually; `tf` resumes) |
| `tc` / `tp` / `tg` | Cue transport to Arrange cursor (paused / playing) or jump to an exact bar (`tg`) |
| `ta` / `tA` / `ti` | **Toggle 24-bit WAV audio recording (`ta`)** · open **Record Audio** dialog (`tA`) · cycle input monitor `Off\|Auto\|On` (`ti`) |
| `tr` | **Arm / disarm Take recording** (default **OFF**; Chrome shows `TAKE ARM` / `● REC TAKE`; enable `Auto-Record Takes` in `g,` for always-on capture) |
| `tR` | Restart the current loop from its start boundary |
| `te` | Cycle what happens at the end of the song (`Loop` / `Stop` / `Continue`) |
| `tq` / `tQ` | Cycle launch quantization boundary / pick a `Cycle <NODE>` boundary |
| `tE` | Toggle whether edits during playback land immediately or wait for the launch boundary |
| `tb` / `tC` | Resample focused lane, node, bar range, or Rack zone to WAV (`tb`) · clear all clipped meters (`tC`) |

### Song & Section Time Signatures (`gP` & `BarMap`)
- **Song default (`gP` / `Ctrl+Shift+i`):** Select the **`Time Signature`** row—press **`e`** then **`h`/`l`** to cycle 14 common presets (`2/4` through `11/16`, `H`/`L` steps by 3, `Backspace` resets to `4/4`), or press **`Enter`** to type any exact `N/D` meter (denominator `2, 4, 8, 16`, up to `64` steps/bar). Also available in the Action Palette (`:` → **`Set Song Time Signature`**) and via `Action::SetTimeSignature`.
- **Automatic bar expansion:** Switching to a shorter meter (for example `4/4` → `3/4` or `7/8`) automatically expands `Length (Bars)` in the same atomic undo transaction whenever needed so existing placements and sections are never clipped.
- **Per-section & per-instance overrides:** Sections and instances can override the meter via `ConductorSlots` (in Section create/edit forms `n → t` / `r`, the `<Section> Meter` row in Placement/Lane Detail, or `Action::SetSectionTimeSignature` / `SetInstanceConductor`). Cadence builds one authoritative `BarMap` across the timeline: top Chrome displays the active meter and `BBB.B.S` readout at the playhead, Arrange draws proportional variable-width bars with meter-change pills (e.g., `7/8`, `6/8`) at every transition, and compound `/8` meters (`6/8`, `9/8`, `12/8`) group beats in dotted quarters (see [Chapter 2 · Per-Section Time Signatures & `BarMap`](02-patterns-and-algebra.md#per-section-time-signatures--barmap)).

---

## 5. Build a Living 3-Lane Groove from `--empty`

Every musical object in Cadence is created through **cancellable modal forms (`n` / `Ctrl+Shift+n`)**—which validate and commit once with zero partial state—or through the **Fuzzy Action Palette (`:` / `Ctrl+Shift+p`)**. For headless or scripted authoring, the same operations are exposed as typed JSON `Action`s (see [Chapter 8](08-cli-scripting-and-live-ctl.md)).

Launch an empty workspace:

```sh
cargo run --release -- --empty
```

Press **`Space`** whenever you want to hear your groove come alive as you build it, and press **`gP`** anytime to set your song's title, tempo, time signature, key, scale, song harmony, and song feel.

### Step 1 · Create Independent Material (Motif + Harmony + Follow Transform)

We will build a 5-step melodic motif, a 4-bar (64-step) harmonic degree curve, and a retained **`Follow`** transform that shifts the motif through the harmony without copying a single note.

| Step | Modal Form Workflow |
|---|---|
| 1a. Five-step motif | Press **`n`** → **`n`** (*Notes*), name `Motif`, length `5`, `Enter`. Press **`i`** (*Step Insert*) and type `1 3 5 8 7` (or press **`e`** to sculpt pitch, gate, velocity, probability, and retrigger), then `Esc`. |
| 1b. 64-step harmony | Press **`n`** → **`d`** (*Degrees*), name `Harmony`, period `64`, `Enter`. Navigate to offsets `0`, `24`, `32`, `56`, and press **`Enter`** for exact **Value Entry** (`0`, `-2`, `2`, `-1`)—or press **`e`** and nudge directly with `j`/`k` (`Esc` to exit Edit). |
| 1c. Retained `Follow` transform | Inside the Pattern deck press **`d`** (or **`n`** → **`a`** *Derive node*), choose **`Follow`**, name `Moving`, pick `Motif` + `Harmony`. *(Alternatively, set `Harmony` once in Song Properties `gP` so every melodic lane follows it by conductor context!)* |

### Step 2 · Create Instruments, Lanes & Placements

A **Lane** directly owns its **Instrument**, its **VoiceSlots** (`transpose`, `dynamics`, optional local `feel`), its arranged **Placements**, and its live **Launch slots**—no separate binding object needed.

| Step | Modal Form Workflow |
|---|---|
| 2a. Lead synth Rack | **`n`** → **`i`** (*Instrument*), name `Lead`, choose **`pulse-lead`** (or **Init Synth**; creates its `Lead` Audio channel automatically; press `gi` then **`P`** anytime to preview presets across all 6 categories!). |
| 2b. Create lane owning `Lead` | **`n`** → **`l`** (*Lane*), name `LeadLane`, pick instrument `Lead`. |
| 2c. Place on timeline | **`n`** → **`o`** (*Placement*), node `Moving`, lane `LeadLane`, bar `1`, length `8` bars, phase `Song`. |
| 2d. Quick 1-step bass lane | **`n`** → **`p`** (*Placed lane*) creates a `Notes` node + Instrument + Lane + Placement in one atomic form! |
| 2e. Add drums (`TR-808` Rack kit) | **`n`** → **`i`** → `Drums` → **`tr-808`** (or **`tr-808-synth`** synthesized kit), then **`n`** → **`p`** (*Placed lane*) targeting the existing `Drums` instrument for `Kick`, and repeat **`n`** → **`p`** targeting `Drums` again for `Hats`! |
| 2f. Add to Bank launchpad | Open **`gb`** (Bank Launchpad) to launch nodes on any lane during playback (`a` adds a launchable node slot to the focused lane). |

**Lanes can share an instrument.** Each lane is one line of music, and an instrument plays every lane that names it. A drum kit can have a lane each for kick, hats, and clap, so each can be muted, launched, swung, sidechained, and edited on its own; two lanes on one mono synth interleave through its single voice. When two lanes hit an instrument at the same instant, it hears them in lane order, top to bottom. Arrange joins adjacent lanes sharing an instrument with a left-edge bracket—press **`f`** in Arrange to fold or unfold them into a single compact row.

### Step 3 · Watch Relationships Update Together

1. Press **`Space`** to hear the 5-step motif shift across the 64-step harmony above your bass and 808 beat.
2. Open `Harmony` via **`:`** / **`Ctrl+Shift+p`** → `Open Node: Harmony` (or press **`gp`** and follow `gs` from `Moving`).
3. Move to step 33 (offset `32`) with `h`/`l` or `w`/`b`, press **`Enter`**, type `4`, and confirm (or press **`e`** to nudge with `j`/`k` and `Esc` to exit Edit). Every bar of `Moving` updates instantaneously while `Motif` stays untouched.
4. Press **`I`** inside the Pattern deck (or run **Inspect Node** from the Action Palette `:`) to view `Moving`'s dependency tree and live pointer counts.
5. Save your song with **`Ctrl+s`** (or **`gf`** / **`Ctrl+Shift+s`** → *Save & Bundle*). Undo any step anytime with **`u`** (`Ctrl+z`) and redo with **`U`** (`Ctrl+Shift+z` / `Ctrl+r`).

---

> **Next:** Learn the complete arrangement-space model—unnamed inline chains vs. named Bank nodes, all 18 transforms, `Variation`, `ConductorSlots`, `VoiceSlots`, and `ContextMode`—in [Chapter 2 · Nodes, Chains & Arrangement Space](02-patterns-and-algebra.md).
