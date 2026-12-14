# Restructuring ledger

Working record for the whole-workspace restructuring. Baseline: `191bc75b` on `codex/ownership-review`. The sections above the generated marker are written by hand; everything below it is generated and is replaced on each run.

**Status: the cut began on 2026-12-13 on branch `restructure`. The workspace does not build; see "State of the cut".

## Decisions on record

Given by the project owner on 2026-12-13.

- **Decomposition.** The "six orthogonal systems" framing is not the owner's model. Decompose by responsibility and dependency direction, as a large Rust workspace normally is.
- **Behaviour is the contract.** Every crate, type and interface may change. Features, behaviours and capabilities stay.
- **Formats may change.** The restructuring ships as a planned release (v0.3.1 or v0.4). No converters ship.
- **Tuned content keeps its sound.** The `factory-sources` kit racks and the 303 and synth presets were tuned against hardware. Their renders stay identical. Example generators and automation scripts keep working as demonstrations.
- **Wire and state JSON may change.** The scripts that use the script interface are updated in the same change.
- **Headless means no GUI and nothing else.** Every other behaviour and capability is identical in every mode.
- **Verification is by use, not only by test.** Audio is compared by render. Look, feel and consistency are judged by driving the editor through its control interface. The user guide and current behaviour are evidence, not authority.
- **Break first.** Wrong interfaces are deleted before their replacements exist. No bridges, adapters, forwarders or re-exports hold the old shape up.
- **The build may be broken between milestones.** The gates certify milestones (`AGENTS.md` section 4). A working branch may be pushed in any state. No force-push.
- **No defensive guardrails.** Crates carry the layers because that is the architecture. Nothing is added only to stop a contributor misbehaving: no crate per lens, no lint blacklist. Correct structure and documents make the right path the easy one.
- **`sound` is separate from `model`.**
- **Undo never crosses a project load.** The owner called the current behaviour a failure to organise state, not a design.
- **Current behaviour is evidence, not the specification.** A subtle behaviour is reviewed on its merits before it is kept. "The code does this today" settles nothing.
- **Input is offered to a chain of responders.** Workspace, overlay, tile, lens, widget: each consumes an event or passes it on. A drag, a preview or a dialog goes to the head of the chain and decides there what else may happen while it is open.
- **Editing while the song plays is the normal case.** Recording, a controller, a client and a drag all happen at once. Nothing is refused merely because something else is in progress.
- **The revision counts every change that is seen or heard; history counts gestures.** Each motion of a drag advances the revision, as it does today, playing or idle. The gesture is one undo entry.
- **Gestures belong to the lens that draws them**, not to the renderer.
- **One call for one operation.** The wire decodes a request straight into the call the editor itself makes.
- **Selection after undo keeps what still exists** and otherwise falls back. No second history is kept to restore it.
- **Widgets are a toolkit for Cadence.** Lenses are built from shared widgets and the primitives under them. It is not a general-purpose UI library. A widget is one object: its state, how it answers input, and a view function that returns a description of what it shows. The root collects those descriptions in painter's order.
- **One layout engine.** Formalise the stack, dock and shedding helpers that already exist into one engine, and convert every ad-hoc layout to it. Lengths come from one table of design-system tokens. The owner checks converted lenses by eye.
- **Capabilities are traits.**
- **The oddities seen in use are defects.** Most are bugs or symptoms of poor ownership, unenforced scope and missing single sources of truth.
- **Plain audio as a kind of material (2026-12-13).** A material node that holds audio, outside any sampler module, so that recording and takes have somewhere to put audio without arranging a module to hold it. The seam is designed at the evaluator step: the walk is generic over what a node yields, and each transform states what it does to each kind. It is built after the Sound milestone, as the first feature on the new structure. The transform table as tabled is "good for now": time remaps apply to both kinds, time-scale is stretch or varispeed, transpose is a pitch shift, dynamics is gain, chance applies. Pitch logic on audio (chord, arp, scale degree, range) is out of scope; the owner will come back to it with autotune and pitch quantisation in mind.
- **One kind of rack (2026-12-13).** A rack is an optional instrument, then inserts, then an out. What feeds it is routing: notes from lanes, audio from lanes, other racks' outputs and other racks' sends. Voice, bus and return stop being kinds a rack is made as; the Mixer lens derives those words for labels and order. The one routing rule is no loops, over outputs and sends together. A send may arrive at any rack, a rack that takes sends may feed a bus, and an empty rack is somewhere a lane can play audio. In the owner's words: "there's not instrument/MIDI tracks and a separate audio track type. Just tracks and racks."
- **The master is the output strip, not a rack (2026-12-13).** It has what every rack's strip has (inserts, fader, pan, modulators) and, by type, no instrument, no routing and no sends. Outputs are endpoints, each with a strip in front of it, which is where a cue output goes when it is built.
- **A bus is drawn beside what feeds it (2026-12-13).** Every rack has one output, so outputs form a tree rooted at the master, and the Mixer lens can draw a bus as a group with no model of its own.
- **Processors and modulators are to be one vocabulary (2026-12-13).** Zone modules and chain effects are two families today (a filter and a drive exist in both), and a rack has three ways to modulate (cables, rack modulators with links, ducks). The owner calls unifying them a necessity. It follows the Sound milestone, since the per-voice half must render identically, and the owner auditions any discrepancy.
- **The parameter decisions are agreed (2026-12-13):** the unified text forms, the marker family and its one nudge, and the rest of "Parameter specification" below. One was changed by the owner: a value or position that is not a finite number rests where the parameter rests, not at the bottom of its dial.
- **An audio node's fit and length (2026-12-13).** Stretch, varispeed or natural speed is a property of the audio node. It states its length in steps. Stack, mask, swing, ratchet and shape stay for notes alone for now. A region is placed in time the way a note is, so one remap serves both; what that way should be is under "Still open" ("One measure of musical time").
- **Sends in the Mixer lens (2026-12-13).** A strip shows a send for each rack that currently takes a send from anyone, with a gesture to send to a rack that takes none yet.

## Waiting on the owner

Nothing here blocks the work. Every row has a default in force, and silence keeps it. The numbers are for answering by and do not change; rows 52 onward were added on a second pass, so each table's numbers have a gap. The last column says where the detail is in this ledger.

**What this section covers, and how that was checked (2026-12-14).** Read for it: every line outside the generated tables that names the owner or asks for confirmation (123 lines), every bullet of the twelve lists of declared changes, the rows of "Kept as found" whose reason is the owner's, "Still open", and "Observed in use". Each is a row here, or is under "Not rows, and why" at the foot of this section. The three generated tables (file ledger, document statements, behaviour inventory) hold verdicts and no questions; a search of them for the owner's name found only file names. A choice written in the ledger without any of those marks could still be missing: the check was a search and a read, not a proof.

**Changed in the rebuild, and it can be heard or seen.** The default is that the change stands. None of the evaluator's changes alters a line of the compiled score of a committed project (see "`cadence-eval` as it now stands"), so they show only in songs that use what they touch.

| # | What changed | Was | Detail |
|---|---|---|---|
| 1 | A voice rack and a return soloed together are both heard whole, as any two solos add. Hearing one voice through one return alone would then need the voice's output muted, which no rack has: say if that is something done on purpose | Only that voice through that return was heard | "Still open": solo. Built at 5e |
| 2 | For the tempo and the conductor's feel the nearest has the say: the instance, then its section, then the song | What moved the section's setting was read before the instance's written one | `cadence-eval`, declared changes |
| 3 | Past the end of a song that carries on, the tempo holds at the song's last step | The tempo was read at the step the song would have reached | the same |
| 4 | A note carried over a change of key keeps the key it was written in, and stages above it still move it | It was rewritten as a fixed note that transposition and folding left alone | the same |
| 5 | A swing or a ratchet carries a late note into the next step only where the same item already shows | Stages read one step back whatever lay there | the same |
| 6 | An arpeggio orders held tones by the note each sounds in its own key | All were read in the key of the step being played | the same |
| 7 | A change of tempo, of meter, of key, of a macro bound to the sound or of a modulation of the sound may wait for a boundary, like any other edit | Each was heard at once | the same |
| 8 | A seventeenth per-note control on one note is a listed fault and the song plays | The song did not compile | the same |
| 9 | One macro turns a target | Two could, and the higher-numbered won without a word | "Addresses, macros, modulations and pins" |
| 10 | A section or an instance pins parameters, not sample markers; an instance's tempo and feel can be pinned, bound and learned | Markers could be pinned; an instance's tempo and feel had no address | the same |
| 11 | A sample tried out by itself is heard at the level and pan of its zone | Always at unity, in the centre | `cadence-engine`, declared changes |
| 12 | `C+4` and `C04` do not read as note names; a rest written among a node's own notes is refused | Both read | `cadence-music` |
| 13 | Under a stage that follows a curve, notes a swing or ratchet carries are not moved by the song's harmony as well | They were moved twice | `cadence-eval`, declared changes |
| 14 | Where two stages lock one control on a note, the one nearest the lane has the say | The later stage's value took the first stage's place in the order | the same |
| 15 | A filter that follows a curve takes its steps to the bar from every stretch along the curve's main input | From the outermost stage alone | the same |
| 16 | The playhead of reversed notes runs backwards within a step | Forwards within each reversed step | the same |
| 17 | A gate length written `1/4` is four steps, as every other length in steps reads | A gate read it differently (4 lines of the golden parameter table) | "The material graph" |
| 18 | Removing a macro that a modulation drives stops the modulation | Refused until the modulation was removed | "The one mutation path" |
| 19 | Turning an empty macro slot is refused; adding a node, lane, section, instance, item, macro or modulation that is already there is refused | The first made a macro; a put of what was there replaced it (`upsert`) | the same |
| 20 | Loading a sample into a zone's first sampler moves the zone's root and so every sampler in it; a recorded take's name is read for its pitch | Other samplers stayed; a take's name was not read | "The instrument" |
| 21 | A sample more than half a semitone off its key is written as the key it is nearest | The stated key was kept and the tuning cut to fifty cents | `cadence-audio-codec`, declared changes |
| 22 | When a zone is taken out while its voice sounds, a level or pan the note does not hold stays where it last was | It returned to what the note started with | `cadence-engine`, declared changes |
| 52 | A sample file that gives every key (0 to 127), or every velocity, states none, so a multisample of files that give only their keys no longer puts every zone on every key | Such a file read back as stating every key | `cadence-audio-codec`, declared changes (166 of the 192 changed lines of the samples table) |
| 53 | A WAV is written at any rate a sample may be read at | Writing was held to 8,000 Hz and up, so a sample at 4,000 to 7,999 Hz could be loaded and not saved | the same |
| 54 | A WavPack stream made from a WAV keeps what followed the audio in that WAV | Nothing after the audio was read | the same |
| 55 | A node read for itself has a step before it at every step | None at step zero and below | `cadence-eval`, declared changes |
| 56 | A rhythm with hits off the grid reads one way: a chance draws once for each hit, a reversal mirrors when each is struck, a stretch takes what falls in its window | Read as a gate, each went by whole steps | the same |
| 57 | Every setting of a stage that something moves is held within its specification | Some were clamped where they were used and others not | the same |
| 58 | A hand, a macro or a lane on something that cannot be driven holds nothing; a send is there to move once it has been raised | For the mixer the lane was written whatever it named, and driving a send that was not there made the send | the same; "Addresses, macros, modulations and pins" |
| 59 | In a passage whose timeline has not begun, a launch is read on the transport's clock, as with no timeline | A launch on its own clock played there and one on the song's clock was silent | `cadence-eval`, declared changes |
| 60 | An audition names a rack of the mixer; in a song with no rack to play it on it sounds nothing until the session lays a provisional rack, which is not built yet | The evaluator made a rack for it | the same |
| 61 | Which racks are heard in a live window is read of its first passage | The flags heard now were taken beside each segment's own | the same |
| 62 | A curve or a line of notes is written out over as many steps as a curve may have, a song's length | Every kind was held to 1,024 steps | the same |
| 63 | A trail of what a node read holds only what was read: not the other side of an alternation, nor the inputs of a join that are not playing, nor the sides of a stage switched off | Every input was listed, with the step it would have been read at | the same |
| 64 | Notes written out as a rhythm or as a line are read over the whole round they take, so a note that sounds only on some passes or by chance is there where it sounds | Every written note was taken at its step whatever its condition | the same |
| 65 | A note's locks on one sampler's start, end and loop edges are applied together; a waiting note whose rack is taken out is dropped when it falls due | One at a time in the order written; dropped when the racks were renumbered | `cadence-engine`, declared changes (c) and (d). No audible difference expected in a committed project |
| 66 | A ramped mixer lane is kept within 0 to 1, as an instrument lane was | Not held | "Implemented more than once", `cadence-playback`. Mine to confirm against the audio reference at the Sound milestone |
| 67 | A name is trimmed and never blank, whoever sets it: nodes, lanes, sections, strips, kits | A rename trimmed and a put did not; a blank node name could be stored | "Identities and names", "The arrangement", "The material graph" |
| 68 | A groove's stored name has no number ("Quarter Pump", in slot 7); `presets/filter_grooves.json` and every project's stored bank fingerprint are rewritten once at the formats step | "07 Quarter Pump" was the stored name | "Identities and names" |
| 69 | An identity an effect leaves is free for another in the same change: an equalizer out and a reverb in under its number | Refused, "Role and kind are fixed per id" (`material-and-timing.md:148`) | "The one mutation path" |
| 70 | A node set to stand in for itself is read as itself | Refused | "The arrangement" |
| 71 | A time scale's two numbers and an every's interval are nudged like any setting; a period too long to count is refused | Nudged only through a special case, a time scale's divisor not at all; a time scale carried on with a saturated number | "The material graph" |
| 72 | A sample is loaded into a sampler that is named; a load that is refused leaves everything as it was | "The first sampler, whichever it is" was the default; a load could not be refused | "The instrument" |
| 73 | A pin is refused by the rule for anything that moves a parameter: it is there, and a new value for it builds nothing | A pin was checked for existence and value only | "Addresses, macros, modulations and pins" |
| 74 | **In the working tree, not committed.** A rack that no soloed rack sends to or outputs through is silent while something is soloed, its tail with it | A return stayed open under a solo of a voice, so what it still held rang out | `Mixer::heard`, step 5e |
| 75 | **In the working tree, not committed.** A muted rack that is soloed silences the rest whatever feeds it | True of a voice or a bus; a muted return's solo was ignored | the same |
| 76 | **In the working tree, not committed.** Something tried out on a rack whose fader is all the way down stays on that rack | It was moved to the preview, as on a muted rack | `Pool::render`, step 5e |

**Kept as the editor has it, and it could be otherwise.** The default is as found.

| # | What is kept | The other way | Detail ("Kept as found" unless said) |
|---|---|---|---|
| 23 | Scale degrees count from one | From zero | `cadence-music::pitch::Degree` |
| 24 | The coarse pitch nudge moves seven degrees whatever the scale | The scale's own octave | `Pitch::octave` |
| 25 | A note left to chance is drawn by its index in its step, so writing an earlier note re-rolls the later ones | Drawn by something that stays with the note | `cadence-music::note` |
| 26 | A note played by hand starts from what is written and glides in four milliseconds to where a lane has its rack | It starts where the lanes are | `Pool::key_down` |
| 27 | A lane with a launch is silent until the launch lands | What is written plays up to it | `cadence-eval::window` |
| 28 | Moving an item's first step restarts its node there and leaves its exceptions on the same steps of the item | The node keeps its place in time | `arrangement/item.rs` |
| 29 | A stage is as long as its whole period: five steps following sixty-four is 320 | The length of its own input | `material/nodes.rs` |
| 30 | A zone's mute and solo are saved with the song; a rack's are live flags outside it | One home for both | "The instrument": for the owner |
| 31 | A new song is in D natural minor, sixteen bars, 128 BPM; a tempo that is not a number is 120 | One default tempo | `project.rs`, `measures.rs` |
| 32 | A fader at unity reads `+0.0 dB`; another decibel value at zero reads `0.0 dB` | One spelling | `cadence-notation::unit` |
| 33 | A duck's depth and recovery cannot be driven by a macro, a modulation or a controller | They are addresses like their siblings | `cadence-sound`, ducks |
| 34 | A mode reads from aliases (`"0"`, `"303"`, `"west_coast"`) as well as its name | Its name alone | `cadence-sound`, choice spellings |
| 35 | One note plays at most eight zones; a ninth that answers is not played, without a word | A stated limit that is refused when written | `MOST_ZONES_A_NOTE_PLAYS` |
| 36 | A macro fully turned can land one unit in the last place off its end (0.9 to 0.1 ends at 0.100000024) | Exact at both ends; every render of a song with a macro then moves by rounding | `macros.rs` |
| 37 | An arpeggio looks back over earlier steps in the place of the step being played, no further than the longest gate | Each earlier step in its own place | `cadence-eval::notes` |
| 38 | The numbers that shape a note: softest 0.01, a gate between a twentieth and twice itself, how a ratchet falls away | Any other; each is heard in every example | the same |
| 39 | With no timeline playing, a launch is read in whatever section the arrangement has at the transport's step | A jam has a clock of its own | `cadence-eval::window` |
| 40 | A hand on a fader that a modulation moves is taken as the scale (0.8 is 0.8 of the fader) | A place along the fader's dial, as on one nothing moves | `driven.rs` |
| 41 | Which transforms may be switched off is a list: a time scale, an every, a concat and a stack may not | Any that yields the kind it is given | `material/transform.rs` |
| 42 | A preset is a kit when its category text contains "kit" | A fact of the patch | `presets.rs` |
| 43 | Something tried out picks its layer by how hard it is struck and is then played at 0.85 of that; a key held by hand is scaled to 0.90 first | One order for both | `Pool::audition` |
| 44 | `MAX_OFFSET` is 1,048,576 steps, eight times the longest song; no reason for the number is recorded | A bound with a reason | `arrangement/item.rs` |
| 77 | A muted rack that is soloed is silent; a muted zone that is soloed plays alone | One answer at both levels | `Instrument::zone_audible`; `Mixer::heard` |
| 78 | Three names: a transform is `Velocity` in the model and `DYNAMICS` on screen; `DelayPatch` and `CompiledFilterPattern` are authoring words on signal types; the instrument's own five parameters are `RackParam` and say `rack` on the wire | One word for each | "Smells" 12-14; `cadence-dsp` names; `RackParam` |
| 79 | The song's own sheet refuses three things a section's sheet takes: a silence, the section clock, a start before step 0 | The song's sheet takes them | `arrangement/mod.rs` |
| 80 | A transposition that something moves is rounded to whole semitones at each step | Left fractional | `cadence-eval::played` |
| 81 | A sampler's root reads back as the key it is nearest: 60 and 50.5 cents sharp reads 61 and 49.5 flat | As it was written | `cadence-audio-codec::stated`; goes with 21 |
| 82 | `cadence-id` is a crate of its own | Folded into another | "State of the cut" |

**Open in the design.** None has a default yet and none is reached until its layer is; each is under "Still open" in "Interfaces for review".

| # | Question | Reached at |
|---|---|---|
| 45 | What a take stores for a trial, so a recorded ride of a fader is not flattened to a jump | the session |
| 46 | A cue output | after the Sound milestone |
| 47 | Where saved data that is not the project is defined: takes, a MIDI profile, user settings | the formats |
| 48 | A strip for a zone, so one drum of a kit can be sent to a reverb alone | with processors and modulators |
| 49 | What a ratchet does to audio, and whether an instrument and played audio mix before the rack's inserts | audio as material |
| 50 | Who words a refusal a musician reads: every refusal below the workspace is now a value with no sentence | the workspace |
| 51 | What each responder lets through while it holds the keyboard or the pointer | lens by lens, in use |
| 83 | One measure of musical time: 960 ticks to the quarter note exists only to name durations in the phrase editor, and a note is a step and a fraction of one | the model's time, before the formats |
| 84 | Awkward in use, read in the guide or seen, and not changed: "pin" means three things; three recording switches with three ways in; saving inside the groove browser discards the preview being heard; leaving the preset browser takes three presses of `Esc`; "More Lenses" holds two things that are not lenses; opening a song replaces the tile layout | the workspace, lens by lens ("Observed in use") |

**Asked on 2026-12-13 and not answered.**

| # | Question | Default |
|---|---|---|
| 85 | Six features the specs describe, for which a search by name found no code: Standard MIDI File import and export (`protocols.md:89`); timed audio regions, comping and slip edits (`dsp-and-audio-engine.md:134`); retrospective MIDI capture (`lenses-and-interaction.md:234`); exposed controls on a material output (`arrangement-space.md:372-376`); Original/Trial comparison as distinct from Compare (`lenses-and-interaction.md:137-144`); a Diagnostics overlay (`lenses-and-interaction.md:220`). Does any exist under another name, and is any dead? | Each is marked "not yet built" in the documents, with room left and nothing designed around it |

**Not rows, and why.** Declared changes with no choice in them for a musician or a file:

- *Refusals and faults became values* where they were sentences (every crate). Who words them is row 50.
- *Types and owners:* a project is four parts; the song's root and scale are a `Key`; the bar map is built from meters; an address is one owner's parameter name; a binding has a start and an end; `Edit` beside each owner; what reads a node is a typed list; nothing is recast into song steps; type names in the arrangement.
- *The same outcome, reached once:* taking something away stops what moved or held it; a parameter that follows what lies under it is unset by one operation; a refused change leaves everything as it was; an effect moved within its chain keeps its links (as before the rebuild); a song's feel out of range is refused at the edit and not at the end of the draft; a change of several steps is checked at its end; a missing zone is reported before "the last zone stays".
- *Inside a compiled score:* a marker a macro at rest turns is a lane with a value for every step; a live score carries where playback stops; a score taken up in the middle of a window covers the steps from there; how a view names a note.
- *The parameter texts and steps* ("Interfaces for review", the table of declared differences): reviewed and agreed 2026-12-13.
- *The audio node's fit, length and the transforms left to notes:* agreed 2026-12-13.
- *Saved shapes* that change (the song's placements as items on its sheet, a kit with no name, the groove bank): the formats step rewrites the committed files once, as agreed.
- *Not verified by anything, which is not a choice but should be known:* decoding Ogg Vorbis inside a WAV, FLAC, Ogg and AIFF is the old code's calls in the old order, with no committed file and no test of any of them.

## Target workspace

Each crate is one layer of the architecture, and its dependencies state what that layer may know. The table lists normal dependencies; nothing else is allowed. Interfaces are still to be designed and reviewed.

| Crate | Owns | Depends on | Ruled out by its manifest |
|---|---|---|---|
| `cadence-dsp` | Signal math: filters, delays, gain and pan laws, saturation, meters, interpolation, quantisation | none | DSP that knows racks, mixers or projects |
| `cadence-id` | What tells one rack, lane, node, section, instance, item, effect, zone, module or cable from another: a type per kind, none of them zero | none | An identity of one kind passed where another is expected; any crate reaching into another only to name something |
| `cadence-notation` | How values are written and read: units, named closed sets, note names, and the names of the signal crate's modes | dsp | Formatting that knows a rack or a project |
| `cadence-music` | Musical primitives: time and meter, tempo, the note as written, pitch, chords, scales | notation, dsp | Music theory that knows the project or the score |
| `cadence-audio-codec` | WAV, RIFF and compressed-audio decoding and encoding over bytes, into the sample types `sound` defines | sound, notation, dsp | A decoder that opens files or knows the model |
| `cadence-sound` | What a rack is: modules, effects, strips, zones, voices, and their parameter tables | id, notation, dsp | Sound description that knows arrangements |
| `cadence-model` | The authored project: material graph, sections, placements, addressing, `Edit` and the single mutation path, validation | id, sound, music, notation, dsp | An invalid project value; a second way to mutate |
| `cadence-playback` | The contract between deciding and playing: compiled score, the tempo map, telemetry, and the control side's ends of the channels to the audio thread | sound, music, dsp | Two tempo mappings; the session naming the engine |
| `cadence-eval` | Evaluator, compiler, trace: project to compiled score | model, playback | Model code that calls the evaluator |
| `cadence-engine` | Real-time kernel and offline render | dsp, id, notation, sound, playback | An engine that reads the authored project, evaluates, or decides stem and solo policy |
| `cadence-audio-io` | Device backends: output and input streams, MIDI ports, enumeration | engine, playback | Backend code in the kernel; an offline render that builds the live plane |
| `cadence-formats` | File formats: serde types to and from validated model values | model, sound | A decoded project that skipped validation; discovery, threads |
| `cadence-rbs` | ReBirth song import | model, sound | An importer that reaches format internals |
| `cadence-store` | The filesystem: bounded reads, atomic writes, locks, paths, sample scanning, journal and decode workers | formats, audio-codec, model | Filesystem, environment or thread use anywhere below the host except here and `audio-io` |
| `cadence-session` | Document and history, transport, audition, takes, capture, MIDI mapping, asset catalogs | model, eval, playback | An edit that reads focus, a cursor or a tile |
| `cadence-view` | Frame description as plain data: what each widget shows and the layout vocabulary that arranges it (containers, leaves, sizes as tokens and rules); input event types; the hit map and its typed targets | id | A renderer that can name the session |
| `cadence-workspace` | Tiling, focus, the shared selection subject, overlays, the command catalog and bindings, all user-facing wording. The event type and the chain of responders. The lens contract, the widgets lenses share, and each lens and overlay as a sibling module with private state, including its gestures | session, view, model, sound, playback | Status text composed anywhere else; a renderer or the session reaching lens state |
| `cadence-scene` | Frame to display list and hit map: the layout engine, the one table of lengths, theme, text and a painter per kind of leaf. Geometry only; what a press or a drag means belongs to the lens | view | Drawing that mutates; pointer code that reads the session |
| `cadence-gpu` | Display list to a surface or an image | scene | Hit-testing that needs a GPU or a feature flag |
| `cadence-wire` | Control protocol: request, response and state types, and the one projection of session and workspace state. The driver in the host turns each request into input for the same chain a key enters | workspace, session, view, model, playback | serde outside `formats` and `wire` |
| `cadence` | Command line, composition, the single session driver, the window shell | all | n/a |
| `cadence-testkit` | Synthetic audio, in-memory stores, fixtures (dev-dependency only) | model, sound | Test helpers compiled into the shipped crates |

Lenses are sibling modules, not crates. A lens owns its zoom, scroll, tab and cursor; the workspace owns the selection subject that following tiles read. If the workspace crate later becomes a build-time problem it is split along its natural seams, which clean module boundaries make mechanical.

`scene` stays apart from `gpu`: it removes the nine feature gates on headless pointer and screenshot paths.

## Rules the structure carries

- **Authority is a parameter.** A handler receives exactly what it may use, as borrows or narrow capability types. Only the composition point holds the whole session. No operation enum goes in and no outcome enum comes out.
- **A command is a value only where it must be stored, listed, bound or sent.** That is the user command catalog, `Edit` for history, take changes, and wire requests. Each is defined once. The wire addresses catalog commands by identity instead of mirroring them.
- **One driver.** The host owns the loop. Windowed and headless modes run the same tick; the window feeds input and presents frames.
- **Storage interfaces sit beside the values they store.** `store` implements them; the session receives them. The host forwards nothing.
- **One owner for wording.** Crates below the workspace return typed errors and events. The workspace turns them into text.
- **Pure crates take values and return values.** Filesystem, environment, threads and clocks live in `store`, `audio-io` and the host. This is a stated convention, not a lint.
- **History belongs to one document.** Opening or creating a song makes a new document with an empty history, so undo cannot reach the previous song.
- **A gesture is one transaction.** While it runs its result is audible and visible but provisional, and each step of it advances the revision. Ending it makes one undo entry; cancelling it leaves none. Today each motion event is a separate recorded edit, merged afterwards by matching a key against the undo head.
- **A trial is a layer, not a lock.** The authored project is the song. Any number of trials may be open over it. A change to the song lands at once, beneath them, and they are laid over the result again. The document never refuses a change because something else is in progress.
- **Events exist at the edges.** A window, a controller, a control client or a bound key makes one. A responder that accepts it calls the owner directly and returns only "consumed" or "pass". Nothing is sent back up, and no owner subscribes to another.
- **Interaction policy lives with the responder at the head of the chain.** What a drag, a preview or a dialog lets through is a visible match in its own handler.
- **One set of operations, one projection.** Keys, pointer, MIDI and the wire reach the same operation. The window and the wire read the same typed projection of session and workspace state. Today the wire and MIDI set tempo through `ScoreEdit::SetTempo` while no editor code constructs it, and the wire state is assembled separately in the host.

## What moves without being rewritten

The evaluator and its memo. DSP internals. The voice pool, scheduler, modular voice, mailboxes and telemetry. The display list, GPU renderer, shaders, text and theme. The control server, recorder and recovery slot machine. Format strictness and bounded reads. These change crate and gain tighter edges. Identical renders and screenshots are the proof.

## Sequence

0. **Baseline, with nothing cut.** Read the user guide. Drive `191bc75b` through the control interface and record workflows as replayable key and pointer sessions with a screenshot per step. Render the audio reference set: example projects, the three kits against the committed `factory-samples`, every preset through a fixed phrase, stems. Keep a built `191bc75b` as the reference editor. Give every file in this ledger a destination crate.
1. **Interfaces, for review.** The public surface of the seams, written as Rust: session capabilities, the lens contract, the view and scene boundary, the driver.
2. **The cut.** A new branch. Create the crate graph, move every file to its destination, and delete the relay, the flat re-exports, the GUI-owned loop and its host callback, the duplicate drivers and the tile-less lens state. Nothing compiles.
3. **Rebuild from the bottom.** One crate at a time, each brought to its right shape before anything is built on it: one owner per rule, one implementation per thing, private fields, typed values. A crate counts as brought in when its shape is right, not when it compiles; a piece may wait for the pieces above it before it builds or its tests run. A broken call site gets a narrower typed dependency, or its responsibility moves to the owner, or it is deleted. A new dependency edge is a design change and is raised, not added. Old code is not made to compile in its new place in order to have something running. What must not change (sound, values, wording) is pinned by outputs taken from the reference build of `191bc75b` and compared once the rebuilt piece can produce them.
   - *Sound milestone:* the engine stack builds and every reference render is byte-identical.
   - *Session milestone:* a scripted headless session runs with no UI crate built.
   - *Editor milestone:* the reference editor and the new one are driven side by side.
4. **Close.** Typed wire state. Rewritten documents. The gates in `AGENTS.md`, plus a documentation build. Hardware checks with the owner.

## State of the cut

Reference: commit `191bc75b`, kept as a detached worktree with built binaries for baseline comparison. Nothing below is expected to build until its line says so.

**Done**

- The crate graph exists: nineteen library crates and the host package, with the dependencies of the target table declared in their manifests. `cargo metadata` loads the workspace.
- `cadence-core` is dissolved. Its modules went to:

| Destination | From `crates/core/src/` |
|---|---|
| `cadence-dsp` | `dsp/` |
| `cadence-audio-codec` | `sampler.rs`, `sampler/` |
| `cadence-sound` | `rack/`, `mixer/`, `params.rs`, `params/`, `filter_patterns.rs`, `presets.rs`, `macros.rs`, `music.rs` |
| `cadence-model` | `domain.rs`, `material/`, `live.rs`, `take.rs`, `take/`, `midi_map.rs`, `config.rs` |
| `cadence-playback` | `score.rs`, `timeline.rs`, `runtime.rs`, `playback.rs`, `playback/`, `follow.rs`, `arrangement_view.rs` |
| `cadence-eval` | `evaluate.rs` |
| `cadence-store` | `store.rs`, `assets.rs`, `assets/` |

  These are first placements. The modules reference each other in cycles (for example `params` and `material`, `material` and `evaluate`, `score` and `mixer`), so items move again as each crate is made to compile.
- `crates/app` and `crates/gui` have no manifest. They are source to be rebuilt into `session`, `workspace`, `view`, `scene` and `gpu`, and what is left at the end is deleted. `src/` is the host and does not compile.
- `audio-io`, `rbs`, `session`, `view`, `workspace`, `scene`, `gpu`, `wire` and `testkit` are empty crates. The agreed interfaces for six of them are in `sketch/`.

**Builds:** `cadence-dsp`, `cadence-id`, `cadence-notation`, `cadence-music`, `cadence-sound` and `cadence-audio-codec`, tests included, and the parts of `cadence-model`, `cadence-playback`, `cadence-eval` and `cadence-engine` that have been rebuilt. Each of those four declares only its rebuilt modules in `lib.rs`; the rest of its source is on disk, undeclared, until each file is rebuilt or deleted (listed under each crate's "as it now stands"). `cadence-formats`, `cadence-store` and `cadence-session` hold source moved to them as text and do not build. Building is reported, not required: what is known to be wrong inside a crate in this table has a row under "Implemented more than once" or "Kept as found, could be better", and nothing is deferred without one. Measured 2026-12-14.

| Crate | Depends on | check | clippy `-D warnings` | tests | `cargo doc -D warnings` |
|---|---|---|---|---|---|
| `cadence-dsp` | nothing | pass | pass | 115 pass | pass |
| `cadence-id` | nothing | pass | pass | 2 pass, 2 doc tests (1 is a zero identity the compiler must refuse) | pass |
| `cadence-notation` | dsp | pass | pass | 32 pass, 3 doc tests | pass |
| `cadence-music` | notation, dsp | pass | pass | 40 pass | pass |
| `cadence-sound` | id, notation, dsp | pass | pass | 111 pass, 4 doc tests (3 are things the compiler must refuse) | pass |
| `cadence-audio-codec` | sound, notation, dsp; `symphonia`, `wavicle` | pass | pass | 20 pass | pass |
| `cadence-playback` (rebuilt modules only) | id, sound, music, notation, dsp | pass | pass | 19 pass | pass |
| `cadence-model` (rebuilt modules only) | id, sound, music, notation, dsp | pass | pass | 116 pass | pass |
| `cadence-eval` | id, model, sound, playback, music, notation, dsp | pass | pass | 139 pass | pass |
| `cadence-engine` (rebuilt modules only: the voice kernel, the voices and the step clock) | id, notation, sound, playback, dsp; music for its tests | pass | pass, and with its test code (`--lib --profile test`) | 125 pass | pass |

Test accounting against the reference commit. `dsp::` ran 117: 115 are in `cadence-dsp` and 2 (labelled slice markers) are in `cadence-sound`. `rack::`, `mixer::`, `filter_patterns::` and `presets::` ran 31: 28 are in `cadence-sound`, and 3 that exercise project edits, project addresses or material nodes wait in `cadence-model` (`material/rack_edit_tests.rs`, `material/groove_nodes.rs`). `music::` ran 7: all 7 are in `cadence-music`. `params::` ran 12; all 12 wait in `crates/model/src/params.rs`, and the ones about units and choices belong in `cadence-notation`, which has no tests of its own until they move.

**Two crates added to the target graph: `cadence-notation` and `cadence-music`.** The compiled score is built from the same notes, meters and tempo as the authored project, and the graph forbids `playback` from depending on `model`. So those primitives sit below both. `music` in turn needs note names, duration text and named closed sets, which were in `sound` beside racks and mixers; `notation` holds them below both `music` and `sound`. For review: this is a change to the agreed graph, made because the alternative was music theory inside the sound crate.

- `cadence-notation`: `choice` (the `ChoiceEnum` trait and its two macros), `units` (about thirty `format_*`, `parse_*` and `nudge_*` functions), `note` (MIDI note names), and a private `modes` module that names the nine modes `dsp` defines.
- `cadence-music` was first split along the lines of the old 2,000-line `music` module and four types from `domain`. Its present shape is under "`cadence-music` as it now stands" below.

**A third crate added to the target graph: `cadence-id`.** The ledger had two rows waiting on "one home for identities below both `sound` and the model". This is it: a crate that depends on nothing, so the model, the compiled score, the views and the wire can all name a rack or a lane without depending on each other for it. It is the builder's decision and easy to fold into another crate if the owner prefers.

- One type per kind. Song-wide kinds hold a `NonZeroU64` (`RackId`, `EffectId`, `DuckId`, `LaneId`, `NodeId`); kinds numbered among siblings hold a `NonZeroU16` (`ModulatorId`, `LinkId`, `ZoneId`, `ModuleId`, `CableId`). The remaining model kinds (sections, instances, placements) are added with the model.
- Zero is not an identity, by type. `new(raw)` gives `None` for it; `id!(ModuleId(3))` checks a literal while compiling. `FIRST`, `next` and `after(taken)` are how a fresh one is found, so no owner writes its own "highest plus one".
- Nothing in it knows what a rack or a lane is. It has no parsing of addresses and no wording.

**`cadence-notation` as it now stands.** How a value is named, written, read and stepped, and nothing about which parameter it is.

- Modules: `choice` (the `ChoiceEnum` trait and its macros), `name` (the one name rule), `note` (MIDI note names), `spec` and `unit`. The old `units` module and its thirty free functions are gone.
- `name::Name<MAX>` is what anything is called: trimmed, at least one character, no control characters, at most `MAX` characters, behind a private field. `Name::new` checks text; `name!("Lead")` checks a literal while compiling; `Name::salvaged` makes a name out of text from outside (a label in a sample file) by dropping what a name may not hold; `numbered` appends " 2" within the limit. Each owner states its own limit as an alias (`MixerName = Name<80>`, `PartName = Name<32>`, `KitName = Name<64>`, `GrooveName = Name<80>`, `SliceLabel = Name<48>`). `validate_entity_name` and every wrapper round it are gone.
- `spec::Spec` is what a parameter may be: a span, where it rests, a `Scale` (linear, logarithmic, whole, listed, fader), a unit and a `Step`. It implements normalise, denormalise, check, write, write short, read, hint and nudge once. Nothing in it matches on a parameter.
- `unit::Unit` is a trait, so an owner can supply a unit of its own: the groove bank writes a filter's pattern slot by its number and the groove's name, and a sampler writes a marker against its sample's length. The crate's own units are plain values (`Decibels`, `Hertz`, `Percent::PLAIN`, `Semitones::WHOLE`, `Frames { length, names_end }`, `Choice<T>`, `Listed`, and so on). Each unit states its own hint.
- `Step` is how far a nudge moves: a number of quanta, an addition, a fraction, a ratio (optionally snapped), decibels on the fader law, or the next entry along an order a `Sequence` supplies.
- A refused value or text is a `Refusal` carrying facts (`OutOfRange(span)`, `WrongUnit`, `NotListed`, …). No sentence is composed here.

**`cadence-music` as it now stands.** Musical values that cannot be made wrong, and the arithmetic that belongs to each. Nothing about a project, a score or a parameter, and no untyped errors.

- `note`: the note as written. `Velocity`, `NoteGate`, `Offset`, `Probability`, `Retrigger` and `StepCondition` are each a checked value with `new -> Option` and, where an outside value has to be taken as it comes, `clamped`. A `Tone` is a pitch with a velocity and a gate; `Tones` is one to six of them held inline, lead first; a `Note` is its tones with where in the step it starts, on which passes it sounds, how likely and how many times. A note does not carry a step. `Written` is notes written at steps: the one shape for a node's own notes, a variation's changes and a play's exceptions. It is kept in step order by construction, a step written twice cannot be expressed, and `write`, `window`, `at`, `steps`, `notes` and `rests` are its whole interface.
- `pitch`: `Degree` (number and accidental, private, bounded) and `Pitch` (a degree or a fixed note), with the moves that need no key: `shifted`, `stepped`, `octave(scale)`, `inflected`.
- `scale`: `Scale`, a `Copy` set of pitch classes that always holds its root, with the thirteen named scales as one table.
- `key`: `Key { root: MidiNote, scale: Scale }`, `Copy` and infallible, owning every question that needs both: the note a pitch sounds, how a note is spelled, transposing, stepping in the scale, sharps or flats.
- `chord`: `Triad`, the three moves between triads, and `Chord::of(notes)` with its name, over `MidiNote` and `PitchClass`.
- `time`: `TimeSignature` (`new -> Result<_, NotAMeter>`, `FromStr`, `Display`), duration text read against a meter with `NotADuration`, `EndRule`, and the sub-step tick grid one editor uses.
- `tempo`: `Bpm` and `BarCount`. Tempo as text is `cadence_notation::unit::Tempo` alone.
- `bars`: `BarMap`, one private structure with one path per question.
- `rhythm`: the Euclidean hit. `curve`: the value of a curve at a time.
- Deleted: `event.rs` (700 lines) and the crate-level `tests.rs` (290 lines; its cases are in the module each belongs to). 39 tests.
- Declared changes in behaviour: a note name with a signed or padded octave (`C+4`, `C04`) no longer reads; a rest written into a node's own notes is refused (`Malformed::Rest`), since there it meant the same as nothing written and made two equal-sounding nodes unequal.

**`cadence-dsp` as it now stands.** It depends on nothing, including no external crate.

- Each kernel's settings and modes are defined beside it: the eight effect patches, `DelayMode`, `DriveMode`, `Waveform`, `FilterMode`, `ResonatorMode`, `TriggerMode`, `NoiseColor`, `EnvMode`, `SampleLoopMode`, the compiled trigger grid and `MAX_DELAY_SECONDS`. Kernel arithmetic is unchanged.
- `bounds` holds the range each effect setting is held to, one constant per setting. Kernels clamp to it; the parameter table in `sound` is to read the same constants.
- Modes are plain enums with `ALL`. Their names, labels and accepted spellings are not in this crate.
- The filter's settings no longer carry `env_pattern` and `env_node_id`. Those are references into authored material, the kernel only copied them through, and the smoother's `set_target` is idempotent, so its output cannot differ. `sound` has to hold them beside the settings.
- `SampleFrames` is the audio a sampler voice reads: private channels, equal length checked at construction. The decoded-asset type with its path, name, peaks and metadata belongs above.
- `slice_markers` and `slice_regions` left for `sound`, because they are about labelled markers, not signal.
- The modules are public and there is no flat root: `cadence_dsp::filter::Svf`, not 262 names re-exported by hand from one list. Nine items that were public only inside the old crate are now `pub(crate)`.
- Offline buffer edits return `BufferError`, a typed error, in place of `anyhow`.

**`cadence-sound` as it now stands.** No filesystem access, no threads, and nothing from the model or the score.

- `sample` defines what a decoded sample is, and what a file may state of one, so that neither can be wrong once made. `Slices` is a file's slices in order, one to a frame, no more than 64, each with a `SliceLabel` or none; `Loop` is a mode that loops and a stretch with something in it; `FineTune` is cents within the sampler's fine-tune specification; `MidiVelocities` is a run of MIDI velocities that are in order and not all silent. `SampleMetadata { root, fine, keys, velocities, looped, slices }` is made of those and of `MidiNote` and `KeyRange`, each `Option` where a file may say nothing. `SampleData` has private fields: its audio as `cadence_dsp::sampler_voice::SampleFrames`, an outline of 512 points it works out itself, and what was stated, kept inside the audio there is. It cannot be made of no frames. It holds no path, name or label (those are the catalog's and the song's) and no channel count (the audio has it). `SamplePreview` is a sample and a stretch of its frames; it was an eleven-field copy of a sampler's settings that only ever held the defaults. `normalize_slices`, `slice_markers`, `slice_regions`, `SampleMetadata::fine_tune` and `VelocityRange::from_midi` are gone with what they checked after the fact. `SamplerModule::load` takes a `SampleData` and clamps nothing again; `SamplerModule::restated` (was `to_riff_metadata`) gives what the module would have its file state.
- Every identity is a `cadence-id` type and every name a `Name`, through the instrument, the mixer, the compiled zone graph and the control addresses. No constructor, setter or `validate` in the crate checks for a zero identity, a blank name or a control character any more; the checks that did are deleted, with the tests that exercised them. Renaming is infallible (`Mixer::rename`, `RackZone::set_name`, `RackPatch::set_kit_name`). A kit with no name is `None`, not an empty string.
- Whoever makes a thing names it. `EffectDevice::of(id, name, kind)` and `Modulator::of(id, name, kind)` are the constructors; the eight `EffectDevice::reverb(id)`-style shortcuts that named a device after its kind are gone, and so are the helpers that turned a kind into a default name. The workspace words a new device.
- `filter_grooves` (was `filter_patterns`) is the groove bank as plain data. A **groove** is a named pattern kept in one of 128 slots of a **groove bank**; a **pattern** is what a pattern-controlled filter follows, and is still `cadence_dsp`'s compiled type. `GrooveSlot` is a slot by type, `StepsPerBar` is 8, 16 or 32 by type, and `FilterGroove` is valid when made (1 to 64 steps, each 0 to 127). `GrooveBank` holds grooves in slot order, refuses two in one slot, and answers the pattern for any slot (an empty slot is a neutral pulse). It has no file path, no warnings and no discovery.
- `presets` is `RackPreset { name, category, patch }` and the names of the four bare templates. The catalog, its lookup by slug and alias, and its hints went to `crates/session/src/presets.rs` as text.
- A slice's label is a `SliceLabel`. `sanitize_printable_label`, the last hand-written name cleaner in the crate, is deleted; The codec reads a cue's label through `SliceLabel::salvaged`.
- The built-in templates name their zones, modules and cables through three crate-private macros (`z!`, `m!`, `c!`) over `id!`, shared with the tests. The numbers are the ones the templates had, so nothing a saved song refers to has moved.
- A graph and the order it runs in are one value. `Graph::compiled` is the graph's own `CompiledGraph`, kept through every change, so nothing above `sound` compiles a graph or holds one beside a zone. What an instrument does to every voice is a `Common` and how a zone plays a note is a `Playing`: each a small `Copy` value that is read, set and moved along a dial in one place, which the instrument and the zone hold and a voice copies.
- `FilterEffect` is the authored filter: the kernel's `FilterPatch` plus what its envelope follows, a `GrooveSlot` in the song's groove bank or a `NodeId` in its material. `EffectKind::Filter` carries it.
- Nothing is forwarded. `rack` and `mixer` no longer re-export `EnvMode`, `SampleLoopMode`, the gain functions or `dispatch_effect_kind`; a caller names the crate that defines the item.
- Went up to `cadence-model`: `music`, `macros`, a groove written out as material nodes, and a mixer target as a project address. Went up to `cadence-playback`: `MixerState`. Came down from the score: `FrameControls` and `FrameValue`, which are a sampler module's markers. Came down from `music`: MIDI note names, as `note`.
- `MixerParamTarget::format_normalized` and its compiled twin are gone from `sound`; formatting goes through `ParamSpec` in the model.
- The three `Instrument::demo_*` builders are `pub` because the model's demo song calls them.
- `control` addresses a control inside one rack. `InstrumentParam` names a parameter with a value and a specification (the rack's own, a zone's, a module's, a cable's amount). `MarkerRef` names one marker of one sampler. `Control` is either, and is what a panel pin, a macro, a modulation or a note's control may drive. `RackPathResolver` turns a typed name into a `Control`.
- Each owner has one getter and one setter per family, checked by the specification: `Instrument::{spec, param, check, set_param, set_position, marker, move_marker, contains, drivable}`, `Zone::{param, set_param, set_position}`, `Graph::{module_param, cable_spec}`, `ModuleKind` and `ModKind::{param, set_param, set_position, check}`, `EffectKind` the same, `Strip::param` (set through the mixer), `Duck::{param, set_param}`, `RackSend::LEVEL` and `ModLink::DEPTH`. `set_position` is the audio thread's entry: a place along the dial, no allocation, an absent address left alone. A refusal is `ParamError::{Absent, Refused(Refusal)}`.
- Each parameter enum is a table of name, label, spellings, update policy and `Spec`: `RackParam` (5), `ZoneParam` (8), `ModuleParam` (58), `EffectParam` (35), `OutParam` (2) and `DuckParam` (2). A kind hands out the specification resting at its own default: `ModuleKindTag::spec(param)`, `EffectKindTag::spec(param, grooves)`.
- A sampler's four markers are their own family, `SampleMarker`, and not module parameters. `SamplerParams::marker(marker, frames)` measures one against a loaded sample and gives a `Marker`: its frame, how far it may move while the marker opposite stays, and a dial along the sample. `move_marker` stops short of the marker opposite.
- `SamplerModule` is its sample path, its `SamplerParams` and its slices. It no longer repeats the eleven settings with methods copying them both ways.
- Turning a sampler's looping on releases one-shot and opens a loop that ends at or before its start. That rule is `SamplerParams::set_loop_mode`, and storing the loop-mode parameter goes through it, so there is one path where there were three.
- A cable's amount takes its range, unit and step from where it arrives: `cable_amount_spec(kind, port)`.
- `Rack::drivable` and `Instrument::drivable` answer whether something may drive a control, with the reason when not (`Undrivable::Absent`, `Undrivable::Structural`).
- `EffectPatch` and `Settings` are crate-private traits listing which field each parameter names. `Settings` is shared by `ModuleKind` and `RackModKind`, which used to reach an LFO's settings by converting to a `ModuleKind` and back.
- `mixer::Mixer` is every rack of a song as one value, rebuilt to "One kind of rack": `Mixer { racks, master, ducks }`, `Rack { id, strip, instrument: Option<Instrument>, output, sends }`, `Strip { name, chain, modulators, links, gain, pan }`. The master is a `Strip`, so it has no instrument, output or sends because it has no fields for them; `StripRef` names a strip and is also what a rack's output is. There are no roles: `RackKind`, `RackRole`, `OutStrip` and every `can_*` predicate are gone. Every type's fields are private to its own file (`strip.rs`, `rack.rs`, `racks.rs`, `effects.rs`, `modulation.rs`, `duck.rs`), and each is whole by construction (2026-12-14, step 3 (f2)): every operation is judged alone and refuses with a typed fact, `mixer::Refused`, and a refused change changes nothing. Each rule is stated once, as the check of the operation it guards, and the constructors (`Strip::new`, `Rack::new`, `Mixer::new`) are those operations made in turn, so there is no separate statement of what makes a mixer whole and nothing is made on a copy. `racks.rs` holds `Mixer` and every change to it: parameters (`spec`, `check`, `param`, `set_param`, `set_position`, `contains`, `drivable` over `MixerParam`), routing (`set_output`, `remove_send`) and structure (`add_rack`, `remove_rack`, `set_instrument`, `rename`, the effect, modulator, link and duck operations, `forget_lane`). It lends three things that keep themselves whole and cannot change what they are: `instrument_mut`, `effect_mut`, `modulator_mut`. `routing.rs` only reads (`reaches`, `may_feed_any`, `order`, `fed_by`, `members`, `send_columns`). A send exists as an address where routing allows it and the rack has room; it reads silent until a checked value raises it, and nothing is made by `set_position`. Solo is not in it yet (see "Still open").
- `instrument` is rebuilt (2026-12-14), as set out under "Interfaces for review": `Instrument`, `Zone`, `Graph`, `Module` and `Cable`, each whole by construction, refusing with typed facts (`instrument::Refused`, `graph::Refused`, `Malformed`, `samples::Refused`). `types.rs` (2,400 lines) is gone; the module is `mod.rs` (the instrument and its panel), `zone.rs`, `graph.rs`, `cable.rs`, `voice.rs`, `range.rs`, `modules.rs`, `params.rs`, `compile.rs`, `samples.rs`, `drum_keys.rs`, `templates.rs` and `tests.rs`. `Rack::check` no longer checks an instrument, and `Graph::compile` cannot fail.
- Left `sound` as text, not built, for the crate each belongs to: which zone typed words name (`crates/workspace/src/zone_words.rs`), the cursor that never gives a zone's identity twice (`crates/session/src/zone_ids.rs`), folding a channel's mix into a zone for a baked kit (`src/host/kit_fold.rs`) and reading a drum voice's key from its channel's name (`src/host/drum_names.rs`).
- Left `sound` on 2026-12-14 with the mixer: compiled automation (`CompiledMixerTarget`, `MixerBreakpoint`, `MixerAutomation`, `resolve_automation`, its check and `MAX_MIXER_AUTOMATIONS`) to `crates/playback/src/automation.rs`, declared in a crate that does not build yet, with its test; `ValueMode` to `cadence_music::curve`, built and tested, below the model's curves and the compiled score that both read it; what a mixer parameter, a link's target, a compiled target, a new modulator and an effect's badge are called to `crates/workspace/src/mixer_words.rs` as text. `cadence-sound` no longer depends on `anyhow`: the groove bank's three refusals are `filter_grooves::Refused`.
- Where a rack sends its sound is the mixer's to change: `Mixer::set_output` and a send's address accept exactly what `Mixer::may_feed_any` offers, so the list a view shows and the rule that refuses are one thing. A rack has no public setter.
- The free functions that took the master, the racks and the ducks as loose arguments are gone (`validate_rack_graph`, `validate_mixer_automations`, `valid_output_targets`). `MixerParamTarget` is `MixerParam { Strip, Send, Effect, Modulator, ModLink }`; `RackModulator`, `RackModLink`, `RackModTarget` and `OutParam` are `Modulator`, `ModLink`, `ModTarget` and `StripParam`, since a strip holds them and the master is one.

**`cadence-audio-codec` as it now stands.** Bytes in and bytes out. It opens no file, takes no path and no name, and has no `anyhow`.

- The whole surface: `decode(bytes, extension) -> Result<SampleData, Undecoded>`, `encode(&SampleFrames, &SampleMetadata) -> Result<Vec<u8>, Unwritten>`, `restate(wave, &SampleData, &SampleMetadata) -> Result<Vec<u8>, Unwritten>`, the two error types, `RATES` (4,000 to 384,000 Hz, for reading and writing alike) and `MAX_SAMPLE_FILE_BYTES` (128 MiB, which the store reads up to).
- `riff` is the one reader of chunks: `Chunks` is an iterator of name, body and place, past the padding of an odd body, and a chunk that runs past the end is the last. The reader of what a file states, the restater, the walk of labels inside a `LIST` and the decoder's look for `fmt ` and `data` all use it.
- `stated` reads what a file's chunks state into `SampleMetadata` and writes it back as chunks (`inst`, `smpl`, `cue `, `LIST`/`adtl`). Nothing is written of what is not stated.
- `wav` writes a sample as a 16-bit PCM WAV with what is stated of it, and restates an existing WAV: its audio in whatever form and every other chunk are kept as they were.
- `decode` reads WAV (PCM, floats, or Ogg Vorbis in its data chunk), WavPack, FLAC, Ogg Vorbis, MP3 and AIFF. `Undecoded` says why not by variant; the three that come from the decoder underneath carry what it said as a `Cause`, reached through `source()`.
- Compared with the reference: `baseline/reference/samples.tsv`, 1,046 facts about the 46 committed audio files and 56 made-up samples. 859 are the same, 192 differ as declared below, none undeclared. Every committed file decodes to the same audio and the same outline to the bit, is written back as the same bytes, and is restated as the same bytes, with its own statements and with others.
- Declared changes in behaviour, each for the owner to confirm:
  - A file that gives every key (0 to 127), or every velocity, states none. `inst` cannot leave either out, so the writer fills them in whenever a file gives its key, and such a file used to read back as stating every key. `Instrument::from_samples` takes a stated range as meant and does not spread the sample towards its neighbours, so a multisample of files that gave only their keys came out with every zone on every key. 166 of the 192 lines.
  - A sample tuned more than half a semitone from its key is given in `inst` as the key it is nearest, as `smpl` already gave it. The old writer left the stated key in `inst` and cut the tuning to fifty cents, and the reader, finding `smpl` on a key, took `inst`'s tuning whatever key `inst` named: a sample stated a whole semitone above 60 read back as 61 and fifty cents sharp. It reads back as 61. The reader now takes `inst`'s tuning for a sample `smpl` puts on its key only when `inst` names that key, so files the old writer made read right too.
  - A WAV is written at any rate a sample may be read at. Writing was held to the audio device's range (8,000 Hz up, `crates/playback/src/device.rs:4`), so a sample at 4,000 to 7,999 Hz could be loaded and not saved.
  - A WavPack stream made from a WAV states what that WAV did after its audio as well as before. The old reader joined the two saved pieces of the WAV and walked them as one file; the first piece ends with the header of the data chunk, whose length is the audio's, so the walk stopped there and nothing after the audio was ever read (`crates/core/src/sampler.rs:882`, `:928` at `191bc75b`). No committed file is WavPack, so the samples table does not show this; two tests that make a stream with wavicle's encoder do.
  - Why a file was not decoded is a variant, not a sentence. The decoder library's own wording is kept as the cause.
- Not pinned by anything: Ogg Vorbis inside a WAV, FLAC, Ogg and AIFF. No committed file is one and none can be made up in a test without an encoder; the code for them is the old code's calls in the old order. WavPack is pinned by round trips through wavicle's own encoder, a dev-dependency.
- Tests: 20. The seven codec tests of the old file, and the two in its library's test file that were the codec's, are rewritten on bytes made up in the test and on two committed demo samples through `include_bytes!`; nothing reads a file or makes a directory. `parse_filename_midi`'s test is in `cadence-sound` with the function.
- Deleted as rebuilt: `sampler.rs` and `sampler/tests.rs`. What they held that is not the codec's and is not rebuilt yet, by where it stands in `crates/core/src/sampler.rs` at `191bc75b`:
  - With the store: reading a sample's file within the size limit and decoding it (`load_sample_file`, `:752`); writing one atomically (`write_wav_with_metadata`, `:740`); which files are samples by extension (`is_supported_sample_ext`, `:1983`; the list itself is `cadence_sound::sample::SUPPORTED_SAMPLE_EXTENSIONS`); scanning sample roots within bounds (`SampleLibrary::rescan*`, `:1498-1600`, with `MAX_LIBRARY_ENTRIES` and `MAX_LIBRARY_SCAN_ITEMS`, `:23-24`); resolving a locator against the project's folder and the library's roots (`resolve_path*`, `resolve_dir*`, `list_folder_samples*`, `:1714-1893`); the decoded cache and its bound (`cache_prepared*`, `cached_*`, `sample_cache_bytes`, `MAX_CACHE_BYTES`, `:1280-1318`, `:1969`, `:25`); and a file made by a recording or a bounce, held to its place in the project (`GeneratedSample`, `:1142`). The directory operations a host supplies (`SampleFolders`, `:1169`) are the store's own.
  - With the sample browser lens: the catalog entry (`SampleEntry`, `:1119`), the typed query, the filtered list and the cursor (`visible_entries`, `selected_entry`, `:1417-1428`; `set_query`, `update_filter`, `move_cursor`, `:1601-1636`). They were fields of the same struct as the file scan and the cache.
  - With the session: a sample's path, label and name, which the decoder carried through to store on the decoded sample (`:150-152`); and what a recording measured (`RecordedWavStats`, `:1131`).
  - The library's four tests (`crates/core/src/sampler/tests.rs`: scan and cache bounds, the formats indexed, project-relative files winning and rebasing, a removed file leaving the cache) go with the store.
  - Gone: `pub use ParamDescriptor` (`:240`), a forward of a notation type through the codec.

**`cadence-model` as it now stands.** The authored project, rebuilt from the bottom. `lib.rs` declares what has been rebuilt: `project`, `scope`, `song`, `address`, `macros`, `modulation`, `controls`, `sketch`, `material` (`kind`, `transform`, `node`, `nodes`, `groove`), `arrangement` (`context`, `item`, `sheet`, `lane`, `section`, `param`, `form`, `laid`), `timing`, `measures` and `groove_bank`. Nothing else is on disk in it. 101 tests pass.

Added with the song compile (2026-12-14): `Parts` answers `steps`, `bar_map` and `lay`, which were `Project`'s, so that whoever holds the parts of a project can ask how long the song is and what shows where; and in `cadence-sound`, `LiveFlags::only` gives the flags for the lanes and racks that are still there.

Added with the live window (2026-12-14): `item::Phase::reads` is where a clock is, for an item and for a launch alike, and `Laid::node_time` asks it. `controls::hold` is the rule for which of the control stages a note passes hold a control (a control held already stays the stage's nearest whoever plays the note, and no more are held than a note carries); the model's listing of faults and the walk both ask it. A stage that is one too many is listed as a fault and no longer as a lock as well.

- `material::kind` says what a node yields (`Kind`: notes, a rhythm, a curve in a unit) and what a transform may need of it (`Need`: a place in time, occurrences, a pitch, a level, being notes, being a curve). `Kind::offers` is the one table between them. `Side` and `Sides` say what side inputs must be and how many.
- `material::transform` states everything that differs between the eighteen transforms once, on `TransformKind`: what it needs, its side inputs, what it yields, whether it may be switched off, and its settings. `Transform` is the kind with its settings; one list (`settings!`) says which field each `NodeParam` names, and reading, writing and checking a setting are written once against it. `Transform::period` is the one period rule.
- `NodeParam` is a table on the one specification in `notation`, like the families in `sound`. Against the golden table its 1,763 lines compare with one declared difference (a gate reads a note fraction, as every other length in steps does; 4 lines). It has three settings the old family lacked: `TimeNum`, `TimeDen` and `EveryInterval`. They change a node's period, so `is_structural` marks them as set by an edit and never driven.
- `material::node`: `Body` is a definition as plain data; `Node` is an identity, a name if it has one and a body that is well formed, behind private fields. `Body::malformed` is the one check of a definition on its own, and gives a typed `Malformed`.
- `material::nodes`: `Nodes` is every node of a song as one value. Each resolves to a kind and a period in one walk (`Walk`), which nothing in it writes per transform. It is changed through a `Draft` that must finish as a graph, as an `Arrangement` is; a refusal is a typed `Refused` or `Mistyped`. `resolve_where` reads the graph with some nodes stood in for by others, which is what a section's node overrides are.
- `measures` holds the three measures a transform, a lane and the conductor share (transpose, dynamics, swing), each specified once.
- `arrangement` is the lanes and what is written for them. **One kind of item on three kinds of sheet**: an `Item` is a stretch of a lane that plays a node or is silent, and the song, each section and each instance has a `Sheet` of them. A sheet keeps each lane free of overlaps. A `Lane` no longer holds the song's placements; it is the rack it plays, what it sets, and its launch slots.
- `arrangement::context`: `VoiceContext` (what a lane or an item sets for its own notes) and `ConductorContext` (what a section or an instance sets for everything in it) hold only values their specification accepts. `VoiceParam` and `ConductorParam` are tables on the one specification; their 726 golden lines compare with no new declared difference.
- `Arrangement` is always whole: every lane, section and instance that is named is there, identities and names are held once, instances do not overlap, and the song's own sheet holds only what says something there. It is changed through a `Draft`, which need not be whole until `Draft::finish`, the only way back to an `Arrangement`. A change of several steps is therefore checked once, at its end.
- `StandIns` are a section's or an instance's node overrides: a node has one stand-in or none. `Nodes::resolve_where` reads the graph through them.
- `cadence-music` gained `key::Key` (moved from the model, where the project also kept a root and a scale loose beside it), and `cadence-id` gained `SectionId`, `InstanceId` and `ItemId`.
- `project`: a `Project` is a `Song` (its own settings: title, key, tempo, meter, length, harmony, feel, end rule, live timing, groove bank), `Nodes`, a `Mixer` and an `Arrangement`, whole together. Each part is whole in itself; `Project::broken` is the one place that checks what crosses them: a lane plays a rack that has an instrument, what is played yields notes, a harmony is a degree curve, stand-ins are of one kind and leave a graph, everything fits the song's length, and the mixer follows lanes and nodes that are there. It is changed through a `Draft` whose parts are the three owners' own drafts; `Draft::finish` is the only way to a `Project`.
- `timing`: `Boundary`, `EditTiming` and `LiveTiming` as plain values.
- `cadence-music` gained `bars::BarMap` (moved from the model's `meter.rs`). It is built from a default meter and the stretches in another, and no longer reads a project; `Project::bar_map` hands it those stretches.
- `address`: an `Address` is one owner's own parameter name and what finds the owner: an instrument's on a rack (`InstrumentParam`), the mixer's (`MixerParam`), a node's setting (`NodeParam`), the arrangement's (`ContextParam`: what a lane, an item, a section or an instance sets), the song's tempo or feel, or a macro's value. Nothing is flattened and nothing converts between address kinds. A `Target` is what is moved: an address, or a sample marker on a rack, which is not a parameter of the project because its range is a loaded sample's length.
- `Parts` is the project's parts side by side, from a `Project` or from a `Draft`. It answers every question about an address in one place: its specification (`spec`), what is written there (`written`), whether a value would be taken (`check`), whether a target is there (`contains`), whether it may be moved (`drivable`), and what moves or holds it (`drivers`). The 139 golden lines for a macro's value compare with no new declared difference.
- `arrangement::param`: `ContextParam` and the arrangement's own reads and setter for it. Setting to nothing leaves a parameter to follow what lies under it.
- `macros`: eight slots (`MacroSlot`), each empty or holding a `Macro`: a name, how far it is turned, and up to sixteen `Binding`s. A binding sweeps a target's dial from one position to another and cannot be made off the dial or onto a macro. `Macros` keeps one rule across slots: one macro turns a target.
- `modulation`: a `Modulation` is a curve node moving one target; `Modulations` holds at most 256, one per identity and one per target.
- `Section` and `Instance` hold `Pins`: parameters held at a value while they play, one value per address.
- `Project` holds the modulations and macros beside its other parts and checks what crosses: a modulation's node yields a share, every target moved or held may be (`Refused::Undrivable`, naming the `Driver`), and a pinned value is one its specification takes (`Refused::Pinned`). `Draft::set_param` and `Draft::unset_param` are the one way to write a parameter by address; `Draft::forget_what_is_gone` stops everything that moves or holds what can no longer be moved, and `remove_lane` and `remove_node` call it.
- `cadence-notation` gained `Spec::SHARE` (a share from nothing to all, as a percentage) and `Step::HUNDREDTHS`; `cadence-sound`'s send level, its two private `share()` helpers and the model's macro value are that one statement. `cadence-sound` gained `Mixer::check` and `RackPatch::check` (whether a value would be taken, without setting it), and `cadence-id` gained `ModulationId`.
- Left the model for the workspace, which words things: a transform's summary ("Chance 30%"), the names of its input ports, a node's display name, and what an address and its owner are called on screen (badges, short labels, entity names). Each is derivable from the table and the specification. The address wording is in `crates/workspace/src/address_words.rs` as text on the old types, not built.
- Left the model for the session: how a change to a parameter reaches what is playing (`AddressClass`), in `crates/session/src/address_class.rs` as text, not built. See "Kept as found".
- `material::nodes`: a node resolves to four facts in the one walk, `Resolved { kind, period, length, repeats }`. `Body::carried` is what a node's stream passes through, derived from the transform table; `Graph::draws_on` is reachability through every input and every stand-in.
- Who reads a node is one typed list: `song::Reader`, `arrangement::Reader` and `project::Reader`, each beside its owner. `Parts::readers` yields every reader with the node it reads.
- `controls`: `Parts::note_controls` reads which controls a lane's notes lock, and which control stages are at fault there, as values. `cadence-sound` has `Instrument::note_control` for what a control stage's name locks, in place of `resolve_control_for_rack`.
- `timing`: `Project::lands` is where a change that waits for a boundary lands. `material::groove::written` is a filter groove as a curve node. `sketch`: `Project::sketch` is the built-in song, made through edits.
- `arrangement::section`: what a section and an instance set is one value, `Settings { conductor, stand_ins, pins }`, named by a `SettingsRef`, which cannot name the song. One edit changes a setting wherever it is set (`arrangement::Edit::Setting`), and one parameter address reaches a tempo or a feel there (`ContextParam::Conductor`). A `Sheet`'s public door only adds; putting a changed item back is the arrangement's.

*No source of the model waits to be rebuilt.* The last eleven files of old text were deleted on 2026-12-14 (4,501 lines: `domain.rs`, and in `material/` `types.rs`, `mutate.rs`, `validate.rs`, `graph.rs`, `diff.rs`, `set.rs`, `controls.rs`, `groove_nodes.rs`, `demo.rs`, `rack_edit_tests.rs`), each read in full first. What every definition in them became, or why it was not carried over and who called it, is under "The last of the old model" in "Interfaces for review". Before that, 3,002 lines left with the node, arrangement and score-parameter rebuilds, and 2,440 with the address layer.

- The evaluator was 159 methods on `Project` in five files. 56 of them never evaluated. They are now the graph's one walk (`Nodes::resolve`, `Resolved`), `Scope` (the key, meter, harmony, tempo and feel that hold at a place), `Lay` (what lies where), `Parts` (every question about an address) and `Parts::readers`. The other 103 are in `cadence-eval`.
- The static analysis of per-note controls, which was in the compiler file, is `controls.rs`. `diff_project_edits`, which was in the take module, is not carried over; see "The last of the old model".
- `Edit::FreezeNode` is gone. It evaluated a node inside the mutation path. Freezing is the evaluator's work and produces a node to add or a definition to put in a node's place.
- A project is changed by `Project::edited`, which checks and returns the project; nothing in the model compiles a score. `Project::candidate` is gone: a caller that must see the result compile first holds the returned project and compiles it.
- `Project::empty_with_config` is gone from here; a project made from preferences belongs with the preferences.
- Left for `cadence-session`, parked uncompiled: the performance (`live.rs`), takes, MIDI mapping and user configuration. Left for `cadence-workspace`: transport-follow paging.
- `MAX_LINKS` is now `cadence_sound::control::MAX_NOTE_CONTROLS`, since the model, the compiled score and the engine all size by it. `EventOrigin` moved to the compiled score's module.
- Not done: the 7,254-line material test file went to `cadence-eval` whole and has to be split back by what each test exercises, so the model's test accounting is open. One test-only method waits on that and fails the model's clippy until then.

**`cadence-playback` as it now stands.** The contract between deciding what plays and playing it, and nothing that reads the authored project. `lib.rs` declares what has been rebuilt: `moving`, `samples`, `sound`, `score` and `timeline`.

- `moving`: `Moving<T>`, a value at each step of a score, held or ramped toward the next, beginning again past its last step. One type for a position from 0 to 1 and for what a sampler marker follows.
- `samples`: `SampleBank`, the decoded sample of each sampler module that has one. It is in order of module and holds one to a module from the moment it is made, so finding one is a search that cannot be handed an unsorted bank. `find` gives a sample and its place, and `at` reads a place again for the same module, which is what lets a sampler voice look once and not on every frame.
- `sound`: `Sound`, what a score is played with. It holds the `Mixer` whole, the compiled graph of every zone, the live flags, the groove patterns, and everything that moves: instrument parameters, sampler markers, mixer parameters and level shapes, each a lane taken through `drive`, `drive_marker`, `drive_mixer` or `follow`, which refuse what the mixer does not hold, what does not take a value while a voice sounds, a second lane for one thing, and a lane of the wrong length (`Undriven`).
- `score`: `Score`, made only through `Builder`. An event is a rack's slot, its lane, where in the step it starts, its tones as they sound (`Tones<MidiNote>`) and its locks. The builder owns the rules: the rack has an instrument, each lock is one it takes and is there once, no more than a voice holds; within a step events sound in the order they start, then by rack, then in the order of their lanes. `Span` is a song with its end rule or a live window; `Tempo` is steady or stepped. `played_with` gives the same events another sound and tempo, and refuses a sound whose racks are not the ones the score was made with.
- `timeline`: `Region` (at least one step, an end that can be counted), `Segment` and `Timeline`. One path for the song position, used with and without the song's end. A segment answers the three things asked about where the song is: the step heard (`song_step`), the step a clock that follows the song reads, which runs on past the end of a song that does not loop (`song_step_onward`), and the step the song's own settings are read at, which stays at its last (`song_step_held`).
- A score no longer carries the song's title, key, meter or bar count. Nothing that plays it read them.
- Declared change in behaviour: a lock's position and a lane's values are in range when made (see "Kept as found"), where the old `validate` refused a score that held one out of range or not a number. Nothing now makes a score by its fields.
- Deleted: `mixer_state.rs` and `automation.rs`, whose content is `Sound` and `Moving`.
- On disk and not declared, until the engine and the audio side are rebuilt (step 5): `capture.rs`, `device.rs`, `midi.rs`, `snapshot.rs`. The first three compiled; all four are what the audio side reports and takes, and are rebuilt with the engine's side of each.
- Where an event came from (lane, item, node, the node's own time) is not in the score. The evaluator gives it beside the score, for the views that ask.
- Test accounting: 19 here (3 moving, 2 samples, 5 sound, 6 score, 3 timeline). The one old test of the bank is rewritten as the first of the two. The two that started from a compiled demo project come back with the evaluator.

**`cadence-eval` as it now stands.** Reading a project: what a node yields at any time, and what a parameter is at any moment of the song. `lib.rs` declares what has been rebuilt: `walk`, `curve`, `stream`, `notes`, `clock`, `draw`, `driven`, `conductor`, `played`, `sound`, `song`, `window`. A song compiles to a score, and so does a window of a live transport, and a take played again is a run of such windows. Every line of the fifteen golden tables is accounted for: the song and the two live windows of the built-in sketch and of each of the twelve projects on disk, and both takes, are the golden ones line for line but for the head lines a score no longer has (see "Baseline").

- One walk, `Walk::read`, generic over what a node yields (`Yield`): a curve at a point of time, or a stream of hits or notes a step at a time. It finds the node that stands in, passes through a stage switched off, bounds the depth, and sends on the three stages that move a reading by whole steps (a shift, an alternation, a join) for every yield at once. A stretch and a reversal are asked of the yield, because a point and a step take them differently. Every other stage is the yield's own.
- `clock` says once what each of the five time stages does to time, and what playing late means for a swing and a ratchet (`late`, `Landed`). The readers take it from there; the playhead and the trace will.
- `stream`: `Struck` is what hits and notes share. A stretch, a reversal, a chance and a stack are written once against it. A `Hit` is when and how hard, and the hits of a node of notes are when its notes are struck, so a gate is read one way whether it is a rhythm or notes.
- `notes`: `Sounding` is a note as it sounds in a step (offset, tones, the key of the step it was written at, the control stages it passed). The eleven stages only notes pass, each once. `struck` turns written notes into what sounds (condition, chance, harmony, retrigger) for a node's own notes and a variation's changes, and will for an item's exceptions.
- `walk`: `Whose` says whose settings a reading takes (a node alone; the song at each step; an item, from the first step it shows at; a node launched over the song, which follows the harmony at each step as an item does). `Place` is what holds at one step (scope, song step, harmony). `Seat` is a place that can find the one a step before it, which a swing and a ratchet read. `Walk::takes` folds over a chain for whether it takes the song's harmony and feel, once for each node and scope. `Walk::rate` is how many steps of what a node is made from pass in one of its own.
- `driven`: the one precedence, a hand over a modulation over a pin over a macro over what is written (`Walk::moved`), read as a value (`value`), as a place along the dial (`position`) or as a sampler's marker (`marker`). A strip's gain under a modulation is its fader, scaled (`Gain::Heard`, `Gain::Fader`).
- `draw`: the two draws, the same every time they are asked for.
- `conductor`: the tempo at a song step and the feel where a scope holds. An instance sets over its section and its section over the song; at each of the three, what moves a setting is read before what is written there, and the nearest to say anything has the say.
- `played`: what a lane sounds at a step, for an item (`Walk::played`) and for a node launched over the lane (`Walk::launched`), through one reading: the node, where it and the song are (`At`), whose settings hold, and the item when there is one. The item's own notes for a step are read in the place of its node's; the lane's and the item's voice are given (transpositions add, dynamics multiply), then the feel (the item's, else the lane's, else the conductor's, and none for a chain that swings itself). Each note names the controls it holds on the lane's rack: a stage's name is resolved by the rack itself (`Instrument::note_control`), remembered for each rack and stage, and `controls::hold` in the model says which stages hold. A launch and an audition play nodes the arrangement lays nowhere, so the walk cannot ask the model's listing of what each lane's stages lock; the two share the resolver and the rule. The compile writes exactly this into the score, and a view that asks what plays somewhere asks the same function. `Walk::written` is the same reading run backwards: the degree to write at a song step of an item's node for the item to sound a given note there, through the lane's and the item's transposition (one definition for both directions, `Walk::transposition`) and the harmony the item follows; whatever it gives, played again, sounds the note.
- `sound`: `sound::sound` makes the `Sound` a score is played with, read by one walk or by one for each passage of a window (`Readers`). A `Part` is a target that is part of the sound (an instrument's parameter, a mixer's, a sampler's marker); nodes, the arrangement, the song and the macros are not. A part is given a lane when any passage has it somewhere at one step and elsewhere at another (`Walk::moves`), and when two passages have it at rest in different places; each step of a lane is read by the walk of its passage. One that rests in one place everywhere is set in the score's copy of the mixer before the instruments are compiled; a strip whose gain a modulation moves gets a lane that scales it, and a lane for its fader only if the fader moves too. Flags for lanes and racks that are gone are dropped. The mixer and what its filters follow (`Walk::pattern`) are the first walk's.
- `song`: `Walk::song` is the song as a `Score`, through `score::Builder`, at the tempo of each step. `Walk::sung` gives every note with its lane, the stretch it shows in and its song step, for the compile and for whoever asks where a note came from. `Walk::resounded` gives a score of the song the tempo and the sound the song has now and leaves its notes as they were read, over `Score::played_with`; it refuses a score that is not a song's.
- `window`: a `Window` is a stretch of a live transport, read passage by passage. A `Passage` is the song as it stands from one transport step until the next passage begins: its parts, which lanes are heard, what is launched over its lanes (`Launched`), where its timeline has the song, and what hands hold. A change that waits for a boundary begins a passage there, so the steps before it are played as the song was; that is why one window reads more than one version of a song. On a lane with a launch only the launch plays; any other lane plays what is written where the timeline has the song. An `Audition` is a node heard for itself on a rack in the place of whatever the lanes play there, and alone it is all that is heard. A window has one mixer, the first passage's, and every passage is read through it, so a later passage cannot bring a second mixer into a score. `Window::compile` is the score, `Window::sounded` every note with where it came from (`Origin`), `Window::resounded` the same notes with the sound as it is now, and `window::waits` whether a song as it is about to be can wait for a boundary: it can when the mixer and what each filter follows are the same in both, which is everything a window has one of.
- `window::Run` is a stretch of a live transport of any length, read back as the passages heard over it, which is what a take played again is. `Run::windows` cuts it into windows of no more than so many steps. A window has one mixer and one say on which racks are heard, so a new one begins with each passage that brings another of either (`Passage::holds`: the song can wait, and the same racks are heard, `LiveFlags::same_racks`), and otherwise where the one before is full. Turning a take's recorded changes into passages is the session's.
- `freeze`: `Walk::frozen` writes a node out, as what it yields over a stretch of its own steps read for itself: notes where they are struck, each strike a note that always sounds; a rhythm as a hit wherever anything is struck; a curve as a point a step, moving as the node does. It gives a definition (`Body`) of the node's kind. Adding it as a node, or putting it in a node's place, is the model's edit, which is where an identity and a name are given and checked. How long a stretch may be is the kind's own rule (`Kind::longest`, which a definition's length is checked by as well). Notes are written out as something else by the same module, over one round of them: `Walk::rhythm_of`, the rhythm they are struck in, and `Walk::contour_of`, the line they take through the scale as a held curve of degrees.
- `trail`: every reading of every node goes through `Walk::read`, so that function notes them when asked to: `Walk::traced` does some reading and gives each node read, the node asked for where another stood in, when on its own clock, by which other reading, what it yielded (`Seen`: notes, hits, a value) or why it could not be read, and whether it was recalled from an earlier reading. Which input a stage reads, and when, is stated nowhere else. It is what a note inspector, a stage's input and output, and an activity light on a node are read from.
- `playhead`: a node read for where its clock is. It is a third thing a node can be read for, beside a curve and a stream, and goes through `Walk::read` as they do; a stretch and a reversal mean for it what they mean for what the input yields. `Walk::clocks` gives each node reached from a node at a time, as far as written nodes, and when on its own clock. It has no map of the graph of its own.
- `song`: `Walk::over` is what lanes play over a stretch of the song, heard or not: each note an item strikes, with its `Spot` (the lane, the stretch the item shows over, the song step, and which of the notes struck in that step it is). The song's own reading (`Walk::sung`, the lanes that are heard, over all of it) and the reading a score view draws from (`Walk::sounding`, a stretch and whatever is still held when it begins) are both that one function. A view's notes are therefore the compile's notes, read the same way, and each comes with where it is from.
- Declared changes in behaviour, each for the owner to confirm:
  - A swing and a ratchet carry a late note into the next step only where the item already shows at the step before. The old stages read one step back whatever lay there, while the lane's feel did not; this is the feel's rule for both.
  - A node read for itself has a step before it at every step. The old code gave it none at step zero and below.
  - A note carried over a change of key keeps the key it was written in and is still moved by the stages above it. The old code rewrote it as a fixed note, which transposition and folding then left alone.
  - Under a stage that follows a curve, the notes a swing or a ratchet carries are no longer moved by the song's harmony as well.
  - A rhythm with hits off the grid reads one way: a chance draws once for each hit, a reversal mirrors when each is struck, and a stretch takes what falls in its window. Read as a gate, the old code decided these by whole steps.
  - An arpeggio orders the tones it finds held by the note each sounds in its own key, where the old code read all of them in the key of the step being played.
  - Every setting of a stage that something moves is held within its specification. The old code clamped some where they were used and not others.
  - For the tempo and the conductor's feel, the nearest to say anything has the say: the instance, then its section, then the song. The old code read what moved the section's setting before the instance's written one, so a modulated section tempo overrode a tempo an instance set for itself. (It had no address for an instance's setting; that is one of the three decisions awaiting the owner.)
  - A filter that follows a curve takes its steps to the bar from every stretch along the curve's main input, wherever it stands and whatever stands in for it, and not from the outermost stage alone. Twice the pace is still thirty-two steps to the bar, half is eight, and anything else sixteen.
  - A marker a macro at rest turns is a lane with a value for every step of the score, where the old code wrote a lane of one value. The sound refuses a lane of any other length.
  - A hand on something that cannot be driven holds nothing: a rack or an effect that is gone, a setting that changes what is built, a send that was never raised. The old code skipped the first two for an instrument's parameter. For the mixer it wrote the lane whatever it named, and where something drove a send that was not there it made the send in the score (`upsert_rack_send`); now a send is there to move once it has been raised, as "Interfaces for review" already says for the model.
  - Where one note passes two stages that lock the same control, the locks keep the order of the stages from the node outward and the one nearest the lane has the say. The old code kept the first stage's place in the order and overwrote its value.
  - What may wait for a boundary is everything but the mixer and what a filter follows. The old rule (`timeline_compatible`) also had a change of tempo, of meter, of key, of a macro bound to the sound and of a modulation of the sound heard at once, because its sound lanes were laid out from one project. Lanes are now laid out from every passage and read passage by passage, so those changes land where the owner's timing says, like any other edit.
  - Past the end of a song that carries on, the tempo stays as it was at the song's last step, as everything of the sound already did. The old code read the tempo at the step the song would have reached, so a tempo written over the length of the song began again from its start while the sound held.
  - A launch's node step, the place it is read in and its odd steps come from one reading of where the song is (`song_step_onward`). In a passage whose timeline has not begun, a launch is read on the transport's clock like one with no timeline. The old code played a launch on its own clock there and kept one on the song's clock silent.
  - An audition is the window's, not each passage's, and its node is looked for in the song of the passage heard and nowhere else. The old code carried one on every segment and fell back to the project the mixer came from.
  - The evaluator no longer makes a rack for an audition in a song that has none to play it on. An audition names a rack of the mixer; one that plays no notes sounds nothing. A rack to hear a node on is a provisional layer over the song, the session's to lay (see "Deleted as rebuilt").
  - Which racks are heard is read of the first passage. The old compile took the flags heard now beside the segments' own.
  - A live score carries where playback stops by itself and no end rule; the rule is in each passage's timeline.
  - A control stage that is one too many for a note is listed as a fault and holds nothing: the song plays, and each note holds the sixteen of the stages nearest its lane. The old compile and the old live compile refused the whole song for it (`crates/core/src/material/compile.rs:1163` at `191bc75b`), and `docs/spec/arrangement-space.md:135-140` has the edit that makes it refused. It is now a fault of the same kind as a name that is no control of the lane's rack or a control held twice, which never refused anything: whether a stage is one too many depends on the lane and the rack it is heard on, so an edit to a node, a lane or an instrument can each make one. The model's listing used to give the stage as a lock as well. For the owner to confirm.
  - A score a take's playback takes up in the middle of a window covers the steps from there to that window's end. The old compile wrote the whole window again for each, from its first step, to be taken up part-way.
  - A curve is written out over as many steps as a curve may have (a song's length). The old freeze held every kind to the 1,024 steps of written notes.
  - A trail holds what was read. An input that was not read is not in it: the other side of an alternation, the inputs of a join that are not playing, the sides of a stage switched off. The old source tree listed both sides of an alternation and every input of a join with the step each would have been read at.
  - The playhead of reversed notes runs backwards within a step, as the notes are read. The old clock map ran it forwards within each reversed step, which is how the old evaluator read them.
  - Notes are written out as a rhythm and as a line by reading them, written or made, over the whole round they take. A written note that sounds only on some passes, or by chance, is in them where it sounds. The old functions took every written note at its step whatever its condition, and evaluated made notes a step at a time. The line may be as long as a curve may be, not 1,024 steps.
  - A note in a view is named by its item, its song step and which of the notes struck there it is, in the order played. The old key counted compiled events in the order of their offsets. Neither is kept in a file.
- Tests rewritten with the rebuild: the walk's and the song's are rewritten here (20 for the song: clocks, voice, feel and its carry, an item's own notes, locks, the conductor, lanes of the sound, a scaled strip, a hand, markers, a filter's pattern at 8, 16 and 32, mutes and solos, tempo by step, and the sketch whole). The live window's are rewritten too (14: a window over a song against the song's own score for the sketch and for a song with sections, a pickup, a silence, harmony, feel and an instance's tempo; slots; the end of a song that carries on; a launch on each of the three clocks, before it lands and on a lane beside another on one rack, with the controls its notes hold; no timeline; a later passage with its own song and its own hands; a lane whose rack the window does not have; an audition, with and without the rest; where playback stops; the tempo past the end; what may wait; re-sounding both kinds of score; a run cut into windows), and the note written for a played one (1, a round trip from the lowest note to the highest). Writing a node out has its own (6: each kind read back beside its source, how long a stretch may be, and notes as a rhythm and as a line), the trail 4, the clocks 5, and a stretch of lanes read for a view 2. The eight tests that were in `trace.rs` went with it: what they held of stand-ins and of a control held twice is the model's and tested there (`project/tests.rs`, `project/tests/controls.rs`, `material/nodes.rs`) and in `walk.rs`; what they held of which input is read when is the trail's and the clocks' tests; what a lane's step came to is the lens's to put together (below).
- **The old test file is deleted** (`tests.rs`, 65 tests; at `191bc75b` it is `crates/core/src/material/tests.rs`), with every behaviour it asserted accounted for, 206 in all:
  - 123 were already asserted by a rebuilt test.
  - 45 were asserted by none and now are, each with the old numbers: 30 here (where a note is heard: key, harmony, an instance's settings, pickups and tails, a launch, the conductor by macro, modulation and hand; and stages, hands and the sound: a strike carried past a swung step, reversal, a stretch reversed, notes written out, a macro on an item's dynamics, hands on a stage, a lane, the feel and a tempo, a scaled strip, a ramp made by stages, a compiled cable's amount), 9 in `cadence-model` (what a zone, a module, a cable, an effect and an item take with them or keep when moved, a harmony's node, an unnamed node's readers, each setting's two nudge steps) and 6 in `cadence-sound` and `cadence-music` (control names, a compiled cable's amount, spelling in any key).
  - 5 changed on purpose, each declared and tested as it now is: a seventeenth per-note control (a listed fault, above); a score's lock and lane values brought into range (under `cadence-playback`); what may wait for a boundary, twice (above); and an effect's identity taken by another in one change (under the project, in "Interfaces for review"), which this accounting found.
  - 18 went with what they tested: a second listing or reading that was checked against the first (who reads a node, a lane's notes for a view, `resolve_placement`, which placement made an event); helpers that are no more (`NodeBody::nudged`, `chain`, `with_main_source`, `is_inline_node`, `placements_playing`, `node_in_use`, `lane_plays`, `max_id`, `Block`); and states a type now rules out (an identity of zero, a score with corrupt ranges, points out of order, a rack's role, a lane replaced whole, a Euclidean rhythm's pulses nudged past its steps).
  - 15 are of things not rebuilt yet. By the old test's name, to be read at `191bc75b` when each is built:
    - With the session: the edits between two projects found and replayed, both ways (`typed_rack_and_effect_edits_enforce_structural_invariants_and_round_trip`, `reorder_lane_moves_lane_validates_bounds_and_round_trips_diff`); a hand held, released, counted and dropped with its rack (`a_live_value_is_heard_in_place_of_the_curve_until_it_is_released`); a take replaying held values over the steps they were held (`a_take_replays_live_values_on_the_steps_they_were_set_and_released`, and the last part of `unified_param_precedence_section_values_score_live_values_and_step_bpm`); which changes can be taken up without building the sound again (`compatibility_classification_mixed_macros_section_values_and_tempo_overrides`, `patch_score_sound_updates_section_pinned_params_and_tracks_structural_compatibility`); no playhead under a silence (`silence_items_validate_block_lower_sheets_and_emit_no_events`).
    - With the workspace: a node's one-line summary (`node_body_summary_names_scalar_parameters`); an item carried between the song's sheet and a section's (`a_block_on_any_sheet_is_read_and_written_as_it_lies_on_the_song`, `a_placement_taken_into_a_section_sounds_there_as_it_did_on_the_song`); no note drawn under a silence (the same silence test); stepping to the next note within a step (`is_inline_node_sample_placement_step_and_adjacent_event_substep_invariants`).
    - With formats: a phase read from and written to text (`phase_mode_parses_formats_and_validates_song_placement_rules`).
- **The note memo is kept under whose reading it is.** A window reads every lane in one walk and never forgets; two lanes playing one swung node gave each other's carried notes, two events or none at the step after a round where the song has one. The key now holds the reader (an item by which it is, where it lies and the step it first shows at; the song; a launch; a node alone) beside the node, the step, the song step, the instance and the harmony. `Walk::forget` only bounds what is held. Test: `two_lanes_that_play_one_node_each_carry_what_their_own_item_read`, which failed before.
- Deleted as rebuilt: `evaluate.rs`, `events.rs`, `compile.rs`, `evaluator.rs`, `live.rs`, `freeze.rs`, `trace.rs`, `playhead.rs`, `playhead/clocks.rs`, `arrangement.rs`. What they held that is not rebuilt yet, by where it stands in the reference checkout at `191bc75b`:
  - With the session, from `crates/core/src/material/live.rs`: the length of a live window (`LIVE_RING_BARS`, `LIVE_RING_STEPS`, `:20-21`), which is whoever asks for a window's to choose; the rack made up for an audition in a song with none (`AUDITION_RACK_ID` and "Audition Init", `:23`, `:412`), to be a provisional layer over the song; `override_valid` (`:800`), whether a launch still names a lane and a node of the song; and `sound_patch_compatible` with `has_dynamic_tempo` (`:727`, `:707`), which compared two projects field by field to say that a change left every note as it was. `resounded` takes that on the caller's word; the owner of the answer is to be the `Edit`, which knows what it touches.
  - With the session: the degree a played note is written as in a node that no item plays at the step. For an item it is `Walk::written` (was `recorded_pitch`, `crates/core/src/material/eval.rs:2915`). Where nothing played the node, the old editor read the conductor's settings at the step and no voice at all (`crates/app/src/controller/editor/workspace/subject.rs:337-351` at `191bc75b`); which reading that should be the back of depends on how such a node is heard while it is played into, which the session decides.
  - Accounted for with 4g, nothing of them left to rebuild in the evaluator: `preview_node` and `preview_notes` (`eval.rs:2109`, `:2129`) are `Walk::notes`, `Walk::hits` and `Walk::curve` read over some steps; `sampler_controls_at` (`:746`) is `Walk::marker` at a `Moment::Time`; `extract_rhythm` and `extract_contour` (`:2754`, `:2802`) are `Walk::rhythm_of` and `Walk::contour_of`; `pitch_midi` and `midi_to_degree` (`:2883`, `:2887`) are `Key::note` and `Key::spell` in `cadence-music`. `resolve_placement` and `resolve_block_with_flags` (`:2143`, `:2173`) are `Walk::played`, and go with the projection.
  - With the lens that shows a lane's step (was `StepTrace` and `trace_step`, `crates/core/src/material/trace.rs:129`): whether the step sounded, was a rest of its material, is under a silence (and what is under that) or has nothing. Each part is there to be put together: `Lay::at` and `Lay::over` in the model, `Walk::seat` for the key and the harmony, `Walk::played` for the notes and a trail for what they were read from. What a stage and its inputs are called (`node_name`, `summary`, `role`) is the model's and the lens's wording.
  - With the session and the lens that draws playheads (was `pattern_playback_live`, `crates/core/src/playback.rs:126`): who reads a node at a moment of the transport. That function went through the lanes, the launches, the audition, the harmony, the modulations and the filters' patterns by itself, beside the live compile doing the same for sound. What each lane reads at a transport step is worked out in `Window::notes`, privately, to sound its notes; the playheads are to be asked of that same reading with `Walk::clocks`, and no second list of who plays what is to be written.
  - With the lens that draws an item's notes on the clock of a node it is made from (was `SourcePass`, `crates/core/src/playback/clocks.rs:369`, used by `crates/app/src/controller/editor/phrase_bloom/ghosts.rs:137`): the song steps at which the item reads a stretch of the node, and where a note of the song falls on the node's clock. Both are in the trail of `Walk::played` read over the item's stretch, which holds every reading of the node with its step.
  - `consuming_nodes` (`crates/core/src/playback.rs:366`), every node that draws on a node, stand-ins included, is a question of the graph and the model's (`Nodes::readers`, `Nodes::draws_on`).
  - With the score lens (was `crates/core/src/arrangement_view.rs`): a note found again by what names it (`event_by_key`, `:195`) is `Walk::played` for the stretch `Lay::at` gives and the `nth` of a `Spot`; the note under a cursor and the one before or after it on a lane (`event_at`, `:220`; `adjacent_event`, `:265`) are the lens's own stepping over `Walk::over`; what a note was read from (`inspect_event`, `:421`) is a trail of `Walk::played`. Whether a lane or its rack is muted is `LiveFlags`, asked by the lens. How many steps and notes a view may ask for (`MAX_VISIBLE_STEPS`, `MAX_VISIBLE_NOTES`, `:16-21`) is the lens's to say.
- Settled with the live window: one window does read more than one version of a song. A segment was what is heard from a transport step on, and the session made one for each change waiting for a boundary by applying it to a copy of everything it held. That is a `Passage`, and each has its own walk.

**`cadence-engine` as it now stands.** `lib.rs` declares the voice kernel (`modular_voice`), the voices that play it (`voices`) and the step clock (`scheduler`). The kernel is 3,492 lines where it was 4,196, with the same arithmetic in the same order in every node and every per-frame function.

- A voice runs `sound`'s compiled graph, which it keeps by value (`Option<CompiledGraph>`), and each node holds `sound`'s settings for its kind. The engine has no copy of either: `ModuleParams`, the voice's own arrays of modules and cables with their counts and filler values, and its own lookups from an identity to a place are gone.
- What a node is asked that depends on its kind is one trait, `VoiceModule`, with the settings as an associated type (`type Settings: ModuleSettings`). Pointing a node at a module, moving one setting along its dial, and following what is written to a sounding zone are each written once over that type; the last is `sound`'s `ModuleSettings::follow`, which reads `sound`'s own table of which parameters reach a sounding voice at once.
- A note is staged with the zone, how the note plays it and what its instrument does to it: `ZoneTriggerSpec { zone, samples, sample_rate, bpm, playing: Playing, common: Common }`. The zone carries its own compiled graph. A sounding voice is sent after what is written with `aim` and `follow_zone`, which take the same two values, so a level, a pan and a tuning are brought into range once, in `sound`.
- A note is started in two typed steps. `ModularVoice::stage(&spec)` points the voice at a zone and returns `Staged`, which is the only thing that takes what one note's locks and modulation say (`dial`, `cable`, `frames`, each with whether the note holds it) and the only way to `start` a note or `take_over` a sounding voice. It is `#[must_use]`.
- Where a sampler finds its sample is a value: `SampleSource::Rack { rack, zone }` or `Preview` in what a note is given, and in the node the bank's key with the place it was last found, read through `SampleBank::at` and `find`.
- What is watched of a voice is reported by identity: `render_block_watched` calls back with `Watched::Module(ModuleId)` or `Watched::Cable(CableId)` and a peak, and holds no array that a caller indexes.
- Nodes keep their fields. The voice asks an envelope whether it is releasing, done, how loud, and whether it runs once; a sampler whether it is playing, releasing, how loud, and whether it plays once; a filter how much a note's velocity opens it. A resonator holds what its bank was last set to as one value (`Option<Applied>`), in place of six fields, a flag and a counter that existed only in test builds.
- Production code has no `#[cfg(test)]` item and no method that only a test calls. The count of what the heap is asked for is `heap_probe.rs`, a test-only module of the crate.
- The kernel has 70 tests, each beside what it tests: 37 at the foot of the ten node files, where they read that node's private state, and 33 of the voice as a whole in `modular_voice/tests.rs`. They share zones, notes and samples built in memory by `modular_voice/fixture.rs`. The file they replace had 31 tests (not 34, as was written here), many of several cases each; every assertion was carried over with its number and its tolerance. One test changed what it measures: it wrote to a zone inside the stretch where the heap must not be asked for anything, and writing a zone compiles its graph, which allocates and is for whoever writes zones, away from the audio thread. It now measures following a written zone and rendering.
- A voice holds as many of a note's settings as a note carries locks (`MAX_NOTE_CONTROLS`, the score's own number), runs at one rate stated once (`voice_rate`), and is choked at the rate it runs at.
- `voices` is what plays the kernel. A `Voice` is a kernel, the instrument's `Shaping` of it (level, pan and filter, with their four-millisecond glides), and what it is sounding: where it came from (`Origin::Score`, `Live`, `Audition`, each with the rack and zone by identity, or `Preview`), its key, its choke group, how long it is held, and what its note was `Given`.
- `Given` is what a note is given by its instrument and its zone, as `sound`'s own `Common` and `Playing`: what is written, then what the lanes on its rack have at the note's place, then the note's own locks, which hold. A sounding voice follows whatever it does not hold. The engine has no copy of a rack's or a zone's settings and no table of which is which.
- `Pool` is the 256 voices, and its public interface is what can be asked of them: `play` a note of the score, `key_down` and `key_up`, `hit`, `audition`, `audition_sample`, `audition_instrument`, `follow` the transport, `rewritten` when the sound is, `render` into a `Block`, and `release_keys`, `stop_auditions`, `clear`. `clear` stops every voice and forgets the keys held, the fades and the pitches remembered, as one act. A sounding voice is told the tempo one way, by `follow`. Every note is started in one place, `Voice::strike`, the only caller of the kernel's `stage`. Racks are named by identity throughout, so nothing is renumbered when the sound is written anew: `rewritten` drops what plays a rack that is gone or has no instrument.
- `Block` is where voices render: each rack's sound and scope and the preview, read back by slot. A voice being tried out on a rack that is not heard goes to the preview and still shows on its rack's scope.
- `Scheduler` is the step clock: when a step is due, the notes of a step that start on it handed over at once, and the others kept until their frame, each with its locks, its seed and its rack by identity. It returns how many notes it had no room to keep. Where a score stops and where its lanes are read past its end are the score's (`Score::stops_at`, `Score::lanes_at`).
- The voices and the step clock have 55 tests: 28 of the pool through its public interface (`voices/tests.rs`), 8 of which voice is taken, how it fades, how long something tried out is held and what a zone last reached (in `pool.rs`, where they read the pool's private state), 7 of the shaping, 2 of what a note is given, 2 of the keys held and 8 of the step clock, on sounds and scores built in memory by `voices/fixture.rs`. Thirty-five rules were each broken on purpose to see that a test fails. Four did not fail a test at first, and each time the test was at fault or showed something: a late note starting before the next step (at 48 kHz the limit is never reached, so the test runs at 16 kHz); a fade whose rack is gone (dropped by two paths, now each pinned by itself); the keys held when the voices are cleared (the test now strikes a key afterwards); and the tempo reaching a sounding voice (two routes, now one). The old engine's own tests are accounted for in the table below.
- Declared changes in behaviour, each for the owner to confirm: (a) when a zone is taken out while one of its voices sounds, a level or pan of the zone that the note does not hold stays where it last was, where it used to return to what the note started with; (b) a sample tried out by itself is heard at the level and pan of the zone it is given in, where it was always at unity and in the centre; (c) what a note's locks say of one sampler's start, end and loop edges is applied together, each edge stopping short of the others as they will all be, where they were applied one at a time in the order written; (d) a note waiting to start whose rack is taken out is dropped when it falls due, where it was dropped when the racks were renumbered. No audible difference is expected from (c) or (d) in any committed project.
- `modular_voice`, `voices` and `scheduler` are `pub` only until the audio kernel that drives them is rebuilt (5f), when the crate's public interface is what a host starts and reads.
- On disk and not declared, each until it is rebuilt: `audio/` (the old pool, voice wrapper and scheduler are rebuilt and deleted; `audio/mod.rs` still names them; `audio/tests.rs` stays until the last step in the table below has taken its rows; the rest at 5f and 5g), `mix_engine.rs` and `mix_engine/` (5e), `midi/` (5h), `test_fixtures.rs` (with what uses it), and `tests/engine_integration/` (with the kernel and the render).

**The old engine's tests** (`crates/engine/src/audio/tests.rs`, 60 tests), each by what it pins and where that is pinned now. A step number means the layer is not rebuilt and the test is read again there; tests marked *by name* have not been read in full yet. The file stays until its last row is taken.

| Old test (line) | What of it the voices, the clock or a lower crate hold | Pinned by | What is left, and where |
|---|---|---|---|
| `offline_render_is_deterministic_and_produces_non_silent_wav` (122) | | | 5g *by name* |
| `sub_step_frame_scheduler_fires_events_at_exact_fractional_offsets` (142) | A note half a step in starts half a step's frames in | `scheduler`: `notes_on_the_step_are_played_at_once_and_the_others_wait_for_their_frames` | The rendered onset, 5g |
| `silent_runtime_handles_transport_live_jam_notes_audition_and_score_hotswap` (191) | A key sounds with the transport stopped; an instrument and a sample are tried out | `a_key_holds_its_note_until_it_comes_up`, `what_is_not_in_the_song_is_tried_out_on_the_preview_alone` | Play, seek, reset and a score swapped while running, 5f |
| `polyphonic_chords_and_channel_send_delay_render_cleanly` (236) | A chord is a voice for each tone | `a_chord_sounds_a_voice_for_each_tone` | A send that moves, into a delay on a return, 5e and 5g |
| `live_window_stop_at_halts_engine_and_mono_legato_retargets_single_voice` (305) | Where a score stops; one voice for a zone played one note at a time | `cadence-playback`'s tests of `Score::stops_at`; `a_zone_played_one_note_at_a_time_keeps_one_voice` | The transport halting, 5f |
| `mono_live_reattack_moves_between_layers_and_restores_other_held_keys` (345) | All six of its cases | `pool`: `a_key_struck_again_moves_between_layers_and_each_layer_falls_back_to_a_key_it_holds` | |
| `acid_303_accent_and_percussion_rack_with_hat_choke_render_cleanly` (618) | A zone chokes the others of its group | `a_zone_chokes_the_others_of_its_group_on_its_own_rack` | An accent's level and a clean render, 5g |
| `per_channel_stem_export_writes_master_and_isolated_audio_stems` (733) | | | 5g *by name* |
| `unity_master_output_has_no_hidden_tanh_attenuation` (801) | | | 5e *by name* |
| `multizone_rack_survives_live_edit_unclamped_gain_choke_and_filter_isolation` (876) | Layers struck together do not choke each other; a zone's pan and level and the instrument's tuning reach the rack; voices outlive an edit; the instrument's filter is not a module's | `zones_struck_together_do_not_choke_each_other`, `a_zones_place_and_level_and_its_instruments_tuning_reach_its_rack`, `a_sound_written_anew_drops_what_it_no_longer_has_and_is_followed`; the last by construction (the kernel reads only the tuning of `Common`) | An edit pushed to a running engine, 5f |
| `end_rule_stop_sub_step_ordering_bpm_phase_and_continue_clamp` (1020) | Where a score stops and where its lanes are read past its end; a late note before the next step; a step due at once | `cadence-playback`'s tests of `stops_at` and `lanes_at`; `scheduler`: `a_note_as_late_as_a_note_is_put_still_starts_before_the_next_step`, `a_step_is_due_at_once_and_the_next_a_step_later_however_the_frames_are_divided` | Resuming, 5f; the mixer's lanes past the end, 5e; the schedule rendered, 5g |
| `sampler_frame_pins_switch_decoded_windows_on_trigger_without_heap_operations` (1148) | All of it | `locks_on_a_samplers_edges_play_another_stretch_of_its_sample_for_one_note` | |
| `sampler_forward_loop_xfade_zero_loop_end_pingpong_and_long_oneshot` (1220) | A loop with no end written runs to the sample's end; a sampler that plays once outlasts its note | `cadence-dsp`: `a_loop_with_no_end_written_runs_to_the_end_of_what_is_played` and its loop tests; kernel: `a_sampler_that_plays_once_plays_to_its_samples_end_however_short_its_note` | A rendered loop with no click, 5g |
| `render_stems_skips_voice_racks_under_muted_parent_bus` (1357) | | | 5e and 5g *by name* |
| `render_report_records_float_rack_headroom_and_compressor_limiter_gr_stats` (1401) | | | 5e and 5g *by name* |
| `silent_runtime_audio_tap_ring_captures_live_stereo_and_stops_cleanly` (1540) | | | 5f *by name* |
| `resample_stereo_and_write_wav_16bit_preserve_pitch_and_clamping` (1598) | | | 5g *by name* |
| `plock_vs_modlane_precedence_across_module_cable_zone_and_rack_params` (1638) | A lock holds against a lane on a module, a cable, a zone and the instrument; what is free follows | `a_lock_on_a_module_or_a_cable_holds_against_the_lanes_and_what_is_free_follows_them`, `a_lock_sets_a_note_apart_and_holds_what_it_set`, the pan lock in `a_zones_place_and_level_and_its_instruments_tuning_reach_its_rack`, and the two tests of `Given` | |
| `callback_watchdog_overload_fades_silences_latches_and_recovers_on_play_and_reset` (1913) | | | 5f *by name* |
| `render_output_slice_handles_odd_block_sizes_mono_downmix_and_multichannel_zero_padding` (2161) | | | 5f and 5h *by name* |
| `engine_and_mixer_multi_sample_rate_stability_pdc_and_zero_rt_allocs` (2273) | | | 5e and 5f *by name* |
| `event_ring_and_scheduler_backpressure_and_live_note_off_release_all_fallback` (2450) | Notes past what can wait are counted; every key let go at once | `scheduler`: `notes_past_what_can_wait_are_lost_and_counted`; `every_key_is_let_go_at_once` | The mailboxes filling, 5f |
| `audio_tap_handle_overflow_tracks_dropped_frames_and_recovers` (2548) | | | 5f *by name* |
| `step_scheduler_idle_fast_path_and_exact_sub_step_firing_order` (2591) | Notes due together start rack by rack; nothing waits after a seek | `scheduler`: `notes_due_together_start_in_the_order_of_the_racks_as_they_now_stand`, `a_waiting_note_keeps_its_locks_and_moving_the_transport_drops_it` | |
| `buffer_size_clamping_device_matching_inventory_panic_silence_and_change_summaries` (2684) | | | 5h *by name* |
| `input_routing_metering_clip_clear_and_capture_ring_overflow` (2807) | | | 5f and 5h *by name* |
| `input_monitor_drain_modes_resampling_drift_guard_and_ramp_out` (2979) | | | 5f and 5h *by name* |
| `input_monitor_drain_scales_watermarks_and_ramp_for_high_sr_and_large_buffers` (3087) | | | 5f and 5h *by name* |
| `quantized_capture_gate_and_24bit_wav_latency_finalization` (3218) | | | 5f and the session *by name* |
| `rack_bus_wide_open_cutoff_bypasses_svf_at_all_sample_rates` (3355) | All of it | `shaping`: `a_wide_open_filter_is_not_run_at_any_rate_and_a_closed_one_is` | |
| `mono_portamento_glides_across_detached_rests_after_voice_retirement_and_clears_on_reset` (3453) | All of it | `pool`: `a_zone_played_one_note_at_a_time_glides_from_where_its_last_note_ended` | |
| `watchdog_ema_time_based_overload_sr_scaled_fade_and_engine_pdc_telemetry` (3542) | | | 5f *by name* |
| `mono_dac_downmix_sums_before_clamping_and_master_meters_live_monitor` (3780) | | | 5f and 5h *by name* |
| `voice_steal_micro_fade_contributes_to_track_scope` (3906) | All of it | `pool`: `a_taken_voice_fades_from_its_last_frame_on_its_own_rack_wherever_that_rack_goes` | |
| `kitchen_sink_render_block_matches_next_frame_bit_exact_and_is_zero_alloc` (4111) | A voice rendered by the frame and by the block is the same | The kernel's block-and-frame tests | The whole engine by block and by frame, 5f *by name* |
| `kitchen_sink_sleeping_matches_always_awake_across_audio_meters_and_gr` (4158) | | | 5e *by name* |
| `runtime_replace_project_coalesces_rapid_effect_adds_kind_swaps_and_boundary_reloads` (4275) | | | 5f *by name* |
| `reconfigure_preserves_transport_step_inside_live_window_and_resumes_audible_playback` (4420) | | | 5f *by name* |
| `rack_activity_telemetry_captures_modules_cables_zero_alloc_and_decays` (4520) | A watched zone tells what its modules and cables carry, without the heap | `a_watched_zone_says_how_loud_its_modules_and_cables_are_and_no_other_does` | The peaks falling away and being published, 5f; the same offline, 5g |
| `dry_track_waveform_captures_active_rack_audio_and_zeroes_during_rests` (4610) | A rack's scope shows its voices and nothing at rest | `a_note_of_the_score_is_heard_on_its_rack_and_its_scope_until_it_ends` | The ring a view reads and the meter's hold, 5f |
| `section_tempo_map_shifts_onsets_and_updates_synced_delay_and_lfo_zero_alloc` (4803) | A sounding voice keeps time with a new tempo | `a_sounding_voice_keeps_time_with_the_tempo_it_is_told_of` | Onsets across a change of tempo, 5f and 5g; a delay in time with it, 5e |
| `lane_triggered_sidechain_duck_triggers_only_from_source_lane_on_shared_instrument` (5086) | | | 5e *by name* |
| `muted_rack_audition_routes_to_cue_bus_with_dry_scope_and_rack_activity` (5260) | Something tried out on a silenced rack goes to the preview and shows on the rack | `what_is_tried_out_on_a_silenced_rack_is_heard_on_the_preview_and_seen_on_the_rack` | Counting requests and answering at once, 5f |
| `rack_audition_uses_attack_aware_gate_preserves_release_tail_and_clears_on_stop` (5335) | All of it | `pool`: `a_zone_tried_out_is_held_while_its_slowest_envelope_opens_and_a_little_longer`; `something_tried_out_is_held_until_it_has_opened_and_is_being_tried_until_its_tail_is_over`, `trying_something_out_stops_what_was_being_tried` | |
| `non_sustained_live_notes_are_polyphonic_and_do_not_cancel_or_mutate_audition` (5454) | Notes struck by hand sound together and leave what is tried out alone | `notes_struck_by_hand_sound_together_beside_what_is_tried_out_and_are_not_it` | The count of auditions, 5f |
| `overload_circuit_breaker_clears_scopes_prevents_zombie_voices_and_recovers_on_audition_or_live_note` (5526) | Cleared, no voice sounds and no key that was down is handed a note | `no_more_voices_sound_than_there_are`, `cleared_the_keys_that_were_down_are_handed_no_note` | The breaker, 5f |
| `render_stems_with_grooves_uses_explicit_groove_bank_and_supports_high_sample_rate` (5668) | | | 5g *by name* |
| `post_cutoff_audition_request_survives_simultaneous_transport_reset` (5768) | | | 5f |
| `schedule_segment_rendering_adopts_mid_take_sample_swaps` (5821) | | | 5g *by name* |
| `multi_sampler_zone_root_midi_preserves_relative_sampler_pitch_offsets` (5901) | All of it | `cadence-sound`: `a_zones_root_moves_each_sampler_as_far_as_itself_and_a_samplers_root_moves_alone` | |
| `input_meter_flushes_tiny_decaying_peaks_to_exact_zero` (5998) | | | 5f *by name* |
| `voice_rack_bus_sanitizes_nan_cutoff_to_open_and_enforces_spot_bounds` (6028) | A cutoff that is not a number is the parameter at rest, which is open, and one out of range is held within it | By construction: the shaping is given `Common`, which holds only what its specification took (`cadence-notation`: `what_is_not_a_number_rests_where_the_parameter_rests`) | |
| `preview_sample_spec_enforces_module_param_bounds_and_sanitizes_nan` (6063) | A zone's graph refuses settings out of range | `cadence-sound`'s graph tests | Whoever makes the zone a sample is tried out in, 5f or the session |
| `atomic_stream_error_codes_synthesize_diagnostics_without_rt_mutex` (6104) | | | 5h *by name* |
| `rack_zone_mute_and_solo_isolate_kit_voices_and_release_ringing_notes` (6153) | A soloed zone plays though silenced and nothing beside it does | `cadence-sound`: `a_bypassed_module_gates_nothing_and_a_solo_silences_the_rest`; `a_note_plays_every_zone_that_answers_but_a_silenced_one` | The same rendered, 5g |
| `shared_rack_meter_clears_removed_modulators_and_preserves_signed_outputs` (6236) | | | 5e and 5f *by name* |
| `queued_sub_step_follows_rack_identity_across_a_live_score_reorder_or_removal` (6265) | A waiting note stays with its rack by identity and is dropped with it | `scheduler`: `notes_due_together_start_in_the_order_of_the_racks_as_they_now_stand` | |
| `replay_starts_with_the_active_segments_controls` (6301) | | | 5g *by name* |
| `replay_short_span_excludes_future_segments_from_duration_and_publication` (6319) | | | 5g *by name* |
| `replay_matches_live_playback_with_sub_steps_metered_modulation_and_a_tempo_change` (6338) | | | 5g *by name* |

Reading them showed behaviours no rebuilt test held. Each now has one, named in the table: fifteen new tests (thirteen in the engine, one in `cadence-sound`, one in `cadence-dsp`), and two tests that gained cases (a first note does not glide and a cleared pool remembers no pitch; the two solo cases of a silenced zone).

**Next, in this order.** Each step makes one layer right before the next is built on it; nothing above needs to compile in between.

1. Golden outputs from the reference build, kept under `baseline/reference/`. **Done:** parameters (`params.tsv`, 29,585 lines) and compiled scores (`scores/`, 116,673 lines over the twelve projects, two takes and the built-in sketch); see "Baseline". Presets are racks, not songs, and compile to no score: the parameter table and the kit renders pin them.
2. The parameter system. **Done:** one specification in `notation`; tables and owners in `sound`, compared with the golden table with no undeclared difference. **Still to do:** addresses and the three score families in `model`, and `playback` against the new `sound`.
2a. The rack model in `sound`, as decided: one kind of rack, the master as the output strip, routing with one rule. **Done in `sound`** (`crates/sound/src/mixer/`); the model, the compiled score, the engine and the formats take it up as each is rebuilt. The reference renders and the golden scores pin it there: every example routes and sounds as it did.
3. The model: typed names and identities, private fields, collections that own their queries, parameters through one setter. In seven parts: (a) identities and names; (b) material node types as a table of what each transform needs; (c) the arrangement; (d) `Project` as the owner, holding a `Mixer`; (e) addresses; (f) `Edit` and the one mutation path; (g) diff, sheets, meter, set, form, controls, groove nodes and the demo. **Done:** (a), (b), (c), (d), (e). (f) `Edit` and the one mutation path is in three steps because each rests on the one before: (f1) the instrument in `cadence-sound`, whole by construction with typed refusals, so that nothing above it has to check it again (**done** 2026-12-14); (f2) the mixer with typed refusals, each operation judged alone, which is not the draft first planned (see "The mixer" under "Interfaces for review") (**done** 2026-12-14); (f3) `Edit` beside each owner with one `apply`, the project's draft as the only way to change a project, and each parameter set by one change (see "The one mutation path" under "Interfaces for review") (**done** 2026-12-14). (g) **done** 2026-12-14 in three commits: sheets, form and scope; then the graph's remaining facts, where a change lands, a groove as material, who reads a node, per-note controls and the built-in sketch, with the last eleven old files deleted; then one value for what a section and an instance set. The diff and "from here" are the session's and are not in the model (see "Interfaces for review"). **Next:** step 4.
4. The evaluator as one walk, generic over what a node yields (notes today; audio is the second kind, see "Decisions on record"), against the golden compiled scores. In parts: the note and key types it reads (**done**); (4a) the compiled score it writes, in `cadence-playback` (**done**); (4b) the walk and (4c) what a parameter is at a moment (**done** 2026-12-14, see "`cadence-eval` as it now stands"); (4d) compiling the song (**done** 2026-12-14: the built-in sketch and the twelve projects compared with their golden scores, no undeclared difference); (4e) the live window (**done** 2026-12-14: `window`, with `resounded` for both kinds of score, a `Whose` for a launch, and the two live windows of the sketch and of each of the twelve projects compared with the golden ones, no undeclared difference); (4f) a take (**done** 2026-12-14: the run of windows, both takes compared with their golden tables with no undeclared difference, and the degree a played note is written as); (4g) **done** 2026-12-14: writing a node out, the trail of readings, a node read for its clock, and the reading a score view draws from. The old test file is accounted for and deleted (**done** 2026-12-14). (4h) **Open, before the session is built on it:** the walk is made from a whole project and does not ask again what the project proved; see "Implemented more than once".
5. `audio-codec`, `engine`, `formats`, `store` and a render entry: the Sound milestone, against the 405-file audio reference. In parts: (5a) the sample types in `sound` and the codec over them (**done** 2026-12-14, against the golden samples table; see "`cadence-audio-codec` as it now stands"); then the engine, the formats, the store and the session, in the order each needs the one before. Before the engine, `sound`'s own: a compiled graph that holds itself inline behind accessors, a named patchbay column, and a control resolver that answers with controls (**done** 2026-12-14). Then, in the engine: (5c) the voice kernel on `sound`'s module settings and compiled graph (**done** 2026-12-14, its tests with it; see "`cadence-engine` as it now stands"); (5d) voices, the pool and the scheduler on `Score`, `Event` and `Lock` (**done** 2026-12-14; the old engine's sixty tests are accounted for in "The old engine's tests", and `voice_pool.rs`, `voices.rs` and `scheduler.rs` are deleted); (5e) the solo rule as a function of routing in `sound` and the mixer engine on `Mixer` with one strip processor; (5f) the kernel, the shared plane with thread roles in its types, and the telemetry contract in `playback`; (5g) offline render from compiled scores; (5h) the backends to `audio-io`.

**Not started:** the split of `engine` into `engine` and `audio-io`, of `formats` into `formats` and `rbs`, and everything above `eval`.

## Implemented more than once

Every crate is checked for this before it counts as brought in, and what is found is fixed in the rebuild. The signs looked for: a closed set matched in many separate functions; one algorithm written out again per output type, per precision, or with and without a context; a type whose methods are spread across files; a family of functions the caller must choose between. A scratch survey points at places to read; a row below is stated only after reading the code, unless it says otherwise.

| Where | The one thing | How many times it is written | What replaces it | When |
|---|---|---|---|---|
| `cadence-eval` (was `material/eval*`, `compile`, `live`, `trace`, and the playhead clocks) | Walking the material graph | `Shift` and `Reverse` are handled in 9 functions each, `TimeScale` in 11, `Every` and `Concat` in 12. There is one interpreter per output type (notes, triggers, trigger offsets, values, value mode), plus type and period, parameter validation, input roles, the trace and the playheads. The app adds 206 mentions of `TransformOp::` in 23 files | One walker that owns override resolution, bypass, the depth bound, memoisation and where each transform sends time. One definition per transform: its type and period rule, bounds, inputs and effect. The trace and the playheads observe that walk | **Fixed for reading** 2026-12-14: `Walk::read` with `clock`, `curve`, `stream` and `notes`. The trace and the playheads still walk the graph themselves (`playhead/clocks.rs:119`) and take it up in 4g; the golden scores check it in 4d |
| `cadence-notation`, `cadence-sound`, `cadence-model` | Describing a parameter: unit, range, taper, formatting, parsing, nudging | Four unit vocabularies: `sound::rack::Unit` (13 members), `sound::rack::params::ParamDomain` (7), `sound::mixer::ParameterUnit` (14) and `model::params::score::Unit` (9), with `ParamTaper` and `ParamSpec` laid over them. About thirty free `format_*` and `parse_*` functions. In the model, 13 functions each match all 15 kinds of `ParamRef` (`from_address`, `normalize`, `denormalize`, `validate_native`, `parse`, `format`, `format_compact_dial`, `nudge_native`, `read_param_native`, `param_address_exists`, `param_label`, `validate_address`, `set_param`). Four address enums | One `Unit` and one parameter specification that normalise, format, parse and nudge in one implementation. Each parameter enum supplies a table of specifications. An address resolves to its owner and a specification, and nothing else matches on address kinds | **Done in `notation` and `sound`** (2026-12-13): the four unit vocabularies, the thirty free functions and every per-family normalise, format, parse, nudge and validate are gone from both. The parameter kinds turned out to be eleven, not five: cable amount, out gain and pan, send level, mod-link depth and (in the app) duck depth and recovery each had their own copy. **Done in `model`** (2026-12-14): the three score families are tables on the one specification, and `ParamSpec`, `ParamTaper`, `ParamContext` and the 13 functions over 15 address kinds are gone. An address resolves to its owner and the owner answers (`Parts` in `crates/model/src/address.rs`) |
| `cadence-sound::rack` (found while converting, fixed) | Where a sampler's start, end and loop markers sit | Four `ModuleParam` members that every shared operation special-cased: `is_frame_based()` was asked in about 17 places across five crates, `normalize_with_frames` repeated the end-of-sample sentinel that `SamplerParams` owned, there were two nudge rules (16 and 256 frames with no sample in hand; a 250th and a 25th of the sample in the editor) and three text forms | `SampleMarker` is its own family; `Marker` measures one against a loaded sample. One nudge rule (the editor's), one text form | Done in `sound`. `model`, `playback`, the engine and the app follow |
| `cadence-sound::rack::SamplerModule` (fixed) | A sampler's settings | `SamplerModule` repeated all eleven fields of `SamplerParams`, with `params()` and `apply_params()` copying them both ways and a test asserting the copy | `SamplerModule { path, params, slices }` | Done |
| `cadence-sound`, app (fixed in `sound`) | What turning a sampler's looping on does | Three paths: a plain write that applied no rule, a nudge that called `set_loop_mode`, and `loop_mode_changes`, which emitted three edits and carried a float-precision workaround | `SamplerParams::set_loop_mode`, reached by every store of the loop-mode parameter | Done in `sound`. The model's undo has to restore what the rule moved; see "Still open" |
| `cadence-sound::rack::RackPatch` (fixed) | Reading, setting, writing and stepping the parameter at an address | Eleven functions each matching the four kinds of address (`contains_param`, `validate_automatable_param`, `read_param_native`, `write_param_native`, `read_param_normalized`, `write_param_normalized`, `format_param`, `format_param_normalized`, `parse_param_value_native`, `nudge_param`, `descriptors`), beside five rack setters and two zone setters each restating a range | `spec`, `param`, `set_param`, `set_position`: the address is matched to find the owner and its specification, and nowhere else | Done |
| `cadence-sound::mixer::RackModKind` (fixed) | An LFO's or envelope's settings on a rack | Every operation converted to a `ModuleKind`, called it, and converted back with `unreachable!` for the other nine kinds | Both enums reach the same `Settings` | Done |
| `cadence-sound::mixer`, app | A duck's depth and recovery | `Duck` checked them with two functions and a free `normalize_duck_recovery_ms`; the app's `DuckField` had its own format, parse, nudge and reset values (`crates/app/src/controls.rs:51-131`, `:1220`) | `DuckParam` with a `Spec`; `Duck::{param, set_param}` | Done in `sound`. Its steps (1% and 10%; 5 ms and 50 ms) and rest values (0, 120 ms) are taken from reading the app's code, since the golden table could not reach a private app type |
| `cadence-sound`, `cadence-audio-codec` (fixed) | How far a sampler's fine tune may go | The literal `-100.0..=100.0` in eight places (five in the codec, two in the module, one in the preview), two of them clamps that pass a non-finite number through | `FineTune`, which reads the range from the parameter table and is the only thing a file's tuning can be | Done 2026-12-14 |
| `cadence-sound`, kinds | Which parameters a kind of module or effect has | Twice per kind: the ordered faceplate list (`ModuleKindTag::params`, `EffectKindTag::params`) and the settings table (`impl_settings!`, `impl_effect_patch!`), held together by a test | One table per kind that gives both the order and the field | With the descriptor per kind (the row above on `ModuleKind`) |
| `cadence-sound` (fixed) | Resolving a typed parameter name for a kind | `ModuleParam::parse_for_kind` answered only with a parameter the kind has; `EffectParam::parse_for_kind` answered with any effect parameter, so `feedback` resolved on an EQ and failed later | Both answer only with what the kind has | Done |
| `cadence-notation::choice` | Asking a choice for its name, label or members | `define_choice_enum!` emits inherent methods that forward to the `ChoiceEnum` trait it also implements, so every call can be written two ways | The trait alone | When `notation` is next opened; touches every caller of `slug()` and `label()` |
| `cadence-sound`, `cadence-model`, `cadence-playback` (fixed in `sound`) | Holding the racks of a song | No type owned them. The project held `racks`, `master` and `ducks` as three public fields with ten lookup methods of its own (`rack`, `rack_ref`, `voice_rack`, `voice_patch`, `rack_out`, `device`, …, `crates/model/src/material/types.rs:1695-1945`); the compiled score held the same three parts again (`crates/playback/src/score.rs:235-239`); and each built a `Vec<&Rack>` to call free validation functions | `sound::mixer::Mixer`, held by the project and by the compiled score | Done in `sound`, and the mixer now owns every change to them as well as every lookup. The project and the compiled score take it up when each is rebuilt |
| `cadence-sound`, `cadence-model` (fixed in `sound`) | Finding the parameter at a mixer address | Four functions in the model each matched the five kinds of mixer address and reached into racks by hand (`read_param_native`, `set_param`, `param_address_exists`, `validate_address`), with a fifth copy in `validate_mixer_automations`. They disagreed on a send: three said it exists when the roles allow it, the automation check said only once it has been raised | `Mixer::{spec, param, set_param, set_position, contains}`. The difference over a send is kept and stated as two questions: `contains` (routing allows it and the rack has room) and `drivable` (it has been raised), since nothing is made while the song plays | Done in `sound` |
| `cadence-sound` (fixed) | Where a rack may send its sound | `valid_output_targets` listed the choices for a view; `validate_rack_graph` refused bad routing after the fact with its own match on roles; `Rack::set_output` checked roles only, so a loop could be written and found later; four roles each carried their own rules (a voice may not feed a voice, a return sends nowhere, a send arrives only at a return, the master outputs to itself) in constructors, `can_*` predicates and the validator | One rule, `Mixer::may_feed`: both racks are here and nothing feeds what feeds it, by output or send. `set_output` and a send's address both ask it; `may_feed_any` lists what it allows; `validate::whole` checks a mixer made from parts by the order the same rule implies | Done. A test walks every pair of racks to hold what is offered and what is accepted together |
| `cadence-sound`, `cadence-model` (fixed in `sound`) | Changing what racks, effects, modulators and ducks a song has | Sixteen arms of the model's `Edit` each restated the caps, identity checks and the pruning that follows (`crates/model/src/material/mutate.rs:594-790`, `:961-1181`), writing public fields of `Rack` and `EffectDevice` and then calling a validator. Removing a modulator pruned links in one arm, removing an effect in another, removing a send in a third | One operation each on `Mixer`, judged alone and refused with a typed fact. Taking an effect, a modulator or a send away ends the links that touched it, in the operation that takes it | Done in `sound`. The model's arms become calls when the project is rebuilt; pruning parameter references elsewhere in the project (macros, automation) is then one question, `Mixer::drivable` |
| `cadence-sound` (fixed 2026-12-14) | What makes a mixer whole | Twice in my own first rebuild of it: `validate::whole` walked the whole mixer after every structural operation, made on a copy, while each operation also carried the checks that gave it a sensible refusal (an identity that is taken, a full chain, a rack that is not there). `Strip::check` and `prune_links` each had their own test for whether a link's target is there | Each rule is the check of one operation (`Strip::add_effect`, `add_modulator`, `add_link`; `Rack::route`, `takes_send`; `Mixer::takes_rack`, `takes_instrument`, `takes_effects`, `feeding`), and `Strip::new`, `Rack::new` and `Mixer::new` are those operations in turn. A test rebuilds every strip, rack and mixer from its own parts after each change and expects the same value | Done |
| `cadence-sound` (fixed 2026-12-14) | Renaming, bypassing and setting an effect or a modulator | Six operations on `Mixer` that found the thing and set one field (`rename_effect`, `set_effect_bypassed`, `replace_effect_settings`, `rename_modulator`, `set_modulator_bypassed`, `set_modulator_trigger`), beside the same six on the thing itself | `Mixer::effect_mut` and `Mixer::modulator_mut` lend the thing, which guards itself and cannot change its identity or kind | Done |
| `cadence-sound` (fixed) | Naming a rack or the master | `RackRef` named either, and was used where only a rack makes sense (a send's source, a solo), so each such place refused the master with its own check | `StripRef` where a strip is meant (gain, pan, chain, modulators, mute, a duck's target, a rack's output); a bare rack ID where only a rack makes sense (`MixerParam::Send`, solo) | Done. The ID itself is still an integer; see the identities row under "Kept as found" |
| `cadence-model` (fixed) | The project | `Project` had 156 methods in 10 files over public fields. `Edit` had 71 variants; 23 were `Set*` beside a general `SetParam`, and 14 `Remove*`, 8 `Put*`, 6 `Add*` repeated per entity kind | Private fields and owners that hold their own rules. Each owner has its own `Edit` and one `apply`; `project::Edit` is the six of them. A parameter is set by its owner's one `Set`, built from an address by `Edit::set` | Done 2026-12-14: the changes, then the readings of the graph, the form and the sheets |
| `cadence-sound` and the app (survey only, not yet read) | Describing a kind of module or effect | `ModuleKind` and `ModuleKindTag` are matched in full by 43 functions across the repository (sound 13, engine 3, app 8, formats 2, examples 12); `EffectKind` and its tag by 18 | One descriptor per kind (label, tag, ports, parameters) that lenses read. Constructing the DSP per kind and converting to a file format each stay one match | When `workspace` is built |
| `cadence-model`, `cadence-sound`, `cadence-notation` (fixed in `notation` and `sound`) | What a name is | The check was one function (`notation::units::validate_entity_name`) behind three wrappers (`valid_name` in the model, two `validate_name` in `sound`) and one type (`EntityName`, used for song and mixer names only, which checked but did not trim). Trimming was a separate rule applied by whoever remembered: rename, fork and freeze trim and read a blank name as none, while `Edit::PutNode` and `Node::named` store the text as given and validation then rejects a blank one. `Node` has three constructors, one of which applies the rule | `notation::name::Name<MAX>`: trimmed and checked where it is built, behind a private field, one alias per kind of named thing. Done in `sound`, where every name is one. In the model the wrapper, `EntityName`, two of `Node`'s constructors and the name checks in `validate` go | Step 3a in the model |
| `cadence-model` (fixed) | What differs from one transform to the next | Ten functions each matched the eighteen transforms: `label`, `summary`, `can_bypass`, `supported_params`, `read_param`, `write_param`, `nudged`, `source_roles`, the 270-line `signature_in` (each arm restating its side count, kind check and period rule) and `validate_transform_op`. The evaluator's own matches are counted in its row | One table on `TransformKind` and one period rule; typing, checking and settings are written once against them | Done in the model; the evaluator at step 4 |
| `cadence-model` (fixed) | The numbers a transform is set to | Ten range constants in `types.rs`, restated as bounds in the `Domain` table of `params/score.rs` and again as sentences in `validate_transform_op`; nudging a time scale, an every and a Euclidean count were three special cases beside the parameter path | Each setting is a `NodeParam` with a specification. A range is stated once | Done for transforms; a Euclidean count is still not a parameter (row under "Kept as found") |
| `cadence-model` (fixed) | A stretch of a lane | Five shapes: `Placement` (on the song, inside its lane), `Item` (in a section, carrying its lane), `Block` with `BlockKind`, `Played` with `PlayedKind`, and `PlacementSample`, each with its own `id`, `start_step`, `length_steps`, `as_play` and `is_silence`. `Placement` served both the song and sections, so "a song placement cannot use Section phase" was a check, and the song's placements were validated by one block and sheet items by another (`valid_sheet_items`) | One `Item` on one `Sheet` type. An item where it lies on the song is `Laid`: the item itself, the sheet it is written on and the instance it lies in. `Shown` is a `Laid` with the steps it shows through. Nothing is converted to song steps and stored | Done 2026-12-14 |
| `cadence-model` (fixed) | What a lane, an item, a section or an instance may set | Range constants, the `Domain` table, `validate_voice_slots` and `validate_conductor_slots` each restated the bounds; `get_slot` and `set_slot` were written per struct; a tempo was a raw `f64` checked later | `VoiceContext` and `ConductorContext` hold only what `VoiceParam` and `ConductorParam` specify | Done |
| `cadence-model`, `cadence-music` (fixed) | A key | `Key` was a checked type, yet `Project` held `root_midi` and `scale` loose and checked them with `valid_key`, and every function in `music::pitch` and `music::scale` takes the pair loose | `Key` in `cadence-music`; the project and the music functions take a `Key` | Done: `Key` is `Copy`, cannot be made wrong, and owns the arithmetic; no function takes the pair loose |
| `cadence-model` (fixed) | Whether something may be moved by a macro, a modulation or a controller | `ParamRef::is_automatable` was asked in about 25 places in the app, `MacroBinding::accepts` in 4, and `Project::validate_address` checked existence again with its own rules per kind (a send needed only its two racks) | One question asked of the project: `Parts::drivable`. A target is there, and a new value for it builds nothing | Done 2026-12-14. The app's call sites go with the app |
| `cadence-model` (fixed) | What is forgotten when something is taken away | `prune_address_refs` took a predicate, and fifteen arms of `Edit` each wrote their own for which addresses had died (`crates/model/src/material/mutate.rs:94`, `:135`, `:289`, `:377`, `:384`, `:593`, `:713`, `:753`, `:813`, `:859`, `:958`, `:993`, `:1065`, `:1133`, `:1187`, `:1300`), beside `prune_macro_bindings`, which re-validated every binding, and a `needs_macro_prune` list of the edits after which to run it (`mutate.rs:260-280`) | No edit says what it kills. `project::Draft::apply` notes what is driven and drivable before a change and lets go of exactly what is no longer drivable after it, by the one question `Parts::drivable` | Done 2026-12-14. The old arms are undeclared text until part (g) deletes the file |
| `cadence-model` (fixed) | Which of two things moving one target wins | A second modulation of a target was refused; a second macro on a target was accepted and `controlling_macro` let the higher-numbered macro win | One rule for both: one modulation moves a target, and one macro turns it (`Modulations::put`, `Macros::bind`) | Done 2026-12-14. No committed project binds a target to two macros |
| `cadence-notation`, `cadence-sound`, `cadence-model` (fixed) | A share from nothing to all | `RackSend::LEVEL`, a private `share()` in `sound::mixer::effect_params` and another in `sound::rack::params` each built the same specification, and a macro's value would have been a fourth | `Spec::SHARE` in `cadence-notation`, with `Step::HUNDREDTHS` | Done 2026-12-14; the golden table is unchanged by it |
| `cadence-sound`, the instrument (fixed) | Setting the keys and velocities a zone answers to | Six ways to set a key range (`set_low_midi`, `set_high_midi`, `set_root_midi`, `set_midi_bounds`, `try_set_midi_bounds`, `try_set_key_range`) that differed in whether a bad value was clamped or refused and in whether the samplers' roots moved with the zone's; four for a velocity range; two free-standing checks beside them; a choke group as a number checked in two places | `KeyRange`, `VelocityRange` and `ChokeGroup` in `instrument/range.rs`: values that cannot be out of order or out of range, each with one constructor that refuses and one way to move an end. A zone has `set_keys`, `set_velocities`, `set_choke_group` and `move_root`, none of which can fail | Done 2026-12-14 |
| `cadence-engine` against `cadence-sound` | Moving a zone's root moves its samplers' roots by as much | `Zone::move_root` in `sound`, and the same arithmetic again per voice when the Root parameter is driven (`crates/engine/src/audio/voice_pool.rs:1143-1147`) | One function of a root and a move, in `sound`, that both use | Step 5 (engine) |
| `cadence-sound`, the instrument (fixed) | Changing what is inside a zone or an instrument | Beside the checked operations there were three doors that handed a closure the inside of a module (`update_module_kind`, `update_sampler`, `update_first_sampler`), five on the patch that handed out a zone or every zone (`edit_zone`, `try_edit_zone`, `edit_zone_at`, `try_edit_zone_at`, `for_each_zone_mut`, each pruning panel pins afterwards), a second `update_sampler` and `rewrite_sampler_paths` on the patch, `reorder_zone` beside `swap_zones`, and a spec round trip for a zone and for a patch (`from_spec`, `into_spec`, `into_zones`, `into_first_zone`). A zone handed out as `&mut` could be replaced whole by one with another identity | One door, `Instrument::change_zone`, which lends a zone that holds no identity and forgets the pins on what the change took away; a zone lends its `Graph`, whose every operation is judged alone; a module's settings change through `Graph::set_settings` or by address | Done 2026-12-14. The callers above `sound` (53 of `update_module_kind`, 14 of `update_sampler`, 9 of `update_first_sampler`, 43 of `try_edit_zone_at`, 63 of `from_spec`) are rewritten as their crates are rebuilt |
| `cadence-sound`, the mixer over the instrument (fixed) | Checking an instrument | `Rack::check` called `RackPatch::validate` again on every structural change to the mixer, because a patch could be changed through the doors above; 43 `ensure!` and 30 `context` refused in sentences; and the graph compiler checked the graph a third time (5 `ensure!`, 3 `context`, one `expect`) | An instrument that is whole by construction, checked by no one else; `Graph::compile` is total | Done 2026-12-14 |
| `cadence-sound`, samples into zones (fixed), and `crates/app/src/controller/dispatch/rack.rs:104-106` | Where a sample's pitch comes from: what its file states, else what its name spells, else what the name of its file does | Five times: `RackZone::apply_sample_defaults`, `SamplerModule::apply_sample_defaults` (which nothing called), `RackPatch::from_multisample_entries`, `SamplerModule::apply_metadata` deciding stated-or-fallback once more, and inline in the app | `instrument::samples::Sample::pitch`; `SamplerModule::load` is told the root | Done in `sound` 2026-12-14. The app's copy goes when its caller is rebuilt on `Zone::load_sample` |
| `crates/sound/src/control.rs:237`, `:253` against `crates/workspace/src/zone_words.rs` | Which zone a word names | `RackPathResolver` matches a zone by number, by name and by part of a name for a note's control; the instrument did the same again for commands (`resolve_zone_id`, `find_zone`, `find_zone_index_by_name`, now text in the workspace's tree), with a 1-based position as a further reading | One matching, in `control`, that the workspace's command lookups use | Workspace step |
| `cadence-sound` (fixed) | That an identity is not zero | Thirteen `ensure!(id > 0, …)` checks, each with its own sentence: `Duck`, `EffectDevice`, `Modulator`, `ModLink` (its own and its modulator's), `RackSend`, `Rack`, `RackModule`, `RackZone` (made, validated and renumbered) and its cables (twice); "the next free identity" was written out per owner as highest-plus-one | The `cadence-id` types: zero cannot be built, and `after(taken)` finds the next | Done |
| `cadence-sound` (fixed) | Making a name out of text that arrived from outside | Four cleaners, each with its own rule: `sanitize_printable_label` (control characters to spaces, cut to a length), trim-and-truncate in `RackZone::from_sample_metadata`, `unique_zone_name` (its own numbering of duplicates), and the pin-label and kit-name checks in `RackPatch` | `Name::salvaged` and `Name::numbered` | Done in `sound`; `crates/audio-codec/src/sampler.rs:163` still calls the deleted cleaner |
| `cadence-sound`, app, formats (fixed in `sound`) | A groove's number in its name | A groove was stored as "07 Quarter Pump", and `strip_groove_id_prefix` and `format_groove_name_with_id` took the number off and put it back in four files of three crates (`core/filter_patterns.rs`, two in the app's dispatch, a formats test) | The name is "Quarter Pump"; the slot is the number; the pattern parameter writes "07 Quarter Pump" from the two. Both helpers are deleted | Done in `sound`; the file and the app's callers at their steps |
| `cadence-sound`, app (fixed in `sound`) | That a groove has 8, 16 or 32 steps to the bar | `8 \| 16 \| 32 => …` written five times, four in `core/filter_patterns.rs` and one in the app's groove browser, each choosing its own fallback | `StepsPerBar`, which holds nothing else | Done in `sound` |
| `cadence-sound` (fixed) | Which slot a groove is in, and how long it is | A slot was a `u8` range-checked at each use, with a `slot_to_index` table kept beside the list it indexed; a groove held `length` beside `steps.len()` | `GrooveSlot`; the bank keeps grooves in slot order and finds one by search; the length is the steps' | Done |
| `cadence-playback` | Putting a small status enum in an atomic and reading it back | Six hand-written `from_u8` (`CapturePhase`, `AudioInputMode`, `InputMonitorMode`, `AudioInputStatus`, `AudioStreamStatus`, `AudioErrorCode`), each the reverse of an `as u8` at the engine's store and kept in step with the declaration order by hand | One definition per enum that yields both directions | With the engine, which owns the atomics |
| `cadence-dsp`, `cadence-sound`, `cadence-model`, `cadence-playback` | Holding a normalized value to `0.0..=1.0`, non-finite reading as zero | It was written out 33 times in two spellings | `cadence_dsp::math::sanitize_unit` and its `f64` twin | Done in those four crates. Two more are in the evaluator's `compile.rs`, one of which falls back to 1.0; they are settled in step 4 |
| `cadence-model` (fixed) | Who drives what | Written three times in the first rebuild of the address layer: the check that everything driven is drivable, the lookup of what drives one target, and the sweep that forgot what was gone each walked modulations, macro bindings and pins on their own | `Parts::driven`, one list of driver and target that all three read | Done 2026-12-14 |
| `cadence-model` (fixed) | Writing what is at one step of a list kept in step order | Four arms of the old `Edit` (`crates/model/src/material/mutate.rs:401`, `:430`, `:526`, `:826`): drop what is at the step, force the step onto what is written, push, sort the list again | `StepChange::write` in `cadence-music` for variations and exceptions; `Node::write_notes`, `write_hit` and `write_point` for a node's own steps, each inserting in place | Done 2026-12-14 |
| `cadence-music`, `cadence-model`, the app, the rbs importer | The value of a curve at a time | `eval_value_points` in the model's graph file, called by the model's resize arm, the app's pattern view (`crates/app/src/view/pattern.rs:787`), the rbs importer (`crates/formats/src/rbs/sections.rs:53`) and the evaluator's own interpreter for curves | `cadence_music::curve::value_at` over `curve::Point`, beside `ValueMode`. Music is below all four | Function done 2026-12-14; the callers take it at their steps, the evaluator at step 4 |
| `cadence-sound`, `cadence-model` (fixed) | Which lanes and nodes a mixer names | The model reached into each strip's modulators, each duck and each filter's settings: to check that a lane or a followed node was there (`project.rs` `broken`, as first rebuilt), to count what reads a node (`crates/model/src/material/graph.rs:335-341`), and to redirect a follower (`mutate.rs:357-361`) | `Mixer::lanes`, `Mixer::followed` and `Mixer::follow_instead`; `EffectDevice::follows` is the one match over effect kinds | Done 2026-12-14 |
| `cadence-model` (fixed) | Whose setting holds somewhere in the song | "The instance's, else its section's, else the song's" was written once per setting: `key_for`, `time_signature_for`, `harmony_for`, `section_value_at` (`crates/model/src/material/form.rs:92-172`, deleted), `direct_node_override` (`crates/model/src/material/graph.rs:101-135`), the evaluator's `tempo_at` and `feel_for_placement` (`crates/eval/src/evaluator.rs:156-260`), and in the first rebuild of the project `meter_of` and a closure for stand-ins | `arrangement::form::Placed` is an instance over its section for every setting; `scope::Scope` lays that over the song. `Parts::scope_at`, `scope_in` and `scope_of` choose which is read | Done 2026-12-14 in the model. The evaluator reads `Scope` and adds what moves a setting, at step 4 |
| `cadence-model` (fixed) | Where an item of a sheet is on the song, and where its node is read | `Item::placed`, `Item::from_placed`, `Item::rewritten`, `block_from_item`, `Placement::pattern_time`, and two closures that clipped a span to the song (`crates/model/src/material/sheets.rs:236-262`, `:529-536`, `:627-631`, `:676-760`, deleted): each added or took off the instance's first step and recast the clock | `Laid::start`, `end`, `step_at` and `node_time`, over the item as it is written | Done 2026-12-14 |
| `cadence-model` (fixed) | What lies over a step of a lane, in order | `played` built what shows; `occluded_placement_under_silence` walked the same layers again with its own clipping to find what one silence hid (`sheets.rs:529-670`, deleted) | `Contents::lay` builds each lane's layers once, topmost first; `Lay::lane` and `at` are what shows and `Lay::over` is everything over a step | Done 2026-12-14 |
| `cadence-model` (fixed) | Who reads a node | Five readings of one list in the old `graph.rs` and `validate.rs`: `for_each_pointer`, `pointer_counts`, `consumers` (with the kind of reader as text), `node_in_use` with `is_inline_node`, and `placements_playing`; and a sixth walk in the edit's file that wrote the same fields when a stage was put after a node | A `Reader` beside each owner and `Parts::readers`; each owner's `read_instead` | Done 2026-12-14 |
| `cadence-model` (fixed) | Following the stages a node's stream passes | `visit_note_dag_in` (with its own list of which transforms pass notes on), `check_control_branch`, `value_mode_depth`, `contains_material` and `chain`, each with its own handling of bypass and of stand-ins | `Body::carried()`, derived from the transform table; `Graph::draws_on`; the one typing walk holds `length` and `repeats` | Done 2026-12-14. Whether a curve ramps and what a node takes from outside join the evaluator's walk at step 4 |
| `cadence-model`, `cadence-session` (fixed in the model) | Where a change that waits for a boundary lands | The boundary before and after a step in the model (`material/set.rs`, deleted); the rule that a boundary just passed still counts, in `crates/session/src/performance.rs:311-327` | `Project::lands` | Done 2026-12-14 in the model; the session's copy goes when it is rebuilt |
| `cadence-model`, `crates/app` (fixed in the model) | A filter groove as material | Free functions in `material/groove_nodes.rs` that nothing called, and the app's `fork_groove` (`crates/app/src/controller/dispatch/material.rs:218`), which calls a method that is gone | `material::groove::written` | Done 2026-12-14 in the model; the session names the nodes and adds them |
| `cadence-model` (in the rebuild, fixed) | What a section and an instance set | Both held a conductor, stand-ins, pins and a sheet as four separate fields, and every reading walked the two in parallel arms: `Contents::readers`, `Contents::pins`, the three functions of `arrangement/param.rs`, three functions of the draft (`stand_ins_mut`, `forget_pinned`, `read_instead`), `section::Edit::Setting` beside `InstanceEdit::Setting`, and `Setting::write`, which took the three fields loose | `Settings`, named by a `SettingsRef`; `Contents::settings` and `settings_of` are the one way to walk or find them; `arrangement::Edit::Setting` and `ContextParam::Conductor` are the one edit and the one address | Done 2026-12-14. The project's check still has a loop for sections and one for instances, because they differ: a section's length against an instance's end, and an instance's stand-ins read over its section's |
| `cadence-notation`, `cadence-music` (fixed) | The name of a note | Three literal tables of 128 names (neutral, sharps, flats) and three of twelve pitch-class names, across two crates; six functions to read them (`note_name`, `note_name_in_key`, `midi_note_str`, `midi_note_str_in_key`, `pitch_class_name`, `pitch_class_name_in_key`); one parser taking a `require_octave` flag and a forwarder (`parse_root_midi`) | `MidiNote::name(Spelling)` and `PitchClass::name(Spelling)`: three tables of twelve, and the 128 names built from them at compile time. `MidiNote::parse` and `parse_in_octave` over one private reader | Done |
| `cadence-music` (fixed) | Reading a name typed loosely | The scale parser lower-cased and stripped separators itself, beside `normalize_choice_token` in notation | `Scale::parse` uses notation's | Done |
| `cadence-music`, `cadence-notation` (fixed) | Tempo as text | `Bpm::parse` and `Display for Bpm` beside `unit::Tempo`; they disagreed on the suffix | `unit::Tempo` alone | Done |
| `cadence-music` (fixed) | A duration typed as text | `parse_duration_in` (four steps a beat, no callers) beside `parse_duration_in_meter` | One `parse_duration(text, meter, bare)` with a typed refusal | Done |
| `cadence-music` (fixed) | Steps in the counted note of a meter | `steps_per_bar` and `steps_per_beat` each matched the denominator, each with a fallback arm for a denominator the type could not hold | One private `steps_per_count` | Done |
| `cadence-music`, the evaluator (fixed in `music`) | Whether a conditional note sounds on a pass | `StepCondition::matches` (one-based pass) and the evaluator's own `rem_euclid` check (zero-based) | `StepCondition::sounds_on(pass)`, zero-based; the walk calls it | Type done; the walk in step 4 |
| `cadence-music`, `cadence-model` (fixed) | Notes written at steps | Three shapes: a flat list where each note carried its own step (a node's notes), `StepChange { step, events }` lists (a variation's changes) and the same again for a play's exceptions; each owner sorted, de-duplicated and truncated its own, and `NoteEventSpec` was a fourth, unchecked, copy of the note's fields | `Written`, with `write` and `window`; `Malformed::RepeatedStep` and the two hand-written retain-and-renumber loops are gone | Done |
| `cadence-music` (fixed) | Which bar a step is in | `BarMap` was a public two-variant enum, and `bar_span` and `bar_at_step` each wrote the uniform case and the tail case out | One private structure whose uniform case is an empty table; one `tail_bar` | Done |
| `cadence-music` (fixed) | A set of pitch classes | `pitch_class_mask`, `interval_mask`, `rotate_mask_to_root` and `Triad::pitch_class_mask` as loose `u16` arithmetic in the chord module, with `% 12` and `.min(127)` at about thirty sites | A private `Classes` set over `PitchClass`; notes are `MidiNote` | Done |
| `cadence-music` (fixed) | Moving one voice of a chord | `transform_midi_triad` and the extended-chord branch of `transform_midi_chord_plr` each mapped the moving pitch class | One `transform_voice` | Done |
| `cadence-music` (fixed) | Forwarders | `EndRule::next` (to `cycle(1)`), `EndRule::is_loop`, `ChordAnalysis::name` (to `name_in_key(false)`), `Pitch::midi` beside `pitch_midi` | Deleted; `Chord::name(Spelling)`, `Key::note(pitch)` | Done |
| `cadence-playback` (fixed) | A value that moves over the steps of a score | `ModLane<T>` held one value a step and read it by index; `MixerAutomation` held `MixerBreakpoint { step, value }` and read it by search (`resolve_automation`), yet the compile wrote one breakpoint at every step, so it was the first in another shape. Each had its own replace-or-insert helper (`upsert_mod_lane`, `upsert_mixer_automation`) and its own ramp, one clamped and one not | `Moving<T>`: one value a step, one `at(position)`. Declared difference: a ramped mixer lane is kept within 0 to 1 as an instrument lane was; to confirm against the audio reference | Done |
| `cadence-playback` (fixed) | Finding a rack, a strip or an effect | `ScoreWindow` held `racks`, `master` and the mixer state loose and wrote `rack`, `rack_mut`, `rack_ref`, `rack_ref_mut`, `rack_name`, `rack_index`, `find_device`, `all_effects` and `read_mixer_param` over them | `Sound` holds a `Mixer` and hands it out; `slot_of` is the one lookup the score adds | Done |
| `cadence-playback` (fixed) | What makes a score whole | `ScoreWindow::validate`, 235 lines run after the fact over public fields, re-checking each compiled graph's indices, each event's rack, offset, note, velocity, gate and lock range, each lane's values | Checked types for the parts (`Offset`, `Velocity`, `NoteGate`, `MidiNote`, `Tones`, `Moving`) and a `Builder` for the whole. A compiled graph is made only by `Graph::compile` | Done |
| `cadence-playback` (fixed) | The song position on a timeline | The region wrap was written in `song_step` and again in `song_step_unbounded`; a region was a `(start, length)` pair whose zero length four call sites guarded; `Timeline::landed` forwarded to `segment_at`; `stop_at` repeated the search | `Region`; one `reached`; `song_step` built on `song_step_unbounded`; one private `landed` | Done |
| `cadence-eval` (fixed) | Reading a rhythm | Twice: as one flag a step (`evaluate_memoized`) and as offsets within a step (`evaluate_rhythm_offsets`). Off the grid they disagreed: a chance drew once a step in one and once a hit in the other, a reversal turned steps in one and onsets in the other (`reverse_step_i64`, `reverse_step_pair_i64`), and a stretch counted whole steps in one and a window with a tolerance in the other | One stream of `Hit`; a gate asks whether its step has any | Fixed 2026-12-14 |
| `cadence-eval` (fixed for the stages) | Playing every second step late, and carrying what passes the end of a step | Four times: the swing stage's odd step, its carry into the even step, the ratchet's carry, and the lane's feel in `sounding_events` | `clock::late` and `stream::swung` | The stages use them now; the lane's feel does in 4d |
| `cadence-eval` (fixed) | Which input an alternation or a join plays | `resolve_every_target_in`, `resolve_every_target_memoized` and `every_target_for_period`; `resolve_concat_step_memoized`, `resolve_concat_time_in` and `concat_child_times_in` | `clock::alternates` and `clock::joined`, used by `Walk::read` for every yield | Fixed 2026-12-14 |
| `cadence-eval` (fixed) | How near an edge counts, and the latest a note may fall | `1e-6`, `0.9999` and `1e-4` as literals in each walk and each stage | `clock::EDGE`, `Offset::LATEST` and named constants in `notes` | Fixed 2026-12-14 |
| `cadence-eval` (fixed) | The deterministic draw | `det_hash` and `splitmix64` in `evaluate`, with the seeded curve and the arpeggio each mixing its own constants in | `draw::draw`, `draw::held` and `draw::ARP_SEED` | Fixed 2026-12-14 |
| `cadence-eval` (fixed) | What moves a parameter | `dynamic_value_depth`, `resolve_dynamic_param_depth`, `resolve_param_depth`, `resolve_param_with`, `resolve_param_at`, `resolve_param_native_at`, `resolve_dynamic_native_at`, `effective_node_param` and `effective_node_param_at`, differing in whether they return a value or a place along the dial and in what they fall back to | `Walk::moved`, read by `value`, `position`, `marker` and `setting` | Fixed 2026-12-14 |
| `cadence-eval` (fixed) | What a lane sounds at a song step | One function read the notes (`sounding_events`), and each of its three callers decided for itself whether the step before counted: the compile (`song_step > played.from`), `placement_notes_at` (an `audible_from` passed in) and `sample_placement_step` (`prev_visible`). A test held two of them in step | `Walk::played`, given the stretch the item shows over. The compile writes it and a view asks it |
| `cadence-eval` (fixed) | Whether something of the sound moves | `macro_is_dynamic`, `target_has_automation`, and each of the passes of `write_sound_automation_into` deciding again for the addresses it handled | `Walk::moves`, asked of each passage's walk by `sound::sound` |
| `cadence-eval` (fixed) | The conductor's ladder | Written out in `tempo_at` and again in `conductor_feel_at` | `conductor::levels` |
| `cadence-eval` (fixed) | The mixer a score is played with | `performance_mixer_with_grooves` for a patch and `build_score_racks` with `apply_static_macros` for a compile, each pruning flags and collecting filter patterns | `sound::sound` |
| `cadence-eval` (fixed) | The sound of a score | Laid out twice: by the song's compile, and by the live compile, which gathered the live values of every segment and handed `write_sound_automation_into` a project, a step and live values for each slot | `sound::sound`, read by the song's one walk or by one for each passage of a window |
| `cadence-eval`, `cadence-playback` (fixed) | Where the song is at a transport step | Written out where it was needed in the live compile: bounded for what is written, bounded then unbounded for a launch's time, for its place and for the tempo (three times), and bounded then the last step for the sound | `Segment::song_step`, `song_step_onward`, `song_step_held`; `window::Reached` holds the three for one step |
| `cadence-model`, `cadence-eval` (fixed) | Which clock a node is read on | `Laid::node_time` for an item; `Override::pattern_time` and `pattern_time_in` for a launch, the second repeating the first for a section | `item::Phase::reads` |
| `cadence-model`, `cadence-eval` (fixed) | Which control stages hold a control | The model's listing of faults (held already, one too many) and the walk's own skipping of a control held already and of more than a note carries | `controls::hold`. Each still walks its own chain: the model every chain a lane can play, the walk the stages one note passed |
| `cadence-eval` (fixed) | What may wait for a boundary | `timeline_compatible`: ten fields compared by hand, with three helper predicates for macros and modulations bound to the sound | `window::waits`, from what a window has one of |
| `cadence-eval` (fixed) | A score given a new sound | `patch_score_sound` rebuilt the mixer and the lanes its own way and refused a live window | `Walk::resounded` and `Window::resounded`, each the first half of its compile (`tempo_and_sound`) over `Score::played_with` |
| `cadence-eval` (fixed) | Where playback needs another score | The take's compile asked `timeline_compatible` and `mixer_compatible` of each state in turn inside its own loop over rings of 1,024 steps (`crates/core/src/take.rs:1009-1058` at `191bc75b`) | `Run::windows`, from what a window has one of (`Passage::holds`). The session's live decision is to ask the same; open until it is rebuilt |
| `cadence-model` (fixed) | How many steps something is written out over | `Body::longest` by the definition's variant, and the freeze's own `1..=MAX_LITERAL_STEPS` whatever the kind (`crates/core/src/material/mutate.rs:582-585` at `191bc75b`) | `Kind::longest`, asked by `Body::longest` and by `Walk::frozen` |
| `cadence-eval` (fixed) | Which input a stage reads, and when | Three: the evaluator's own reading; `resolve_stage_children_memoized`, a match over every transform kept for the trace (`crates/core/src/material/trace.rs:326-640` at `191bc75b`); and `ClockMap::visit`, another kept for playheads (`crates/core/src/playback/clocks.rs:119-259`) | `Walk::read` alone. It notes what it reads (`trail`), and a node can be read for its clock (`playhead`) |
| `cadence-eval` (fixed) | Notes as a rhythm, and as a line | Each had two paths: written notes read from their events, made ones evaluated (`crates/core/src/material/eval.rs:2754-2885` at `191bc75b`) | `Walk::rhythm_of` and `Walk::contour_of`, through the walk for both |
| `cadence-eval` (fixed) | The notes a view shows | The compile wrote events and their origins, and the view found each note again by counting events against origins (`crates/core/src/arrangement_view.rs:118-193`, `:474-590` at `191bc75b`), with its own checks that the two still agreed | `Walk::over`: the compile and a view read the same function, which gives each note with where it is from |
| `crates/app` (open) | What plays at a moment | `pattern_playback_live` went through lanes, launches, audition, harmony, modulations and filter patterns beside the live compile (`crates/core/src/playback.rs:126-360`) | Open: one reading in `Window`, asked for sound and for playheads. With the session |
| `cadence-audio-codec` (fixed) | Walking the chunks of a RIFF file | Four hand-written loops over name, length, body and padding: the reader of what a file states, its walk of labels inside a `LIST`, the restater, and a test helper (`crates/core/src/sampler.rs:272`, `:367`, `:618`, `:2272` at `191bc75b`) | `riff::Chunks`, one iterator | Done 2026-12-14 |
| `cadence-audio-codec`, `cadence-sound` (fixed) | Whether a loop is one | Checked in the reader, the writer, the end of decoding and the sampler module's load and save, each with its own clamps (`sampler.rs:303`, `:460`, `:1092-1098`; `crates/core/src/rack/modules.rs:765`, `:783` at `191bc75b`) | `Loop`: made only of a looping mode and a stretch with something in it; `Loop::within` keeps it to a sample | Done 2026-12-14 |
| `cadence-audio-codec`, `cadence-sound` (fixed) | Putting a file's slices in order | `normalize_slices` called after the fact in five places, with two meanings of a count of zero frames: unknown in the reader and the writer, none in the module (`sampler.rs:438`, `:555`, `:1100`; `rack/modules.rs:778`, `:810` at `191bc75b`) | `Slices`: in order, one to a frame and capped when collected; `Slices::within` for a sample's length | Done 2026-12-14 |
| `cadence-audio-codec` (fixed) | Which sample rates a sample's file may be at | Read at 4,000 to 384,000 Hz (`sampler.rs:1088`), written at the audio device's 8,000 to 384,000 (`:668`) | `RATES`, for both | Done 2026-12-14; declared. A third range is the signal crate's own (see "Kept as found") |
| `cadence-audio-codec` (fixed) | The key a tuned sample is nearest | Worked out by the reader and by the writer for `smpl`, and not for `inst`, which kept the stated key and cut the tuning to fifty cents (`sampler.rs:403-417`, `:496-520`, `:470-474`) | `stated::nearest_key` for `inst` beside `stated::unity` for `smpl`; the reader trusts `inst`'s tuning only for the key `smpl` gives | Done 2026-12-14; declared |
| `cadence-audio-codec` (fixed) | Decoding the bytes of a file | Two entries, one copying its bytes to call the other, each checking for an empty file and for WavPack (`sampler.rs:767`, `:780`) | `decode`, which takes the bytes it will hand to the decoder | Done 2026-12-14 |
| `cadence-audio-codec` (fixed) | A sample as sixteen bits | The writer's own closure beside `cadence_dsp::math::quantize_pcm_i16`, the same arithmetic (`sampler.rs:718`) | The signal crate's function | Done 2026-12-14 |
| `cadence-sound` (fixed) | Which MIDI velocities a range may be | `VelocityRange::from_midi` and the reader of `inst`, each with its own test of order, top and silence | `MidiVelocities`, and `From<MidiVelocities> for VelocityRange` | Done 2026-12-14 |
| `cadence-sound` (fixed) | A sampler's settings | `SamplePreview` held eleven fields copied from `SamplerParams`, set only by `full` and `region` to the defaults and a stretch (`sampler.rs:187-238`) | `SamplePreview { sample, frames }`; the engine makes its zone from the instrument's own `Zone::from_sample` | Done in `sound` 2026-12-14; the engine's side at its step |
| `cadence-playback` (fixed) | Keeping a sample bank in order | A bank was a bare `Vec` of pairs with a free function to sort it and another to search it; the search asserted in debug builds that the caller had sorted, and each of the render entries sorted its own (`crates/core/src/runtime.rs` `sort_sample_bank`, `lookup_sample_in_bank`; `crates/engine/src/audio/render.rs:601`, `:610` at `191bc75b`) | `SampleBank`, in order when made | Done 2026-12-14; the engine's uses at its step |
| `cadence-sound::control` (fixed 2026-12-14) | Reading a cable's number from a word | `parse_cable_token` and `parse_prefixed_cable_token`: the first took a bare number and the prefixes `cable`, `CABLE`, `c`, `C` and no other casing; the second lowered the case first and needed a prefix. `z1.cable.Cable3` did not resolve and `z1.Cable3` did | One reading, `cable_named`, told whether the word before already said a cable is meant | Done. Declared change: the word for a cable is read in any case wherever it stands, and a signed number (`+3`) is not a cable's |
| `cadence-sound::control` (fixed 2026-12-14) | Making two names comparable | `module_named` lowered the case and swapped spaces and hyphens by hand; the same module names and the zones' went through `normalize_choice_token` a few lines up, which also trims and swaps `/` | `normalize_choice_token` | Done: its one caller had already tried the name by the one rule, so the second try is gone and what is left is `module_otherwise_named` (by number, by kind, by the start of the name), private to the resolver |
| `cadence-sound::instrument::compile` (fixed 2026-12-14) | The patchbay column a module sits in | `ModuleKindTag::column`, copied into `CompiledOp.column` and copied again into `CompiledGraph.column_layout`, with a test that the copies agreed. Nothing rebuilt read either copy | `kind.column()`, which answers a `Column` (sources, modulators, processors, output) and not a number from 0 to 3 | Done. Both copies and the test are gone |
| `cadence-engine::modular_voice` against `cadence-sound` (fixed) | A zone's compiled graph, held | `CompiledGraph` holds boxed lists with public fields; a voice copies each list into an inline array of its own with a count, a filler value for the unused places and a `min` or a fallback on every read (`crates/engine/src/modular_voice/mod.rs:167-185`, `:228-243`, `:562-624`), because a voice must keep the graph it was struck with after the score that held it is retired | One compiled graph that holds its lists inline and can only be made by compiling, which a voice keeps by copying the value | Sound's half done 2026-12-14: `CompiledGraph` holds its modules, cables and lists inline behind accessors, is made only by `Graph::compile`, and says itself which cables arrive at a place (`arriving`) and whether another graph runs the same modules (`same_modules`). The engine's half done 2026-12-14: a voice keeps the graph it was staged with by value and reads it through those accessors; its own arrays, fillers and lookups are gone |
| `cadence-engine::modular_voice` against `cadence-sound` (fixed) | A module's settings as one of eleven kinds | `ModuleParams` in the engine repeats `ModuleKind` variant for variant with its own `from_kind`, `tag` and `write_normalized` (`crates/engine/src/modular_voice/mod.rs:81-165`), and each node repeats the match a third time (`nodes/mod.rs:296-330`). Read in full, nothing but two tests reads `ModuleParams`: each node already holds its kind's settings, which are `Copy`, and only lacked a way to move one along its dial without going back through `ModuleKind` | The settings of each kind move along a dial themselves (`ModuleSettings::set_position`, the same code `ModuleKind::set_position` runs), so a node sets its own and the engine's enum goes | Sound's half done 2026-12-14, with a test that the settings alone and a module holding them agree for every parameter of every kind. The engine's half done 2026-12-14: `ModuleSettings` is a trait in `sound`, each node names its settings as `VoiceModule::Settings`, and `ModuleParams` is gone |
| `cadence-eval` against `cadence-model` (open) | Whether the graph holds together | A project is made only when every node resolves, alone and with the stand-ins of every section and instance, and every harmony, played node and stand-in is of its kind (`Project::broken`, `crates/model/src/project.rs`); what that resolving found is then thrown away. The walk takes `Parts`, which a draft also gives, and asks again on every read: a depth counter through every reading (seven guards on `MAX_DEPTH`), a missing node, a chain of stand-ins too long, each a `Mistyped` in `Unread`. Four readings that answer "nothing moves it" discard the failure (`walk.rs`: the harmony in `seat`, `mode`, `rate`; `driven.rs`: a modulation's curve; `sound.rs`: a resolved period) | A walk made only from a project, which keeps what it resolved for each place. A reading then fails only for asking a node for what it does not yield, or for a node that is not there, both from outside; nothing inside counts depth or discards a failure | 4h, before the session is built on the evaluator. The engine does not read it |
| store (open) | Finding and loading a sample | Six pairs of methods on `SampleLibrary`, one reading the filesystem itself and one through operations a host supplies: `rescan`, `load`, `reload`, `resolve_path`, `resolve_dir`, `list_folder_samples` (`sampler.rs:1498-1893`) | One of each, in the store, which is the filesystem | With the store |
| `cadence-engine::modular_voice` against `cadence-sound` (fixed 2026-12-14) | Which settings a sounding voice follows when its zone is written to | Twelve times: `sound`'s table gives each parameter an `UpdatePolicy`, and each of the eleven nodes had an `update_continuous` that listed its parameters by hand, one `if !locked { target.x = written.x }` each (5 in the drive, 6 in the filter, 8 in the resonator, 7 in the oscillator, and so on). Read side by side, the eleven lists and the table name the same 32 parameters, with none on one side only | `ModuleSettings::follow` in `sound`, over the table; a node's part is `sync_target_logs` where a setting is smoothed on a law of its own | Done, with a test in `sound` that every parameter of every kind is followed exactly when the table says so and left alone when held |
| `cadence-engine::modular_voice` (fixed 2026-12-14) | What every node does with its settings | Four methods written out per kind, forty-four in all: `tag`, `target_params`, `write_target_normalized`, `update_continuous`, and two more matches over the eleven kinds to build a node and to point one at a module (`from_kind`, `stage_from_kind`) | `VoiceModule` names the settings type and lends the target; `staged`, `followed` and `kind_of` are each one generic function; one match builds a node | Done |
| `cadence-engine::modular_voice` and `audio/voice_pool.rs` (fixed 2026-12-14) | Starting a note on a voice | A protocol of up to six calls that the pool had to make in order (`begin_trigger_from_zone`, `apply_trigger_frames`, `apply_trigger_module_param`, `apply_trigger_cable_norm`, `set_trigger_zone_overrides`, `finalize_trigger`), with nothing to stop a call out of order or a voice left begun and never finished; and two shortcuts that ran the sequence their own way (`new_boxed`, `retarget_from_zone`) | `stage` returns `Staged`, and only `Staged` starts a note | Done. The pool starts every note in one place, `Voice::strike` |
| `cadence-engine::modular_voice` (fixed 2026-12-14) | A zone's pan and its rack's tune, for a note | Given in `ZoneTriggerSpec`, given again by `set_trigger_zone_overrides`, and a third time while sounding by `set_continuous_zone_pan_and_tune`, each with its own sanitising and clamp | Given once, as `sound`'s `Playing` and `Common`, in what a note is staged with and in `aim` for a sounding voice; they are in range because those types are, and the kernel clamps neither | Done |
| `cadence-engine::modular_voice` (fixed 2026-12-14) | Where a sampler's sample is | A rack number and an `is_preview` flag in what a note was given, with rack 0 standing for the preview; a key, a remembered index and the flag again in the node, the key made by `Default` as all zeroes; and the lookup written out in the node (remembered index, check the key there, else search) over a function of the old core | `SampleSource` and the node's `Source`; `SampleBank::at` and `find` | Done. A key of zeroes cannot be made: identities are not zero |
| `cadence-engine::modular_voice::nodes::resonator` (fixed 2026-12-14) | What a resonator's bank is set to | Six `applied_*` fields with sentinel values, an `initialized` flag beside them, the six comparisons written inline, and a counter of updates compiled into the node in test builds only | `Option<Applied>` and `Applied::is_stale_for` | Done. A test that the bank is not set again without cause reads whether `applied` changed |
| `cadence-engine::modular_voice::nodes::filter` (fixed 2026-12-14) | The cutoff a filter is running at | Twice: the key of its coefficient cache, and `effective_cutoff_hz`, a copy narrowed to `f32` written beside every update and read by nothing but two diagnostic methods that only tests called | The cache key | Done |
| `cadence-engine::voices` (was `audio/voice_pool.rs:162-235` and `audio/voices.rs:49-59`; fixed 2026-12-14) | What a note is given by its instrument and its zone | `RackBusState` and `ZoneTriggerState` copied a rack's and a zone's settings field by field and matched every parameter again to move one (`apply_norm`); each voice kept two bitmasks of what its note locked (`rack_locks`, `zone_locks`) beside a second copy of the values to restore from | `Given`: `sound`'s `Common` and `Playing`, moved through their own `set_position` and followed through their own `follow`, with what is held kept beside them | Done |
| `cadence-engine::voices` and `scheduler` (was `audio/voice_pool.rs:357` and `audio/scheduler.rs:83`; fixed 2026-12-14) | Which rack a voice or a waiting note is on, when the racks change | `remap_tracks` twice, each walking its own list to turn old rack numbers into new ones | A voice and a waiting note name their rack by identity. `Pool::rewritten` drops what plays a rack that is gone, and a waiting note finds its rack when it falls due | Done |
| `cadence-playback::score` (was `audio/voice_pool.rs:152` and `audio/scheduler.rs:198`; fixed 2026-12-14) | What a score says past its end | `automation_position` in the pool and `resolve_step_action` with `StepAction` in the scheduler each read the end rule and the live window for themselves | `Score::lanes_at` and `Score::stops_at`, beside the span they read | Done |
| `cadence-engine::voices` (was `PREVIEW_TRACK` in `audio/shared.rs`, read at `audio/voice_pool.rs:299-363`; fixed 2026-12-14) | Whether a voice is the preview's | A rack number that no rack has, compared against in every loop over voices and fades | `Origin::Preview`, a voice with no rack | Done |
| `cadence-sound::instrument`, `cadence-playback::sound` (fixed 2026-12-14) | A zone's graph in the order it runs | Held in three places that nothing tied together: `Graph::compile` made one whenever asked, a compiled `Sound` kept a list of them for each rack, parallel to the instrument's zones and found by counting, and whoever struck a note handed the voice a zone and a compiled graph as two arguments that had to be of the same zone | A `Graph` holds its own `CompiledGraph` and works it out again on every change to its modules, cables or bypasses; an amount is set in place. `Graph::compiled` reads it. `Graph::compile`, `Sound::graphs` and `Sound::graph` are gone | Done |
| `cadence-sound::instrument` (fixed 2026-12-14), old `audio/voice_pool.rs` (`RackBusState`, `:150-222`) | An instrument's own five parameters | Five loose fields of `Instrument` with a match to read one and a match to store one; and again in the old pool as `RackBusState`, with `from_rack` to copy the five and `apply_norm` to move one along its dial, each a third and fourth match over `RackParam` | `Common`: one small value with `param`, `set_param`, `set_position` and `follow`. An `Instrument` holds one (`Instrument::common`), and a voice copies it for the note it plays | Done in `sound`; the pool's copy goes when the pool is rebuilt |
| `cadence-sound::instrument` (fixed 2026-12-14), old `audio/voice_pool.rs` (`ZoneTriggerState`, `:226-278`; `:1143-1160`) | How a zone plays a note: level, pan, root, and how it makes voices | Four fields of `Zone` with a match each way; again in the old pool as `ZoneTriggerState` with `from_zone` and `apply_norm`, which clamped a glide by a method that existed for it alone (`set_glide_ms_clamped`); and the rule that a root which moves takes the samplers' roots with it, written in `Zone::move_root`, in `Graph::move_sampler_roots`, and a third time in the old pool for one note | `Playing`: one small value with `param`, `set_position` and `follow`, which follows only what reaches a sounding voice at once. A `Zone` holds one (`Zone::playing`). The root move is `SamplerParams::move_root`, which the graph and a voice both call | Done in `sound`; the pool's copies go when the pool is rebuilt |
| `cadence-engine::voices`, `modular_voice` (fixed 2026-12-14) | Telling a sounding voice the tempo | Twice: `set_bpm` from the pool, guarded by a copy of the last tempo, and an argument to `follow_zone` | `Pool::follow` alone | Done |


Checked and not of this kind: `cadence-dsp` (the envelope's stage machine is four functions in one file; the `f32`/`f64` twins are listed below), `cadence-music::curve` (one function), and, since its rebuild, the instrument in `cadence-sound` (`Instrument`, `Zone` and `Graph`: accessors and judged operations over private fields).

## Kept as found, could be better

Choices in the existing code that the rebuild has carried forward so far, each with what would be better and why it was not changed in passing. Entries leave this list when they are changed or when the owner says the current choice stands.

| Where | Kept | Better | Why not yet |
|---|---|---|---|
| `cadence-dsp`, every effect kernel | A kernel sanitises and clamps its settings on every update, though authored values are validated before they arrive | Settings that can only hold finite in-range values (private fields, checked construction), so a kernel trusts what it is given | The clamps are also what stops a non-finite modulated value reaching a filter. Removing them needs a decision on where modulation is bounded, and a render comparison |
| `cadence-dsp`, settings structs | Bare `f32` fields with the unit in the name (`cutoff_hz`, `decay_seconds`, `threshold_db`) | Unit types (`Hz`, `Db`, `Ms`), so a decibel cannot be passed where a ratio is expected | Touches every kernel signature and every caller; worth doing once, with the parameter tables |
| `cadence-dsp::math`, `gain` | Fifteen or so `f32`/`f64` twins of one function (`db_to_lin` and `db_to_lin_f64`) | One generic function over a float trait | It is the signal path. Monomorphised code should be identical, and I want the renders to prove it before changing it |
| `cadence-dsp::math` | One 1,500-line module for decibels, smoothing, fades, interpolation, tempo and PCM quantisation | Modules by subject (`level`, `smooth`, `interp`, `tempo`, `pcm`) | Pure reorganisation; cheap to do before `engine` is rebuilt against it |
| `cadence-dsp::slice` | One module for a live peak recorder, transient detection, grid slicing and offline buffer edits | Separate modules; the peak recorder is not slicing | As above |
| `cadence-dsp` names | `DelayPatch`, `CompiledFilterPattern`: authoring words on signal types | `delay::Settings`, `env::StepGrid` | Naming only, and every caller is being rewritten anyway, so this is the cheap moment. Owner's call on the vocabulary |
| `cadence-dsp::slice::BufferError` | The sentences a musician reads are still produced by the error's `Display` | The error carries facts; the workspace owns the wording | The workspace does not exist yet |
| `cadence-dsp::math` | Tempo limits and `step_seconds_at_bpm` live with signal math because the delay syncs to tempo | Musical time in one place below both | Needs the placement of `music` and `timeline` settled first |
| `cadence-sound::mixer::EffectParam` | One flat enum of 35 parameters shared by eight effects; asking a delay for its ceiling answers `None` | A parameter enum per effect, so a pairing that does not exist cannot be written | It changes how every effect parameter is addressed, on the wire and in MIDI maps. Belongs with the authoring vocabulary |
| `cadence-sound`, choice spellings | Each mode accepts a list of spellings, including its index as a string (`"0"`, `"303"`, `"west_coast"`) | The domain knows a mode's one name; other spellings belong to whatever parses commands | Whether anyone relies on the aliases is the owner's to say |
| `cadence-sound`, `cadence-playback`, addresses | Authoring has one address now: the model's `Address` holds `InstrumentParam` and `MixerParam` as they are, and `ParamRef` with its conversions is gone. `CompiledMixerTarget` remains a second way to name a mixer parameter, for the compiled score | The compiled score names a target by the same `MixerParam`, with the gain rule beside it | Step 4, with the evaluator, which is what writes it |
| `cadence-sound::mixer::FilterEffect`, `LiveFlags` | A rack effect and the mute flags point at material nodes and lanes by raw `u64`, because `sound` cannot name the model's id types | The binding held by the model as a relation, or an id type both can name | Needs the model's shape settled |
| `crates/store/src/grooves.rs`, `crates/session/src/presets.rs` (moved as text, not built) | Finding a groove bank on disk (directory roots, file names, an injected reader, warnings) and the preset catalog (roots, slugs, lookup, hints) were in `sound`. `sound` now holds both as plain data; the code that searches was moved here unchanged and still names the old types | The store finds and reads a bank and hands back `FoundBank`; the session owns the preset catalog | The store and the session are not rebuilt yet |
| `cadence-sound::instrument::Instrument::demo_*` | Demo content is built by methods on the domain type | Content built by a content module from public constructors | Small; move when `Project::demo` is placed |
| `cadence-sound::instrument`: `Module`, `Cable` and the settings of each kind of module | Plain data with public fields, checked on the way into a graph (`Graph::new`, `add_module`, `set_settings`, `add_cable`) and only ever lent back immutably. What a module's settings may not be is a typed `Malformed` | Settings that cannot hold an unfit value, so there is nothing to check on the way in | 58 parameters over 11 kinds, written as literals by the templates and the importers. It goes with unifying processors, after the Sound milestone |
| `crates/sound/src/instrument/templates.rs:34`, `:45`, `:48`, `:519`, `:659`, `:747` | A built-in instrument is checked when it is made, at run time, through `expect`; a test makes all nine | Built-ins checked when the program is built | Needs `Graph::new` and `Instrument::new` to be `const`, which their `Vec`s prevent. The test `every_built_in_instrument_is_made_of_its_parts_and_runs_forward` stands in |
| `cadence-sound::instrument::SamplerModule::path` | A sample's path is an `Option<String>` checked to be not blank and at most 1,024 bytes | A path type made where a path enters, saying whether it is relative to the song or a label in a catalog | What a sample's path is belongs to the store and the session (step 5 and after) |
| `cadence-sound::instrument` keys | A key is a `u8`, checked where it enters a range (`KeyRange::new`, `only`) or brought back to the top key (`KeyRange::nearest`, `Zone::sample_pad`, `Zone::move_root`) | `cadence_notation::note::MidiNote`, which now exists below both `sound` and `music` | It crosses the compiled score and the engine; taken up when the compiled score is rebuilt (step 4a) |
| `crates/sound/src/instrument/compile.rs` | The compiled graph carries the patchbay column of each module (`column_layout`, `PATCHBAY_COLUMNS`), and modules free to run in either order are ordered by column and then identity | The column is a view's layout; the order only needs to be fixed | The order decides which cable of a loop is the feedback one, so a render depends on it. Kept exactly; the layout moves to the view when the patchbay is rebuilt |
| `crates/sound/src/instrument/samples.rs` (`Zone::load_sample`) | A load that may be refused works on a copy of the zone and puts it back when the sampler has taken the sample | Check and commit without the copy | A zone is at most 24 modules and 64 cables, copied when someone loads a sample |
| `cadence-sound::instrument::RackTemplate`, `presets::RackPreset` | Named for the rack, though each holds an instrument | `InstrumentTemplate`, `InstrumentPreset` | The words are on screen and in saved presets; with the formats and the workspace |
| `cadence-sound`, mutators | Checked mutators the project's mutation path calls are `pub`, since that path is now in another crate | Fine where the mutator keeps the type's invariants; each one opened is recorded above | Watch the list as the model is rebuilt |
| `cadence-music::tempo`, `cadence-dsp::math` | Tempo limits, `sanitize_bpm` and `step_seconds_at_bpm` are defined in the signal crate, and `Bpm` is built on them | Tempo defined in `music`; kernels take seconds | The tempo-synced delay reads tempo directly; changing it touches signal code |
| `cadence-model`, identities | `type Id = u64` names nodes, lanes, racks, sections, instances, placements and devices alike, and the compiled score's `EventOrigin` carries the same raw `u64`. Beneath the model this is fixed: `cadence-id` has a type per kind and `sound` uses them throughout | The model and the compiled score use the same types, and add the kinds only they have | Step 3a in the model: it touches every signature in the model and evaluator |
| `cadence-eval`, context families | `compile`, `compile_with_flags`, `compile_with_live`, `compile_with_grooves` and a dozen similar families pass the same three values (live flags, live values, filter grooves) | One value for what is being performed, given once | Fixed 12-14 for the song: a `Walk` is made with the project's parts, the groove bank and what hands hold, and `Walk::song` takes the flags. The live window and a take follow in 4e and 4f |
| `cadence-playback`, status wording | `label()` on `CapturePhase`, `AudioInputStatus` and `AudioStreamStatus` and `message()` on `AudioErrorCode` are words the musician reads (`"OVERLOAD PAUSED"`, `"INPUT ERROR"`), defined in the contract crate; the host has its own `audio_error_code_slug` and the app's MIDI view a `summary` over the same enums | The contract carries the fact. The workspace owns the wording and the wire owns its names | The workspace and wire do not exist yet |
| `cadence-playback::midi` and the engine (survey only, the engine side not yet read) | Bytes to `MidiMessage` is `parse` here; message to bytes and to a ring word (`transmit`, `pack`, `unpack`) is in the engine | One codec in one place | When the engine is brought in |
| `cadence-sound::mixer::effect_params` | The effect parameter table writes each range as a literal, though `cadence_dsp::bounds` now holds the same numbers and the kernels clamp to them | The table reads the constants, so a range is stated once | Deferred on purpose when the table was rebuilt (2026-12-13): the ranges were reproduced first so the golden comparison had one variable. Cheap to do next time `sound` is opened |
| `cadence-model::material::Node` | `new`, `named` and `with_name`: three constructors, of which only `with_name` trims the name | One constructor taking a name type | Step 3; see the name row under "Implemented more than once" |
| Every parameter, all crates | A value is an `f32` whatever it is: a choice is its index, a switch is 0 or 1, a note is its number | A value type per kind of scale, so a choice cannot be set to 2.5 and then rounded | It is the shape of every address, automation lane and wire message. Decide with the authoring vocabulary |
| `cadence-sound::instrument::SamplerParams` | A stored `0` at an end marker means "to the end of the sample", and a sampler with no sample has no markers to ask about | An end that is either a frame or `End`, as a type | It is in every saved rack; changes with the format |
| `cadence-sound`, parameter enums | `ModuleParam` and `EffectParam` are flat, so an address can name a parameter its kind lacks and the owner answers `ParamError::Absent` | A parameter enum per kind (the `EffectParam` row above, and the same for modules) | As that row |
| `cadence-sound`: `PatchCable`, `RackModule`, `PanelPin`, `SamplerParams`, `SamplerModule`, `RackPreset` | Public fields with a `validate()` run after the fact, so a value can be wrong between the write and the check. (`EffectDevice` and `Modulator` were on this list; their fields are private now.) `Mixer::instrument_mut` hands out a patch that holds these | Private fields behind the checked setters that now exist | `SampleMetadata` left this list on 2026-12-14. Read again then: nothing outside `cadence-sound` writes `SamplerParams` or `SamplerModule` fields any more, so those two are sound's own to close, before the engine is built on them. The rest wait for the formats, which make them from stored values |
| `cadence-sound`, validation | `validate()` and most constructors report through `anyhow` with composed sentences; only the new parameter paths return typed refusals (`Refusal`, `ParamError`, `Unfit`, `Undrivable`) | Typed errors throughout; the workspace words them | Step 3, with the owners |
| `crates/model/src/material/transform.rs` | Which transforms may be switched off is a list: a time scale, an every, a concat and a stack may not, though each yields the kind it is given | Any transform that yields its input's kind may be switched off, its period then being its input's | It changes what the editor offers, so it is the owner's to rule on |
| `crates/model/src/material/nodes.rs` | A node is found by searching the list, and every change copies the list and resolves the whole graph again | An index by identity, and a check of only what the change can reach | Correct first; the list is at most 4,096 nodes and changes come at the speed of a hand. To measure when the editor runs on it |
| `crates/model/src/material/node.rs` | A source's own settings (a Euclidean rhythm's pulses, steps and rotation; a seeded curve's range and seed), an arpeggio's mode and a chance's seed are fields set by redefining the node, not parameters | Each a parameter like any other setting | They are not addressable today; adding them is new surface, for after the freeze |
| `crates/model/src/material/transform.rs` | A control transform names the control it locks by text, and each rack a lane plays is asked what answers to it | Kept on purpose: material belongs to no rack, so it cannot hold a rack's address | Not a defect; listed so the choice is visible |
| `crates/model/src/arrangement/mod.rs` | The song's own sheet refuses three things a section's sheet takes (a silence, the section clock, a start before step 0), by one check in `Contents::broken` | A second item type for the song would make them unwritable, at the price of two item types and conversions between them wherever an item moves between sheets | One item type was judged the larger gain, and on the song each of the three is a second way to say something already sayable. The owner's to overrule |
| `crates/model/src/arrangement/mod.rs` | A draft is a full copy and finishing checks everything | Checking what a change can reach | Correct first, as for `Nodes`; to measure when the editor runs on it |
| `crates/model/src/arrangement/lane.rs`, `section.rs` | `Lane`, `Section` and `Instance` are plain values with public fields | Kept on purpose: they are what is handed to a draft, and being whole is the arrangement's | Not a defect; listed so the choice is visible |
| `crates/model/src/arrangement/item.rs:10` | `MAX_OFFSET` is 1,048,576 steps, eight times the longest song | A bound with a stated reason | The number is carried over; why it is that one is not recorded anywhere I found |
| `crates/model/src/measures.rs`, `crates/dsp/src/math.rs` | Two default tempos: 128 for a new song and for a tempo setting at rest, 120 for a tempo that is not a number | They say different things and may both be meant | The owner's to say whether they should be one |
| `crates/model/src/project.rs` (`Draft`), `crates/model/src/arrangement/mod.rs:413-423` | A project draft's parts are public, so a lane can be removed from the arrangement alone, leaving the mixer following it, and a rack, an effect, a send, a zone or a macro can be taken from its part alone, leaving a binding, a modulation or a pin naming it; the draft then does not finish. `Draft::remove_lane` and `Draft::remove_node` do all of it; for the rest the caller has to call `Draft::forget_what_is_gone`. `lane_mut`, `section_mut` and `instance_mut` hand out the plain part, checked when the draft finishes | Only the draft's own operations where a change crosses owners, each forgetting what it takes away | A refusal, never a broken project; narrowed when part (f) shows which operations edits need |
| `crates/model/src/project.rs:105`, `:140`, `:146`, `:164` | What holds pins or stand-ins is named by a `SheetRef`, which can also name the song. The song holds neither | A type for "a section or one of its instances", used by `Driver::Pins`, `Refused::Pinned`, `Refused::StandIn` and `Refused::StoodIn`, and by the two `ContextParam` variants that differ only in it | Changed 2026-12-14: `SettingsRef`. Leaves this list |
| `crates/model/src/macros.rs:95` (`Binding::at`) | A sweep is `from + (to - from) * turned`, as it was. Fully turned it can land one unit in the last place off `to` (0.9 to 0.1 ends at 0.100000024) | A form exact at both ends | It would move every macro-driven value by rounding and so every render of a song with a macro, for nothing audible. To decide after the Sound milestone, when a changed render can be told from a broken one |
| `crates/model/src/macros.rs:9`, `:19`, `crates/model/src/modulation.rs` (`MAX_MODULATIONS`) | Eight macros, sixteen bindings each, 256 modulations: the numbers as found, with no recorded reason | Numbers chosen from what the evaluator and the controller surface cost | The evaluator and session steps |
| `crates/session/src/address_class.rs` (text, not built) | How a change to a parameter reaches what is playing was a class on the address (`Sound`, `Score`), and a macro's class depended on what it was bound to | Now nearly a fact of the type: an instrument's or the mixer's parameter is the sound's, the rest are the score's, and a macro is whichever its targets are. Whoever applies a change decides, from the address | The session and the evaluator, where a change is applied |
| `crates/workspace/src/address_words.rs` (text, not built) | 534 lines of badges, short labels and entity names for an address, written against `ParamRef` and the old `Project` | The workspace words an `Address` from each owner's table of names | The workspace step |
| `crates/model/src/address.rs`, pins | A pin holds a value as it is read (440 Hz); a binding and a modulation move a dial position (0 to 1). Two ways to say where a parameter is | Both are right for what they do (a pin is read by a person; a sweep should follow the taper), but a marker can only be moved, not pinned, because its value needs the sample's length | If markers get a length the project knows ("One identity for a piece of audio", under "Still open") |
| `crates/model/src/project.rs` (`Song::feel`), `crates/model/src/arrangement/context.rs`, `crates/model/src/material/transform.rs` | A swing, a dynamic and a transposition are numbers checked against their specification where they are stored | A type for each that cannot hold a wrong value | The specification is the one statement of the range either way; the types are a pass over `measures` |
| `crates/model/src/project.rs` (`Project::meter_of`) | The meter of an instance is worked out here; the key, harmony, tempo and feel at a step are still in `material/form.rs` | One resolution of the conductor, which the bar map also asks | Changed 2026-12-14: `Scope` is the one resolution, and the bar map asks the form. Leaves this list |
| `crates/model/src/project.rs` (`Song::titled`) | A new song is in D natural minor, sixteen bars, 128 BPM, and its clock runs past the end | Carried over as found | The owner's choices; listed so they are visible |
| `crates/model/src/project.rs` (`Refused::Timing`) | One refusal for two causes: a launch that waits for too many bars, and too wide a late tolerance | One each | Small; with the workspace's wording |
| `crates/sound/src/instrument/templates.rs` | The built-in templates wire modules by literal number (`c!(4)` from `m!(1)` to `m!(3)`) and build with `expect` in `build_zone` and `build_patch` | A builder that hands out identities as modules are added, so a template names its parts and cannot name a missing one; templates that cannot fail | The numbers are what saved songs and the golden tables refer to, so this waits until a format rewrite is on the table |
| `crates/sound/src/presets.rs:45` | `RackPreset::is_kit` answers yes when the category text contains "kit" | Being a kit is a fact of the patch alone | It decides which presets the preset browser lists under Kit (`crates/app/src/controller/editor/preset_browser.rs:99`); changing it changes what is listed, so it is the owner's to rule on |
| `crates/session/src/presets.rs` (moved text) | `normalize_preset_key` hard-codes aliases for factory presets ("808" finds "tr-808"); `PresetEntry` repeats the preset's name and category beside the preset | Aliases stated in the preset file, or none; an entry that holds the preset and its path | The session step |
| `crates/sound/src/mixer/effects.rs` | `FilterEffect` holds a groove slot and an optional node; the node wins when present, and the slot is still stored | One value that is either: `Follows::{Groove(GrooveSlot), Material(NodeId)}` | It is two parameters in the golden table and two fields in the file; changed with the processors after the Sound milestone |
| `crates/sound/src/filter_grooves.rs` | An empty slot writes as "07 Neutral Pulse", and that text cannot be read back, because reading matches the grooves the bank holds | Reading accepts a bare slot number for any slot | Reproduced from the reference, where it is the same; the golden table has no such line to hold a change to |
| `crates/model/src/groove_bank.rs` | `GrooveBankRef` checks its path by hand (relative, no control characters, a length limit); a sampler's sample path is checked the same way at `crates/model/src/material/validate.rs:724` | One portable-path type for every path a project stores | Step 3d, with the project |
| `crates/sound/src/control.rs` (`RackPathResolver`, `module_named`) | Reading "zone:2" or "cable:5" from text is in `sound` beside the types | Address text read and written in one place for every kind of address | Step 3e, with the model's addresses |
| `cadence-sound::instrument::UpdatePolicy::label`, `Undrivable`'s `Display` | Words a musician reads (`LIVE`, `TRIG`, `VOICE`) defined on a domain type | The workspace owns wording | The workspace does not exist yet |
| `cadence-sound::mixer::RackModKind` | `tag()` answers with a `ModuleKindTag` and `kind_tag()` with a `RackModKindTag` | One tag; a modulator kind names the module kind it wraps when asked for it | Naming; with the owners in step 3 |
| `cadence-notation::unit` | A fader at unity writes `+0.0 dB` where a decibel parameter at zero writes `0.0 dB` | One of the two | Reproduced from the reference; the owner's eye decides which |
| `cadence-notation::spec`, listed scales | A value that is not on the list reads as the first entry | Refuse it, as `check` does | Reproduced from the reference |
| `cadence-notation::unit::Toggle` | Accepts `one_shot` and `gate` as spellings of on and off, because one sampler switch used them | The switch's own unit, or neither | Reproduced from the reference |
| `cadence-notation::choice` | Each choice lists its own index as a spelling by hand (`"0"`, `"1"`) | Reading an index is the unit's job, once | With the inherent-wrapper row under "Implemented more than once" |
| `cadence-sound::control::ramp_normalized` | Reads a position that is not a finite number as the bottom of the dial. It moves between two positions with no specification in hand, so it cannot know where the parameter rests | Let the broken position through, so that `Spec::denormalize` rests the parameter | With the engine, which calls it while the song plays; automation points are already checked to be finite, so it should never see one |
| `cadence-sound::mixer::Mixer` | It has no operations yet for adding or removing a rack or a duck. `rack_mut` hands out a whole `Rack`, whose `id`, `name`, `chain`, `modulators` and `mod_links` are public fields | `add_rack`, `remove_rack` (which also clears the sends, outputs and ducks that pointed at it), `add_duck`, `remove_duck`; private fields on `Rack` | Step 3: the rules for removing a rack live in the model's `mutate.rs` today and move when it is rebuilt, with that file in view |
| `cadence-sound`, ducks | A duck's depth and recovery have a `Spec` and a checked setter but no address: `MixerParam` cannot name them, so they cannot be driven by a macro, a modulation or a controller as their siblings can | A `MixerParam::Duck { duck, param }` | A capability the editor does not have today; for the owner to decide |
| `crates/formats/src/filter_grooves.rs`, `crates/formats/src/presets.rs` | The byte limits for a groove bank and a preset file, and the preset file version, were constants in `sound`; they are file-format facts and sit here now, in files that otherwise still name the old types | Formats decodes into `GrooveBank` and `RackPreset` and owns everything about the files | Step 5, with the formats |
| `cadence-sound::mixer`, lanes | A duck names the lane that drives it and a modulator the lane that restarts it. The mixer cannot know whether the lane exists, so the project has to call `Mixer::forget_lane` when it removes one | Nothing better while lanes and racks have different owners; the project's one remove-lane operation is where the call lives | Step 3: the call is made in exactly one place, and a test holds it |
| `cadence-sound::mixer::ModTarget::Send` | A link on the master can be written to move a send, though the master has none. One check refuses it (`Strip::check_send_links` with no sends) | Links typed by what their strip can hold | With the one vocabulary of modulators, after the Sound milestone |
| `cadence-sound::mixer`, caps | `MAX_RACKS = 24` and `MAX_INSTRUMENTS = 16` are today's totals carried over (16 voice + 4 bus + 4 return racks; 16 racks with voices). The per-role caps are gone | Numbers chosen from what the engine's pools cost | The engine step, where the pools are read |
| `cadence-sound::mixer`, structural changes | Each one copies the mixer, changes the copy and checks it whole. One statement of the invariants, at the cost of copying every instrument's settings per structural edit | A check local to the change, if the copy ever shows up in a measurement | Measure with the model built; these happen at the speed of an editor, not of audio |
| `cadence-sound::mixer`, wording | `MixerParam::label`, `ModTarget::label` and the sentences in structural errors are words a musician may read, composed in the domain crate | The domain names things; the workspace words them | With typed errors (row above on validation), a sweep across the lower crates |
| `cadence-sound::mixer::LiveFlags` | Mute and solo are public sets keyed by `StripRef` and rack ID, and a flag for a rack that has been removed stays in them | The project's remove-rack operation clears them, or the flags live beside the mixer they describe | Step 3, with the session's live state |
| `cadence-sound::mixer::EffectDevice::prefers_subtle_insert_mix` | A delay or reverb starts at 30% wet on a strip that carries dry sound and fully wet on a return. The device knows only its half; the caller has to ask `Mixer::fed_by` whether the rack is fed only by sends | One creation operation on the mixer that takes the kind and the strip | With the workspace's add-effect command, which is the only caller |
| `cadence-sound::mixer::CompiledMixerTarget` | Whether a modulation of an output's gain replaces the fader or multiplies it is decided where modulation is compiled (the evaluator), and shows in `sound` as the `GainScale` target. The model's `multiplicative_mod` flag restated it for views | One statement of the rule beside the target | Step 4, with the evaluator |
| Items opened to `pub` because their caller is now in another crate | `notation`: `nudge_quantized`, `nudge_log`, `format_choice_index`, `parse_choice_index`, `parse_midi_or_note`. `dsp`: `LIN_FLOOR_F32`. `sound`: the sampler parameter view's `read_normalized`, `format_param` and `nudge_param`, `FrameValue::interpolate`, `Instrument::demo_*`. `model`: `Project::resolve_conductor`, `signature_in`. `playback`: `ModLane::sampler` | Each is either part of a deliberate interface or private again | Reviewed as its owning crate is rebuilt (steps 2 to 4); none was opened to get round a check |
| `crates/sound/src/mixer/rack.rs` (`strip_mut`), `crates/sound/src/mixer/racks.rs` | Three rules span two types and are held by the files of one module, not by a type: a link that moves a send needs the rack's sends (so a link goes on through `Rack::add_link`, and `Strip::add_link` is told the sends), a rack's routing needs the other racks, and effect identities are unique across strips. Each type's fields are private to its file, but the `pub(super)` doors between the files have to be used correctly | A strip that cannot be handed out with `add_link` on it, or send links held by the rack | The `mixer` module is the owner and nothing outside it can reach these doors; splitting further would add types that only forward. A test rebuilds every value from its parts after each change |
| `crates/sound/src/mixer/racks.rs` (`put_duck`), `crates/sound/src/mixer/duck.rs:105-116` | A duck is added or replaced whole by its identity, where every other thing a mixer holds is added once and then lent or set. A duck value has public setters for its name, lane and target, used before it is put | `add_duck` and a lent duck, or a duck's depth and recovery as addresses like its siblings (already a question for the owner) | Decided with whether a duck stays a separate mechanism, after the Sound milestone ("unify processors and modulators") |
| `crates/sound/src/mixer/effects.rs:96-124`, `crates/sound/src/mixer/modulation.rs:32` | An effect's and a modulator's settings are plain data with public fields, checked when they enter (`EffectDevice::new`, `replace_settings`, `Modulator::new`), as a module's are | Settings that cannot hold an unfit value | Same as the row for the kernels: goes with the unification of processors, after the Sound milestone |
| `crates/sound/src/mixer/strip.rs` (`Strip::name`), `rack.rs`, `effects.rs`, `modulation.rs`, `duck.rs` | A name is read as `&str`, so making a value again from another's parts reads the name again | Read as the name type | One convention across `sound` and the model; changed in one pass when the formats are rebuilt and show which the callers want |
| `crates/sound/src/mixer/mod.rs` (`MAX_EFFECT_DEVICES` 24, `MAX_CHAIN_EFFECTS` 4, `MAX_RACKS` 24) | The strips could hold 100 effects by their own limit and the mixer allows 24 between them, so a song can be refused an effect on a strip with room | One limit that follows from the other, or a pool the engine sizes from the song | The number is the size of the engine's effect pool; decided at the engine step |
| `crates/sound/src/mixer/effects.rs:388` (`prefers_subtle_insert_mix`), `effects.rs:46` and `modulation.rs:21` (`default_kind`) | Where a new effect of a kind starts is in `sound`, and one of the starting values is chosen by a question the app asks (`crates/app/src/controller/dispatch/mixer.rs`) | One statement of what a new effect of each kind is | Workspace step, where the command that adds an effect is rebuilt |
| `crates/model/src/song.rs` (`Song`), `arrangement/lane.rs` (`Lane`), `section.rs` (`Section`, `Instance`), `modulation.rs` (`Modulation`), `item.rs` (`Play`), `lane.rs` (`Launch`) | Public fields, each of a type that is valid alone. What spans fields or needs the rest of the project is checked where the value is held: by its collection's draft and by `Project` | Private fields with the checks in the type, where a rule belongs to the type alone (a section's length, an instance's start) | Their own rules are few and all need the whole (the song's length, the other instances). Judged once the sheets and the form are rebuilt in part (g) and show who constructs them |
| `crates/model/src/project.rs` (`Draft::apply`) | A draft is one copy of the project, changed in place. Each change asks `drivable` of every driver before and after it, and the whole project is checked once when the draft finishes | The edit says which targets it can end, so only their drivers are asked | Robust first: any edit that ends something is covered without being listed. Measured when a gesture's proposals run through it in the session |
| `crates/model/src/project.rs` (`Project::new`) | A project made of parts keeps an unnamed node nothing reads until its first change, where `Draft::finish` drops it | One rule at both doors | A project from a file should say what it dropped, which is the format's decision; taken with `formats` |
| `crates/model/src/material/nodes.rs` (`drop_unread`), `project.rs` (`finish`) | A node with no name lives only while something reads it, as before: the rule that stages and the copies an edit makes do not pile up | An explicit owner for such a node (the item or stage that made it), so its life is stated and not found by reachability | It is how every lens makes a variation today; a stated owner is a change to what an item holds, judged with sheets in part (g) |
| `crates/model/src/arrangement/sheet.rs` (`Sheet::put`) | Inside the arrangement a sheet replaces an item with the same identity; `arrangement::Edit::AddItem` refuses one already held before it gets there | A sheet that only adds | Changed 2026-12-14: `Sheet::add` is public and refuses an identity it holds; `replace` is the arrangement's own. Leaves this list |
| `crates/model/src/address.rs` (`Driver::Pins(SheetRef)`) | A pin's holder is named by a sheet reference, which can say "the song", and the song pins nothing | A type with the two holders there are | One more reference type beside `SheetRef`; taken with the decision on whether an instance's tempo and feel are addresses |
| `crates/model/src/arrangement/param.rs` (`ContextParam`) | A section's and an instance's settings are two variants with the same members | One variant over "a stretch" | Follows the same decision |
| `crates/sound/src/mixer/racks.rs` (`forget_lane`, `follow_instead`) | Two public operations on a mixer that are not in `mixer::Edit`: they are what the project does to the mixer when a lane goes or a stage is put in | Not callable from above the model | They cannot break a mixer, and Rust has no visibility between two crates short of a third. Left public and named here |
| `crates/sound/src/mixer/edit.rs` (`Edit::PutDuck`) | The one upsert left in an edit vocabulary | `AddDuck` and targeted edits, as everywhere else | The duck question already open with the owner (whether depth and recovery are addresses) decides its shape |
| `crates/model/src/arrangement/lane.rs` (`lane::Edit::Launch`) | Adds a launch slot or changes the one for its node, as the old `AddLaunchable` did | `AddLaunch` and a slot edit | A lane has one slot per node and the slot is three small fields; kept as one edit and named here |
| `crates/model/src/arrangement/laid.rs` (`Contents::lay`) | The laid sheets are built whole on request, for every lane, from the arrangement and a length. Nothing keeps them between two readers | Kept beside the project and rebuilt only for the lanes a change touched | Who reads it how often is the evaluator's and the views' to show (steps 4 and the workspace); the function is the same either way |
| `crates/model/src/arrangement/item.rs` (`Edit::Place`) | Moving an item's first step leaves its exceptions on the same steps of the item, and a node read from the item's start restarts there, as replacing a placement did. `Edit::Trim` is the change that keeps what sounds | One of the two as the meaning of dragging an item's left edge | It is a choice about the gesture; put to the owner when the Arrange lens is rebuilt |
| `crates/model/src/scope.rs` (`Parts::scope_of`) | An item that names an instance to be played in, where that instance is gone, is played in whatever each note sounds in. An arrangement cannot hold such an item, so the arm is reached only in a draft | An item that cannot name an instance that is not there | Needs the item's context to be resolved by the arrangement at the edit, with sheets of a draft; small, taken with the authoring vocabulary |
| `crates/model/src/material/nodes.rs` (`Resolved.length`) | A stage's length is its whole period, as `editor_period` had it: a five-step motif that follows a 64-step harmony is 320 steps long | A length that is what an editor should show of it, which for a stage that moves nothing in time is its main input's | It is what every view of a derived node draws today; decided with the workspace's material lens |
| `crates/model/src/material/groove.rs` | A groove of eight or thirty-two to the bar is written as a curve and a stage that halves or doubles its speed | A curve whose period says it, one node instead of two | The forked material has to compile to the groove's own pattern, which is checked at the evaluator step; change it after that test exists |
| `crates/model/src/timing.rs` (`Project::lands`) | A change may land on a boundary already passed, when it is within the late tolerance, so the answer can be before the step asked from | An answer that says how late it is, so that what plays it cannot mistake it for a step to wait for | The session decides how a late landing is played; kept as the performance had it |
| `crates/model/src/timing.rs` (`Boundary::Cycle`) | The turn of a node is read with nothing stood in, whichever instance is playing | The node as the playing instance reads it | A launch is a song-wide act today; decided with the session's launch |
| `crates/sound/src/control.rs` (`ControlResolveError::Ambiguous`) | A name that fitted several controls was refused with their names as text, built as the resolver went and not the same way in every branch | The controls themselves, worded where they are shown | Done 2026-12-14: `Ambiguous(Vec<Control>)`, each control once however many ways the name fitted it. The resolver writes no names. What is left as found: the order of its tries (a pin's label, a rack parameter, a cable, a module's parameter, a zone's, then paths), which the score tables pin |
| `crates/model/src/sketch.rs` | The built-in song lives in the model, with three `expect`s on constants that a test holds true | Content owned by whoever opens with it (the session), and constructors that cannot fail for constants | It needs nothing but the model, and the golden score has to reach it from the evaluator's tests; moved when the session is built |
| `crates/model/src/controls.rs` (`Parts::note_controls`) | The whole song is read each time it is asked | Read per lane, or kept with the revision it was read at | Nothing above the model asks yet; the session decides when it does |
| `crates/model/src/project.rs` (`Refused::Harmony { at: SheetRef }`) | Whose harmony is not a degree curve is said with a sheet's name, because the song, a section and an instance are the three that set one | A name for the three levels that set things, of which a `SettingsRef` is the upper two | The same three cases under a name that means something else; one use |
| `crates/model/src/arrangement/param.rs` (`ContextParam::Lane`, `Item`) | Two addresses that differ only in whose voice settings they reach, as the conductor's two did | One address with a name for "a lane or an item" | Nothing else pairs a lane with an item, so the name would have one user; revisit if a second appears |
| `crates/model/src/arrangement/section.rs` (`Settings`) | Public fields, each of a type that is valid alone, like `Section` and `Instance` around it | Private fields behind `apply` | As for the row on `Song`, `Lane`, `Section` and `Instance` above: what spans fields is checked where the value is held |
| `cadence-music::pitch::Degree` | A degree counts from one: 1 is the root, 0 the note below it, and every use subtracts one to find a place in the scale | Counting from zero, as the arithmetic does | It is what every saved file holds and what the score lens shows a musician, who says "the fifth" for 5. The owner's call |
| `cadence-music::note`, the evaluator | A note left to chance is drawn by its index among the notes of its step, so writing an earlier note in the step re-rolls the later ones | A draw keyed by something the note keeps, such as its lead pitch | It changes what every conditional pattern plays; the golden scores pin the present rule. To decide when the walk is written |
| `cadence-music::time` | `TICKS_PER_BEAT`, `TICKS_PER_STEP` and `format_tick_duration` are the phrase-bloom editor's sub-step cursor grid and nothing else uses them | With that editor in the workspace | The editor is not rebuilt yet; they move with it |
| `cadence-music::note::Tones` | The first tone is the lead: the one a single-voice instrument plays and the one a chord is named from, by position | A lead named by the type, or no lead at all | Every reader of a chord relies on it; to settle with the score lens |
| `cadence-music::key::Key` | `root` and `scale` are public fields | Nothing: each is a checked value and every pair of them is a key | Recorded so it is not taken for an oversight |
| `cadence-music::pitch::Pitch::octave` | The coarse nudge in the score lens moved seven degrees whatever the scale | An octave of the scale that holds, which `Pitch::octave(scale)` now gives | A change a musician feels; made when the score lens is rebuilt, with the owner's word |
| `cadence-music::note::StepCondition` | Writes itself as `3:4` through `Display`, while every other value is written by a notation unit | A notation unit for it, with the reading side | No reader exists today; the score lens edits it by cycling. With the score lens |
| `cadence-music::bars::BarSpan` | Fields named `start_step` and `length_steps`, and `step_to_bar_beat_step` returning a one-based triple | A position type with named parts | The transport and the timeline are its readers; with `playback` |
| `cadence-playback::sound::Slot` | An event names its rack by its place among the racks, a `u8`, so a score's events are read against that score's sound and the engine re-places queued events when the racks change | The rack's identity on the event, and the engine keeping its own dense table | The audio thread reads it per event; to settle when the engine is rebuilt |
| `cadence-playback::score::Span::Live` | A live window holds a transport step in the slot `step % steps`, whatever step the window starts at | Nothing, if the ring is the intent; a window counted from its own start otherwise | It is how the engine keeps reading while a new window is published. With the live compile (step 4e) |
| `cadence-playback::score::Tempo` | A stepped tempo whose steps all equal the song's, within 1e-9, becomes a steady one, so a new tempo takes hold at once | A tempo edit that says what it replaces | The session decides what an edit invalidates; with `session` |
| `cadence-playback::score::Lock`, `moving::Moving` | A position outside 0 to 1 is brought to the nearest end and one that is not a number to 0 when it is made, so a score cannot hold one. The old score had public fields and a `validate` that refused a score holding one (`crates/core/src/score.rs:709`, `:765` at `191bc75b`); its compile brought them into range first, so the refusal was of scores made by hand | A constructor that refuses, were anything to make use of the refusal | They are computed values, and the resting-value rule agreed for parameters is the same idea. Recorded so the silence is a decision; declared under `cadence-playback` |
| `cadence-playback::score::Score::sounding` | The score lists the racks that play at least one event, for the store's readiness check | The store asking the events | Cheap to keep, and the store is not rebuilt yet |
| `cadence-playback::sound::Sound::follow` | A sound may lack the pattern of an effect that follows a node, and the effect then plays its groove slot | A sound that is complete, or an effect that says which it plays | Which nodes make a pattern is the evaluator's answer; with step 4d |
| `cadence-eval::notes`, an arpeggio | It looks back over earlier steps in the place of the step being played, not in each earlier step's own place, and no further than the longest gate | Each earlier step read where it was played, so a held chord keeps the stand-ins and harmony it had | It changes what an arpeggio plays across a section boundary; to decide with the golden scores in hand |
| `cadence-eval::notes`, numbers that shape the sound | The softest a shaped note is played (0.01), the least and most a shape gives a gate (a twentieth of it, twice it), how a ratchet falls away (a twentieth softer each strike, to half, never under 0.05) and an arpeggio's gate (72% of its tick, from 0.08 to 2 steps) are constants of the evaluator | Settings of their stages, or one stated rule for each | They are heard in every example, so changing one is a change of sound for the owner |
| `cadence-eval::stream`, a reversal | What starts a step and what falls later in it are told apart by a tolerance, and what falls later wraps round within the same pass | One mirror with no tolerance, once offsets are exact fractions of a step | Offsets are `f32` throughout; see the finding about the tick grid under "Decisions on record" |
| `cadence-eval`, time | A curve is read at an `f64`, a stream at an `i64` step with `f32` offsets, and each stretch converts between them | One exact measure of time within a step | The same; it is the largest single source of tolerances in the walk |
| `cadence-eval::walk`, what is remembered | Notes read are kept by node, step and place for as long as the `Walk` lives, and `forget` drops them all | A memory that reaches back only as far as a carry and an arpeggio can | Whoever compiles a song decides when to forget; settled in 4d |
| `cadence-eval::stream::Hit` | A hit of notes is as hard as its lead tone; a hit of a rhythm is as hard as can be | A rhythm with a level of its own, if a filter is to follow one with dynamics | Only a filter's follow reads the level; nothing asks for more yet |
| `cadence-eval::sound`, a filter's pattern | A hit an eighth of a step or more into its step makes the whole pattern thirty-two steps to the bar; a curve triggers above 0.005; only a stretch of exactly twice or half changes a curve's steps to the bar; a trigger is never softer than 1 of 127 | A pattern that holds when each trigger falls, so no threshold decides its grid | The engine's filter reads a grid of at most `MAX_FILTER_ENV_STEPS` steps; this goes with unifying processors and modulators |
| `cadence-eval::played`, the feel at the end of a stretch | What a late step pushes past its end sounds in the next step only where the same item still shows. Where another item begins, or the item ends, it is not heard | Carried into whatever the lane plays next, or held back to the last moment of its own step | It is the old rule, and the walk's stages now follow it too (see the declared changes). For the owner |
| `cadence-eval::played`, the voice | A transposition something moves is rounded to whole semitones at each step; a dynamic within a millionth of one leaves notes as written | The measure's own rounding, asked of `measures::TRANSPOSE` | Small; the specification already says the measure is whole |
| `cadence-eval::sound`, a marker at rest | A marker a macro at rest turns cannot be set in the instrument, because its place is a share of a sample only the engine holds. It is a lane holding one value for every step | A marker written as a share where an instrument is compiled, measured when the sample is there | Goes with the engine and the sample store in step 5 |
| `cadence-eval::song`, memory | The compile forgets what it has read after each stretch of each lane, so a node two lanes play is read once for each | Forgetting by how far back a carry or an arpeggio can reach | Not measured. To be measured on the large examples once they load |
| `cadence-model`, `cadence-sound`, refusals | A refusal of the model's or the mixer's is a value with no wording (`project::Refused`, `arrangement::Refused`, `nodes::Refused`, `macros::Refused`, `modulation::Refused`, `mixer::Refused`, `graph::Refused`, `instrument::Refused`), while a parameter's, a name's, a score's and the evaluator's word themselves (`Display`) | One rule: a refusal is a value and whoever shows it words it, or every refusal words itself | Seen by the reader of old files, which could print the first kind only as `Debug`. The plan has the workspace own wording; settled when the workspace is rebuilt, and the `Display` impls beneath it reviewed then |
| `cadence-model::project::Draft::finish` | Finishing a draft drops each node with no name that nothing reads, and lets go of what moved it, and gives back the project alone | `finish` saying what it dropped | Whoever loads a file or shows an edit's outcome has to compare before and after to tell. With `formats` and the session (step 5), the first callers that need it |
| `cadence-sound::instrument::Zone` | A zone is made from a name and a graph and brought to its stored state by nine setters; its root can be placed only by moving it, which moves every sampler's root with it, so stored values have to be put back on each sampler afterwards | A zone made whole from its stored values, with moving the root an edit of a zone that exists | With `formats` (step 5), which reads a zone whole |
| `cadence-notation::choice::ChoiceEnum::parse` | The one way from text to a choice takes any spelling and alias | A strict reading by slug beside it, for a file | A file should hold slugs only. With `formats` (step 5); the reader under `baseline/` searches `ALL` by `slug()` |
| `cadence-model::song::Edit::Tempo` | The edit takes an `f32` and the tempo is an `f64` (`cadence_music::tempo::Bpm`) | One width | A parameter's value is an `f32` everywhere (see the row on values); the tempo's own type is wider for the arithmetic of time |
| `cadence-eval::window`, with no timeline | Where no timeline plays, the transport step is read as the song's: a launch is played in whatever section the arrangement has at that step, at that step's tempo, though nothing of the arrangement is heard | A passage with no timeline read in the song's own settings alone | It is the old rule. What a jam with no arrangement under it should read is the owner's to say |
| `cadence-eval::window`, a launch before it lands | A lane with a launch is silent until the launch's step; what is written for the lane does not play up to it | The lane playing what is written until the launch lands | The old rule. A launch waiting for its boundary is a later passage, so this shows only in a window compiled across a launch already made; for the owner |
| `cadence-eval::window`, past the end | The tempo and the sound hold at the song's last step, so a short curve that goes round stops with the song while launches play on | The song's settings still read on the running clock, with what is written over the song's length held at its end | One rule for the tempo and the sound now (see the declared changes). Telling a curve that goes round from one written over the song needs the model to say which a modulation is |
| `cadence-eval::sound`, a lane's glide | A lane glides between steps if the curve that moves it glides in any passage | A way of moving for each passage | A lane has one. Small |
| `cadence-eval::window::Passage` | A passage holds a whole `Parts` and a whole `LiveFlags`, of which the mixer and the racks' flags are read only in the first | A passage made of what it is read for: the song without its mixer, and the lanes heard | `Parts` and `LiveFlags` are the model's and the mixer's types; splitting them is decided with the session, which makes the passages |
| `cadence-eval::window`, an audition that cannot be read | An audition of a node that yields no notes, or is not in the song, sounds nothing and says nothing | An audition refused where it is asked for | The session's, when it is rebuilt: a window is compiled many times for one audition |
| `cadence-eval::window::waits` | Compares two mixers whole each time it is asked | The edit saying it touches the mixer | Asked once for an edit that would wait, not for each step. With the session, where the `Edit` is at hand |
| `cadence-eval`, `resounded` | That a change left every note as it was is the caller's to know; `Score::played_with` checks only that the racks are the same and every lock is still one the rack takes | The `Edit` saying what it touches, so that only an edit that cannot move a note can ask | With the session. The old answer was a comparison of two projects field by field (`sound_patch_compatible`) |
| `cadence-eval::played::Walk::written` | It always gives a degree. Whether a played note is written as a degree or as the fixed note it is was decided where it was called, by asking whether the rack is a kit (`crates/app/src/controller/editor/workspace/subject.rs:346-350` at `191bc75b`) | One owner for how a rack's notes are written, asked by recording and by the editor alike | With the session and the workspace, where notes are written from a keyboard |
| `cadence-eval::freeze` | A rhythm written out keeps only whether a step is hit: a hit a stage has pushed late in its step is written on the step, since a written rhythm has no offsets | A written rhythm with a place in its step for each hit, as notes have | It is the model's `Body::Rhythm`; widening it is a new capability. After the freeze |
| `cadence-eval::freeze` | A note written out does not carry what control stages held for it | Written notes that can hold a control, so a stage's effect can be written into them | Notes hold no controls of their own today; control stages are the only way. After the freeze |
| `cadence-eval::freeze` | A curve is read once a step, so what it did between steps (a curve read at twice its speed) is a straight line or a held value in the copy | Points wherever the source has them, on the grid the source is made on | A written curve has a point a step at most. With the audio material's finer grid, or after |
| `cadence-eval::stream` | The occurrences a stage yields for a step come in no stated order (a reversed step yields its later ones first). The one stage that needs an order, chance, sorts for itself, and written notes are kept in order by `Written::write` | One statement of the order, where a step's occurrences are made | Nothing compiled depends on it: a score is put in order when it is made, and all golden tables agree. With 4g's trace, which shows a step's notes |
| `cadence-eval::trail` | A reading does not say what it was for when it is not an input of the reading that asked: a curve that moves a stage's setting, or the harmony | The target it moves, beside the reading | The lens can find it in the model (what the curve moves). With the lens that shows it |
| `cadence-eval::playhead` | A stage that reads its main input at other steps as well (an arpeggio the steps of its chord, a swing and a ratchet the step before) reaches it at its own time only | Nothing: that is where its playhead is. The trail of its notes has the readings | Stated so that the two are not taken for one |
| `cadence-eval::trail`, `Walk::traced` | Forgets what the walk had read, so that everything a result came from is in its trail | A trail that could be kept from the first reading on | Costs reading again what was read; a trail is asked for one step at a time |
| `cadence-eval::song`, `Walk::over` | The song's layout is worked out again at each call (`Parts::lay`) | The walk keeping it, or being given it | One call reads every lane a view shows, so it is once a view; a walk is made for one reading of one project. With the lens, if it shows |
| `cadence-eval::song`, `Walk::sounding` | Reads back from a stretch by the longest gate a note may have (64 steps) on every lane, to find what is still held | Knowing the longest gate the song actually holds | 64 steps a lane; nothing depends on it yet. With the lens |
| `baseline/tools/scores_now/src/old_take.rs` | What is heard after each recorded change of a take (a launch takes its lane, a release gives it back, an edit makes the next song and lets go of launches whose lane or node is gone) is worked out in the comparison tool | The session's performance, which the tool then asks | The session is not rebuilt yet (step 5), and the two takes are the only golden data with launches, later passages and lane mutes, so they are compared now. The tool's fold goes when the session's exists |
| `cadence-eval::window::Run::windows` | Each later passage is compared with the window's first, mixer against mixer, unless both are readings of one song as it stands | The session saying which of its changes touched the mixer | One comparison for each recorded change that made a new song. With the session |
| `cadence-eval::window`, order within a step | The lanes of a step are read in their order, launched or not. The old compile read the launched lanes first | Nothing | The builder orders a step's events itself; noted because the order of reading changed |
| `cadence-playback::score::Builder::play` | The place of an event's lane in the order is found by searching the lane list for every event | Looked up once for each lane | Seen while writing the compile; small |
| `cadence-audio-codec::RATES`, `cadence_dsp::math::sanitize_sample_rate`, `crates/playback/src/device.rs:4-5` | Three ranges for a sample rate: a sample's file 4,000 to 384,000 Hz, the signal crate's own floor of 1,000, an audio device 8,000 to 384,000. `SampleFrames` takes any rate at all, so `encode` checks it | A `SampleRate` that is in range when made, with the device's a narrower type | The device's range is rebuilt with the engine and `audio-io`; a type across three crates is better drawn once those are in front of it |
| `cadence-audio-codec::stated`, a tuning with no key | A file that gives a tuning and no key holds it in `inst` alone, whole cents within fifty either way: +80 reads back +50, and 12.4 reads back 12 | Nothing in RIFF says more. The honest alternative is to refuse a tuning without a key | Kept: the pitch of a sample with no key is not known anyway |
| `cadence-audio-codec::stated`, the key a file reads back with | A sample stated as 60 and 50.5 cents sharp reads back as 61 and 49.5 flat: the same pitch, by the key it is nearest | Nothing | `smpl` gives a key and how far above it; the reading is the nearest key. Shown to the owner because a sampler's root shown in the editor can move by one after a save |
| `cadence-audio-codec::wav`, sixteen bits | A sample is written as the nearest of 32,767 steps to full scale and every decoder reads 32,768, so one written and read back is quieter by a part in 32,768. A WAV is written as 16-bit PCM whatever the sample was decoded from | 24-bit or float for what was not 16-bit to begin with | The factory samples and their renders are pinned to these bytes |
| `cadence-audio-codec::decode`, more than two channels | The first two channels of a file with more are taken as left and right | Refusing it, or mixing down | As found; no committed file has more |
| `cadence-audio-codec::decode`, a packet that does not decode | Passed over, and the sample is what the rest decodes to | Saying so to whoever asked | The codec returns a sample or a reason; a third thing to return is drawn with the store's load |
| `cadence-sound::sample::SUPPORTED_SAMPLE_EXTENSIONS` | The list of file extensions that are samples is in `sound`, because reading a note name out of a file name strips them | In the codec, which is what decides what can be read | `parse_filename_midi` would then need the codec, and the graph has the codec above `sound` |
| `cadence-sound::instrument` (`crop_bounds`, `visible_markers`, `kit_markers`, `marker`, `move_marker`, `apply_frame_controls`, `Instrument::from_slices`) | A sampler module is asked about its sample with the sample's length passed beside it as a bare `frames: usize` | The module asked with its `SampleData`, or holding its length | With `SamplerParams` and `SamplerModule` made private, before the engine |

| `cadence-sound::instrument::compile`: places in a compiled graph | Four kinds of place are each a bare `u8`: where a module runs, where it is among the graph's modules, where a cable is among the graph's cables, and where it is among the compiled ones | A type for each, so one cannot index the other's list | With the voice kernel at the engine step: it is the one reader, and what its inner loop wants of a place decides the type |
| `cadence-sound::instrument::compile`: `CompiledGraph` | It is 1,432 bytes held inline and is `Clone`, not `Copy`: a kit of sixteen zones compiles to about 23 KB in a score, and a voice clones one when struck | Nothing, unless a voice turns out to want less than the whole graph | The old voice copied every list of it by hand when struck. Recorded so the size is a choice |
| `crates/eval/src/driven.rs` (`scale`, `Walk::position`): a hand on a strip's gain that a modulation moves | The hand is taken as the scale itself (a hand at 0.8 is 0.8 of the fader), where a hand on a gain nothing moves is a place along the fader's dial. While it is held, neither `Gain::Heard` nor `Gain::Fader` reads back as 0.8, so a dial drawn from either does not sit under the hand. The old numbers, pinned by two tests | One measure for a hand on a gain, modulated or not | For the owner: it is how a ride of a modulated fader feels. Recorded with the standing questions |
| `cadence-engine::modular_voice`: `ZoneTriggerSpec::root` | A zone's root key as a bare `u8`. The note a voice starts on is a `MidiNote`, as the score gives it | `MidiNote` | `Zone::root_midi` is a bare `u8` in `sound`, as a sampler's root is; they change together, with the instrument's settings, after the Sound milestone |
| `cadence-engine::modular_voice`: `ModularVoice::graph` | A voice that has played nothing holds no graph, so every per-frame function begins by asking whether there is one | An idle voice and a sounding voice as two types | Looked at with the pool and kept. The pool's 256 voices are made once, before any note, so that starting a note asks the heap for nothing; a voice that has played nothing therefore exists, and `Option` says so. An empty graph in its place is one `sound` rightly cannot make, since every graph has an Out. `active` is not a second copy of it: a voice staged and not yet started has a graph and is not sounding |
| `cadence-engine::modular_voice::nodes` | The eleven kinds are listed three times: the `ModuleNode` enum, the macro that dispatches to whichever a slot holds, and the match that builds a node | One table that makes all three | Each is checked by the compiler against the others (a kind missing from any fails to build), and the three are forty lines |
| `cadence-engine::modular_voice`: `VOICE_CONTROL_RATE_HZ`, the tail constants, and `FILTER_CV_RATE_HZ` in the filter node | How often a voice does its slower work, and how long it waits on a tail, as constants of the engine | Named in `cadence_dsp::bounds` beside the other rates if anything else comes to need them | Nothing else reads them |
| `cadence-engine::modular_voice::nodes`: `ModuleNode::default`, `OutNode::default` (`nodes/mod.rs:253`, `nodes/out.rs:29-33`) | A place in a voice that holds no module holds an Out node made at 48 kHz, as filler that never runs | Places that hold nothing (`Option<ModuleNode>`, or a list with its length) | The per-frame loop reads places by index, and changing how it does wants the render comparison of the Sound milestone beside it |
| `cadence-engine::voices`: `Pool::new(sample_rate)` and `Now::sample_rate`; `ModularVoice::idle(sample_rate)` and `ZoneTriggerSpec::sample_rate` | The rate is said when the voices are made and again with every note | Voices made for a rate, which a note does not restate | Who holds the stream's rate is the audio kernel's, rebuilt at 5f; the pool takes it from there |
| `cadence-engine::voices`: `Now::bpm`, `Pool::follow(.., bpm)`, the kernel's `bpm: f64` | Tempo is a bare `f64` below the score, sanitised again by the kernel; `Bpm` stops at `Score::tempo` | `Bpm` as far as the voice | The transport that reads the tempo each step is rebuilt at 5f, and hands on what it reads |
| `cadence-engine::voices`: `Pool::rewritten` | Whoever replaces the sound must call it, and nothing makes them: a pool that is not told goes on following settings by the old places | The pool is handed a new sound through the one entry that also does this | The only thing that replaces a score is the audio kernel (5f); the entry is designed with it |
| `cadence-engine::voices`: `Pool::key_down`, `hit`, `audition` | A note played by hand or tried out starts from what is written, not from where a lane has its rack, and glides to the lane within four milliseconds once it follows. A note of the score starts where the lanes are | One rule for where a note starts | As found, and audible only as a four-millisecond glide. For the owner: whether a hand should start where the lanes are |
| `cadence-engine::voices`: `MOST_ZONES_A_NOTE_PLAYS` (was `MAX_MATCHED_ZONES`) | One note plays at most eight zones of an instrument; a ninth that answers is not played, without a word | A limit `sound` states and an instrument is checked against, or none | No committed instrument layers more than eight zones on a key. Decided with the instrument's limits after the Sound milestone |
| `cadence-engine::voices`: `VOICES`, `FADES`, the audition velocities and lengths; `scheduler::MOST_WAITING` | How many voices, fades and waiting notes there are, and how hard and how long something tried out is played, as constants of the engine | The audition's velocity and length are how the editor tries a sound, and belong with whoever asks | They are the old values. Who asks for an audition is rebuilt at 5f and in the session |
| `cadence-engine::voices`: `Pool::audition_sample` | The note a sample is tried out on is the caller's to give, though the zone it plays has its own root | The zone's root, read from the zone | The preview's zone is made by the session, which decides the note today; rebuilt with it |
| `cadence-sound::instrument::graph` (`graph.rs:403`) | A cable's amount is set only through the instrument (`InstrumentParam::Cable`); a holder of a `Graph` or a `Zone` can set a module's settings and not a cable's amount | `Graph::set_amount`, checked against the cable's specification like every other setter | Nothing but a test fixture holds a bare zone and wants it; added when something does |
| `cadence-sound::instrument::Graph` | A change to a graph's modules, cables or bypasses works the whole running order out again, with a handful of short-lived lists, where the old code compiled once when a score was made | Nothing, unless building an instrument of many modules one cable at a time is ever measured as slow: a builder that orders once at the end | Every change is made off the audio thread, a graph has at most 24 modules and 64 cables, and the built-in templates build through `Graph::new`, which orders once |
| `cadence-sound::instrument::Graph` | The compiled order sits in a `Box` beside the modules and cables, so a zone stays small to move while a voice still copies the order by value | An order small enough to hold inline: it is some 1.5 kilobytes because every list in it is sized for the largest graph | Shrinking it changes the type every voice copies; it goes with the kernel's `Option<CompiledGraph>` |
| `cadence-sound::instrument`: `RackParam`, `Common` | The family of an instrument's own five parameters is still called `RackParam`, and its wire names say `rack`, though the five belong to the instrument and a rack's strip has its own gain and pan | A name that says whose they are, changed with the wire names in one place | The name is in every address, table and golden line; it changes when processors and modulators are unified, which decides whether an instrument keeps a gain and a pan of its own at all |
| `cadence-sound::instrument`: `Playing` | A zone's root is a bare `u8` held no higher than the top key by its setter | `MidiNote` | With the sampler's root, as the row on `ZoneTriggerSpec::root` says |
| `cadence-engine::modular_voice`: `ZoneTriggerSpec::common`, `aim`, `follow_zone` | The kernel is handed all of an instrument's `Common` and reads only its tuning | `sound` gives the tuning as a value of its own, so the kernel cannot read a level or a filter that is the shaping's | It goes with the instrument's own settings, which change shape when processors and modulators are unified after the Sound milestone |
| `cadence-engine::voices`: `Pool::render` (`Samples::preview`) | The sample being tried out is handed to each render by the caller, so that no voice reads one that was replaced is the caller's to keep | The pool holds what the preview plays, and replacing it stops the voices that read it | Who gives up a replaced sample away from the audio thread is the audio kernel's (5f); decided there |
| `cadence-engine::voices`: `Pool::audition`, `Pool::key_down` | Something tried out picks its layer by how hard it was struck and is then played at 0.85 of that; a key held by hand is scaled to 0.90 first, and its layer chosen by the scaled figure | One order for both | As found on both sides, and it decides which layer of a kit a key reaches. For the owner's ear |

## Smells and follow-ups reported

Every smell or follow-up named in a report, one row each, so none lives only in a conversation. A row is added in the same commit as the work it was seen in, and its status changes when the thing is fixed or decided. Locations are as they were when reported; code in `crates/app`, `crates/gui` and the reference commit has not moved since.

| Reported | Where | What | Status |
|---|---|---|---|
| 12-13 | `crates/app/src/controller/dispatch/app.rs:587-611` | `view`, `live` and `hardware` promise they cannot change the document, and each dispatches through `&mut App` | Open. Goes with the relay, when the session and workspace are rebuilt |
| 12-13 | `crates/app/src/lib.rs:67`, `crates/app/src/controller/dispatch/mod.rs:2` | Flat re-exports and glob imports erase the module paths that carry ownership | Open. Same step |
| 12-13 | `cadence-app`: `Document` (16 files), `OverlayStack` (13 files) | The largest shared-private scopes | Open. Same step |
| 12-13 | `ARCHITECTURE.md:179`, `REFACTOR.md:11` | Cite `src/host/protocol/wire.rs`, which is now a directory | Open. The documents are rewritten against the built structure (see "Documents") |
| 12-13 | `cadence-app`, about 581 `_ =>` arms | Catch-all arms where the rule is exhaustive matches | Open. Audited as each owner is rebuilt; the rebuilt crates have none over their own enums |
| 12-13 | `src/main.rs:250-252` | `cadence ctl action --help` describes a type that no longer exists | Open. Host step |
| 12-13 | `crates/app/src/controller/dispatch/score/globals.rs:110-112`, `crates/app/src/controller/editor/song_props.rs:378` | Tempo is written two ways: an edit from the wire and MIDI, a parameter from Song Properties | Open. Model part (f): one way to set what is a parameter |
| 12-13 | `crates/formats/src/dto/take.rs:161` | Each recorded change in a take stores its status wording | Open. Formats step; wording is the workspace's |
| 12-13 | `crates/app/src/controller/dispatch/playback/document.rs:721-735` | A gesture is recognised by matching a key against the undo head | Open. Decided (a gesture is one transaction); built with the session |
| 12-14 | `crates/app/src/controller/dispatch/app.rs:3166-3191` | `with_authored_song` suspends and restores a preview by hand | Open. Decided (provisional changes are layers); built with the session |
| 12-14 | `crates/core/src/take.rs:62-69` at the reference commit | A take has no entry for a provisional change, so a drag is recorded as separate edits | Open. Listed under "Still open"; decided with the take's rebuild |
| 12-14 | `crates/gui/src/decks/mixer.rs:946`, `:1435`; `crates/gui/src/decks/pattern.rs:228`, `:2544` | Rectangles, proportions and insets as raw numbers | Open. Lens conversion to the layout engine |
| 12-14 | `crates/model/src/material/types.rs:113,121` and `validate.rs:598` at `63c48647` | `with_name` trimmed and `named` did not; a blank node name was an error in one place and dropped in two | Fixed in `19a70f9f`: a node's name is a `NodeName` or nothing |
| 12-14 | `crates/playback/src/capture.rs:23`, `crates/playback/src/device.rs:37,66,102,171` | Hand-written `from_u8` decoders | Open. With the engine and the audio side (step 5); the files are on disk, undeclared |
| 12-14 | `crates/playback/src/device.rs:110,180`, `crates/playback/src/capture.rs:32` | User-facing wording in the contract crate | Open. With the engine and the audio side (step 5); row under "Kept as found" |
| 12-14 | `crates/sound/src/rack/params.rs:1242-1280`, `crates/sound/src/mixer/effect_params.rs:271-330` at `dc1e073b` | Nudge steps chosen by matching on parameter names | Fixed in `89771e02`: a step is part of each parameter's specification |
| 12-14 | `crates/eval/src/evaluate.rs:58-93` | Four free functions that only forward to `Evaluator` methods | Fixed 12-14: the file is deleted; `Walk::notes`, `hits` and `curve` are the readings |
| 12-14 | `crates/eval/src/compile.rs:1115` | One unit clamp falls back to 1.0 where every other falls back to 0.0 | Judged 12-14, file deleted: the value was a strip's gain scale, and all of the fader is what a scale is when nothing holds it. `Walk::gain_scale` says so once. A curve's points are finite by construction, so there is nothing to fall back from |
| 12-14 | `crates/model/src/material/validate.rs:270-539` at `63c48647` | `signature_in` typed the graph with one arm per transform | Fixed in `19a70f9f`: one table and one walk |
| 12-14 | `crates/model/src/material/types.rs` (`impl Project`, rack and device lookups) | Ten rack and device lookups on `Project` that belong to the mixer | Fixed with `Project` (2026-12-14): the mixer answers them |
| 12-14 | `crates/playback/src/score.rs:235-239`, `:496` | The compiled score holds master, racks and ducks loose and rebuilds a list to validate them | Fixed: `Sound` holds a `Mixer`, and nothing is checked after the fact |
| 12-14 | `crates/model/src/params.rs` (`from_voice`, `as_voice`), `params/project.rs:122`, `material/mutate.rs` (`unreachable!`) | Four voice kinds flattened into `ParamRef`, with conversions and unreachable arms to undo it | Fixed (2026-12-14): `Address` holds each owner's own parameter name; `params.rs` and `params/project.rs` are deleted. The arms in `mutate.rs` go with `Edit` at part (f) |
| 12-14 | `crates/app/src/controls.rs:51-131` | `DuckField`: a parameter family with its own format, parse and nudge | Open. Waits on whether a duck's depth and recovery get an address (the owner's) |
| 12-14 | `crates/audio-codec/src/sampler.rs:198-237` | The fine-tune range as a literal in five places | Fixed 12-14: `FineTune` |
| 12-14 | `crates/model/src/material/transform.rs`, `crates/model/src/measures.rs` | One measure under two names: the transform is Velocity, the lane's setting is Dynamics | Kept. One specification now (`measures::DYNAMICS`); the two labels are what the editor shows, so renaming either is the owner's |
| 12-14 | `crates/model/src/material/validate.rs:279` | Every project-wide check in one function, local and cross-owner together | Fixed with `Project` (2026-12-14): each owner checks itself and `Project::broken` checks what crosses them. What waits for addresses is still in that file |
| 12-14 | `crates/model/src/material/sheets.rs:103`, `:180` | `BlockKind` and `PlayedKind`: two more shapes of an item | Fixed 2026-12-14 (`806337ef`): a `Laid` is the item where it is written, asked for what it needs; row under "Implemented more than once" |
| 12-14 | `crates/model/src/material/mutate.rs:825` | Putting a placement removed its identity from the song's lanes only | Settled in `d7bad197`: an identity on two sheets is refused when a draft finishes, and moving an item is a removal and a put in one draft |
| 12-14 | `crates/model/src/material/types.rs:37-38` | The project holds a root and a scale loose beside `Key` | Fixed with `Project` (2026-12-14): `Song::key` |
| 12-14 | `crates/music/src/pitch.rs:8`, `:121` | The music functions take a root and a scale as a loose pair | Fixed: `Key` owns them (`note`, `spell`, `transposed`, `stepped`, `spelling`) |
| 12-14 | `crates/music/src/time.rs:163`, `crates/music/src/event.rs:681` | A time signature and a note's pitch are checked after they are made | Fixed: `TimeSignature::new` is the only way to make one and `Pitch` holds a checked `Degree` or `MidiNote`; `validate` and `validate_note_event` are deleted |
| 12-14 | `crates/sound/src/mixer/automation.rs:98` (as it was) | `ValueMode` is defined with the mixer's automation and used by the model's curves | Fixed 2026-12-14: `cadence_music::curve::ValueMode` |
| 12-14 | `crates/sound/src/mixer/structure.rs:80` and the operations after it (as it was) | The mixer's operations refuse with `anyhow` sentences | Fixed 2026-12-14: `mixer::Refused`, and `cadence-sound` no longer depends on `anyhow` |
| 12-14 | `crates/model/src/material/validate.rs:285` | That a sampler's path is not absolute is checked by the project, after the path is stored | Open. A path type in `cadence-sound` that cannot be absolute |
| 12-14 | `crates/model/src/material/validate.rs:247`, `:263`, `:271` | Checking and pruning live flags against a project, and the saved version number, live in the model | Open. The session's and the formats step's |
| 12-14 | `crates/model/src/material/form.rs:92` | `key_at` answers a root and a scale as a loose pair | Fixed 2026-12-14 (`806337ef`): `Scope::key` answers a `Key` |
| 12-14 | `crates/model/src/groove_bank.rs:21` | `GrooveBankRef::new` checks a path by hand and refuses with `anyhow` | Open. Row under "Kept as found" |
| 12-14 | `crates/model/src/material/mutate.rs:94` and fourteen more call sites | Each removal wrote its own predicate for which addresses died with it | Owner fixed (2026-12-14, `Draft::forget_what_is_gone`). The call sites go with `Edit` at part (f) |
| 12-14 | `crates/model/src/project.rs:105`, `:140`, `:146`, `:164` | A `SheetRef` names what holds pins and stand-ins, and can name the song, which holds neither | Fixed 2026-12-14: `SettingsRef` |
| 12-14 | `crates/model/src/material/form.rs:156` | `section_value_at` reads a pin for a song step against the old address and project types | Fixed 2026-12-14 (`806337ef`): `Scope::pinned` |
| 12-14 | `crates/workspace/src/address_words.rs:1` | What an address is called on screen was computed by the model's address and project | Open. Moved as text; the workspace step |
| 12-14 | `crates/session/src/address_class.rs:1` | A macro's dispatch class was looked up from its bindings by the project | Open. Moved as text; the session and evaluator steps |
| 12-14 | `crates/sound/src/mixer/duck.rs:31`, `crates/sound/src/instrument/params.rs:132`, `:380`; `crates/sound/src/instrument/params.rs:371`, `:387`; `crates/sound/src/instrument/modules.rs:1361`, `crates/sound/src/instrument/params.rs:408` | The same nudge step written out per parameter (milliseconds by 5 and 50 three times; two others twice each) beside the named steps in `crates/sound/src/steps.rs` | Open. Name each where a second parameter uses it; small, with the next change to `sound` |
| 12-14 | `crates/sound/src/mixer/routing.rs:87` and `crates/sound/src/mixer/racks.rs` (`contains` against `drivable`) | A send that was never raised is there to set and not there to move, so "is it there" has two answers for one address | Open. Follows from a send existing only once raised; for the one vocabulary of sends after the Sound milestone |
| 12-14 | `crates/sound/src/instrument/types.rs` (was `:1247-1341`) | A zone's key range was set six ways and its velocity range four, some clamping and some refusing | Fixed 2026-12-14: `instrument/range.rs` |
| 12-14 | `crates/sound/src/instrument/types.rs:895`, `:921`, `:947`, `:1791`, `:1799`, `:498`, `:521` (as it was) | Closures and a spec round trip hand out the inside of a module, a zone and a patch | Fixed 2026-12-14: `Instrument::change_zone`, `Zone::graph_mut`, `Graph::set_settings` |
| 12-14 | `crates/sound/src/instrument/types.rs` (`store` for `ZoneParam::RootMidi`) | Setting one parameter moves every sampler's root in the zone | Not a fault, read again 2026-12-14: that is what the Root parameter means, and the engine applies the same rule to a sounding voice. It is now one named operation, `move_root`. The setter that wrote a root without moving the samplers is gone; every caller of it was building a zone around one sample. What is left is the engine's second copy of the arithmetic (row under "Implemented more than once") and undoing it ("Undoing a change that moved a neighbour" under "Still open") |
| 12-14 | `crates/engine/src/audio/runtime.rs:612`, `crates/app/src/controller/dispatch/bounce.rs:813`, `:836`, `src/host/kit_render.rs:530`, `:634` | A zone around one sample is made by building a blank one and then writing its keys, its root and the sampler's root separately, discarding the refusal in one place (`let _ =`) | Open. Each is rebuilt on `Zone::sample_pad` or `Zone::from_sample` when its crate is |
| 12-14 | `crates/sound/src/instrument/samples.rs`, `zone.rs` (`Zone::sample_pad`) | Keys past the top key are brought back to it (`KeyRange::nearest`) | Read again 2026-12-14: slices and unpitched samples make at most 32 pads from C2, so they cannot reach the top key. `Zone::sample_pad` still brings back a key its caller gives past the top, and says so. Open with the `Key` type under "Kept as found" |
| 12-14 | `crates/sound/src/mixer/rack.rs:179-183` (as it was) | The mixer validates each instrument again on every structural change | Fixed 2026-12-14: an instrument is whole by construction (f1) and nothing in the mixer checks it (f2) |
| 12-14 | `crates/sound/src/mixer/tests.rs` (57 places, as it was) | Tests assert that a change is refused without saying why | Fixed 2026-12-14: every refusal is asserted as the value it is, in the mixer's tests and the groove bank's. The check of compiled automation, now text in `crates/playback/src/automation.rs`, still has five such assertions until it is typed |
| 12-14 | `crates/workspace/src/zone_words.rs` (text; was `instrument/types.rs:1128`, `:1943-2013`) | Reading a zone or a module from typed text (`m3`, `z1`, a name, a prefix, a 1-based position) was a method of the instrument | Moved 2026-12-14. Which module a word names is `control::module_named`, which a note's control needs; the zone lookups wait as text for the workspace, on the one matching in `control` |
| 12-14 | `crates/sound/src/instrument/samples.rs`; `src/host/kit_fold.rs`, `src/host/drum_names.rs` (text) | Building zones from sample metadata and folding a mix for a baked kit sat on the zone and the patch | Judged 2026-12-14. Zones from samples stay in `sound`, in their own file: they decide roots, key ranges and velocity ranges, which is what an instrument of samples is, and read no file. Folding a channel's mix into a zone and reading a drum voice's key from its channel's name are kit rendering's and wait there as text; the keys themselves are `instrument::drum_keys` |
| 12-14 | `crates/sound/src/instrument/zone.rs:27-28` against `crates/sound/src/mixer/flags.rs` | A zone's mute and solo are authored fields; a rack's are live flags | Open. For the owner |
| 12-13, by the previous agent | `crates/app/src/controller/dispatch/rack.rs:647-653`, `crates/app/src/controller/editor/rack.rs:2709-2716` | Re-patching a cable clones a zone's modules and cables and replaces the whole graph | The operations exist since 2026-12-14 (`Graph::add_cable`, `remove_cable`, and a cable's amount by its address); `replace_graph` is gone. Open for the two callers, at the workspace step |
| 12-14 | `crates/app/src/controller/dispatch/rack.rs:104-106` | The rule for where a sample's pitch comes from is written out again where a file is loaded | Open. `Sample::pitch` is the rule; goes when the caller is rebuilt |
| 12-14 | `crates/sound/src/instrument/mod.rs:262` (`next_zone_id`) against `crates/session/src/zone_ids.rs` (text) | `next_zone_id` gives an identity past every zone that is there, so the identity of a last zone that was removed is given again. The document kept a cursor per rack that never gave one twice, so that an undone removal could not meet a new zone under its identity | Open. Session step: whether an identity may be given again is the document's to say, with its history |
| 12-14 | `crates/engine/src/audio/voice_pool.rs:224` | The engine sets a glide through `set_glide_ms_clamped`, which `sound` no longer has | Open. Engine step: a driven glide is a position on the parameter's dial (`Zone::set_position`) |
| 12-14 | `crates/sound/src/control.rs:556` (`module_named`) | A module is named four ways tried in order (its number, its name, its kind when it is the only one, the start of its name), so a module called `3` or `filter` can be hidden by another | Open. To settle with the workspace's command words; a note's control reads the same way |
| 12-14 | `crates/app/src/controller/dispatch/bounce.rs:786-793` | A recorded take was loaded into a zone with the zone's root as its pitch, without reading its name, while a chosen file's name was read | Declared change 2026-12-14: one rule, `Sample::pitch`, for every sample. See the instrument under "Interfaces for review" |
| 12-13, by the previous agent | `crates/app/src/view/instrument/patchbay.rs:49` | A "No zones" placeholder for a state a patch can no longer be in | Open. Workspace step |
| 12-13, by the previous agent | `crates/app/src/controller/dispatch/mixer.rs:377-381`, `:525-529` | Modulator and link limits checked in the app as well as by the edit | Owner fixed in `63c48647` (one statement in `crates/sound/src/mixer/mod.rs:47-48`, checked by the strip); the app's copies go with the app |
| 12-13, by the previous agent | `crates/core/src/score.rs:131`, `crates/engine/src/audio/scheduler.rs:329`, `crates/engine/src/audio/engine.rs:1062` at the reference commit | `ScoreEvent` has public unchecked `offset` and `gate`, so the engine guards against them | Open. Playback and engine steps |
| 12-13, by the previous agent | `crates/app/src/controller/editor/editing.rs:104-111`, `crates/app/src/view/arrange.rs:1052`, `crates/app/src/view/orbit.rs:126` | `VoiceProperties` and `SoundingNote.offset` are raw numbers clamped where they are shown | Open. Workspace step |
| 12-13, by the previous agent | `tests/audio_invariants.rs:437` | A Unix-only path used to test that an absolute path is refused | Open. Tests are rebuilt last |
| 12-13, by the previous agent | `tools/audition/score.rs:96-111`, `examples/{demo,glass-cathedral,iron-circuit}/build.rs` | Note builders duplicated across the example builders | Open. Examples step |
| 12-14 | `crates/sound/src/mixer/structure.rs` (`move_effect`, as I first rebuilt it) | Moving an effect to another place in its own chain ended the links that moved its parameters, because taking it out always pruned. The code before the rebuild pruned only when the effect left its rack | Fixed 2026-12-14: `Strip::move_effect` moves it in place; `Mixer::move_effect` takes it out only when it goes to another strip. A fault of the rebuild, found by reading it against the old arm |
| 12-14 | `crates/sound/src/mixer/strip.rs` (`take_effect`, `take_modulator`, as I first rebuilt them) | Taking an effect or a modulator off a strip left links to it standing until a separate sweep was called, so a strip was not whole between the two calls | Fixed 2026-12-14: each removal ends the links that touched what it removed; the sweep (`prune_links`) is gone |
| 12-14 | `crates/model/src/project.rs` (`Draft::mixer`, `Draft::nodes`, `Draft::arrangement` as public fields) | A project draft's parts are public, so a caller can change a part without the draft's own operation that crosses parts (removing a lane also tells the mixer; removing a node also ends what followed it) | Fixed 2026-12-14: the draft's fields are private and `Draft::apply` is its only way to change |
| 12-14 | `crates/playback/src/score.rs:9-11`, `:418-477`, `crates/playback/src/mixer_state.rs:4` | The compiled score reads automation types from `cadence_sound::mixer`, where they no longer are, and names targets by the old roles | Fixed: `MixerTarget` and `Moving` in `cadence-playback`; `mixer_state.rs` and `automation.rs` are deleted |
| 12-14 | `crates/app/src/controller/editor/radial/builders.rs`, `crates/app/src/view/graph.rs`, `crates/app/src/view/mixer.rs`, `crates/app/src/view/instrument/mod.rs`, `crates/app/src/drafts/workflow/choices/modulation.rs` | An effect's badge and a modulator's default name are asked of `sound`'s types | Open. Workspace step: the words are text in `crates/workspace/src/mixer_words.rs` |
| 12-14 | `crates/sound/src/mixer/modulation.rs` (as it was) | A modulator's kind was named three ways (`ModKindTag::label` "Envelope", `ModKind::label` and `ModKindTag::default_name` "Env"), and `ModKind::tag` gave a module's kind while `kind_tag` gave its own | Fixed in `sound` 2026-12-14: `ModKind::tag` gives its own kind, `ModKind::label` and `to_module_kind` are gone (no callers), `default_name` is workspace text. `kind_tag` is called by four files in the app and the GUI, which take `tag` when rebuilt |
| 12-14 | `crates/model/src/material/mutate.rs:1171-1179` (old, undeclared) | Removing a macro that a modulation drove was refused with "remove the modulation first", where every other removal took its drivers with it | Fixed 2026-12-14 as a declared change: the modulation stops with the macro |
| 12-14 | `crates/model/src/material/mutate.rs:604` (old, undeclared) | `UpdateRackVoice` and `ReplaceRackVoice` were two edits with one arm | Gone with the old `Edit`; the instrument's vocabulary has one |
| 12-14 | `crates/model/src/material/mutate.rs:251`, `crates/model/src/material/types.rs:24` | `MAX_TRANSACTION_EDITS` (16,384) is checked inside the model, where the count of edits is whatever a caller in the same process built | Open. It is a bound on what arrives from outside; belongs to the wire and the formats |
| 12-14 | `crates/app/src/controller/dispatch/playback/document/persistence.rs:412`, `crates/store/src/assets/bundle.rs:112` | Which groove bank a song uses is written onto a copy of the project at save and at bundling, not by an edit, so the project in memory never says | Open. `song::Edit::GrooveBank` exists; the session writes it when a bank is chosen (session step) |
| 12-14 | `crates/sound/src/control.rs:39`, `:76` | `short_label` on the control address types: wording in `sound` | Open. Workspace step, with the other words |
| 12-14 | `crates/sound/src/mixer/effects.rs:123` | A filter's `env_node_id` is a public field of plain settings, so the node a filter follows is changed by replacing all its settings | Open. Goes with the unification of processors, where following a node becomes a modulation like any other |
| 12-14 | `crates/music/src/time.rs:2`, `crates/music/src/tempo.rs:9`, `crates/music/src/event.rs:3` | `cadence-music` refuses with `anyhow` sentences (`TimeSignature::new`, `Tempo`, `NoteEvent`), the last crate beneath the model that does | Fixed: `NotAMeter`, `NotADuration`, `NotAScale` and `Option`-returning constructors; `anyhow` is out of the crate's manifest |
| 12-14 | `crates/eval/src/tests.rs:6598`, `crates/formats/src/rbs/tests.rs:1505-1517` | Tests of the curve reader live two crates above the function they test | Open. `cadence-music` has the function and two tests; the cases move down as each crate is rebuilt |
| 12-14 | `crates/model/src/material/sheets.rs:268-300` (old, deleted), 83 call sites of `.block(` in `crates/app/src` | The app asked the model for one item as a `Block` in song steps, changed the copy, and handed it back through `put_block` to be converted again | Open on the app's side. `Contents::laid` gives the item where it lies; `Laid::placing` and the item's edits change it. The call sites go with the Arrange lens |
| 12-14 | `crates/model/src/material/sheets.rs:351-409` (old, deleted) | `put_block`, `put_block_clock` and `put_silence` each cloned a whole section or instance, changed one item in the copy and put the copy | Fixed 2026-12-14: an item is changed by `arrangement::Edit::Item` |
| 12-14 | `crates/eval/src/evaluator.rs:156-190` | The tempo at a step is decided in the evaluator by a ladder that names the section's address, then the instance's and section's written values, then the song's address | Fixed 12-14: `conductor::levels` gives the instance and its section, nearest first, and `Walk::tempo` and the conductor's feel read each level's address then its written value. The order changed; see the declared changes |
| 12-14 | `crates/eval/src/compile.rs:833-836` | The compiler skips a control stage whose name is no control of the rack, without a word, and relies on a separate check being run. That check ran only for `--check` (`src/main.rs:870`) and in two example builders | Fixed in the compile 12-14: `Parts::note_controls` is the one reading of what a stage locks and which stages are at fault, and the walk holds a note's controls by the same rule (`controls::hold`), with the rack's own resolver. A stage at fault locks nothing. Showing the faults is the session's, open until it is rebuilt |
| 12-14 | `crates/model/src/material/graph.rs` (old, deleted): `value_mode`, `value_mode_depth` | Whether a curve ramps once stages have moved it was answered apart from evaluating it, and an alternation or a sequence was called ramped if any part of it ramped | Open. Step 4: a fact of the one walk, per stretch |
| 12-14 | `crates/app/src/controller/dispatch/material.rs:218` | `fork_groove` calls a method the model no longer has; guide page 4 promises that Fork copies the highlighted groove into editable material | Open. Session step; `material::groove::written` is the model's half |
| 12-14 | `crates/app/src/controller/dispatch/playback/owner.rs:621` | An undo or a redo is turned back into edits by comparing two whole projects, so that a take can record it | Open. Session step; `diff_project_edits` is not carried into the model |
| 12-14 | `crates/app/src/param_ops.rs:243-252` | Whether a parameter is under something's control is put together in the app from three owners: the project's drivers, the performance's live values, and per-note controls | Open. Session step: `Parts::drivers`, `NoteControls::locked` and the live values behind one question |
| 12-14 | 522 mentions of `Project::demo()` (app 348, gui 54, `tests/` 38, eval 26, host 26, session 11, formats 10, engine 4, sound 3, store 1, workspace 1) | The built-in song is the fixture of most tests above the model, so its content cannot be tuned without breaking tests that are about something else | Open. Each crate's tests state what they need when the crate is rebuilt; the model's own do |
| 12-14 | `baseline/reference/scores/` | The built-in song was pinned by no golden score, though it is what every session without a file opens with | Fixed 2026-12-14: `built-in-sketch.tsv.gz` |
| 12-14 | `crates/sound/src/control.rs:6-7` (as it was) | A constant declared above the file's imports | Fixed 2026-12-14 |
| 12-14 | `crates/sound/src/control.rs` (`RackPathResolver::any`, `automatable`, as I rebuilt it) | The resolver of a control's name is public with two constructors, so a caller chooses whether a name may stand for any control or only for one that moves while a voice sounds. `resolve_control_for_rack`, which made that choice for a control stage, was gone, and `any` has no caller in what builds | Partly fixed 2026-12-14: `Instrument::note_control` is the question a control stage asks. Open: the resolver goes private behind the instrument's named questions when the workspace's typed paths are rebuilt |
| 12-14 | `crates/app/src/controls.rs:918-945`, `rack_control_stages` | The Sound Rack lens finds the control stages aimed at a rack and decides their faults itself (unresolved, ambiguous, the same name twice), a third reading beside the compiler's and the check's | Open. Workspace step: it shows `NoteControls` |
| 12-14 | `crates/eval/src/compile.rs:756` (`ScoreBuilder`), `crates/playback/src/score.rs` (as it was) | The score's builder lived in the evaluator and wrote the score's public fields; the score checked itself afterwards | Fixed: `cadence_playback::score::Builder` |
| 12-14 | `crates/eval/src/compile.rs:867` (`lane_id: (origin.lane != 0).then_some(..)`) | A lane identity of 0 meant no lane | Fixed in the contract: `Option<LaneId>`, and the compile gives the lane it read (12-14) |
| 12-14 | `crates/eval/src/live.rs:670`, `:736` | Whether an edit needs a new score, new sound only, or lands on a boundary is found by comparing two whole projects field by field (`timeline_compatible`, `sound_patch_compatible`) | Half fixed 12-14: what lands on a boundary is `window::waits`, two comparisons that follow from what a window has one of. Whether a change needs only a new sound is still open: an `Edit` says what it touches; with `session` |
| 12-14 | `crates/engine/src/audio/scheduler.rs:83-100` (`remap_tracks`) | The scheduler copies an event and its locks into a queue and re-places the event by rack identity when a score is published | Open. Engine step; row under "Kept as found" for `Slot` |
| 12-14 | `crates/engine/src/audio/render.rs:99-104` | Rendering works out a default length from the score's bar count and meter | Open. Engine step: the score has neither now, and the caller knows the song |
| 12-14 | `crates/playback/src/samples.rs:6-30` | A sample bank is a `Vec` alias with free `sort_sample_bank` and `lookup_sample_in_bank` functions and a debug assertion that it is sorted | Open. Engine step: a type that is sorted by construction |
| 12-14 | `crates/playback/src/midi.rs:35-55` | `MidiMessage` holds channels, notes and controller values as bare `u8` though `parse` has checked each | Open. Engine step; `MidiNote` exists for the note |
| 12-14 | `crates/eval/src/evaluator.rs:540-561` | The step before is given a place whose harmony is worked out from the stage's input alone, so under a stage that follows a curve the notes a swing or a ratchet carries are moved by the song's harmony too | Fixed 12-14: a chain's seat says once whether it takes the harmony |
| 12-14 | `crates/eval/src/evaluator.rs:559` | A node read for itself has a step before it at every time above zero and none at zero or below | Changed 12-14: it has one at every step. Declared; for the owner to confirm |
| 12-14 | `crates/eval/src/events.rs:28-48` (file deleted) | A note carried over a change of key is rewritten as a fixed note so that it is not read in the new key, which also stops the stages above from moving it | Fixed 12-14: a note carries the key it was written in |
| 12-14 | `crates/eval/src/evaluator.rs:1736-1751` | A reversal is written once for flags and once for offsets | Fixed 12-14: `clock::Mirror` |
| 12-14 | `crates/eval/src/evaluator.rs:193-214` | `feel_for` only forwards to `feel_for_placement` | Fixed 12-14: deleted with the file; one private `feel` in `played` |
| 12-14 | `crates/eval/src/compile.rs:48` | `compile_filter_node` matches a node's body to find a stretch of twice or half and reads its input at another resolution | Fixed 12-14: `Walk::pattern` reads hits through the walk, which stretches them, and takes a curve's steps to the bar from `Walk::rate`. No body is matched |
| 12-14 | `crates/eval/src/compile.rs:1279`, `:1466` | Writing what moves over the steps and applying a macro at rest each match every kind of address, most arms empty | Fixed 12-14: `sound::Part` is made from a target once, and both passes match its three kinds with no empty arm |
| 12-14 | `crates/core/src/material/eval.rs:2754`, `:2802` at `191bc75b` (the copy in `crates/eval` is deleted) | `extract_rhythm` and `extract_contour` each have one branch for a written node and one for a derived node | Open. 4g: both are a reading of the walk over one pass |
| 12-14 | `crates/eval/src/playhead/clocks.rs:119` | The playhead walks the graph itself, with its own arm for each of the five stages that change time | Open. 4g: it reads `clock` |
| 12-14 | `crates/core/src/material/live.rs:644` at `191bc75b` | A live window gives each of its steps the song of the segment it falls in, so the sound of one window is read from more than one version of a song | Not a fault, decided 12-14: a segment is a change waiting for a boundary. It is `window::Passage`, each with its own walk, all read through one mixer |
| 12-14 | `crates/core/src/material/compile.rs` at `191bc75b` (`write_sound_automation_into`; the copy in `crates/eval` is deleted) | One function of over three hundred lines decided what moves, set what does not, and wrote every kind of lane, taking a project, a step and live values for each slot | Fixed 12-14 for the song: `Walk::moves`, `sound::Part` and `Walk::sound` |
| 12-14 | `crates/core/src/material/compile.rs:666` at `191bc75b` (`patch_score_sound`) | Giving a score a new sound refused a live window with an error at run time | Fixed 12-14: `Walk::resounded` and `Window::resounded` |
| 12-14 | `crates/model/src/project.rs` (as it was: `Project::steps`, `bar_map`, `lay`) | How long the song is and what shows where could be asked only of a whole `Project`, so a reader holding its parts could not ask | Fixed 12-14: they are `Parts`' |
| 12-14 | `crates/eval/src/song.rs` (as I first wrote it) | The compile skipped a lane whose rack plays no notes, a state `Project::broken` already refuses (`Refused::Unplayable`) | Fixed 12-14 before commit: the check is the model's alone, and the score's builder refuses if it is ever broken |
| 12-14 | `crates/core/src/material/live.rs:23`, `:405-418` at `191bc75b` | To audition in a song with no rack that plays notes, the compile cloned the whole project and pushed a made-up rack with a reserved identity (`u64::MAX - 1`) onto it | Not rebuilt in the evaluator. A provisional layer over the song, with the session |
| 12-14 | `crates/core/src/material/live.rs:476-483`, `:647-651` at `191bc75b` | Past the end of a song that carries on, the tempo was read at the step the song would have reached and the sound at the song's last step | Fixed 12-14: both hold at the last step (`Segment::song_step_held`); declared |
| 12-14 | `crates/session/src/performance.rs:588-611` | Each compile of a live window clones everything the performance holds, the project included, once for each change waiting for a boundary | Open. With the session: a passage borrows a song, and a waiting change is an edit over the one before |
| 12-14 | `crates/app/src/live_session/changes.rs:381-382` | Which lanes are muted is held by the document and by the performance, and compared to bring them together | Open. With the session: a window reads the lanes heard of each passage and the racks heard of the first |
| 12-14 | `crates/eval/src/played.rs` (as I wrote it for the song) | What a lane sounds was written for an item alone, with the clock, the place and the voice read from the item inside the function, so a launch could not ask it | Fixed 12-14: one `Reading`, made from an item or from a launch |
| 12-14 | `crates/eval/src/played.rs` (as I first wrote it for the window) | To resolve a launched node's control stages I took the lookup out of the model's listing and left the walk with its own copy of which stages hold | Fixed 12-14 before commit: `controls::hold` is asked by both |
| 12-14 | `crates/model/src/project.rs:620` (`Draft::finish`) | Drops nodes and lets go of what moved them without saying which | Open. Listed under "Kept as found, could be better"; with `formats` and the session |
| 12-14 | `crates/sound/src/instrument/zone.rs:185` (`Zone::move_root`) | The only way to place a stored zone's root moves its samplers' roots too | Open. Listed under "Kept as found, could be better"; with `formats` |
| 12-14 | `crates/sound/src/mixer/racks.rs:471` | The comment said raising a send makes it; setting it to nothing makes it too, and `examples/fivefold-live` relies on that (a send at 0.0 that a modulation moves) | Fixed 12-14: the comment says so. The behaviour is kept: a send is there once it has been set |
| 12-14 | `presets/filter_grooves.json` | Each groove's name begins with its slot's number ("00 Quarter Pump"), and a groove holds its slot beside its name | Open. With `formats` (step 5): the name is stored without the number, or the number is not shown twice |
| 12-14 | `baseline/scores_diff.py` (as it was) | A golden window or table nothing was written for was passed over without a word, so a comparison could look whole when it was not | Fixed 12-14: each is named as not compared |
| 12-14 | `crates/core/src/take.rs:1009-1058` at `191bc75b` | A take's compile wrote a whole ring again for every state inside it that changed the mixer or the racks heard, and the length of a ring was the live compile's constant | Fixed 12-14 in the evaluator: `Run::windows`, with the most steps a window holds given by whoever asks |
| 12-14 | `crates/core/src/take.rs:878-905` at `191bc75b` (`render_step_span_from_states`) | How long a take plays, with its bars after the end measured in the meter it ends in, is worked out inside the take's compile | Open. With the session, which owns a take; the comparison tool works it out the same way meanwhile (`baseline/tools/scores_now/src/live.rs`) |
| 12-14 | `crates/app/src/controller/editor/workspace/subject.rs:337-351` at `191bc75b` | A note played into a node that no item plays at the step was written with no lane's transposition, whatever lane it was heard on | Open. With the session: listed under "Deleted as rebuilt" as not rebuilt yet |
| 12-14 | `crates/core/src/material/trace.rs:326-640`, `crates/core/src/playback/clocks.rs:119-259` at `191bc75b` | Two more matches over every transform, each working out again which input is read and when | Fixed 12-14: `Walk::read` notes its readings, and a clock is read through it |
| 12-14 | `crates/core/src/arrangement_view.rs:474-590` at `191bc75b` (`Resolver`) | A note of the score view was found by counting compiled events against their origins, step by step, and refusing when the counts disagreed | Fixed 12-14: `Walk::over` |
| 12-14 | `crates/app/src/controller/editor/phrase_bloom/ghosts.rs:120-145` at `191bc75b` | Three ways to place an item's notes on a node's clock, picked by what is being edited | Open. With that lens |
| 12-14 | `crates/core/src/material/eval.rs:2754-2885` at `191bc75b` | `extract_rhythm` and `extract_contour` each read written notes one way and made notes another | Fixed 12-14 in `cadence-eval::freeze` |

| 12-14 | `crates/core/src/sampler.rs:882`, `:928` at `191bc75b` | A WavPack stream's saved WAV header and trailer were joined and walked as one file, so the chunks after the audio were never read | Fixed 12-14 in `cadence-audio-codec::decode`; declared |
| 12-14 | `crates/core/src/sampler.rs:470-474`, `:418-421` at `191bc75b` | A sample stated a whole semitone from its key read back half a semitone past the next one | Fixed 12-14; declared |
| 12-14 | `crates/core/src/sampler.rs:476-479` with `crates/core/src/rack/types.rs:2543-2546` at `191bc75b` | A file that gave only its key was written as stating every key, and a multisample took that as meant | Fixed 12-14: every key reads as none. Declared; for the owner |
| 12-14 | `crates/core/src/sampler.rs:1177-1190` at `191bc75b` | `SampleLibrary` was the file scan, the decoded cache and the browser's query and cursor in one struct | Open. Store and the sample browser lens |
| 12-14 | `crates/core/src/sampler.rs:770-772` at `191bc75b` | A sample's name, label and path were passed through the decoder only to be stored on what it returned | Fixed 12-14: `decode` takes bytes and an extension |
| 12-14 | `crates/sound/src/instrument/modules.rs:313`, `:564` | `SamplerParams` and `SamplerModule` have public fields checked after the fact | Open. Sound's own to close before the engine; nothing outside the crate writes them |
| 12-14 | `crates/sound/src/instrument/modules.rs:573-597`, `crates/sound/src/instrument/mod.rs:588-596` | A sample's length travels beside its sampler module as a bare number | Open. With the row above |
| 12-14 | `crates/playback/src/samples.rs` | Its test built the old `SampleData` by its fields, and a bank had to be sorted by whoever made it before anyone searched it | Fixed 12-14: `SampleBank` |
| 12-14 | `crates/engine/src/modular_voice/nodes/sampler.rs:148-164` | A sampler voice keeps the index its sample had in the bank and checks the key there on every frame, reaching into the bank as a slice | Open. Engine step: `SampleBank::at` and `find` |

| 12-14 | `crates/sound/src/control.rs` (the names of ambiguous controls) | One control was listed under two names when a name was ambiguous: with the zone left off on a rack of one zone in some places, always with it in others | Fixed 2026-12-14: the controls are returned and no name is written |
| 12-14 | `crates/sound/src/instrument/compile.rs` (`PATCHBAY_COLUMNS`) | The headings of the patchbay's columns were text in `sound` | Fixed 2026-12-14 in `sound`: the column is the value `Column` and the four headings are gone. The patchbay lens words them at the workspace step |
| 12-14 | `crates/sound/src/instrument/compile.rs:14`, `:26`, `:49`, `:85` | Doc comments in the vocabulary of the code they came from ("SPOT", "P-locks/ModLanes", column names in capitals) | Fixed 2026-12-14: the file's comments say what each part is for |
| 12-14 | `crates/sound/src/instrument/graph.rs` (tests) | The test module defined `m!` and `c!` again; `instrument/mod.rs` has them in scope for every submodule | Fixed 2026-12-14 |
| 12-14 | `crates/sound/src/instrument/compile.rs:19-90` | `CompiledOp`, `CompiledCable` and `CompiledGraph` have public fields, so one can be written by hand that no graph compiles to; the engine guards every read of one | Fixed 2026-12-14 for the graph: its fields are private and it is made only by compiling. An op and a cable are lent from it to be read; an op cannot be made outside the file, and a cable made by hand cannot be put in a graph |
| 12-14 | `crates/model/src/project.rs` (`Draft::finish`) | Finishing a draft dropped unread nodes until none went, and only then let go of what moved their settings. A modulation of a dropped stage's setting was let go last, and the curve it read stayed in the project with no name and no reader, to be dropped by the next change of anything. Found by the test of what an item takes with it | Fixed 2026-12-14: dropping and letting go repeat together until nothing more goes, so a project is what finishing it again gives. Test: `what_goes_with_a_node_takes_with_it_what_was_read_only_to_move_it`, which fails on the order as it was |
| 12-14 | `crates/model/src/address.rs` (`Parts::drivers`, `Parts::spec`) | `drivers` borrowed the facade itself where `driven`, `readers` and `reads` borrow what the facade points at, so its answer could not outlive the expression that made the facade; `spec` named its groove lifetime `'a`, the name the facade's own carries in `project.rs` | Fixed 2026-12-14 |
| 12-14 | `crates/sound/src/control.rs` (`RackPathResolver::any`) | A resolver over every control of a rack, not only those a sounding voice takes up, has no caller among the rebuilt crates and no test. Its callers were the wire's and the app's setting of a parameter by name | Open. Kept for the workspace step, which either calls it and tests it or deletes it with the flag it sets |
| 12-14 | `crates/sound/src/instrument/compile.rs` (cables whose end is missing) | The compile skips a cable whose module it cannot find, a state `Graph` rules out | Considered: the comment says so, and the alternative is an index that can panic. Left |
| 12-14 | `crates/eval/src/walk.rs` (`remembered`) | Notes read at a step were remembered under the node, the step and the place, and not under whose reading it was, which decides the seat a step before. Hidden in the song's compile by forgetting after each item; wrong in a window | Fixed 2026-12-14: see the evaluator's notes under "State of the cut" |
| 12-14 | `crates/eval/src/walk.rs` (`Walk::seat`, `mode`, `rate`), `crates/eval/src/driven.rs` (`modulated`), `crates/eval/src/sound.rs` (a resolved period) | A reading that fails is discarded with `.ok()`: a harmony or a modulation that cannot be read moves nothing and nothing says so. A finished project rules each failure out, and the walk's types do not say so | Open. 4h: see the row for whether the graph holds together under "Implemented more than once" |
| 12-14 | `crates/eval/src/{walk,conductor,window}.rs` (tests) | Tests written before the fixture had `section`, `instance` and `in_section` build sections and instances by hand | Open. With the next change to those tests |
| 12-14 | `crates/eval/src/fixture.rs`, `crates/eval/src/played.rs` (tests) | What a lane sounds at a step was read by `heard` for the band's lane only and again by hand for a second lane; offsets in hundredths were read twice | Fixed 2026-12-14: `heard_on`, and `offsets` by `sounds` |
| 12-14 | `crates/engine/src/modular_voice/mod.rs` at `05500fef` (`:448-513`) | Seven public methods of a voice labelled "diagnostic query" (`effective_filter_cutoff_hz`, `module_filter_cutoff_hz`, `module_target_params`, `env_stage_and_level`, `sampler_step_ratio`, `cable_target_amount`, and the two lock queries) that only tests called | Fixed 2026-12-14: gone. A test reads private state from the test module of the file that owns it |
| 12-14 | `crates/engine/src/modular_voice/nodes/{drive,filter,noise,resonator}.rs` at `05500fef` | Five `#[cfg(test)]` accessors and a `#[cfg(test)]` field with its two `#[cfg(test)]` statements, in production code | Fixed 2026-12-14: gone |
| 12-14 | `crates/engine/src/modular_voice/mod.rs` at `05500fef` (`:349-400`, `:728-860`, `:1370-1410`) | The voice read its nodes' fields: an envelope's `env`, `current` and `target`, a sampler's `cursor`, `releasing`, `release_gain` and `target`, a filter's `target` | Fixed 2026-12-14: the fields are private and each node answers what the voice asks |
| 12-14 | `crates/engine/src/mix_engine/tests.rs` at `05500fef` (`:10-64`) | The crate's `#[global_allocator]` and `assert_no_heap_operations` lived in the mixer's tests, and the kernel's tests imported them from there | Fixed 2026-12-14: `crates/engine/src/heap_probe.rs` |
| 12-14 | `crates/engine/src/modular_voice/tests.rs` | 31 tests (first written here as 34), 4,213 lines, written against the interface the kernel had; they read node fields and the diagnostic methods | Fixed 12-14: 69 tests on `idle`, `stage`, `Staged` and `next_frame`, asserting the same numbers, each test that reads a node's private state in that node's file |
| 12-14 | `crates/engine/src/modular_voice/mod.rs` (`choke`) | A voice was choked at a rate handed in by the caller, though it runs at one of its own | Fixed 12-14: `choke()` |
| 12-14 | `crates/engine/src/modular_voice/mod.rs` (`idle`, `stage`) | The lowest and highest rate a voice runs at, as the same literals in two places | Fixed 12-14: `voice_rate` |
| 12-14 | `crates/engine/src/modular_voice/mod.rs` (`begin`) | An `if` branch that held only a comment; how long a tail may run assigned twice, the first never read; and the note's two flags named `is_retarget`, `request_legato`, `eff_retarget`, `eff_legato` | Fixed 12-14: one condition; one assignment; `take_over`, `legato`, `taking_over`, `carrying_on` |
| 12-14 | `crates/engine/src/modular_voice/nodes/mod.rs:124` | A doc comment named `finalize_trigger`, which is gone | Fixed 12-14 |
| 12-14 | `crates/engine/src/modular_voice/mod.rs` (`Staged::dial`, `cable`, `frames`) | A module, cable or sampler the zone does not have is passed over without a word | Stands, and now says so: a note that waited to start may name what was since taken out of its zone, and the score refuses a lock its rack cannot be driven by when it is made. Tested through the pool |
| 12-14 | `crates/engine/src/modular_voice/nodes/out.rs:38-39`, `:93`, `:99` | The Out node brings a pan, a level and a spread into range that a graph has already checked; the test that reaches the guard writes private state to do it | Open: goes with the settings that can only hold what is in range (see "Kept as found", `Module`, `Cable` and the settings of each kind of module) |
| 12-14 | `crates/engine/src/audio/voice_pool.rs:112`, `:274`, `:1471`; `crates/engine/src/audio/scheduler.rs:101`, `:107`, `:154` | Six `#[cfg(test)]` items in the old pool and scheduler: readers of private state that only tests called | Fixed 12-14 in the rebuilt ones: tests that need private state are in the file that owns it |
| 12-14 | `crates/engine/src/audio/scheduler.rs:223` | The scheduler was handed a counter shared between threads to add its lost notes to | Fixed 12-14: `play_step` returns how many it lost, and whoever reports it counts |
| 12-14 | `crates/engine/tests/engine_integration/` | Does not build, so `cargo clippy -p cadence-engine --tests` cannot lint the library's test code; `--lib --profile test` does | Open: rebuilt with the kernel and the render (5f, 5g) |
| 12-14 | `crates/sound/src/instrument/graph.rs` (every setter) | Writing to a graph compiles it, which allocates; a test did so where the heap must not be asked for anything | Stands: zones are written away from the audio thread, which only follows them. The audio kernel's types say which thread holds what (5f) |
| 12-14 | `crates/engine/src/audio/engine.rs:315-316`, `:416-417` at `39f183e2` | Every production call that cleared the voices was followed by one that forgot the keys held: the caller repeating a precondition of the owner | Fixed with the pool: `Pool::clear` does both, and `forget_keys` is gone |
| 12-14 | `crates/engine/src/voices/pool.rs:859-871`, `crates/engine/src/modular_voice/mod.rs:702` at `39f183e2` | A sounding voice was told the tempo by two routes: by the pool when it saw the tempo move, against a `last_bpm` it remembered, and again as an argument to `follow_zone` | Fixed: `Pool::follow` tells every sounding voice the tempo, `follow_zone` takes none, and the remembered copy is gone |
| 12-14 | `crates/engine/src/voices/tests.rs`, `pool.rs`, `shaping.rs`, `modular_voice/tests.rs` at `39f183e2` | Fifteen behaviours the old engine's tests pinned had no test in the rebuilt code, among them a fade on a rack's scope, how long something tried out is held, a watched zone, and a sounding voice following the tempo | Fixed: see "The old engine's tests" |
| 12-14 | `crates/engine/src/audio/engine.rs:543-547` | When the sample being tried out is replaced, the engine stops the voices that read the old one before anything else; in the rebuilt pool the sample is the caller's to hand to each render, so the rule would be the caller's too | Open, for 5f. See "Kept as found" |
| 12-14 | `crates/engine/src/audio/mod.rs` | Names three modules whose files are deleted (`voice_pool`, `voices`, `scheduler`) | Open: the file is old code that is not compiled and goes at 5f |

## Verification

- **Sound.** Offline renders are byte-deterministic (checked on nine example projects), so identical hashes prove unchanged audio.
- **Look, feel and consistency.** The same keys and pointer gestures go to the reference editor and the new one, with a screenshot after each step. Checked on the baseline: one headless process accepts pointer, keys and screenshot requests. Results are sorted three ways: regressions (fixed), deliberate differences (listed), and behaviour in the current editor that looks wrong or awkward (reported to the owner, not changed, while the feature freeze holds).
- **Tests.** They move with the code they pin, use in-memory stores, and never touch the real configuration path.

## Documents

- `ARCHITECTURE.md` and `docs/spec/` keep intent and behaviour contracts, each tied to a check. Structural rules move into manifests, types and module boundaries. Implementation description moves to rustdoc with intra-doc links.
- `AGENTS.md` loses the session-facade and outcome-enum mandate and gains the new crate list, a pinned toolchain and a documentation-build gate.
- `REFACTOR.md` is retired in favour of this ledger.
- Six features the specs describe were not found in the code and are marked as not yet built unless the owner says otherwise: Standard MIDI File import and export, timed audio regions, retrospective MIDI capture, exposed controls on a material output, Original/Trial comparison, a Diagnostics overlay.

## Observed in use

From driving `191bc75b` through the control interface on 2026-12-13: a headless probe, then the owner's live window with Afterglow open. About 25 interactions across nine lenses. Edits were undone and the session left clean.

Held up:

- **A parked pointer does not redirect keys.** After a keyboard layout switch put a mixer strip under an unmoved pointer, `s` soloed the focused selection's rack. After a one-pixel move it soloed the strip under the pointer.
- **Away from a target, a key or right-click acts on the lens selection.** Help states this rule; a right-click on empty Material Rack space opened the radial for the cursor step.
- **A drag is one undo step.** A note drag and a fader drag each undid in one step. The revision advanced seven or eight times during each drag.
- **Live launch reports itself and leaves the document alone.** "lands at 002.1.1 (in 2 beats)", then "Landed"; revision and unsaved state unchanged.
- **Tiles follow one shared subject.** Selecting a placement moved the Material Rack, the mixer selection and the Sound Rack link. A pinned tile stayed put when a lens was opened from the Go radial.

Defects. The owner confirmed on 2026-12-13 that most are bugs or symptoms of the structure. They are expected to disappear with the new ownership and are then listed as deliberate differences from the baseline:

- **Undo crosses Open.** A third undo after two note edits replaced Afterglow with the previously open song. The status read "Undid one musical transaction". The restored built-in song showed as unsaved. Redo returned to Afterglow with the Score zoom reset. The code comment at `document.rs:161` says the crossing is intended.
- **One thing, several names.** The graph lens is "Song Graph" in the Go radial, "SIGNAL GRAPH" in its title and "GRAPH" in the breadcrumb. A strip level is "Gain" while dragging, "Fader" after closing its radial and "trim" in the mixer footer. Bank counts "43 defs" in its header and "43 materials" in the footer; the open status says "definitions".
- **Text cut short beside free space.** Sound Rack patchbay nodes truncate their detail line while most of the tile is empty. Action Palette descriptions truncate at a fixed column.
- **Status line.** Maximise, restore and a gutter resize left the previous message standing. Opening a song reports "Opened retained definitions and relationships".
- **"More Lenses" holds two things that are not lenses:** Jam Mode and Follow Source.
- **Opening a song replaced the tile layout** and the Output monitor was gone afterwards.
- **Action Palette matching is loose.** "bank" returned 48 actions; the intended one ranked first.

For the design:

- The subject of a selection belongs to the workspace, not to a lens. Tile-local state is zoom, scroll, tab and cursor.
- Radials are one mechanism over objects, controls and global menus, which fits one command catalog with typed targets.
- Wire state reports hover as debug text (`Mixer(Fader(Rack(10)))`) and has no document path or history depth, so a client cannot tell where a save would go.

Seen while recording the first replayable session (`baseline/sessions/01-score-edits.txt`):

- **Selecting a placement that is already visible scrolls the lane list by a row.** The placement moves out from under the pointer, and a second press at the same point lands on the lane above. Measured headless: the click hit placement 150 at y 342; afterwards it sat at y 318.
- **One placement drag advanced the revision by eight** (2 to 10), and so did each fader drag. One undo restored each. Undo and redo each advance the revision too.
- **The reply to a pointer request names what is under the pointer as `Debug` text**, for example `Arrange(Placement { lane_id: 117, placement_id: 150, … })`.
- **`cadence ctl action --help` still describes its argument as a typed `cadence_app::Action`**, a type that no longer exists.

Read in the guide, not yet tried:

- **"Pin" means three things:** a tile that stops following, a parameter value held for a section, and a control placed on the Quick panel. The guide stops to tell them apart.
- **Three recording switches** with three entry points: Record Audio (`T R R`), Arm Take (Transport radial, Record & Bounce) and MIDI note and CC recording (palette only).
- **Save inside the groove browser** first restores the filter's previous pattern, discarding the preview the user was hearing.
- **Leaving the preset browser** takes three presses of `Esc` when a filter is applied.

## Baseline

In `baseline/`. It records what the reference editor at `191bc75b` does, and holds the tools that compare the rebuild with it.

- **Sound:** `baseline/audio.sh` and `baseline/reference/audio-manifest.tsv` (405 files). A second end-to-end run of the script reproduced all 403 files of the first manifest byte for byte, plus the two take renders with the hashes recorded under "Audio reference" below.
- **Use:** `baseline/replay.py` replays a recorded session headless and writes a transcript after every step: status line, revision, dirty flag, what is under the pointer, and a hash of each screenshot. A session holds only keys, pointer gestures and where to look, so the same file drives the reference and the rebuild.
- **Recorded so far:** two sessions, 23 steps. One toggles a rhythm step, selects and moves a placement, and undoes and redoes. The other moves two mixer faders, resets one and undoes. Each gave identical transcripts on two replays.
- **Still to record:** the six exercises in `docs/verification.md` section 5 and the workflows in guide pages 1 to 7.
- **Parameters:** `baseline/reference/params.tsv`, 29,585 lines: for every parameter of the rack, zone, module, effect, node, voice-slot, conductor-slot, cable and mixer-address families its facts and the result of each normalise, denormalise, write, read, nudge and check at fixed inputs. Written by `baseline/tools/golden_params.rs`, run as a test inside the reference checkout.
- **Parameters, compared:** `baseline/tools/params_now` answers each of those lines with the rebuilt crates, and `baseline/params_diff.py` holds every difference to a declared rule. On 2026-12-14, with every family answering: 13,215 lines the same, 16,370 differing as declared (14,025 of them both sides refusing, with wording that moved), none undeclared, none waiting.
- **Parameters, for review:** `baseline/params-review.md`, one row per parameter as now specified.
- **Compiled scores:** `baseline/reference/scores/`, fifteen files, 116,673 lines, written by `baseline/tools/golden_scores.rs` inside the reference checkout. For each of the nine examples and three factory sources: the song as a render compiles it (the document's own mutes and solos, the factory filter grooves), and the first two windows of live playback of the arrangement with nothing launched over it (steps 0 and 1,024). For the two committed takes: every window the take compiles to, with the host's two-bar tail. Each window is its header, tempo changes, every event (step, offset, rack, lane, pitch, velocity, gate, chord tones, parameter locks), the parameter lanes, the sampler-marker lanes, the mixer automation, the compiled filter triggers and the record of where each event came from. Racks are named by identity and parameters by name, so nothing in a line depends on how a score is laid out. Two runs agree byte for byte.
- **Compiled scores, the built-in sketch:** `built-in-sketch.tsv.gz` (6,369 lines) was added on 2026-12-14 from the same reference checkout: what `Project::demo()` compiles to there, as a song and as the first two live windows. The other fourteen files regenerated byte for byte in the same run.
- **Compiled scores, what they leave out:** the racks and compiled zone graphs a score carries (the audio reference and the parameter table pin those), the mutes and solos and the groove bank (inputs), and ducks (carried through unchanged). Not pinned at all: live playback with something launched over the arrangement, an audition, live values, a loop region, and a window that starts mid-song after an edit. The two takes exercise launches and live values only as far as their recordings go.
- **Compiled scores, compared:** `baseline/tools/scores_now` compiles songs, live windows and takes with the rebuilt crates and writes them in the golden form, with where each note came from read beside the score; `baseline/scores_diff.py` compares the two line for line, a line as many times as it is there, window by window, holds every difference to a declared rule, and names every golden window and table nothing was written for. On 2026-12-14, for all fifteen golden tables (the song and the live windows from steps 0 and 1,024 of the built-in sketch and of the twelve projects, and both takes played again with two bars after their end): 116,440 lines the same; 261 differing as declared (in each table, for each window, the five head lines a score no longer carries for the song's title, key, meter and bar count; and for each live window and take, the end rule it no longer carries and where playback stops, which it does); none undeclared; nothing left uncompared. That accounts for every one of the 116,673 golden lines. A table with one line changed and one dropped fails the comparison.
- **The reader of old project files:** `baseline/tools/scores_now/src/old_project.rs` reads a `project.json` as the reference commit wrote it and makes the project with the rebuilt model through its public constructors and edits, one edit at a time, each tried on a copy first. It is comparison tooling and is deleted with the golden tables; nothing in `crates/` reads the old format. It lists whatever a file holds that the project made of it does not: every field it did not read, every edit the model refused with the model's own refusal, every node dropped. For the twelve files that list is empty, and the project made of each holds as many of each of twenty kinds of thing as its file. **What this does not show:** a setting of the sound that nothing moves (most of an effect's or a module's settings, a strip's gain and pan at rest, a duck, a voice's settings) reaches no line of a score table. For those the evidence is that the field was read and the model took the value; the audio comparison at the Sound milestone is what pins them. Paths of the reader no file exercises: flags, a groove bank's reference, a strip's modulators and links, stand-ins, a section's own meter, an item in its own or the song's context, and addresses of a zone, a modulator, a link, an item, the song and a section.
- **The reader of old take files:** `baseline/tools/scores_now/src/old_take.rs` reads a `.take.jsonl` as the reference commit wrote it: the project it began with (through the reader above), and the recorded changes the two committed takes hold, which are a timeline segment, a launch, a release, lane and rack flags, and two kinds of song edit (a curve's point set, and a node the song has given another definition). It refuses a take holding anything else: a held live value, a whole project replaced, any other edit, or grooves of its own. Paths no take exercises: releasing every lane, and a take that begins with something launched or with flags.
- **What the mapping decides** (old file to new model, each already a decision on record): a rack's `bus` or `return` role is not kept, since both are a rack with no instrument; the master's identity 0 is checked and dropped; a macro's index counts from 0 in a file and its slot from 1 in the model. What a file could hold that the model has no place for, none of which the twelve do: a send on the master, and a section's pin on a sampler's marker (the second is one of the decisions awaiting the owner).
- **Not pinned by the table:** a duck's depth and recovery, which lived in a private type of the app. Their range, steps and rest values were read from `crates/app/src/controls.rs`.
- **Samples:** `baseline/reference/samples.tsv`, 1,046 facts, written by `baseline/tools/golden_samples.rs` inside the reference checkout. For each of the 46 committed audio files (`baseline/reference/audio-files.txt`): what it decodes to (rate, channels, frames, a hash of each channel and of its outline), what it states, what it is written back as and reads back as, and what it is restated as with its own statements and with a set that states everything. For each of 56 made-up samples (`baseline/reference/sample-cases.tsv`), which between them state every key, tuning, range, loop and slice a file can: what it is written as, restated as, and read back as.
- **Samples, compared:** `baseline/tools/samples_now` writes the same facts with the rebuilt codec and `baseline/samples_diff.py` holds every difference to a declared rule. On 2026-12-14: 859 the same, 192 differing as declared (166 a file that gives every key or velocity stating none, 12 the nearest key in `inst`, 8 a whole semitone reading back as the next key, 6 a WAV written at 4,000 Hz), none undeclared.
- **Samples, what the table leaves out:** WavPack, FLAC, Ogg and AIFF, of which no file is committed. WavPack is tested in the codec against wavicle's encoder; the other three are not pinned.
- **Closed sets:** "Behaviour inventory" at the end of this file.

## Interfaces for review

The sketch is in `sketch/`, untracked: nine crates with stand-in bodies, 2,995 lines; the layout engine is real code with three tests, which pass. It type-checks (`cargo check --workspace` from that directory). Twenty-three forbidden reaches were each written into a copy and each was rejected by the compiler.

**Agreed with the owner on 2026-12-13:** capabilities as traits; gestures in the lenses; the wire decoding into the same call; the event-driven chain; trials as layers; selection falling back after undo; widgets as a Cadence toolkit.

**What it proposes**

- **Authority is a trait the session implements.** `Read`, `Author`, `Adjust`, `Rewind`, `Conduct`, `Perform`, `Audition`, `Surface`, `Files`; takes, capture, devices, the library and export follow the same pattern. A caller receives the session as the narrowest combination it needs.
- **Each responder names its own authority in one line.** `trait ScoreSession: Author + Perform + Audition + Conduct {}`; the Mixer has no `Conduct`; the Output monitor has `dyn Read`; the preset browser has `Author + Audition`; a control widget has `dyn Adjust` and nothing else. Widening one is a visible edit to that line.
- **Input is an `Event`:** a key, a pointer event with the hit map it was made against, a controller message, a command, or a client's change. `Workspace::offer` hands it to the innermost overlay, then a tile that is holding, then the tile it is aimed at, then the workspace itself. A key nobody wanted goes round again as the command it is bound to.
- **A responder returns `Consumed` or `Pass`.** One that accepts an event acts on the session through its own authority. `ui.hold()` puts it at the head of the chain until `ui.release()`.
- **The chain continues inside a lens.** The Mixer offers each event to its control widget first.
- **A widget is one object with a view function.** `workspace::widgets::Control` holds its state, answers input and returns a `ControlView`. The Mixer's own view is composed from it. A control is addressed by parameter, so every fader, knob and slider in every lens is the one widget. A lens that shows forty controls owns one: what is drawn is derived from the song, and only the hand is state.
- **A view is a tree of nodes.** Containers (row, column, tile) and leaves (label, control, meter, a canvas for one-off drawing). A node's size is `Fixed(Extent)`, `Hug` or `Fill(weight)`, its gaps and padding are `Space` tokens, and `shed(order)` says when it leaves as room runs out. None of the vocabulary accepts a length. The tile splits are rows and columns of the same tree.
- **One engine assigns every rectangle.** `scene::layout::arrange` measures, shares out spare room by weight and sheds in order. `Metrics` is the one table from token to length, at the active UI scale. A leaf painter draws inside the rectangle it is given and records a typed hit entry. A widget never holds a rectangle.
- **A painter exists per leaf view type, not per widget.** `cadence-view` holds the view and hit types (`ControlView`, `ControlHit`); `cadence-scene` lays a view out and draws it. A widget composed of other widgets needs no painter. The pieces exist today but are not joined: `ControlView` in `crates/app/src/view/instrument/mod.rs:54`, `draw_rotary_dial` in `crates/gui/src/widgets/rotary_dial.rs:71`, `ControlDrag` in `crates/gui/src/pointer/motion/control.rs:4`, and a second projection, `InteractionView.controls`, to connect them.
- **A trial is a layer over the authored song.** `open_trial`, `propose`, `keep`, `cancel`, in the spec's own words. Any number may be open. `commit`, `undo` and `redo` act on the authored project beneath them and the trials are laid over the result. Keeping one is one revision and one undo entry. One whose proposal no longer fits what is beneath it shows nothing until it proposes again.
- **A hand on a control.** `Adjust::grab` returns a `Hand`; the session decides by the parameter precedence whether it rides a live value or writes the song. The caller never chooses.
- **MIDI is input.** The driver drains controller messages each tick and offers them to the chain. `Surface::meaning` says what one means; a knob that follows focus lands on the focused lens's `controls`.
- **The document's mutators are visible to one module**, `song`, which also brings the live performance, the engine's score and the take recorder into line. There is no other way to change the project.
- **A take hears what sounds.** It is told of every proposal as well as every kept change, so a ride recorded during a take keeps its motion.
- **History is a field of the document.** Opening a song constructs a new document.
- **Two counters.** The revision advances on every proposal, commit, undo and redo. The version identifies the recorded song. A client's change names the version it was made against, so a drag in flight does not make it stale.
- **Dirty is a comparison of versions.** Each recorded state of the song has an identity; the song is dirty when the authored version is not the saved one. Undoing back to the saved state is clean.
- **The scene supplies geometry; the responder supplies meaning.** A hit entry carries identity and the measurements needed to turn pointer travel into musical distance. The drag state machines now in `crates/gui/src/pointer/` become lens and widget code.
- **Building a frame takes `&self` and `&Session`.**
- **One loop.** `run(editor, window, control)`: either may be absent. `Editor::offer` is the one entry for every input from every source. A build without a GPU cannot take screenshots and can do everything else.
- **One command catalog.** A `Command` has one name and one label; keys, the palette, radials, Help, MIDI bindings and the wire read the same table. A command is an event: the responder that understands it consumes it.
- **One projection for clients.** `wire::state(&Session, &Workspace)` is typed and includes the document path, dirty, undo depth, open trials and whether something holds the head of the chain. Every request that does something is answered with it.

**Rejected by the compiler** (each tried in a copy of the sketch)

| Attempt | Error |
|---|---|
| Mixer lens stops the transport | no method `stop` on `dyn MixerSession` |
| Output monitor opens a trial | no method `open_trial` on `dyn Read` |
| Score lens saves the song | `dyn ScoreSession: Files` is not satisfied |
| Score lens steps through history | `dyn ScoreSession: Rewind` is not satisfied |
| Control widget opens a trial itself | no method `open_trial` on `dyn Adjust` |
| Preset browser moves the transport | no method `play` on `dyn BrowserSession` |
| Score lens reads the Mixer's widget state | field `levels` is private |
| A lens reaches the workspace's overlays | no field `overlays` on `Ui` |
| A lens puts itself at the head without `hold` | field `holding` is private |
| Workspace commits on the document directly | method `commit` is private |
| Session code outside `song` changes the document | method `undo` is private |
| A second holder copies a trial | `Trial` has no `clone` |
| Scene names the session, the workspace or the model | no such crate (three attempts) |
| GPU crate names the session | no such crate |
| Session names the view, or the workspace's events | no such crate (two attempts) |
| Frame building ticks the session | cannot borrow as mutable |
| A lens gives a size, or a gap, as a number | mismatched types (two attempts) |
| A lens builds a rectangle for its child | mismatched types |
| A lens asks the engine for a length | no such crate |

**What changes in behaviour**

- A gesture is one undo entry by construction, not by matching a key against the undo head. The revision still advances with every motion.
- Undo stops at the document's first revision. It cannot reach the previous song.
- After undo or redo the selection is whatever of it still exists.
- A change that arrives during a drag or a preview lands beneath it. Today that holds for previews only by suspending and restoring them.
- `Esc` during a drag cancels it.

**Parameter specification (built in `notation` and `sound` 2026-12-13; reviewed and agreed by the owner 2026-12-13, with one change).** What it is and where each piece lives is under "State of the cut". This is what the owner is asked to judge.

*What was reproduced exactly.* Every range, rest value and nudge step, and every conversion between a value and its place on the dial, for every finite in-range input in the golden table. `baseline/params-review.md` lists them. They were reproduced, not chosen, so differences between like parameters are still there to be judged: a rack's and a zone's pan step by 2% where an output's steps by 1%; a send's coarse step is 5% and a duck depth's 10%; logarithmic parameters use four ratio pairs (1.1/1.4, 1.1/1.5, 1.08/1.35, 1.12/1.4).

*Where the plan changed.* The proposal said texts would be reproduced exactly first and reviewed after. Building one reader and one writer per unit made that impossible to do honestly: two parameters sharing a unit cannot keep two spellings. So text forms were unified where the difference between families looked accidental, and each unification is a declared rule in `baseline/params_diff.py`. They are listed here for the owner to overrule.

| Declared difference | Was | Now | Lines |
|---|---|---|---|
| A bare whole number is a percentage everywhere | Typing `1` for a cable amount or a mod-link depth meant 100%; for level, mix, resonance, send and asymmetry it meant 1% | 1% everywhere; `1.0` and `100%` mean 100% | 87 |
| A typed value outside the range is refused everywhere | A mod-link depth of `200%` was quietly held to 100% | Refused, like every other parameter | 4 |
| A percentage to either side reads `center` and `off` | Only pan-like parameters did | Asymmetry, cable amounts and mod-link depth do too | 32 |
| A signed percentage writes zero as `0%` | Cable amounts and mod-link depth wrote `+0%` | `0%` | 42 |
| A whole number of semitones is written without a decimal | A sampler's coarse tune wrote `+12.0 st` | `+12 st` | 14 |
| Steps are written with one decimal from ten up | A delay time wrote `16.25 steps` | `16.2 steps`; below ten, two decimals as before | 7 |
| A time of a second or more is written in seconds | A compressor release wrote `1000.0 ms` | `1.00 s` | 6 |
| A value or position that is not a finite number rests where the parameter rests | Most parameters put it at the bottom of the dial; cable amount, output pan and mod-link depth read it as zero; module parameters answered nothing | Where the parameter rests: a pan centred, a fader at unity, a cutoff open. The owner's choice over my first rule, the bottom | 139 |
| A value no parameter can hold is written as it is | A send asked to write 200% wrote `100%` | `200%`. Owners refuse such values, so this is never shown | 15 |
| A hint describes the unit | 127 hand-written hints, most repeating the range in prose | One hint per unit; the range is the specification's to state | 91 |
| Facts no longer kept | A unit tag, a taper tag, "frame based", "division", which strip a rack parameter is drawn on | The first four are the specification itself; the last is the view's | 226 |

*Decisions taken while building, for the same review.*

- **A sampler's markers are their own family.** `SampleMarker { Start, End, LoopStart, LoopEnd }`, addressed by `MarkerRef` and measured against a loaded sample. They were four module parameters that every shared operation special-cased.
- **One marker nudge:** a 250th of the sample, or a 25th at a coarse step, and never fewer than 8 or 64 frames. This is the rule the editor used; the other (16 and 256 frames whatever the sample) was reachable only with no sample in hand.
- **One marker text:** the frame and its share of the sample, `12000 (25%)`, and `End` for an end marker at the sample's last frame. There were three forms.
- **Typing `end` stores the sample's length.** It used to store the sentinel `0`. A stored `0` still means the end.
- **Turning looping on is one rule** (it releases one-shot and opens an empty loop), applied wherever the loop mode is stored. It needs no sample length.
- **A typed effect parameter name resolves only to a parameter the effect has.** `feedback` on an EQ used to resolve and fail later.
- **"May this be driven?" has a typed answer.** `drivable` gives `Absent` or `Structural`; it used to be a sentence.

*For the model step.* A project address is one of three things: something in the sound (`Voice { rack, param: InstrumentParam }` or `Mixer(MixerParam)`, each answered by `sound`), something in the score (a node's, a lane's, a placement's, a section's or the song's, answered by tables in the model), or a macro. The four voice kinds and five mixer kinds stop being flattened into the model's enum, which removes `from_voice`, `as_voice`, the conversion from `MixerParam` and the `unreachable!` arms that the flattening needed. `ParamSpec`, `ParamTaper`, `ParamContext` and the functions over fifteen address kinds go. The three score families become tables like the others. Capabilities that belonged to the address, not the value, need a home there: whether a pin can be cleared, and whether a mixer address can be automated (today: always). This cannot be separated from rebuilding the project, since the model's families are only checkable once the crate builds: steps 2 and 3 meet here.

**Material kinds and plain audio (sketched 2026-12-13, `sketch/crates/model/src/material.rs`; the three decisions below agreed by the owner 2026-12-13).** The typing and the algebra only, as asked. Nothing is built; it is built after the Sound milestone.

- **Today.** `signature_in` (`crates/model/src/material/validate.rs:270-539`) types the graph: one function matching all eighteen transforms, each arm restating its own side count, kind check and period rule, each refusal a sentence. The evaluator then matches the transforms again.
- **Sketched.** A kind of yield offers things: a place in time, separate occurrences, a pitch, a level, being notes, being a curve in a unit. A transform states the one thing it needs of its main input, what its side inputs must be, and its period rule. The resolver is one walk that names no transform, and a refusal is a fact (`Lacks { need: Pitch, kind: Rhythm }`).
- **Audio is a fourth kind** that offers time, occurrences, a pitch and a level. The table agreed with the owner then falls out of what each transform needs, with no audio case written per transform: shift, reverse, time-scale, every and concat (time); chance (occurrences); transpose (pitch); dynamics (level). Follow, arp, range fold and notes-from-values need notes, so they refuse audio: pitch logic on audio is out of scope by decision.
- **An audio node yields regions**, as a notes node yields notes: a span of a recording placed in time, with a pitch offset, a gain, a direction and how it fits its time. The evaluator moves regions about and never reads a sample; the engine reads the recording when it plays one. Reverse twice is the identity; half speed doubles the steps and reads the same frames.

*For the owner in it.*

- **Stretch or varispeed belongs to the audio node** (`Fit::{Stretch, Varispeed, Natural}`), not to time-scale. The node has to answer the same question when the tempo changes, so it is one property of the recording (a loop stretches, a one-shot plays at its own speed), and time-scale stays one transform for every kind with no setting that means nothing to notes.
- **An audio node states its length in steps**, as a notes node does. Its period is then known without the tempo or the recording.
- **Left at today's rule (notes only), open for audio:** stack (layering audio is a mix, and reads naturally), mask (a rhythm gating audio), swing, ratchet, shape (a level curve over audio). Control stays per note.
- **Where regions are heard:** in the rack their lane plays, the same rack notes would play (decided with "One kind of rack"). How an `AudioId` finds its recording is still not in the sketch.
- **Seen in today's rules while reading them:** swing accepts notes and refuses a rhythm, while chance accepts both; stack refuses curves and concat accepts them; the transform is `Velocity` in the model and its parameter is `DYNAMICS`. Each is reproduced in the sketch except the name, which is `Dynamics`.

**The racks of a song (decided; built in `crates/sound/src/mixer/`).** The sketch that carried this is removed from `sketch/`: the crate is the statement now, with 50 tests and four doc tests, three of which are things the compiler must refuse (asking the master for an output, saying a send leaves the master, writing a strip's field from outside).

- `Mixer { racks, master, ducks }`. `Rack { id, strip, instrument: Option, output, sends }`. `Strip { name, chain, modulators, links, gain, pan }`. The master is a `Strip`, so it has no output, no sends and no instrument because it has no fields for them.
- **One rule.** `set_output` and a send's address both ask whether the target already reaches the source, by outputs or sends. What a lens offers (`may_feed_any`) is what the mixer accepts; a test walks every pair to hold them together.
- **Words follow from routing.** `fed_by` says whether a rack has an instrument, how many racks output to it and how many send to it. A lens calls it a bus, a return or both from that. `members` lists a bus's racks for drawing them beside it. `send_columns` is the racks that take a send from anyone.
- **One order for the engine.** `order` puts every rack after what feeds it; today the router sorts buses and runs voices, returns and the master as fixed tiers.
- **Removing a rack** sends what fed it by output to where it went, ends sends to it with the links that moved them, and drops ducks pressing on it. **This changes behaviour:** today its members go to the master (`crates/model/src/material/mutate.rs:742-743`), which lifts them out of any bus the removed rack sat in.
- **A send to the rack a rack already outputs to is allowed.** It is not a loop, and refusing it would be a second rule.
- **A send may leave any rack and arrive at any rack** the rule allows, up to four per rack. Today a send arrives only at a return and a return sends nowhere.
- **Loops between racks stay refused.** The owner pointed out that cables inside a zone already allow feedback through a one-sample delay. That works because a voice graph runs a frame at a time (`crates/engine/src/modular_voice/mod.rs:1174`). Racks run a sub-block at a time, 1 to 64 frames, cut at steps, events and control boundaries (`crates/engine/src/audio/engine.rs:824-850`), so the same device between racks would delay a loop by a length that changes with where notes fall. Delay compensation has no answer for a loop either, and with no hidden clipping a loop at unity or more runs away. Feedback between racks, if wanted, is a send marked as feedback with its own fixed delay line: a feature to decide, not something the rule needs.
- **Not built here, and where each goes:** that a lane plays audio into any rack and notes only into one with an instrument (the model, with the lanes); solo (open, below); the cue output's endpoint (with the engine).

**Identities and names (built in `cadence-id`, `cadence-notation` and `cadence-sound`, 2026-12-14).** What changes for someone using the editor or reading a file, each a declared change:

- **A name is always trimmed.** Leading and trailing space never reaches a stored name, whoever sets it. Before, a rename trimmed and a put did not.
- **A groove's stored name has no number.** "Quarter Pump", in slot 7. What a pattern parameter writes and reads is unchanged ("07 Quarter Pump"). All 24 grooves in `presets/filter_grooves.json` carry their own slot number as a prefix today, so nothing else is lost.
- **A groove bank's fingerprint changes**, because the name is part of what is fingerprinted. At the formats step `presets/filter_grooves.json` is rewritten once without the prefixes, and every project's stored `groove_bank.fingerprint` is rewritten with it. No converter is kept.
- **A kit with no name has none**, where it had an empty string.

**The project (built in `cadence-model`, 2026-12-14).** What changes, each a declared change:

- **A project is four parts with one owner each**: `Song`, `Nodes`, `Mixer`, `Arrangement`. The 41 lookups on `Project` are the parts' own reads.
- **The song's root and scale are a `Key`.**
- **The bar map is the music crate's** and is built from meters, not from a project. Its table stops after the last stretch in another meter instead of after the last instance; the bars are the same.
- **`Nodes` is changed as a draft.** A node removed while another reads it is refused when the draft finishes, naming both.
- **Not carried over yet:** that a sampler's path is not absolute (a rule for the path's own type in `cadence-sound`), the saved version number (the formats step), and pruning live flags against a project (the session).

**Addresses, macros, modulations and pins (built in `cadence-model`, 2026-12-14).** What changes, each a declared change:

- **An address is one owner's own parameter name and what finds the owner.** Fifteen flattened kinds, the conversions between them and the arms that could not be reached are gone.
- **What is moved is a target: an address or a sample marker.** A marker is not a parameter of the project, because its range is the length of a loaded sample.
- **A section or an instance pins parameters, not markers.** To hold a marker in a section, pin a macro that turns it. No committed project pins, binds or modulates a marker. *For the owner to confirm.*
- **An instance's tempo and feel have an address**, as a section's do. Nothing could name them before, so they could not be pinned, bound or learned. *For the owner to confirm: a capability the editor did not have.*
- **One macro turns a target.** Two macros could be bound to one target, and the higher-numbered one won without saying so; a second modulation of a target was already refused. No committed project binds a target twice. *For the owner to confirm.*
- **A binding's ends are where it starts and where it ends** (`from`, `to`), not a minimum and a maximum that mean "inverted" when the minimum is the larger.
- **Whether something may be moved is one question** (`Parts::drivable`): it is there, and a new value for it builds nothing. A send that was never raised is not there to move (before, its two racks existing was enough). A voice's structure and a node's length are not moved. A pin follows the same rule; before, a pin was checked for existence and value only.
- **Taking something away stops what moved or held it**, by that same question, in one operation.
- **A parameter that follows what lies under it is unset by one operation** (`Draft::unset_param`): everything a lane, an item, a section or an instance sets, and the song's feel. Anything else answers that it always has a value.
- **Refusals are typed**: what may not be bound, what a macro or a slot refuses, what a modulation refuses, why a target may not be moved, and which driver or pin the project refuses.
- **Not carried over yet:** the dispatch class of an address (the session's and evaluator's), its on-screen wording (the workspace's), and whether a modulation of an output's gain multiplies the fader (the evaluator's, where it is compiled).

**The instrument (built in `cadence-sound`, 2026-12-14).** Step 3 (f1).

- **Four values, each whole in itself.** An `Instrument` is one to 32 zones, its own five parameters and its panel. A `Zone` is the notes it answers to, its voice settings, its level and a `Graph`. A `Graph` is a zone's modules and cables: one output, which is not bypassed; no identity twice; settings a module can hold; every cable from an output that is there into an input that is there, at an amount that input takes; within its limits. `Module` and `Cable` are plain data, checked on the way into a graph.
- **A zone does not hold its identity.** The instrument holds `(ZoneId, Zone)`. So a zone can be lent out to be changed, or replaced whole, and is still the zone it was.
- **One door.** `Instrument::change_zone(id, |zone| …)` lends a zone and afterwards takes off the panel every pin on what the change took away. A zone lends its graph (`Zone::graph_mut`), since a zone is whole with any whole graph. Nothing else hands out the inside of anything, and nothing takes an instrument apart into a spec and rebuilds it. The mixer does not check an instrument again.
- **Each operation is judged alone, so there is no draft.** The rule for which owners are changed as a draft: one whose wholeness can only be judged once several changes have been made (the node graph, where a node may be put before what it reads; the arrangement; the project across its parts). A graph's cables, an instrument's zones and a mixer are not like that: every operation is refused or accepted on its own, at once and with its reason.
- **Refusals are typed facts.** `instrument::Refused` (no zones, full, a zone twice, no such zone, no such position, a pin on nothing, a pin twice), `graph::Refused` (thirteen, each naming the module or cable), `Malformed` (what a module's settings may not be) and `samples::Refused`. No sentence is composed in `sound`.
- **A key range, a velocity range and a choke group are values** that cannot be out of order or out of range, each set one way (`instrument/range.rs`). Moving a zone's root is one operation, `Zone::move_root`, which moves its samplers' roots with it; it is what the zone's Root parameter does, and what the engine does to a sounding voice when that parameter is driven.
- **A module's settings change two ways:** one value by its address (`Instrument::set_param`, `set_position`, `move_marker`), or all at once for a module of the same kind (`Graph::set_settings`, which gives back what was there).
- **The graph in the order it runs is a total function** of a graph: `Graph::compile() -> CompiledGraph`. The compiled graph no longer carries the zone's identity; whoever compiles a zone knows which it is.
- **Samples into zones** (`instrument/samples.rs`): `Sample` is what a sample brings (its name, its path, what its file states, its length); `Sample::pitch` is the one rule for where it is rooted; `Zone::load_sample`, `Zone::from_sample`, `Instrument::from_samples` (a multisample laid out across the keys) and `Instrument::from_slices` (a kit cut from one sample) are built on it.
- **The names say what it is:** `Instrument`, `Zone`, `Graph`, `Module`, `Cable`, in `sound::instrument`. A rack is the mixer's, and has an instrument or does not.

What changes, each a declared change:

- **Loading a sample into a zone's first sampler moves the zone's root by the one rule**, so any other sampler in the zone moves by as much. Before, the others stayed. The zone only follows when no other sampler holds a sample, so what moves has nothing to play.
- **Every sample's pitch is read one way.** A recorded take loaded into a zone is rooted where its file states, or else where its name spells a note, or else where the zone is. Before, a take's name was not read.
- **A sample is loaded into a sampler that is named.** "The first sampler, whichever it is" is no longer a default inside the operation.
- **A refused change leaves everything as it was**, including a load, which before could not be refused and was caught by validating the whole patch afterwards.
- **A missing zone is reported before "the last zone stays"** when both are true of a removal.

Not carried over, with who called each:

| Was | Called by | Now |
|---|---|---|
| `RackZoneSpec`, `RackPatchSpec`, `from_spec`, `into_spec`, `into_zones`, `into_first_zone` | 63 uses above `sound`: the formats, the importer, the app's rack and zone editing, the examples' builders | `Graph::new(modules, cables)`, `Zone::new(name, graph)` and its setters, `Instrument::new(kit_name, zones)` and `set_pins` |
| `update_module_kind`, `update_sampler`, `update_first_sampler`, `edit_zone`, `try_edit_zone`, `edit_zone_at`, `try_edit_zone_at`, `for_each_zone_mut`, `rewrite_sampler_paths` | 119 uses in the app, the host's kit rendering and the formats | `change_zone`, then `Graph::set_settings` or a value by its address |
| `replace_graph`, `replace_zones` | the app's patching and zone editing, the formats, the host, tests in the GUI | a new `Graph` or a new `Instrument` |
| `insert_module_before_out` | the rbs calibration in the formats, once | `add_module` and `add_cable` |
| `RackZone::set_cable_amount` | the app and the engine, once each | the cable's address (`InstrumentParam::Cable`) |
| `reid_zone`, `with_id` | the app, the formats, the host, and tests in the engine and the GUI | nothing: a zone holds no identity, so the same value goes in under another |
| `swap_zones`, `reorder_zone` | the app and a GUI test; the model's mutation path | `move_zone` |
| `clear_panel_pins`, `set_panel_pins` | the app, and tests in the GUI and the engine | `set_pins`, which gives back the pins that were there |
| `ZoneIds` | the document's zone history, the rbs calibration | `next_zone_id`; the cursor is text in `crates/session/src/zone_ids.rs` (see "Smells") |
| `resolve_zone_id`, `find_zone`, `find_zone_index_by_name`, `clamp_zone_index`, `explicit_zone_id`, `resolve_module_id` | the app's commands; the control resolver | `control::module_named`; the rest is text in `crates/workspace/src/zone_words.rs` |
| `fold_channel_mix`, `drum_midi::infer_mapping` | the host's kit rendering | text in `src/host/kit_fold.rs` and `src/host/drum_names.rs` |
| `VoiceSettings::new`, `validate`, `set_glide_ms_clamped` | three example builders, the app, the engine | `with_glide_ms`; a driven glide goes by position |
| `RackPatch::validate`, `RackZone::validate`, `ModuleKind::validate` | the mixer, the app after every closure, the formats | nothing: there is no way to hold one that is not whole. `ModuleKind::check` says what a module's settings may not be |

- **For the owner:** a zone's mute and solo are stored in the instrument and saved with the song, while a rack's mute and solo are live flags outside it. One of the two is the odd one.

**The mixer (built in `cadence-sound`, 2026-12-14).** Step 3 (f2).

- **Judged per operation, with no draft.** This reverses what the step was first called ("the mixer changed as a draft"). Read in full, every change to a mixer has a precondition that can be answered at once: the rack is there, the chain has room, the target would not come back round. Nothing needs a second change before it can be judged, which is what a draft is for. And "what is offered is what is accepted" (`may_feed_any` against `set_output` and a send's address) only means something if acceptance is immediate. A project draft therefore holds a `Mixer` beside its two drafts, as it holds the song, the macros and the modulations.
- **One `Refused` for strip, rack and mixer** (`mixer::Refused`, with `mixer::Limit` for the eight things there are only so many of): an identity given twice (rack, effect, modulator, link, duck), a thing that is not there (rack, effect, modulator, link, duck, send, slot), values that do not fit (`Strip`, `Settings`), settings of another kind, a second send to one rack, a rack fed that is not there, sound that would come back round, a link from no modulator, a link that moves nothing, a target moved twice by one modulator, a duck on nothing. No wording.
- **A rack feeding itself is the same refusal as any other loop** (`ComesBackRound` with the rack as both ends), because a rack reaches itself.
- **Constructors are the operations in turn.** `Strip::new` puts each effect, modulator and link on; `Rack::new` routes and takes each send; `Mixer::new` takes each rack, then asks of each what it feeds, then puts each duck. So a value built from parts and a value arrived at by changes cannot differ in what they allow.
- **A link is put on a strip with the sends of the strip's rack** (`Strip::add_link(link, sends)`; the master has none). A strip made alone takes a send link as it is, and the rack or mixer it goes into says whether the send is there.
- **Lent, not forwarded:** `Mixer::effect_mut` and `Mixer::modulator_mut`, beside `instrument_mut`. An `EffectDevice` renames, bypasses, sets a parameter and replaces its settings with settings of its own kind; a `Modulator` renames, bypasses, sets a parameter and names the lane that starts it over. Neither can change its identity or its kind, which is all the mixer needs of them.
- **Identities to give next:** `Mixer::next_rack_id`, `next_effect_id` (across every strip), `next_duck_id`, beside the strip's `next_modulator_id` and `next_link_id`.
- **The order racks sound in is a total function** (`Mixer::order`); it no longer has a "there is a loop" answer, since a mixer cannot hold one.

What changes, each a declared change:

- **A refused change changes nothing, and says what was wrong as a value.** Before, a change was made on a copy of the whole mixer, the copy was validated, and the refusal was a sentence.
- **An effect moved within its own chain keeps the links that move it.** My first rebuild ended them; the code before it did not. The `slot` of a move within a chain counts the other effects.
- **An effect moved to a strip whose chain is full is refused before it leaves the strip it is on.**
- **`Rack::playing` cannot fail**, since an instrument is whole.

Not carried over, with who called each:

| Was | Called by | Now |
|---|---|---|
| `Mixer::rename_effect`, `set_effect_bypassed`, `replace_effect_settings`, `rename_modulator`, `set_modulator_bypassed`, `set_modulator_trigger` | the model's tests, three times; nothing above (they were the first rebuild's) | `effect_mut(..)` and `modulator_mut(..)`, then the thing's own operation |
| `validate::whole`, `Mixer::change`, `Strip::check`, `prune_links` on strip, rack and mixer | the mixer only | nothing: each operation holds its own rule |
| `Mixer::check_automations`, `MixerAutomation`, `MixerBreakpoint`, `CompiledMixerTarget`, `resolve_automation`, `MAX_MIXER_AUTOMATIONS` | the evaluator's compile, the engine's mix engine and its tests, the rbs importer, the compiled score | `cadence_playback::automation` (text until the playback step); `Mixer::drivable` stays for it to ask |
| `mixer::ValueMode` | the model's curve nodes, the compiled score | `cadence_music::curve::ValueMode` |
| `MixerParam::label`, `ModTarget::label`, `CompiledMixerTarget::label`, `ModKindTag::default_name`, `EffectKindTag::short_tag`, `EffectKind::label`, `EffectKind::short_tag` | the app's views, radials and modulation choices | text in `crates/workspace/src/mixer_words.rs` |
| `ModKind::to_module_kind`, `ModKind::label` | nothing | nothing |
| `ModKind::kind_tag`; `ModKind::tag` giving a module's kind | four files in the app and the GUI | `ModKind::tag`, which gives a modulator's kind |
| `FilterGroove::new` and `GrooveBank::new` refusing with a sentence | the formats, the store, the host's groove loading | `filter_grooves::Refused` (`Steps`, `Level`, `SlotTwice`) |


**The sheets as they lie, the form, and what holds where (built in `cadence-model`, 2026-12-14).** Step 3 (g), first part.

- **`arrangement::form`**: `Placed` is a section where one instance places it, and answers for every setting as "the instance's, else the section's" (key, meter, harmony, tempo, feel, stand-ins, pins). `Contents::form` is every `Placed` in the order they play; `placed_at` is the one a song step is in; `instances_of` is one section's.
- **`arrangement::laid`**: `Laid` is an item where it lies: the item as written, its sheet, and the instance it lies in. It says where it starts and ends on the song, which of its own steps a song step is, and where its node is read on the clock it names. `Contents::lay(steps)` lays every sheet over the others and gives a `Lay`: what shows on a lane (`lane`, `at`) and everything written over a step, topmost first (`over`). `Contents::laid(item, seen_in)` is one item where it lies.
- **`scope::Scope`** is whose settings are read: the song's, or an instance's over them. `Parts::scope_at(step)`, `scope_in(instance)` and `scope_of(laid, step)`, the last by where the item reads the conductor.
- **`item::Edit::Trim`** cuts an item to some of its steps and has it sound over them as it did.

What changes, each a declared change:

- **Nothing is recast into song steps.** A reader of the old sheets got a copy of the placement with its start moved and its section clock turned into the song's with an offset. A `Laid` is asked instead.
- **What lies beneath a step is asked at any depth**, of a silence or of a playing item. The old question was only "which placement does this silence hide".
- **The project's bar map and its checks read the form**; the first rebuild had its own "instance, else section" for the meter and for stand-ins.

Not carried over, with who called each (counts are of call sites in `crates/eval/src` outside tests, `crates/app/src`, `crates/formats/src`):

| Was | Called by | Now |
|---|---|---|
| `Project::sheets`, `Sheets`, `Played`, `PlayedKind`, the `Sheet` enum, `InstanceAt` | eval 9, app 37 | `Project::lay`, `Lay`, `Shown`, `SheetRef`, `Placed` |
| `Project::block`, `Block`, `BlockKind`, `Home` | eval 3, app 83 | `Contents::laid`, `Laid` |
| `put_block`, `put_block_clock`, `put_silence` | app 12 | `arrangement::Edit::Item` with `Laid::placing`, `item::Edit::What`, and `AddItem` of a silence |
| `Item::placed`, `Item::from_placed`, `Item::rewritten` | app 3 | Not built: see below |
| `Home::phases`, `Home::span` | app | `Play::of` and `Play::in_section` are what a new item reads; the arrangement refuses the section's clock on the song's sheet; the order a control steps through clocks is the workspace's; the span is `Project::steps` |
| `occluded_placement_under_silence` | eval 1, app 1 | `Lay::over` |
| `ConductorAnchor`, `conductor_at`, `conductor_owner`, `resolve_conductor`, `key_at`, `key_for`, `time_signature_at`, `time_signature_for`, `harmony_at`, `harmony_for`, `section_value_at` | eval 24, app 98, host 2 | `Scope` and the three `Parts::scope_*` |
| `NodeOverrideScope`, `override_scope_for`, `override_scope_at`, `direct_node_override`, `resolve_node_override` | the evaluator, the app's views | `Scope::stand_in` is one step; the graph's own walk follows a stand-in of a stand-in (`Nodes::resolve_where`) |
| `instance_at`, `placed_sections`, `form`, `instances_of` on `Project` | eval 2, app 47, formats 2 | `Contents::placed_at`, `form`, `instances_of` |
| `Placement::pattern_time` | eval 38, app 12, formats 6 | `Laid::node_time` |
| `Placement::trimmed` | app 13, formats 1 | `item::Edit::Trim` |

Left out, each known:

- **Carrying an item to another sheet so that it sounds as it did.** The old rule (`from_placed`, `rewritten`): a node read from the item's start stays so; an item that leaves the song's sheet for a section takes the section's clock, with the instance's first step added to its offset; an item already on the song's clock in a section stays on it; coming to the song's sheet, the section's clock becomes the song's. It needs the instance a section's item is seen in, so it is an edit of the arrangement that takes a `Laid`. Built with the authoring vocabulary, where the Arrange lens's "to section" and "to instance" commands are.
- **"From here".** Read: it belongs to the document in the session (`crates/app/src/controller/dispatch/playback/document/change.rs:140-190`), which knows the playhead. From the model it needs `Lay::at`, `item::Edit::Trim`, `nodes::Edit::Fork` and `AddItem`, all of which exist. Built at the session step.

**The one mutation path (built in `cadence-model` and `cadence-sound`, 2026-12-14).** Step 3 (f3).

- **A change is a value named `Edit`, beside its owner, with one `apply`.** In the model the module is the name: `node::Edit`, `nodes::Edit`, `item::Edit`, `lane::Edit`, `section::Edit` with `InstanceEdit` and `Setting`, `arrangement::Edit`, `song::Edit`, `macros::Edit`, `modulation::Edit`, and `project::Edit`, which is the six parts' edits. In `sound`, where owners are re-exported flat: `instrument::{Edit, ZoneEdit, GraphEdit}` and `mixer::{Edit, EffectEdit, ModulatorEdit}`. An edit of something held is `{ which, edit }` at every level.
- **Three kinds of change and no fourth.** A whole definition is replaced (`node::Edit::Redefine`, `GraphEdit::Settings`, `EffectEdit::Settings`, `item::Edit::What`); one parameter is set by the owner's one `Set`; steps are written by step edits (`Notes`, `Hit`, `Point`, `Vary`, `Except`).
- **Nothing is put.** `Add` refuses an identity already held; changing what is held is a targeted edit. The old `Put*` family added or replaced by identity.
- **A parameter has one change wherever it lives.** `project::Edit::set(address, value)` and `Edit::unset(address)` build the owner's edit from an address, so a nudge, a controller and a text field all send the value the menu command sends. Tempo is `song::Edit::Tempo`; a macro's value is `macros::Edit::Turn`. `unset` is `None` where nothing lies under the parameter.
- **`project::Draft` has private fields and one way in**, `apply(Edit) -> Result<(), Refused>`. A refused edit leaves the draft as it was. `Project::edited(edits)` is draft, apply each, finish.
- **What an edit takes away, nothing goes on moving.** Before a change the draft notes every driver whose target is drivable; after it, it lets go of exactly those whose target no longer is (a modulation stops, a binding is unbound, a pin is unpinned). No edit lists what it kills. A driver put on something that was never there is not let go: it is refused when the draft finishes, so a mistake is a refusal and not a silent drop.
- **Each owner says what it reads and reads another node when told** (`reads` and `read_instead` on the song, the arrangement and the modulations; `followed` and `follow_instead` on the mixer). `Parts::reads` is the one list of what reads a node from outside the graph. Before, one walk in the graph's file read every owner's fields and a second in the edit's file wrote them.
- **Three consequences cross owners, all in `Draft::change`:** removing a node ends the stand-ins of it; putting a stage after a node has every outside reader read the stage (the song's harmony and launch cycle, items, launch slots, section and instance harmonies, stand-in replacements, modulations, filter followers), while what is stood in for stays the node; removing a lane tells the mixer.
- **An unnamed node nothing reads is dropped when the draft finishes**, with what moved or held its settings, and with any node read only to move them: dropping and letting go repeat until nothing more goes. A project is what finishing it again gives.

What changes, each a declared change:

- **Adding what is already there is refused** for nodes, lanes, sections, instances, items, macros and modulations.
- **Removing a macro a modulation drives stops the modulation.** It was refused.
- **Turning an empty macro slot is refused.** It made a macro.
- **A song's feel out of range is refused at the edit**, not when the draft finishes.
- **An identity an effect leaves is free for another in the same change.** Taking an equalizer away and putting a reverb on under its identity, as one change, was refused with both kinds named ("Role and kind are fixed per id", `material-and-timing.md:148`). It is accepted: everything that moved or held the equalizer's parameters is let go when it goes, so nothing moves the reverb by the equalizer's name, and an effect that is there still cannot become another kind (`mixer::Refused::OtherKind`) or share its identity (`EffectTwice`). Test: `an_identity_an_effect_leaves_is_free_for_another_that_nothing_yet_moves`. For the owner to confirm.

Unchanged, and checked against the old arms (`crates/model/src/material/mutate.rs:313-368`, `:373-380`): a node given another definition keeps what drove a setting it still has, and a stage put after a node is read by everything that read the node, a filter's follower and the launch cycle included.

Not carried over, with who called each:

| Was | Called by | Now |
|---|---|---|
| The 71-variant `Edit` and `Project::apply_edits` (`crates/model/src/material/mutate.rs`, undeclared text) | The app's dispatch (about 150 song operations), the wire, MIDI, takes, the rbs importer, the examples' builders | The per-owner edits. Each caller is rebuilt against them at its step |
| `PutNode`, `PutLane`, `PutSection`, `PutPlacement`, `PutItem`, `PutMacro`, `PutModulation`, `PutInstance` as add-or-replace | The same | `Add*` and targeted edits |
| `Draft::set_param`, `Draft::unset_param`, `Address::may_be_unset`, `Unsettable` (first rebuild of the address layer) | The model's tests | `Edit::set`, `Edit::unset`; a refusal is the owner's |
| `Draft::forget_what_is_gone`, `Draft::remove_lane`, `Draft::remove_node`, the draft's public parts | The model's tests | `Draft::apply` |
| `Macros::set` making a macro in an empty slot | The app's macro knob, MIDI | `macros::Edit::Add`, then `Turn` |
| `Song::set_param` | The first rebuild's draft | `Song::apply` |
| `material::node::ValuePoint`, `eval_value_points` | The evaluator, the app's pattern view, the rbs importer | `cadence_music::curve::{Point, value_at}` |

Left out of this step, each known:

- **"From here".** Sending a change to the section or instance the cursor is in, rather than the node everywhere, is a function from a project, edits and a scope to edits. Read since: it belongs to the document in the session, which knows the playhead; see "From here" under the sheets above. The model has what it needs.
- **Undo.** An edit has no inverse of its own. The document keeps the project before each revision, which a project value makes cheap to hold; whether an inverse edit is wanted (for a take, or for the wire) is decided at the session step.
- **A cap on how many edits arrive at once** belongs where they arrive (see the smell row for `MAX_TRANSACTION_EDITS`).
- **Whether a hand on a control writes a position or a value** is the session's question; the model takes values.
- **A zone's mute and solo are authored, a rack's are live flags.** Two answers to one question; put to the owner.

**The last of the old model: who reads a node, per-note controls, where a change lands, a groove as material, the built-in sketch (built in `cadence-model`, 2026-12-14).** Step 3 (g), second half.

- **A node resolves to four facts in the one typing walk.** `Resolved { kind, period, length, repeats }`. `length` is how many steps one pass is: what a node of notes is written over, and the period of anything else. `repeats` is whether it is the same every time it comes round: not for notes with a probability under one, an active `Chance`, a random `Arp`, or anything that reads one through its main input or an active side. A bypassed stage has its main input's.
- **What a node's stream passes through is derived from the transform table.** `Body::carried()`: the main input unless the transform makes notes of a curve, the sides that must be of the main's kind unless the stage is bypassed, and a variation's base. `Graph::draws_on(node, other, replaced)` is reachability through every input, following stand-ins.
- **Everything that reads a node is one typed list.** `song::Reader { Harmony, LaunchCycle }`, `arrangement::Reader { Item, Launch, Harmony, StandIn }` and `project::Reader { Node, Song, Arrangement, Modulation, Effect }`, each beside its owner. `Parts::readers()` yields each with the node it reads; `Parts::reads()` is that list without the graph's own inputs. Standing in for a node is a reading; being stood in for is not.
- **Per-note controls are read from the song without playing it.** `Parts::note_controls()` gives `NoteControls`: every control a stage locks on the rack of each lane that plays it (`locks`), and every stage at fault there (`faults`), as `(Stage { lane, rack, node }, Why)` with `Why::{ Unresolved(ControlResolveError), Twice(Control), TooMany }`. `locked(rack, control)` is whether notes lock a control. A lane plays the nodes of its items, on every sheet, and of its launch slots; each is followed with the song's settings alone and in every instance that stands a node in. In `sound`, `Instrument::note_control(name)` is the rule for what a control stage's name locks: the one control the name stands for among those that take a new value while a voice sounds. It is what `resolve_control_for_rack` was; the rebuilt `sound` had left a caller to build the resolver and choose.
- **Where a change lands is one function.** `Project::lands(boundary, next)`: the next beat, bar, group of bars or turn of a node at or after `next`, or the one just passed when it is within the song's late tolerance. The session adds only "now, when nothing is playing".
- **A filter groove written as material.** `material::groove::written(&FilterGroove)` gives `Written { curve, rate }`: a share curve with a point per step, held or ramped as the groove is smooth, and the stage that keeps its time when it is not sixteen to the bar.
- **The built-in sketch is a song made through edits.** `Project::sketch()` is `Project::titled` with 40 edits. `baseline/reference/scores/built-in-sketch.tsv.gz` pins what the reference's compiles to, for the evaluator step.

What changes, each a declared change:

- **A fault of a control stage is a value**, naming the lane and the rack it is at fault on. The old warning was a sentence.
- **What reads a node is named by type.** The old `Consumer` carried its kind as text ("placement", "launch", "harmony").
- **Nothing in the model words a boundary or parses one.** `Boundary::label` and `parse` took a project to name a node.

The old `Edit`, variant by variant (all 71; `FreezeNode` had already gone):

| Was | Now |
|---|---|
| `InsertStage`, `RemoveNode`, `ForkNode` | `nodes::Edit::InsertStage`, `Remove`, `Fork` |
| `PutNode` | `nodes::Edit::Add` for a new node; `node::Edit::Redefine` and `Rename` for one that is held |
| `RenameNode`, `SetNodeBypass`, `ResizeNode` | `node::Edit::Rename`, `Bypass`, `Resize` |
| `SetNote`, `SetRhythm`, `SetValue`, `SetVariationStep` | `node::Edit::Notes`, `Hit`, `Point`, `Vary` |
| `CreateRack`, `RemoveRack` | `mixer::Edit::AddRack`, `RemoveRack` |
| `UpdateRackMeta { name, output, sends }` | `mixer::Edit::Rename`, `Output`, and for each send `Set` at `MixerParam::Send` or `RemoveSend` |
| `UpdateRackVoice`, `ReplaceRackVoice` | `mixer::Edit::SetInstrument` |
| `AddRackZone`, `RemoveRackZone`, `ReorderRackZone` | `instrument::Edit::AddZone`, `RemoveZone`, `MoveZone` |
| `SetRackZoneMuted`, `SetRackZoneSolo` | `ZoneEdit::Mute`, `Solo` |
| `AddRackModule`, `RemoveRackModule`, `RenameRackModule`, `SetRackModuleBypass` | `GraphEdit::AddModule`, `RemoveModule`, `RenameModule`, `Bypass` |
| `ConnectCable`, `DisconnectCable` | `GraphEdit::Connect`, `Disconnect` |
| `PinPanelControl`, `UnpinPanelControl { index }` | `instrument::Edit::Pin`, `Unpin(Control)`: by the control, not by its place in the list |
| `PutLane` | `arrangement::Edit::AddLane`; for one that is held `Lane { edit }` and `Set` for what it plays with |
| `RemoveLane`, `ReorderLane` | `arrangement::Edit::RemoveLane`, `MoveLane` |
| `AddLaunchable`, `DropLaunchable` | `lane::Edit::Launch`, `Unlaunch` |
| `PutPlacement` | `arrangement::Edit::AddItem { at: SheetRef::Song }`; for one that is held `Item { edit }` with `item::Edit::Place`, `Trim` or `What` |
| `RemovePlacement`, `SetException` | `arrangement::Edit::RemoveItem`, `item::Edit::Except` |
| `PutSection` | `arrangement::Edit::AddSection`; for one that is held `Section { edit }` for its name and length, `Setting { at, setting }` for what it sets, and `AddItem { at: SheetRef::Section }` for what it plays |
| `PutInstance` | `arrangement::Edit::AddInstance`; for one that is held `Instance { edit }` for its section and start, and `Setting { at, setting }` for what it sets |
| `RemoveSection`, `RemoveInstance` | `arrangement::Edit::RemoveSection`, `RemoveInstance` |
| `SetSectionValue`, `SetInstanceValue` | `arrangement::Edit::Setting { at, setting: Setting::Pin }`: one edit, with a `SettingsRef` for whose |
| `SetSectionNodeOverride`, `SetInstanceNodeOverride` | `arrangement::Edit::Setting { at, setting: Setting::StandIn }` |
| `AddEffect`, `RemoveEffect`, `MoveEffect` | `mixer::Edit::AddEffect`, `RemoveEffect`, `MoveEffect` |
| `UpdateEffect` | `mixer::Edit::Effect` with `EffectEdit::Rename`, `Bypass` or `Settings` |
| `AddRackModulator`, `RemoveRackModulator` | `mixer::Edit::AddModulator`, `RemoveModulator` |
| `UpdateRackModulator` | `mixer::Edit::Modulator` with `ModulatorEdit::Rename`, `Bypass` or `Trigger` |
| `AddRackModLink`, `RemoveRackModLink` | `mixer::Edit::AddLink`, `RemoveLink` |
| `PutDuck`, `RemoveDuck` | `mixer::Edit::PutDuck`, `RemoveDuck` |
| `SetParam` | `project::Edit::set(address, value)`, which builds the owner's edit |
| `PutModulation` | `modulation::Edit::Add`; for one that is held `Rename`, `Target` or `Node` |
| `RemoveModulation` | `modulation::Edit::Remove` |
| `SetTempo`, `SetTimeSignature`, `SetKey`, `SetHarmony`, `SetFeel`, `SetEndRule`, `SetBars`, `RenameProject`, `SetLiveTiming` | `song::Edit::Tempo`, `TimeSignature`, `Key`, `Harmony`, `Feel`, `End`, `Bars`, `Title`, `Timing` |
| `SetMacroValue` | `macros::Edit::Turn` |
| `PutMacro` | `macros::Edit::Add`; for one that is held `Rename`, `Bind` or `Unbind` |
| `RemoveMacro` | `macros::Edit::Remove` |

Checked against the old arms before they were deleted: resizing a curve keeps its value at the first step as its one point when every point falls off the end, and a Euclidean rhythm keeps its pulses and rotation within its steps; removing a rack sends what fed it to the master and ends the sends and ducks that named it; removing a lane ends the ducks it drove and stops the modulators it restarted.

Not carried over, with who called each:

| Was | Called by | Now |
|---|---|---|
| `diff_project_edits` (`material/diff.rs`, 413 lines) | Undo and redo, at `crates/app/src/controller/dispatch/playback/owner.rs:621`, so that a take records them as edits. Tests in `crates/session/src/take.rs:710-860`, `crates/eval/src/tests.rs:1311-1714`, `crates/eval/src/trace.rs:971`, `:1329` | Not in the model. It knew every field of a project a second time. How an undo reaches a take is decided at the session step: see "Undo" above |
| `Boundary::previous_and_upcoming`, and the late rule in `crates/session/src/performance.rs:311-327` | The performance | `Project::lands` |
| `Boundary::quantum`, `edit_label` | Nothing | Deleted |
| `Boundary::label`, `Boundary::parse` | `label`: `crates/app/src/view/overlays.rs:473`, `view/mod.rs:1009`, `controller/editor/song_props.rs:213`, `controller/dispatch/score/globals.rs:262`. `parse`: nothing | Wording is the workspace's; on the wire a boundary is a typed value |
| `check_control_warnings`, `ControlWarning`, `param_has_note_control`, `active_override_scopes`, `lane_root_nodes` | `src/main.rs:870` (`--check`), `examples/iron-circuit/build.rs:3073`, `examples/demo/build.rs:3782`, `crates/app/src/param_ops.rs:243-252`, `crates/eval/src/trace.rs:2006`, `:2030`, thirteen mentions in `crates/formats/src` | `Parts::note_controls`, `NoteControls::faults` and `locked` |
| `material/groove_nodes.rs` | Nothing in the tree. The app's `fork_groove` (`crates/app/src/controller/dispatch/material.rs:218`) calls a method that is gone | `material::groove::written`. The names of the nodes and the edits that add them are the session's |
| `Project::empty`, `Project::demo` | 522 mentions: app 348, gui 54, `tests/` 38, eval 26, host 26, session 11, formats 10, engine 4, sound 3, store 1, workspace 1 | `Project::titled(name)`, `Project::sketch()` |
| `domain.rs`: `EntityName`, `SongName`, `MixerName`, `MacroName`, `ProfileId` | Every named thing; `ProfileId` nothing | `cadence_notation::name::Name<N>` |
| `editor_period` | `crates/eval/src/evaluator.rs:1455`, `:1519`, `trace.rs:916`, `arrangement.rs:564`, `playhead.rs:132`, `playhead/clocks.rs:390`, and about fifteen places in the app | `Resolved.length` |
| `editor_step` | The app's views | The time taken modulo the length, where it is shown |
| `strictly_periodic_period` | `crates/app/src/view/arrange.rs:1401`, `controller/editor/navigation.rs:410`, `controller/dispatch/playback/sections.rs:457` | `Resolved.repeats`, with the period |
| `value_mode`, `value_mode_depth` | eval 12, app 12, formats 1 | Not carried over: a fact of the evaluator's one walk at step 4. See the smell row |
| `Inheritance`, `inheritance_in`, `plays_degree_notes` | `crates/eval/src/compile.rs:411`, `evaluator.rs:495`, `:555`, `crates/app/src/view/composition.rs:434`, `:503`, `:772`, `crates/workspace/src/subject.rs:339` | `Walk::takes`, a fold over `Body::carried()` for each node and scope, giving a `Taken` |
| `for_each_pointer`, `pointer_counts`, `is_inline_node`, `consumers`, `Consumer`, `node_in_use`, `placements_playing`, `lane_nodes`, `sheet_items`, `placements_on` | The app's views and editors | `Parts::readers`, `Graph::readers`, `Contents::items`, `Sheet::on` |
| `chain` | The app's material rack | A loop over `Body::main()` where the chain is shown |
| `derives_from`, `contains_material` | The app | `Graph::draws_on` |
| `DagWalkOptions`, `visit_note_dag_in` | The evaluator, the app | `Body::carried()` |
| `NodeValue`, `PreviewStep`, `PlacementSample` | `NodeValue`: eval 39, app 63, formats 11 | What the evaluator answers with: step 4 |
| `minimum_occupied_steps` | `crates/app/src/controller/dispatch/score/globals.rs:126`, `score/sections.rs:307` | Not carried over. The edit is tried, and one that would cut something off is refused with `Refused::PastEnd` naming it |
| `used_filter_groove_slots` | `crates/store/src/assets/bundle.rs:110`, `crates/app/src/controller/dispatch/playback/document/persistence.rs:352` | Not carried over: store and session, with the groove bank that is written at save |
| `validate_flags`, `prune_flags` | The session | The session's, with the live flags |
| `VERSION`, `validate_version` | Formats | Formats |
| `SheetEdits` (`extend_to`, `paste`, `move_block`) | Three places in the app | The authoring vocabulary, at the session |
| `lane_plays`, `lanes_share_a_rack` | Nothing | Deleted |
| `material/rack_edit_tests.rs` (two tests) | | Each claim is held elsewhere: links ending with their effect or modulator, one link per modulator and target, and a lane that is gone in `crates/sound/src/mixer/tests.rs` (`what_is_on_a_strip_is_put_there_and_taken_away_through_the_mixer`, `a_strip_is_whole_in_itself_or_is_not_made`, `a_lane_that_is_gone_drives_nothing`); ranges, steps, spellings and text in the golden parameter table; the diff round trip went with the diff |

Left out, each known:

- **Whether a curve ramps or holds once stages have moved it**, and **what a node takes from outside**: the evaluator's walk.
- **The round trip of a forked groove** (the material compiles to the groove's own pattern) is an evaluator test.

**What a section and an instance set (built in `cadence-model`, 2026-12-14).** Step 3 (g), last.

- **One value.** `Settings { conductor, stand_ins, pins }` is what a section, or one instance of it, sets for as long as it plays. `Section` and `Instance` each hold one beside their sheet. `Settings::apply(Setting)` is the one place a setting is written.
- **One name.** `SettingsRef { Section, Instance }` names whose settings. It cannot name the song, which stands nothing in and holds nothing; `SheetRef` still names three sheets, and a `SettingsRef` converts to the sheet of what it names.
- **One edit.** `arrangement::Edit::Setting { at, setting }`. `section::Edit` is `Rename` and `Length`; `InstanceEdit` is `Section` and `Start`.
- **One address.** `ContextParam::Conductor { at, param }` reaches a tempo or a feel, in place of a variant for a section and one for an instance.
- **One walk.** `Contents::settings()` tells of every section's and then every instance's; `settings_of(at)` finds one. The readers of a node, the drivers of a target, forgetting a node, forgetting a pin and reading another node all go through them.
- **Who is named by it:** `arrangement::Reader::Harmony` and `StandIn`, `Driver::Pins`, `Refused::StandIn`, `StoodIn` and `Pinned`.
- **A sheet's public door only adds.** `Sheet::add` refuses an identity it holds and an overlap; `replace`, which puts a changed item back, is visible to the arrangement alone.

Nothing in what a song may hold or how it reads changes with this.

**The arrangement (built in `cadence-model`, 2026-12-14).** What changes, each a declared change:

- **The song's placements are items on the song's sheet**, each naming its lane, as a section's items already did. The saved shape changes with it, at the formats step.
- **Names:** `Placement` and `Item` are `Item` with `Play`; `PhaseMode` is `Phase`; `Launchable` is `Launch`; `SectionInstance` is `Instance`; `VoiceSlots` and `ConductorSlots` are `VoiceContext` and `ConductorContext`; node overrides are `StandIns`.
- **A node set to stand in for itself is read as itself.** It was refused.
- **A change of several steps is checked at its end**, not after each step.
- **Lane and section names are names**: trimmed, never blank.
- **What needs the rest of the project is not checked here**: that a lane's rack can be played, that an item's node yields notes, that a harmony is a degree curve, that stand-ins are of one kind and leave the graph whole, and that everything fits the song's length. `Project` checks those.

**The material graph (built in `cadence-model`, 2026-12-14).** What changes, each a declared change:

- **A time scale's two numbers and an every's interval are settings like the others**, with a range and a step from the one specification. They could be nudged before only through a special case (and a time scale's divisor not at all). They are marked structural: an edit sets them, nothing drives them.
- **A gate length reads `1/4` as four steps**, as an effect's time already does.
- **A period too long to count is refused.** A time scale used to carry on with a saturated number.
- **Refusals are values.** A malformed node, a mistyped graph and a refused change are `Malformed`, `Mistyped` and `Refused`; no sentence is composed in the model.
- **A node's name is a name or nothing.** A blank one could be stored before and was read as none.

**Still open**

- **Three changes in the address layer wait for the owner's word** (marked in "Addresses, macros, modulations and pins" above): a marker is pinned through a macro; an instance's tempo and feel have an address; one macro turns a target.
- **How an address learns a sample's length.** A marker is measured against a loaded sample, and `sound` takes the length as an argument. Whoever resolves a `MarkerRef` for a view, a nudge or an automation lane has to have it: the session's sample bank knows, the model does not.
- **One identity for a piece of audio.** A sampler's file, a take's recording and an audio node should name audio the same way. To settle in the model step, before the audio node exists.
- **Plain audio as material.** Decided and scheduled (see "Decisions on record"). Open inside it: what a ratchet does to audio, and whether a rack with an instrument that is also played audio mixes the two before its inserts (the sketch assumes so).
- **One measure of musical time.** `cadence_music::time` defines a grid of 960 ticks to the quarter note (240 to the step), and the owner expected the engine to count in it. It does not: the constants are used only by the phrase editor, to name durations (`crates/app/src/controller/dispatch/group/phrase.rs:117-447`). A note is a whole step plus an `f32` fraction of a step, its gate is `f32` steps, and the compiled score carries the same. So there are two measures, and the exact one is the one nothing plays from. Exact ticks would end float drift and make a reversed or scaled time land exactly; against that, swing and time-scale produce times off any grid (18% swing is 43.2 ticks), and moving notes onto ticks changes renders. To decide at the evaluator step, against the golden compiled scores. Whatever is chosen, notes and audio regions use the same one.
- **Solo, with one kind of rack.** `Mixer` has no solo yet and `LiveFlags` only records which racks are soloed; the rule is the engine step's to build, and this is what it is to be, for the owner to confirm.
  - *As found* (`crates/engine/src/mix_engine.rs:1206-1208`, `:1293-1336`, `:1609-1613`, `:2169-2206`, `:2854`), three rules by role. (1) If any rack that is not a return is soloed, a voice or bus rack sounds only if it is soloed, or it outputs through a soloed bus, or it is a bus a soloed rack outputs through. (2) A return sounds unless it is muted, so it carries what the sounding racks send it. (3) If any return is soloed and not muted, every other return is silent and nothing reaches the master except through a return: the dry sound is cut for every rack, soloed or not.
  - *What the three add up to when both kinds are soloed:* a voice and a return soloed together give only that voice's sound through that return. The voice's own dry sound is cut by (3), though it is soloed, and the other voices' sound through the return is cut by (1). Every other pair of solos adds: two voices soloed are both heard.
  - *By routing, with no roles:* with anything soloed, the master hears only what passes through a soloed rack on its way; and soloing a rack solos what outputs into it. A muted rack passes nothing on. Said of one connection, an output or a send from X into Y carries sound when a soloed rack leads to X or Y leads to a soloed rack. This gives (1) and (2) as they are: a soloed voice is heard with its sends, a soloed bus with its members and their sends, and a rack nothing soloed leads to is silent. It gives (3) for a return soloed alone: what is sent to it passes through it, and the dry sound of what sends does not.
  - *The one difference:* a voice and a return soloed together are both heard, the voice whole and the return with everything sent to it, as any other two solos add. To hear one voice through one return alone, as the found rule gives, would then take muting the voice's output, which no rack has; say if that is a thing done on purpose.
  - *Where it is decided:* in `cadence-sound`, as a function of the mixer's routing and the flags that says which connections carry, read by the engine and by whatever draws a strip as silenced. The engine holds no rule of its own (target table). Lane solo is the evaluator's and is unchanged. The stem renders solo lanes, so they do not pin this; the engine's own tests of it are rewritten with the mixer engine.
- **A strip for a zone.** A kit is one rack whose drums are zones with a gain and a pan and no sends or inserts, so one drum cannot be sent to a reverb alone. The same strip at the zone's level would answer it. Not decided; a new capability.
- **Undoing a change that moved a neighbour.** Storing a sampler's loop mode can release one-shot and move the loop's end. The inverse of that edit has to restore all three, so the model's edit carries the settings before, not the one value.
- **Parameter slots on the audio thread.** `ModuleParam::id()` and `from_slot()` are gone with the bespoke macro; a parameter's index is `to_index()`. The engine's use of slots is unread.

- Where persisted data that is not the project is defined: take data, a MIDI profile and user settings. `formats` must be able to name them and may not depend on `session`, where their logic lives. Options: plain data modules in `model`, or a small crate beside it.

- **What each responder lets through.** The sketch's drag keeps the pointer and `Esc` and passes everything else; its preset browser keeps the keyboard and pointer, refuses other commands, and passes the transport, the controller and a client's changes. Each is one match in one handler. They are decided lens by lens, by using the editor, when each is rebuilt.
- **What a take stores for a trial.** It records each revision in time, as today. A proposal replaces the one before it, so a proposal that is not absolute (a drag that copies) cannot be replayed as plain successive edits. The take needs to know which trial an entry belongs to.
- **The engine's full vocabulary.** The sketch has rows, columns, tiles and shedding. Still to design from what the lenses need: dock, grid, scroll (which also reports what is visible, replacing the measurement pushed back today), layers for overlays, minimum and maximum on a filling node, and minimum hit sizes. Measured in `crates/gui/src/decks/` (grep counts, tests excluded, not counting 0.0, 0.5, 1.0 and 2.0): 4,470 float literals with 291 distinct values, 311 comparisons of a width or height against a literal, 59 named `f32` constants. The helpers to formalise are `HStack`, `VStack`, `Dock` and `SheddingRow` in `crates/gui/src/widgets/layout_stack.rs` and the seven `SpaceTokens` in `crates/gui/src/metrics.rs:99`.
- **Converting the lenses.** The cut moves each lens's painter intact as one canvas leaf, verified by screenshot hash. Lenses then convert one at a time, and each is checked by eye at 85%, 100% and 150% and in both themes, since pixels will move.
- **How much of the deck painters is shared.** `crates/gui/src/widgets/` is 4,643 lines and `crates/gui/src/decks/` is 38,424. Which parts of the decks recur and become leaf widgets, and which are one-off canvases, is not yet measured.
- **A controller knob has no release.** A sweep should be one undo entry. With layers the session can hold a hand per knob and let go when the knob has been still. The sketch commits each message.
- **Routing a trial to a second output.** A cue output (on the roadmap, not scoped) would hear a version of the song other than the one playing. The document already holds both versions; which output hears which is the engine's routing. Not designed.
- **Wording of recorded changes.** Takes store a label string with each change (`crates/formats/src/dto/take.rs:161`). If the workspace owns wording, the Take lens words a change when it shows it and the file stores none.
- **The authoring vocabulary.** About 150 song operations become functions in the model that return a change. The sketch shows only the raw form, `Event::Change`.
- **Two edits for one thing.** The wire and MIDI set tempo with `Edit::SetTempo`; Song Properties writes `ParamRef::Song { Tempo }`. Settled in the model 2026-12-14: tempo is `song::Edit::Tempo`, and `project::Edit::set(Address::Song(Tempo), v)` builds that same value. The two callers meet it when the workspace and the wire are rebuilt.
- **Work that outlives a failed write.** An audio recording or a take stays in memory when its file cannot be written, and the user retries (guide pages 6 and 7). The session holds it; the store returns a typed error; the workspace offers the retry.
- **A dialog's answer.** A dialog is opened by a responder that wants an answer. The opener reads the answer from the dialog when it closes; nothing is sent. Not sketched.
- **Paging and scroll.** The scene reports what it measured and the workspace reads it on the next input, as `apply_pane_metrics` does today.
- **Native file dialogs.** Not sketched.

## Audio reference

Rendered from `191bc75b` on 2026-12-13 with a release build, 48 kHz, isolated config, `--sample-roots-only`. No step failed.

- Every example project in full (9), stems for `demo` and `iron-circuit` over 16 bars, each factory kit through `--render-kit` twice, and the `audition` example's listening passages.
- The two kit runs are byte-identical, and all 38 rendered kit samples are byte-identical to the committed `factory-samples`.
- The `demo` render is byte-identical between the debug and release builds.
- Hashes are a same-host oracle. `docs/verification.md` allows one PCM16 code of rounding across hosts, so they are not a CI test.
- The 202 audition files are byte-identical across two runs.
- Both example takes replayed over their projects (`--take … --take-tail-bars 2 --render`) are byte-identical across two runs: `fivefold-live-set` `b5e3a6e896a20552…`, `meridian-lead` `0a3441092b8e664d…` (sha256, first 16 digits).
- Manifest digest (sha256 of the table below as tab-separated `hash size path` lines): `79ed58ed6afaeddcce5883e43970db783ff360f712578b75751018a17c0e24cc`.

The recipe is `baseline/audio.sh <checkout> <output directory>`.

<details><summary>403 files</summary>

| sha256 | bytes | file |
|---|---|---|
| `6b2849b29276a46f5417e6a22b715dd8954381330088ada258f253b0d66f9628` | 743268 | `audition/sounds/current/acid-303/audio.wav` |
| `8afb3bbca8ddc81c3992065c97f169c0ced0d87702bde219633a248edbab8d92` | 8477 | `audition/sounds/current/acid-303/project.json` |
| `c4f7199f2187533cf617a52c4268dbbbf212a571dec4599477c36fe921f980e9` | 1707 | `audition/sounds/current/acid-303/report.json` |
| `2b36cf04b6bf059625353782a8895d86dbacd3e6105a6a38473728431949bb9d` | 743268 | `audition/sounds/current/brass-pad/audio.wav` |
| `40d1dcac8b25b2ce44fa1a6642856f899d21c3e2a7fd114b1e0f8abac53f5607` | 10560 | `audition/sounds/current/brass-pad/project.json` |
| `b87fc30ba754e2d5714a486cfea95a007e81dc7b56772d4a8ca1d40f065ce680` | 1708 | `audition/sounds/current/brass-pad/report.json` |
| `fb2372096b180392c68235fab8eac8d2c6e03926ed957554f1e825dfa941db01` | 743268 | `audition/sounds/current/closed-hat/audio.wav` |
| `65ac4dd50dfd7acb1d354d2f420d42369f3f40737822c6b8d1880eafc515e475` | 6490 | `audition/sounds/current/closed-hat/project.json` |
| `302beb30aab8b9a8905751faf647aa21d4aadf485b0c50c8aec5719879581a15` | 1710 | `audition/sounds/current/closed-hat/report.json` |
| `4ac17116782bc9cbcaf9cdd8cf6ac98767d986ea2b5f0c3d29efe79197384e9b` | 743268 | `audition/sounds/current/edm-kit-seventh/audio.wav` |
| `f7535417da9b2ecbd6d1031c698e8a8a14ff0a7fdae2856fa11e2b087f9e748e` | 40272 | `audition/sounds/current/edm-kit-seventh/project.json` |
| `09acc6831f24e45537303c11ad6af44c07e39f2e4223380270e1e28acc8d7c1e` | 2562 | `audition/sounds/current/edm-kit-seventh/report.json` |
| `bff874abda8d5643df7d137f7755baafb617a743947b89eeafb4d9c4b8f3952f` | 34138 | `audition/sounds/current/edm-kit-seventh/samples/01-bd.wav` |
| `aa804dd2a1aedcf753d684cba944627306c2732ebabc6b9cdf799b9ce9ce2254` | 29644 | `audition/sounds/current/edm-kit-seventh/samples/02-sd.wav` |
| `07435ffb2a80aa4fda25d7d204935ae7d2f2c86bd809e6bfafc141da5d074ddb` | 32948 | `audition/sounds/current/edm-kit-seventh/samples/03-lt.wav` |
| `82b1f829c75e45dad28d4bbddd605ebc21e83fac8a82031630c99b6d171a0436` | 24710 | `audition/sounds/current/edm-kit-seventh/samples/04-mt.wav` |
| `fb87c722da3bca01e5f68accd84f7aa4067c4bf4e91039eff687369affd6bf50` | 19988 | `audition/sounds/current/edm-kit-seventh/samples/05-ht.wav` |
| `1f05451a8fb32388f8fb2515940bec1372139d3b815cba5fca02b9499e094c73` | 2882 | `audition/sounds/current/edm-kit-seventh/samples/06-rs.wav` |
| `3975692b32adc5d0ab498988c7bb85d5b6a3cc17fa00ce6d15a14dbfba93b42d` | 6826 | `audition/sounds/current/edm-kit-seventh/samples/07-ch.wav` |
| `0f4ac1dee7a9cc3dfb831030b9edca5850d2fb32c7ffe54a00ddf3014773a272` | 32048 | `audition/sounds/current/edm-kit-seventh/samples/08-cp.wav` |
| `817e31b943964b5d846631fcb5f6234681ca91e5a364d63fb462419ab6386b50` | 138262 | `audition/sounds/current/edm-kit-seventh/samples/09-cr.wav` |
| `8a7e25b3d0aea5289f9ed00f855ad17a885a0152558c8e058b56c2e8cd860a84` | 95694 | `audition/sounds/current/edm-kit-seventh/samples/10-rd.wav` |
| `e263b7d2ab91a36844bb11181b9325cebf8b168981f194f6df832b1b759a2824` | 30538 | `audition/sounds/current/edm-kit-seventh/samples/11-oh.wav` |
| `4bc133875d62e270330471647952834139969a317bcb7b15653b30ce7625765d` | 743268 | `audition/sounds/current/edm-kit-synth-seventh/audio.wav` |
| `4f949f9ad731f0dd1fb3b63d58c78cf45740273b7112a11386385aad8c2dadb5` | 108825 | `audition/sounds/current/edm-kit-synth-seventh/project.json` |
| `18dfa64fdd0dac6686105e841c02f553fe915d610b6963d9231eb9c32ea2f836` | 2566 | `audition/sounds/current/edm-kit-synth-seventh/report.json` |
| `650296cbbd4dac35154e6faa2158cedc720ebc6b4ebcb67b8bd517e866f036c3` | 743268 | `audition/sounds/current/edm-kit-synth-triad/audio.wav` |
| `196bf8cd284db964487dcd1d19eba96c8772157a475d34175c55a12df27eb12d` | 108331 | `audition/sounds/current/edm-kit-synth-triad/project.json` |
| `339bd142f8b321635e4ed65c025adfc84617ea227cc713aba5dda91a132a4f1e` | 2568 | `audition/sounds/current/edm-kit-synth-triad/report.json` |
| `6c97d04aa7a6b2c0f161bf60dfadbcd12bfcc8c3a0a668b5d58cef1e077a900e` | 743268 | `audition/sounds/current/edm-kit-synth/audio.wav` |
| `48a6ca9390e9b54e02c8dbf83be62381b671059f1a01959b12b5aa18a09f6501` | 90450 | `audition/sounds/current/edm-kit-synth/project.json` |
| `51ca6e8b8e66a602d13a82c2197421138fa606beb9d128bbc816cf7b665a7eb4` | 1711 | `audition/sounds/current/edm-kit-synth/report.json` |
| `a0989cb07015ef0a7a7e24077c2cabd7d870e880fbae04438694e8c11550e083` | 743268 | `audition/sounds/current/edm-kit-triad/audio.wav` |
| `e6c83dccae56a7794646f4d5886e1b4b301a4713a740233df598879a3ba48f52` | 39778 | `audition/sounds/current/edm-kit-triad/project.json` |
| `499d442a6697e87ab2041121142e28292c2b44eebbe057870c85298e8d9302dc` | 2571 | `audition/sounds/current/edm-kit-triad/report.json` |
| `bff874abda8d5643df7d137f7755baafb617a743947b89eeafb4d9c4b8f3952f` | 34138 | `audition/sounds/current/edm-kit-triad/samples/01-bd.wav` |
| `aa804dd2a1aedcf753d684cba944627306c2732ebabc6b9cdf799b9ce9ce2254` | 29644 | `audition/sounds/current/edm-kit-triad/samples/02-sd.wav` |
| `07435ffb2a80aa4fda25d7d204935ae7d2f2c86bd809e6bfafc141da5d074ddb` | 32948 | `audition/sounds/current/edm-kit-triad/samples/03-lt.wav` |
| `82b1f829c75e45dad28d4bbddd605ebc21e83fac8a82031630c99b6d171a0436` | 24710 | `audition/sounds/current/edm-kit-triad/samples/04-mt.wav` |
| `fb87c722da3bca01e5f68accd84f7aa4067c4bf4e91039eff687369affd6bf50` | 19988 | `audition/sounds/current/edm-kit-triad/samples/05-ht.wav` |
| `1f05451a8fb32388f8fb2515940bec1372139d3b815cba5fca02b9499e094c73` | 2882 | `audition/sounds/current/edm-kit-triad/samples/06-rs.wav` |
| `3975692b32adc5d0ab498988c7bb85d5b6a3cc17fa00ce6d15a14dbfba93b42d` | 6826 | `audition/sounds/current/edm-kit-triad/samples/07-ch.wav` |
| `0f4ac1dee7a9cc3dfb831030b9edca5850d2fb32c7ffe54a00ddf3014773a272` | 32048 | `audition/sounds/current/edm-kit-triad/samples/08-cp.wav` |
| `817e31b943964b5d846631fcb5f6234681ca91e5a364d63fb462419ab6386b50` | 138262 | `audition/sounds/current/edm-kit-triad/samples/09-cr.wav` |
| `8a7e25b3d0aea5289f9ed00f855ad17a885a0152558c8e058b56c2e8cd860a84` | 95694 | `audition/sounds/current/edm-kit-triad/samples/10-rd.wav` |
| `e263b7d2ab91a36844bb11181b9325cebf8b168981f194f6df832b1b759a2824` | 30538 | `audition/sounds/current/edm-kit-triad/samples/11-oh.wav` |
| `13dc2949d893ca5ba3de29592cbf27c6ebe8c497f8d73de7fe70c1e19ace5455` | 743268 | `audition/sounds/current/edm-kit/audio.wav` |
| `bec38b93142c3e2278c54a73b40c9d3d3ab3759a2a5abdefa9ba320e2bfd8a9b` | 21897 | `audition/sounds/current/edm-kit/project.json` |
| `5ae11b02705b99f3f609b7089db888b1a6f5b5e3df8428f609d4b3e5bbe59ead` | 1717 | `audition/sounds/current/edm-kit/report.json` |
| `bff874abda8d5643df7d137f7755baafb617a743947b89eeafb4d9c4b8f3952f` | 34138 | `audition/sounds/current/edm-kit/samples/01-bd.wav` |
| `aa804dd2a1aedcf753d684cba944627306c2732ebabc6b9cdf799b9ce9ce2254` | 29644 | `audition/sounds/current/edm-kit/samples/02-sd.wav` |
| `07435ffb2a80aa4fda25d7d204935ae7d2f2c86bd809e6bfafc141da5d074ddb` | 32948 | `audition/sounds/current/edm-kit/samples/03-lt.wav` |
| `82b1f829c75e45dad28d4bbddd605ebc21e83fac8a82031630c99b6d171a0436` | 24710 | `audition/sounds/current/edm-kit/samples/04-mt.wav` |
| `fb87c722da3bca01e5f68accd84f7aa4067c4bf4e91039eff687369affd6bf50` | 19988 | `audition/sounds/current/edm-kit/samples/05-ht.wav` |
| `1f05451a8fb32388f8fb2515940bec1372139d3b815cba5fca02b9499e094c73` | 2882 | `audition/sounds/current/edm-kit/samples/06-rs.wav` |
| `3975692b32adc5d0ab498988c7bb85d5b6a3cc17fa00ce6d15a14dbfba93b42d` | 6826 | `audition/sounds/current/edm-kit/samples/07-ch.wav` |
| `0f4ac1dee7a9cc3dfb831030b9edca5850d2fb32c7ffe54a00ddf3014773a272` | 32048 | `audition/sounds/current/edm-kit/samples/08-cp.wav` |
| `817e31b943964b5d846631fcb5f6234681ca91e5a364d63fb462419ab6386b50` | 138262 | `audition/sounds/current/edm-kit/samples/09-cr.wav` |
| `8a7e25b3d0aea5289f9ed00f855ad17a885a0152558c8e058b56c2e8cd860a84` | 95694 | `audition/sounds/current/edm-kit/samples/10-rd.wav` |
| `e263b7d2ab91a36844bb11181b9325cebf8b168981f194f6df832b1b759a2824` | 30538 | `audition/sounds/current/edm-kit/samples/11-oh.wav` |
| `3c0a325d19c42958f1db17eb6b7b18f0932ec1297ff796695f7c9ebaafcf7cfa` | 743268 | `audition/sounds/current/kick/audio.wav` |
| `967beb83bf0c27d330c2634087e0161a19326de79ab74de5b9f2f74907febcaf` | 11130 | `audition/sounds/current/kick/project.json` |
| `ea62d0bb6a003e3266a0eda58bbc5920a4f5ed15b1b86028011c29ce913f00c3` | 1703 | `audition/sounds/current/kick/report.json` |
| `2a54d9ed3a2dba884a1127e9071c356b9ef5ee6fe7b794b8295342645eaf400a` | 743268 | `audition/sounds/current/open-hat/audio.wav` |
| `1c15eb9b10befa78c515bc02812bb42f1e865943180d46e8d868771d5ab78240` | 6487 | `audition/sounds/current/open-hat/project.json` |
| `3496d26e29326b03fcc3ca92215461bbd77c2270526576bfebbe48ee7049ea60` | 1701 | `audition/sounds/current/open-hat/report.json` |
| `8126eaf59a9d2d91d1a774f62c1facf81d0204d622c4cd24de137a20f9ca0ce8` | 743268 | `audition/sounds/current/pluck/audio.wav` |
| `06cf1333fc3a0d0b21d58c4332904093b642167c0ed344f327a667ba7b3f4868` | 11483 | `audition/sounds/current/pluck/project.json` |
| `bc3d13cf6dbbf2ab4547f17e8fc5445bdfb6cb3b82a4469b33fa9fc7d48f6857` | 1576 | `audition/sounds/current/pluck/report.json` |
| `b22ef19491c3d54d72f13eae578e87392e64b71e912b1e8b35c809d4b8e25a4e` | 743268 | `audition/sounds/current/pulse-lead/audio.wav` |
| `b99c699139a237cde52490f71d700e0376de347075988f76ae13bacda028c60e` | 12057 | `audition/sounds/current/pulse-lead/project.json` |
| `e030e05fbdf83169daa5a55b6779b7a40d2968a602159e81a6468f1bbe913334` | 1714 | `audition/sounds/current/pulse-lead/report.json` |
| `7a166fb58b06c31073d1de3ab012d0e4eff857844ede2d2b9837e602f76a8892` | 743268 | `audition/sounds/current/reese/audio.wav` |
| `adca7e55922d4237581a07f73df7a6ddb8abd970b2e3c59e6fde413c46dbc5df` | 11175 | `audition/sounds/current/reese/project.json` |
| `61f8d0944370350ac5880b36fa11df7f48787070b6d4a57d1dd0782ef07519bb` | 1710 | `audition/sounds/current/reese/report.json` |
| `7cde02140dd8adcb2c8ed0b96b32d56dd14fae4dbec00563a7fd31aba445b171` | 743268 | `audition/sounds/current/snare/audio.wav` |
| `e16a33a19031a70d5035d9514cd0e1f553c0cda96329f0769306e7d22a179954` | 11142 | `audition/sounds/current/snare/project.json` |
| `3feca0259aaa68728122a60b101feef22d58787aeb63b7ee03455116fe40c5d8` | 1711 | `audition/sounds/current/snare/report.json` |
| `bc289e1f253fedb798957e518f3ae840187f283394f01bba94139e9d8e6330e1` | 743268 | `audition/sounds/current/sub-bass/audio.wav` |
| `26f8830f14dede472cb7a84b64f4041e38528b6f3ff3b887e21c0f036268c261` | 8807 | `audition/sounds/current/sub-bass/project.json` |
| `99a03debce8804483bf48f31c9704366e37b3513dadbe734b08a6aaca65c155d` | 1707 | `audition/sounds/current/sub-bass/report.json` |
| `49ad5b3b832e41efacd148543d990919bd0c45e569bacc3e22eef1759eb4d09b` | 743268 | `audition/sounds/current/tr-808-seventh/audio.wav` |
| `c64abeb8a27792491d5b3a43c07807250be65286cf7c58c5d008b7f3d5b14698` | 48595 | `audition/sounds/current/tr-808-seventh/project.json` |
| `39a6fe3597969995705e75b03d54f793b5d82cfc9ae961d23270ab670525e163` | 2563 | `audition/sounds/current/tr-808-seventh/report.json` |
| `10a306af7426ebb60f58dea9ea636b7c0a03ef784383814d4491ac54e5e7f9cb` | 140476 | `audition/sounds/current/tr-808-seventh/samples/01-bd.wav` |
| `1d9fab3caf98c19edb2954732af61e8127ebb75b728ba37b3e0a006fa013a4fd` | 20948 | `audition/sounds/current/tr-808-seventh/samples/02-sd.wav` |
| `b676d656f5c5d014422f13d5141294dcf3bc28f78935f5c7c790d72949fef769` | 56474 | `audition/sounds/current/tr-808-seventh/samples/03-lt.wav` |
| `43dd86c48b520e5a3a1cbeb34b99c1d7202fbfa72ce2949d89ac0b2b2b378b52` | 37274 | `audition/sounds/current/tr-808-seventh/samples/04-mt.wav` |
| `81aa2a94ce7c4de4c8133ac64379fe4552c58f4ef38a145490b41eda4563f751` | 30074 | `audition/sounds/current/tr-808-seventh/samples/05-ht.wav` |
| `473a677a495a7da8623d1fbb6724812d4f1df4a5971893cf2a71cb4458fd8440` | 1974 | `audition/sounds/current/tr-808-seventh/samples/06-rs.wav` |
| `5b96c82ab2876935cc56660b4031fc40a58aa77628679e945d659f6a2e3581ac` | 6796 | `audition/sounds/current/tr-808-seventh/samples/07-ch.wav` |
| `962b3d170d17ad902d4116c41ee3ec77356e74384240390d630d70a00783670f` | 79566 | `audition/sounds/current/tr-808-seventh/samples/08-cp.wav` |
| `97f936aaa817c440e86bb5e5a584ac494f1216097a7a2387438491df5d326b51` | 52452 | `audition/sounds/current/tr-808-seventh/samples/09-cb.wav` |
| `7c3432ffa5c27d3af676ae719701ded036844772b864c45016f840c6c1e42783` | 206838 | `audition/sounds/current/tr-808-seventh/samples/10-cy.wav` |
| `bd40ff9284dd52e70ae812fd20bd9062e251b6b8ee43eba9ea102c0a16a9cc4a` | 54854 | `audition/sounds/current/tr-808-seventh/samples/11-oh.wav` |
| `892c25c3ec05186a3a5306a14e8676fded5a38e4ee0430cb8d185048f0a6b470` | 49278 | `audition/sounds/current/tr-808-seventh/samples/12-lc.wav` |
| `ec16e4ff5fb3ecf79e6d455aa5edb3d305753d9e8fdcd7dcdbe0a02c9fab2605` | 27200 | `audition/sounds/current/tr-808-seventh/samples/13-mc.wav` |
| `1080488e0f298cb46245d157c690c5547fbd7889ad5fcffa2b19b286471e8a19` | 24296 | `audition/sounds/current/tr-808-seventh/samples/14-hc.wav` |
| `70f6701c4a0c148f6b351b590a1ff364e870590dbed6aa905343860db7110c63` | 5876 | `audition/sounds/current/tr-808-seventh/samples/15-cl.wav` |
| `71ae0ce4575e9793a9e4a5f23f0429bd70a8b5f8a12d41bb165f4df7acd34921` | 4564 | `audition/sounds/current/tr-808-seventh/samples/16-ma.wav` |
| `e9a31953a31bef27d712b69f52d6ba05f69045245dd24bb6b36ac23f1b765228` | 743268 | `audition/sounds/current/tr-808-synth-seventh/audio.wav` |
| `c3b6e225f594d0e072a79109d239d55972446656ecbf19db16b120e5cf79417f` | 121537 | `audition/sounds/current/tr-808-synth-seventh/project.json` |
| `8c3d3b39d0a94aabfc047528dd31052b98379c40adf44ae9efd270dec22e3164` | 2555 | `audition/sounds/current/tr-808-synth-seventh/report.json` |
| `96bec469afdac14533bc6822c4b1437c84efeb93882a82c426eb0d3b7032b2f3` | 743268 | `audition/sounds/current/tr-808-synth-triad/audio.wav` |
| `918a7f2acf66f9bdd6ff1afb6103c5591fb182251ef906c20a774110a41b80f8` | 121043 | `audition/sounds/current/tr-808-synth-triad/project.json` |
| `38494b5bf5252a8995146579503e3a2032382c4214553571efbdfa80fb6a8e71` | 2563 | `audition/sounds/current/tr-808-synth-triad/report.json` |
| `9cdeeb8027afd6925a85a0beb5c3efd6c0f49b4f513f42f8995f9775cc3c14a9` | 743268 | `audition/sounds/current/tr-808-synth/audio.wav` |
| `1ab13164bfe086ea948a2d467ba2c22304198dbca3bb81e2a9089d51316b404e` | 103160 | `audition/sounds/current/tr-808-synth/project.json` |
| `8d71a375b70e473542be01c1ff0c21fcca1d71a0ab06d7038f831e4401f82cf3` | 1713 | `audition/sounds/current/tr-808-synth/report.json` |
| `775ff1aaacd6b7f35df195ba2d84774ae14b5685203ea04f647c13d1cb082001` | 743268 | `audition/sounds/current/tr-808-triad/audio.wav` |
| `3425af00db0d2ee6b9820082cc6f0fb84e0050e0b0685924bf0b2d4467844198` | 48101 | `audition/sounds/current/tr-808-triad/project.json` |
| `2f9eac3b1372f953079d89abf0719b6c8060e328c4b956a4ef3dd4a9d88e7223` | 2566 | `audition/sounds/current/tr-808-triad/report.json` |
| `10a306af7426ebb60f58dea9ea636b7c0a03ef784383814d4491ac54e5e7f9cb` | 140476 | `audition/sounds/current/tr-808-triad/samples/01-bd.wav` |
| `1d9fab3caf98c19edb2954732af61e8127ebb75b728ba37b3e0a006fa013a4fd` | 20948 | `audition/sounds/current/tr-808-triad/samples/02-sd.wav` |
| `b676d656f5c5d014422f13d5141294dcf3bc28f78935f5c7c790d72949fef769` | 56474 | `audition/sounds/current/tr-808-triad/samples/03-lt.wav` |
| `43dd86c48b520e5a3a1cbeb34b99c1d7202fbfa72ce2949d89ac0b2b2b378b52` | 37274 | `audition/sounds/current/tr-808-triad/samples/04-mt.wav` |
| `81aa2a94ce7c4de4c8133ac64379fe4552c58f4ef38a145490b41eda4563f751` | 30074 | `audition/sounds/current/tr-808-triad/samples/05-ht.wav` |
| `473a677a495a7da8623d1fbb6724812d4f1df4a5971893cf2a71cb4458fd8440` | 1974 | `audition/sounds/current/tr-808-triad/samples/06-rs.wav` |
| `5b96c82ab2876935cc56660b4031fc40a58aa77628679e945d659f6a2e3581ac` | 6796 | `audition/sounds/current/tr-808-triad/samples/07-ch.wav` |
| `962b3d170d17ad902d4116c41ee3ec77356e74384240390d630d70a00783670f` | 79566 | `audition/sounds/current/tr-808-triad/samples/08-cp.wav` |
| `97f936aaa817c440e86bb5e5a584ac494f1216097a7a2387438491df5d326b51` | 52452 | `audition/sounds/current/tr-808-triad/samples/09-cb.wav` |
| `7c3432ffa5c27d3af676ae719701ded036844772b864c45016f840c6c1e42783` | 206838 | `audition/sounds/current/tr-808-triad/samples/10-cy.wav` |
| `bd40ff9284dd52e70ae812fd20bd9062e251b6b8ee43eba9ea102c0a16a9cc4a` | 54854 | `audition/sounds/current/tr-808-triad/samples/11-oh.wav` |
| `892c25c3ec05186a3a5306a14e8676fded5a38e4ee0430cb8d185048f0a6b470` | 49278 | `audition/sounds/current/tr-808-triad/samples/12-lc.wav` |
| `ec16e4ff5fb3ecf79e6d455aa5edb3d305753d9e8fdcd7dcdbe0a02c9fab2605` | 27200 | `audition/sounds/current/tr-808-triad/samples/13-mc.wav` |
| `1080488e0f298cb46245d157c690c5547fbd7889ad5fcffa2b19b286471e8a19` | 24296 | `audition/sounds/current/tr-808-triad/samples/14-hc.wav` |
| `70f6701c4a0c148f6b351b590a1ff364e870590dbed6aa905343860db7110c63` | 5876 | `audition/sounds/current/tr-808-triad/samples/15-cl.wav` |
| `71ae0ce4575e9793a9e4a5f23f0429bd70a8b5f8a12d41bb165f4df7acd34921` | 4564 | `audition/sounds/current/tr-808-triad/samples/16-ma.wav` |
| `282f3672f5be11c404cc476a3044eb88da5848b2c9f6492aa262c8490522b8d6` | 743268 | `audition/sounds/current/tr-808/audio.wav` |
| `4ba0ace4b32d0e826c65f989297aed77e1da2358ab295f603e17410338552251` | 30218 | `audition/sounds/current/tr-808/project.json` |
| `43b527d5b8ada1f2b7eef3c4357f0055d7b2dbf38420a3fd990a01911cb44be6` | 1706 | `audition/sounds/current/tr-808/report.json` |
| `10a306af7426ebb60f58dea9ea636b7c0a03ef784383814d4491ac54e5e7f9cb` | 140476 | `audition/sounds/current/tr-808/samples/01-bd.wav` |
| `1d9fab3caf98c19edb2954732af61e8127ebb75b728ba37b3e0a006fa013a4fd` | 20948 | `audition/sounds/current/tr-808/samples/02-sd.wav` |
| `b676d656f5c5d014422f13d5141294dcf3bc28f78935f5c7c790d72949fef769` | 56474 | `audition/sounds/current/tr-808/samples/03-lt.wav` |
| `43dd86c48b520e5a3a1cbeb34b99c1d7202fbfa72ce2949d89ac0b2b2b378b52` | 37274 | `audition/sounds/current/tr-808/samples/04-mt.wav` |
| `81aa2a94ce7c4de4c8133ac64379fe4552c58f4ef38a145490b41eda4563f751` | 30074 | `audition/sounds/current/tr-808/samples/05-ht.wav` |
| `473a677a495a7da8623d1fbb6724812d4f1df4a5971893cf2a71cb4458fd8440` | 1974 | `audition/sounds/current/tr-808/samples/06-rs.wav` |
| `5b96c82ab2876935cc56660b4031fc40a58aa77628679e945d659f6a2e3581ac` | 6796 | `audition/sounds/current/tr-808/samples/07-ch.wav` |
| `962b3d170d17ad902d4116c41ee3ec77356e74384240390d630d70a00783670f` | 79566 | `audition/sounds/current/tr-808/samples/08-cp.wav` |
| `97f936aaa817c440e86bb5e5a584ac494f1216097a7a2387438491df5d326b51` | 52452 | `audition/sounds/current/tr-808/samples/09-cb.wav` |
| `7c3432ffa5c27d3af676ae719701ded036844772b864c45016f840c6c1e42783` | 206838 | `audition/sounds/current/tr-808/samples/10-cy.wav` |
| `bd40ff9284dd52e70ae812fd20bd9062e251b6b8ee43eba9ea102c0a16a9cc4a` | 54854 | `audition/sounds/current/tr-808/samples/11-oh.wav` |
| `892c25c3ec05186a3a5306a14e8676fded5a38e4ee0430cb8d185048f0a6b470` | 49278 | `audition/sounds/current/tr-808/samples/12-lc.wav` |
| `ec16e4ff5fb3ecf79e6d455aa5edb3d305753d9e8fdcd7dcdbe0a02c9fab2605` | 27200 | `audition/sounds/current/tr-808/samples/13-mc.wav` |
| `1080488e0f298cb46245d157c690c5547fbd7889ad5fcffa2b19b286471e8a19` | 24296 | `audition/sounds/current/tr-808/samples/14-hc.wav` |
| `70f6701c4a0c148f6b351b590a1ff364e870590dbed6aa905343860db7110c63` | 5876 | `audition/sounds/current/tr-808/samples/15-cl.wav` |
| `71ae0ce4575e9793a9e4a5f23f0429bd70a8b5f8a12d41bb165f4df7acd34921` | 4564 | `audition/sounds/current/tr-808/samples/16-ma.wav` |
| `990deea08f011cccd33fd1647020d8b8ad75ae4380634c93fda14c4dfa85665c` | 743268 | `audition/sounds/current/tr-909-seventh/audio.wav` |
| `cb74ff58fa504dd465f6c857509b05694ed9d7096ac23b5beb4885785297c56c` | 40270 | `audition/sounds/current/tr-909-seventh/project.json` |
| `6fa5dd26ca315ecd2bf447150fa932bc532e0fa57bf368e4cfa9c6ea7cdce7f6` | 2564 | `audition/sounds/current/tr-909-seventh/report.json` |
| `21a35f49bdacb6d9c4ad2e3ec17994f23b573afd7d6dac2c6d104531e1d58079` | 40886 | `audition/sounds/current/tr-909-seventh/samples/01-bd.wav` |
| `16103ce2580d61f13379276ae36d18e56d9d09ad2baafb048eb562388695ab1e` | 27734 | `audition/sounds/current/tr-909-seventh/samples/02-sd.wav` |
| `a754dafc5b528bd5ce3bb8e2c54c0e2c411a89d5ffce027e30bb859a3f2be8ee` | 51964 | `audition/sounds/current/tr-909-seventh/samples/03-lt.wav` |
| `5078bd9bf9e8f64bf4d4f5a22ae92d8158453c9395f852d5c8aa024d758e964a` | 41532 | `audition/sounds/current/tr-909-seventh/samples/04-mt.wav` |
| `568ce3ea7568805b83e218ad4d52ea01ef3d0ef4a76eae3dd7f1b634b3650d1e` | 33904 | `audition/sounds/current/tr-909-seventh/samples/05-ht.wav` |
| `24c072c86e3fa032367158da4993ac520720c09329c592bea3067c5c1891e0f2` | 8030 | `audition/sounds/current/tr-909-seventh/samples/06-rs.wav` |
| `764cb6484ecb2a83fab73b4b94997296b1ff45bf0ab959a059912615f1d22f6f` | 10194 | `audition/sounds/current/tr-909-seventh/samples/07-ch.wav` |
| `03984766efcf44406861094c882ea856d7e2895ee2ccb11f1b8257ed801a7287` | 44966 | `audition/sounds/current/tr-909-seventh/samples/08-cp.wav` |
| `714fb71b16119babdfaaf1857cc7a69c4cd0638e7b45dc2763a5752036edec3c` | 165962 | `audition/sounds/current/tr-909-seventh/samples/09-cr.wav` |
| `37a3b491478af489192865e31f64520866d7502391f0f8f7db53a261b48b2964` | 178130 | `audition/sounds/current/tr-909-seventh/samples/10-rd.wav` |
| `ba32c3dea585c6f59a5502b61ce76c0afb021c77dc77ed78fb853f61bbb1e536` | 52182 | `audition/sounds/current/tr-909-seventh/samples/11-oh.wav` |
| `71f2b5dc395fbe1ea2d492fbe9f1bad21b839a22d5f91dd7b777d6d815af3b20` | 743268 | `audition/sounds/current/tr-909-synth-seventh/audio.wav` |
| `6f7aedeb149dcd99250bc3018b9ec6c179ed91618ea51b1ef0e217d1442ac750` | 104966 | `audition/sounds/current/tr-909-synth-seventh/project.json` |
| `316b811f2e5b433bb6ebf1f85d3f959d037dfa5f87587f8d3ba5c174ea416a58` | 2555 | `audition/sounds/current/tr-909-synth-seventh/report.json` |
| `0b4283b626ad8ac6e0fc3070017bbb5c82a4d840ab1141d3118bf12455153a59` | 743268 | `audition/sounds/current/tr-909-synth-triad/audio.wav` |
| `7478d9b8f0dbc9f16c58a4975d972f643b85dd4ebd3c7069fef1dc2af18ebdc9` | 104472 | `audition/sounds/current/tr-909-synth-triad/project.json` |
| `d77d46bc0562f6ee3d3987fcd52ba0be6ba7c06850164c29012f49ef3bb1b9eb` | 2564 | `audition/sounds/current/tr-909-synth-triad/report.json` |
| `5bc0228b80ed3ff8f7758e5084a0a81f1a55f9c5f1772f0613bf624b8f57fba0` | 743268 | `audition/sounds/current/tr-909-synth/audio.wav` |
| `e84d8efc7295a12273f8442affc61bf591e147f87e8c1e8b70edcff516fb3cec` | 86589 | `audition/sounds/current/tr-909-synth/project.json` |
| `34cf731d27f8a79c08f7f0bd8920b2586af03093fbbf227b431798560d22d6e2` | 1708 | `audition/sounds/current/tr-909-synth/report.json` |
| `591460ac2ed3939538f4c8bd480a1cc386bb5f91e2c36f867f5072a3394b3c21` | 743268 | `audition/sounds/current/tr-909-triad/audio.wav` |
| `23c89e05cb3622b0dbed66e5c2e1afb4564ad74bf6e74dd58c803123bc20cd56` | 39776 | `audition/sounds/current/tr-909-triad/project.json` |
| `e7d9c1e292c3d8e77515d1bbdac45d5bd17dc18cdc1f4bca4a4d742c7e1dc301` | 2565 | `audition/sounds/current/tr-909-triad/report.json` |
| `21a35f49bdacb6d9c4ad2e3ec17994f23b573afd7d6dac2c6d104531e1d58079` | 40886 | `audition/sounds/current/tr-909-triad/samples/01-bd.wav` |
| `16103ce2580d61f13379276ae36d18e56d9d09ad2baafb048eb562388695ab1e` | 27734 | `audition/sounds/current/tr-909-triad/samples/02-sd.wav` |
| `a754dafc5b528bd5ce3bb8e2c54c0e2c411a89d5ffce027e30bb859a3f2be8ee` | 51964 | `audition/sounds/current/tr-909-triad/samples/03-lt.wav` |
| `5078bd9bf9e8f64bf4d4f5a22ae92d8158453c9395f852d5c8aa024d758e964a` | 41532 | `audition/sounds/current/tr-909-triad/samples/04-mt.wav` |
| `568ce3ea7568805b83e218ad4d52ea01ef3d0ef4a76eae3dd7f1b634b3650d1e` | 33904 | `audition/sounds/current/tr-909-triad/samples/05-ht.wav` |
| `24c072c86e3fa032367158da4993ac520720c09329c592bea3067c5c1891e0f2` | 8030 | `audition/sounds/current/tr-909-triad/samples/06-rs.wav` |
| `764cb6484ecb2a83fab73b4b94997296b1ff45bf0ab959a059912615f1d22f6f` | 10194 | `audition/sounds/current/tr-909-triad/samples/07-ch.wav` |
| `03984766efcf44406861094c882ea856d7e2895ee2ccb11f1b8257ed801a7287` | 44966 | `audition/sounds/current/tr-909-triad/samples/08-cp.wav` |
| `714fb71b16119babdfaaf1857cc7a69c4cd0638e7b45dc2763a5752036edec3c` | 165962 | `audition/sounds/current/tr-909-triad/samples/09-cr.wav` |
| `37a3b491478af489192865e31f64520866d7502391f0f8f7db53a261b48b2964` | 178130 | `audition/sounds/current/tr-909-triad/samples/10-rd.wav` |
| `ba32c3dea585c6f59a5502b61ce76c0afb021c77dc77ed78fb853f61bbb1e536` | 52182 | `audition/sounds/current/tr-909-triad/samples/11-oh.wav` |
| `68a6b12214f971db46590d23281136d928882b6e10fb39d45e782cd482d9f648` | 743268 | `audition/sounds/current/tr-909/audio.wav` |
| `25b4aa3a70e49285c529d883e24714ebb4236a547b1303f1a3ac7aabf4958e00` | 21893 | `audition/sounds/current/tr-909/project.json` |
| `33b90d9bb3a145953a3309d8a86f3972c574acd902d371e83d786ef7f73ed3ee` | 1702 | `audition/sounds/current/tr-909/report.json` |
| `21a35f49bdacb6d9c4ad2e3ec17994f23b573afd7d6dac2c6d104531e1d58079` | 40886 | `audition/sounds/current/tr-909/samples/01-bd.wav` |
| `16103ce2580d61f13379276ae36d18e56d9d09ad2baafb048eb562388695ab1e` | 27734 | `audition/sounds/current/tr-909/samples/02-sd.wav` |
| `a754dafc5b528bd5ce3bb8e2c54c0e2c411a89d5ffce027e30bb859a3f2be8ee` | 51964 | `audition/sounds/current/tr-909/samples/03-lt.wav` |
| `5078bd9bf9e8f64bf4d4f5a22ae92d8158453c9395f852d5c8aa024d758e964a` | 41532 | `audition/sounds/current/tr-909/samples/04-mt.wav` |
| `568ce3ea7568805b83e218ad4d52ea01ef3d0ef4a76eae3dd7f1b634b3650d1e` | 33904 | `audition/sounds/current/tr-909/samples/05-ht.wav` |
| `24c072c86e3fa032367158da4993ac520720c09329c592bea3067c5c1891e0f2` | 8030 | `audition/sounds/current/tr-909/samples/06-rs.wav` |
| `764cb6484ecb2a83fab73b4b94997296b1ff45bf0ab959a059912615f1d22f6f` | 10194 | `audition/sounds/current/tr-909/samples/07-ch.wav` |
| `03984766efcf44406861094c882ea856d7e2895ee2ccb11f1b8257ed801a7287` | 44966 | `audition/sounds/current/tr-909/samples/08-cp.wav` |
| `714fb71b16119babdfaaf1857cc7a69c4cd0638e7b45dc2763a5752036edec3c` | 165962 | `audition/sounds/current/tr-909/samples/09-cr.wav` |
| `37a3b491478af489192865e31f64520866d7502391f0f8f7db53a261b48b2964` | 178130 | `audition/sounds/current/tr-909/samples/10-rd.wav` |
| `ba32c3dea585c6f59a5502b61ce76c0afb021c77dc77ed78fb853f61bbb1e536` | 52182 | `audition/sounds/current/tr-909/samples/11-oh.wav` |
| `af607eb952e2f44abf3f0951017ffff3fde9dd80cfbf8ff3b42d576333e3f759` | 743268 | `audition/sounds/current/warm-pad/audio.wav` |
| `364296b223ce250b366a95658cd6e5b9506f4b46f741e0f7bd093d48dab97f31` | 10881 | `audition/sounds/current/warm-pad/project.json` |
| `22ec3540de0d699643b7e3ceb0dd17f878992a32ea55029da3c7b2ac146227a6` | 1704 | `audition/sounds/current/warm-pad/report.json` |
| `28d27b4f2712121db32621b6cec86b13e458bc4df92ec5344223d191470423f2` | 3176 | `audition/sounds/review.md` |
| `bff874abda8d5643df7d137f7755baafb617a743947b89eeafb4d9c4b8f3952f` | 34138 | `kits-a/edm-kit/audio/01-bd.wav` |
| `aa804dd2a1aedcf753d684cba944627306c2732ebabc6b9cdf799b9ce9ce2254` | 29644 | `kits-a/edm-kit/audio/02-sd.wav` |
| `07435ffb2a80aa4fda25d7d204935ae7d2f2c86bd809e6bfafc141da5d074ddb` | 32948 | `kits-a/edm-kit/audio/03-lt.wav` |
| `82b1f829c75e45dad28d4bbddd605ebc21e83fac8a82031630c99b6d171a0436` | 24710 | `kits-a/edm-kit/audio/04-mt.wav` |
| `fb87c722da3bca01e5f68accd84f7aa4067c4bf4e91039eff687369affd6bf50` | 19988 | `kits-a/edm-kit/audio/05-ht.wav` |
| `1f05451a8fb32388f8fb2515940bec1372139d3b815cba5fca02b9499e094c73` | 2882 | `kits-a/edm-kit/audio/06-rs.wav` |
| `3975692b32adc5d0ab498988c7bb85d5b6a3cc17fa00ce6d15a14dbfba93b42d` | 6826 | `kits-a/edm-kit/audio/07-ch.wav` |
| `0f4ac1dee7a9cc3dfb831030b9edca5850d2fb32c7ffe54a00ddf3014773a272` | 32048 | `kits-a/edm-kit/audio/08-cp.wav` |
| `817e31b943964b5d846631fcb5f6234681ca91e5a364d63fb462419ab6386b50` | 138262 | `kits-a/edm-kit/audio/09-cr.wav` |
| `8a7e25b3d0aea5289f9ed00f855ad17a885a0152558c8e058b56c2e8cd860a84` | 95694 | `kits-a/edm-kit/audio/10-rd.wav` |
| `e263b7d2ab91a36844bb11181b9325cebf8b168981f194f6df832b1b759a2824` | 30538 | `kits-a/edm-kit/audio/11-oh.wav` |
| `689ac6e793559d51770d2d22382072c04b58537c5fb24e514ad6a29df7821f02` | 15955 | `kits-a/edm-kit/kit.json` |
| `e440a4c0b7d03020048c7816e57f4e3c1867da68c4aaa2b22c419ae631eb07a1` | 75217 | `kits-a/edm-kit/synth.json` |
| `77545a63917a0a4bb44d94f8d71d3808cd201b2b81334cd007f443d90403def6` | 7175 | `kits-a/edm-kit/voices/edm-kit-bd.json` |
| `4bd09ce6158fe095fd5127aedbb61f1e39044d8a5abf721b361afe3612aa8bea` | 7015 | `kits-a/edm-kit/voices/edm-kit-ch.json` |
| `493e9ddec202f328f2565b982c48ff613e21b8ed3f61d394b599117fcff74969` | 6110 | `kits-a/edm-kit/voices/edm-kit-cp.json` |
| `884e32b584fc4b8034d36939d4106f9196adff0ef496e939bf674b3c86d27560` | 8439 | `kits-a/edm-kit/voices/edm-kit-cr.json` |
| `68cfa03724ef660a9f1a96326741d4fdfdd9c4a20ebf5055c812f6db3f911f6a` | 6000 | `kits-a/edm-kit/voices/edm-kit-ht.json` |
| `018ac0017e39c7bf2d648498300bea102b62fff7522179c3471beb5ddc4de0b8` | 5998 | `kits-a/edm-kit/voices/edm-kit-lt.json` |
| `6404d3765c2adbac4167d191eeca107017f032989aebef6e90c0317419d1c7d1` | 6000 | `kits-a/edm-kit/voices/edm-kit-mt.json` |
| `5f301e1dddb80567090c668fd24482ced3b3e803e48ec69e51605c979327095b` | 8954 | `kits-a/edm-kit/voices/edm-kit-oh.json` |
| `2da4ca68bfe72eea4eef3b3c17d0b266f6fb36ebde165bdfcf3c536cb2e04cbe` | 8243 | `kits-a/edm-kit/voices/edm-kit-rd.json` |
| `4b015fda1409fe04ad277b7a6070ed9b720b85ce828c40e5ced0e0d08d3b0f3a` | 6359 | `kits-a/edm-kit/voices/edm-kit-rs.json` |
| `e72f4a789f9b142aca810c84b5a04bbc24e5858fbbccf73acab38653361709d9` | 7489 | `kits-a/edm-kit/voices/edm-kit-sd.json` |
| `10a306af7426ebb60f58dea9ea636b7c0a03ef784383814d4491ac54e5e7f9cb` | 140476 | `kits-a/tr-808/audio/01-bd.wav` |
| `1d9fab3caf98c19edb2954732af61e8127ebb75b728ba37b3e0a006fa013a4fd` | 20948 | `kits-a/tr-808/audio/02-sd.wav` |
| `b676d656f5c5d014422f13d5141294dcf3bc28f78935f5c7c790d72949fef769` | 56474 | `kits-a/tr-808/audio/03-lt.wav` |
| `43dd86c48b520e5a3a1cbeb34b99c1d7202fbfa72ce2949d89ac0b2b2b378b52` | 37274 | `kits-a/tr-808/audio/04-mt.wav` |
| `81aa2a94ce7c4de4c8133ac64379fe4552c58f4ef38a145490b41eda4563f751` | 30074 | `kits-a/tr-808/audio/05-ht.wav` |
| `473a677a495a7da8623d1fbb6724812d4f1df4a5971893cf2a71cb4458fd8440` | 1974 | `kits-a/tr-808/audio/06-rs.wav` |
| `5b96c82ab2876935cc56660b4031fc40a58aa77628679e945d659f6a2e3581ac` | 6796 | `kits-a/tr-808/audio/07-ch.wav` |
| `962b3d170d17ad902d4116c41ee3ec77356e74384240390d630d70a00783670f` | 79566 | `kits-a/tr-808/audio/08-cp.wav` |
| `97f936aaa817c440e86bb5e5a584ac494f1216097a7a2387438491df5d326b51` | 52452 | `kits-a/tr-808/audio/09-cb.wav` |
| `7c3432ffa5c27d3af676ae719701ded036844772b864c45016f840c6c1e42783` | 206838 | `kits-a/tr-808/audio/10-cy.wav` |
| `bd40ff9284dd52e70ae812fd20bd9062e251b6b8ee43eba9ea102c0a16a9cc4a` | 54854 | `kits-a/tr-808/audio/11-oh.wav` |
| `892c25c3ec05186a3a5306a14e8676fded5a38e4ee0430cb8d185048f0a6b470` | 49278 | `kits-a/tr-808/audio/12-lc.wav` |
| `ec16e4ff5fb3ecf79e6d455aa5edb3d305753d9e8fdcd7dcdbe0a02c9fab2605` | 27200 | `kits-a/tr-808/audio/13-mc.wav` |
| `1080488e0f298cb46245d157c690c5547fbd7889ad5fcffa2b19b286471e8a19` | 24296 | `kits-a/tr-808/audio/14-hc.wav` |
| `70f6701c4a0c148f6b351b590a1ff364e870590dbed6aa905343860db7110c63` | 5876 | `kits-a/tr-808/audio/15-cl.wav` |
| `71ae0ce4575e9793a9e4a5f23f0429bd70a8b5f8a12d41bb165f4df7acd34921` | 4564 | `kits-a/tr-808/audio/16-ma.wav` |
| `51c235b8182d7118f432cfa477e52165fafc85f8f5f80bb3e7f1c5887c59ec68` | 23078 | `kits-a/tr-808/kit.json` |
| `4d42d703143896663f223e45173d56a796b9c3bf594c33728cc0cf619d929302` | 86153 | `kits-a/tr-808/synth.json` |
| `6c87907cc4fa4cc61a7b438e8dab09f604ac077dc687f9a6fd3986a744f9091a` | 6265 | `kits-a/tr-808/voices/tr-808-bd.json` |
| `3f90432aeb6e3374f246e3937fabe5d0a8f7dcc3304510bbc95feef2ee9fe312` | 6167 | `kits-a/tr-808/voices/tr-808-cb.json` |
| `afa5dafc77150775d448e13f6c4ce105520d56ffe36544c15d395cde1874e91e` | 7598 | `kits-a/tr-808/voices/tr-808-ch.json` |
| `1d8736b73b7f8eb8de75dece96e4b6503379ca3d9074bb2653acb2bb4eb6d2b8` | 3408 | `kits-a/tr-808/voices/tr-808-cl.json` |
| `dff7d53fc7d46957f007e29e8a23bb96ec537385c560a3d06bef2073c9d3825e` | 5920 | `kits-a/tr-808/voices/tr-808-cp.json` |
| `639cd14a8b92faa8a4515f716226456ee6796b8f80da670504b446195884eb2f` | 9954 | `kits-a/tr-808/voices/tr-808-cy.json` |
| `6fd41bdc97cc735ed19d378f7aae444edc85479eeb1af4bb854915ee6d2d3b76` | 4071 | `kits-a/tr-808/voices/tr-808-hc.json` |
| `2014851cb68c32a256bd692f1da7d3ceab5e5c4633606df4cdf7cf4d71685e77` | 5075 | `kits-a/tr-808/voices/tr-808-ht.json` |
| `80d5d92bb1073c9ceaab2db9aaa08e62e309193473ec513288cdc3cf7577e6f0` | 4072 | `kits-a/tr-808/voices/tr-808-lc.json` |
| `1a6f7214c060a598a0240fc630798fb43df2f8b720e726954d7f448b74f253f7` | 5073 | `kits-a/tr-808/voices/tr-808-lt.json` |
| `0592041e3e04320965bed44d8887224e77fbfbf2dd06a62489bf1867304ae836` | 3206 | `kits-a/tr-808/voices/tr-808-ma.json` |
| `6235da4e7038c4fe53a2ca4c544f76bef5f07d4fe31540a9965ef8ee167b3219` | 4072 | `kits-a/tr-808/voices/tr-808-mc.json` |
| `c8043e9dbc9fed15009b2cd30f779f253c52fa914b6543c41a84fda2b30be3dd` | 5075 | `kits-a/tr-808/voices/tr-808-mt.json` |
| `a7ec27a9fd83bd228512569a35a9312fd86c463bf06132620694c2b001123e8e` | 8129 | `kits-a/tr-808/voices/tr-808-oh.json` |
| `08edc211384101b5eb1b0e8bd0ff63dde1deadaa8063c1577f69a57279738dfc` | 5162 | `kits-a/tr-808/voices/tr-808-rs.json` |
| `0a635933c668534bd7b9572015c99edd6b9a8b911ca2686332b96c2c3504f43a` | 6512 | `kits-a/tr-808/voices/tr-808-sd.json` |
| `21a35f49bdacb6d9c4ad2e3ec17994f23b573afd7d6dac2c6d104531e1d58079` | 40886 | `kits-a/tr-909/audio/01-bd.wav` |
| `16103ce2580d61f13379276ae36d18e56d9d09ad2baafb048eb562388695ab1e` | 27734 | `kits-a/tr-909/audio/02-sd.wav` |
| `a754dafc5b528bd5ce3bb8e2c54c0e2c411a89d5ffce027e30bb859a3f2be8ee` | 51964 | `kits-a/tr-909/audio/03-lt.wav` |
| `5078bd9bf9e8f64bf4d4f5a22ae92d8158453c9395f852d5c8aa024d758e964a` | 41532 | `kits-a/tr-909/audio/04-mt.wav` |
| `568ce3ea7568805b83e218ad4d52ea01ef3d0ef4a76eae3dd7f1b634b3650d1e` | 33904 | `kits-a/tr-909/audio/05-ht.wav` |
| `24c072c86e3fa032367158da4993ac520720c09329c592bea3067c5c1891e0f2` | 8030 | `kits-a/tr-909/audio/06-rs.wav` |
| `764cb6484ecb2a83fab73b4b94997296b1ff45bf0ab959a059912615f1d22f6f` | 10194 | `kits-a/tr-909/audio/07-ch.wav` |
| `03984766efcf44406861094c882ea856d7e2895ee2ccb11f1b8257ed801a7287` | 44966 | `kits-a/tr-909/audio/08-cp.wav` |
| `714fb71b16119babdfaaf1857cc7a69c4cd0638e7b45dc2763a5752036edec3c` | 165962 | `kits-a/tr-909/audio/09-cr.wav` |
| `37a3b491478af489192865e31f64520866d7502391f0f8f7db53a261b48b2964` | 178130 | `kits-a/tr-909/audio/10-rd.wav` |
| `ba32c3dea585c6f59a5502b61ce76c0afb021c77dc77ed78fb853f61bbb1e536` | 52182 | `kits-a/tr-909/audio/11-oh.wav` |
| `2ab76228f30844f2aff43c635f37164f5708ea97fc6845ac149a1efc168cd415` | 15953 | `kits-a/tr-909/kit.json` |
| `101f5ba5077b273eba7aa28391ef287620d7f1824586d77e245ea2e6be1ef6b1` | 71813 | `kits-a/tr-909/synth.json` |
| `d6826acfa1db0ae644871b18ca0a50094f9073d53933c0a0e429be9df1f8cd47` | 5795 | `kits-a/tr-909/voices/tr-909-bd.json` |
| `b138429294566bb2ed95b3fc8c93b9a6cc4f19764571211a5aa994b4aa35f4a9` | 6867 | `kits-a/tr-909/voices/tr-909-ch.json` |
| `b764d096b3b65f3b76b917ace922780e3a668c6ff5ee58caf7e4291f28269db6` | 5902 | `kits-a/tr-909/voices/tr-909-cp.json` |
| `638253a398196914dde67f19a5bffbb0b7ef4f47a3ddb7a372db34c01608acc4` | 8552 | `kits-a/tr-909/voices/tr-909-cr.json` |
| `f988c5a7cb1635cb2168485472459692ca5dfc5d5c380c6f3e5c0f2b02e538bc` | 6529 | `kits-a/tr-909/voices/tr-909-ht.json` |
| `5144c37f4b5d67194496a6e8a60a571425be7560446a2e08abf525e4511b3101` | 6528 | `kits-a/tr-909/voices/tr-909-lt.json` |
| `60949ea28d2bf9d058e9878785f804ac0bdf1f7e2bab295f2bf70edb09880757` | 6529 | `kits-a/tr-909/voices/tr-909-mt.json` |
| `e0ce0d56a983e7082250b46100fcc5c9b75c1f686ee84c0b3fd24cdb483ee060` | 6868 | `kits-a/tr-909/voices/tr-909-oh.json` |
| `ddc931f38bb2d1cc28760eaa11f6f3001ff338304f1f6520b70928e4f51221e3` | 8352 | `kits-a/tr-909/voices/tr-909-rd.json` |
| `586a48f5a3f04d70eb8802fd374520ff26c15bf30ca74fb6b611d28dafe1ee48` | 5661 | `kits-a/tr-909/voices/tr-909-rs.json` |
| `00be2c1a07120ed4f14d801a6eb4b778d783e7bf113ad426439ff7f4d0a7bede` | 6727 | `kits-a/tr-909/voices/tr-909-sd.json` |
| `bff874abda8d5643df7d137f7755baafb617a743947b89eeafb4d9c4b8f3952f` | 34138 | `kits-b/edm-kit/audio/01-bd.wav` |
| `aa804dd2a1aedcf753d684cba944627306c2732ebabc6b9cdf799b9ce9ce2254` | 29644 | `kits-b/edm-kit/audio/02-sd.wav` |
| `07435ffb2a80aa4fda25d7d204935ae7d2f2c86bd809e6bfafc141da5d074ddb` | 32948 | `kits-b/edm-kit/audio/03-lt.wav` |
| `82b1f829c75e45dad28d4bbddd605ebc21e83fac8a82031630c99b6d171a0436` | 24710 | `kits-b/edm-kit/audio/04-mt.wav` |
| `fb87c722da3bca01e5f68accd84f7aa4067c4bf4e91039eff687369affd6bf50` | 19988 | `kits-b/edm-kit/audio/05-ht.wav` |
| `1f05451a8fb32388f8fb2515940bec1372139d3b815cba5fca02b9499e094c73` | 2882 | `kits-b/edm-kit/audio/06-rs.wav` |
| `3975692b32adc5d0ab498988c7bb85d5b6a3cc17fa00ce6d15a14dbfba93b42d` | 6826 | `kits-b/edm-kit/audio/07-ch.wav` |
| `0f4ac1dee7a9cc3dfb831030b9edca5850d2fb32c7ffe54a00ddf3014773a272` | 32048 | `kits-b/edm-kit/audio/08-cp.wav` |
| `817e31b943964b5d846631fcb5f6234681ca91e5a364d63fb462419ab6386b50` | 138262 | `kits-b/edm-kit/audio/09-cr.wav` |
| `8a7e25b3d0aea5289f9ed00f855ad17a885a0152558c8e058b56c2e8cd860a84` | 95694 | `kits-b/edm-kit/audio/10-rd.wav` |
| `e263b7d2ab91a36844bb11181b9325cebf8b168981f194f6df832b1b759a2824` | 30538 | `kits-b/edm-kit/audio/11-oh.wav` |
| `689ac6e793559d51770d2d22382072c04b58537c5fb24e514ad6a29df7821f02` | 15955 | `kits-b/edm-kit/kit.json` |
| `e440a4c0b7d03020048c7816e57f4e3c1867da68c4aaa2b22c419ae631eb07a1` | 75217 | `kits-b/edm-kit/synth.json` |
| `77545a63917a0a4bb44d94f8d71d3808cd201b2b81334cd007f443d90403def6` | 7175 | `kits-b/edm-kit/voices/edm-kit-bd.json` |
| `4bd09ce6158fe095fd5127aedbb61f1e39044d8a5abf721b361afe3612aa8bea` | 7015 | `kits-b/edm-kit/voices/edm-kit-ch.json` |
| `493e9ddec202f328f2565b982c48ff613e21b8ed3f61d394b599117fcff74969` | 6110 | `kits-b/edm-kit/voices/edm-kit-cp.json` |
| `884e32b584fc4b8034d36939d4106f9196adff0ef496e939bf674b3c86d27560` | 8439 | `kits-b/edm-kit/voices/edm-kit-cr.json` |
| `68cfa03724ef660a9f1a96326741d4fdfdd9c4a20ebf5055c812f6db3f911f6a` | 6000 | `kits-b/edm-kit/voices/edm-kit-ht.json` |
| `018ac0017e39c7bf2d648498300bea102b62fff7522179c3471beb5ddc4de0b8` | 5998 | `kits-b/edm-kit/voices/edm-kit-lt.json` |
| `6404d3765c2adbac4167d191eeca107017f032989aebef6e90c0317419d1c7d1` | 6000 | `kits-b/edm-kit/voices/edm-kit-mt.json` |
| `5f301e1dddb80567090c668fd24482ced3b3e803e48ec69e51605c979327095b` | 8954 | `kits-b/edm-kit/voices/edm-kit-oh.json` |
| `2da4ca68bfe72eea4eef3b3c17d0b266f6fb36ebde165bdfcf3c536cb2e04cbe` | 8243 | `kits-b/edm-kit/voices/edm-kit-rd.json` |
| `4b015fda1409fe04ad277b7a6070ed9b720b85ce828c40e5ced0e0d08d3b0f3a` | 6359 | `kits-b/edm-kit/voices/edm-kit-rs.json` |
| `e72f4a789f9b142aca810c84b5a04bbc24e5858fbbccf73acab38653361709d9` | 7489 | `kits-b/edm-kit/voices/edm-kit-sd.json` |
| `10a306af7426ebb60f58dea9ea636b7c0a03ef784383814d4491ac54e5e7f9cb` | 140476 | `kits-b/tr-808/audio/01-bd.wav` |
| `1d9fab3caf98c19edb2954732af61e8127ebb75b728ba37b3e0a006fa013a4fd` | 20948 | `kits-b/tr-808/audio/02-sd.wav` |
| `b676d656f5c5d014422f13d5141294dcf3bc28f78935f5c7c790d72949fef769` | 56474 | `kits-b/tr-808/audio/03-lt.wav` |
| `43dd86c48b520e5a3a1cbeb34b99c1d7202fbfa72ce2949d89ac0b2b2b378b52` | 37274 | `kits-b/tr-808/audio/04-mt.wav` |
| `81aa2a94ce7c4de4c8133ac64379fe4552c58f4ef38a145490b41eda4563f751` | 30074 | `kits-b/tr-808/audio/05-ht.wav` |
| `473a677a495a7da8623d1fbb6724812d4f1df4a5971893cf2a71cb4458fd8440` | 1974 | `kits-b/tr-808/audio/06-rs.wav` |
| `5b96c82ab2876935cc56660b4031fc40a58aa77628679e945d659f6a2e3581ac` | 6796 | `kits-b/tr-808/audio/07-ch.wav` |
| `962b3d170d17ad902d4116c41ee3ec77356e74384240390d630d70a00783670f` | 79566 | `kits-b/tr-808/audio/08-cp.wav` |
| `97f936aaa817c440e86bb5e5a584ac494f1216097a7a2387438491df5d326b51` | 52452 | `kits-b/tr-808/audio/09-cb.wav` |
| `7c3432ffa5c27d3af676ae719701ded036844772b864c45016f840c6c1e42783` | 206838 | `kits-b/tr-808/audio/10-cy.wav` |
| `bd40ff9284dd52e70ae812fd20bd9062e251b6b8ee43eba9ea102c0a16a9cc4a` | 54854 | `kits-b/tr-808/audio/11-oh.wav` |
| `892c25c3ec05186a3a5306a14e8676fded5a38e4ee0430cb8d185048f0a6b470` | 49278 | `kits-b/tr-808/audio/12-lc.wav` |
| `ec16e4ff5fb3ecf79e6d455aa5edb3d305753d9e8fdcd7dcdbe0a02c9fab2605` | 27200 | `kits-b/tr-808/audio/13-mc.wav` |
| `1080488e0f298cb46245d157c690c5547fbd7889ad5fcffa2b19b286471e8a19` | 24296 | `kits-b/tr-808/audio/14-hc.wav` |
| `70f6701c4a0c148f6b351b590a1ff364e870590dbed6aa905343860db7110c63` | 5876 | `kits-b/tr-808/audio/15-cl.wav` |
| `71ae0ce4575e9793a9e4a5f23f0429bd70a8b5f8a12d41bb165f4df7acd34921` | 4564 | `kits-b/tr-808/audio/16-ma.wav` |
| `51c235b8182d7118f432cfa477e52165fafc85f8f5f80bb3e7f1c5887c59ec68` | 23078 | `kits-b/tr-808/kit.json` |
| `4d42d703143896663f223e45173d56a796b9c3bf594c33728cc0cf619d929302` | 86153 | `kits-b/tr-808/synth.json` |
| `6c87907cc4fa4cc61a7b438e8dab09f604ac077dc687f9a6fd3986a744f9091a` | 6265 | `kits-b/tr-808/voices/tr-808-bd.json` |
| `3f90432aeb6e3374f246e3937fabe5d0a8f7dcc3304510bbc95feef2ee9fe312` | 6167 | `kits-b/tr-808/voices/tr-808-cb.json` |
| `afa5dafc77150775d448e13f6c4ce105520d56ffe36544c15d395cde1874e91e` | 7598 | `kits-b/tr-808/voices/tr-808-ch.json` |
| `1d8736b73b7f8eb8de75dece96e4b6503379ca3d9074bb2653acb2bb4eb6d2b8` | 3408 | `kits-b/tr-808/voices/tr-808-cl.json` |
| `dff7d53fc7d46957f007e29e8a23bb96ec537385c560a3d06bef2073c9d3825e` | 5920 | `kits-b/tr-808/voices/tr-808-cp.json` |
| `639cd14a8b92faa8a4515f716226456ee6796b8f80da670504b446195884eb2f` | 9954 | `kits-b/tr-808/voices/tr-808-cy.json` |
| `6fd41bdc97cc735ed19d378f7aae444edc85479eeb1af4bb854915ee6d2d3b76` | 4071 | `kits-b/tr-808/voices/tr-808-hc.json` |
| `2014851cb68c32a256bd692f1da7d3ceab5e5c4633606df4cdf7cf4d71685e77` | 5075 | `kits-b/tr-808/voices/tr-808-ht.json` |
| `80d5d92bb1073c9ceaab2db9aaa08e62e309193473ec513288cdc3cf7577e6f0` | 4072 | `kits-b/tr-808/voices/tr-808-lc.json` |
| `1a6f7214c060a598a0240fc630798fb43df2f8b720e726954d7f448b74f253f7` | 5073 | `kits-b/tr-808/voices/tr-808-lt.json` |
| `0592041e3e04320965bed44d8887224e77fbfbf2dd06a62489bf1867304ae836` | 3206 | `kits-b/tr-808/voices/tr-808-ma.json` |
| `6235da4e7038c4fe53a2ca4c544f76bef5f07d4fe31540a9965ef8ee167b3219` | 4072 | `kits-b/tr-808/voices/tr-808-mc.json` |
| `c8043e9dbc9fed15009b2cd30f779f253c52fa914b6543c41a84fda2b30be3dd` | 5075 | `kits-b/tr-808/voices/tr-808-mt.json` |
| `a7ec27a9fd83bd228512569a35a9312fd86c463bf06132620694c2b001123e8e` | 8129 | `kits-b/tr-808/voices/tr-808-oh.json` |
| `08edc211384101b5eb1b0e8bd0ff63dde1deadaa8063c1577f69a57279738dfc` | 5162 | `kits-b/tr-808/voices/tr-808-rs.json` |
| `0a635933c668534bd7b9572015c99edd6b9a8b911ca2686332b96c2c3504f43a` | 6512 | `kits-b/tr-808/voices/tr-808-sd.json` |
| `21a35f49bdacb6d9c4ad2e3ec17994f23b573afd7d6dac2c6d104531e1d58079` | 40886 | `kits-b/tr-909/audio/01-bd.wav` |
| `16103ce2580d61f13379276ae36d18e56d9d09ad2baafb048eb562388695ab1e` | 27734 | `kits-b/tr-909/audio/02-sd.wav` |
| `a754dafc5b528bd5ce3bb8e2c54c0e2c411a89d5ffce027e30bb859a3f2be8ee` | 51964 | `kits-b/tr-909/audio/03-lt.wav` |
| `5078bd9bf9e8f64bf4d4f5a22ae92d8158453c9395f852d5c8aa024d758e964a` | 41532 | `kits-b/tr-909/audio/04-mt.wav` |
| `568ce3ea7568805b83e218ad4d52ea01ef3d0ef4a76eae3dd7f1b634b3650d1e` | 33904 | `kits-b/tr-909/audio/05-ht.wav` |
| `24c072c86e3fa032367158da4993ac520720c09329c592bea3067c5c1891e0f2` | 8030 | `kits-b/tr-909/audio/06-rs.wav` |
| `764cb6484ecb2a83fab73b4b94997296b1ff45bf0ab959a059912615f1d22f6f` | 10194 | `kits-b/tr-909/audio/07-ch.wav` |
| `03984766efcf44406861094c882ea856d7e2895ee2ccb11f1b8257ed801a7287` | 44966 | `kits-b/tr-909/audio/08-cp.wav` |
| `714fb71b16119babdfaaf1857cc7a69c4cd0638e7b45dc2763a5752036edec3c` | 165962 | `kits-b/tr-909/audio/09-cr.wav` |
| `37a3b491478af489192865e31f64520866d7502391f0f8f7db53a261b48b2964` | 178130 | `kits-b/tr-909/audio/10-rd.wav` |
| `ba32c3dea585c6f59a5502b61ce76c0afb021c77dc77ed78fb853f61bbb1e536` | 52182 | `kits-b/tr-909/audio/11-oh.wav` |
| `2ab76228f30844f2aff43c635f37164f5708ea97fc6845ac149a1efc168cd415` | 15953 | `kits-b/tr-909/kit.json` |
| `101f5ba5077b273eba7aa28391ef287620d7f1824586d77e245ea2e6be1ef6b1` | 71813 | `kits-b/tr-909/synth.json` |
| `d6826acfa1db0ae644871b18ca0a50094f9073d53933c0a0e429be9df1f8cd47` | 5795 | `kits-b/tr-909/voices/tr-909-bd.json` |
| `b138429294566bb2ed95b3fc8c93b9a6cc4f19764571211a5aa994b4aa35f4a9` | 6867 | `kits-b/tr-909/voices/tr-909-ch.json` |
| `b764d096b3b65f3b76b917ace922780e3a668c6ff5ee58caf7e4291f28269db6` | 5902 | `kits-b/tr-909/voices/tr-909-cp.json` |
| `638253a398196914dde67f19a5bffbb0b7ef4f47a3ddb7a372db34c01608acc4` | 8552 | `kits-b/tr-909/voices/tr-909-cr.json` |
| `f988c5a7cb1635cb2168485472459692ca5dfc5d5c380c6f3e5c0f2b02e538bc` | 6529 | `kits-b/tr-909/voices/tr-909-ht.json` |
| `5144c37f4b5d67194496a6e8a60a571425be7560446a2e08abf525e4511b3101` | 6528 | `kits-b/tr-909/voices/tr-909-lt.json` |
| `60949ea28d2bf9d058e9878785f804ac0bdf1f7e2bab295f2bf70edb09880757` | 6529 | `kits-b/tr-909/voices/tr-909-mt.json` |
| `e0ce0d56a983e7082250b46100fcc5c9b75c1f686ee84c0b3fd24cdb483ee060` | 6868 | `kits-b/tr-909/voices/tr-909-oh.json` |
| `ddc931f38bb2d1cc28760eaa11f6f3001ff338304f1f6520b70928e4f51221e3` | 8352 | `kits-b/tr-909/voices/tr-909-rd.json` |
| `586a48f5a3f04d70eb8802fd374520ff26c15bf30ca74fb6b611d28dafe1ee48` | 5661 | `kits-b/tr-909/voices/tr-909-rs.json` |
| `00be2c1a07120ed4f14d801a6eb4b778d783e7bf113ad426439ff7f4d0a7bede` | 6727 | `kits-b/tr-909/voices/tr-909-sd.json` |
| `a1ee44ff6bdde1324be9ad8075b7b380cf4bfe57f8b73b4fde6e93ea16e2c644` | 23040044 | `renders/demo.debug-build.wav` |
| `00445e61ce33734c60d4784970722005c515f1e886a6a0177753a3541154ab18` | 8457 | `renders/demo.report.json` |
| `a1ee44ff6bdde1324be9ad8075b7b380cf4bfe57f8b73b4fde6e93ea16e2c644` | 23040044 | `renders/demo.wav` |
| `0e61fa32a20a21ac1f63445f82f9f13f5d74eca29766465b73cfb015307f12eb` | 4228 | `renders/drum-machines.report.json` |
| `bafc749b8c8cf87feef5df0663b617bf0b81a71fe561efdcce9e5e75e1c4594f` | 11567164 | `renders/drum-machines.wav` |
| `4a4e877549ff14be2c7d6a41b816e150283b0f5d3ffaec8def0c36404e772012` | 8409 | `renders/fivefold-live.report.json` |
| `d92806fed124633cbbbb069267c89e2c1ca0db35dfe3212cf392098ddc24f3c2` | 20329456 | `renders/fivefold-live.wav` |
| `60c574848d266bb973e0895b9ac15029518fe9c6283f5e6aa7bb53c5cf70db77` | 5928 | `renders/glass-cathedral.report.json` |
| `ab71890b55bfcd15fbebd4dc3f65b0db714d0a20f315cb03d24bffa009560fae` | 13653376 | `renders/glass-cathedral.wav` |
| `4b9f6ca24be91cbb590099ab02be20796a13c5c04bb48f4b7825e37e17a8d89c` | 8520 | `renders/iron-circuit.report.json` |
| `2f1f0f8b3deab84d3a85796577990d2f22d638f52639575e76834747d4c2ea61` | 16756408 | `renders/iron-circuit.wav` |
| `6b40b68845590d1c36ad360c573e128ea9f0ae7937730c69c293c8d8dfa1b144` | 4236 | `renders/material-lab.report.json` |
| `bce4d861741737edf4a7aad85b259485633bab52774ff97ae2624a1f3ff00c2c` | 3388280 | `renders/material-lab.wav` |
| `8f9456ce068c9e17676b4f0f6f696760e4ad7e175a1b95bcda67efe323c6e0f9` | 4311 | `renders/meridian.report.json` |
| `fdbea6c92529efe3affef605ffef2c15f95d7421bb13aa948f413d312a245a54` | 5852948 | `renders/meridian.wav` |
| `1c9c321c9422369030b5b7983f896af98234b76c6d91ca358fd7a02676d7677a` | 3769 | `renders/midnight-pulse.report.json` |
| `ec3e28d510fbc0100dde9ba31560d91179ab0b246e33c639aee053bf7f6089bb` | 11891656 | `renders/midnight-pulse.wav` |
| `aac11f3be986c0c82dbc2d1cf93c46dcd5bd5d684967f5c61ee200d3ae6dcddf` | 5085 | `renders/shared-ground.report.json` |
| `c2ebe4ae1e0db7d376191aa1049256814b4df034b47272f5b9a8c78b6e9edb5a` | 11894752 | `renders/shared-ground.wav` |
| `6391af4dd14d483c38391fd0e27da4d6849cb58c5fd8acea1127f48fff8ec66d` | 5760044 | `stems/demo/00-Master.wav` |
| `3fa8bd9ba49f2bfc2b96be782af8e10382ad894f795fe8183de12ae82f4c7f13` | 5760044 | `stems/demo/01-Club-Kick.wav` |
| `235c4ecb5b581ff0a674796abdf596bf570c27012a273c38743e4241c900b5e5` | 5760044 | `stems/demo/02-EDM-Kit.wav` |
| `17e181b8c513a37f62fadcaa1dd973b02769d1a2d0ed999a5317bdf34076b8b3` | 5760044 | `stems/demo/03-Tech-Perc.wav` |
| `2e0c85a1d7864db03802c603d602d54ce2d748998ed40b6699687cd1baef3779` | 5760044 | `stems/demo/04-Sub-Drive.wav` |
| `fe4775700e34727b5f5b2d76363cfd970f8e6e2c44ec21eb22ba960941f939b6` | 5760044 | `stems/demo/05-Supersaw.wav` |
| `08c95990761de1bbe5c162c9f87d38808b1f02fe919df2f0ea3478e9cee4c861` | 5760044 | `stems/demo/06-Anthem-Lead.wav` |
| `a1fb046b493ac491e8808355328e196245b21db93582c10a83d4005b78fcbf24` | 5760044 | `stems/demo/07-Glass-Arp.wav` |
| `17e181b8c513a37f62fadcaa1dd973b02769d1a2d0ed999a5317bdf34076b8b3` | 5760044 | `stems/demo/08-Shimmer-Bell.wav` |
| `17e181b8c513a37f62fadcaa1dd973b02769d1a2d0ed999a5317bdf34076b8b3` | 5760044 | `stems/demo/09-FX-Sweep.wav` |
| `d384580f659f51ea87f5c5cd502359b6a9abaf48872cd5c51935ed4445fe8e53` | 5585500 | `stems/iron-circuit/00-Master.wav` |
| `3b42274e9ed03b1d903a7c2ae99454d11712a2466a807285021e525444e462b4` | 5585500 | `stems/iron-circuit/01-808-Kick.wav` |
| `f10ab52cee7819ad9bb2a8413444cfb6f85d3549650958200333cb738edc00a1` | 5585500 | `stems/iron-circuit/02-TR-808.wav` |
| `b6085d31cdbe21e3de4e7c6048e052682a4a1b2a315e995c75ab0357cfdc04de` | 5585500 | `stems/iron-circuit/03-TR-909.wav` |
| `fb5666fd91453dc08810222611cdbc1c38007fc410d4d47fe2761b3cf439f763` | 5585500 | `stems/iron-circuit/04-Fold-Bass.wav` |
| `f8dc19748b366acb66e53a56c1819e2e20d41a22bda65c4a1fed23492fe7c901` | 5585500 | `stems/iron-circuit/05-Acid-303.wav` |
| `3285a3e36c039567bd21ecc850ad7f1452e556c066aabcad8696ae7ad08cef13` | 5585500 | `stems/iron-circuit/06-Electro-Stab.wav` |
| `657de9e6eec48305e110133302fda7bc430a38d6c0e293f9c9a698d92bd11593` | 5585500 | `stems/iron-circuit/07-Gate-Pad.wav` |

</details>

<!-- generated below this line; do not edit by hand -->

## File ledger

Generated from `git ls-files` at `191bc75b`: 817 tracked files. Every file has a row; nothing is listed by hand.

A verdict comes from the report named in the *examined by* column. *Depth* says how closely the file was looked at:

- **file**: the file is named in a report and was assessed individually.
- **module**: the file inherits the verdict given to its module; nobody assessed it individually.
- **inventory**: listed and sized only (data and generated artefacts).
- **none**: not examined.

The reports are evidence, not proof: they read excerpts and counted with grep. Claims the plan rests on were re-checked against the source.

### Coverage

| Depth | Files |
|---|---|
| file | 335 |
| module | 272 |
| inventory | 174 |
| none | 36 |

### By area

| Area | Files | Text lines | file | module | inventory | none | Verdicts |
|---|---|---|---|---|---|---|---|
| `(root files)` | 13 | 5333 | 4 | 0 | 1 | 8 | not examined 8, rewrite 2, rewrite in part 1, generated 1, reshape 1 |
| `.cargo` | 1 | 4 | 1 | 0 | 0 | 0 | reshape 1 |
| `.github` | 7 | 399 | 1 | 3 | 0 | 3 | reshape 4, not examined 3 |
| `assets` | 10 | 232 | 0 | 0 | 0 | 10 | not examined 10 |
| `crates/app` | 274 | 188659 | 136 | 138 | 0 | 0 | reshape 163, tests 47, keep 33, replace lens model 17, replace 8, move 6 |
| `crates/core` | 80 | 76334 | 33 | 47 | 0 | 0 | reshape 27, keep 19, split out 19, tests 10, move 3, split 1, move out of core 1 |
| `crates/engine` | 34 | 33070 | 24 | 10 | 0 | 0 | keep 22, tests 6, reshape 4, split 2 |
| `crates/formats` | 32 | 19268 | 14 | 18 | 0 | 0 | keep 11, reshape 10, move 5, tests 4, undetermined 2 |
| `crates/gui` | 122 | 96162 | 68 | 48 | 0 | 6 | reshape 66, keep 27, tests 21, not examined 6, split 2 |
| `docs` | 3 | 209 | 0 | 1 | 0 | 2 | not examined 2, reshape 1 |
| `docs/guide` | 9 | 1022 | 8 | 0 | 0 | 1 | keep 7, rewrite with the wire 1, not examined 1 |
| `docs/screenshots` | 20 | 0 | 0 | 0 | 20 | 0 | regenerate 20 |
| `docs/spec` | 9 | 2718 | 6 | 0 | 0 | 3 | rewrite per statement 6, not examined 3 |
| `examples` | 53 | 63706 | 5 | 0 | 48 | 0 | data 48, reshape 5 |
| `factory-samples` | 38 | 0 | 0 | 0 | 38 | 0 | data 38 |
| `factory-sources` | 3 | 11623 | 0 | 0 | 3 | 0 | data 3 |
| `presets` | 64 | 27214 | 0 | 0 | 64 | 0 | data 64 |
| `src` | 19 | 13845 | 18 | 1 | 0 | 0 | keep 9, reshape 7, replace 1, split 1, tests 1 |
| `tests` | 16 | 22407 | 11 | 5 | 0 | 0 | tests 16 |
| `theme` | 3 | 162 | 0 | 0 | 0 | 3 | not examined 3 |
| `tools` | 7 | 3204 | 6 | 1 | 0 | 0 | keep 6, reshape 1 |

### Not examined

- `.gitattributes`
- `.github/ISSUE_TEMPLATE/bug_report.yml`
- `.github/ISSUE_TEMPLATE/config.yml`
- `.github/ISSUE_TEMPLATE/feature_request.yml`
- `.gitignore`
- `CODE_OF_CONDUCT.md`
- `CONTRIBUTING.md`
- `LICENSE`
- `README.md`
- `SECURITY.md`
- `assets/icons/cadence-1024.png`
- `assets/icons/cadence-256.png`
- `assets/icons/cadence-512.png`
- `assets/icons/cadence.icns`
- `assets/icons/cadence.ico`
- `assets/icons/cadence.svg`
- `assets/packaging/Info.plist`
- `assets/packaging/cadence.desktop`
- `assets/packaging/social-preview.html`
- `assets/packaging/social-preview.png`
- `book.toml`
- `crates/gui/assets/fonts/IntelOneMono-Bold.ttf`
- `crates/gui/assets/fonts/IntelOneMono-OFL.txt`
- `crates/gui/assets/fonts/IntelOneMono-Regular.ttf`
- `crates/gui/assets/fonts/JetBrainsMono-Bold.ttf`
- `crates/gui/assets/fonts/JetBrainsMono-Regular.ttf`
- `crates/gui/assets/fonts/OFL.txt`
- `docs/SUMMARY.md`
- `docs/guide/README.md`
- `docs/index.md`
- `docs/spec/arrangement-space-figure.html`
- `docs/spec/arrangement-space.svg`
- `docs/spec/meridian.mp3`
- `theme/cadence.css`
- `theme/favicon.png`
- `theme/favicon.svg`

### Every file

| File | Lines | Examined by | Depth | Verdict | Basis |
|---|---|---|---|---|---|
| `.cargo/config.toml` | 4 | formats-tests-tools-ci | file | reshape | compiles the build machine's path into binaries |
| `.gitattributes` | 14 | none | none | not examined |  |
| `.github/ISSUE_TEMPLATE/bug_report.yml` | 48 | none | none | not examined |  |
| `.github/ISSUE_TEMPLATE/config.yml` | 8 | none | none | not examined |  |
| `.github/ISSUE_TEMPLATE/feature_request.yml` | 35 | none | none | not examined |  |
| `.github/pull_request_template.md` | 14 | formats-tests-tools-ci | module | reshape | gate 6 text |
| `.github/workflows/ci.yml` | 155 | formats-tests-tools-ci | file | reshape | gates differ from AGENTS.md section 4; screenshots.yml force-pushes |
| `.github/workflows/pages.yml` | 64 | formats-tests-tools-ci | module | reshape | gates differ from AGENTS.md section 4; screenshots.yml force-pushes |
| `.github/workflows/screenshots.yml` | 75 | formats-tests-tools-ci | module | reshape | gates differ from AGENTS.md section 4; screenshots.yml force-pushes |
| `.gitignore` | 7 | none | none | not examined |  |
| `AGENTS.md` | 66 | doc-claims, read in full | file | rewrite in part | 49 claims: 5 false, 14 partial; line 21 mandates the relay |
| `ARCHITECTURE.md` | 318 | doc-claims, read in full | file | rewrite | 266 claims: 138 true, 21 false, 68 partial, 14 stale |
| `CODE_OF_CONDUCT.md` | 41 | none | none | not examined |  |
| `CONTRIBUTING.md` | 39 | none | none | not examined |  |
| `Cargo.lock` | 4347 | n/a | inventory | generated |  |
| `Cargo.toml` | 142 | formats-tests-tools-ci | file | reshape | no rust-version; three workspace lints; crate list changes |
| `LICENSE` | 21 | none | none | not examined |  |
| `README.md` | 208 | none | none | not examined |  |
| `REFACTOR.md` | 98 | doc-claims | file | rewrite | 82 closed-spine claims: 4 false, 10 partial, 3 stale |
| `SECURITY.md` | 11 | none | none | not examined |  |
| `assets/icons/cadence-1024.png` |  | none | none | not examined |  |
| `assets/icons/cadence-256.png` |  | none | none | not examined |  |
| `assets/icons/cadence-512.png` |  | none | none | not examined |  |
| `assets/icons/cadence.icns` |  | none | none | not examined |  |
| `assets/icons/cadence.ico` |  | none | none | not examined |  |
| `assets/icons/cadence.svg` | 126 | none | none | not examined |  |
| `assets/packaging/Info.plist` | 34 | none | none | not examined |  |
| `assets/packaging/cadence.desktop` | 11 | none | none | not examined |  |
| `assets/packaging/social-preview.html` | 61 | none | none | not examined |  |
| `assets/packaging/social-preview.png` |  | none | none | not examined |  |
| `book.toml` | 21 | none | none | not examined |  |
| `crates/app/Cargo.toml` | 18 | formats-tests-tools-ci | file | reshape | dependency edges move with the crate split; test-only deps listed as normal deps in core and engine |
| `crates/app/src/commands/available.rs` | 995 | app | file | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/bindings.rs` | 956 | app | module | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/browser.rs` | 189 | app | module | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/catalog.rs` | 1564 | app | file | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/dialog.rs` | 156 | app | module | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/help.rs` | 265 | app | module | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/hints.rs` | 1524 | app | file | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/inserts.rs` | 84 | app | module | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/mod.rs` | 580 | app | file | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/palette.rs` | 365 | app | file | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/performance.rs` | 199 | app | module | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/commands/shortcuts.rs` | 700 | app | file | reshape | overlapping command identities; keep the binding tables |
| `crates/app/src/confirmation.rs` | 393 | app | file | keep | typed decisions; revision-checked preview |
| `crates/app/src/controller.rs` | 5 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/dispatch/app.rs` | 3596 | read directly | file | replace | relay hub: executors with whole-session authority |
| `crates/app/src/controller/dispatch/app/material_tests.rs` | 1054 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/controller/dispatch/app/menu.rs` | 634 | read directly | module | replace | relay hub: executors with whole-session authority |
| `crates/app/src/controller/dispatch/app/outcomes.rs` | 1626 | read directly | file | replace | relay hub: executors with whole-session authority |
| `crates/app/src/controller/dispatch/app/studio.rs` | 475 | read directly | file | replace | relay hub: executors with whole-session authority |
| `crates/app/src/controller/dispatch/app/target.rs` | 581 | read directly | module | replace | relay hub: executors with whole-session authority |
| `crates/app/src/controller/dispatch/authoring.rs` | 573 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/bounce.rs` | 944 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/bounce/tests.rs` | 530 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/controller/dispatch/clipboard.rs` | 556 | app | module | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/group.rs` | 1175 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/group/notes.rs` | 594 | app | module | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/group/phrase.rs` | 490 | app | module | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/group/stage.rs` | 392 | app | module | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/macros.rs` | 225 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/material.rs` | 1382 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/midi_recording.rs` | 313 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/mixer.rs` | 1215 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/mod.rs` | 55 | read directly | file | replace | glob import; plan relay enums |
| `crates/app/src/controller/dispatch/parameters.rs` | 585 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/playback.rs` | 16 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/playback/assets.rs` | 652 | app, cross-crate | file | reshape | decode thread in the zero-I/O crate |
| `crates/app/src/controller/dispatch/playback/assets/decoder.rs` | 400 | app, cross-crate | file | reshape | decode thread in the zero-I/O crate |
| `crates/app/src/controller/dispatch/playback/assets/decoder/tests.rs` | 262 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/controller/dispatch/playback/assets/library.rs` | 122 | app, cross-crate | file | reshape | decode thread in the zero-I/O crate |
| `crates/app/src/controller/dispatch/playback/assets/publication.rs` | 298 | app, cross-crate | module | reshape | decode thread in the zero-I/O crate |
| `crates/app/src/controller/dispatch/playback/assets/publication/tests.rs` | 283 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/controller/dispatch/playback/assets/waveforms.rs` | 80 | app, cross-crate | file | reshape | decode thread in the zero-I/O crate |
| `crates/app/src/controller/dispatch/playback/document.rs` | 978 | app | file | keep, reshape edges | edit pipeline sound; reads workspace; impl spread over 18 files |
| `crates/app/src/controller/dispatch/playback/document/change.rs` | 825 | app | file | keep, reshape edges | edit pipeline sound; reads workspace; impl spread over 18 files |
| `crates/app/src/controller/dispatch/playback/document/identity.rs` | 137 | app | file | keep, reshape edges | edit pipeline sound; reads workspace; impl spread over 18 files |
| `crates/app/src/controller/dispatch/playback/document/persistence.rs` | 678 | app | file | keep, reshape edges | edit pipeline sound; reads workspace; impl spread over 18 files |
| `crates/app/src/controller/dispatch/playback/document/persistence/groove.rs` | 307 | app | file | keep, reshape edges | edit pipeline sound; reads workspace; impl spread over 18 files |
| `crates/app/src/controller/dispatch/playback/document/preview.rs` | 114 | app | file | keep, reshape edges | edit pipeline sound; reads workspace; impl spread over 18 files |
| `crates/app/src/controller/dispatch/playback/follow.rs` | 54 | app | module | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/overrides.rs` | 625 | app | module | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/overrides/keep.rs` | 681 | app | file | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/owner.rs` | 1276 | app | file | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/perform.rs` | 763 | app | module | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/perform/take_files.rs` | 42 | app | module | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/preview.rs` | 1043 | app | file | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/sections.rs` | 1158 | app | file | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/transport.rs` | 139 | app | module | reshape | publication order sound |
| `crates/app/src/controller/dispatch/playback/transport_actions.rs` | 159 | app | module | reshape | publication order sound |
| `crates/app/src/controller/dispatch/rack.rs` | 697 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/recording.rs` | 518 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/sample.rs` | 906 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/score/globals.rs` | 298 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/score/lanes.rs` | 928 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/score/mod.rs` | 827 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/score/sections.rs` | 445 | app | file | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/session.rs` | 100 | app | module | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/dispatch/tests.rs` | 1029 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/controller/dispatch/zones.rs` | 436 | app | module | reshape | planners are pure and stay; impl Document spread across files |
| `crates/app/src/controller/editor.rs` | 122 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/arrangement.rs` | 609 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/authoring.rs` | 277 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/browser.rs` | 410 | app | file | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/control.rs` | 335 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/editing.rs` | 1761 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/editing/transform.rs` | 308 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/file_hub/actions.rs` | 170 | app | module | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/file_hub/browse.rs` | 924 | app | file | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/file_hub/dialog.rs` | 310 | app | file | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/file_hub/export.rs` | 205 | app | file | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/file_hub/mod.rs` | 1835 | app | file | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/groove_browser.rs` | 417 | app | module | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/groove_browser/tests.rs` | 324 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/controller/editor/input/alt.rs` | 82 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/decks.rs` | 352 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/jam.rs` | 299 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/keyboard.rs` | 51 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/manipulate.rs` | 374 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/mod.rs` | 25 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/normal.rs` | 442 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/overlays.rs` | 165 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/parse.rs` | 393 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/prefixes.rs` | 60 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/responder.rs` | 176 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/route.rs` | 107 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/search.rs` | 143 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/input/session.rs` | 115 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/links.rs` | 1227 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/macros.rs` | 284 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/navigation.rs` | 751 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/owner.rs` | 1704 | read directly | file | replace | outcome enums |
| `crates/app/src/controller/editor/phrase_bloom.rs` | 515 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/phrase_bloom/ghosts.rs` | 679 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/picker.rs` | 705 | app | file | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/pointer/binding.rs` | 184 | read directly, app | module | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/control.rs` | 62 | read directly, app | module | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/drag.rs` | 255 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/gesture.rs` | 89 | read directly, app | module | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/graph.rs` | 64 | read directly, app | module | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/lens.rs` | 651 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/material.rs` | 406 | read directly, app | module | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/mixer.rs` | 50 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/mod.rs` | 269 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/overlay.rs` | 998 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/performance.rs` | 175 | read directly, app | module | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/sample.rs` | 160 | read directly, app | module | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/score.rs` | 339 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/scroll.rs` | 242 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/sound.rs` | 348 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/tests.rs` | 1962 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/controller/editor/pointer/viewport.rs` | 205 | read directly, app | file | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/pointer/workspace.rs` | 46 | read directly, app | module | reshape | ops renamed into outcomes |
| `crates/app/src/controller/editor/preset_browser.rs` | 520 | app | module | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/rack.rs` | 3153 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/radial/builders.rs` | 3530 | app | file | reshape | second command catalog; labels inline |
| `crates/app/src/controller/editor/radial/exec.rs` | 652 | app | file | reshape | second command catalog; labels inline |
| `crates/app/src/controller/editor/radial/leaders.rs` | 598 | app | file | reshape | second command catalog; labels inline |
| `crates/app/src/controller/editor/radial/mod.rs` | 1085 | app | file | reshape | second command catalog; labels inline |
| `crates/app/src/controller/editor/sample_deck.rs` | 722 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/selection.rs` | 297 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/song_props.rs` | 535 | app | file | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/value_editor.rs` | 2873 | app | file | reshape | about ten separate list cursor and scroll implementations |
| `crates/app/src/controller/editor/verbs.rs` | 210 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/editor/workspace.rs` | 854 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/bank.rs` | 571 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/bloom.rs` | 131 | app | module | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/focus.rs` | 606 | app | module | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/graph.rs` | 776 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/macros.rs` | 183 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/material.rs` | 757 | app | module | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/mixer.rs` | 407 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/rack.rs` | 845 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/sample.rs` | 371 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/score.rs` | 780 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/score/marquee.rs` | 221 | app | module | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/subject.rs` | 755 | app | module | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/tiles.rs` | 2033 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/viewport.rs` | 120 | app | module | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/workspace/zoom.rs` | 459 | app | file | replace lens model | eight tile-less fallback states; DeckKind ladders |
| `crates/app/src/controller/editor/zones/edit.rs` | 192 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/editor/zones/mod.rs` | 215 | app | file | reshape | module-level verdict |
| `crates/app/src/controller/hardware.rs` | 9 | app | module | reshape | module-level verdict |
| `crates/app/src/controller/hardware/capture_session.rs` | 24 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/capture_session/audio.rs` | 138 | app | module | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/capture_session/audio/progress.rs` | 109 | app | module | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/capture_session/audio/recording.rs` | 364 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/capture_session/midi.rs` | 397 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/capture_session/notes.rs` | 130 | app | module | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/devices.rs` | 362 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/midi/deck_ui.rs` | 459 | app | module | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/midi/dispatch.rs` | 433 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/midi/feedback.rs` | 538 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/midi/learn.rs` | 130 | app | module | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/midi/mod.rs` | 352 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/midi/tests.rs` | 2008 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/controller/hardware/owner.rs` | 1182 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/preferences.rs` | 103 | app | module | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controller/hardware/preferences/store.rs` | 762 | app | file | keep | narrow outcomes; move device-lens cursors out |
| `crates/app/src/controls.rs` | 1702 | app | module | reshape | two live evaluators; six nudge paths |
| `crates/app/src/controls/focus.rs` | 390 | app | file | reshape | two live evaluators; six nudge paths |
| `crates/app/src/drafts/form.rs` | 634 | app | file | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/mod.rs` | 22 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/pattern.rs` | 1928 | app | file | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/pattern_choices.rs` | 342 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/pattern_view.rs` | 417 | app | file | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/plan.rs` | 1383 | app | file | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/property_sheet.rs` | 268 | app | file | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/workflow.rs` | 2473 | app | file | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/workflow/choices.rs` | 238 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/workflow/choices/capture.rs` | 269 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/workflow/choices/mixer.rs` | 124 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/workflow/choices/modulation.rs` | 430 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/workflow/choices/score.rs` | 82 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/workflow/choices/sound.rs` | 157 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/drafts/workflow/selection_tests.rs` | 541 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/drafts/workflow_view.rs` | 830 | app | module | reshape | bespoke parsers beside the parameter tables |
| `crates/app/src/feedback.rs` | 206 | app | module | reshape | module-level verdict |
| `crates/app/src/generation.rs` | 19 | app | module | keep | typed decisions; revision-checked preview |
| `crates/app/src/host_io.rs` | 1474 | app | file | reshape | 40-method port mixes filesystem and codecs |
| `crates/app/src/keys.rs` | 295 | app | file | reshape | module-level verdict |
| `crates/app/src/layout.rs` | 2008 | app | file | replace lens model | every tile carries every lens's state; keep the tiling tree |
| `crates/app/src/lib.rs` | 564 | read directly | file | replace | flat re-exports; 23-field Outcome bag |
| `crates/app/src/links_ui.rs` | 325 | app | module | reshape | module-level verdict |
| `crates/app/src/live_session.rs` | 318 | app | file | keep | groove mirrors synced at one point |
| `crates/app/src/live_session/changes.rs` | 643 | app | file | keep | groove mirrors synced at one point |
| `crates/app/src/live_session/clock.rs` | 167 | app | module | keep | groove mirrors synced at one point |
| `crates/app/src/live_session/song.rs` | 340 | app | module | keep | groove mirrors synced at one point |
| `crates/app/src/live_session/staging.rs` | 274 | app | module | keep | groove mirrors synced at one point |
| `crates/app/src/live_session/takes.rs` | 679 | app | file | keep | groove mirrors synced at one point |
| `crates/app/src/live_session/takes/files.rs` | 127 | app | file | keep | groove mirrors synced at one point |
| `crates/app/src/live_session/takes/summary.rs` | 151 | app | module | keep | groove mirrors synced at one point |
| `crates/app/src/live_session/tests.rs` | 405 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/ops/hardware.rs` | 70 | read directly | module | move | op enums belong at the host wire boundary |
| `crates/app/src/ops/live.rs` | 169 | read directly | module | move | op enums belong at the host wire boundary |
| `crates/app/src/ops/mod.rs` | 75 | read directly | file | move | op enums belong at the host wire boundary |
| `crates/app/src/ops/session.rs` | 83 | read directly | module | move | op enums belong at the host wire boundary |
| `crates/app/src/ops/song.rs` | 698 | read directly | module | move | op enums belong at the host wire boundary |
| `crates/app/src/ops/view.rs` | 60 | read directly | file | move | op enums belong at the host wire boundary |
| `crates/app/src/param_ops.rs` | 1549 | app | file | reshape | two live evaluators; six nudge paths |
| `crates/app/src/param_ops/score.rs` | 184 | app | module | reshape | two live evaluators; six nudge paths |
| `crates/app/src/preview_browser.rs` | 640 | app | file | keep | typed decisions; revision-checked preview |
| `crates/app/src/state.rs` | 683 | app | file | reshape | 15-kind overlay enum matched in about 70 places |
| `crates/app/src/state/help.rs` | 156 | app | file | reshape | 15-kind overlay enum matched in about 70 places |
| `crates/app/src/state/overlay_identity.rs` | 186 | app | file | keep | stamp invalidates stale row mappings |
| `crates/app/src/state/settings.rs` | 375 | app | file | reshape | 15-kind overlay enum matched in about 70 places |
| `crates/app/src/view/arrange.rs` | 2098 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/bank.rs` | 400 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/composition.rs` | 1608 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/effect.rs` | 1744 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/graph.rs` | 1194 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/instrument/mod.rs` | 1442 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/instrument/patchbay.rs` | 276 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/instrument/pods.rs` | 1008 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/instrument/visuals.rs` | 1044 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/instrument/zones.rs` | 184 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/interaction.rs` | 547 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/live_params.rs` | 685 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/macros.rs` | 262 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/midi.rs` | 1043 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/mixer.rs` | 953 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/mod.rs` | 1258 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/orbit.rs` | 486 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/overlays.rs` | 1488 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/pattern.rs` | 3443 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/sample.rs` | 535 | app | file | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/take.rs` | 170 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/src/view/tests.rs` | 4607 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/src/view/text.rs` | 188 | app | module | reshape | controllers import view types; display text decides behaviour |
| `crates/app/tests/app_integration.rs` | 63 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/arrange_pattern_bank_workflows.rs` | 943 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/arrangement_workflow.rs` | 5613 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/authoring_draft.rs` | 687 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/chain_workflow.rs` | 627 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/common.rs` | 346 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/deck_workflow.rs` | 1478 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/devices_audio_deck.rs` | 733 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/file_hub_and_assets.rs` | 2618 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/follow_workflow.rs` | 823 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/format.rs` | 132 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/links_and_modulations.rs` | 1624 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/marquee_selection_and_pods.rs` | 1298 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/material_workflow.rs` | 1583 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/modal_authoring.rs` | 787 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/navigation_confirms_and_hints.rs` | 1495 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/nodes_and_chains.rs` | 728 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/overlays_and_palette.rs` | 1425 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/pattern_and_mixer_workflows.rs` | 3468 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/performance_identity.rs` | 173 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/robustness.rs` | 816 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/sample_catalog.rs` | 366 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/sample_deck_and_slicing.rs` | 974 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/search_and_help.rs` | 584 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/sections_and_live_values.rs` | 1181 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/signal_graph.rs` | 1089 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/studio_sculpt_and_orbit.rs` | 707 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/take_workflow.rs` | 996 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/transport_workflow.rs` | 662 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/workflow_drafts.rs` | 1052 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/app_integration/workflow_session.rs` | 832 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/ghost_projection.rs` | 305 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/keep_conductor.rs` | 145 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/keep_range.rs` | 683 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/keymap_input.rs` | 931 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/app/tests/occurrence_workflows.rs` | 1500 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/Cargo.toml` | 18 | formats-tests-tools-ci | file | reshape | dependency edges move with the crate split; test-only deps listed as normal deps in core and engine |
| `crates/core/src/arrangement_view.rs` | 607 | core | module | keep | pure projections |
| `crates/core/src/assets.rs` | 348 | core | module | reshape | direct filesystem loader beside the injected one |
| `crates/core/src/assets/bundle.rs` | 202 | core | file | reshape | direct filesystem loader beside the injected one |
| `crates/core/src/config.rs` | 316 | core | module | move | UI preferences and viewport paging |
| `crates/core/src/domain.rs` | 434 | core | module | reshape | should be a leaf; imports material, params, dsp |
| `crates/core/src/dsp/biquad.rs` | 1037 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/chorus.rs` | 469 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/contract_tests.rs` | 968 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/src/dsp/delay.rs` | 969 | core | file | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/dynamics.rs` | 993 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/env.rs` | 1852 | core | file | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/filter.rs` | 1356 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/gain.rs` | 845 | core | file | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/lofi.rs` | 291 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/math.rs` | 1564 | core | file | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/meter.rs` | 153 | core | file | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/mod.rs` | 195 | core | file | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/noise.rs` | 502 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/osc.rs` | 728 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/resample.rs` | 122 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/resonator.rs` | 718 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/reverb.rs` | 907 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/sampler_voice.rs` | 475 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/saturate.rs` | 1670 | core | file | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/dsp/slice.rs` | 911 | core | module | split out | own crate once its imports of mixer, rack, sampler and filter_patterns are reversed; internals keep |
| `crates/core/src/evaluate.rs` | 491 | core | module | keep | pure projections |
| `crates/core/src/filter_patterns.rs` | 823 | core | module | reshape | compiled pattern belongs with dsp |
| `crates/core/src/follow.rs` | 732 | core | module | move | UI preferences and viewport paging |
| `crates/core/src/lib.rs` | 26 | core | file | reshape | module layering |
| `crates/core/src/live.rs` | 871 | core | module | keep | pure projections |
| `crates/core/src/macros.rs` | 154 | core | module | keep | pure data |
| `crates/core/src/material/compile.rs` | 2065 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/demo.rs` | 261 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/eval.rs` | 3111 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/eval_events.rs` | 1197 | core | module | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/live.rs` | 994 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/meter.rs` | 429 | core | module | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/mod.rs` | 53 | core | module | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/mutate.rs` | 1455 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/set.rs` | 386 | core | module | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/sheets.rs` | 1015 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/tests.rs` | 7240 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/src/material/trace.rs` | 2154 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/types.rs` | 2186 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/material/validate.rs` | 1310 | core | file | reshape | keep Edit, mutate and the evaluator; private Project fields, typed ids, one transform table |
| `crates/core/src/midi_map.rs` | 777 | core | module | keep | pure data |
| `crates/core/src/mixer/effect_params.rs` | 563 | core | file | reshape | EffectDevice and patches all pub; Rack half pub |
| `crates/core/src/mixer/effects.rs` | 632 | core | file | reshape | EffectDevice and patches all pub; Rack half pub |
| `crates/core/src/mixer/flags.rs` | 107 | core | module | reshape | EffectDevice and patches all pub; Rack half pub |
| `crates/core/src/mixer/mod.rs` | 131 | core | module | reshape | EffectDevice and patches all pub; Rack half pub |
| `crates/core/src/mixer/rack.rs` | 1196 | core | file | reshape | EffectDevice and patches all pub; Rack half pub |
| `crates/core/src/mixer/tests.rs` | 649 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/src/mixer/validate.rs` | 392 | core | module | reshape | EffectDevice and patches all pub; Rack half pub |
| `crates/core/src/music.rs` | 2163 | core | module | keep | pure |
| `crates/core/src/params.rs` | 3339 | core | module | reshape | 28 ParamRef ladders; two address-validity rules |
| `crates/core/src/params/score.rs` | 353 | core | file | reshape | 28 ParamRef ladders; two address-validity rules |
| `crates/core/src/playback.rs` | 833 | core | module | keep | pure projections |
| `crates/core/src/playback/clocks.rs` | 502 | core | file | keep | pure projections |
| `crates/core/src/presets.rs` | 396 | core | module | keep | pure data |
| `crates/core/src/rack/compile.rs` | 431 | core | file | keep, reshape edges | RackPatch and RackZone encapsulation and parameter tables are sound |
| `crates/core/src/rack/mod.rs` | 37 | core | module | keep, reshape edges | RackPatch and RackZone encapsulation and parameter tables are sound |
| `crates/core/src/rack/modules.rs` | 1927 | core | file | keep, reshape edges | RackPatch and RackZone encapsulation and parameter tables are sound |
| `crates/core/src/rack/params.rs` | 1304 | core | file | keep, reshape edges | RackPatch and RackZone encapsulation and parameter tables are sound |
| `crates/core/src/rack/templates.rs` | 814 | core | module | keep, reshape edges | RackPatch and RackZone encapsulation and parameter tables are sound |
| `crates/core/src/rack/tests.rs` | 659 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/src/rack/types.rs` | 2879 | core | file | keep, reshape edges | RackPatch and RackZone encapsulation and parameter tables are sound |
| `crates/core/src/runtime.rs` | 1482 | core, cross-crate | file | move | engine-to-app telemetry contract, not domain |
| `crates/core/src/sampler.rs` | 2505 | core | module | split | pure codecs stay; library browser and filesystem scanning leave |
| `crates/core/src/sampler/tests.rs` | 157 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/src/score.rs` | 904 | core | file | keep, reshape | boundary type; 19 pub fields |
| `crates/core/src/store.rs` | 1301 | core, cross-crate | module | move out of core | session lock, env reads, socket paths |
| `crates/core/src/take.rs` | 1388 | core | module | keep, reshape differ | 406-line hand-written project differ |
| `crates/core/src/take/review.rs` | 152 | core | module | keep, reshape differ | 406-line hand-written project differ |
| `crates/core/src/timeline.rs` | 281 | core | file | keep | pure projections |
| `crates/core/tests/core_integration.rs` | 10 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/tests/core_integration/arrangement_projection.rs` | 834 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/tests/core_integration/follow_projection.rs` | 409 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/tests/core_integration/material_core.rs` | 683 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/core/tests/core_integration/playback_projection.rs` | 541 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/engine/Cargo.toml` | 22 | formats-tests-tools-ci | file | reshape | dependency edges move with the crate split; test-only deps listed as normal deps in core and engine |
| `crates/engine/src/audio/capture.rs` | 584 | engine | file | keep | real-time kernel; no cross-thread state in voices |
| `crates/engine/src/audio/engine.rs` | 1074 | engine | file | keep | real-time kernel; no cross-thread state in voices |
| `crates/engine/src/audio/input.rs` | 633 | engine | file | reshape | backend code mixed with the callback |
| `crates/engine/src/audio/mod.rs` | 68 | engine | file | reshape | public API |
| `crates/engine/src/audio/render.rs` | 1326 | engine | file | reshape | 16 entry points; compiles the authored project; second tempo mapping |
| `crates/engine/src/audio/runtime.rs` | 2271 | engine | file | split | backend, callback driver and control API in one 2,271-line file |
| `crates/engine/src/audio/scheduler.rs` | 357 | engine | file | keep | real-time kernel; no cross-thread state in voices |
| `crates/engine/src/audio/shared.rs` | 1428 | engine | file | keep, reshape surface | thread-ownership rules by convention |
| `crates/engine/src/audio/tests.rs` | 6398 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/engine/src/audio/voice_pool.rs` | 1731 | engine | file | keep | real-time kernel; no cross-thread state in voices |
| `crates/engine/src/audio/voices.rs` | 520 | engine | file | keep | real-time kernel; no cross-thread state in voices |
| `crates/engine/src/lib.rs` | 19 | engine | file | keep | deny lints |
| `crates/engine/src/midi.rs` | 866 | engine | file | keep | lock-free ring with loss accounting |
| `crates/engine/src/midi/controller.rs` | 192 | engine | file | keep | lock-free ring with loss accounting |
| `crates/engine/src/mix_engine.rs` | 3219 | engine | file | split | strip processing written out per rack role; 491-line adopt_prepared |
| `crates/engine/src/mix_engine/tests.rs` | 2536 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/engine/src/modular_voice/mod.rs` | 1530 | engine | file | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/drive.rs` | 220 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/env.rs` | 175 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/filter.rs` | 303 | engine | file | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/lfo.rs` | 135 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/lofi.rs` | 137 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/mod.rs` | 401 | engine | file | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/noise.rs` | 188 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/out.rs` | 173 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/resonator.rs` | 291 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/sampler.rs` | 222 | engine | file | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/vca.rs` | 109 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/nodes/vco.rs` | 312 | engine | module | keep | compiled graph, static dispatch, composes core dsp |
| `crates/engine/src/modular_voice/tests.rs` | 4213 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/engine/src/test_fixtures.rs` | 983 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/engine/tests/engine_integration.rs` | 4 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/engine/tests/engine_integration/live_compile.rs` | 430 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/formats/Cargo.toml` | 22 | formats-tests-tools-ci | file | reshape | dependency edges move with the crate split; test-only deps listed as normal deps in core and engine |
| `crates/formats/src/bundle.rs` | 65 | formats-tests-tools-ci | module | keep | strict, bounded, no migration code |
| `crates/formats/src/config.rs` | 123 | formats-tests-tools-ci | module | move | OS discovery belongs to the host |
| `crates/formats/src/dto/config.rs` | 536 | formats-tests-tools-ci | file | reshape | Project decoded unvalidated; hand-written mirrors; defaults copied from core |
| `crates/formats/src/dto/inspect.rs` | 258 | formats-tests-tools-ci, cross-crate | file | move | wire projection used only by the host |
| `crates/formats/src/dto/mod.rs` | 904 | formats-tests-tools-ci | file | reshape | Project decoded unvalidated; hand-written mirrors; defaults copied from core |
| `crates/formats/src/dto/project.rs` | 2159 | formats-tests-tools-ci | file | reshape | Project decoded unvalidated; hand-written mirrors; defaults copied from core |
| `crates/formats/src/dto/rack.rs` | 1742 | formats-tests-tools-ci | file | reshape | Project decoded unvalidated; hand-written mirrors; defaults copied from core |
| `crates/formats/src/dto/take.rs` | 197 | formats-tests-tools-ci | file | keep |  |
| `crates/formats/src/filter_grooves.rs` | 117 | formats-tests-tools-ci | module | keep | strict, bounded, no migration code |
| `crates/formats/src/lib.rs` | 260 | formats-tests-tools-ci | file | keep | strict, bounded, no migration code |
| `crates/formats/src/midi_profile.rs` | 37 | formats-tests-tools-ci | module | keep | strict, bounded, no migration code |
| `crates/formats/src/presets.rs` | 216 | formats-tests-tools-ci | module | move | OS discovery belongs to the host |
| `crates/formats/src/preview.rs` | 83 | formats-tests-tools-ci | module | reshape | re-derives fields from raw JSON |
| `crates/formats/src/project.rs` | 121 | formats-tests-tools-ci | module | keep | strict, bounded, no migration code |
| `crates/formats/src/rbs/automation.rs` | 1112 | formats-tests-tools-ci | file | reshape | functions of 998, 660 and 564 lines; ambient preset lookup |
| `crates/formats/src/rbs/calibration.rs` | 1093 | formats-tests-tools-ci | module | undetermined | sized, not reviewed in depth |
| `crates/formats/src/rbs/controls.rs` | 1113 | formats-tests-tools-ci | file | undetermined | sized, not reviewed in depth |
| `crates/formats/src/rbs/convert.rs` | 1184 | formats-tests-tools-ci | file | reshape | functions of 998, 660 and 564 lines; ambient preset lookup |
| `crates/formats/src/rbs/mod.rs` | 231 | formats-tests-tools-ci | module | keep | feature-gated importer |
| `crates/formats/src/rbs/model.rs` | 345 | formats-tests-tools-ci | module | keep | feature-gated importer |
| `crates/formats/src/rbs/parse_iff.rs` | 585 | formats-tests-tools-ci | file | keep | feature-gated importer |
| `crates/formats/src/rbs/parse_smf.rs` | 639 | formats-tests-tools-ci | module | keep | feature-gated importer |
| `crates/formats/src/rbs/patterns.rs` | 508 | formats-tests-tools-ci | module | reshape | functions of 998, 660 and 564 lines; ambient preset lookup |
| `crates/formats/src/rbs/sections.rs` | 755 | formats-tests-tools-ci | module | reshape | functions of 998, 660 and 564 lines; ambient preset lookup |
| `crates/formats/src/rbs/tests.rs` | 2595 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/formats/src/resources.rs` | 75 | formats-tests-tools-ci | module | move | OS discovery belongs to the host |
| `crates/formats/src/samples.rs` | 44 | formats-tests-tools-ci | module | move | OS discovery belongs to the host |
| `crates/formats/src/take.rs` | 607 | formats-tests-tools-ci | module | keep | strict, bounded, no migration code |
| `crates/formats/tests/persistence_codecs.rs` | 1351 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/formats/tests/project_identity.rs` | 170 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/formats/tests/rack_mod_trigger.rs` | 21 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/Cargo.toml` | 29 | formats-tests-tools-ci | file | reshape | dependency edges move with the crate split; test-only deps listed as normal deps in core and engine |
| `crates/gui/assets/fonts/IntelOneMono-Bold.ttf` |  | none | none | not examined |  |
| `crates/gui/assets/fonts/IntelOneMono-OFL.txt` | 93 | none | none | not examined |  |
| `crates/gui/assets/fonts/IntelOneMono-Regular.ttf` |  | none | none | not examined |  |
| `crates/gui/assets/fonts/JetBrainsMono-Bold.ttf` |  | none | none | not examined |  |
| `crates/gui/assets/fonts/JetBrainsMono-Regular.ttf` |  | none | none | not examined |  |
| `crates/gui/assets/fonts/OFL.txt` | 93 | none | none | not examined |  |
| `crates/gui/src/chrome.rs` | 1406 | gui | file | keep | header scale source |
| `crates/gui/src/chrome/header.rs` | 595 | gui | file | keep | header scale source |
| `crates/gui/src/decks/arrange/mod.rs` | 2139 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/arrange/overview.rs` | 432 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/arrange/placements.rs` | 1603 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/arrange/roll.rs` | 259 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/bank.rs` | 2490 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/cable_graph.rs` | 2463 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/composition.rs` | 307 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/effect/drive.rs` | 187 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/effect/dynamics.rs` | 423 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/effect/eq.rs` | 369 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/effect/filter.rs` | 447 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/effect/mod.rs` | 591 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/effect/reverb.rs` | 210 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/effect/time.rs` | 318 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/graph.rs` | 539 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/instrument/bus.rs` | 1715 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/instrument/cards.rs` | 1434 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/instrument/mod.rs` | 214 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/instrument/panel.rs` | 433 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/instrument/patchbay.rs` | 247 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/instrument/tests.rs` | 1576 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/src/decks/instrument/visuals/mod.rs` | 896 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/instrument/visuals/plots.rs` | 1049 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/instrument/zones.rs` | 878 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/macros.rs` | 1196 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/material_rack.rs` | 1280 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/midi.rs` | 2163 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/mixer.rs` | 2622 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/mod.rs` | 1463 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/orbit.rs` | 559 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/output.rs` | 423 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/pattern.rs` | 4252 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/sample.rs` | 1753 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/sound_link.rs` | 54 | gui | module | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/take.rs` | 828 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/decks/vis.rs` | 612 | gui | file | reshape | no lens contract; draw functions up to 1,087 lines |
| `crates/gui/src/display.rs` | 2164 | gui | file | keep | display list, text atlas, offscreen capture |
| `crates/gui/src/font.rs` | 1698 | gui | file | keep | display list, text atlas, offscreen capture |
| `crates/gui/src/gpu/bloom.wgsl` | 57 | gui | module | keep | wgpu confined here; grow-only buffers |
| `crates/gui/src/gpu/mod.rs` | 1330 | gui | file | keep | wgpu confined here; grow-only buffers |
| `crates/gui/src/gpu/scope.wgsl` | 79 | gui | module | keep | wgpu confined here; grow-only buffers |
| `crates/gui/src/gpu/sdf_quad.wgsl` | 189 | gui | module | keep | wgpu confined here; grow-only buffers |
| `crates/gui/src/gpu/slug.wgsl` | 312 | gui | module | keep | wgpu confined here; grow-only buffers |
| `crates/gui/src/headless.rs` | 353 | gui | file | keep | display list, text atlas, offscreen capture |
| `crates/gui/src/hit.rs` | 1692 | gui | file | keep, reshape | shapes and z-order sound; 179 variants with semantics elsewhere |
| `crates/gui/src/icon.rs` | 222 | gui | file | keep | display list, text atlas, offscreen capture |
| `crates/gui/src/keys.rs` | 180 | gui | file | keep | display list, text atlas, offscreen capture |
| `crates/gui/src/layout.rs` | 414 | gui | file | split | pure layout solve stays; session measurement leaves |
| `crates/gui/src/lib.rs` | 1989 | gui, cross-crate | file | split | owns the main loop and drives the session |
| `crates/gui/src/metrics.rs` | 318 | gui | file | reshape | three scale values in circulation |
| `crates/gui/src/overlays/authoring.rs` | 775 | gui | module | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/browser.rs` | 378 | gui | module | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/file_hub.rs` | 713 | gui | file | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/groove_browser.rs` | 192 | gui | module | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/help.rs` | 502 | gui | file | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/hud.rs` | 1131 | gui | file | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/mod.rs` | 609 | gui | file | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/palette.rs` | 205 | gui | module | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/preset_browser.rs` | 132 | gui | module | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/settings.rs` | 125 | gui | module | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/sheet.rs` | 556 | gui | file | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/song_props.rs` | 72 | gui | module | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/overlays/split_browser.rs` | 319 | gui | module | keep | sheet shell uniform; jam HUD unscaled |
| `crates/gui/src/pointer/binding.rs` | 93 | gui | module | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/click.rs` | 1106 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/click/activate.rs` | 450 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/click/controls.rs` | 402 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/click/materials.rs` | 286 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/click/radial.rs` | 537 | gui | module | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/click/selection.rs` | 362 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/click/workspace.rs` | 107 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/drag.rs` | 286 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/geometry.rs` | 1330 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/lens_hit.rs` | 147 | gui | module | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/marquee.rs` | 263 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/mod.rs` | 2071 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/motion.rs` | 173 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/motion/control.rs` | 148 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/motion/material.rs` | 356 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/motion/sample.rs` | 95 | gui | module | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/motion/score.rs` | 249 | gui | module | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/motion/workspace.rs` | 95 | gui | module | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/patch.rs` | 136 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/promote.rs` | 883 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/scroll.rs` | 266 | gui | file | reshape | classifiers with wildcard arms; drawing inside the controller |
| `crates/gui/src/pointer/tests.rs` | 5098 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/src/pointer/tests/list_tiles.rs` | 405 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/src/pointer/tests/material_gestures.rs` | 219 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/src/pointer/tests/patch_cable.rs` | 235 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/src/pointer/tests/sheet_gestures.rs` | 501 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/src/theme.rs` | 1491 | gui | file | keep | colour construction private |
| `crates/gui/src/widgets/layout_stack.rs` | 645 | gui | file | reshape | pill primitive unused outside; widgets living in decks |
| `crates/gui/src/widgets/mod.rs` | 31 | gui | module | reshape | pill primitive unused outside; widgets living in decks |
| `crates/gui/src/widgets/param_pill_strip.rs` | 608 | gui | module | reshape | pill primitive unused outside; widgets living in decks |
| `crates/gui/src/widgets/primitives.rs` | 553 | gui | file | reshape | pill primitive unused outside; widgets living in decks |
| `crates/gui/src/widgets/radial_halo.rs` | 1602 | gui | file | reshape | pill primitive unused outside; widgets living in decks |
| `crates/gui/src/widgets/rotary_dial.rs` | 232 | gui | module | reshape | pill primitive unused outside; widgets living in decks |
| `crates/gui/src/widgets/studio.rs` | 972 | gui | file | reshape | pill primitive unused outside; widgets living in decks |
| `crates/gui/tests/gpu.rs` | 29 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/arrange_and_graph.rs` | 2333 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/capture.rs` | 47 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/common.rs` | 725 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/fx.rs` | 504 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/mixer_and_metering.rs` | 766 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/patterns_and_overlays.rs` | 1677 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/rack_and_zones.rs` | 1258 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/sample_deck.rs` | 501 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/shaders.rs` | 220 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu/staging_macros_devices.rs` | 1131 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/gpu_slug.rs` | 694 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/pointer_hit_dispatch.rs` | 5886 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/pointer_hit_dispatch/lens_sources.rs` | 342 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `crates/gui/tests/pointer_hit_dispatch/sample_markers.rs` | 270 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `docs/SUMMARY.md` | 28 | none | none | not examined |  |
| `docs/guide/01-quick-tour.md` | 133 | read in full | file | keep, revise names | workflows used for the live pass; lens and object names differ from the editor in places |
| `docs/guide/02-patterns-and-algebra.md` | 115 | read in full | file | keep, revise names | workflows used for the live pass; lens and object names differ from the editor in places |
| `docs/guide/03-instruments-and-assets.md` | 133 | read in full | file | keep, revise names | workflows and contracts for the behaviour inventory: preview and keep, rides, recording, takes, devices |
| `docs/guide/04-mixing-fx-and-routing.md` | 95 | read in full | file | keep, revise names | workflows and contracts for the behaviour inventory: preview and keep, rides, recording, takes, devices |
| `docs/guide/05-macros-and-modulation.md` | 81 | read in full | file | keep, revise names | workflows and contracts for the behaviour inventory: preview and keep, rides, recording, takes, devices |
| `docs/guide/06-devices-audio-and-midi.md` | 111 | read in full | file | keep, revise names | workflows and contracts for the behaviour inventory: preview and keep, rides, recording, takes, devices |
| `docs/guide/07-performing-and-takes.md` | 89 | read in full | file | keep, revise names | workflows and contracts for the behaviour inventory: preview and keep, rides, recording, takes, devices |
| `docs/guide/08-cli-scripting-and-live-ctl.md` | 202 | read in full | file | rewrite with the wire | documents request shapes and mode strings that will change |
| `docs/guide/README.md` | 63 | none | none | not examined |  |
| `docs/index.md` | 80 | none | none | not examined |  |
| `docs/screenshots/01-arrange.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/02-signal-graph.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/03-mixer.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/04-rack-zones.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/05-rack-panel.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/06-fx-filter-pcf.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/07-macros-deck.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/08-pattern-substeps.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/09-jam-perform.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/10-studio-light.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/11-rack-patchbay.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/12-devices-audio.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/13-devices-midi.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/14-preset-browser.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/15-take-deck.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/16-action-palette.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/17-settings-neon.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/18-sample-deck.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/19-composition-graph.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/screenshots/20-sound-design.png` |  | formats-tests-tools-ci | inventory | regenerate | generated by tools/render_docs_screenshots.rs; CI compares nothing |
| `docs/spec/arrangement-space-figure.html` | 968 | none | none | not examined |  |
| `docs/spec/arrangement-space.md` | 533 | specs (read in full) | file | rewrite per statement | 445 statements classified; 19 of 28 checked structural rules false |
| `docs/spec/arrangement-space.svg` | 298 | none | none | not examined |  |
| `docs/spec/design-system.md` | 175 | specs (read in full) | file | rewrite per statement | 445 statements classified; 19 of 28 checked structural rules false |
| `docs/spec/dsp-and-audio-engine.md` | 136 | specs (read in full) | file | rewrite per statement | 445 statements classified; 19 of 28 checked structural rules false |
| `docs/spec/lenses-and-interaction.md` | 243 | specs (read in full) | file | rewrite per statement | 445 statements classified; 19 of 28 checked structural rules false |
| `docs/spec/material-and-timing.md` | 214 | specs (read in full) | file | rewrite per statement | 445 statements classified; 19 of 28 checked structural rules false |
| `docs/spec/meridian.mp3` |  | none | none | not examined |  |
| `docs/spec/protocols.md` | 151 | specs (read in full) | file | rewrite per statement | 445 statements classified; 19 of 28 checked structural rules false |
| `docs/verification.md` | 101 | formats-tests-tools-ci | module | reshape | gate 6 text disagrees with AGENTS.md and CI |
| `examples/agent-session/README.md` | 34 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/agent-session/mixer.jsonl` | 4 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/agent-session/session.jsonl` | 6 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/LICENSE.md` | 5 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/README.md` | 78 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/build.rs` | 3797 | formats-tests-tools-ci | file | reshape | builders of 2,398, 2,128 and 913 lines with copied helpers |
| `examples/demo/project.json` | 8180 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/samples/arp-pluck.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/samples/brass-pad.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/samples/cyber-hat.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/samples/gated-snare.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/samples/linndrum-kick.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/demo/samples/reese-bass.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/drum-machines/LICENSE.md` | 3 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/drum-machines/README.md` | 32 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/drum-machines/build.jsonl` | 92 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/drum-machines/project.json` | 12444 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/fivefold-live/LICENSE.md` | 5 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/fivefold-live/README.md` | 99 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/fivefold-live/compose.py` | 178 | formats-tests-tools-ci | file | reshape | rewrites its own input; not run in CI |
| `examples/fivefold-live/perform.keys.jsonl` | 19 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/fivefold-live/project.json` | 4987 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/fivefold-live/samples/clap.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/fivefold-live/setup.keys.jsonl` | 2 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/fivefold-live/takes/set.take.jsonl` | 19 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/glass-cathedral/LICENSE.md` | 5 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/glass-cathedral/README.md` | 66 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/glass-cathedral/build.rs` | 1664 | formats-tests-tools-ci | file | reshape | builders of 2,398, 2,128 and 913 lines with copied helpers |
| `examples/glass-cathedral/project.json` | 3057 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/iron-circuit/LICENSE.md` | 5 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/iron-circuit/README.md` | 72 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/iron-circuit/build.rs` | 3088 | formats-tests-tools-ci | file | reshape | builders of 2,398, 2,128 and 913 lines with copied helpers |
| `examples/iron-circuit/project.json` | 8058 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/LICENSE.md` | 3 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/README.md` | 63 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/authoring.keys.jsonl` | 16 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/build.jsonl` | 66 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/deck.keys.jsonl` | 6 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/performance.keys.jsonl` | 9 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/project.json` | 1837 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/sounds.keys.jsonl` | 9 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/material-lab/transport.keys.jsonl` | 5 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/meridian/LICENSE.md` | 3 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/meridian/README.md` | 38 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/meridian/perform.keys.jsonl` | 4 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/meridian/project.json` | 5182 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/meridian/takes/lead.take.jsonl` | 4 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/midnight-pulse/project.json` | 4812 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/shared-ground/LICENSE.md` | 3 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/shared-ground/README.md` | 45 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/shared-ground/build.jsonl` | 107 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/shared-ground/project.json` | 5300 | formats-tests-tools-ci | inventory | data | inventoried; four script schemas |
| `examples/support/showcase.rs` | 195 | formats-tests-tools-ci | file | reshape | builders of 2,398, 2,128 and 913 lines with copied helpers |
| `factory-samples/edm-kit/01-bd.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/02-sd.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/03-lt.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/04-mt.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/05-ht.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/06-rs.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/07-ch.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/08-cp.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/09-cr.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/10-rd.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/edm-kit/11-oh.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/01-bd.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/02-sd.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/03-lt.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/04-mt.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/05-ht.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/06-rs.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/07-ch.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/08-cp.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/09-cb.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/10-cy.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/11-oh.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/12-lc.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/13-mc.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/14-hc.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/15-cl.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-808/16-ma.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/01-bd.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/02-sd.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/03-lt.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/04-mt.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/05-ht.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/06-rs.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/07-ch.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/08-cp.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/09-cr.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/10-rd.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-samples/tr-909/11-oh.wav` |  | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-sources/edm-kit/project.json` | 3669 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-sources/tr-808/project.json` | 4399 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `factory-sources/tr-909/project.json` | 3555 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/analog-clap.json` | 203 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/analog-cowbell.json` | 217 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/analog-kick.json` | 312 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/analog-rim.json` | 318 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/analog-snare.json` | 346 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/analog-tom.json` | 346 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-bd.json` | 292 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-ch.json` | 283 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-cp.json` | 258 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-cr.json` | 341 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-ht.json` | 245 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-lt.json` | 245 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-mt.json` | 245 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-oh.json` | 358 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-rd.json` | 332 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-rs.json` | 262 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/edm-kit-sd.json` | 305 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/fm-cymbal.json` | 253 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/fm-hat.json` | 253 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-bd.json` | 257 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-cb.json` | 253 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-ch.json` | 299 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-cl.json` | 146 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-cp.json` | 249 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-cy.json` | 392 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-hc.json` | 171 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-ht.json` | 211 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-lc.json` | 171 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-lt.json` | 211 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-ma.json` | 140 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-mc.json` | 171 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-mt.json` | 211 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-oh.json` | 320 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-rs.json` | 213 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-808-sd.json` | 266 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-bd.json` | 241 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-ch.json` | 286 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-cp.json` | 250 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-cr.json` | 346 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-ht.json` | 266 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-lt.json` | 266 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-mt.json` | 266 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-oh.json` | 286 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-rd.json` | 337 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-rs.json` | 233 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/drums/tr-909-sd.json` | 275 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/filter_grooves.json` | 230 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/kits/edm-kit-synth.json` | 3000 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/kits/edm-kit.json` | 666 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/kits/tr-808-synth.json` | 3444 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/kits/tr-808.json` | 961 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/kits/tr-909-synth.json` | 2886 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/kits/tr-909.json` | 666 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/acid-303.json` | 242 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/brass-pad.json` | 307 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/closed-hat.json` | 185 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/kick.json` | 346 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/open-hat.json` | 185 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/pluck.json` | 339 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/pulse-lead.json` | 358 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/reese.json` | 334 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/snare.json` | 346 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/sub-bass.json` | 254 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `presets/synth/warm-pad.json` | 318 | formats-tests-tools-ci | inventory | data | inventoried; regenerated by the factory tool where generated |
| `src/bin/cadence-midi.rs` | 216 | host | file | keep |  |
| `src/host/ctl.rs` | 806 | host | file | keep |  |
| `src/host/gui.rs` | 1012 | host | file | reshape | owns recorder and recovery for one mode only |
| `src/host/io.rs` | 451 | host | file | keep |  |
| `src/host/kit_render.rs` | 822 | host | file | replace | kit maths and policy belong below the host |
| `src/host/mcp.rs` | 984 | host | file | reshape | parallel request builders; separate script envelope |
| `src/host/mod.rs` | 1357 | host | file | reshape | effect applier keeps; no session driver |
| `src/host/protocol/listen.rs` | 342 | host | file | reshape | string-valued state; solo rules in the host |
| `src/host/protocol/mod.rs` | 2488 | host | file | split | 14 responsibilities; untyped responses |
| `src/host/protocol/state_json.rs` | 223 | host | file | reshape | string-valued state; solo rules in the host |
| `src/host/protocol/wire/actions.rs` | 1252 | host, gui-host-callers | file | keep | typed, exhaustive, round-trip tested |
| `src/host/protocol/wire/mod.rs` | 248 | host, gui-host-callers | file | keep | typed, exhaustive, round-trip tested |
| `src/host/protocol/wire/primitives.rs` | 597 | host, gui-host-callers | file | keep | typed, exhaustive, round-trip tested |
| `src/host/protocol/wire/tests.rs` | 533 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `src/host/recording.rs` | 355 | host | file | keep |  |
| `src/host/recovery.rs` | 344 | host | module | keep |  |
| `src/host/script.rs` | 520 | host | file | reshape | parallel request builders; separate script envelope |
| `src/lib.rs` | 2 | host | file | keep |  |
| `src/main.rs` | 1293 | host | file | reshape | 489-line run; no mode type |
| `tests/audio_invariants.rs` | 1665 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/common/mod.rs` | 208 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration.rs` | 28 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/asset_readiness.rs` | 508 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/audio_recording.rs` | 998 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/cli.rs` | 1983 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/ctl_bridge.rs` | 2134 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/dsp_eq_limiter_fm.rs` | 738 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/external_presets.rs` | 2191 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/live_staging_midi_pan.rs` | 1518 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/live_workflow.rs` | 1505 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/macros.rs` | 1531 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/modular_rack.rs` | 1511 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/rack_zones_bounce.rs` | 1476 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/integration/zone_params_and_routing.rs` | 1469 | formats-tests-tools-ci | module | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `tests/rbs_import.rs` | 2944 | formats-tests-tools-ci | file | tests: follow the code | rewritten with the code they pin; hermetic host; shared support |
| `theme/cadence.css` | 36 | none | none | not examined |  |
| `theme/favicon.png` |  | none | none | not examined |  |
| `theme/favicon.svg` | 126 | none | none | not examined |  |
| `tools/audition.rs` | 265 | formats-tests-tools-ci | file | keep | factory check renders twice and compares |
| `tools/audition/score.rs` | 169 | formats-tests-tools-ci | file | keep | factory check renders twice and compares |
| `tools/factory.rs` | 55 | formats-tests-tools-ci | file | keep | factory check renders twice and compares |
| `tools/factory/catalog.rs` | 353 | formats-tests-tools-ci | file | keep | factory check renders twice and compares |
| `tools/factory/recipes.rs` | 46 | formats-tests-tools-ci | module | keep | factory check renders twice and compares |
| `tools/factory/render.rs` | 269 | formats-tests-tools-ci | file | keep | factory check renders twice and compares |
| `tools/render_docs_screenshots.rs` | 2047 | formats-tests-tools-ci | file | reshape | 1,689-line main; writes project fields directly |

## Document statements

### `ARCHITECTURE.md`, `AGENTS.md` and `REFACTOR.md`: every claim checked against the code

Verdicts are the claims pass's own. `ctrl/`, `app/`, `core/`, `engine/`, `gui/`, `formats/`, `host/` and `root/` abbreviate the crate source directories.

##### ARCHITECTURE.md

| # | Doc:line | Claim | Verdict | Evidence | Note |
|---|---|---|---|---|---|
| 1 | A:3 | Doc "describes the target design" | UNCHECKABLE | — | Framing only; every claim below is still checked against the code |
| 2 | A:9 | No layout or open editor determines musical ownership | UNCHECKABLE | — | Design property |
| 3 | A:13-16 | Four workflow questions | UNCHECKABLE | — | Product goals |
| 4 | A:18-25 | Linked spec, guide and verification files exist | TRUE | root/docs/spec/*.md, root/docs/guide/README.md | Anchors exist too |
| 5 | A:21 | "single-clock timeline" | UNCHECKABLE | core/timeline.rs:112 | Ambiguous summary of a spec; the engine also keeps its own step clock (engine/audio/scheduler.rs:44-60) |
| 6 | A:22 | Pure DSP library, PDC, 32-bit float | TRUE | core/dsp/, engine/mix_engine.rs | |
| 7 | A:24 | Textureless Slug typography | TRUE | gui/gpu/mod.rs:184-190 | Glyphs use storage buffers; the only texture is bloom/headless :1213 |
| 8 | A:25 | `--script`, `--stdio`, `--ctl`, `cadence mcp` interfaces | TRUE | host/script.rs:44, host/protocol/mod.rs:1667, host/ctl.rs, host/mcp.rs:26 | |
| 9 | A:31 | Six systems on six crates, "so illegal dependencies fail to compile" | PARTIAL | root/Cargo.toml | Crate edges are enforced, but S3 (live) and S4 (workspace) share cadence-app, so S3→S4 is not enforced |
| 10 | A:35 | S1 "Atomic EditTx" | STALE | core/material/types.rs:753 | Only `enum Edit` exists |
| 11 | A:35 | S1 Rack-as-Channel, EntityRef, ParamRef/ParamSpec | TRUE | core/mixer/rack.rs:568, core/params.rs:841/975/1521 | |
| 12 | A:36 | S2 stateless evaluator, ScoreWindow, sub-block engine, PDC | TRUE | core/material/eval.rs:24 | No RefCell in core/material |
| 13 | A:37 | S3 "Single-Clock Transport · Unified Audition" | PARTIAL | app/live_session.rs:50-58 | Audition is two independent Options resolved by precedence |
| 14 | A:38 | S4 "Self-Contained Lenses · Composable OverlayStack" | PARTIAL | ctrl/editor/workspace.rs:205-222, app/state.rs:155 | See #194, #143 |
| 15 | A:39 | S5 "Shared Scene Widgets · Complete Theme Tokens" | PARTIAL | gui/widgets/ | See #225-230 |
| 16 | A:40 | S6 "All serde DTOs" | TRUE | crates/*/Cargo.toml | serde appears only in formats and the root bin |
| 17 | A:40 | S6 "Unified HostSession" | FALSE | host/gui.rs:668, host/protocol/mod.rs:1667 | No such type; there are two drivers |
| 18 | A:42-53 | System dependency arrows | TRUE | Cargo manifests | At crate granularity |
| 19 | A:60 | Core box: DSP, codecs, ZERO serde | TRUE | root/crates/core/Cargo.toml | Deps: anyhow, symphonia, tempfile, wavicle |
| 20 | A:61 | Engine ZERO serde | TRUE | root/crates/engine/Cargo.toml | |
| 21 | A:62 | App ZERO serde | TRUE | root/crates/app/Cargo.toml | Depends on core only |
| 22 | A:62 | App ZERO I/O | PARTIAL | ctrl/dispatch/playback/assets/decoder.rs:13/68 | Spawns a thread, reads the clock, encodes WAV |
| 23 | A:63 | GUI ZERO serde | TRUE | root/crates/gui/Cargo.toml | |
| 24 | A:64 | Formats "owns disk serde" | PARTIAL | root/src/main.rs:408 | Host serializes the render report to disk itself |
| 25 | A:65 | Host box "HostSession" | STALE | — | Does not exist |
| 26 | A:65 | Host box "CoreHostIo" | STALE | host/io.rs:33 | It is `FormatsHostIo` |
| 27 | A:67-75 | Crate edges as drawn, no others | TRUE | Cargo manifests | gui→core and app→formats are dev-deps only |
| 28 | A:80 | Core owns validated domain primitives | TRUE | core/domain.rs:58/143/219/289 | Project itself has raw fields (#248) |
| 29 | A:80 | Stateless evaluator, flat ScoreWindow compiler | TRUE | core/material/eval.rs:24, compile.rs | |
| 30 | A:80 | All pure composable DSP in core | TRUE | core/dsp/ | 23 engine files and 22 app files import it |
| 31 | A:80 | RIFF codecs and bounded atomic byte I/O helpers | TRUE | core/store.rs:513, core/sampler.rs | Core also reads env (store.rs:96-105, 1008-1030) and the fs directly (sampler.rs:1817-1828) |
| 32 | A:80 | Core zero serde/serde_json | TRUE | root/crates/core/Cargo.toml | |
| 33 | A:80 | Core zero audio/MIDI/windowing backends, zero GUI | TRUE | root/crates/core/Cargo.toml | |
| 34 | A:80 | Core zero third-party song importers | TRUE | formats/lib.rs:20 | core/config.rs:113 mentions `.rbs` only in a comment |
| 35 | A:81 | Engine: lock-free orchestration, voice pool, router with PDC | TRUE | engine/audio/voice_pool.rs:237, engine/mix_engine.rs | |
| 36 | A:81 | CPAL/midir streaming, SPSC rings | TRUE | engine/audio/shared.rs:475-508, engine/midi.rs:105 | |
| 37 | A:81 | Parallel offline WAV/stem rendering | TRUE | engine/audio/render.rs:669 | Determinism not executed |
| 38 | A:81 | Engine zero serde | TRUE | root/crates/engine/Cargo.toml | |
| 39 | A:81 | Engine has zero duplicated DSP math | PARTIAL | engine/modular_voice/nodes/mod.rs:58, nodes/sampler.rs:176-178, nodes/filter.rs:255 | Minor pitch/cent arithmetic is re-derived |
| 40 | A:81 | Zero RT heap allocations | TRUE (spot) | engine/audio/engine.rs:45-73 | Not exhaustively proven |
| 41 | A:81 | Zero RT locks | TRUE | engine/audio/shared.rs:599-605, runtime.rs:643 | Mutexes exist but only off-RT |
| 42 | A:81 | Zero unbounded channels | TRUE | engine/ | No mpsc in engine/src |
| 43 | A:81 | Zero RT panics | PARTIAL | engine/audio/runtime.rs:445 | Slice indexing can panic; lints don't cover indexing |
| 44 | A:82 | App owns Document undo, live/take state, BSP layout, MIDI/recording coordination | TRUE | ctrl/dispatch/playback/document.rs:150, app/live_session.rs:121, app/layout.rs | |
| 45 | A:82 | Self-contained Lens controllers | PARTIAL | ctrl/editor/workspace.rs:205-222 | Global `subject` plus fallback_* states |
| 46 | A:82 | Composable OverlayStack | PARTIAL | app/state.rs:155 | Settings and help are held outside the stack |
| 47 | A:82 | Pure Rust commands and pointer ops | TRUE | app/commands/catalog.rs:22 | No serde, no `dyn Fn` |
| 48 | A:82 | Immutable FrameView projection | TRUE | ctrl/dispatch/app.rs:541 | Has RefCell caches at ctrl/editor/workspace/score.rs:21-23 |
| 49 | A:82 | Zero serde, zero cadence-formats | TRUE | root/crates/app/Cargo.toml | formats is a dev-dep |
| 50 | A:82 | Zero direct fs/env/audio/MIDI/GPU access | TRUE | — | Every std::fs hit is in cfg(test) (ctrl/editor/rack.rs:1182, value_editor.rs:2709) |
| 51 | A:82 | All external I/O goes through typed domain methods on HostIo | PARTIAL | app/host_io.rs:136, ctrl/dispatch/playback/document/persistence.rs:507-610 | Raw write_atomic/read_bounded/read_dir; App encodes WAV and RIFF itself |
| 52 | A:83 | GUI is a native wgpu/winit renderer | PARTIAL | gui/lib.rs:253-293, :1022 | It also owns the event loop and drives `&mut App` |
| 53 | A:83 | Textureless Slug via skrifa + WGSL | TRUE | gui/gpu/mod.rs:184-190 | |
| 54 | A:83 | Semantic `&Theme` tokens | TRUE | gui/theme.rs:326-340 | |
| 55 | A:83 | Shared scene widgets | PARTIAL | gui/widgets/ | See #225-230 |
| 56 | A:83 | 3-layer DisplayList, co-emitted HitMap, pointer controller | TRUE | gui/display.rs:401-403 | |
| 57 | A:83 | GUI zero serde | TRUE | root/crates/gui/Cargo.toml | |
| 58 | A:83 | No domain mutation outside App pointer/command entries | PARTIAL | gui/layout.rs:205, gui/lib.rs:759/800/801/1015/1164 | Calls observe_panes, poll_browser_updates, persist_window_state, etc. |
| 59 | A:83 | No peeking into App/Project beyond FrameView + HitMap | FALSE | gui/pointer/mod.rs:353, gui/layout.rs:205, gui/overlays/hud.rs:245, gui/lib.rs:1418 | Reads overlay_stamp, layout, config, pane_content, bindings |
| 60 | A:83 | Zero raw RGBA outside theme.rs | TRUE | gui/theme.rs:17-42 | Caveats: pub `hardware_led(r,g,b,a)` :693; pub `QuadInstance.color_top` gui/display.rs:234 |
| 61 | A:84 | Formats has all on-disk codecs | PARTIAL | root/src/main.rs:408 | Render report written by the host |
| 62 | A:84 | Project, bundle, preset, groove, MIDI-profile, config and take DTOs | TRUE | formats/{project,bundle,presets,filter_grooves,midi_profile,config,take}.rs | |
| 63 | A:84 | Feature-gated rbs importer | TRUE | formats/lib.rs:20 | |
| 64 | A:84 | "future `.mid` SMF" | UNCHECKABLE | — | Stated as future; none exists |
| 65 | A:84 | Zero runtime hooks into core/engine/app/gui | TRUE | root/crates/formats/Cargo.toml | Its only normal dep is core, by design |
| 66 | A:84 | Constructs strictly validated core values | PARTIAL | formats/dto/project.rs:1035-1086 | Builds a raw Project literal; validate() runs afterwards (formats/project.rs:54) |
| 67 | A:85 | Host owns the CLI | TRUE | root/src/main.rs | clap |
| 68 | A:85 | Unified HostSession driver for GUI and headless | FALSE | host/gui.rs:668-783, gui/lib.rs:253, host/protocol/mod.rs:1667 | Two drivers; script/mcp/ctl add more |
| 69 | A:85 | HostIo impl bridges formats to app | TRUE | host/io.rs:33/198 | |
| 70 | A:85 | Native dialogs | TRUE | root/Cargo.toml | rfd |
| 71 | A:85 | Hardware audio/MIDI host threads | PARTIAL | host/gui.rs:365/612 | Host only runs a hotplug probe; backends are in engine |
| 72 | A:85 | Wire/ctl/mcp codec | TRUE | host/protocol/wire/mod.rs:29 | |
| 73 | A:85 | Host has zero domain rules | PARTIAL | host/protocol/listen.rs:30-130 | Resolves solo targets and mutates LiveFlags |
| 74 | A:85 | Host has zero DSP math | TRUE | host/mod.rs:186-188 | Calls core::dsp |
| 75 | A:85 | Host has zero layout logic | UNCHECKABLE | — | Not searched exhaustively |
| 76 | A:85 | Translates wire DTOs onto app/engine ops | TRUE | host/protocol/wire/actions.rs:73 | |
| 77 | A:92-94 | Placement binds interval, phase and lane; lane picks instrument | TRUE | core/material/types.rs:468-490 | |
| 78 | A:94 | Evaluation supplies clock, visit, exceptions | TRUE | core/material/types.rs:478, eval.rs:24 | |
| 79 | A:99 | Flat DAG, 5 generators, Variation, 18 TransformOps | TRUE | core/material/types.rs | |
| 80 | A:99 | Sections/Instances; sheets Song→Section→Instance→Live | TRUE | core/material/sheets.rs:500 | |
| 81 | A:99 | Scoped node_overrides; Conductor/Voice context | TRUE | core/params/score.rs:341, core/material/types.rs:477 | |
| 82 | A:100 | Material Rack projects from any Node | TRUE | app/layout.rs:140-153 | |
| 83 | A:101 | Stateless random-access eval, trace_step, Compare | TRUE | core/material/trace.rs:129, ctrl/editor/pointer/score.rs:20 | Overhead claim not measured |
| 84 | A:103 | Every strip is a Rack ending in a mandatory Out | TRUE | core/mixer/rack.rs:568-574 | `out` is private |
| 85 | A:103 | +6 dB headroom, equal-power balance with unity center | TRUE | core/dsp/gain.rs:32-36, :568 | |
| 86 | A:103 | Mute/solo, sends, ducking, metering | TRUE | core/mixer/rack.rs:121, :909 | |
| 87 | A:104 | Voice racks hold 1..=32 zones; lanes can share a rack | TRUE | core/rack/types.rs:1845, core/material/types.rs:487 | |
| 88 | A:105 | Bus/Return/Master hold 0 zones | TRUE | core/mixer/rack.rs:558-563 | Only Voice carries a RackPatch |
| 89 | A:106 | Mixer Lens is only a view | TRUE | gui/decks/mixer.rs:522 | |
| 90 | A:107 | One typed-port CableGraph renderer | TRUE | gui/decks/cable_graph.rs:219 | |
| 91 | A:107 | Separate types joined by 3 bridges | TRUE | core/material/types.rs | |
| 92 | A:109 | Typed output-control bindings; placement varies inputs | FALSE | core/material/types.rs:466-478 | No binding type; Placement has no inputs |
| 93 | A:111 | Host owns files and decoding | PARTIAL | ctrl/dispatch/sample.rs:819, ctrl/dispatch/playback/document/persistence.rs:581-598 | App encodes and decodes WAV |
| 94 | A:115-121 | One source per sound; kit renderer reuses the pipeline | UNCHECKABLE | host/kit_render.rs | Content/behavior |
| 95 | A:122 | Check and rebuild share a recipe; CI runs the factory tool | TRUE | root/tools/factory.rs:18-20, root/.github/workflows/ci.yml:66-67 | |
| 96 | A:124-126 | No normalization target; reproducibility | UNCHECKABLE | — | |
| 97 | A:129 | serde only in System 6 | TRUE | crates/*/Cargo.toml | |
| 98 | A:129 | …specifically formats + src/host/protocol | PARTIAL | root/src/main.rs:408, host/ctl.rs:533/629, host/mcp.rs:65, host/script.rs:66 | Used outside protocol/ |
| 99 | A:130 | Internal crates use pure Rust types | TRUE | — | No serde derives |
| 100 | A:131 | Internal flows never build wire RPC enums | TRUE | — | ActionDto exists only in host |
| 101 | A:131 | No `Option<Option<T>>` quirks internally | FALSE | app/lib.rs:279, core/material/types.rs:993 | `clear_mixer_meters`, `trigger_lane` |
| 102 | A:131 | No `#[serde(untagged)]` or RPC query variants internally | TRUE | — | untagged only in host/protocol/wire/primitives.rs:226/407 |
| 103 | A:131 | Wire DTOs use deny_unknown_fields | PARTIAL | host/mcp.rs:572 | 13 Deserialize types lack it; mostly enums/newtypes |
| 104 | A:131 | `TryFrom<Dto> -> Result<Domain>` | TRUE | host/protocol/wire/actions.rs:73 | |
| 105 | A:132 | HostIo returns typed Project/Preset/UserConfig/Imported values | PARTIAL | app/host_io.rs:136-232 | No config load; raw-byte methods too |
| 106 | A:132 | "InstrumentPreset" | STALE | app/host_io.rs | It is `RackPreset` |
| 107 | A:132 | Production host delegates serialization to formats | TRUE | host/io.rs:236-243 | |
| 108 | A:132 | In-memory tests store domain values, no JSON | PARTIAL | app/host_io.rs:487, :503 | MemoryHostIo ships in non-test code and stores bytes |
| 109 | A:135 | Every DSP primitive lives once in core::dsp | PARTIAL | engine/modular_voice/nodes/sampler.rs:176-178 | No dB/log10 duplication; minor pitch math only |
| 110 | A:137 | EntityRef variants (…Pin…) | PARTIAL | core/params.rs:841 | No Pin; it adds Effect, RackMod, RackModLink, Modulation |
| 111 | A:137 | Generic verbs implemented once | PARTIAL | app/commands/catalog.rs:37-38 vs :94/:128-130/:152; ctrl/dispatch/mixer.rs:10-24 | Per-entity Rename*/DeleteNode/InspectLane; BypassTarget/MixTarget |
| 112 | A:138 | One closed ParamRef | TRUE | core/params.rs:1521 | |
| 113 | A:138 | Single authoritative ParamSpec | PARTIAL | core/params.rs:975 vs core/params/score.rs:341, core/params.rs:307/316 | Parallel parse/format tables |
| 114 | A:139 | One pure 5-tier resolver | PARTIAL | core/material/eval.rs:643-720 vs app/view/live_params.rs:403-428, :66, :146 | Extra layers in app; out-gain special case at eval.rs:651-694 |
| 115 | A:139 | Resolver used by compile and live readouts | TRUE | core/material/compile.rs:1492, app/view/live_params.rs:332 | |
| 116 | A:139 | Value Rule (no normalize round-trips) | UNCHECKABLE | core/material/eval.rs | Behavioral |
| 117 | A:142 | No post-master soft clip | TRUE | core/dsp/saturate.rs | tanh only there |
| 118 | A:142 | `hot` latches above 1.0 | TRUE | engine/mix_engine.rs:112 | |
| 119 | A:142 | `clipped` only on Master > 1.0 or non-finite | TRUE | engine/mix_engine.rs:65-68 | |
| 120 | A:142 | Clamp only at DAC and WAV export | TRUE | engine/audio/runtime.rs:349-355, render.rs:753/1058 | Other clamps are pan parameters or input/decode (core/sampler.rs:908-910) |
| 121 | A:143 | Zero audio-thread allocations, locks, panics | PARTIAL | engine/audio/runtime.rs:445 | Indexing can panic |
| 122 | A:143 | 64-frame event-split sub-blocks | TRUE | core/dsp/math.rs:31, engine/audio/engine.rs:1038 | |
| 123 | A:143 | Pre-sized off-RT retirement queue | TRUE | engine/mix_engine.rs:491-534 | |
| 124 | A:143 | Atomics on 128-byte cache lines | TRUE | engine/audio/shared.rs:471, engine/midi.rs:90-92 | |
| 125 | A:143 | Large structs heap-boxed | TRUE | engine/audio/engine.rs:45-73 | |
| 126 | A:143 | Error callbacks lock- and alloc-free | TRUE | engine/audio/runtime.rs:2142-2155, input.rs:602-609 | |
| 127 | A:144 | One engine for all outputs | TRUE | engine/audio/render.rs:2, :669 | |
| 128 | A:153 | App is the public session facade | TRUE | ctrl/dispatch/app.rs:26-33 | |
| 129 | A:155 | Playback prepares document and live state together | TRUE | ctrl/dispatch/playback/owner.rs:55-57, :381 | |
| 130 | A:155 | Editor and Hardware groupings | TRUE | ctrl/editor/owner.rs:105-109, ctrl/hardware/owner.rs:77-79 | |
| 131 | A:155 | Each group's fields are private in its own module | PARTIAL | ctrl/editor.rs:28, ctrl/hardware.rs:2-5, ctrl/dispatch/playback.rs:2-9 | Fields are private; modules are pub(crate) or pub(in controller) |
| 132 | A:155 | Peers request operations or read projections | TRUE | — | LiveSession gets `&mut Document`, but both sit inside the Playback group |
| 133 | A:155 | Only the facade spans groups | TRUE | ctrl/dispatch/app.rs | No cross-group `&mut` found |
| 134 | A:159 | Document holds Project, flags, identities, undo, dirty, compiled score | TRUE | ctrl/dispatch/playback/document.rs:150, document/identity.rs | |
| 135 | A:159 | Document has exclusive ownership of these transitions | PARTIAL | ctrl/dispatch/playback/owner.rs:608-625; document.rs:515/710/781 | Playback steps history; pub(crate) setters |
| 136 | A:160 | LiveSession clock "(Timeline)" | STALE | app/live_session.rs:121 | Field is `transport: Transport` |
| 137 | A:160 | Overrides, rides, staging, TakeSession | TRUE | app/live_session/takes.rs:130 | |
| 138 | A:160 | Mutually exclusive Audition state machine | PARTIAL | app/live_session.rs:50-58 | Two Options plus precedence |
| 139 | A:160 | ScoreAudition / VoiceAudition | STALE | — | It is AuditionMode::Score/Preview |
| 140 | A:161 | CaptureSession scope, 24-bit audio | TRUE | ctrl/hardware/capture_session.rs:3, core/dsp/math.rs:1000 | |
| 141 | A:162 | BSP tree, 4 presets, navigation trail | TRUE | app/layout.rs:61-69, ctrl/editor/workspace.rs:207 | |
| 142 | A:162 | Tile-local selection | PARTIAL | ctrl/editor/workspace.rs:208-222 | Global subject + 9 fallbacks |
| 143 | A:163 | Ordered overlay stack, uniform routing | PARTIAL | app/state.rs:155, :82-104 | Settings and help outside the Vec |
| 144 | A:163 | PreviewSession rollback, revision-guarded | TRUE | app/preview_browser.rs:216-232 | |
| 145 | A:164 | AssetCatalogs contents | TRUE | ctrl/dispatch/playback/assets.rs:195-204 | |
| 146 | A:164 | Directory scans and resolution via the injected host | TRUE | ctrl/dispatch/playback/assets/library.rs:70-116 | Core SampleLibrary has fs-touching pub APIs (core/sampler.rs:1715, 1817-1828); app uses them only in tests |
| 147 | A:164 | Request currency and rebasing | UNCHECKABLE | — | Behavioral |
| 148 | A:165 | Preferences; host persists the whole validated value | TRUE | app/host_io.rs (`save_user_config`), ctrl/dispatch/app.rs:1520 | |
| 149 | A:166-167 | Input and Feedback owners exist | TRUE | ctrl/editor/owner.rs:108, ctrl/dispatch/app.rs:33 | Behavior unchecked |
| 150 | A:171 | Crate-root private fields are visible to descendants | TRUE | — | Rust semantics |
| 151 | A:173 | Session type in a private module, re-exported | TRUE | ctrl/dispatch/mod.rs:4 | |
| 152 | A:173 | Same rule for child controllers | PARTIAL | ctrl/editor.rs:28 | Playback/Hardware comply (ctrl/dispatch/playback.rs:14, ctrl/hardware.rs:7) |
| 153 | A:173 | Commands carry data, no callback | TRUE | app/commands/catalog.rs:22 | |
| 154 | A:175 | One decision point per operation | UNCHECKABLE | — | |
| 155 | A:177 | Capability entry point list | TRUE | ctrl/dispatch/app.rs:589-682 | |
| 156 | A:177 | "rather than an omnibus dispatcher" | PARTIAL | app/commands/catalog.rs:22, ctrl/dispatch/app/studio.rs:12 | StudioCommand has 112 variants and fans out to every capability |
| 157 | A:177 | Each sub-handler has a narrow outcome enum | PARTIAL | ctrl/editor/pointer/sound.rs:44 | confirm/keys have none; names differ |
| 158 | A:177 | Handlers can't invoke unrelated capabilities | FALSE | ctrl/editor/control.rs:19-20, input/decks.rs:13-39, radial/mod.rs:344 | Outcomes carry whole SongOp/LiveOp/HardwareOp/StudioCommand values |
| 159 | A:177 | Compound edits carry a typed plan | TRUE | app/drafts/plan.rs, ctrl/dispatch/playback/document/persistence.rs:116 | |
| 160 | A:177 | Only the facade publishes cross-owner or advances history | FALSE | ctrl/dispatch/playback/owner.rs:381, :608-625; app/live_session/changes.rs:484 | |
| 161 | A:177 | Separate read-only and telemetry interfaces | PARTIAL | ctrl/dispatch/app.rs | observe_* are `&mut App` methods |
| 162 | A:179 | `src/host/protocol/wire.rs` | STALE | host/protocol/wire/ | It is a directory |
| 163 | A:179 | Wire layer owns names, JSON and validation | PARTIAL | host/protocol/mod.rs:50-359/1551, host/mcp.rs:487-666, host/ctl.rs:629 | Spread across host |
| 164 | A:179 | Decodes into ViewOp…SessionOp | TRUE | host/protocol/wire/mod.rs:29 | |
| 165 | A:179 | A new variant breaks the exhaustive match | TRUE | host/protocol/wire/actions.rs:123 | No `_ =>` in wire/ |
| 166 | A:181 | Frame builders can't mutate | TRUE | ctrl/dispatch/app.rs:541 | RefCell caches only |
| 167 | A:185 | Workspace has a private layout | TRUE | ctrl/editor/workspace.rs:206 | Layout has pub fields, but no `&mut Layout` escapes |
| 168 | A:188 | Only Document installs project and score | TRUE | ctrl/dispatch/playback/document.rs:765, :905 | |
| 169 | A:186-193 | Other single-owner decisions | UNCHECKABLE | — | Behavioral |
| 170 | A:192 | Only bindings resolve shortcut display | PARTIAL | gui/decks/pattern.rs:2534-2538 | Hardcoded "2"…"5", "Esc" |
| 171 | A:195 | Representation and mutation private to owner | PARTIAL | app/state.rs:556-619, app/layout.rs:356-674, core/material/types.rs:57-90 | |
| 172 | A:196 | No Deref exposing fields | TRUE | app/view/arrange.rs:1602 | Only a view helper |
| 173 | A:196 | No second copy of authoritative state | PARTIAL | app/live_session.rs:127 | LiveSession keeps its own groove Vec; Workspace has fallbacks |
| 174 | A:197 | Exhaustive enums for closed sets | FALSE | core/material/mutate.rs:729 | See #255-259 |
| 175 | A:197 | Mandatory checks not in overridable defaults | PARTIAL | app/host_io.rs:95, :98 | `is_symlink`, `is_case_insensitive_fs` |
| 176 | A:198 | One operation per musical action | UNCHECKABLE | ctrl/editor/radial/mod.rs:343-348 | Convergence not traced |
| 177 | A:199-205 | History/preview ordering invariants | UNCHECKABLE | ctrl/dispatch/playback/owner.rs:608-625 | Structure is consistent |
| 178 | A:209 | Durable read (DurableDocument) | TRUE | ctrl/dispatch/playback/document/persistence.rs:175 | |
| 179 | A:209 | Host owns scheduling and atomic publication | PARTIAL | ctrl/dispatch/playback/document/persistence.rs:507-610 | App drives WAV publication |
| 180 | A:209-215 | Save-destination and chooser behaviors | UNCHECKABLE | — | |
| 181 | A:215 | Confirmation feeds the same choices to input, hints, buttons | TRUE | app/confirmation.rs:149, app/commands/shortcuts.rs:197 | |
| 182 | A:219-225 | Resource-ownership behaviors | UNCHECKABLE | — | |
| 183 | A:229 | Opaque in-memory handles | TRUE | app/preview_browser.rs:217 | `Generation` |
| 184 | A:231-232 | Zone and capture lifetime behaviors | UNCHECKABLE | — | |
| 185 | A:233 | Engine owns recording clock and gate | TRUE | engine/audio/capture.rs:207, shared.rs:957 | |
| 186 | A:233 | Host drains the ring and hands the sealed buffer to Capture | TRUE | host/recording.rs:27, :89 | |
| 187 | A:233-234 | Retry, Quit, lens-context behaviors | UNCHECKABLE | — | |
| 188 | A:240 | Document allocates IDs; flag changes skip undo | TRUE | ctrl/dispatch/playback/document.rs:710 | |
| 189 | A:241 | LiveSession compiles the next window | TRUE | app/live_session.rs:214 | |
| 190 | A:242-246 | Publication-order and MIDI behaviors | UNCHECKABLE | — | |
| 191 | A:248 | Host enumerates hardware away from the GUI | PARTIAL | host/gui.rs:365/612 vs :434 | `enumerate_inventory()` runs in the GUI driver |
| 192 | A:248 | Standalone cadence-midi exists | TRUE | root/Cargo.toml:63, root/src/bin/cadence-midi.rs | |
| 193 | A:251 | Lens names (Map, Launchpad, …) | PARTIAL | app/layout.rs:192-204 | "Song Graph" and "Bank"; extra Effect lens |
| 194 | A:252 | Each tile owns viewport and selection | PARTIAL | app/layout.rs:503-564 vs ctrl/editor/workspace.rs:208-222 | |
| 195 | A:252 | Focus switch changes only the tile ID | PARTIAL | ctrl/editor/workspace/tiles.rs:917-945 | Also mutates the global subject |
| 196 | A:253 | FocusContext/HoverContext fields | TRUE | ctrl/editor/workspace.rs:175, :189 | |
| 197 | A:253 | No deck-specific switch ladders | PARTIAL | ctrl/editor/workspace/tiles.rs:937 | Matches on DeckKind |
| 198 | A:257 | Inverse binding lookup | TRUE | app/commands/shortcuts.rs:20, hints.rs:849 | |
| 199 | A:257 | `FocusDeck(DeckKind::Pattern)` | STALE | app/commands/catalog.rs:133 | It is `GoDeck` |
| 200 | A:257 | Consumers never spell keys | PARTIAL | gui/decks/pattern.rs:2534-2538 | |
| 201 | A:259 | One identity across shortcut/palette/radial | PARTIAL | ctrl/editor/radial/mod.rs:343-348, :605 | Duplicate radial verbs |
| 202 | A:261-273 | Overlay, hover, occurrence, viewport behaviors | UNCHECKABLE | — | |
| 203 | A:271 | Core owns pitch math | PARTIAL | app/input/keyboard.rs:29, engine/modular_voice/nodes/mod.rs:58 | |
| 204 | A:275 | Capacity uses the same geometry as paint and hit | PARTIAL | gui/layout.rs:205 | Separate computation |
| 205 | A:275 | Bank and Macros tiles own their state | PARTIAL | ctrl/editor/workspace.rs:212-213 | fallback_bank / fallback_macros |
| 206 | A:279 | Header rows; engine-only telemetry | UNCHECKABLE | — | |
| 207 | A:282 | InlineRename | STALE | — | Does not exist |
| 208 | A:282 | Every overlay composes 3 primitives | FALSE | ctrl/editor/file_hub/mod.rs:231, song_props.rs:58, app/state/settings.rs:99, value_editor.rs:245, radial/mod.rs:993, browser.rs:68 | Bespoke states |
| 209 | A:284 | `FilterPicker<T>` + PreviewSession | TRUE | app/preview_browser.rs:109, :216 | |
| 210 | A:284 | FilterPicker powers the sample browser and File Hub | PARTIAL | ctrl/editor/browser.rs:68, file_hub/mod.rs:231 | Only Palette, Picker, Preset and Groove browsers use it |
| 211 | A:285 | PropertySheet shares ParamSpec rules | PARTIAL | app/drafts/property_sheet.rs:12 | Others call only `move_cursor` |
| 212 | A:285 | InlineEntry | STALE | — | Does not exist |
| 213 | A:285 | Powers SongProps, Settings, inline entry | PARTIAL | ctrl/editor/value_editor.rs:245 | ValueInput is bespoke |
| 214 | A:286 | OverlayCard covers Confirm, Help, Inspect, Radial | PARTIAL | app/state.rs:68, :82-104 | OverlayCard = {Help, Inspect, Assets} |
| 215 | A:286 | `Confirm` type | STALE | app/confirmation.rs:32 | It is `ConfirmAction` |
| 216 | A:289-290 | Theme token groups | TRUE | gui/theme.rs:326-340 | |
| 217 | A:290 | Surface "L0–L4 elevation" | PARTIAL | gui/theme.rs:142-152 | Named roles, no ladder |
| 218 | A:290 | Zero RGBA elsewhere | TRUE | gui/theme.rs:17 | Same caveats as #60 |
| 219 | A:291 | 6-step FontTokens ramp | TRUE | gui/metrics.rs:48-56 | |
| 220 | A:291 | Font-size arithmetic forbidden | PARTIAL | gui/decks/pattern.rs:1510/1548/1558, gui/decks/arrange/roll.rs:58, gui/decks/bank.rs:152 | pub f32, not enforced |
| 221 | A:292 | SpaceTokens fields | TRUE | gui/metrics.rs:99 | |
| 222 | A:292 | No freehand `N.N * s` formulas | FALSE | gui/chrome.rs:530-564 | About 95 sites |
| 223 | A:293 | Tint helpers across 3 themes | TRUE | gui/theme.rs:351/474/567 | |
| 224 | A:293 | Literal `dimmed(c, 0.37)` replaced | FALSE | gui/decks/cable_graph.rs:1290, gui/decks/arrange/mod.rs:786 | About 124 sites |
| 225 | A:294 | RotaryDial, Pill/PillStrip, StereoMeter/GrMeter, Oscilloscope, RadialHalo in widgets/ | TRUE | gui/widgets/studio.rs:132/500/714 | |
| 226 | A:294 | ControlRow, ScrollList, SampleWaveform, ResponsePlot, TimeGrid | STALE | — | None exist |
| 227 | A:294 | CableGraph and OverlaySheet live in widgets/ | FALSE | gui/decks/cable_graph.rs:219, gui/overlays/sheet.rs:14 | |
| 228 | A:294 | Primitives "live once" | FALSE | gui/widgets/layout_stack.rs:411, gui/widgets/primitives.rs:423, gui/overlays/mod.rs:34 | 3 scrollbars plus bespoke meters |
| 229 | A:294 | Lenses don't redraw raw quads | FALSE | gui/decks/ | 226 direct `dl.quad`/`rounded`/`polyline` calls |
| 230 | A:295 | One `Geometry::compute(area, theme)` per Lens | FALSE | gui/overlays/help.rs:41 | No such API; 0-5 geometry structs per deck |
| 231 | A:296 | Base → BaseFloat → Overlay order | TRUE | gui/display.rs:401-403 | |
| 232 | A:296 | Clips only via `with_clip`, unbalanced impossible | PARTIAL | gui/display.rs:787 | `with_lens_geometry` also pushes clips; resets guarded only by debug_assert |
| 233 | A:299 | 9 ops through matching `pointer_*` | TRUE | ctrl/dispatch/app.rs:618-658 | |
| 234 | A:299 | Controls bind to LensSource | TRUE | ctrl/editor/value_editor.rs:9, :122 | |
| 235 | A:299 | One handle per visible source; re-check on dispatch | UNCHECKABLE | — | |
| 236 | A:299 | `pointer/motion/*.rs` pure, no `&mut App` | TRUE | gui/pointer/motion.rs:89 | The coordinator at gui/pointer/drag.rs:39 does take `&mut App` |
| 237 | A:299 | Drop targets re-resolved on release | UNCHECKABLE | gui/pointer/mod.rs:784-790 | |
| 238 | A:301 | Renders from `(&FrameView, &Theme)` | PARTIAL | gui/overlays/hud.rs:245 | Reads `app.config()` |
| 239 | A:302 | Handlers read strictly from FrameView + HitMap | FALSE | gui/pointer/mod.rs:353, :784, :911 | |
| 240 | A:303 | One interaction-constants table | PARTIAL | gui/pointer/mod.rs:57-113 vs gui/widgets/radial_halo.rs:30, gui/pointer/scroll.rs:72, gui/pointer/click.rs:930, ctrl/editor/workspace/zoom.rs:9 | |
| 241 | A:303 | Bounds come from core constants | UNCHECKABLE | — | |
| 242 | A:304 | Every mutation goes through `pointer_*`/view/live/studio | PARTIAL | gui/lib.rs:759/1015/1164 | |
| 243 | A:304 | `begin_drag`/`end_drag` bracketing | TRUE | ctrl/dispatch/app.rs:687-697 | |
| 244 | A:312 | Normal deps within boundaries | TRUE | Cargo manifests | |
| 245 | A:312 | Engine owns hardware backends | TRUE | root/crates/engine/Cargo.toml | cpal, midir |
| 246 | A:313 | Bpm, EntityName, TimeSignature, NoteGate private | TRUE | core/domain.rs:58/219/289, core/music.rs:69 | |
| 247 | A:313 | Mandatory `out: OutStrip` | TRUE | core/mixer/rack.rs:574 | |
| 248 | A:313 | Invalid values cannot propagate | PARTIAL | core/material/types.rs:61-70, core/mixer/rack.rs:571-573 | |
| 249 | A:314 | `push_clip`/`pop_clip` private | TRUE | gui/display.rs:744/749 | |
| 250 | A:314 | `Color::rgb` private | TRUE | gui/theme.rs:38 | |
| 251 | A:314 | `Color::rgba` | STALE | gui/theme.rs:42 | No rgba; `hex` exists |
| 252 | A:314 | Document mutations private behind validated `commit` | FALSE | ctrl/dispatch/playback/document.rs:710/781/515 | No `commit`; pub(crate)/pub(super) mutators |
| 253 | A:314 | Sub-controller internals private | PARTIAL | ctrl/hardware.rs:2-5, app/state.rs:556-619 | |
| 254 | A:315 | Traits sealed and required | PARTIAL | app/host_io.rs:85/136 | Unsealed, with default methods |
| 255 | A:316 | No `_ =>` on ParamRef | FALSE | core/material/mutate.rs:729, :855 | About 21 sites |
| 256 | A:316 | …on EntityRef | TRUE | core/params.rs:841 | Nested one at ctrl/editor/value_editor.rs:258 |
| 257 | A:316 | …on ModuleKind | FALSE | core/mixer/rack.rs, engine/audio/voice_pool.rs | About 31 sites |
| 258 | A:316 | …on EffectKind | FALSE | app/view/effect.rs:939 | About 30 sites |
| 259 | A:316 | …on TransformOp | FALSE | core/material/eval.rs:2703-2706 | |
| 260 | A:316 | …on ConfirmAction | TRUE | app/confirmation.rs:32 | |
| 261 | A:317 | ParamSpec and ChoiceEnum tables | TRUE | core/params.rs:975, :58 | |
| 262 | A:317 | `Binding<Command>` | STALE | app/input/responder.rs:113 | `Bindings` / ShortcutIndex |
| 263 | A:317 | No parallel match tables | PARTIAL | core/params/score.rs:341 | |
| 264 | A:318 | Boxed MixerEngine, voices, delays, effects | TRUE | engine/audio/engine.rs:60, core/dsp/delay.rs:103 | |
| 265 | A:318 | Audio-thread allocation test exists | TRUE | engine/mix_engine/tests.rs | Not run |
| 266 | A:318 | Scale/theme render checks | UNCHECKABLE | — | Process |

##### AGENTS.md

| # | Doc:line | Claim | Verdict | Evidence | Note |
|---|---|---|---|---|---|
| 267 | G:15 | Ownership review file exists | TRUE | root/REFACTOR.md | Rest is process |
| 268 | G:16 | ARCHITECTURE.md and specs are target contracts | UNCHECKABLE | — | Meta; see E |
| 269 | G:17-18 | Planning process | UNCHECKABLE | — | |
| 270 | G:19 | Crate-root and pub(crate) fields are visible to siblings | TRUE | — | Rust semantics |
| 271 | G:19 | Splitting `impl App` doesn't change responsibility | UNCHECKABLE | — | Guidance. `impl App` spans 5 files; `impl Document` spans 18, including app/controls.rs and app/view/graph.rs |
| 272 | G:20 | Default trait methods can't guarantee checks (compliance) | PARTIAL | app/host_io.rs:95, :98 | |
| 273 | G:21 | Submit changes via the capability facade | PARTIAL | ctrl/dispatch/app.rs | 46 pub `&mut self` methods besides the 20 entries |
| 274 | G:21 | Orchestration and publication private to the facade | FALSE | ctrl/dispatch/playback/owner.rs:381, app/live_session/changes.rs:484 | |
| 275 | G:21 | Handlers and drag drivers can't build unrelated ops | FALSE | ctrl/editor/control.rs:19-20, ctrl/editor/pointer/drag.rs:93 | GUI motion drivers are narrow; editor handlers are not |
| 276 | G:21 | Wire and JSON only at the host | TRUE | crates/*/Cargo.toml | |
| 277 | G:21 | Lens builders use the immutable projection | TRUE | ctrl/dispatch/app.rs:541 | |
| 278 | G:24 | Don't expand existing violations | UNCHECKABLE | — | Admits violations exist |
| 279 | G:26 | Core contents, DSP in core/src/dsp | TRUE | core/dsp/ | |
| 280 | G:26 | Core zero serde ("Target") | TRUE | root/crates/core/Cargo.toml | Already met |
| 281 | G:26 | Core: no audio/MIDI/GUI/song-format deps | TRUE | root/crates/core/Cargo.toml | |
| 282 | G:26 | Parse-don't-validate | PARTIAL | core/material/types.rs:61-70 | |
| 283 | G:27 | Formats edge codecs, rbs gated | TRUE | formats/lib.rs:20 | |
| 284 | G:27 | Constructs strictly validated values | PARTIAL | formats/dto/project.rs:1035-1086 | |
| 285 | G:27 | Zero hooks into other crates | TRUE | root/crates/formats/Cargo.toml | |
| 286 | G:28 | Engine scope incl. MIDI I/O | TRUE | engine/midi.rs:105 | |
| 287 | G:29 | Never re-implement DSP math | PARTIAL | engine/modular_voice/nodes/sampler.rs:176-178 | PCM quantization does use core |
| 288 | G:30 | Zero RT allocations | TRUE (spot) | engine/audio/engine.rs:45-73 | |
| 289 | G:30 | Zero RT locks | TRUE | engine/audio/shared.rs:599-605 | Off-RT only |
| 290 | G:30 | Zero unbounded channels | TRUE | engine/ | |
| 291 | G:30 | No unwrap/expect/panic on RT paths | TRUE | engine/lib.rs:2-12, engine/audio/runtime.rs:2142-2155 | Indexing still uncovered (:445) |
| 292 | G:31 | No post-master tanh | TRUE | core/dsp/saturate.rs | |
| 293 | G:31 | Clamp only at DAC/WAV | TRUE | engine/audio/runtime.rs:349-355 | |
| 294 | G:31 | hot/clipped semantics | TRUE | engine/mix_engine.rs:65-68, :112 | |
| 295 | G:32 | Box MixerEngine, Shared, pools, effects | TRUE | engine/audio/engine.rs:52/60, engine/audio/voice_pool.rs:238 | |
| 296 | G:32 | Tests never overflow the stack | UNCHECKABLE | — | cargo not run |
| 297 | G:33 | App is zero-I/O | PARTIAL | ctrl/dispatch/playback/assets/decoder.rs:13/68 | |
| 298 | G:34 | All external I/O via HostIo | PARTIAL | ctrl/dispatch/midi_recording.rs:32, ctrl/dispatch/playback/assets/decoder.rs:68 | Clock and thread; the fs is clean |
| 299 | G:34 | No new serde/RPC coupling | TRUE | — | |
| 300 | G:35 | Views compose core::dsp | TRUE | 22 app files | |
| 301 | G:35 | One precedence resolver | PARTIAL | app/view/live_params.rs:403-428 | |
| 302 | G:36 | One parameter descriptor/ops layer | PARTIAL | app/param_ops.rs vs core/params/score.rs:341 | |
| 303 | G:36 | Overlays from shared primitives | PARTIAL | ctrl/editor/file_hub/mod.rs:231 | See #208 |
| 304 | G:37 | GUI is a pure renderer | FALSE | gui/lib.rs:253-293, :696 | |
| 305 | G:38 | 100% textureless Slug | TRUE | gui/gpu/mod.rs:184-190 | |
| 306 | G:38 | Other design-system compliance | UNCHECKABLE | — | |
| 307 | G:39 | Zero RGBA outside theme.rs | TRUE | gui/theme.rs:17 | |
| 308 | G:39 | Zero FontTokens arithmetic | PARTIAL | gui/decks/pattern.rs:1510 | |
| 309 | G:39 | "prefer" tokens over raw floats | UNCHECKABLE | gui/chrome.rs:530-564 | Guidance; about 95 + 124 sites |
| 310 | G:40 | `with_clip` only | PARTIAL | gui/display.rs:787 | |
| 311 | G:40 | Pointer handlers read strictly FrameView + HitMap | FALSE | gui/pointer/mod.rs:353 | |
| 312 | G:40 | Mutate strictly via pointer/command entries | PARTIAL | gui/layout.rs:205 | |
| 313 | G:41 | Host owns CLI, dialogs, HostIo, codecs | TRUE | host/io.rs:33 | |
| 314 | G:41 | Unified HostSession | FALSE | host/gui.rs:668, host/protocol/mod.rs:1667 | Name is also stale |
| 315 | G:41 | Host owns OS/hardware I/O | PARTIAL | root/crates/engine/Cargo.toml | Backends are in engine |

##### REFACTOR.md

| # | Doc:line | Claim | Verdict | Evidence | Note |
|---|---|---|---|---|---|
| 316 | R:11 | `crates/app/src/ops.rs` | STALE | app/ops/mod.rs | |
| 317 | R:11 | `src/host/protocol/wire.rs` | STALE | host/protocol/wire/ | |
| 318 | R:11 | Entry point list | TRUE | ctrl/dispatch/app.rs:589-682 | |
| 319 | R:11 | Omnibus `Action` absent | TRUE | — | Only a private enum at ctrl/editor/pointer/lens.rs:212; StudioCommand acts as an omnibus (#156) |
| 320 | R:11 | `App::apply` absent | TRUE | — | |
| 321 | R:11 | Internal RPC dispatch absent | TRUE | host/protocol/wire/mod.rs:42 | `HostOp::dispatch` is in host |
| 322 | R:11 | Wire JSON decoding solely in wire.rs | FALSE | host/protocol/mod.rs:1551, host/mcp.rs:65/587-666, host/ctl.rs:629, host/script.rs:66, host/protocol/state_json.rs:29 | |
| 323 | R:12 | Sound/Sample/Score/Mixer/RadialOutcome exist | TRUE | ctrl/editor/pointer/sound.rs:44, sample_deck.rs:290, pointer/score.rs:113, pointer/mixer.rs:15, radial/exec.rs:10 | |
| 324 | R:12 | Confirm/FileHub/Picker/Browser/KeyOutcome | STALE | ctrl/editor/file_hub/mod.rs:493, ctrl/editor/browser.rs:82 | See C |
| 325 | R:12 | No universal reply channel | FALSE | ctrl/editor/owner.rs:340-352, :1631-1635 | Builds `crate::Outcome` |
| 326 | R:12 | motion/*.rs never borrow `&mut App` | TRUE | gui/pointer/motion.rs:89 | |
| 327 | R:13 | Resolver API names exist | TRUE | core/material/eval.rs:1575/1605/112/123 | |
| 328 | R:13 | One ladder serves eval/compile/UI | PARTIAL | app/view/live_params.rs:403-428, :66, :146, :300-313 | |
| 329 | R:14 | `MidiSource::overlaps`, `Surface::routes` | TRUE | core/midi_map.rs:87, ctrl/hardware/midi/mod.rs:268 | |
| 330 | R:14 | Prevents double dispatch | UNCHECKABLE | — | Behavioral |
| 331 | R:15 | Frozen labels | TRUE | ctrl/dispatch/playback/preview.rs:423-425, app/commands/available.rs:283/514 | |
| 332 | R:15 | SetPlayback, EnterJam, `TransportCommand::SetTakeArmed` | TRUE | app/commands/available.rs:271, catalog.rs:24, app/commands/mod.rs:99/111 | |
| 333 | R:15 | Intent cannot invert | UNCHECKABLE | — | |
| 334 | R:16 | button_views, action_views, CONFIRM_BINDINGS, `CommandView::hints`, FileHubView | TRUE | app/confirmation.rs:149, ctrl/editor/file_hub/mod.rs:34, app/commands/hints.rs:849, app/view/overlays.rs:357 | |
| 335 | R:17 | `push_clip`/`pop_clip` private | TRUE | gui/display.rs:744/749 | |
| 336 | R:17 | Color fields and `rgb`/`hex` private | TRUE | gui/theme.rs:17-42 | pub `hardware_led` :693 |
| 337 | R:17 | All FontTokens arithmetic removed | PARTIAL | gui/decks/pattern.rs:1510/1548/1558, gui/decks/arrange/roll.rs:58, gui/decks/bank.rs:152 | |
| 338 | R:17 | Compile-time font-token lock | FALSE | gui/metrics.rs:51-56 | pub f32 |
| 339 | R:17 | `[workspace.lints]` inherited | TRUE | crates/*/Cargo.toml | |
| 340 | R:17 | Engine deny lints | TRUE | engine/lib.rs:2-12 | |
| 341 | R:18 | Sheets use `draw_footer_hints` | TRUE | gui/overlays/sheet.rs:497 | Preset/groove browsers go via split_browser |
| 342 | R:18 | Zero hardcoded key strings | PARTIAL | gui/decks/pattern.rs:2534-2538 | Overlays are clean; the deck prompt is not |
| 343 | R:18 | ExportRow / RenderNow | TRUE | ctrl/editor/file_hub/mod.rs:283 | |
| 344 | R:18 | Lowercase `a` accepted | UNCHECKABLE | — | Not traced |
| 345 | R:18 | `DraftField::searchable` | TRUE | app/drafts/form.rs:139 | |
| 346 | R:18 | `DirectoryEdit::Replace` | TRUE | ctrl/hardware/preferences/store.rs:149 | |
| 347 | R:18 | Jam HUD from NOTE_KEYS / midi_note | TRUE | app/view/mod.rs:888-892 | |
| 348 | R:19 | Zoom, stems, GR header, petal behaviors | UNCHECKABLE | gui/decks/pattern.rs:26 | Visual |
| 349 | R:19 | `&AudioSnapshot` required | TRUE | gui/pointer/mod.rs:754-758, gui/lib.rs:81-84/655-658 | |
| 350 | R:19 | One DoubleClick guard; host duplicate deleted | TRUE | gui/pointer/mod.rs:785-790 | |
| 351 | R:20 | `visit_note_dag_in` + `lane_root_nodes` | TRUE | core/material/eval.rs:2624, compile.rs:235 | |
| 352 | R:20 | Replaces 7 parallel DAG walkers | PARTIAL | app/view/composition.rs:779-802/144/179, app/drafts/pattern_view.rs:269-283, core/material/validate.rs:266, trace.rs:879, core/playback/clocks.rs:118 | |
| 353 | R:20 | `check_control_warnings`, `lane_sheet_layers` | TRUE | core/material/compile.rs:297, sheets.rs:500 | |
| 354 | R:20 | `placement_step_source` delegation | TRUE | core/material/compile.rs:993 | |
| 355 | R:20 | inspect/clock/trace agree | UNCHECKABLE | core/arrangement_view.rs:421 | |
| 356 | R:20 | RetiredEffectSink bounded | TRUE | engine/mix_engine.rs:491-534, :1158-1163 | |
| 357 | R:21 | `groove_bank` GrooveBankRef | TRUE | core/material/types.rs:86, core/filter_patterns.rs:33 | |
| 358 | R:21 | Bundle grooves; TakeHeader snapshot | TRUE | formats/bundle.rs:42, core/take.rs:40 | |
| 359 | R:21 | `core/src/assets/bundle.rs` exists | TRUE | core/assets/bundle.rs | |
| 360 | R:21 | Drift warnings; fallbacks removed | UNCHECKABLE | — | |
| 361 | R:22 | ReplaceMatching semantics | TRUE | core/store.rs:401, :436 | |
| 362 | R:22 | Across project saves | PARTIAL | ctrl/dispatch/playback/document/persistence.rs:100-114 | Chosen/Explicit/Copy use Replace |
| 363 | R:22 | RIFF writebacks; explicit WAV exports | TRUE | ctrl/dispatch/playback/document/persistence.rs:553-557, :199-212 | Engine CLI and take files still use Replace |
| 364 | R:22 | Preset/profile/groove; bundle dir sync | UNCHECKABLE | — | Not traced |
| 365 | R:22 | `resolve_output_path` routing | TRUE | ctrl/dispatch/app.rs:1834-1836, ctrl/dispatch/playback/document/persistence.rs:567 | |
| 366 | R:22 | `paths_equivalent` / `path_within` | TRUE | app/host_io.rs:234/241 | Depend on overridable :98 |
| 367 | R:23 | Single canonical float helper | PARTIAL | host/protocol/state_json.rs:27 vs host/protocol/mod.rs:543-553 | |
| 368 | R:23 | Durable fields come from DurableDocument | UNCHECKABLE | ctrl/dispatch/playback/document/persistence.rs:175 | |
| 369 | R:23 | approx/eps assertions | TRUE | host/script.rs:185-191 | |
| 370 | R:24 | Suspension only at commit boundary | UNCHECKABLE | ctrl/dispatch/app.rs:2153/2198/2920 | Names exist |
| 371 | R:24 | `execute_toggle_bypass` deleted | TRUE | — | |
| 372 | R:24 | GrowingKeeps, rewrite_edits_from_here, remap_material, `Parameters::pair`, param_edits, submit_sheet, WriteAndCue, MacroPosition | TRUE | ctrl/dispatch/playback/overrides/keep.rs:281, ctrl/editor/pointer/drag.rs:90 | |
| 373 | R:24 | Associated behaviors | UNCHECKABLE | — | |
| 374 | R:25 | MIDI and recording outcomes | TRUE | ctrl/hardware/midi/dispatch.rs:25/40/87/97, ctrl/hardware/owner.rs:14 | |
| 375 | R:25 | Pickup against `authored_project` | UNCHECKABLE | — | |
| 376 | R:25 | Helpers private to Hardware | PARTIAL | ctrl/hardware.rs:2-5, ctrl/dispatch/app.rs:2576 | |
| 377 | R:25 | Playback owns asset/rack planners | TRUE | ctrl/dispatch/playback/assets.rs:195 | |
| 378 | R:25 | 20 entries share `run_session` | TRUE | ctrl/dispatch/app.rs:581 | |
| 379 | R:26 | 6 pure click submodules | TRUE | gui/pointer/click.rs:24 | |
| 380 | R:26 | MixerGeometry / StripGeometry | TRUE | gui/decks/mixer.rs:522-532, :1396 | |
| 381 | R:26 | CableGraph / Devices geometries | TRUE | gui/decks/cable_graph.rs, gui/decks/midi.rs | |
| 382 | R:26 | Grid4x2, InspectorShell, AlertBox geometries | TRUE | gui/overlays/mod.rs:17 | |
| 383 | R:27 | value_editor uses only authored data | TRUE | ctrl/editor/value_editor.rs:2020, ctrl/dispatch/playback/document/preview.rs:75 | All `.project()` calls are in tests |
| 384 | R:27 | `validate_entity_rename` | TRUE | ctrl/dispatch/score/globals.rs:8 | |
| 385 | R:27 | Feedback preserved; helpers unified | UNCHECKABLE | — | |
| 386 | R:27 | `dispatch/score/*` split | TRUE | ctrl/dispatch/score/ | |
| 387 | R:27 | picker.rs left generic | FALSE | ctrl/editor/picker.rs:30-60, :341 | About 25 domain `Pick` variants |
| 388 | R:27 | Wire macro is exhaustive with no wildcards | TRUE | host/protocol/wire/actions.rs:34/73/123 | |
| 389 | R:28 | RackZone fields private | PARTIAL | core/rack/types.rs | pub muted/solo/voice |
| 390 | R:28 | RackPatch fields private | TRUE | core/rack/types.rs:1595-1602 | |
| 391 | R:28 | VoiceSettings | TRUE | — | Pub fields are bool/enum with no invariant |
| 392 | R:28 | Rack.out private; topology enforced | PARTIAL | core/mixer/rack.rs:571-573 | pub chain, modulators, mod_links |
| 393 | R:28 | OutStrip, RackSend, RackModLink, Duck private | TRUE | core/mixer/rack.rs:447/121/341/909 | |
| 394 | R:28 | Key, StepCondition, NoteEvent | TRUE | core/music.rs:534-545 | NoteEvent's pub fields are validated newtypes |
| 395 | R:28 | `from_spec`, `replace_graph`, `push_chord_tone` | TRUE | core/rack/types.rs:1115, core/music.rs:709 | |
| 396 | R:28 | TryFrom decoding validates at the boundary | PARTIAL | formats/dto/project.rs:1035-1086 | |
| 397 | R:28 | Re-clamps removed | UNCHECKABLE | — | |

### `docs/spec/`: every statement classified

Kinds: **A** intent or behaviour contract observable by a musician, a file or a wire client. **B** structural rule (who owns, depends on or may mutate what). **C** implementation description (named Rust items, fields, paths, counts, constants, mechanisms).

Rows: one per paragraph, bullet, table or code block. Headings, navigation lines, horizontal rules, the image line and the "Target design" banner (present in all six files) are not rows. Mixed statements carry the dominant kind and a note.

Check status: `checked: holds` / `checked: false` mean a grep or short read of the source at 191bc75b settled the point named in the note. `unchecked` means not examined, or examined only by a name search that proves nothing. `n/a` marks A rows whose behaviour was not exercised. Nothing was compiled or run. "est." marks a finding established earlier in the session by the parent; "audit" marks an audit claim nobody re-verified.

Homes: `spec` = stay in spec; `types` / `crates` = enforce in types, module visibility or Cargo edges; `rustdoc` = move beside the code; `drop`; `ask` = user decides.

#### arrangement-space.md (533 lines)

| spec:line | kind | paraphrase | home | check | note |
|---|---|---|---|---|---|
| arrangement-space.md:3 | A | Scope: nodes, lanes, sections whose sheets override the song, addressing, context | spec | n/a | |
| arrangement-space.md:13 | A | Ideas stay linked; choose edit reach; decide afterwards what to keep | spec | n/a | |
| arrangement-space.md:17 | A | Every node addressable by stable id from creation; names optional | spec | n/a | names `Id` |
| arrangement-space.md:18 | B | Things point at things; no glue object joins two others | types | checked: holds | `Lane.rack`, `Placement.node`, `Apply.main/side` exist; no joining type seen |
| arrangement-space.md:19 | A | Sheets decide what plays; conductor time or voice decides context | spec | n/a | |
| arrangement-space.md:20 | B | One ParamRef space; structural edits need transactions; every surface uses one operation | types | unchecked | audit: three command catalogs reconciled by alias tables |
| arrangement-space.md:26-34 | A | Plane you hear, sheets above it, one shared node graph below | spec | n/a | includes figure pointers |
| arrangement-space.md:38-43 | A | Four nouns: Node, Lane, Section, Placement | spec | n/a | cells name fields (`rack: Id`, `SectionInstance`) |
| arrangement-space.md:47 | A | Highest covering item wins per lane; gaps pass; Silence blocks | spec | n/a | |
| arrangement-space.md:48 | A | Tempo and meter follow song time; key, harmony, feel follow the anchor | spec | n/a | |
| arrangement-space.md:52 | A | Score connects two graphs; an occurrence identifies the particular use heard | spec | n/a | |
| arrangement-space.md:54-59 | A | Material Rack versus Sound Rack: what opens, travels, determines, is shared | spec | n/a | |
| arrangement-space.md:61 | A | Panel opens a stage editor; Patchbay shows how inputs combine | spec | n/a | |
| arrangement-space.md:63-76 | A | Afterglow: one chord source feeds the pad and the arp | spec | n/a | example diagram |
| arrangement-space.md:78 | A | Shared-source edits reach both branches; arp-rate edits leave the pad intact | spec | n/a | |
| arrangement-space.md:80 | A | A material rest and a still-ringing delay are separate facts | spec | n/a | |
| arrangement-space.md:88 | C | Node carries `Id` (u64) and `name: Option<String>` | rustdoc | checked: holds | contradicts material-and-timing.md:24 (`name?: EntityName`) |
| arrangement-space.md:89 | A | Any consumer may reference any compatible node; views show pointer counts | spec | checked: holds | only that `pointer_counts` exists (core material/eval.rs:2495) |
| arrangement-space.md:90 | C | Lists every field that counts as an incoming pointer | rustdoc | checked: holds | named fields exist; the full set was not compared |
| arrangement-space.md:92 | A | Unnamed unreferenced nodes are collected at commit; named ones stay as unused | spec | checked: holds | only that `gc_unnamed_nodes` exists (mutate.rs:166) |
| arrangement-space.md:93 | A | Unnamed single-use nodes render inline and stay out of the Bank | spec | checked: holds | only that `is_inline_node` exists (eval.rs:2503) |
| arrangement-space.md:94 | A | Shared or named nodes appear as cards; referenced nodes cannot be deleted | spec | n/a | |
| arrangement-space.md:96 | C | Nodes live in one flat table, updated by id | rustdoc | checked: holds | `Project.nodes: Vec<Node>` |
| arrangement-space.md:100-105 | A | Four statically checked output types, each with a positive period | spec | checked: holds | `NodeType` = Notes, Rhythm, Values(unit) |
| arrangement-space.md:109 | A | Five source kinds: Notes, Rhythm, Values, SeededValues, Euclidean | spec | checked: holds | `NodeBody` variants match |
| arrangement-space.md:111 | C | Transform has one main and zero or more side inputs; main defines the chain | rustdoc | checked: holds | `Apply {op, bypassed, main, side}`; `chain` at eval.rs:2536 |
| arrangement-space.md:113-133 | A | Eighteen transforms with input types and parameter bounds | spec (one copy) | checked: holds | 18 `TransformOp` variants; bounds unchecked; duplicates material-and-timing.md:114-133 |
| arrangement-space.md:134 | A | Velocity scales inside the chain, so shared chains share the scaling | spec | n/a | |
| arrangement-space.md:135-140 | A | Control names resolve in four tiers; a seventeenth target rejects the edit | spec; names to rustdoc | checked: holds | `resolve_control_for_rack` params.rs:324, `MAX_LINKS = 16`, four `ControlWarningKind` variants; duplicates material-and-timing.md:56. **Rebuilt differently:** the seventeenth is a listed fault and the edit stands; see the declared changes of `cadence-eval` |
| arrangement-space.md:142 | A | Bypass passes main through; five transforms cannot bypass | spec | checked: holds | only that `can_bypass` exists (types.rs:1076) |
| arrangement-space.md:146-150 | C | Variation stores `StepChange { step, events }`, shared with placement exceptions | rustdoc | checked: holds | music.rs:782 |
| arrangement-space.md:152 | A | A variation step replaces the base step on every pass | spec | n/a | |
| arrangement-space.md:153 | A | Placement exceptions are unconditional and recur on each visit | spec | n/a | |
| arrangement-space.md:154 | A | Vary follows its base; Detach makes an independent copy | spec; names to rustdoc | checked: false | `Action::DetachNode` does not exist; `DetachNode` is a `SongOp` variant (app ops/song.rs:91) |
| arrangement-space.md:155 | A | Edit scope decides whether source, section, visit or local steps change | spec | n/a | |
| arrangement-space.md:159-163 | C | `Pitch` is `Degree { degree, accidental }` or `Midi(u8)` | rustdoc | checked: holds | music.rs:373 |
| arrangement-space.md:165 | A | Degree pitches follow key and harmony; MIDI pitches ignore them | spec | n/a | |
| arrangement-space.md:167-179 | A | Note event fields with ranges and defaults | spec (one copy) | checked: holds | field names match `NoteEvent`; ranges unchecked; names `det_hash`; overlaps material-and-timing.md:76-80,91 |
| arrangement-space.md:181 | A | Subdivisions, conditions, chords are authored on notes, no notation node | spec | n/a | |
| arrangement-space.md:183-202 | C | Schema listing for `Node`, `NodeBody`, `NoteEvent` with file paths | rustdoc | checked: holds | both paths exist; variants and field names match |
| arrangement-space.md:208 | C | Lane holds rack, voice slots, launch slots, song placements | rustdoc | checked: holds | `Lane { id, name, rack, voice, launch, placements }` |
| arrangement-space.md:210 | B | A lane targets a Voice Rack directly; placements never name a rack | types | checked: holds | `Placement` has no rack field |
| arrangement-space.md:211 | A | Lanes sharing a rack deliver events ordered by step, offset, lane | spec | n/a | |
| arrangement-space.md:212 | B | Items on one lane never overlap within one sheet | types | unchecked | |
| arrangement-space.md:213 | A | Ties arrive in lane order; a mono zone plays the last | spec | n/a | |
| arrangement-space.md:214 | A | Sidechain ducks are triggered by lanes | spec | checked: holds | `source_lane` exists |
| arrangement-space.md:216 | C | Compiled events carry lane id and an origin tuple | rustdoc | checked: holds | `EventOrigin` has the seven fields plus `time` |
| arrangement-space.md:222-261 | C | Schema listing for Section, SectionInstance, Item, Placement | rustdoc | checked: holds | field names match exactly |
| arrangement-space.md:263 | C | Where song placements, section items and instance overrides are stored | rustdoc | checked: holds | |
| arrangement-space.md:264 | A | A section is defined once and placed as disjoint, non-nesting instances | spec; invariant in types | unchecked | |
| arrangement-space.md:265 | A | Pickups and tails extend past section bounds and clip at the song edges | spec | n/a | |
| arrangement-space.md:266 | A | Instance overrides localise a change to one visit, including pickups | spec | n/a | |
| arrangement-space.md:267 | A | Silence is content and occludes lower sheets | spec | n/a | |
| arrangement-space.md:271-278 | A | Sheet stack: Song, Section, Instance, Live | spec | checked: holds | `PerformanceState.active` exists |
| arrangement-space.md:282-289 | A | Resolution order: Live, later instances first, instance over section, then song | spec | checked: holds | only that `sheets` exists (sheets.rs:488) |
| arrangement-space.md:293-297 | A | Three phase clocks: Song, Section, Restart | spec | n/a | formulas named with fields |
| arrangement-space.md:299 | A | Moving shifts the entrance; slipping selects another point in the cycle | spec | n/a | |
| arrangement-space.md:301 | A | A jump starts at the instance origin; pickups need arrival through earlier steps | spec | n/a | |
| arrangement-space.md:309 | A | Context splits into shared Conductor and per-voice Voice | spec | n/a | |
| arrangement-space.md:311-325 | C | `ConductorSlots` and `VoiceSlots` struct listings | rustdoc | checked: holds | fields match |
| arrangement-space.md:327 | C | Song conductor defaults live on `Project` (`root_midi`, `scale`, …) | rustdoc | checked: holds | contradicts material-and-timing.md:20 (`key: Key`) |
| arrangement-space.md:329-337 | A | Per-slot combination rules, ranges and where each applies | spec | n/a | |
| arrangement-space.md:341 | A | Key, harmony, feel resolve from the anchor; tempo and meter by song time | spec | checked: holds | only that the three named functions exist |
| arrangement-space.md:342 | A | Harmony applies where degree notes enter a chain; pickups read step zero | spec | n/a | includes a Rust cast expression |
| arrangement-space.md:343 | A | Key is read at degree-to-MIDI resolution and by chromatic transforms | spec | n/a | |
| arrangement-space.md:344 | A | Transpose adds, dynamics multiplies, feel resolves placement then lane then conductor | spec | checked: holds | only that `sounding_events` exists |
| arrangement-space.md:345 | A | Absolute notes ignore key, harmony, transpose, range folding | spec | n/a | |
| arrangement-space.md:346 | A | Active Follow opts out of inherited harmony; active Swing out of feel | spec | checked: holds | only that `inheritance` exists |
| arrangement-space.md:350-353 | C | `ContextMode` and `ConductorAnchor` enum listings | rustdoc | checked: holds | |
| arrangement-space.md:355 | C | `Project::conductor_owner` maps a mode to an anchor | rustdoc | checked: holds | function exists; signature not compared |
| arrangement-space.md:357 | A | Follow resolves the conductor at each event's own song step | spec | n/a | |
| arrangement-space.md:358 | A | Own anchors to the owning instance across pickups and tails | spec | n/a | |
| arrangement-space.md:359 | A | Instance mode anchors to one visit; removal resets it to Follow | spec | checked: holds | `reset_instance_context_refs` exists |
| arrangement-space.md:361 | A | All lanes share one tempo and time signature at each position | spec | n/a | |
| arrangement-space.md:363-368 | A | Two ways to write a pickup and how each repeats | spec | n/a | |
| arrangement-space.md:372 | A | A musician can expose named controls on a material output | spec or ask | unchecked | name search found no implementing type |
| arrangement-space.md:374 | A | Output owns the control default; a use supplies a value; no new precedence tier | spec or ask | unchecked | same |
| arrangement-space.md:376 | A | Per-note, per-visit and song-ruler clocks stay distinct when material moves | spec | n/a | |
| arrangement-space.md:382 | A | Launch and release land on a quantised boundary with late tolerance | spec | checked: holds | `Override { lane, entry, anchor }`, `Boundary` variants match |
| arrangement-space.md:383 | A | Staging lands several gestures on one boundary | spec | checked: holds | `StagedChange` exists (core live.rs:60) |
| arrangement-space.md:384 | A | A launched item reads conductor by song time and voice from its lane | spec | n/a | |
| arrangement-space.md:385 | A | Keep writes the heard performance, using visit overrides and Silence as needed | spec | n/a | |
| arrangement-space.md:389 | A | Any parameter can carry an immediate live value | spec | checked: holds | `Change::LiveValue`, `live_values` exist |
| arrangement-space.md:390 | A | Driven controls accept a temporary ride; output gain keeps a separate trim | spec | n/a | |
| arrangement-space.md:391 | A | Release reveals the driver; Keep writes a constant or a breakpoint | spec | n/a | |
| arrangement-space.md:392 | A | Mute and solo persist with the project, outside undo and revision | spec | checked: holds | `LiveFlags` exists; behaviour not run |
| arrangement-space.md:400 | B | A ParamRef identifies one control; its spec owns domain and editing rules | types | unchecked | |
| arrangement-space.md:402-408 | A | Parameter owners and target families | spec | checked: holds | 15 `ParamRef` variants match the table |
| arrangement-space.md:412-416 | A | Sound, Score and Structural classes and the effect of a change | spec | checked: holds | three `AddressClass` variants; duplicates material-and-timing.md:53-55 |
| arrangement-space.md:418 | B | Structural node parameters stay static so signatures are static | types | unchecked | |
| arrangement-space.md:422 | B | Compilation and inspection use the same precedence resolver | types | unchecked | |
| arrangement-space.md:428 | B | Each input surface routes a command to the same owner | types/crates | unchecked | est.: identities duplicated across `StudioCommand`, `RadialCommand`, `TargetVerb` |
| arrangement-space.md:430-445 | A | Fourteen musical operations (Place, Launch, Keep, Group, …) | spec | n/a | cells name `Item::Silence`, `Apply.bypassed`, `ContextMode` |
| arrangement-space.md:451 | A | Evaluation is pure and memoised; renders are bit-identical | spec | checked: holds | est.: nine example renders byte-identical across two runs |
| arrangement-space.md:452 | B | Offline and live compilation use one sheet and context evaluator | types | unchecked | |
| arrangement-space.md:453 | A | A rack receives events ordered by step, offset, rack, lane | spec | n/a | |
| arrangement-space.md:454 | A | Sound changes skip node evaluation; Score changes recompile at the edit boundary | spec | n/a | |
| arrangement-space.md:455 | B | Live playback and take replay fold through one state transition | types | unchecked | |
| arrangement-space.md:456 | A | Scores carry per-step tempo when tempo varies | spec | n/a | |
| arrangement-space.md:457 | B | Limits enforced at construction; format enforced at the codec boundary | types | checked: false | est.: `Project` has 21 public fields; `TryFrom<ProjectDto>` is a struct literal validated afterwards |
| arrangement-space.md:463 | A | Score and Material Rack together show one moment in two times | spec | n/a | |
| arrangement-space.md:465 | A | Score lens features | spec (one copy) | n/a | overlaps lenses-and-interaction.md:63 and design-system.md:148-151 |
| arrangement-space.md:466 | A | Material Rack lens features | spec (one copy) | n/a | overlaps lenses-and-interaction.md:64 |
| arrangement-space.md:467 | A | Sound Rack and Mixer lens features | spec (one copy) | n/a | overlaps lenses-and-interaction.md:65-66 |
| arrangement-space.md:468 | A | Map lens zooms out across material and signal topology | spec (one copy) | n/a | |
| arrangement-space.md:469 | A | Orbit compares phase against a common reference | spec | n/a | |
| arrangement-space.md:470 | A | Launchpad provides launching, section switching, staging, Keep | spec | n/a | |
| arrangement-space.md:478 | A | Sixteen-bar example: Verse and Chorus contexts | spec | n/a | |
| arrangement-space.md:480-487 | A | Per-lane content on each sheet in the example | spec | n/a | |
| arrangement-space.md:491 | A | Lead pickup: Own hears the Chorus context, Follow the Verse | spec | n/a | |
| arrangement-space.md:492 | A | Arp across bar 9 follows the conductor; lane dynamics stay | spec | n/a | |
| arrangement-space.md:493 | A | Releasing a live launch reveals the placement at current song time | spec | n/a | |
| arrangement-space.md:494 | A | Visit Silence on hats leaves the kick free on the same kit | spec | n/a | |
| arrangement-space.md:498-511 | A | Eight-bar loop example | spec | n/a | |
| arrangement-space.md:513-516 | A | Only shared nodes need names; single-use stages stay inline | spec | n/a | four bullets |
| arrangement-space.md:520 | A | Afterglow form: six sections, eight visits | spec | n/a | |
| arrangement-space.md:522-527 | A | What the listener hears in the Builds and Drops | spec | n/a | |
| arrangement-space.md:529 | A | A visit's rate pin and its branch override are independent | spec; names to rustdoc | checked: holds | `ArpRate` exists |
| arrangement-space.md:531 | A | A lane's phrase is its own; a shared kit's output affects all | spec | n/a | |
| arrangement-space.md:533 | A | Pointer to the guide on two causes of a missing note | spec | n/a | |

#### material-and-timing.md (214 lines)

| spec:line | kind | paraphrase | home | check | note |
|---|---|---|---|---|---|
| material-and-timing.md:3 | B | The song domain is pure in-memory in core; serde stays at the edge | crates | checked: holds | no `serde` in `crates/core` sources or manifest |
| material-and-timing.md:13 | B | Domain structs carry no serde and enforce invariants by construction | types | checked: false | serde part holds; est.: `Project` has 21 public fields and validates after construction |
| material-and-timing.md:15-34 | C | `Project` field tree with types and bounds | rustdoc | checked: false | code has `root_midi` + `scale`, not `key: Key`; `feel: Option<f32>`, no `SwingAmount`; node `name: Option<String>`; code adds `version`, `groove_bank` |
| material-and-timing.md:36-38 | A | Mute and solo are saved beside the project, never undone | spec | checked: holds | `LiveFlags` exists; code keeps a separate `master_muted` field |
| material-and-timing.md:42 | B | Every strip is a Rack whose Out strip is present by type | types | unchecked | commit f04425ba claims it |
| material-and-timing.md:44 | A | Voice Rack holds 1 to 32 zones; several lanes may target it | spec | checked: holds | `MAX_ZONES = 32` |
| material-and-timing.md:45 | A | Bus and Return racks hold no zones and share the processor graph | spec | n/a | |
| material-and-timing.md:46 | B | Exactly one terminal Master per project | types | checked: holds | `Project.master: Rack` |
| material-and-timing.md:47 | B | Routing is an acyclic graph ending at Master | types | unchecked | |
| material-and-timing.md:48 | A | A rack offers up to sixteen curated quick pins | spec | checked: holds | `MAX_PANEL_PINS = 16` |
| material-and-timing.md:51 | B | One closed `EntityRef` lets structural verbs share one implementation | types | checked: false | code has no `Pin` variant and adds `Effect`, `RackMod`, `RackModLink`, `Modulation`; shared implementation unchecked |
| material-and-timing.md:52 | B | Every controllable parameter exposes one authoritative `ParamSpec` | types | unchecked | `ParamRef` families match; audit: value editor is a bespoke 22-target type |
| material-and-timing.md:53-55 | A | Sound, Score, Structural classes; structural is rejected by binders | spec (one copy) | checked: holds | three variants; duplicates arrangement-space.md:412-416 |
| material-and-timing.md:56 | A | Control names resolve in four tiers with structured warnings | spec (one copy) | checked: holds | duplicates arrangement-space.md:135-140 |
| material-and-timing.md:60-88 | C | Table of about fifty named capacity constants | rustdoc or ask | checked: false | every value found matches; `MAX_MODULES_PER_SCOPE`, `MAX_CABLES_PER_SCOPE`, `MAX_SENDS_PER_RACK` are `MAX_MODULES_PER_ZONE`, `MAX_CABLES_PER_ZONE`, `MAX_SENDS` in code; `MIN_VELOCITY`/`MAX_VELOCITY` do not exist |
| material-and-timing.md:91 | C | Note event fields; thirteen built-in scales | rustdoc | checked: holds | `NAMED_SCALES` has 13 entries |
| material-and-timing.md:92 | A | Valid meters, bar map, bar formatting, snapping, launch boundaries | spec | checked: holds | `BarMap::{Uniform, Variable}` (the representation is C) |
| material-and-timing.md:93 | A | Sheet precedence and context inheritance, summarised | drop (duplicate) | n/a | restates arrangement-space.md §5-6 |
| material-and-timing.md:99 | B | Node signatures are validated; cycles, mismatches, excess depth rejected | types | unchecked | |
| material-and-timing.md:103-110 | A | Six generator kinds with bounds and natural periods | spec | n/a | |
| material-and-timing.md:114-133 | A | Eighteen transforms: types, bounds, bypass, period, semantics | spec (one copy) | checked: holds | count only; duplicates arrangement-space.md:113-133 |
| material-and-timing.md:136 | B | Offline, live and preview share one stateless evaluator | types | unchecked | determinism est. (byte-identical renders) |
| material-and-timing.md:137 | C | Node overrides are threaded through `EvalContext` | rustdoc | checked: false | type is `Vec<(Id, Id)>`; `NodeId` does not exist; `EvalContext` exists |
| material-and-timing.md:138 | A | Trace reports per-stage values and why a step sounded or not | spec | checked: holds | `Sounded`, `MaterialRest`, `ExplicitSilence` at trace.rs:76-83 |
| material-and-timing.md:144 | A | Document edits are atomic; failure discards the candidate | spec | checked: false | `EditTx` does not exist as a type |
| material-and-timing.md:146 | A | Ids are monotonic and never recycled across undo | spec; types | checked: holds | only `pub type Id = u64` (an alias, so not type-enforced) |
| material-and-timing.md:147 | B | Removing any entity runs one central pruning pass | types | unchecked | |
| material-and-timing.md:148 | B | Role and kind are fixed per id; racks keep a zone and Out | types | Rebuilt differently | An effect that is there cannot become another kind or share its identity. An identity is free once its effect is gone, within one change too; see the declared changes of the project in "Interfaces for review" |
| material-and-timing.md:149 | B | All parameter updates flow through one `SetParam` edit | types | checked: false | `Edit` has 72 variants including `SetTempo`, `SetKey`, `SetHarmony`, `SetFeel`, `SetMacroValue`, `SetSectionValue`, `SetInstanceValue` beside `SetParam` |
| material-and-timing.md:155 | C | `Timeline` is an ordered list of `Segment { from, song, region, end }` | rustdoc | checked: holds | core timeline.rs:11,112 |
| material-and-timing.md:156 | A | Live changes land on Now, Beat, Bar, Bars or Cycle with late tolerance | spec | checked: holds | `Change` and `Boundary` variants match |
| material-and-timing.md:157 | A | Staging batches gestures; live playback compiles a rolling horizon | spec | checked: holds | `LIVE_RING_STEPS = 1024` |
| material-and-timing.md:158 | B | Compilation takes explicit context; no global state or fallback stubs | types | checked: false | `CompileContext` does not exist |
| material-and-timing.md:162 | A | Timing adjustments resolve in one place for every surface | spec | n/a | |
| material-and-timing.md:164 | A | Mix and bypass targets are resolved by the owner at execution | spec | n/a | |
| material-and-timing.md:166 | A | A stage holds the latest intent per lane and one section | spec | n/a | |
| material-and-timing.md:168 | A | Undo unwinds staged targets first; batches validate again and land together | spec | n/a | |
| material-and-timing.md:172 | A | Stopped entry writes at the cursor; live entry checks the sounding reader | spec | n/a | |
| material-and-timing.md:174 | A | Keep played velocity, kit keys and pitch spelling; chord grouping rules | spec | n/a | |
| material-and-timing.md:178 | A | Keep reconstructs intervals with one effective source and clock | spec | n/a | |
| material-and-timing.md:180 | A | Replay, then split the interval at jumps, changes and sheet edges | spec | n/a | |
| material-and-timing.md:181 | A | Map audible pieces to the destination, preserving phase and sharing | spec | n/a | |
| material-and-timing.md:182 | A | Project launches, notes and rides separately; report unsupported events | spec | n/a | |
| material-and-timing.md:183 | A | Compare replay with the result; accept as one transaction | spec | n/a | |
| material-and-timing.md:185 | A | Example: A then B, a gap, and Silence over a sustained sheet | spec | n/a | |
| material-and-timing.md:191 | C | Both compilations emit one flat `ScoreWindow` | rustdoc | checked: holds | struct exists |
| material-and-timing.md:193 | C | Window carries meter, tempo and optional per-step tempo | rustdoc | checked: holds | |
| material-and-timing.md:194 | C | Window racks hold compiled zone graphs, tails, routing order | rustdoc | checked: false | type is `ScoreRack`; `CompiledRack` does not exist; named fields exist |
| material-and-timing.md:195 | C | Events, step ranges and locks, sorted for constant-time lookup | rustdoc | checked: holds | field names only |
| material-and-timing.md:196 | C | Sparse modulation lanes and event provenance | rustdoc | checked: holds | field names only |
| material-and-timing.md:197 | C | Sound-only edits patch compiled racks without evaluating nodes | rustdoc | unchecked | observable part is arrangement-space.md:454 |
| material-and-timing.md:199 | A | Sampler markers keep native units; crop and loop resolve at trigger | spec | n/a | `frame_lanes` field exists |
| material-and-timing.md:202 | B | One resolver serves compilation and the live view | types | unchecked | |
| material-and-timing.md:204-208 | A | Precedence: live value, modulation, pin, macro, written constant | spec | checked: holds | only that `live_values` exists |
| material-and-timing.md:210 | B | The parameter descriptor owns unit, bounds, taper, grammar, nudge | types | unchecked | |
| material-and-timing.md:212 | A | Hand edits continue a ride; output gain edits trim | spec | n/a | |
| material-and-timing.md:214 | A | Output gain composes fader trim, modulation scale and duck | spec | n/a | |

#### dsp-and-audio-engine.md (136 lines)

| spec:line | kind | paraphrase | home | check | note |
|---|---|---|---|---|---|
| dsp-and-audio-engine.md:3 | A | Scope: DSP library, rack audio architecture, float chain, real-time contract | spec | n/a | |
| dsp-and-audio-engine.md:13 | B | All DSP math lives once in core; engine and app only compose it | crates | checked: false | no serde or `std::fs/io/env` in `dsp/` (holds); 17 imports of domain modules inside `dsp/`; est.: engine has its own tempo mapping (render.rs:478) |
| dsp-and-audio-engine.md:15-33 | C | Seventeen-module inventory of processors and math functions | rustdoc | checked: holds | 31 sampled names all exist; code also has `dsp/meter.rs`, absent from the table |
| dsp-and-audio-engine.md:39 | B | Every strip is a Rack ending in a mandatory Out | types | unchecked | duplicates material-and-timing.md:42 |
| dsp-and-audio-engine.md:41 | A | Voice racks own zones, splits, choke groups, voice settings | spec | n/a | |
| dsp-and-audio-engine.md:42 | A | Buses and returns take modulators and effects with no special cases | spec | n/a | |
| dsp-and-audio-engine.md:43 | A | Four neutral built-in templates; all presets load from disk | spec | checked: holds | the four names exist as strings |
| dsp-and-audio-engine.md:46 | C | Modules have click-free bypass and typed stereo ports | rustdoc | unchecked | |
| dsp-and-audio-engine.md:48-53 | A | Module families and their capabilities | spec; trait to rustdoc | checked: holds | `StereoEffect` has the five named methods plus four more |
| dsp-and-audio-engine.md:55 | A | Sampler crop and loop resolve at note start against the decoded length | spec | n/a | |
| dsp-and-audio-engine.md:57 | A | A repeated live attack retargets mono zones without restarting legato | spec | n/a | |
| dsp-and-audio-engine.md:60 | A | Each cable has a bipolar amount typed to its target port | spec | checked: holds | `PatchCable` exists; fields not compared |
| dsp-and-audio-engine.md:61 | C | Graphs compile to topological programs; back-edges get one-sample delay | rustdoc | unchecked | observable part: feedback patches never deadlock |
| dsp-and-audio-engine.md:62 | A | Tails finish naturally before voices or channels sleep | spec | n/a | |
| dsp-and-audio-engine.md:68 | C | The router runs racks inside fixed, bounded tables | rustdoc | unchecked | |
| dsp-and-audio-engine.md:70-74 | A | Routing: Voice to Bus or Master, acyclic buses, Returns to Master | spec (one copy) | n/a | duplicates material-and-timing.md:47 |
| dsp-and-audio-engine.md:75 | C | Each swap recomputes order and retires effects off the audio thread | rustdoc | checked: holds | only that `ActiveEffect` exists (engine mix_engine.rs:364) |
| dsp-and-audio-engine.md:76 | C | Silent and muted racks skip DSP yet keep meters and tails | rustdoc | unchecked | |
| dsp-and-audio-engine.md:77 | A | Limiter lookahead is delay-compensated across branches; none means zero latency | spec | checked: holds | only that `limiter_lookahead_frames` exists |
| dsp-and-audio-engine.md:78 | A | Up to sixteen ducks with quadratic recovery, independent of trim | spec | checked: holds | `MAX_DUCKS = 16` |
| dsp-and-audio-engine.md:85 | A | No hidden soft clipping anywhere in the chain | spec | n/a | |
| dsp-and-audio-engine.md:86 | A | Samples clamp only at the DAC and at WAV export | spec | n/a | |
| dsp-and-audio-engine.md:87-89 | A | `hot` and `clipped` have distinct definitions | spec | n/a | |
| dsp-and-audio-engine.md:90 | A | Auditions use a post-mute cue bus and stay audible | spec | n/a | |
| dsp-and-audio-engine.md:91 | A | A trial reaches the existing mix at a boundary without stopping transport | spec | n/a | |
| dsp-and-audio-engine.md:95 | A | Factory audition measures float signal before conversion; peak and RMS rules | spec | n/a | |
| dsp-and-audio-engine.md:97 | A | Isolated versus ensemble audition; no automatic normalisation | spec | n/a | |
| dsp-and-audio-engine.md:99 | A | A kit WAV is one strike; compare matched patterns | spec | n/a | |
| dsp-and-audio-engine.md:102 | A | Mono constant-power pan law | spec | checked: holds | function exists |
| dsp-and-audio-engine.md:103 | A | Stereo balance is unity at centre and never boosts | spec | checked: holds | function exists |
| dsp-and-audio-engine.md:104 | A | Fader taper: 0.75 is unity, 1.0 is +6.02 dB | spec | n/a | |
| dsp-and-audio-engine.md:112 | B | No heap allocation or drop on the audio thread | types/tests | checked: holds | only that `CheckedAllocator` exists |
| dsp-and-audio-engine.md:113 | B | No locks, channels or panics on audio paths, including error callbacks | crates (lints) | unchecked | commit e5494758 claims lint denials |
| dsp-and-audio-engine.md:114 | A | 64-frame sub-blocks; identical output across callback sizes | spec | checked: holds | `AUDIO_SUB_BLOCK_FRAMES = 64`; parity not run |
| dsp-and-audio-engine.md:115 | C | Voices carry one of five origins; choke 3.5 ms, steal 2 ms | rustdoc; fades in spec | checked: false | code has three: `Sequencer`, `Live`, `Audition` (engine audio/voices.rs:29-34); fades unchecked |
| dsp-and-audio-engine.md:116 | C | Shared state sits on isolated 128-byte cache lines | rustdoc | checked: holds | `align(128)` appears 7 times |
| dsp-and-audio-engine.md:117 | B | Large runtime structures are heap-boxed; 256 voices | tests | checked: holds | `VOICES = 256` |
| dsp-and-audio-engine.md:118 | C | Capture and live tap use bounded rings; off-thread resample and writes | rustdoc | unchecked | |
| dsp-and-audio-engine.md:119 | B | Playback, bounce, tap, stems and take replay share one engine and clock | types | checked: false | est.: second tempo mapping in engine render.rs:478; 16 public `render_*` entries |
| dsp-and-audio-engine.md:120 | B | Bounds and defaults derive from the parameter spec, never ad hoc clamps | types | unchecked | |
| dsp-and-audio-engine.md:124 | A | Each recording reserves an unused destination and publishes exclusively | spec | n/a | |
| dsp-and-audio-engine.md:126 | A | Decode, assign and compile are accepted together in one undoable edit | spec | n/a | |
| dsp-and-audio-engine.md:128 | A | Latency compensation arithmetic for captured audio | spec | n/a | |
| dsp-and-audio-engine.md:130 | A | Rate change, device loss or failure seals the recording at its rate | spec | n/a | |
| dsp-and-audio-engine.md:132 | A | A failed write retains audio and blocks rearm, replace and exit | spec | n/a | |
| dsp-and-audio-engine.md:134 | A | Timed regions, trims, slips, fades, crossfades and comping keep sources intact | ask | unchecked | name search found no region or comp type |
| dsp-and-audio-engine.md:136 | A | One frame-to-song mapping; host prepares media off the audio thread | spec; ownership in crates | checked: false | est.: the decode thread is spawned by `cadence-app` (assets/decoder.rs:66), not the host |

#### protocols.md (151 lines)

| spec:line | kind | paraphrase | home | check | note |
|---|---|---|---|---|---|
| protocols.md:3 | A | Scope: disk formats, external song formats, four control surfaces | spec | n/a | |
| protocols.md:5 | B | serde is confined to the formats crate and the host protocol | crates | checked: holds | none in core; est. none in engine, app, gui |
| protocols.md:6 | B | The formats crate owns every on-disk DTO and third-party format | crates | checked: false | `.cadence.json` appears nowhere in `crates/` or `src/`; files are `project.json`; `.mid` is "future" |
| protocols.md:7 | B | The host protocol module owns every wire DTO | crates | checked: holds | est. |
| protocols.md:8 | B | Every DTO rejects unknown fields and converts once into the domain | types | checked: false | `UserConfigDto` (formats dto/config.rs:338-340) has `#[serde(default)]` and no `deny_unknown_fields`; est.: `TryFrom<ProjectDto>` does not validate |
| protocols.md:18 | A | File reads are size-bounded; writes are atomic and durable | spec; mechanism to rustdoc | unchecked | |
| protocols.md:22 | A | Release, project schema, take envelope and wire protocol version independently | spec | n/a | |
| protocols.md:24 | A | Identity is checked first; a failed load leaves everything intact | spec | n/a | names the formats crate as checker (B) |
| protocols.md:28-37 | A | Stored artifacts with size caps and format contracts | spec; names to rustdoc | checked: holds | caps 16 MiB, 128 MiB, 32 MiB, 512 KiB, 128 slots match; `cadence-take-journal` thread is in formats (take.rs:291), against ARCHITECTURE.md "zero runtime hooks"; `.cadence.json` false |
| protocols.md:41 | A | A chooser result belongs to one request; changes invalidate it | spec | n/a | |
| protocols.md:43 | A | Suggested names publish exclusively; replacement needs approval of that file | spec | n/a | |
| protocols.md:45 | A | Exports bind their inputs; a stem set publishes whole or not at all | spec | n/a | |
| protocols.md:49 | A | Save destination rules, including across undo and Open | spec | n/a | |
| protocols.md:51 | A | Only the originating sheet's save can resume Quit, Open or New | spec | n/a | |
| protocols.md:53 | A | Recovery keeps flags and sample identity; unopened recovery is preserved | spec | n/a | |
| protocols.md:57 | A | Bundles keep original bytes, unique names, and report missing media | spec | n/a | |
| protocols.md:59 | A | Bundles publish only to a new or empty folder | spec | n/a | |
| protocols.md:63 | A | JSON is classified by content within a bounded budget | spec | n/a | |
| protocols.md:65 | A | A bank load publishes one table; invalid sources never change the sound silently | spec | n/a | |
| protocols.md:67 | A | Groove export defaults, approvals and rechecks | spec | checked: holds | both default filenames exist in code |
| protocols.md:71 | A | Recording starts once the sink accepts the header; journals are created exclusively | spec | n/a | |
| protocols.md:73 | A | A failed seal keeps the take in memory and blocks replace and exit | spec | n/a | |
| protocols.md:75 | A | A failed open or seal leaves configuration and layout unchanged | spec | n/a | |
| protocols.md:77 | A | Retention removes only verified journals it created | spec | n/a | |
| protocols.md:79 | A | Typed and interactive discard share one confirmation policy | spec | checked: holds | only that `discard_take` exists |
| protocols.md:85 | B | External formats build validated projects; no format types leak inward | crates | unchecked | `supported_import_formats` exists |
| protocols.md:89 | A | Standard MIDI File export and import with reported losses | ask | checked: false | no SMF codec; the only `MThd` handling is the ReBirth 1.x container |
| protocols.md:92 | C | Importer input caps and tick constants | rustdoc | checked: holds | four constants match |
| protocols.md:93 | A | Supported ReBirth containers and versions | spec | n/a | |
| protocols.md:94 | A | How ReBirth devices map onto racks, sections and curves | spec | n/a | names several enum variants |
| protocols.md:100 | A | State carries revision, dirty and preview flag; flags do not bump revision | spec | checked: holds | field names exist |
| protocols.md:102 | B | Four surfaces share one envelope and dispatch into one session | crates | checked: false | est.: `HostSession` does not exist; three tick implementations |
| protocols.md:105 | A | Requests are newline JSON capped at 64 KiB, MCP at 1 MiB | spec | checked: holds | 65_536 and 1 MiB |
| protocols.md:107 | A | Envelope: id, expected revision, compact, exactly one operation | spec | checked: holds | field names exist |
| protocols.md:108 | A | `action` translates into domain edits, live or session operations | spec | checked: false | names `EditTx`, which does not exist |
| protocols.md:109 | A | `cue_bar` is zero-based; Listen is one-based half-open; bounce is inclusive | spec | n/a | |
| protocols.md:110 | A | Bounce and record targets; a zone target expires if removed | spec | checked: holds | `NewSampler`, `ReplaceZone`, `NewZone` exist |
| protocols.md:111 | A | Generated audio publishes only under an unused filename | spec | n/a | |
| protocols.md:112 | A | Input telemetry fields and recording recovery commands | spec | checked: holds | field and command names exist |
| protocols.md:113 | A | `keys` grammar: literals, named keys, chords, text, press and release | spec | n/a | |
| protocols.md:114 | A | `pointer` gestures use the same path as native input | spec | checked: false | est.: headless pointer is behind the `gui` feature (9 gates in protocol/mod.rs) |
| protocols.md:115 | A | `meters` returns rack meters, transport, audio health | spec | n/a | |
| protocols.md:116 | A | `listen` renders bars or captures 0.25 to 30 s live | spec | checked: holds | both bounds are constants in protocol/mod.rs:36-37 |
| protocols.md:117 | A | `screenshot` renders the live frame offscreen to PNG | spec | checked: holds | est.: two runs byte-identical |
| protocols.md:118 | A | `--check` prints a JSON health summary with exact sampler ids | spec | n/a | |
| protocols.md:124 | A | Control socket: path fallback, owner-only, queue 32, 40 s timeouts | spec; numbers to rustdoc | checked: holds | src/host/ctl.rs:89,91,398,429 |
| protocols.md:125 | A | MCP server exposes seven named tools | spec | checked: holds | tool names exist |
| protocols.md:126 | C | Key-script runs commands and assertions against `HostSession` | rustdoc | checked: false | type absent; est.: key-script never calls `app.shutdown()` |
| protocols.md:130 | A | JSONL, ctl and MCP listen share one operation | spec | n/a | |
| protocols.md:132 | A | Bars are one-based half-open, at most 256; solo semantics | spec | checked: holds | `MAX_LISTEN_BARS = 256` |
| protocols.md:133 | A | Selector grammar; ambiguity rejects before writing | spec | checked: holds | only that `resolved_solo` exists |
| protocols.md:134 | A | Float measurements precede fading, clamping, quantisation; −120 dB floor | spec | checked: holds | only that `pre_conversion` exists |
| protocols.md:135 | A | Master overload or non-finite latches `clipped`; racks may be `hot` | spec | n/a | |
| protocols.md:136 | A | Live capture reports source measurements and dropped frames | spec | checked: holds | field names exist |
| protocols.md:137 | A | File measurements describe encoded PCM, including full-scale count | spec | checked: holds | field names exist |
| protocols.md:143 | C | Kit renderer and recipe file locations | rustdoc | checked: holds | both files exist |
| protocols.md:145 | A | Kit inputs: dry single-zone voices routed to Master | spec | n/a | |
| protocols.md:146 | A | Note and choke mapping resolved once and kept in order | spec | n/a | |
| protocols.md:147 | A | Sample path: solo render, trim at −72 dBFS, 2 ms fade, metadata | spec | n/a | |
| protocols.md:148 | A | Synth path: fold reference velocity and gains into patch and zone | spec | n/a | |
| protocols.md:149 | A | Trim applied once per kit; output locations | spec | n/a | |
| protocols.md:151 | A | Check and rebuild stage in isolation before replacing owned files | spec | n/a | |

#### lenses-and-interaction.md (243 lines)

| spec:line | kind | paraphrase | home | check | note |
|---|---|---|---|---|---|
| lenses-and-interaction.md:3 | B | Strict boundary between the session controller and the renderer | crates | checked: false | est.: gui owns the main loop; 47 `&mut App` occurrences in `crates/gui/src` |
| lenses-and-interaction.md:13 | A | Modeless two-handed studio with two rack axes over the Score | spec | n/a | |
| lenses-and-interaction.md:15 | A | Selecting a placement opens its upstream graph in Material Rack | spec | n/a | |
| lenses-and-interaction.md:16 | A | Selecting a lane or bus opens its signal graph in Sound Rack | spec | n/a | |
| lenses-and-interaction.md:17-19 | A | Two modes only: Studio and Jam | spec | n/a | |
| lenses-and-interaction.md:20 | A | Left-hand verbs act on the hovered entity, else the selection | spec | n/a | |
| lenses-and-interaction.md:21 | A | Creation happens in place and commits as one undo step | spec | n/a | |
| lenses-and-interaction.md:27 | A | Tiled workspace; header and footer keep their geometry | spec | n/a | |
| lenses-and-interaction.md:31-33 | A | Keys 1 to 5 open Score, Material Rack, Sound Rack, Mixer, Sample | spec | unchecked | |
| lenses-and-interaction.md:35 | A | Jam, Phrase Bloom and overlays consume input before studio bindings | spec | n/a | |
| lenses-and-interaction.md:37 | A | A lens command has one destination; a stationary pointer cannot redirect keys | spec | n/a | |
| lenses-and-interaction.md:39 | A | The command owner supplies labels; show only shortcuts that would work | spec | n/a | B flavour: one command owner |
| lenses-and-interaction.md:41 | A | Layout presets live under the Layout radial and the palette | spec | n/a | |
| lenses-and-interaction.md:43-48 | A | Four layout presets and their lenses | spec | n/a | |
| lenses-and-interaction.md:50 | A | Header and footer navigation controls | spec | n/a | |
| lenses-and-interaction.md:51 | A | Tile actions; Output monitor behaviour; tile limit and last-tile guard | spec | n/a | |
| lenses-and-interaction.md:53 | A | Follow retargets a lens to the active context | spec | n/a | |
| lenses-and-interaction.md:54 | A | Pin locks a lens to its occurrence for comparison | spec | n/a | |
| lenses-and-interaction.md:55 | A | Edit scope: Source, Section, Visit, Local; Local never mutates shared material | spec | n/a | |
| lenses-and-interaction.md:56 | B | Each tile owns its lens state; focus never unpacks into global fields | types | checked: false | est.: `DeckState` carries every lens's state (app layout.rs:547); 8 `fallback_*` fields (workspace.rs:211-221) |
| lenses-and-interaction.md:57 | B | Every lens reports one uniform focus and hover context | types | unchecked | `FocusContext` has the named fields plus `tile`, `kind`, `placement`; uniformity not checked |
| lenses-and-interaction.md:61-67 | A | Five primary lenses and their capabilities | spec | unchecked | code `DeckKind` uses other names; `DeckKind::Effect` (audit) has no row here |
| lenses-and-interaction.md:70 | A | Orbit compares phase while keeping Score position | spec | n/a | |
| lenses-and-interaction.md:71 | A | Sample: waveform, crop, loop, slices, monitor, undoable WAV edits | spec | n/a | |
| lenses-and-interaction.md:72 | A | Macros: eight dials, bindings, drag-to-bind | spec | n/a | |
| lenses-and-interaction.md:73 | A | Launchpad: launching, section switcher, staging, Keep | spec | n/a | |
| lenses-and-interaction.md:74 | A | Take: range selection, Keep, guarded Discard, Save failed path | spec | n/a | |
| lenses-and-interaction.md:75 | A | Devices: hardware settings, MIDI Learn, MIDI recording toggle | spec | n/a | |
| lenses-and-interaction.md:76 | A | Output: scope, meters, correlation, clip clear | spec | n/a | |
| lenses-and-interaction.md:83 | B | The renderer draws only from an immutable frame and theme | crates | checked: false | est.: `populate_live_scene` takes `&mut App` and updates hover |
| lenses-and-interaction.md:84 | B | Pointer handlers read only the frame and hit map | crates | checked: false | 9 `app.config()` / `project()` / `view_state()` reads in gui; est.: `apply_pane_metrics(&mut App)` |
| lenses-and-interaction.md:85 | C | Changes cross via `pointer_*` and `view`/`live`/`studio` entries with drag brackets | drop mechanism; keep one-undo-per-drag in spec | checked: holds | `App::studio` (dispatch/app.rs:668) and 15 `pointer_*` functions exist; this is the op-enum calling convention |
| lenses-and-interaction.md:86 | B | Interaction constants live in one table; domain limits come from core | types | unchecked | audit: constants split across several files |
| lenses-and-interaction.md:90 | A | Each Score tile keeps its own selection, folds and scroll | spec | n/a | |
| lenses-and-interaction.md:92 | A | Marquee, Silence and gap selection rules; lost subject cancels | spec | n/a | |
| lenses-and-interaction.md:94 | A | Sound Rack link destination; Back restores lens, occurrence, cursor | spec | n/a | |
| lenses-and-interaction.md:96 | A | Opening Material Rack restores step, visit and phase; pinning rules | spec | n/a | |
| lenses-and-interaction.md:98 | A | Note preview, velocity stem target, drag end on visit change | spec | n/a | |
| lenses-and-interaction.md:100 | A | Note preview, definition audition and trial are distinct | spec | n/a | |
| lenses-and-interaction.md:102 | A | Sibling ghosts use the inspected placement's playback clocks | spec | n/a | |
| lenses-and-interaction.md:104 | A | Cables connect only within the originating voice and tile | spec | n/a | |
| lenses-and-interaction.md:108 | A | A press captures tile and subject; resize or identity change ends the gesture | spec | n/a | |
| lenses-and-interaction.md:110 | A | Crop, loop and slice handles stay separately addressable | spec | n/a | |
| lenses-and-interaction.md:112 | A | Context menu inspects a switch without toggling; double click returns | spec | n/a | |
| lenses-and-interaction.md:114 | A | Append Pass adds a visit after the last; same operation from both surfaces | spec | checked: holds | only that `AppendPass` exists |
| lenses-and-interaction.md:116 | A | A sheet click belongs to one sheet and row mapping | spec | n/a | |
| lenses-and-interaction.md:118 | A | Drag source owns identity; drop is one undoable change | spec | n/a | |
| lenses-and-interaction.md:120-125 | A | Four drag sources, destinations and the authored change | spec | n/a | |
| lenses-and-interaction.md:129 | A | Editor separates binding, graph and evaluated stream; layout keeps inspection | spec | n/a | |
| lenses-and-interaction.md:131 | A | `+ Stage` semantics per scope, in one transaction | spec | n/a | |
| lenses-and-interaction.md:133 | A | Uses and trace follow actual clocks; Silence keeps inspection | spec | n/a | |
| lenses-and-interaction.md:137 | A | Audition, Compare and Original/Trial are separate commands | spec | unchecked | name search found no trial type |
| lenses-and-interaction.md:139 | A | A trial starts from a placement or a stage held at an occurrence | spec | unchecked | |
| lenses-and-interaction.md:140 | A | Switch Original and Trial on the same transport | spec | unchecked | |
| lenses-and-interaction.md:141 | A | Show which uses inherit each scope before Keep | spec | unchecked | |
| lenses-and-interaction.md:142 | A | Keep accepts one edit; Cancel restores; stale trials cannot overwrite | spec | unchecked | |
| lenses-and-interaction.md:144 | A | Example: arp voicing in the second Build | spec | n/a | |
| lenses-and-interaction.md:148 | A | Inspection is read-only; Back restores subject and viewport | spec | n/a | |
| lenses-and-interaction.md:150-156 | A | What can be inspected and followed from five starting points | spec | n/a | |
| lenses-and-interaction.md:160 | A | Orbit references, labels and alignment display | spec | n/a | |
| lenses-and-interaction.md:162 | A | Example: 14-step motif, 112 and 896 steps | spec | n/a | |
| lenses-and-interaction.md:166 | A | Keyboard fit, zoom and reset act on the focused tile | spec | n/a | |
| lenses-and-interaction.md:168 | A | Wheel and pinch use the tile under the event; gestures never redirect | spec | n/a | |
| lenses-and-interaction.md:170 | A | After keyboard navigation, keys keep the keyboard selection | spec | n/a | |
| lenses-and-interaction.md:172 | A | Mixer, Bank and Macros zoom axes and per-tile state | spec | n/a | |
| lenses-and-interaction.md:173 | A | Scroll moves viewports, never selection; axis lock | spec | n/a | |
| lenses-and-interaction.md:174 | A | Zoom anchors on the time or pitch under the pointer | spec | n/a | |
| lenses-and-interaction.md:175 | A | Material time axis range, `F` toggle, legibility rules | spec | checked: holds | only that `MAX_SONG_STEPS` exists |
| lenses-and-interaction.md:176 | A | Shift gives fine drags; Alt+Click or 0 resets | spec | n/a | |
| lenses-and-interaction.md:180-189 | A | Eight direct creation gestures and their power paths | spec | n/a | names `InlineRename` (exists) |
| lenses-and-interaction.md:196 | A | Radials open on right-click or Q, G, T, V, Z | spec | n/a | |
| lenses-and-interaction.md:198 | A | Hold, aim, release; retreating to the centre cancels | spec | n/a | |
| lenses-and-interaction.md:199 | A | A quick tap parks the radial open | spec | n/a | |
| lenses-and-interaction.md:200 | A | Crossing a sculpt petal never changes it | spec | n/a | |
| lenses-and-interaction.md:201 | B | Radial builders query metadata; no duplicate formatting or wiring | types | checked: false | est.: a radial target is chosen from display group text (radial/builders.rs:287-290) |
| lenses-and-interaction.md:204 | A | Phrase Bloom key cluster for one-handed sketching | spec | n/a | |
| lenses-and-interaction.md:210 | B | All overlays live on one stack built from three primitives | types | unchecked | `OverlayStack` exists (app state.rs:155); depth bound not located; audit: about ten hand-rolled list states |
| lenses-and-interaction.md:212-216 | C | Tier 1: Radial, InlineEntry, Picker, Confirm | rustdoc; Confirm rule in spec | checked: false | `InlineEntry` does not exist; `ValueInput`, `InlineRename`, `FilterPicker` do |
| lenses-and-interaction.md:217-220 | C | Tier 2: Palette ranking order, Song Properties, Diagnostics | rustdoc; ranking order in spec | checked: false | no `Diagnostics` overlay (one doc-comment hit in core); ranking band names exist |
| lenses-and-interaction.md:221-226 | C | Tier 3: File Hub, browsers, Settings, Help, capture sheets | rustdoc; rollback and confirm rules in spec | checked: holds | `PreviewSession`, `PropertySheet`, `OverlayCard` exist; behaviours not run; names `Document::dirty()` |
| lenses-and-interaction.md:232 | A | Review a take, audition it, compare with what Keep writes | spec | n/a | |
| lenses-and-interaction.md:234 | A | Capture keeps a bounded recent MIDI history for later retention | ask | unchecked | name searches for "retrospective" and history types found nothing |
| lenses-and-interaction.md:236 | A | Live gestures leave text entry alone; naming a lane arms one stroke | spec | n/a | |
| lenses-and-interaction.md:237 | A | Staging command behaviour in Studio, review and Jam | spec | n/a | |
| lenses-and-interaction.md:238 | A | One audition owner; solo when stopped, joins at boundary when playing | spec | n/a | B flavour: one controller |
| lenses-and-interaction.md:239 | A | MIDI port lifecycle: independent directions, rescan, reconnect rules | spec | n/a | |
| lenses-and-interaction.md:240 | A | After an input gap, release held notes and clear pickup | spec | n/a | |
| lenses-and-interaction.md:241 | A | Learn, recording, pickup and auto-map cover all parameter families | spec | unchecked | |
| lenses-and-interaction.md:242 | A | Audio recording commits a rack, node, lane and placement at once | spec | n/a | |
| lenses-and-interaction.md:243 | A | Failed recording write offers Retry, Discard, Cancel | spec | n/a | |

#### design-system.md (175 lines)

| spec:line | kind | paraphrase | home | check | note |
|---|---|---|---|---|---|
| design-system.md:3 | A | Canonical visual language every lens, widget and overlay follows | spec | n/a | |
| design-system.md:13 | A | Calm structure supporting clear musical signal | spec | n/a | |
| design-system.md:16 | A | Structure uses neutral hairline borders | spec | n/a | |
| design-system.md:17-20 | A | Colour is reserved for focus, musical signal and health | spec | n/a | |
| design-system.md:21 | A | Resting items never all carry saturated borders | spec | n/a | |
| design-system.md:23 | A | Hover and selection share bounds; pointer target may extend | spec | n/a | |
| design-system.md:26-34 | A | Five elevation levels and their surfaces | spec | checked: holds | only that the three theme names exist |
| design-system.md:37 | B | The theme module solely owns colour, type, spacing, stroke tokens | types | checked: false | `FontTokens` and `SpaceTokens` are not defined in `theme.rs` (they sit with `UiMetrics` in `metrics.rs`) |
| design-system.md:39 | B | No colour literals outside the theme; construction is private | types | unchecked | commit e5494758 claims `Color` privacy |
| design-system.md:40 | A | Blending adapts to dark and light polarity | spec | n/a | |
| design-system.md:42 | B | Six font steps; arithmetic on font sizes is forbidden | types | unchecked | |
| design-system.md:43 | C | Spacing tokens derive from `UiMetrics` | rustdoc | unchecked | |
| design-system.md:44 | C | Named radius, stroke and glow tokens | rustdoc | checked: holds | `RadiusTokens`, `StrokeTokens`, `GlowTokens` exist |
| design-system.md:51 | B | The font parser is used only for metrics and outlines | crates | unchecked | parser named in `font.rs`, `metrics.rs`, `theme.rs` |
| design-system.md:52 | B | All text and icons render through the vector shader; no atlases | crates | unchecked | `gpu/slug.wgsl` exists |
| design-system.md:53 | A | Two embedded monospace families; ligatures off | spec | checked: holds | both family names exist |
| design-system.md:56 | A | Notes and audible change outrank metadata; trials name what is heard | spec | n/a | |
| design-system.md:57 | A | Dwell or keyboard inspection reveals full details without blocking | spec | n/a | |
| design-system.md:58 | A | No shortcut walls inside lenses or chrome | spec | n/a | |
| design-system.md:59 | A | No cryptic single-letter badges | spec | n/a | |
| design-system.md:62 | A | Every dimension is a 100% baseline; scale runs 0.85 to 1.50 | spec | checked: holds | bounds are `UI_SCALE_MIN/MAX` owned by `cadence_app::view` |
| design-system.md:64-66 | A | Fonts, chrome, rails, dials, overlays and pointer thresholds scale | spec | n/a | |
| design-system.md:67 | A | Caps are viewport ratios, never fixed pixel ceilings | spec | n/a | |
| design-system.md:68 | A | Pointer overlays receive the same scaled theme | spec | unchecked | audit: jam HUD uses unscaled pixels |
| design-system.md:70 | A | Hairlines, gridlines and accent bars do not scale | spec | n/a | |
| design-system.md:71 | B | Each lens has one geometry shared by layout, drawing and hit testing | types | checked: false | geometry structs exist for mixer, macros, cable graph, devices, bank; none found for Score, racks, Sample, Take, Orbit; tile header height has two formulas (gui chrome.rs:293, :305) |
| design-system.md:72 | B | Layout changes are verified at three scales in dark and light | drop (AGENTS.md gate 7 owns it) | unchecked | audit: no golden-image tests |
| design-system.md:74 | A | Baseline spacing rhythm in pixels | spec or ask | n/a | |
| design-system.md:82 | A | Header is two fixed rows, 54 px, one geometry for draw and hit | spec | checked: holds | `BASE_TOP_CHROME_H = 54.0` |
| design-system.md:84-87 | A | Header row contents | spec | n/a | |
| design-system.md:89 | A | Header keeps Tile, Follow, Help; no preset pills | spec | n/a | |
| design-system.md:90 | A | Meter visibility: Auto, Always, Off | spec | n/a | |
| design-system.md:91 | A | Under width pressure, shorten and omit; never a third row | spec | n/a | |
| design-system.md:95 | A | Footer is one row with three distinct regions | spec | n/a | |
| design-system.md:97-103 | A | Tile header is 26 px with five slots | spec | checked: holds | `BASE_DECK_FRAME_HEADER_H = 26.0` |
| design-system.md:109 | B | Every widget is implemented once in the widgets module | crates | checked: false | `widgets/` has six files; the cable graph is in `decks/cable_graph.rs`; no meter or response-plot widget file |
| design-system.md:112-114 | A | Compact dial: cap, 270° track, value arc, position dot | spec | n/a | |
| design-system.md:115 | B | Dial values are formatted upstream and never re-parsed in the renderer | types | checked: false | est.: `overlays/file_hub.rs` and `decks/effect/time.rs:46` parse display strings |
| design-system.md:116 | A | Modulation draws as a violet arc; bindings as a corner dot | spec | n/a | |
| design-system.md:117 | A | Hero dial is the same geometry, larger | spec | n/a | |
| design-system.md:119 | A | One Sound Rack link shared by Score bar and Material Rack | spec | n/a | |
| design-system.md:122 | A | Sound Rack and Material Rack share one visual grammar | spec | n/a | |
| design-system.md:124-127 | A | Sound Rack Panel: chip strip, quick pins, module drill-in | spec | n/a | |
| design-system.md:129 | A | Playable controls grouped by output | spec or ask | unchecked | depends on arrangement-space.md:372 |
| design-system.md:130 | A | Material Rack needs no separate pins tab | spec | n/a | |
| design-system.md:131 | A | Trace ribbon distinguishes a stage rest from Silence | spec | n/a | |
| design-system.md:132 | A | Stage strip with sparklines and typed side-input pills | spec | n/a | |
| design-system.md:133-137 | A | Focused editors for Notes, Rhythm, Values, Transform | spec | n/a | |
| design-system.md:138 | A | Pinned live stage monitors; Placement Out by default | spec | n/a | |
| design-system.md:139-140 | A | Patchbays and Map share one typed-port canvas | spec | checked: holds | only that `CableGraph` exists |
| design-system.md:143 | A | Uniform Out strip anatomy | spec | n/a | |
| design-system.md:144 | A | Routing cables draw only for the selected or hovered strip | spec | n/a | |
| design-system.md:145 | A | Route preview shows hidden stages and omitted ends | spec | n/a | |
| design-system.md:148 | A | Lane header anatomy | spec | n/a | |
| design-system.md:149 | A | Clip and Silence appearance | spec | n/a | |
| design-system.md:150 | A | Compare draws input outlined and output filled | spec | n/a | |
| design-system.md:151 | A | Form rail and inline placement bar contents | spec | n/a | |
| design-system.md:155 | A | Radial scrim and dashed guide ring | spec | n/a | |
| design-system.md:156 | A | Crown sits above the top petal | spec | n/a | includes a layout expression |
| design-system.md:157 | A | Centre hub: cancel circle or Back button | spec | n/a | |
| design-system.md:158 | A | Aiming ray changes colour when armed | spec | n/a | |
| design-system.md:159 | A | Uniform capsules; only the aimed petal lights | spec | n/a | |
| design-system.md:160 | A | Sculpt petals embed a mini arc gauge | spec | n/a | |
| design-system.md:163-165 | B | Tier 2 and 3 overlays share one sheet primitive; no custom renderers | types | unchecked | `OverlaySheet` exists; `SplitPane` name not found; audit: about ten list implementations |
| design-system.md:171 | C | Three ordered display layers | rustdoc | checked: holds | `BaseFloat` exists |
| design-system.md:172 | C | One command stream per layer across three shaders | rustdoc | checked: holds | the four shader files exist |
| design-system.md:173 | B | Clips are available only through a scoped closure | types | checked: holds | `push_clip` is private (gui display.rs:744) |
| design-system.md:174 | C | Three-stage HDR pass on a 16-bit float target | rustdoc | checked: false | no `Rgba16` anywhere; `BLOOM_FORMAT = Rgba8Unorm` (gui gpu/mod.rs:17) |
| design-system.md:175 | A | Rendering idles after one final settling frame | spec | n/a | |

## Behaviour inventory

The closed sets of the reference tree at `191bc75b`. A rebuild offers every member or the ledger says why not. Mapping each member to the oracle that pins it is not done yet.

| Set | Members | Listed from | Checked after the rebuild by |
|---|---|---|---|
| Wire actions | 202 | listed by the binary (reply to an unknown action) | Names are free to change. Each maps to a command, an authoring call or a stated removal; the example scripts are rewritten and replayed |
| Palette and key commands | 112 | `StudioCommand` in `crates/app/src/commands/catalog.rs` | One identity each in the new catalog, or a stated merge; same keys give the same result side by side |
| Radial commands | 95 | `RadialCommand` in `crates/app/src/controller/editor/radial/mod.rs` | Merged into the same catalog; each radial offers the same choices for the same target |
| Transport commands | 19 | `TransportCommand` in `crates/app/src/commands/mod.rs` | Merged into the same catalog |
| Lenses | 13 | `DeckKind` in `crates/app/src/layout.rs` | One lens module each; screenshots at 85, 100 and 150 percent in three themes; workflows driven by hand |
| Overlays | 15 | `ActiveOverlay` in `crates/app/src/state.rs` | One overlay each, built from shared parts; keys and pointer driven side by side |
| Layout presets | 4 | `WorkspacePreset` in `crates/app/src/layout.rs` | Same tiles in the same places |
| Creation forms | 19 | `WorkflowKind` in `crates/app/src/drafts/plan.rs` | Each form creates the same project content |
| Voice modules | 11 | `ModuleKind` in `crates/core/src/rack/modules.rs` | Audio reference; the module contract matrix |
| Insert effects | 8 | `EffectKind` in `crates/core/src/mixer/effects.rs` | Audio reference; the effect contract matrix |
| Material transforms | 18 | `TransformOp` in `crates/core/src/material/types.rs` | Audio reference; evaluator tests |
| Primitive edits | 72 | `Edit` in `crates/core/src/material/types.rs` | Model tests; take journals replay to identical audio |
| Command-line flags | 36 | `cadence --help` | Same flags, same outputs for check, render, stems, kit render, import and recover |
| Control subcommands | 8 | `cadence ctl --help` | Same subcommands over the new protocol |

**Existing tests:** 1875 listed by the test binaries. They follow the code: a test that encodes the old shape is rewritten against the new interface, and the behaviour it pinned stays pinned.

<details><summary>Tests by top-level module</summary>

| Module | Tests |
|---|---|
| `controller` | 230 |
| `dsp` | 117 |
| `material` | 87 |
| `decks` | 74 |
| `audio` | 73 |
| `view` | 72 |
| `pointer` | 60 |
| `arrangement_workflow` | 47 |
| `host` | 46 |
| `drafts` | 32 |
| `modular_voice` | 31 |
| `mix_engine` | 29 |
| `cli` | 28 |
| `material_workflow` | 26 |
| `file_hub_and_assets` | 25 |
| `live_workflow` | 22 |
| `commands` | 22 |
| `workflow_drafts` | 19 |
| `overlays` | 18 |
| `param_ops` | 16 |
| `pattern_and_mixer_workflows` | 16 |
| `take_workflow` | 16 |
| `rack` | 16 |
| `material_core` | 16 |
| `rbs` | 16 |
| `deck_workflow` | 15 |
| `layout` | 14 |
| `live_session` | 14 |
| `sampler` | 14 |
| `playback_projection` | 13 |
| `modal_authoring` | 12 |
| `navigation_confirms_and_hints` | 12 |
| `robustness` | 12 |
| `workflow_session` | 12 |
| `params` | 12 |
| `widgets` | 12 |
| `ctl_bridge` | 11 |
| `transport_workflow` | 11 |
| `store` | 11 |
| `arrange_and_graph` | 11 |
| `external_presets` | 10 |
| `rack_zones_bounce` | 10 |
| `asset_readiness` | 9 |
| `live_staging_midi_pan` | 9 |
| `macros` | 9 |
| `preview_browser` | 9 |
| `authoring_draft` | 9 |
| `follow_workflow` | 9 |
| `mixer` | 9 |
| `arrangement_projection` | 9 |
| `follow_projection` | 9 |
| `midi` | 9 |
| `display` | 9 |
| `hit` | 9 |
| `audio_recording` | 8 |
| `arrange_pattern_bank_workflows` | 8 |
| `chain_workflow` | 8 |
| `links_and_modulations` | 8 |
| `take` | 8 |
| `live_compile` | 8 |
| `font` | 8 |
| `modular_rack` | 7 |
| `overlays_and_palette` | 7 |
| `sample_deck_and_slicing` | 7 |
| `music` | 7 |
| `chrome` | 7 |
| `patterns_and_overlays` | 7 |
| `marquee_selection_and_pods` | 6 |
| `signal_graph` | 6 |
| `runtime` | 6 |
| `tests` | 6 |
| `lens_sources` | 6 |
| `cli_tests` | 5 |
| `dsp_eq_limiter_fm` | 5 |
| `zone_params_and_routing` | 5 |
| `controls` | 5 |
| `devices_audio_deck` | 5 |
| `sample_catalog` | 5 |
| `search_and_help` | 5 |
| `sections_and_live_values` | 5 |
| `studio_sculpt_and_orbit` | 5 |
| `live` | 5 |
| `domain` | 4 |
| `sample_deck` | 4 |
| `staging_macros_devices` | 4 |
| `sample_markers` | 4 |
| `nodes_and_chains` | 3 |
| `performance_identity` | 3 |
| `assets` | 3 |
| `evaluate` | 3 |
| `filter_patterns` | 3 |
| `follow` | 3 |
| `playback` | 3 |
| `presets` | 3 |
| `score` | 3 |
| `timeline` | 3 |
| `rack_and_zones` | 3 |
| `feedback` | 2 |
| `host_io` | 2 |
| `format` | 2 |
| `midi_map` | 2 |
| `resources` | 2 |
| `gpu` | 2 |
| `icon` | 2 |
| `metrics` | 2 |
| `theme` | 2 |
| `fx` | 2 |
| `mixer_and_metering` | 2 |
| `shaders` | 2 |
| `absolute_sample_paths_are_rejected_and_save_stays_portable` | 1 |
| `all_showcase_examples_and_takes_pass_signal_hygiene` | 1 |
| `equal_power_pan_law_preserves_stereo_power_across_synth_and_sampler` | 1 |
| `factory_synth_drum_kits_satisfy_module_budgets_crash_acoustics_choke_and_multistyle_grooves` | 1 |
| `mixed_meter_sections_and_sub_step_offsets_render_with_exact_timing` | 1 |
| `no_example_project_or_take_contains_absolute_sample_paths` | 1 |
| `offline_compile_and_live_ring_window_have_exact_parity` | 1 |
| `rack_zone_velocity_split_gain_and_choke_invariants` | 1 |
| `same_host_render_is_sample_deterministic` | 1 |
| `stock_chords_leave_headroom_on_the_downbeat` | 1 |
| `unity_master_and_limiter_ceiling_enforce_exact_dbfs_bounds` | 1 |
| `bank_launchpad_populates_all_non_empty_slots_up_to_32_without_altering_song_audio` | 1 |
| `delay_track_5_and_compressor_track_8_automate_mid_song` | 1 |
| `delay_track_5_echo_pan_automates_stereo_return_bus_across_bars` | 1 |
| `dense_drum_steps_over_six_voices_stay_flat_without_dropping_any_hits_and_bpm_scales_909_flam` | 1 |
| `dense_four_device_mix_with_high_q_pcf_echo_and_automated_gains_stays_unclipped` | 1 |
| `echo_send_via_channel_sends_and_param_address_send_renders_wet_tail` | 1 |
| `edit_resize_node_supports_song_length_values_up_to_max_steps` | 1 |
| `event_driven_sub_bar_segment_coalescing_preserves_phase_and_bar_compactness` | 1 |
| `import_uses_the_incoming_kits_samples_and_automated_filter_bank` | 1 |
| `master_level_automation_and_v42_channel_mute_unmute_render_accurately` | 1 |
| `master_level_zero_renders_true_digital_silence` | 1 |
| `mixer_channel_pans_target_channel_pan_with_zero_double_panning` | 1 |
| `mixer_routes_synths_and_drums_through_unity_group_busses` | 1 |
| `musical_section_detection_tracks_arrangement_form_and_preserves_loop_region` | 1 |
| `pcf_track_7_honors_native_pattern_decay_and_dynamic_bp_lp_mode_switch` | 1 |
| `peek_rbs_header_matches_full_import_for_iff_and_1x_smf_without_ghost_909` | 1 |
| `rbs_import_leaves_macros_unbound_so_direct_knob_edits_take_effect` | 1 |
| `rbs_rising_edge_fx_reactivation_and_peek_header_loop_end` | 1 |
| `shipped_multi_vco_drum_kits_automate_all_zone_vcos_and_zero_static_echo_pan` | 1 |
| `synthetic_full_song_mode_fade_in_transpose_echo_send_and_zero_clips` | 1 |
| `tb303_cross_bar_slide_lookahead_handles_rest_note_transpose_and_shuffle` | 1 |
| `tb303_deduplicates_exact_duplicates_and_derives_transposed_parts_with_identical_midi` | 1 |
| `tb303_down_octave_notes_exact_midi_and_cross_c2_transposition_sharing` | 1 |
| `tb303_slide_legato_glides_under_max_shuffle_and_accent_barks_cleanly` | 1 |
| `tb303_tune_uses_exact_rebirth_semitone_table_with_center_deadzone` | 1 |
| `tr808_and_tr909_global_accent_knob_scales_velocities_across_sections` | 1 |
| `tr808_and_tr909_tracks_emit_per_zone_drum_automations_without_kit_wide_mismappings` | 1 |
| `tr808_voice_selectors_support_both_static_and_dynamic_congas_claves_maracas` | 1 |
| `accelerated_reverse_changes_cells_inside_a_song_step` | 1 |
| `coincident_stack_readers_draw_each_sibling_once` | 1 |
| `concat_reusing_the_same_seed_does_not_superimpose_the_next_visit` | 1 |
| `double_speed_shows_one_pass_including_the_second_source_step_of_each_song_step` | 1 |
| `each_stack_reader_contributes_only_its_anchored_pass_in_either_input_order` | 1 |
| `half_speed_includes_later_siblings_with_fractional_positions_and_gates` | 1 |
| `pinned_occurrence_ignores_a_parallel_placement_reading_the_same_source` | 1 |
| `reverse_preserves_fractional_onsets_and_stops_gates_at_step_jumps` | 1 |
| `fixed_notes_can_cross_the_same_harmony_change` | 1 |
| `transposed_song_cannot_claim_its_unchanged_placement_matches_the_take` | 1 |
| `unfolding_a_loop_across_a_harmony_change_cannot_retune_the_second_pass` | 1 |
| `a_changed_section_gets_an_override_only_on_the_selected_visit` | 1 |
| `a_kept_mute_covers_the_winning_pickup_without_silencing_the_hidden_tail` | 1 |
| `a_later_gap_preserves_the_earlier_tail_while_a_pickup_overrides_it` | 1 |
| `a_live_only_take_replays_launches_and_rejects_ambiguous_score_writes` | 1 |
| `a_loop_keeps_each_pass_with_the_original_restart_phase_and_exceptions` | 1 |
| `a_loop_relocated_over_another_key_retains_its_original_conductor` | 1 |
| `a_pickup_and_visit_silence_cover_only_their_heard_steps` | 1 |
| `a_section_launch_restarts_when_the_next_visit_begins_mid_bar` | 1 |
| `an_oversized_review_cannot_replace_the_loaded_take` | 1 |
| `kept_launch_spans_the_incoming_pickup_in_either_storage_order` | 1 |
| `live_rides_do_not_split_placements_or_detach_their_bindings` | 1 |
| `mixed_meter_cards_write_exactly_the_marked_passage` | 1 |
| `recording_mid_bar_never_overwrites_music_outside_the_recording` | 1 |
| `rejected_split_preserves_the_song_take_and_revision` | 1 |
| `restoring_a_deleted_lane_requires_an_explicit_destination` | 1 |
| `restoring_a_replaced_second_phrase_is_one_edit` | 1 |
| `the_heard_definition_survives_a_changed_visit_substitution` | 1 |
| `two_phrases_in_one_unedited_take_bar_survive_enter_without_history` | 1 |
| `uncovered_steps_stay_empty_between_short_phrases` | 1 |
| `direct_left_hand_decks_split_tab_cycle_and_cua_chords_dispatch_cleanly` | 1 |
| `dynamic_picker_digit_ranges_macros_slots_and_modal_sheets_work_end_to_end` | 1 |
| `modeless_studio_across_all_27_scopes_leaves_unbound_motion_keys_inert` | 1 |
| `repeat_gating_and_alt_live_layer_isolation_hold_across_studio_and_modals` | 1 |
| `unified_cursor_pies_q_g_t_z_v_enforce_safe_tags_petal_cap_and_crown_value_entry` | 1 |
| `a_marquee_on_a_resumed_section_phrase_copies_its_whole_occurrence` | 1 |
| `adding_a_material_stage_updates_the_heard_chain_for_exactly_the_chosen_scope` | 1 |
| `bypass_in_build_ii` | 1 |
| `compare_observes_placement_phase` | 1 |
| `create_from_a_pinned_visit_stays_in_that_tile_and_starts_an_independent_source` | 1 |
| `empty_sample_lens_has_no_midi_destination` | 1 |
| `held_chords_and_substep_controls_trace_the_onsets_that_supply_them` | 1 |
| `inline_material_rename_is_scoped_while_an_explicit_action_names_the_requested_node` | 1 |
| `inspecting_silence_keeps_underlying_stages_and_suppresses_placement_out` | 1 |
| `layout_switch_keeps_the_placed_output_while_inspecting_an_upstream_stage` | 1 |
| `local_scope_rejects_stage_changes_but_permits_piano_roll_exceptions` | 1 |
| `mixer_view_in_second_visit` | 1 |
| `open_second_visit` | 1 |
| `opening_then_selecting_a_different_visit_updates_trace` | 1 |
| `orbit_and_score_append_the_same_shared_pass_after_a_later_visit` | 1 |
| `orbit_hover_retains_the_pinned_visit_while_score_points_to_another_repeat` | 1 |
| `orbit_reports_hidden_lanes_and_honors_silence_in_the_visible_visit` | 1 |
| `palette_opens_orbit_on_the_selected_repeat` | 1 |
| `pinned_orbit_respects_section_instance` | 1 |
| `reconnecting_a_side_input_on_a_visit_preserves_the_section_and_the_active_stage` | 1 |
| `reopening_material_from_score_after_orbit_restores_the_clicked_step` | 1 |
| `score_focus_is_independent_of_pinned_material_rack` | 1 |
| `score_twins_keep_distinct_visits_marquees_and_folded_rows` | 1 |
| `selecting_placements_follows_both_visits` | 1 |
| `time_scale_trace_includes_the_contributing_source_step` | 1 |
| `upstream_note_edit_reaches_only_the_selected_visit_and_survives_reset` | 1 |
| `visit_insertion_retains_the_parameter_drivers_that_shape_the_inherited_stage` | 1 |
| `visit_property_edit_clones_the_inherited_section_stage_and_keeps_the_authored_target` | 1 |
| `config` | 1 |
| `all_committed_examples_and_presets_parse_and_roundtrip_identically` | 1 |
| `document_codec_roundtrips_sections_flags_recovery_and_strictly_rejects_unknown_fields` | 1 |
| `dto_schemas_enforce_strict_bounds_choice_slugs_and_compact_defaults` | 1 |
| `factory_filter_grooves_validate_roundtrip_nodes_and_fallback_on_corrupt_roots` | 1 |
| `generated_note_transforms_reject_bad_velocity_and_gate_at_decode` | 1 |
| `portable_bundle_accepts_only_one_competing_writer` | 1 |
| `portable_bundle_copies_samples_and_uses_resolved_hints` | 1 |
| `portable_bundle_failure_leaves_the_destination_untouched_and_can_be_retried` | 1 |
| `portable_bundle_leaves_linked_folders_and_unrelated_entries_intact` | 1 |
| `preset_catalog_scanner_respects_priority_limits_and_skips_groove_banks` | 1 |
| `project_dto_rejects_invalid_song_fields_and_mismatched_rack_payloads` | 1 |
| `rack_preset_and_midi_profile_and_filter_grooves_and_config_roundtrip_and_enforce_bounds` | 1 |
| `take_journal_disk_and_memory_sinks_enforce_caps_recovery_and_strict_schema` | 1 |
| `take_journal_rejects_oversized_headers_and_never_truncates_an_existing_take` | 1 |
| `incompatible_project_identity_precedes_unknown_payload_fields_in_any_order` | 1 |
| `malformed_documents_retain_their_payload_diagnostics` | 1 |
| `recovery_accepts_a_torn_final_label_and_rejects_a_complete_unplayable_change` | 1 |
| `rejected_bundle_and_session_files_are_left_intact` | 1 |
| `take_envelope_and_embedded_project_are_checked_independently` | 1 |
| `take_recovery_cannot_drop_an_incompatible_project_replacement` | 1 |
| `trigger_update_preserves_omitted_set_and_clear` | 1 |
| `keys` | 1 |
| `common` | 1 |
| `headless_metal_slug_interleaved_occlusion_rotation_aa_and_zero_alloc_zoom` | 1 |
| `headless_metal_slug_on_demand_unicode_and_overlay_bloom` | 1 |
| `headless_metal_slug_renders_both_families_scales_and_themes_cleanly` | 1 |
| `slug_precompiled_symbol_set_has_distinct_families_and_zero_missing_ui_glyphs` | 1 |
| `arrange_ruler_mute_solo_placement_move_resize_open_and_zoom_dispatch` | 1 |
| `bank_launch_macros_dial_and_signal_graph_cable_and_zoom_dispatch` | 1 |
| `bus_and_master_sound_rack_chain_and_add_effect_radial_dispatch` | 1 |
| `chrome_play_follow_breadcrumb_and_deck_focus_dispatch` | 1 |
| `discrete_switch_single_click_folded_lane_group_drag_rigid_note_clamp_ghosts_and_narrow_routing_pod` | 1 |
| `dwell_free_radial_center_cancel_subring_center_back_right_click_pop_and_sculpt_bind` | 1 |
| `effect_eq_mid_2d_handle_filter_handle_and_bypass_dispatch` | 1 |
| `fractional_wheel_accumulator_dominant_axis_deadzone_dual_live_bank_and_single_click_sheets` | 1 |
| `full_length_value_curve_keeps_short_pulses_and_pinch_position` | 1 |
| `hover_solo_and_mute_target_lanes_on_placements_and_conductor_orbit_and_authoring_pills_commit_or_cancel` | 1 |
| `kit_authoring_empty_pills_one_click_choices_hover_focus_patchbay_jacks_and_graph_dive` | 1 |
| `material_patchbay_gestures_preserve_pinned_siblings_and_the_panel` | 1 |
| `mixer_strip_fader_shift_precision_pan_mute_solo_and_detail_row_dispatch` | 1 |
| `output_auto_meter_tracks_the_visible_tiles_when_score_is_maximized` | 1 |
| `output_body_focus_header_zoom_restore_and_dock` | 1 |
| `overlays_preset_browser_tabs_backdrop_isolation_file_hub_finder_and_confirm` | 1 |
| `pattern_rhythm_pad_velocity_gate_coalesced_drags_and_zoom_dispatch` | 1 |
| `rack_module_bypass_and_kit_zone_mute_solo_dispatch_via_hover_and_clicks` | 1 |
| `rack_quick_module_cards_header_focus_direct_2d_handle_drag_and_effect_semantic_pods` | 1 |
| `rack_tabs_module_pills_patchbay_double_click_magnetic_cable_and_filter_drag` | 1 |
| `record_badges_take_cards_value_canvas_insets_and_double_click_exact_edit` | 1 |
| `right_click_mixer_radial_petal_drag_scrubs_fader_with_single_undo_and_crown_pops_back` | 1 |
| `right_click_radial_anchors_without_mutating_toggles` | 1 |
| `sample_waveform_cursor_slice_crop_loop_drags_and_zoom_dispatch` | 1 |
| `shift_drag_marquee_overlay_multi_note_and_multi_placement_drag_and_alt_duplicate` | 1 |
| `wheel_and_zoom_use_the_hovered_sound_rack_twin_without_changing_focus` | 1 |

</details>

<details><summary>Wire actions (202)</summary>

`get_state`, `inspect_assets`, `inspect`, `set_arrange_view`, `select_arrangement_event`, `inspect_arrangement_event`, `select_node`, `select_lane`, `select_placement`, `select_rack`, `select_effect`, `open_local_scope`, `zone_select`, `zone_step`, `set_monitor`, `set_deck`, `pin_deck`, `stop_audition`, `stop`, `audio_panic`, `restart_loop`, `stage`, `release_live_values`, `clear_meters`, `audition`, `play`, `cue_selection`, `cue_song`, `cue_bar`, `launch`, `release`, `release_all`, `toggle_lane`, `cancel_pending`, `advance`, `jump_section`, `finish_staging`, `live_value`, `toggle_loop`, `disable_loop`, `clear_loop`, `toggle_follow`, `toggle_take_armed`, `set_lane_muted`, `set_lane_solo`, `set_rack_muted`, `set_rack_solo`, `set_loop_region`, `loop_section`, `set_follow`, `set_take_armed`, `edit`, `transaction`, `create_node`, `rename_node`, `delete_node`, `resize_node`, `set_node_bypass`, `set_note`, `set_rhythm`, `set_value`, `set_value_mode`, `vary_node`, `detach_node`, `set_variation_step`, `fork_node`, `freeze_node`, `extract_rhythm`, `extract_contour`, `wrap`, `unwrap`, `reorder_chain`, `create_lane`, `update_lane`, `placed_lane`, `place_node`, `set_exception`, `rename_lane`, `reorder_lane`, `delete_lane`, `delete_placement`, `delete_section`, `create_section`, `place_section`, `unplace_section`, `move_section_instance`, `rename_section`, `resize_section`, `set_section_key`, `set_section_harmony`, `set_section_tempo`, `set_section_time_signature`, `set_section_feel`, `set_section_value`, `set_instance_conductor`, `set_instance_value`, `set_section_node_override`, `set_instance_node_override`, `capture_section`, `detach_section`, `own_section_block`, `revert_section_block`, `silence_lane`, `update_placement`, `set_tempo`, `set_time_signature`, `set_bars`, `set_key`, `set_title`, `set_timing`, `set_song_harmony`, `set_song_feel`, `set_end_rule`, `add_launchable`, `drop_launchable`, `create_rack`, `set_rack_patch`, `rack_add_module`, `rack_remove_module`, `rack_rename_module`, `rack_set_module_bypass`, `rack_connect_cable`, `rack_disconnect_cable`, `rack_pin_control`, `rack_unpin_control`, `rack_add_modulator`, `rack_remove_modulator`, `rack_set_modulator_bypass`, `rack_set_modulator_trigger_lane`, `rack_add_mod_link`, `rack_remove_mod_link`, `load_preset`, `rename_rack`, `delete_rack`, `delete_duck`, `update_duck`, `add_effect`, `delete_effect`, `move_effect`, `set_effect_bypass`, `rename_effect`, `set_rack_output`, `set_rack_send`, `set_filter_env_source`, `add_duck`, `zone_add`, `zone_duplicate`, `zone_remove`, `zone_set_sample`, `zone_load_preset`, `zone_rename`, `zone_set_range`, `zone_set_velocity`, `zone_set_choke`, `zone_import_folder`, `rack_set_zone_muted`, `rack_set_zone_solo`, `set_sampler_region`, `set_sampler_slices`, `slice_to_rack_kit`, `process_sample`, `set_param`, `delete_modulation`, `add_modulation`, `keep_override`, `keep_range`, `set_macro`, `keep_live_value`, `keep_all_live_values`, `rename_macro`, `bind_macro`, `unbind_macro`, `clear_macro`, `undo`, `redo`, `restart_audio`, `rescan_audio`, `toggle_audio_record`, `stop_audio_record`, `cancel_audio_record`, `cycle_input_monitor`, `set_midi_profile`, `set_midi_pad_mode`, `set_midi_pickup`, `configure_audio_input`, `start_audio_record`, `reload_samples`, `reload_presets`, `reload_groove_bank`, `discard_take`, `load_groove_bank`, `save_bundle`, `save_preset`, `save`, `load`, `import_external`, `new`, `export`, `save_take`, `load_take`, `write_sample_riff_metadata`, `bounce`

</details>

<details><summary>Palette and key commands (112)</summary>

`ToggleJam`, `EnterJam`, `DismissOverlay`, `LeaveJam`, `ToggleHelp`, `OpenPalette`, `PlayOrStopPreview`, `SetPlayback`, `SongProperties`, `BrowsePresets`, `BrowseFilterGrooves`, `RenameEntity`, `DeleteEntity`, `KeepLiveValue`, `KeepAllLiveValues`, `ReleaseLiveValues`, `SetSectionConductor`, `SetSongTimeSignature`, `SetSectionTimeSignature`, `SetNoteSubStepOffset`, `PinValue`, `SetPlacementContext`, `AddEffect`, `OpenDefaultScale`, `CycleTopBarMeter`, `ToggleArrangeLaneMeters`, `JumpSection`, `LoopSection`, `PlaceSection`, `UnplaceSection`, `CaptureSection`, `DetachSection`, `OwnSectionBlock`, `RevertSectionBlock`, `SilenceLaneAtCursor`, `ToggleFoldSharedLanes`, `ExtractRhythm`, `ExtractContour`, `OpenSection`, `OpenNode`, `OpenPlacement`, `OpenMacro`, `SetRackTab`, `SetGraphMode`, `SetDevicesTab`, `OpenRack`, `OpenEffect`, `OpenLane`, `InspectLane`, `ReplacePlacement`, `OpenSaveAs`, `SaveConfig`, `SaveActive`, `Cut`, `Copy`, `Paste`, `PasteInPlace`, `SelectAllContext`, `ReviewStage`, `Transport`, `ToggleForm`, `QuickAddLane`, `MidiLearn`, `ToggleMidiRecord`, `ReloadPresets`, `ReloadSamples`, `BrowseSamples`, `Sample`, `Workflow`, `DiscardTake`, `ToggleLoop`, `CreateNode`, `DeriveNode`, `WrapTransform`, `AddControlTransform`, `AddVelocityTransform`, `ToggleTransformBypass`, `VaryNode`, `DetachNode`, `RenameNode`, `RenameLane`, `RenameEffect`, `ForkFilterGroove`, `SaveFilterGroove`, `GoDeck`, `GoDevices`, `AudioPanic`, `RestartAudio`, `RescanAudio`, `ToggleOutputMonitor`, `LayoutPreset`, `ToggleZoom`, `ZoomViewIn`, `ZoomViewOut`, `ZoomViewReset`, `NewProject`, `FileHub`, `KeepFocusedOverride`, `KeepAllOverrides`, `ReleaseFocusedLane`, `ReleaseAllLanes`, `ForkNode`, `FreezeNode`, `DeleteNode`, `OpenInspect`, `OpenSettings`, `SetTheme`, `OpenHelp`, `OpenAssets`, `Quit`, `Undo`, `Redo`

</details>

<details><summary>Radial commands (95)</summary>

`Studio`, `ToggleBypass`, `ToggleMute`, `ToggleSolo`, `OpenArrangePlacement`, `WrapPlacement`, `OpenWrapPlacementForm`, `ForkPlacement`, `OwnSectionBlock`, `ClearPlacementExceptions`, `DuplicatePlacement`, `BounceLane`, `WrapChainStage`, `UnwrapChainStage`, `CreateAndPlacePatternOnLane`, `PlaceExistingOnLane`, `AuditionLane`, `EditSection`, `AppendSectionPass`, `CreateRootMaterial`, `QuantizePatternNotes`, `PlaceMaterialOnSelectedLane`, `AddMaterialToLaunch`, `EditNodeDefinition`, `PatternTransform`, `DerivePattern`, `ForkNode`, `AuditionNode`, `TogglePatternGhosts`, `PatternVoicing`, `PatternStackVoice`, `PatternTonnetz`, `PatternTieMerge`, `PatternTupletSplit`, `PatternNoteTweak`, `InsertPatternNote`, `DeletePatternNote`, `ToggleRhythmStep`, `ClearRhythmStep`, `NewEuclideanNode`, `SetNodeValueMode`, `DeleteValuePoint`, `AssignValueToParam`, `InspectNode`, `RackAddModule`, `RackTogglePinModule`, `AuditionRack`, `RackAddZone`, `RackOpenWaveform`, `RouteRack`, `ForkGroove`, `MoveEffect`, `MoveEffectRack`, `ShowModLinks`, `AddRackModulator`, `CycleRackModulatorTriggerLane`, `AddRackModLink`, `FocusRackChain`, `AddBusRack`, `AddDuck`, `CreateSend`, `ClearRackMeters`, `BankOpenPattern`, `BankAudition`, `MacroAddBinding`, `ClearMacro`, `InvertMacroBinding`, `ToggleRackPin`, `MidiLearnParam`, `BindParamToMacro`, `AttachModulation`, `UnlinkAllModulations`, `ResetParamDefault`, `ExactParamInput`, `EnterJam`, `OpenLinksMenu`, `FollowSource`, `NavigateEdge`, `WindowCycleFocus`, `WindowTogglePin`, `WindowCloseDeck`, `WindowOnlyDeck`, `WindowFocusDir`, `SetArrangeView`, `TogglePhraseBloom`, `TogglePatternEditScope`, `FinishStaging`, `SetValueInterpolation`, `ResetDeckZoom`, `SetTileKind`, `AddTileKind`, `BranchPattern`, `ClearPattern`, `ClearPatternPitchRow`, `KeepTakeSelection`

</details>

<details><summary>Transport commands (19)</summary>

`ToggleFollow`, `CueBar`, `LoopSection`, `ClearLoop`, `CancelAllPending`, `CycleLaunchBoundary`, `OpenCyclePicker`, `ToggleEditTiming`, `CycleEndRule`, `Stop`, `ToggleTakeArmed`, `SetTakeArmed`, `RestartLoop`, `ToggleAudioRecord`, `OpenRecordDialog`, `CycleInputMonitor`, `CueCursor`, `ClearMeters`, `OpenBounceDialog`

</details>

<details><summary>Lenses (13)</summary>

`Arrange`, `Bank`, `Pattern`, `Orbit`, `Sample`, `Mixer`, `Output`, `Take`, `Graph`, `Midi`, `Macros`, `Rack`, `Effect`

</details>

<details><summary>Overlays (15)</summary>

`Confirm`, `ValueInput`, `Radial`, `Picker`, `Properties`, `Browser`, `PresetBrowser`, `GrooveBrowser`, `SongProperties`, `Palette`, `FileHub`, `Search`, `ArrangementInspect`, `Card`, `Settings`

</details>

<details><summary>Layout presets (4)</summary>

`Compose`, `SoundDesign`, `Mix`, `SongMap`

</details>

<details><summary>Creation forms (19)</summary>

`Rack`, `Lane`, `EditLaunchable`, `FreezeNode`, `Place`, `PlacedLane`, `Section`, `EditSection`, `BusRack`, `Effect`, `Send`, `Duck`, `EditDuck`, `Modulation`, `EditModulation`, `ZoneImportFolder`, `SavePreset`, `Bounce`, `Record`

</details>

<details><summary>Voice modules (11)</summary>

`Vco`, `Sampler`, `Noise`, `Env`, `Lfo`, `Filter`, `Vca`, `Drive`, `LoFi`, `Resonator`, `Out`

</details>

<details><summary>Insert effects (8)</summary>

`Delay`, `Reverb`, `Eq`, `Chorus`, `Drive`, `Filter`, `Compressor`, `Limiter`

</details>

<details><summary>Material transforms (18)</summary>

`Follow`, `Mask`, `Transpose`, `Velocity`, `Shape`, `Control`, `NotesFromValues`, `TimeScale`, `Swing`, `Ratchet`, `Shift`, `Reverse`, `Chance`, `Every`, `Arp`, `RangeFold`, `Concat`, `Stack`

</details>

<details><summary>Primitive edits (72)</summary>

`InsertStage`, `PutNode`, `RemoveNode`, `RenameNode`, `SetNote`, `SetRhythm`, `SetValue`, `ResizeNode`, `ForkNode`, `FreezeNode`, `SetVariationStep`, `SetNodeBypass`, `CreateRack`, `UpdateRackMeta`, `UpdateRackVoice`, `ReplaceRackVoice`, `AddRackZone`, `RemoveRackZone`, `ReorderRackZone`, `AddRackModule`, `RemoveRackModule`, `RenameRackModule`, `SetRackModuleBypass`, `SetRackZoneMuted`, `SetRackZoneSolo`, `ConnectCable`, `DisconnectCable`, `PinPanelControl`, `UnpinPanelControl`, `RemoveRack`, `PutLane`, `RemoveLane`, `ReorderLane`, `AddLaunchable`, `DropLaunchable`, `PutPlacement`, `RemovePlacement`, `SetException`, `PutSection`, `RemoveSection`, `PutInstance`, `RemoveInstance`, `SetSectionValue`, `SetInstanceValue`, `SetSectionNodeOverride`, `SetInstanceNodeOverride`, `AddEffect`, `RemoveEffect`, `MoveEffect`, `UpdateEffect`, `AddRackModulator`, `RemoveRackModulator`, `UpdateRackModulator`, `AddRackModLink`, `RemoveRackModLink`, `SetParam`, `PutModulation`, `RemoveModulation`, `PutDuck`, `RemoveDuck`, `SetTempo`, `SetTimeSignature`, `SetKey`, `SetHarmony`, `SetFeel`, `SetEndRule`, `SetBars`, `RenameProject`, `SetLiveTiming`, `SetMacroValue`, `PutMacro`, `RemoveMacro`

</details>

<details><summary>Command-line flags (36)</summary>

`--audio-device`, `--bars`, `--buffer-size`, `--check`, `--ctl`, `--empty`, `--help`, `--import`, `--key-script`, `--kit-name`, `--list-midi`, `--midi-in`, `--midi-out`, `--out-preset`, `--out-samples`, `--out-synth-preset`, `--out-voices-dir`, `--output`, `--preset-dir`, `--project`, `--recover`, `--render`, `--render-kit`, `--render-report`, `--sample-dir`, `--sample-rate`, `--sample-roots-only`, `--script`, `--session-dir`, `--silent`, `--stdio`, `--stems`, `--take`, `--take-tail-bars`, `--version`, `--write-demo`

</details>

<details><summary>Control subcommands (8)</summary>

`state`, `meters`, `action`, `keys`, `pointer`, `screenshot`, `listen`, `help`

</details>


