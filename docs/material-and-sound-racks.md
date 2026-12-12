# Material Rack and Sound Rack

A pad holds a chord while an arp picks out its notes. Change the harmony and both parts should follow. Change the arp rate and the pad should keep holding. Close the filter on the synth they share and both parts should get darker, with every note still in place. Cadence keeps track of **which musical material is shared, where it plays, and which instrument sounds it** so a musician can make each edit independently.

The **Material Rack** shows the composition graph leading to a musical output. The **Sound Rack** shows the signal graph of an instrument, bus, return, or master. Together with the **Score**, they form Cadence's core workspace lenses. [Lenses & Interaction](spec/lenses-and-interaction.md)

## Place an output, then vary the inputs

A placement is a musician’s handle on one use of a material output. A four-note phrase can be that entire graph. A harmony follower feeding an arpeggiator and a velocity curve can produce another output with exactly the same placement controls. The Score stores the reference and its timing. Cadence evaluates what that use plays from the transport position, section visit, lane and placement settings.

Read across time to ask when a phrase enters, repeats, changes or rests. Follow the destination lane to ask which sound plays it and where the audio goes. These two directions are independent. Two placements can share a phrase and play different instruments. Two lanes can play one instrument with different phrases. Selecting an upstream stage for editing keeps the downstream output and its occurrence in view.

A useful test is to move a phrase by two bars. An accent attached to its notes should move with it. A fade on a shared return should stay at its original song time. The clock and owner of the control determine that behavior, even when both controls use the same curve editor.

## What a rack contains

| | Material Rack | Sound Rack |
| --- | --- | --- |
| What you open | A material output, optionally at a particular use and musical time | A particular instrument or mix destination |
| What a connection carries | A typed musical result, such as notes, a rhythm mask, scale degrees, or a normalized curve | Audio, a trigger, or a modulation signal for a particular input port |
| What a stage does | Computes musical events or values from its sources at the requested time | Generates or processes a signal over elapsed time |
| What is shared | Several placements or downstream transforms can refer to the same node | Several lanes can play the same Voice Rack, and several racks can feed the same bus |

Both racks use the same editing vocabulary. In **Panel**, the stage determines the editor. A note source opens a piano roll, a rhythm opens a step editor, and a filter exposes cutoff and resonance. **Patchbay** shows how those stages connect, including side inputs and branches. Following a connection takes you to the object that owns the setting.

Both graphs can branch and merge. A `Stack` combines several note streams, while a `Concat` plays them in input order. A filter sums audio arriving at its audio input and reads cutoff modulation on a separate port. The port and operation tell you how each source contributes. Panel order alone cannot tell you which modules are connected.

Opening a Material Rack at an output gathers its upstream nodes into view. A harmony curve can appear in several racks and still be one editable definition. A Sound Rack owns its patch and output strip. A Voice Rack also owns the zones that respond to notes. Two lanes playing the same instrument share its filter settings, voice allocation, and effects. The Mixer presents the output strips of those same sound racks. [DSP & Audio Engine](spec/dsp-and-audio-engine.md)

## Where the graphs meet

A **definition** describes how to produce material. A **placement** is an authored reference to a `Notes` output on a lane for a span of time. A Section defines a passage once. Each section instance places it in song time. An **occurrence** is a particular use of the placement, such as the arp in the second visit to Build. A literal phrase and the output of a long transform chain are equally placeable. Rhythm and Values outputs can feed typed inputs elsewhere in the graph.

```text
Chord Cell (Notes) ──┐
                     ├─ Pad Chords (Follow) ─┬─→ place on Lush Pad
Harmony (Degrees) ───┘                      └─→ Sparkle Arp → … → place on Arp Shimmer

Lush Pad lane ──────┐
                    ├─ note events → Lead Synth ── audio → Synth bus → Master
Arp Shimmer lane ───┘
```

The transport supplies song time. For each lane, the score resolves which placement covers that time, which section and voice settings apply, and where to read each source in its cycle. The phase can run with the song, with the section, or from the placement’s own start. A one-bar Chord Cell can follow a four-bar Harmony curve. Moving the placement changes its entrance. Slipping its source phase changes which part of the cycle you hear at that entrance. Both edits preserve the reference to the same material. A pickup can even sound before the downbeat of the section that owns it. [Arrangement Space](spec/arrangement-space.md)

The **lane** supplies the destination Voice Rack. The compiled events carry timing, pitch, velocity, gate, and any per-note controls. The instrument selects the applicable zones and renders voices. Inside a voice, an oscillator can feed audio into a filter while an envelope drives its cutoff. The voices sum into the rack’s processors and output strip. A send can carry some of that audio to a reverb return.

Given the same definitions, score time, and context, the composition graph yields the same events. Rendering the signal graph also requires the state of earlier voices and effects. A delay can ring through a stretch with no new notes. A sound-only filter edit can change what we hear while the compiled notes stay valid. [Material & Timing](spec/material-and-timing.md) · [DSP & Audio Engine](spec/dsp-and-audio-engine.md)

## Where a control belongs

Consider three intentions that all involve filter cutoff. The parameter name is identical. What determines ownership is **what should cause the change and what it should follow**.

| Musical intention | Where to author it | What happens on reuse |
| --- | --- | --- |
| Give particular notes of a motif a bright attack | A material `Control` stage samples a Values curve at each note and attaches a per-note control addressed to the destination | The accents travel with the motif. The destination rack resolves the named control. |
| Open the filter throughout a build | Bind a song-clock Values curve to the rack’s cutoff parameter | The sweep stays at its song time as phrases move through the build. |
| Make the filter decay after each key strike | Patch a voice envelope to the filter inside the Sound Rack | Each voice using that zone triggers the envelope as it plays. |

The same question distinguishes an editable musical accent from a mixer fader ride. Velocity belongs to the event and can change how a synth responds. A fader changes the level of audio already produced. A lane can display either relationship when useful. [Material & Timing](spec/material-and-timing.md) · [DSP & Audio Engine](spec/dsp-and-audio-engine.md)

## Why the Score and Material Rack are sibling lenses

In the **16-bar Afterglow study**, two gaps on the Arp Shimmer lane look much alike on a piano roll. At **13.4.4**, Sparkle Arp generates a note and Rhythm Gate removes it. At **16.3.1**, the first sixteenth of beat three in bar 16, a B♭3 passes through every material stage. The Build section’s explicit **Silence** suppresses that onset on the Arp lane. Lush Pad keeps sounding through the same synth. To bring back the first note, edit the mask. To bring back the second, edit the silence span. [Arrangement Space](spec/arrangement-space.md)

The Score answers *where* that happens. It keeps the computed notes and hatched Silence span on the song ruler. **Compare** overlays a selected transform’s input and output on that same axis. The Material Rack answers *why*. Selecting the silent tail carries the **visit, lane, material, and step** into the rack. Its trace can open Harmony at source step 57. In the other direction, selecting Pad Chords highlights its seven active placements across the pad and arp lanes. Keeping the lenses separate lets the musician inspect the chord while watching both lanes at their original positions and zoom.

**Follow and Pin govern inspection. Edit scope governs authorship.** Pin Build II and select Build I in the Score to compare the two visits. In the pinned rack, double Sparkle Arp’s rate under **This visit** and only Build II’s arp speeds up. Edit the **Shared source** Chord Cell and both the pad and the arp inherit the changed notes wherever they use that cell. A visit-local edit to Chord Cell would reach both branches *within that visit*. For a single late entrance, move the placement on the Score. Each gesture answers a different musical intention while keeping the underlying relationships intact.
