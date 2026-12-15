# Cadence Architecture

Cadence is a keyboard-driven live music workstation. This document says what it is for, how the workspace is divided, and the rules that division exists to enforce. Each crate's own documentation says how to work inside it; build it with `cargo doc --workspace --no-deps`.

## Musical intent

Cadence lets a musician develop one idea into a family of related parts, play variations against the song and decide what to keep. A musician can draw notes on an empty lane without first building a graph. That phrase can later supply a pad, an arpeggio and an answering voice without losing its identity.

The Score is the stable time axis. The Material lens explains how an event was composed. The Rack lens and the Mixer explain how it sounds. Orbit compares cycles. The Graph shows project-wide relationships. Each is a projection of the same music, independently pinnable beside the others. No layout, graph position or open editor determines musical ownership.

Four questions evaluate a workflow across pointer, keyboard, controller and remote operation.

1. **What am I hearing here?** Identify the exact visit, lane, item, clock and destination, including the cause of a rest.
2. **What else would change?** Resolve affected uses and controls before committing. Let the musician compare a trial against the original in the same passage.
3. **Can I get there and back?** Follow a cause or destination and restore the initiating lens, musical position and view. Keep pinned comparisons intact.
4. **Can I keep what I played?** Preserve the heard timing and editable relationships. Identify any part the chosen edit cannot reproduce before writing it.

The editor is used while it plays and records. Editing during playback is the normal case, and nothing in the design may treat it as an exception.

## The workspace

The dependency graph is the architecture. A crate can name only what its manifest lists, so a rule about who may reach what is a line in a `Cargo.toml` and a broken rule does not compile. A manifest lists what its crate uses today; this table says which of the workspace's crates its `[dependencies]` may ever list. A crate's tests have to make the values they hand over, so its `[dev-dependencies]` may also list a workspace crate that one of its `[dependencies]` lists among its own, and `cadence-testkit` unless the test kit depends on it. They may list no other workspace crate.

| Crate | Holds | May depend on |
|---|---|---|
| `cadence-dsp` | Signal processing as pure functions and kernels, and tempo as a checked value | nothing |
| `cadence-id` | Identities of the things a song is made of | nothing |
| `cadence-notation` | Names, choices, units, and the one specification of a parameter | `dsp` |
| `cadence-music` | Pitch, time, scales, notes | `notation`, `dsp` |
| `cadence-sound` | Racks, instruments, strips, effects, the mixer and their parameters | `id`, `notation`, `dsp` |
| `cadence-audio-codec` | Audio files as samples and back | `sound`, `notation`, `dsp` |
| `cadence-model` | The authored project: material, arrangement, song, macros, and the one way to change them | `sound`, `music`, `notation`, `id`, `dsp` |
| `cadence-playback` | The contract between deciding what plays and playing it: the compiled score and the link | `sound`, `music`, `notation`, `id`, `dsp` |
| `cadence-eval` | The project compiled to a score | `model`, `playback` and what they depend on |
| `cadence-engine` | What plays a score: voices, mixing, offline render | `playback`, `sound`, `notation`, `id`, `dsp` |
| `cadence-audio-io` | Audio and MIDI devices | `engine`, `playback`, `dsp` |
| `cadence-formats` | File formats as bytes | `model`, `sound`, `music`, `notation`, `id` |
| `cadence-rbs` | ReBirth song import | `model`, `sound`, `music`, `notation`, `id` |
| `cadence-store` | The filesystem | `formats`, `audio-codec`, `model`, `sound`, `dsp` |
| `cadence-session` | One open song: document, history, transport, performance, audition, takes | `eval`, `model`, `playback` and what they depend on |
| `cadence-view` | The frame, the layout vocabulary, input and the hit map, as plain data | `model`, `id` |
| `cadence-workspace` | Tiles, lenses, overlays, widgets, the command catalog, every word the user reads | `session`, `view`, `model`, `sound`, `playback`, `id` |
| `cadence-scene` | The layout engine, theme, text and painters: a frame laid out | `view` |
| `cadence-gpu` | A display list on a surface or in an image | `scene` |
| `cadence-wire` | The control protocol | `workspace`, `session`, `view`, `model`, `playback` |
| `cadence` | The program: command line, composition, the one driver, the window | everything it composes |
| `cadence-testkit` | Fixtures shared by tests | `model` and what it depends on; listed only under `[dev-dependencies]` |

What the table rules out, and is meant to:

- The engine cannot read the authored project. It plays what it is handed.
- Nothing that draws can name a session or a workspace, so drawing cannot change the song.
- The session cannot name a tile, a lens, a key or a sentence.
- `serde` appears in `formats` and `wire` and nowhere else.
- Only `store`, `audio-io`, `gpu` and the program touch the filesystem, a device or a thread. Every other crate takes values and returns values; `cadence-playback::link` holds no thread and no clock, only lock-free channel ends whose two halves are handed to two threads.

## Rules the structure carries

1. **Authority is a parameter.** A caller is handed the capabilities it named, as traits, and what it cannot do is absent from its signature. Nothing is given the whole session but the program that composes it. There is no operation enum going in and no outcome enum coming out.
2. **A command is a value only where it must be one.** Commands are stored, listed, bound and sent, so they are one enum built from one table. Everything else is a method call.
3. **One driver.** The program owns the loop. A window, a controller and a control client are attachments; the loop is the same with any of them missing. Headless is the editor with nothing attached that draws.
4. **Input travels a chain of responders.** Each consumes an event or passes it on. What a drag, a preview or a dialog lets through while it holds the head of the chain is a visible match in that responder.
5. **One owner for each kind of state, and its fields are private to its module.** An owner offers operations. It does not lend its state out to be changed.
6. **A value that exists is valid.** Checks happen where a value is made. There is no decoded-but-unchecked project and no validate call to remember. A type that can be wrong on its own keeps its fields private and is made by a constructor that says why it refuses. A type that is right or wrong only inside what holds it is plain data with public fields: its holder checks it on the way in and lends it back only to read.
7. **History belongs to one document.** Opening a song makes a new document, so undo cannot cross a load.
8. **A gesture is one transaction.** A drag proposes to a trial; the song changes once when it ends and not at all if it is cancelled. A trial is a layer over the song, never a lock on it: every other change lands beneath it.
9. **Revision counts what is heard and seen; history counts what the user did.** Every proposal advances the revision. One gesture is one step of undo.
10. **One specification per parameter.** Range, resting value, text, parsing and nudging come from one table, for the keyboard, the pointer, a controller, a client and a file alike.
11. **One owner for wording.** Crates below the workspace return values that say what happened. The workspace decides what the user reads.
12. **One layout engine.** A lens says what it shows and how it is arranged in design-system names. It cannot write a length or a rectangle, and it learns where something landed only from the hit it is handed.
13. **Storage interfaces sit beside the values they store** and are implemented by the store, so a session is handed a store without learning that it is a disk.
14. **The file format is the one written now.** No reader for an earlier format lives in the crates.

## Decisions on record

- **Convention first.** Where Cadence does something every DAW does, it does it the way most of them do, unless there is a reason not to that can be said in a sentence.
- **Names.** The lenses are Score, Bank, Material, Orbit, Sample, Mixer, Output, Take, Graph, MIDI, Macros, Rack and Effect. A lane is a lane; a rack is the channel.
- **One kind of rack.** Notes and, in time, audio are played into the same racks. A rack is an instrument or nothing, and the strip its sound leaves by. A bus is a rack with no instrument that others output into. The master is the output strip, not a rack. The Mixer shows a send column for each rack that takes sends.
- **The signal chain is unclipped 32-bit float.** Level is brought into range once, where sound leaves for a device or a file.
- **The control protocol and the file formats may change** with the design. Scripts and examples in the repository change with them.
- **Files are JSON.** A file says which format it is in, and only the current one is read. A parameter is written under its name in the form its specification keeps it: a number, a choice's name, or a switch. A value is on one line when it fits, so a note or a strip is one line of a difference.
- **Decided and not yet built:** plain audio as a kind of material played into the same racks; one family of processor and one of modulator where a rack has two and three.

## The specifications

[`docs/spec/`](docs/spec/) and the [user guide](docs/guide/README.md) describe behaviour: what a musician, a file or a client can rely on. Where they name a type, a module or a crate, the name belongs to the editor as released and this document and the crate documentation take precedence. Each is revised as the part it describes is built.
