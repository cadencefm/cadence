# Pure DSP Library, Unified Rack Engine & Real-Time Audio Contract

Aim for production-grade sound. Choose musical and measurable targets first, then assess the full processor in context, including quiet passages, rapid modulation and parallel routing. See [regression testing and quality assessment](../verification.md#regression-testing-and-quality-assessment).

This specification defines Cadence's pure DSP library (`cadence-core::dsp`), the **Unified Rack-as-Channel** audio architecture (voice zones, modular voice graphs, rack-level stereo processors/modulators, terminal `Out` strips, acyclic Rack DAG routing, and chained Plugin Delay Compensation), the unclipped 32-bit float signal chain, pan and fader headroom laws, and the lock-free real-time execution contract (`cadence-engine`).

> **Target design.** See the [user guide](../guide/04-mixing-fx-and-routing.md) for available workflows.
>
> [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Material & Timing](material-and-timing.md) · [Lenses & Interaction](lenses-and-interaction.md) · [Design System](design-system.md) · [Protocols & Persistence](protocols.md)

---

## 1. `cadence-core::dsp` — Single Mathematical Source of Truth

All audio synthesis, filtering, waveshaping, bit-crushing/decimation, dynamics, spatial DSP, pan laws, fader tapers, dB math, meter ballistics, waveform peak/RMS binning, and PCM quantization live once in `crates/core/src/dsp/` with **zero I/O, zero `serde`, and zero heap allocation on audio paths**. Both `cadence-engine` (real-time and offline audio) and `cadence-app` (visualizer curves and readouts) compose `cadence-core::dsp` exclusively — never duplicating DSP or metering math downstream.

| Module | Real-Time Processors | Shared Analytical / Math & UI SPOTs |
| :--- | :--- | :--- |
| `math` | `Smoother` / `LogSmoother` (1-pole exponential `f64`) | `db_to_lin`, `lin_to_db` (`-120 dB` floor), `log_to_norm` / `norm_to_log`, `midi_to_hz`, `sanitize_sample` / `sanitize_clamp`, `flush_denormal` (`1e-24`), `sanitize_sample_rate` (`1_000..=384_000 Hz`), `step_seconds_at_bpm`, `one_pole_coeff_ms`, `decay_coeff_60db_ms`, `glide_coeff_ms`, linear interpolation, fade ramps, 16-bit & 24-bit PCM quantization |
| `gain` | `apply_strip_gain`, `apply_fader_gain`, `apply_pan_balance` | `pan_mono_equal_power`, `pan_stereo_balance`, `norm_to_channel_gain` / `channel_gain_to_norm`, `nudge_channel_gain_db`, `format_db_value`, `format_gain_db`, stereo peak/RMS/phase-correlation meter ballistics (with denormal floor) |
| `noise` | `NoiseGen` (xorshift + Weyl seeding), `PinkFilter` (sample-rate-invariant Paul Kellet 7-pole) | Deterministic noise seeding constants |
| `osc` | `oscillator_sample`, `step_vco_bank`, `step_vco_bank_fm_2x` | `poly_blep`, `poly_blamp`, `phase_wrap`, `ideal_waveform`, unison detune/width/gain compensation (`MAX_UNISON = 7`), through-zero FM depth |
| `env` | `AdsrState`, `HoldDecayEnv`, `ModularEnv` (pre-delay + multi-burst), `RhythmicEnv` | Analytical ADSR / modular envelope curve evaluators |
| `biquad` | `StereoBiquad`, `Eq`, `TptOnePoleLpf`, `TptOnePoleHpf`, `DcBlock` | RBJ filter coefficients and exact `eq_response_db` frequency response |
| `filter` | `Svf`, `AcidLadder`, `RhythmicFilter` | Complex transfer functions (`svf_transfer`, `acid_ladder_transfer`, `one_pole_lpf_transfer`, parallel dry/wet `filter_mix_magnitude_db`), Acid accent & decay laws |
| `saturate` | `Drive` (`Tape`/`HardClip`/`Fold`, 4× oversampling on the driven component, direct dry input) | Waveshaper transfer curves, `soft_knee_guard_f64`, `feedback_guard_f64` (`C¹`, transparent inside `[-4, 4]`, bounded inside `(-8, 8)`) |
| `lofi` | `LoFiProcessor` (continuous mid-tread bit quantizer + phase-accumulating ZOH decimator with `quiet()` tail state) | Quantizer transfer curve (`2..24` bits, `500..48k Hz`) |
| `resonator` | `ModalResonator` (sample-rate-invariant stereo 32-mode complex damped phasor bank: `String`/`Bar`/`Membrane`/`Plate`) | Analytical mode descriptors & RT60 decay bounds (`15..8_000 ms`) |
| `sample_reader` | `SampleReader` (64-frame Kaiser-windowed sinc with a cutoff that follows the playback speed) | Reads the original recording at any speed, with no pitched copies. A note costs the same at every pitch, and treble that would fold back as false tones is removed. A recording at its own speed is heard exactly. The weights are one table shared by every voice, built when voices are made, so reading allocates nothing. With the Sampler's Anti-Alias off, a cubic curve through the nearest four frames is read instead and treble folds back |
| `sampler_voice` | `SamplerCursor`, `SamplerRegion` (stereo playback with crossfaded `Forward`/`PingPong` loops). A one-shot fades over its last `1.5 ms`, or over its second half when it lasts less than `3 ms` at the speed it plays, so a short hit keeps its attack | Loops and their crossfades are laid out as recorded frames, so both ways of reading hear the same loop |
| `dynamics` | `Compressor`, lookahead `Limiter` | Soft-knee gain-reduction computer (`6 dB` comp / `2 dB` limiter), `limiter_lookahead_frames` (`1.5 ms`) |
| `chorus` | `Chorus`, `QuadratureLfo` | Quadrature LFO phase evaluation (`0°..90°` spread) |
| `delay` | `Delay`, `DelayLine` (integer/linear/cubic Hermite, O(1) validity reset) | Raised-cosine delay-time crossfade, `PingPong`/`Stereo` blend |
| `reverb` | `Reverb` (8×8 Hadamard FDN + 4 Schroeder allpass diffusers) | Analytical broadband & HF `-60 dB` RT60 envelopes |
| `resample` | `resample_stereo` | Off-RT windowed-sinc stereo sample-rate conversion |
| `slice` | `LivePeakRecorder` | Transient/grid slicing, zero-crossing snap, trim/fade/normalize/reverse buffers, multi-resolution peak + RMS waveform binning |

---

## 2. Unified Rack-as-Channel Audio Architecture

Every audio/CV signal strip in Cadence is a **`Rack`** terminating in a mandatory **`Out` strip**, unifying voice instruments, buses, returns, and the terminal Master strip under one modular signal architecture:

- **Voice Racks (`RackRole::Voice`):** Own `1..=32` `RackZone`s mapping key/velocity splits, choke groups (`1..=8`), per-zone `muted`/`solo`, and voice settings (`Poly` / `Mono` + `Legato` + `Glide`, pitch tracking, phase reset). Active voices render per-zone modular graphs and sum cleanly into the Rack's stereo processor/modulator chain and terminal `Out` strip.
- **Bus, Return & Master Racks (`RackRole::{Bus, Return, Master}`):** Own `0` voice zones. Routed child Racks (for `Bus`) or parallel sends (for `Return`) feed directly into the same rack-level stereo processor/modulator graph — allowing audio-rate or control-rate modulators (`Lfo`, `Env`) to drive stereo effects (`Filter`, `Drive`, `Delay`, `Reverb`, `Chorus`, `Eq`, `Compressor`, `Limiter`) on any bus or return with zero special cases — and terminate in `Out`.
- **4 Neutral Engine Templates (zero disk I/O):** `Init Synth`, `Blank Sampler`, `Blank Kit`, and `Blank Modular` live as bare structural defaults; all musical presets and drum kits live externally in `presets/` (loaded through `cadence-formats`).

### 2.1 Modular Voice & Signal Modules
Every module supports per-module `bypassed: bool` (click-free bypass crossfade), reads summed stereo `[f64; 2]` inputs on its typed `InPort`s, and writes stereo `[f64; 2]` to `OutPort::Out`:

| Module Family | Modules | Core Capabilities |
| :--- | :--- | :--- |
| **Voice Sources** | `Vco`, `Sampler`, `Noise` | PolyBLEP/PolyBLAMP 7-voice unison + 2× through-zero FM; stereo sampler, band-limited or raw (`AntiAlias`), with RIFF `smpl`/`inst`/`cue` metadata and `TrigIn`; White/Pink filtered noise. |
| **Modulators** | `Env`, `Lfo` | `Adsr`/`HoldDecay` with pre-delay and 1..=8 multi-bursts (native clap/flam contours) + Acid accent decay; free-Hz or tempo-synced 5-shape LFO. |
| **Modular Processors & Utility** | `Filter`, `Drive`, `LoFi`, `Resonator`, `Vca`, `Out` | 5-mode ZDF/Acid filter; 4× oversampled 3-mode Drive; bit/rate LoFi; 32-mode physical ModalResonator; 4-quadrant VCA / RingMod; mandatory terminal `Out` with a DC Block switch. |
| **Studio Stereo Processors (`StereoEffect`)** | `Eq`, `Filter` (rhythmic), `Compressor`, `Limiter`, `Drive`, `Chorus`, `Delay`, `Reverb` | Zero-alloc stereo rack-chain processors implementing one cohesive `StereoEffect` trait (`process_block`, `process_block_with_gr`, `reset`, `is_quiet`, `advance_silent_frames`) with click-free `BypassFader` and smooth parameter transitions. |

Sampler crop and loop controls are evaluated together when a note starts. Written bounds, native frame pins and normalized automation remain distinct in the compiled score. Resolve them against the decoded sample length before applying note locks. A cell with no override leaves the written marker intact. Passing through an unpinned bar must preserve both the original crop and its end-of-file sentinel.

A repeated live attack on the same pitch retargets matching mono zones without restarting their legato envelopes. Retire the previous layers when a velocity or key split excludes them. This transition uses the same bounded matching pass as the trigger.

#### Rack low-pass

At 20 kHz with zero resonance the output is exactly dry. Keep the two-pole response up to 18 kHz or at resonance of 0.16 and above. Within that upper band, move a pair of zeros toward the poles using smoothstep in both controls. This preserves low frequencies and avoids a cancellation notch when opening the filter. Slew the transition on large jumps and clear the integrators only at the dry endpoint. The rack graph uses the same transfer function.

Check gain and phase with a 16 kHz sine at 44.1, 48, 96 and 192 kHz. Across the tested 1 Hz cutoff and 0.0001 resonance increments near open, keep changes below 0.01 dB and 0.1°. Compare the plotted response to rendered tones within 0.001 dB. Exercise both directions, silence after reopening and a fresh attack after voice reuse.

#### Drive quality targets

Drive controls nonlinear coloration. Mix blends the original frame with the wet result. Output trims only the wet signal. Tone shapes the driven component and has a fully open setting. DC Block removes the offset the effect generates without high-passing the clean signal, and only when it is on. The insert and voice share these rules, including when CV moves the effective Drive through zero.

- **Regression testing.** At unity trim, zero Drive, zero Mix and bypass each preserve the corresponding dry input exactly after settling. Check asymmetric stereo impulses, silence and signals above unity. Drive adds no fixed latency. Compare continuous processing with skipped silence. Preserve timing, determinism and real-time safety.
- **Quality assessment.** Probe every mode at 44.1, 48, 96 and 192 kHz with a sine of peak amplitude 0.125. At 0.1% Drive fully wet and at 0.1% Mix with 35% Drive, keep gain within 0.1 dB and phase within 1° of dry from 20 Hz through 16 kHz at the probe frequencies. A separate equal-level dry branch must sum within 0.1 dB of unity. As either control tends to zero, the error must tend to zero too. Check intermediate settings for cancellation and sweep controls in both directions.
- **Character and integrity.** Keep Tape saturation, Hard Clip odd harmonics and Fold reversals distinct. Measure alias suppression against direct waveshaping with Tone open. On a 3.7 kHz sine at 48 kHz keep the ninth-order Tape alias below 15% and the eleventh-order Fold alias below 45% of the direct result. With DC Block on, keep the settled DC magnitude below 0.002 on the asymmetric sine test. With it off, keep the offset the curve produces. Listen for bass weight, clear attacks and high-frequency harshness on isolated and layered sounds. Recalibrate affected instruments before regenerating them.

The transfer splits into a direct term and a driven curve. A causal four-phase reconstruction filter processes the curve. Its phase is frequency-dependent. Check intermediate mixes up to 18 kHz against the quieter branch to catch cancellation deeper than 6 dB. Tone uses a single pole on the driven term. Its top octave opens continuously to unity at 18 kHz. DC Block’s offset estimate follows the audible weight of the driven term, with an 8 Hz corner at full strength. Mode changes start from the current blend, including interrupted fades.

### 2.2 Ports, Bipolar Cables & Deterministic DAG Compilation
- Every `PatchCable { id, from_module, to_module, to_port, amount }` carries a first-class automatable bipolar attenuverter depth typed to the target port (`In` audio, `PitchCv` semitones, `FmIn` linear FM, `PwCv` pulse width, `TrigIn` gate, `Cv` octaves/depth).
- **Kahn topological compilation with `z-1` feedback:** Both voice-zone graphs and rack-chain graphs compile off-RT into flat, zero-allocation topological programs. Cycles and self-loops never deadlock; back-edges flag `feedback: true`, read `prev_slots[from_slot]` with 1-sample delay, and stay bounded via `feedback_guard_f64`, which passes everything up to `+12 dBFS` unchanged and never returns more than `+18 dBFS`. It acts on the feedback cable alone.
- **Complete tail tracking:** Post-gate tail retirement tracks every stateful module/processor on an audio path to `Out` (`Filter`, `Drive`, `LoFi`, `Resonator`, `Out`, plus `StereoEffect::is_quiet`) so reverb/delay/modal/ZOH tails finish naturally before voices or channels sleep.

---

## 3. Rack Routing DAG, Chained PDC & Channel Sleeping

The audio router executes all active Racks inside fixed, bounded tables:

- **Acyclic routing topology:**
  - `Voice` Racks output to `Master` or any `Bus` Rack, and hold up to `4` parallel sends to `Return` Racks.
  - `Bus` Racks output to `Master` or any other `Bus` Rack (strictly acyclic DAG), and hold up to `4` parallel sends.
  - `Return` Racks output strictly to `Master` and hold no outgoing sends.
  - `Master` is the singular terminal sink with no outgoing sends or output target.
- **Causal topological order & off-RT swap:** On every publication swap, the router computes zero-allocation Kahn topological order across chained `Bus → Bus` hierarchies, builds dense active Rack/processor/duck index lists, swaps off-RT prepared `Box<ActiveEffect>` instances (`0` bytes for unused slots), and moves evicted processors into a pre-sized off-RT retirement queue dropped strictly on the control thread.
- **Silent & muted Rack sleeping:** Lazy bus activity flags and `StereoEffect::{is_quiet, advance_silent_frames}` allow silent and settled-muted Racks to skip DSP work while preserving pre-strip metering, natural tails, smoothers, and GR state.
- **Chained Plugin Delay Compensation (PDC):** Sums lookahead `Limiter` latency (`1.5 ms`) across every parallel branch and chained `Bus → Bus` hop, applying exact differential integer delay lines before summing into parent Buses or `Master`. Bypassed lookahead still contributes to the path latency.
- **Sidechain Ducking:** Up to `16` lane-triggered ducks (`10..=2000 ms` quadratic recovery `1 - depth * (1 - x)^2`) attenuate target Rack `Out` strips independently of fader trim and modulation (`gain * scale * duck`).

---

### Layer selection

Before starting a note, collect every audible zone whose key and velocity ranges match. Solo takes precedence over zone mute. Apply all selected choke groups to older voices before starting any layer of this note. Sequenced, held, one-shot and audition notes use the same selection. Rack mute still permits cue audition. An explicit zone audition bypasses zone mute and solo for that preview only. It addresses one zone by ID, never a sibling on the same note. Choose a valid velocity within the split and preserve it through excitation. Preview voices do not participate in the performance’s choke and mono groups. Jam, live MIDI, recording and score playback preserve the same attack velocity through layer selection and excitation. A Sample Browser file or Sample lens slice uses unity excitation with the requested sample level. A preset chooser can suggest a playable key and velocity when the song root falls outside the patch.

A single validated rack can match up to 32 layers. Each uses one voice in the shared pool and follows the usual voice-stealing policy under polyphony pressure. Releasing a held key restores the last eligible key separately in each monophonic zone.

### Offline render intervals

Listen, Bounce, song, take and stem renders emit exactly the requested musical interval. The mixer aligns parallel paths, then the renderer skips the initial device latency and drains the pending output with silent input. No further score events fire. A take that changes routing finishes the old path before the new one starts. A continuous musical delay keeps its place across that change.

An explicit take tail adds musical time. Draining lookahead adds no time to the file. Float samples and bar meters cover the compensated interval before conversion. A rendered file and a recording hold exactly the samples of their interval, with no fade added at either end, so a loop repeats without a dip and stems still add up to the mix at their last sample. A sound that is still ringing where the file stops is cut there.

### Audio files

Write every WAV through `cadence_core::wav`. It owns the sample formats, their limits and their rounding.

- **Working files.** Sample edits and bounces are 32-bit float. They keep every 16-bit and 24-bit level exactly along with peaks above full scale, so no chain of edits rounds or clips a recording. Audio recordings are 24-bit. A recording fixes its round-trip delay at punch-in and moves both ends by it. When the song starts and ends the recording, it lasts exactly as long as the song played, whatever the input's rate and block size.
- **Exports.** Songs, stems and takes are 16-bit, 24-bit or 32-bit float, as the musician chooses. Only the integer formats limit a sample to full scale.
- **Dither.** A 16-bit export adds triangular (TPDF) dither of one step either way unless the musician turns it off. Each file has a fixed seed of its own, so a render repeats byte for byte and the noise in a set of stems is independent.
- **Peaks.** Measure the mix before the format limits it. Report every file that went over and how far, because a stem can go over when the full mix doesn't. Warn before writing a format that would clip a Master that has gone over during playback.

## 4. 32-Bit Float Signal Chain, Pan Laws & `+6 dB` Headroom

### 4.1 Unclipped 32-Bit Float Headroom & Clipping Semantics
- **Sample import.** Preserve floating-point peaks above unity so a musician can recover the original waveform with gain reduction before nonlinear processing. Normalize integer PCM by its signed range. Silence individual non-finite values and reject finite magnitudes above +120 dBFS before waveform analysis or playback.
- **Nothing hidden in the path:** All voices, rack chains, buses, sends, returns, and Master processors run in uncolored 32-bit float. A filter, limiter, saturator or offset correction acts only where a musician can see its setting and turn it off. At its open setting it returns the input exactly. The feedback guard is the one exception, because a loop without it has no finite level.
- **Offsets are signal:** A wave that sits off center drives the next stage harder on one side and can hold a CV open. Cables, sums and strips carry it. `Out` and `Drive` each have a **DC Block** switch, off by default. On `Out` it is a first-order high-pass at `12 Hz`, which costs `1.3 dB` at 20 Hz. On `Drive` it takes the offset out of the driven part only, so the clean part passes untouched, and zero Drive or zero Mix still returns the input. A voice’s last fade comes after `Out`’s DC Block, so letting go leaves no offset to settle. Turn it on in a factory sound whose offset costs headroom or thumps.
- **Open means open:** Every clean low-pass passes the signal unchanged at the top of its own knob, at every sample rate. That is 20 kHz for the rack **Cutoff**, the `Filter` module and `Noise`, and 18 kHz for the `Filter` effect, for **Damping** on `Reverb` and for **Tone** on `Drive`, `Chorus` and `Delay`. The LoFi clock at the top of its range holds nothing. Approaching the open end, each control eases there without a jump, and however fast the control moves, a filter opens and closes no faster than a bypass fade. Resonance of 0.16 and above keeps a filter’s character all the way up, and the acid ladder has its own color at any cutoff. Delay filters its repeats inside the loop, so each pass through Tone darkens the next.
- **Strict final boundary clamping:** Samples clamp to `[-1.0, 1.0]` **only** at final DAC conversion and PCM WAV export.
- **`hot` vs. `clipped` metering:**
  - **`hot`** latches on any Rack `Out` strip (including Master) whenever `|sample| > 1.0` (`> 0 dBFS` informational float headroom).
  - **`clipped`** latches strictly when a non-finite (`NaN`/`±Inf`) sample occurs anywhere OR Master post-fader output exceeds `1.0` at the DAC/WAV boundary.
- **Rack solo.** Resolve source and return selection independently on score adoption. Soloed voices and buses retain their direct paths to Master. Include the inputs of selected buses and the downstream buses required to hear a selected source. Keep unrelated inputs out. A muted source or ancestor blocks that branch. With no source solo, all unmuted paths feed sends. Only unmuted soloed returns restrict return outputs. Suppress direct paths only when at least one such return and no source is soloed. Use the same direct-path decision for instrument audition. During lookahead, apply each selection to its own musical frames at the chain input, chain output and direct mix. Repeated changes within one delay window must reach the output in order.
- **Post-mute Cue / Preview bus:** Sample, preset, and voice audition audio sums onto a dedicated post-mute Cue bus so auditioning a muted or un-soloed Voice Rack always remains audible while still feeding its dry pre-strip scope and telemetry.
- **In-context comparison.** A [musical trial](lenses-and-interaction.md#trying-a-change-in-the-mix) reaches the existing mix through the affected event stream. Preserve other lanes on the same voice rack, routing, compensation, sidechains and effect tails. Publish the prepared change at a musical boundary. Keep transport and unaffected voices running through each switch.

#### Auditioning a factory instrument

Use the production graph at the declared rate and clock. Measure the floating-point signal before file conversion, including the Master after its fader. Keep encoded PCM measurements separate. A full-scale integer sample and a floating-point overload are distinct observations. Peak is the larger channel magnitude. Stereo RMS uses the energy of both channels over the complete frame count, including silence. Combine unequal passages by frame count and energy.

An isolated instrument audition at unity exposes the patch output. An ensemble audition uses the normal mixer defaults. Keep simultaneous attacks in the score so their sum reaches the mixer. Compare articulation, register, transient shape, energy, DC and tail behavior in context. An instrument-specific trim should leave room to layer sounds while preserving their characteristic dynamics. The render path applies no automatic normalization.

For the [factory kit](protocols.md#factory-kit-generation), a WAV captures one strike. Live synthesis can produce different noise and overlapping tails on subsequent triggers. Compare matched patterns for balance and dynamics, including velocity accents and hat choke behavior. Check repeatability separately within each rendering path.

### 4.2 Dual Pan Laws & `+6 dB` Console Fader Taper
1. **Mono constant-power pan (`pan_mono_equal_power`):** $[\cos\theta, \sin\theta]$ with $\theta = (p + 1)\pi/4$ (`-3.01 dB` center, `L² + R² = 1`). Used for unison copies and for every zone’s `Out`, so a sound keeps its loudness as it moves across. Stereo sources take the same `-3.01 dB` at the center. Otherwise a file would play louder saved as stereo than as mono.
2. **Unity-normalized equal-power stereo balance (`pan_stereo_balance`):** `[1.0, 1.0]` at center, bounded in `[0.0, 1.0]` (never boosts a full-scale stereo bus) with identical L/R ratio to constant-power pan. Used for stereo Rack `Out` strips and buses, which pass a finished mix. A send taps the strip after the fader and before this balance, so a Return can be placed on its own.
3. **`+6 dB` console power taper (`0.0..=2.0` linear):** $g(n) = 2.0 \cdot n^{\ln 2 / \ln(4/3)}$, mapping `0.0 → -inf dB`, `0.75 → 0.0 dB` exact unity detent, and `1.0 → +6.02 dB`.

---

### 4.3 Timing of Mixer controls

An authored Hold or Ramp drives each strip’s gain trim, multiplicative scale, balance and sends on the sample clock. Evaluate a Macro’s binding before the destination law. A written edge owns the first frame at or after its position. Preserve the full last interval of a continuing arrangement, then hold its limit. Tempo changes carry the fractional frame across the boundary.

Hand edits, fixed controls and generator offsets retain smoothing. Release a ride by fading from its last applied value to the moving curve. Silent and muted racks advance the same controls. Align gain and scale with the chain output, pan with the routed audio, and each send with its own return tap. Retain the decisions for delayed frames through the end of an export.

This contract concerns Mixer strips. Inserts, voice controls and intentional portamento have their own response. See [automation timing targets](../verification.md#automation-timing-targets).

## 5. Real-Time Execution & Safety Contract (`cadence-engine`)

| Invariant | Contract & Enforcement |
| :--- | :--- |
| **Zero RT heap allocations & drops** | Verified under `CheckedAllocator` across voice rendering, Rack routing, and hot-swap adoption. Publications swap pre-allocated `Box`es atomically; evicted processors push into pre-sized retirement queues dropped strictly off-RT. |
| **Zero RT locks, channels, or panics** | Zero `Mutex`, `RwLock`, `mpsc::channel`, `.unwrap()`, `.expect()`, or `panic!` on audio-thread paths — **including CPAL output/input stream error callbacks** (error callbacks store atomic status/error codes immediately with zero heap allocation or mutex locking). |
| **Event-split 64-frame sub-blocks** | Zero-latency partitioning across control ticks, step downbeats, and fractional sub-step event timestamps (`AUDIO_SUB_BLOCK_FRAMES = 64`); bit-exact parity across arbitrary callback sizes (`1..512`). |
| **Explicit `VoiceOrigin` lifecycle** | Every voice carries `VoiceOrigin::{Sequencer, LiveHeld, LiveOneShot, Audition, Preview}` governing transport stop, choke groups (`3.5 ms` fade), voice stealing (`2 ms` fade), and fast-release fade-outs while preserving FX tails. Ending a voice’s sources never cuts what they feed: an envelope that shapes the note closes with its own release (`10 ms` for a one-shot envelope, which has none), and a source that no envelope stands in front of fades over `10 ms` where it is generated. A source its envelope never fully closes fades the same way once the envelope has finished. When the song leaves the place it is playing, every voice it started that reads a recording ends this way, with any other source in the same voice. It leaves on a pause, at the end of a song that stops, at a song or section loop, on a jump that waited for its boundary, and on any cue to another step. A loop or a jump spares every voice whose recordings are over within the passage it ends, counted from the start of its note. A hit on the last step then sounds as it would written out, and a longer recording can’t pile up or play over what follows. That passage is one pass of a loop. For a jump it is the loop or section being left, or the whole song outside both. The count follows the crop, speed, note length and envelope, and leaves out releases and tails. The engine finds loops, jumps and cues by comparing each song step with the one before, so nothing that moves the song has to report it. The score marks the steps where a loop starts over or a jump lands with the length of the passage that ended. `Performance::enqueue` gives a jump that length when it is queued, and a take saves it, so a take renders the way it was heard. A song that continues past its end hasn’t left. Synth notes keep their written length, and held keys and auditions are untouched. A choke, a mute, a stolen voice or a forced release fades the whole voice where it leaves the zone, with anything still ringing inside it. A voice lasts as long as it sounds. Only a module with an audio path to `Out` keeps it alive, so an LFO or a filter feeding a CV input never does. Nothing counts down on it, so a rack that feeds itself rings on after its note until it falls silent, is faded, or gives its place to a new note. `TransportIntent::FadeSources` ends every voice’s sources, whatever its origin. It leaves playback and position alone, and the app pairs it with a pause. Sent while paused, it carries `or_rings`, and once no source is left to end it fades what still rings inside the racks over `300 ms`. Mixer effects ring on either way. |
| **Cache-line-isolated lock-free `Shared`** | Hot control, Output-RT, Input-RT, and SPSC ring cursors live on isolated 128-byte cache lines (`Acquire`/`Release` ordering) producing self-describing `AudioSnapshot`s (`has_visual_activity()`, echoed `audition_generation`). |
| **Debug stack safety** | All large runtime structures (voice pool `256` voices, Rack router, scratch buffers, delay lines, active effects, SPSC tap/capture rings) are heap-boxed, verified by `cargo test -p cadence-engine --lib`. |
| **Lock-free capture, monitoring & live tap** | CPAL input and live speaker tap (`cadence ctl listen --live`) stream through bounded lock-free SPSC rings; off-RT threads perform resampling (`dsp::resample_stereo`) and atomic 24-bit/16-bit WAV writes. |
| **Per-step tempo map & deterministic offline parity** | Real-time playback, bounce resampling, live tap, parallel offline stem export, and `.take.jsonl` replay execute through one shared engine + per-step BPM clock. |
| **Single `ParamSpec` sanitization** | Preview/audition builders and voice parameter updates derive bounds and safe defaults strictly from `cadence-core` `ParamSpec` / `dsp::math` helpers (never ad-hoc `.clamp` calls that leak `NaN` or drift from domain bounds). |

## 6. Recorded audio in the Score

A recorded performance can be edited on the song ruler or played as a sampler voice. Keep both uses linked to their source media. A timed region defines a source frame interval and its position on the Score. Trimming, slip edits, gain, fades, crossfades and selection among takes leave the source recordings intact. A composite passage identifies which source covers each interval. Undo can recover the previous choices without rewriting audio.

Show the same frame-to-song mapping in the waveform, playback and export. Distinguish a recording that keeps its elapsed duration from a beat-aligned passage that follows tempo changes. The host prepares media off the audio thread. The engine consumes bounded buffers, reports unavailable data and uses the normal compensated mix path. Verify seek, loop wrap, tempo changes and stem export at edit boundaries with synthetic transients.
