# Pure DSP Library, Compiled Backend IR, Studio Effects & Real-Time Audio Engine

This specification defines Cadence's shared pure DSP core (`crates/core/src/dsp/`), the compiled backend IR (`crates/core/src/{rack, mixer}`) lowered from the authoring graph (`crates/core/src/graph/`), 1:1 open-graph voice lowering across 128 native audio channels and cross-instrument choking, non-destructive startup PCM sample hydration, all 8 native studio effects, nested bus routing with bounded single-path Plugin Delay Compensation (PDC), continuous real-time mixer metering on stop with latched clip clearing, the 3-tier `UpdatePolicy` dispatch pipeline, unified `AuditionSession` and post-mute Cue/Preview bus routing, and the lock-free real-time execution contract (`crates/engine/src/`).

> **Related specifications:** [Unified Graph Model](graph-model.md) · [Workspace & Interaction](workspace-and-interaction.md) · [Slug GPU Renderer](slug-gpu-renderer.md) · [Protocols & Persistence](protocols.md) · [Verification](../verification.md)

---

## 1. `cadence-core::dsp` — Single Mathematical Source of Truth

All synthesis, filtering, waveshaping, bit-crushing/decimation, dynamics, spatial DSP, pan laws, fader tapers, and decibel math live in one pure, zero-allocation, zero-I/O library: `crates/core/src/dsp/`. Both `cadence-engine` (real-time and offline audio) and `cadence-app::view` (interactive Option A Lens plots, `Filter` real modulation sweep corridors via `resolve_effective_param`, and formatted readouts) call the exact same functions, eliminating DSP-vs-UI drift and duplicate math by construction.

| Module | Real-Time Processors | Shared Analytical / UI & Math SPOTs |
| --- | --- | --- |
| `math.rs` | `Smoother` (1-pole exponential `f64`), `PeakHold` (sanitized decay/floor) | `db_to_lin`/`db_to_lin_f64` (upper-bounded), `lin_to_db`/`lin_to_db_f64` (`DB_FLOOR_F32 = -120.0`, `LIN_FLOOR_F32 = 1e-6`), `log_to_norm`, `norm_to_log`, `midi_to_hz`, `sanitize_sample`/`f64`/`frame`, `flush_denormal_f32`/`f64` (`1e-24`), `sanitize_sample_rate` (`1_000..=384_000 Hz`), `one_pole_coeff_ms`/`decay_ms`, `glide_coeff_ms` |
| `gain.rs` | `apply_strip_gain`, `apply_fader_gain`, `apply_pan_balance` | `pan_mono_equal_power`/`f64`, `pan_stereo_balance`/`f64`, `norm_to_channel_gain`, `channel_gain_to_norm`, `nudge_channel_gain_db`, `format_db_value`, `format_gain_db` |
| `noise.rs` | `NoiseGen` (deterministic xorshift + Weyl seeding), `PinkFilter` (sample-rate-invariant Paul Kellet pink filter) | `GOLDEN_RATIO_32`, `SECONDARY_WEYL_SALT_32` |
| `osc.rs` | `oscillator_sample`, `step_vco_bank`, `step_vco_bank_fm_2x` (with sanitized sample rate) | `poly_blep`, `poly_blamp`, `phase_wrap`, `ideal_waveform`/`f64`, `unison_offsets`, `unison_detune_ratio`, `unison_gain_comp`, `fm_depth_from_amount`, `MAX_UNISON = 7` |
| `env.rs` | `AdsrState`, `HoldDecayEnv`, `ModularEnv` (`EnvMode::{Adsr, HoldDecay}`, pre-delay + multi-burst), `RhythmicEnv` | `eval_adsr_curve`, `eval_modular_env_curve` |
| `biquad.rs` | `StereoBiquad` (clamped RBJ `gain_db` + finite-snapped state; never latches `NaN`), `Eq`, `TptOnePoleLpf`, `TptOnePoleHpf`, `DcBlocker` | `BiquadCoeffs::{highpass, low_shelf, peaking, high_shelf}`, `BiquadCoeffs::magnitude_db`, `eq_response_db` |
| `filter.rs` | `Svf`, `AcidLadder`, `RhythmicFilter` | `svf_transfer`, `acid_ladder_transfer`, `one_pole_lpf_transfer`, `filter_transfer`, `filter_magnitude`, `filter_magnitude_db`, `filter_mix_magnitude_db`, `acid_accent_amount`, `acid_filter_decay_ms`, `filter_velocity_mod` |
| `saturate.rs` | `Drive` (`Tape`/`HardClip`/`Fold`, 2× elliptic polyphase allpass `Halfband2x` OS + `Halfband2xDryAlign`) | `soft_clip_drive`/`f64`, `drive_shape_mode`/`f64`, `drive_shape_mode_asym`/`f64`, `asymmetric_drive_shape`/`f64`, `shape_drive_oversampled_2x`, `drive_transfer_sample`, `soft_knee_guard_f64`, `voice_guard_f64` (`VOICE_GUARD_KNEE = 4.0`, `VOICE_GUARD_CEILING = 8.0`) |
| `lofi.rs` | `LoFiProcessor` (stereo bit-depth quantizer + phase-accumulating clock decimator) | `lofi_quantize`/`f64`, `lofi_transfer_sample` (`LOFI_MIN_BITS = 2.0`, `LOFI_MAX_BITS = 24.0`, `LOFI_BYPASS_BITS = 23.95`, `LOFI_MIN_RATE_HZ = 500.0`, `LOFI_MAX_RATE_HZ = 48_000.0`) |
| `resonator.rs` | `ModalResonator` (sample-rate-invariant stereo 32-mode complex damped phasor bank: `String`/`Bar`/`Membrane`/`Plate`) | `resonator_mode_descriptors` (`RESONATOR_MODES = 32`, `RESONATOR_MIN_HZ = 20.0`, `RESONATOR_MAX_HZ = 12_000.0`, `RESONATOR_MIN_DECAY_MS = 15.0`, `RESONATOR_MAX_DECAY_MS = 8_000.0`) |
| `sampler_voice.rs` | `SamplerCursor`, `SamplerRegion` (4-point Catmull-Rom Hermite stereo cursor with click-free `Forward`/`PingPong` crossfaded loops) | `sample_hermite_stereo_f64` |
| `dynamics.rs` | `Compressor`, `Limiter` (lookahead) | `soft_knee_gr_db`/`f64`, `limiter_lookahead_frames`, `COMPRESSOR_KNEE_DB = 6.0`, `LIMITER_KNEE_DB = 2.0`, `LIMITER_LOOKAHEAD_SEC = 0.0015` |
| `chorus.rs` | `Chorus`, `QuadratureLfo` | `eval_quadrature` |
| `delay.rs` | `Delay`, `DelayLine` (int/linear/cubic) | O(1) validity reset (`DelayLine::reset`), cubic single-channel & stereo Hermite taps |
| `reverb.rs` | `Reverb` (8×8 Hadamard FDN + 4 diffusers) | `reverb_rt60_envelope`, `reverb_hf_rt60_envelope` |
| `resample.rs` | `resample_stereo` | Off-RT Catmull-Rom stereo sample-rate conversion for audio input capture and live listen |
| `slice.rs` | `LivePeakRecorder` | `detect_transient_slices`, `detect_grid_slices`, `slice_regions`, `snap_to_zero_crossing`, `trim_sample_buffers`, `fade_sample_buffers`, `normalize_sample_buffers`, `reverse_sample_buffers`, `compute_waveform_peaks_window` |

---

## 2. Compiled Backend IR (`crates/core/src/{rack, mixer}`) & Graph Lowering (`cadence-core::eval`)

### 2.1 Strict Backend IR Boundary

`crates/core/src/graph/` is the **sole authoring domain and parameter metadata SPOT** (`ProjectGraph`, `ParamTarget`, `ParamSpec`, `UpdatePolicy`). Both **`crates/core/src/rack/`** and **`crates/core/src/mixer/`** serve strictly as **compiled backend intermediate representation (IR)** produced by `crates/core/src/eval/` and consumed by `crates/engine/`:

- `rack` (`RackPatch`, `RackZone`, `CompiledZoneGraph`, `CompiledOp`, `CompiledCable`) represents flattened, zero-allocation per-voice execution graphs lowered from `GroupScope::Poly` groups, `NodeBody::Split` pad/zone chains, and standalone synthesis chains.
- `mixer` (`Mixer`, `MixerChannel`, `BusSend`, `DuckRule`, `EffectDevice`) represents the flattened, bounded bus/insert/send/PDC execution topology lowered from `NodeBody::Bus`, studio processor nodes, and attenuated `Audio` `SmartWire`s.
- All compilation, offline render, stem export, and recovery paths thread an explicit **`CompileContext<'a>`** (carrying resolved filter groove banks and sample library metadata) with **zero global mutable state**.

### 2.2 Clean 1:1 Open-Graph Voice Lowering & Cross-Instrument Choke

`cadence-engine` provides high-capacity native real-time tables — **`MAX_AUDIO_CHANNELS = 128`**, **`MAX_INSTRUMENTS = 128`**, **`MAX_GROUPS = 16`**, **`MAX_RETURNS = 8`** (`MAX_MIXER_CHANNELS = 152`), **`MAX_EFFECT_DEVICES = 256`**, and **`VOICES = 256`** — enabling direct **1:1 open-graph lowering** in `cadence-core::eval`:

1. **Direct 1:1 Voice Lowering:** Every independent `GroupScope::Poly` synth, `NodeBody::Split` pad/zone sub-chain, or standalone synthesis chain lowers **1:1** onto its own native 1-zone `ScoreInstrument` and dedicated `Audio` channel feeding its downstream `Bus` naturally. Every pad automatically owns an isolated dry oscilloscope, per-channel metering, independent solo/mute, and unrestricted downstream FX or sidechain routing.
2. **Cross-Instrument Choke Scoped by `(choke_scope_id, choke_group)`:** `VoicePool` keys active choke groups by **`(choke_scope_id, choke_group)`** (`choke_scope_id` derived from the originating `Split` `NodeId`, `choke_group` in `1..=MAX_CHOKE_GROUPS = 8`) alongside explicit **`InPort::Choke`** (`PortMask::ChokeOnly`) triggers. Mutually exclusive pads (such as closed hi-hat `CH` choking open hi-hat `OH` on choke group `1`) choke cleanly with a `3.5 ms` fade across arbitrary channels, buses, and FX chains.

### 2.3 Voice Modules, Bipolar Attenuverters & `CompiledZoneGraph`

Every lowered voice zone contains `1..=MAX_MODULES_PER_ZONE` (`24`) modules terminating in `Out` and `0..=MAX_CABLES_PER_ZONE` (`64`) cables. All 11 synthesis/modulation/processing module kinds read summed stereo `[f64; 2]` signals and write stereo `[f64; 2]`:

| # | Module | Accepted `InPort`s | DSP Implementation (`cadence-core::dsp`) |
| --- | --- | --- | --- |
| 1 | **`Vco`** | `PitchCv`, `FmIn`, `PwCv` | Bandlimited PolyBLEP/PolyBLAMP (`Sine`, `Triangle`, `Saw`, `Pulse` with DC comp), `1..=7` unison (`unison_gain_comp = 1/sqrt(N)`), 2× oversampled signed-`dt` through-zero linear FM via `FmIn` |
| 2 | **`Sampler`** | `PitchCv`, `TrigIn`, `Choke` | Stereo 4-point Catmull-Rom Hermite playback (`SamplerCursor`, `sample_hermite_stereo_f64`), click-free `Forward`/`PingPong` crossfaded loops, audio-rate `PitchCv`, external `TrigIn` retriggering, and explicit `Choke` voice cutoff |
| 3 | **`Noise`** | *(none)* | `White`/`Pink` (Paul Kellet 7-pole), TPT `highpass_hz` + `lowpass_hz` |
| 4 | **`Env`** | `TrigIn`, `Choke` | `ModularEnv` (`Adsr`/`HoldDecay`), pre-delay, `1..=8` multi-bursts, Acid accent decay snap, `3.5 ms` choke fade (`Choke`), and **`stopped: bool` latch** on force-release/choke preventing LFO-triggered envelopes from retriggering after stop/choke |
| 5 | **`Lfo`** | *(none)* | `Sine`/`Triangle`/`Saw`/`Square`/`SampleHold`, free `0.01..40 Hz` or tempo-synced across 12 `LFO_DIVISIONS` (`1/64..4/1`), retrigger, unipolar/bipolar |
| 6 | **`Filter`** | `In`, `Cv` | 2-pole ZDF `Svf` (`LP`/`BP`/`HP`), 1-pole `TptOnePoleLpf` (`LowPass6`), 4-pole nonlinear ZDF `AcidLadder` (`AcidLowPass`, `ACID_LADDER_K_SCALE = 3.85`, `ACID_BASS_COMP_SCALE = 0.55`, accent above `0.85`), audio-rate octave `Cv` |
| 7 | **`Drive`** | `In`, `Cv` | `Tape`/`HardClip`/`Fold` via `drive_shape_mode_asym_f64` with 2× elliptic polyphase allpass halfband OS (`Halfband2x` + `Halfband2xDryAlign`), `tone_lpf`, `DcBlocker`, audio-rate `Cv` |
| 8 | **`LoFi`** | `In` | Mid-tread odd-symmetric bit quantizer (`2..24` bits, bypassed `>= 23.95`) + phase-accumulating clock decimator (`500..48k Hz`) |
| 9 | **`Resonator`** | `In`, `PitchCv`, `Cv`, `Choke` | Heap-hosted stereo 32-mode `ModalResonator` (`String`/`Bar`/`Membrane`/`Plate`, up to `MAX_RESONATORS_PER_ZONE = 4` per voice), exact `-60 dB` RT60, phase-continuous `PitchCv`, and explicit `Choke` damping |
| 10 | **`Vca`** | `In`, `Cv` | `in * gain * (bias + cv_sum)` when `Cv` is patched (envelope VCA or 4-quadrant ring modulator); `in * gain` when unpatched |
| 11 | **`Out`** | `In`, `Cv` | Terminal zone sink (`gain_db`, `pan`, M/S `spread`, `DcBlocker`, and `voice_guard_f64` transparent inside `[-4.0, 4.0]` / `+12.04 dBFS` and smoothly bounded inside `(-8.0, 8.0)`) |

**Deterministic DAG Compilation & Feedback Safety:**
- `compile_zone_graph` computes Kahn topological order on the control thread with deterministic `(column, module_id)` tie-breaking.
- Cycles and self-loops never deadlock: any back-edge with `from_slot >= to_slot` is marked `feedback: true` and reads `prev_slots[from_slot]` guarded via `voice_guard_f64`.
- Continuous and cross-port modules outside `Poly` groups / voice chains execute as persistent stereo instances in Kahn topological order, honoring independent `PitchCv` vs. `TrigIn` vs. `Choke` port dispatches without clobbering sibling port state.

**Universal Bounded Sample Decoding, RIFF Metadata & Non-Destructive Startup Hydration (`crates/core/src/sampler.rs`):**
- Decodes PCM/Float WAV, Ogg-in-RIFF WAV, FLAC, Ogg Vorbis, MP3, AIFF, and WavPack `.wv` bounded by `MAX_SAMPLE_FILE_BYTES = 128 MiB`, `MAX_DECODED_SAMPLES = 33_554_432`, `MAX_CACHE_BYTES = 256 MiB`, `MAX_LIBRARY_ENTRIES = 25_000`, `MAX_LIBRARY_SCAN_ITEMS = 100_000`, `MAX_SAMPLE_SLICES = 64`, with precomputed `PEAK_BINS = 512`.
- RIFF `smpl`, `inst`, `cue `, and `LIST(adtl)` chunks populate `SampleMetadata` accurately (including signed negative `fine_cents` via 1-semitone borrow + `2^32` fraction scaling and preserving absent `root_midi` when `!has_root`).
- Collision-free `SampleBank` keying packs `(1 << 63) | ((inst_id & 0x7FFF_FFFF) << 32) | (zone_id << 16) | module_id`.
- **Non-Destructive Startup PCM Hydration (`hydrate_loaded_samples`):** When opening a saved project or `.cadpkg` bundle, PCM buffers for referenced `NodeBody::Sampler` nodes hydrate directly into `doc.samples` without dispatching `Action::LoadSample` or `apply_sample_defaults`. All saved `SamplerModule` fields (`sample_start`, `sample_end`, `loop_mode`, `loop_start`, `loop_end`, `loop_xfade_ms`, `one_shot`, `root_midi`, `fine_cents`, and `slices`) remain completely intact (clamping strictly out-of-range frame boundaries only when an underlying file on disk has shortened), leaving `document.dirty() == false`, `revision` unchanged, and the Undo stack empty.

---

## 3. Three-Tier `UpdatePolicy` Execution Pipeline

Every parameter mutation dispatches through the exact execution tier determined by its `ParamSpec.policy` (`cadence-core::graph::params::UpdatePolicy`):

| Tier | Policy (`UpdatePolicy`) | Execution Path | Target Latency |
| --- | --- | --- | --- |
| **Tier 0** | `Continuous` (bus gain/pan/width, cutoff, resonance, drive, FX mix/params, macros, wire amount) | Lock-free RT parameter push (`AudioRuntime::set_live_param` / mixer channel & FX SPSC push) + lightweight in-place `ScoreWindow` patch. **Zero score recompile, zero heap allocation, zero disk scan.** | **`< 0.1 ms`** |
| **Tier 1** | `OnTrigger` (note/pattern/curve/voice-trigger parameters) | In-place `eval::patch_execution_plan_param` reusing compiled `events` and unmodified lanes; skips full graph DFS validation and `SampleBank` rebuild. | **`< 1 ms`** |
| **Tier 2** | `Structural` (add/remove/rewire node, change group/split topology, discrete mode switch, sample load/record/process, project load) | Full `compile_execution_plan_with_live` with explicit `CompileContext`. Re-scans/rebuilds `SampleBank` **strictly when `samples_changed == true`**, backed by a persistent cached `SampleLibrary` in `EngineRuntimeState`. | One-shot on topology edit |

---

## 4. All 8 Native Zero-Alloc Studio Effects

Each bus (`Audio`, `Group`, `Return`, `Master`) hosts up to `MAX_INSERTS = 4` inserts, up to `MAX_EFFECT_DEVICES = 256` total across the mixer. Every effect implements `StereoEffect` (`process`, `process_block`, `process_block_with_gr`, `reset`, `is_quiet`, `advance_silent_frames`) with smoothed parameters, NaN/denormal sanitization, click-free `BypassFader`, and identical smoother/clock advancement across silent-channel sleeping and settled bypass-idle. `run_inserts_block` returns `any_non_finite: bool` unconditionally (including on muted insert chains) so non-finite signals always latch the `clipped` safety invariant.

| # | `EffectKind` | Parameters & Native Ranges | DSP Implementation (`cadence-core::dsp`) |
| --- | --- | --- | --- |
| 1 | **`Eq`** | `hpf` `20..600 Hz` (log), `low` `-12..+12 dB`, `mid` `-12..+12 dB`, `mid_hz` `160..6000 Hz` (log), `mid_q` `0.3..8.0` (log), `high` `-12..+12 dB` | 4 cascaded TDF-II `StereoBiquad`s (RBJ 12 dB/oct HPF, Butterworth shelves `S=1`, peaking mid) with `4 ms` coefficient smoothing and exact `eq_response_db` shared with UI |
| 2 | **`Filter`** | `mode` (`LP`/`BP`/`HP`/`Acid LP`/`LP 6dB`), `cutoff` `20..18k Hz` (log), `resonance` `0..0.95`, `drive` `0..1`, `env_pattern` `0..127`, `env_node_id: Option<NodeId>`, `env_amount` `-4..+4 oct`, `env_decay` `15..1500 ms` (log), `mix` `0..1` | Stereo ZDF `Svf` + 4-pole `AcidLadder` + 1-pole `TptOnePoleLpf` (`RhythmicFilter`), pre-drive `soft_clip_drive_f64`, `DcBlocker`, `filter_mix_magnitude_db`, plus `RhythmicEnv` driven by optional groove banks supplied via `CompileContext` (falling back to `neutral()`) or any compiled graph event/curve node |
| 3 | **`Compressor`** | `threshold` `-48..0 dB`, `ratio` `1..20` (log), `attack` `0.5..100 ms` (log), `release` `10..1000 ms` (log), `makeup` `-6..+24 dB`, `mix` `0..1` | Stereo-linked feed-forward soft-knee (`COMPRESSOR_KNEE_DB = 6.0 dB`, `soft_knee_gr_db_f64`) smoothing `gr_db` after the gain computer; exposes live `gain_reduction_db` & `gr_hold_db` |
| 4 | **`Limiter`** | `ceiling` `-18.0..-0.1 dB`, `input_drive` `0..24 dB`, `release` `10..1000 ms` (log), `mix` `0..1` | Stereo-linked lookahead brickwall (`LIMITER_LOOKAHEAD_SEC = 1.5 ms` = `72` frames @ 48 kHz, `LIMITER_KNEE_DB = 2.0 dB`), O(1) sliding-window peak deque, continuous lookahead advance across bypass for glitch-free PDC |
| 5 | **`Drive`** | `drive_mode` (`Tape`/`HardClip`/`Fold`), `drive` `0..1`, `asymmetry` `-1..+1`, `tone` `600..18k Hz` (log), `output` `-12..+6 dB`, `mix` `0..1` | Shared `drive_shape_mode_asym_f64` with 9th-order elliptic polyphase allpass halfband 2× oversampling (`Halfband2x` + `Halfband2xDryAlign`) across all three modes, `3 ms` mode crossfade, `DcBlocker`, `tone_lpf` |
| 6 | **`Chorus`** | `rate` `0.05..6.0 Hz` (log), `depth` `0..1`, `width` `0..1`, `mix` `0..1` | Dual-voice stereo BBD-style `QuadratureLfo` (`0°..90°`), cubic Hermite `64 ms` `DelayLine`, `8.5 kHz` `TptOnePoleLpf` warmth |
| 7 | **`Delay`** | `delay_mode` (`PingPong`/`Stereo`), `time` `0.5..32.0` steps (capped at `MAX_DELAY_SECONDS = 12.0 s`), `feedback` `0..0.88`, `mix` `0..1` | Cubic Hermite `DelayLine`, `30 ms` raised-cosine time crossfade (zero Doppler chirp), `8.5 kHz` feedback damping, `5 ms` BIBO-stable `ping_pong_blend`, O(1) ring validity reset on tail drain |
| 8 | **`Reverb`** | `size` `0..1`, `decay` `0.2..12.0 s`, `damping` `500..18k Hz` (log), `predelay` `0..120 ms`, `width` `0..1`, `mix` `0..1` | Stereo 8×8 Hadamard FDN + 4 Schroeder allpass diffusers (`ALLPASS_GAIN = 0.6`), pairwise-coprime prime delay lengths scaled to active SR, exact `-60 dB` RT60 envelopes |

---

## 5. Mixer Topology, Nested `Group -> Group` DAG & Chained PDC

`MixerEngine` (`crates/engine/src/mix_engine.rs`) routes audio strictly inside fixed, bounded tables:

- **Channel limits:** `MAX_AUDIO_CHANNELS = 128`, `MAX_GROUPS = 16`, `MAX_RETURNS = 8` (`MAX_MIXER_CHANNELS = 152`), `MAX_SENDS = 4` per Audio/Group channel, `MAX_DUCKS = 16` (`recovery_ms: 10.0..=2000.0 ms`, quadratic recovery `1 - depth * (1 - x)^2`), `MAX_MIXER_AUTOMATIONS = 256`.
- **DAG routing rules (`Mixer::validate`):**
  - `Audio` outputs to `Master` or any `Group`.
  - `Group` outputs to `Master` or any other `Group`, rejecting self-loops and multi-hop cycles.
  - `Return` outputs strictly to `Master` and holds no outgoing sends.
- **Causal execution, zero-stack swap & sleeping:** On `adopt_prepared()`, `MixerEngine` preserves prior channel descriptors in heap-boxed `prev_channels` via `copy_from_slice` (zero large RT stack copies), computes zero-allocation Kahn topological order (`group_order`), tracks active instrument sets via `InstMask([u64; MAX_INSTRUMENTS.div_ceil(64)])`, builds dense active lists, and moves evicted `Box<ActiveEffect>`s to an off-RT retirement sink. Silent and settled-muted channels sleep cleanly while preserving metering, tails, smoothers, and GR averages.
- **Bounded single-path PDC:** Sums `Limiter::latency_frames()` across Audio, Group, Return, and chained `Group -> Group` hops, applying exact differential integer `DelayLine` reads (`pdc_delay`) before summing into parent Groups or `Master`. Each PDC delay line allocates strictly for maximum single-path limiter depth (`pdc_cap = limiter_lookahead_frames(sr) * (MAX_INSERTS * 4)`), avoiding quadratic growth with `MAX_EFFECT_DEVICES`. When no non-Master Limiter is active, every `pdc_delay == 0`.

---

## 6. 32-Bit Float Signal Chain, Honest Continuous Stop Metering, Pan Laws & Unified Audition

### 6.1 32-Bit Float Headroom, Continuous Stop Metering & Latched Clip Clearing

- **Zero hidden Master soft-clipping:** All internal voices, buses, sends, returns, and Master inserts operate in unclipped 32-bit float.
- **Strict final boundary clamping:** Clamping to `[-1.0, 1.0]` happens exclusively at the hardware DAC conversion boundary (`crates/engine/src/audio/runtime.rs`) and the 16-bit PCM WAV export boundary (`crates/engine/src/audio/render.rs`, with a `5 ms` linear tail fade-out).
- **Honest Continuous Real-Time Metering While Stopped:**
  - The UI never synthesizes or fakes meter decay. When transport stops, the real-time audio callback keeps processing `MixerEngine` blocks and ballistic `PeakHold` / `MeterState` followers continuously across Master, Group, Return, and Audio channels.
  - Active voice releases, `Reverb` FDN tails, `Delay` feedback echoes, `Resonator` modal decays, and live Jam/MIDI/Audition signals drain and meter truthfully down to `-inf dBFS` (`LIN_FLOOR_F32 = 1e-6`), and scope buffers settle smoothly to zero as real signal energy decays.
- **`hot` vs. Latched `clipped` (`MeterState::observe`) & `Action::ClearClips`:**
  - **`hot`** latches on any channel (including Master) whenever `|input| > 1.0` or `|output| > 1.0` (informational float headroom).
  - **`clipped`** latches strictly when a non-finite (`NaN`/`±Inf`) sample occurs anywhere (including muted insert chains) OR Master post-insert post-fader output exceeds `1.0`.
  - **`CLIP` Persistence & Explicit Reset:** Stopping playback never wipes a latched `clipped` flag. `clipped` (and latched peak-hold indicators) stay asserted until explicitly cleared via **`Action::ClearClips`** (triggered by double-Stop, `C`, clicking the `!CLIP` chrome badge, or `--ctl`/`mcp` action dispatch), which invokes `MixerEngine::clear_clips()` atomically on the audio engine.

### 6.2 Dual Pan Laws & `+6 dB` Console Fader SPOT (`crates/core/src/dsp/gain.rs`)

1. **Mono constant-power pan (`pan_mono_equal_power`):** $\theta = (p + 1)\frac{\pi}{4}$, $[L, R] = [\cos\theta, \sin\theta]$, $L^2 + R^2 = 1.0$ (`-3.01 dB` at center). Used for mono voice sources (`Vco` unison, mono zone/`Out`).
2. **Unity-normalized equal-power stereo balance (`pan_stereo_balance`):** `[1.0, 1.0]` at center; $[\tan((1 - p)\pi/4), 1.0]$ for $p > 0$ and $[1.0, \tan((1 + p)\pi/4)]$ for $p < 0$. Bounded in `[0.0, 1.0]` for stereo Rack/bus strips.
3. **`+6 dB` Console Power Taper (`norm_to_channel_gain`):** $g(n) = 2.0 \cdot n^{p}$ with $p = \frac{\ln 2}{\ln(4/3)} \approx 2.4094208$, mapping `0.0 -> -inf dB`, `0.75 -> 0.0 dB` (exact unity detent), and `1.0 -> +6.02 dB` (`MAX_CHANNEL_GAIN = 2.0`).

### 6.3 Unified `AuditionSession`, Voice Origins & Dedicated Post-Mute Cue/Preview Bus

- **Single Command & Controller:** All preview flows — node/subgraph audition, sample browser audition, and audio device test tone — flow through one last-write-wins **`AuditionCommand`** enum and one **`AuditionSession`** controller.
- **Race-Free Generation Tracking:** Every audition transition increments a monotonic **`audition_generation: AtomicU64`** echoed onto `AudioSnapshot`, eliminating frame-0 observation races. `AudioSnapshot::has_visual_activity(&self) -> bool` reports live audio/audition activity to wake visualizers and wire pulses cleanly.
- **Explicit Voice Origins:** Every active voice carries one of five typed origins:
  ```rust
  pub enum VoiceOrigin {
      Sequencer,    // Timeline-scheduled song playback
      LiveHeld,     // Sustained Jam HUD or hardware MIDI note
      LiveOneShot,  // Non-sustained live trigger (dedicated tag = 7, distinct from Audition)
      Audition,     // Node, pad, or subgraph audition (tag = 1, attack-aware gating)
      Preview,      // Browser sample preview or device test tone
  }
  ```
- **Dedicated Post-Mute Cue/Preview Bus:**
  - `VoiceOrigin::Preview` always sums post-Master-mute and post-Master-strip onto the dedicated **Cue/Preview bus**.
  - `VoiceOrigin::Audition` routes through the main mix when the target instrument/bus is audible, and automatically taps onto the post-mute **Cue/Preview bus** whenever `!mixer.is_instrument_audible(track_idx)` — guaranteeing that muting Master or a channel never silences node/pad audition while still feeding dry per-voice oscilloscopes.
  - On explicit hard reset (`silence_in_place()`), `waveform` and `track_waveform` scope rings zero cleanly so reset states never leave stale scope traces.

---

## 7. Real-Time Safety Invariants & Lock-Free Execution (`crates/engine/src/audio/`)

| Invariant | Enforcement Mechanism | Exact Constants / Structures |
| --- | --- | --- |
| **Zero RT heap allocations & drops** | Verified under `#[global_allocator] CheckedAllocator` tests across `ModularVoice::render_block`, `MixerEngine::{process_block, adopt_prepared}`, and `Engine::render_block` | Pre-allocated swaps via `AtomicBoxSlot<ProjectPublication>` and pre-sized `retired_effects` off-RT drop sink; `adopt_prepared` swaps pre-allocated boxed channel scratch |
| **Event-split 64-frame sub-blocks** | Zero-latency partitioning across control ticks, step downbeats, and `PendingSubEvent.fire_frame` timestamps | `AUDIO_SUB_BLOCK_FRAMES = 64`; bit-exact parity with frame-by-frame stepping |
| **Zero RT locks, panics & false sharing** | No `Mutex`, `RwLock`, unbounded `mpsc`, `.unwrap()`, `.expect()`, or `panic!` on audio paths; `Shared` is partitioned into 5 `#[repr(C, align(128))]` ownership sub-structs | `ControlShared`, `OutputTelemetryShared`, `InputRtShared`, `SpscCursors`, `OffRtShared` with compile-time layout assertions and `Acquire`/`Release` atomics |
| **Debug stack safety** | Large engine structs heap-boxed directly on the heap; verified under 512 KiB CoreAudio stack bounds (`RUST_MIN_STACK=524288 cargo test -p cadence-engine --lib`) | `Box<MixerEngine>` (boxed `channels`/`prev_channels`), `Box<MixerBlockScratch>` (`returns` sized to `MAX_RETURNS`), `Box<VoiceBlockOut>`, `Box<[Voice]>` (`VOICES = 256`, each owning `Box<ModularVoice>`), `Box<ActiveEffect>`, `Box<[Option<PendingSubEvent>]>`, `Box<[HeldNotes]>`, `Arc<Shared>` |
| **Sub-step frame scheduler** | Zero-alloc pending sub-step queue firing at exact fractional sample frames | `SUB_EVENT_QUEUE = 256` slots, up to `MAX_INLINE_LOCKS = 16` inline `ParamLock`s (`MAX_VOICE_LOCKS = 32` per active `ModularVoice`) |
| **Lock-free control mailboxes** | Bounded atomic slots bridging UI/MIDI/host to audio thread | `MAILBOXES = 64` real-time note/MIDI slots, `TRANSPORT_MAILBOXES = 16` transport intents (`TRANSPORT_STEP_MASK` = 40 bits, including `ClearClips` intent), tear-free `pack_step_position` (`48-bit` step + `16-bit` frac) |
| **Per-step tempo map** | `Engine` resolves `bpm_for_step(score, abs_step)` from `ScoreWindow.step_bpm`, advancing scheduler, offline render, tempo-synced `Lfo`s, `Delay`, and `RhythmicFilter` in lockstep | `ScoreWindow.step_bpm: Vec<f64>`, atomic `active_bpm_bits` (`AudioRuntime::active_bpm()`) |
| **SR-scaled control & telemetry cadence** | Power-of-two `control_stride_mask` cadences + click-free voice-steal fades | `CONTROL_TARGET_HZ = 750 Hz`, `METER_PUBLISH_TARGET_HZ = 187.5 Hz`, `WAVE_DOWNSAMPLE_TARGET_HZ = 1500 Hz`, `RACK_ACTIVITY_DECAY_MS = 180.0`, `STEAL_FADE_SLOTS = 8` (`2 ms` fadeout) |
| **Lock-free audio input, recording & tap** | CPAL input and output callbacks communicate strictly via bounded lock-free SPSC rings | Stereo monitor ring (`Off`/`Auto`/`On`) with SR resampling; capture ring draining off-thread to 24-bit WAV (`±250 ms` latency trim); `AUDIO_TAP_CAPACITY = 1 << 18` (`262_144` stereo frames ≈ `5.46 s` @ 48 kHz) |
| **Audio/MIDI host, hot-plug & parallel stems** | Multi-format CPAL (`F32`/`F64`/`I32`/`I16`/`U16`, `8_000..=384_000 Hz`) with live `AudioInventory` device enumeration, hot-plug recovery preserving transport step, hardware MIDI port discovery, paced `--silent` thread, and parallel offline stem export via `std::thread::scope` | `SILENT_RATE = 48_000 Hz`, `SILENT_BLOCK = 256` frames, `WAVE_SAMPLES = 256` scope samples |
