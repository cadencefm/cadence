# The rebuild: where it stands and what comes next

Temporary. This file is deleted when the editor runs again and nothing in it is still true. [`ARCHITECTURE.md`](ARCHITECTURE.md) and [`AGENTS.md`](AGENTS.md) are the lasting instructions; this says what is built and in what order the rest is.

## Where it stands

Cadence is being rebuilt on a scaffold: every crate of the [target workspace](ARCHITECTURE.md#the-workspace) exists, compiles, and has its public shape and documentation. The editor does not run yet.

- **Built and tested:** `dsp`, `id`, `notation`, `music`, `sound`, `audio-codec`, `model`, `eval`, `engine` as far as playing a score and rendering a stretch of one without a device, and `formats` as far as the project file. They are sound but not finished: [`baseline/closing-pass.md`](baseline/closing-pass.md) lists what is known to be improvable in each.
- **Shaped, with the parts that are not built marked:** `playback` (the link), `session`, `view`, `workspace`, `scene`, `wire`, `store`, `gpu`, `audio-io`, `rbs`, the rest of `formats`, and the program in `src/`. In these, the document with its history and trials, the layout engine, the chain of responders, the command table and the driver's loop are real and tested. The rest is `todo!()`.
- **What is unbuilt** is whatever this prints, and nothing else keeps that list:

  ```bash
  cargo clippy --workspace --message-format short 2>&1 | grep 'todo'
  ```

- **For reference, not for porting:** the editor as released is whole and passing at commit `191bc75b`. Read it to learn what a feature did. Judge that on its merits, then build the feature in its place in the scaffold.
- **What the editor could do** is listed in [`baseline/reference/inventory.md`](baseline/reference/inventory.md): every command, lens, overlay, module, effect, transform and protocol request. A set leaves that file when a type in the workspace carries it.

## Order of work

1. **The sound path, end to end and thin.** In this order:
   - the engine's player and its offline render, which are built and have been compared with the released editor's renders of the nine examples by `baseline/tools/render_now` ([`baseline/README.md`](baseline/README.md));
   - `formats` and `store`, and the content rewritten once. The project's file is built and `store` keeps projects in it: [`crates/formats/src/lib.rs`](crates/formats/src/lib.rs) says how any format is written, and a new one follows it. A load that fails says where in the file and why (`cadence_model::store::Fault`). The groove bank's file is built too, and `store` opens a song with the bank and the samples it names, saying what of them it did not read (`cadence_model::store::SongStore`). Still to build are the files `presets/` holds, a take and the user's settings; each gets its module in `formats`, its storage interface beside the value it stores, and its implementation in `store`, when its value is settled;
   - the program rendering a song to a file, which is built: `cadence render <song> <wav>` reads through `store`, compiles the whole song with `eval` and plays it with the engine's offline render, with no session. Still to build on it, each asked for on the command line: each rack alone, a take, a kit's voices, and what rings on after the song's end. A render is held whole before it is written, so one longer than a sample's file may be, about eleven minutes in stereo at 48 kHz, is refused; it is to be written as it is made. Why a render failed is printed as the typed reason stands, until the workspace words what `store` refuses. The folder the editor's own presets and kits are in is named on the command line (`--data`); finding it beside the program comes with packaging;
   - the content rewritten once in the formats, and the baseline tools reading it through `formats`;
   - the session compiling when its song changes, and the `playback` link carrying the score to an engine on a device. This is the live path, and the render does not wait for it. Samples are decoded where a song is opened; decoding them off the loop comes with it.

   A render differs from the released editor's in five ways, each on purpose, and in the nine examples in no other. It holds every frame that starts before its stretch ends, where the released editor rounded the length down, so it can be one frame longer. An offline render leaves out the time the mixing gives everything out late by; the released editor did not, so a render lines up with its reference only once that much is taken off the front. A note takes its clock from the frame it starts on, where the released engine counted one frame further, so an oscillator that runs free of its notes is one frame behind its reference; rendered with that count changed, which is not kept, each example is its reference to within what a 16-bit file rounds off. A modulator's noise is seeded from its rack and itself, which is not the seed the released editor used, so a sample-and-hold modulator differs from its reference; none of the examples has one. The program's render is what the engine played and no more, where the released editor faded the last five milliseconds of a file out; `render_now` still fades, to compare like with like. The mixer hands each kernel settings that can only hold what is in range, which settles the two `cadence-dsp` lines of the closing pass about kernels re-checking what they are given and bare units.
2. **The closing pass travels with it.** Before building on a crate, take the lines of [`baseline/closing-pass.md`](baseline/closing-pass.md) that change an interface the new code will use; take the rest when their code is next opened. The list was carried over from before the old code left, so check a line against the code before acting on it and delete it if it no longer holds.
3. **The screen path, end to end and thin.** The Score lens drawn by `scene` painters, put in an image by `gpu`, with the program's window and the control protocol's text. The layout vocabulary gains what lenses need beyond rows, columns and tiles: dock, grid, scroll, layers for overlays, bounds on a filling node and a minimum size for anything pointed at. Scroll reports what it has room for, which takes the place of the frame's per-lens measurements. Checked by driving the editor and looking.
4. **Widen.** Each lens, overlay and command in the inventory, built through the layout engine and the shared widgets from the start; then devices, MIDI, recording and takes. A song being edited is locked against a second editor, by `store`, which does not do it yet; saving does not ask whether the file changed on the disk since it was opened. What is muted and soloed by hand is kept with a song when it is saved, as most DAWs keep it, though it is no part of the song's history; the project's file does not hold it yet. Playing live asks of the engine what a render does not. The player takes what is done by hand: keys held and let go, sounds tried out, a zone watched; with that, the voices and the step clock stop being public, as the mixing already has, and the player is what the engine offers. It takes up a new score at a step. And two things of the mixing. It takes up a new sound without losing what still rings: an effect that stays keeps its kernel, a kernel is made off the audio thread only for an effect the mixing lacks, and what is replaced is dropped off it; mute and solo then fade where they now gate. And it reports the level of every strip, for the Mixer and Output lenses.
5. **After the sound path is whole:** plain audio as a kind of material, and one family each of processor and modulator. One trait then says what anything with parameters offers: its table, a parameter's value, and setting one. Today `cadence_notation::spec::Param` names the table's side only, and the owners keep to two shapes by convention: those that have every parameter of their table, and those that have the parameters of their kind. One type then holds a processor's settings with the kernel that runs them, so that the engine's insert no longer matches a kernel against settings that could be of another kind, and `cadence-dsp`'s contract tests no longer list the kernels a second time.

## Content waiting on the formats

`examples/`, `presets/`, `factory-sources/` and `factory-samples/` hold projects, presets and kits in the file format of the released editor. Nothing in the workspace reads them yet. When `formats` is built they are rewritten once into its format, by a throwaway script that is not committed to the crates, or rebuilt by hand. The example generators are rewritten against `cadence-model` at the same time. The tuned kits and the 303 presets should come through sounding as they did; if one does not, it is retuned by ear, and no code is bent to keep it.

The README files beside that content, [`README.md`](README.md), [`CONTRIBUTING.md`](CONTRIBUTING.md), the [guide](docs/guide/README.md) and the [specifications](docs/spec/) describe the released editor's commands and structure. Each is revised when the part it describes is built.

## Audio as material: what was decided

A fourth kind of material beside notes, rhythm and values. Not built.

- A transform is defined once against what it needs of its input: time, separate occurrences, a pitch, a level, notes, or a curve. A kind offers some of those. Whether a transform applies is read from that one table, so audio is a second thing with a pitch and a level, not a second copy of every transform.
- Shift, reverse, time-scale, every and concat need only time and apply to audio. Chance needs occurrences, transpose a pitch, dynamics a level: all apply. Stack, mask, swing, ratchet, shape, control, follow, arp and range-fold need notes and do not, for now.
- An audio node states its length in steps, and whether it is stretched to fit, played faster or slower, or played at its own speed, as a property of the node.
- Audio joins audio and nothing else.
- A worked and tested sketch of the typing is at `27c568e5:sketch/crates/model/src/material.rs`.

## Questions for the owner

None of these blocks the work. Each has a default in force. They are asked when the part they concern is reached. Where no other reason decides, the default follows what most DAWs do.

1. **Solo and mute.** Settled: muting a bus does not mute what outputs into it, so those racks still sound in what they send to, as in most DAWs. Default for the rest: soloing a rack solos what outputs into it; two solos add; a muted rack that is soloed is silent; a rack nothing soloed reaches is silent, tail included. A zone inside an instrument answers differently today: muted and soloed, it plays alone. Should the two levels agree, and is a zone's mute part of the song where a rack's is live?
2. **What waits for a boundary.** Default: tempo, meter, key, macro and modulation changes may wait for a boundary like any other edit, and a lane with a launch pending is silent until it lands. Each used to be heard at once, and what was written used to play up to the launch.
3. **Launching with no timeline.** Default: a launch is read on the transport's clock, in whatever section the arrangement has there.
4. **Macros and pins.** Default: one macro turns a target; a section or an instance pins parameters, not sample markers; a duck's depth and recovery cannot be driven.
5. **Scale degrees.** Default: degrees count from one, and the coarse pitch nudge moves seven degrees whatever the scale.
6. **Chance.** Default: a note left to chance is drawn by its index in its step, so writing an earlier note re-rolls the later ones.
7. **Trying a sound out.** Default: something tried out is played at 0.85 of how hard it was struck and a held key at 0.90, and a note played by hand glides in four milliseconds to where a lane has its rack.
8. **A new song.** Default: D natural minor, sixteen bars, 128 BPM.
9. **What a take records of a trial,** so a recorded ride of a fader is not flattened to a jump. Open, with the session.
10. **A cue output.** Open, after the sound path.
11. **A strip for a zone,** so one drum of a kit can be sent to a reverb alone. Open, with processors and modulators.
12. **Ratchet on audio, and whether an instrument and played audio mix before a rack's inserts.** Open, with audio as material.
13. **Awkward in use and not yet changed:** "pin" means three things; there are three recording switches with three ways in; saving inside the groove browser discards the preview being heard; leaving the preset browser takes three presses of `Esc`; "More Lenses" holds two things that are not lenses; opening a song replaces the tile layout.
14. **Described in the specifications and never built:** Standard MIDI File import and export; timed audio regions, comping and slip edits; retrospective MIDI capture; exposed controls on a material output; Original/Trial comparison as distinct from Compare; a Diagnostics overlay. Default: room is left and nothing is designed around them.
