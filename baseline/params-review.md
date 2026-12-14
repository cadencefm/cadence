# Every parameter as specified now

Written by `baseline/tools/params_now -- --table` from the rebuilt `cadence-sound` tables: range, where a new one rests, scale, how far a fine and a coarse nudge move it, and what its unit tells a typist. Ranges, rest values and nudge steps are the reference editor's, reproduced; `baseline/params_diff.py` holds them to it. Set out here so that the differences between like parameters can be read side by side and judged.

Not yet here: the score families and macros, which are rebuilt with the model.

| Family | Parameter | Range | Rests at | Scale | Nudge: fine / coarse | Typed as |
|---|---|---|---|---|---|---|
| rack | `gain` | -24.0 dB to +12.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| rack | `pan` | L100 to R100 | Center | linear | 0.02 / 0.1, on a grid of 0.02 | L50 / C / R50, a ratio or % (e.g. -0.5, 20%) |
| rack | `tune` | -24.0 st to +24.0 st | +0.0 st | linear | 1 / 12, on a grid of 1 | semitones (e.g. -12, +7st) |
| rack | `cutoff` | 30 Hz to 20.00 kHz | 20.00 kHz | logarithmic | ×1.1 / ×1.4 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| rack | `resonance` | 0% to 92% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| zone | `gain` | -36.0 dB to +12.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| zone | `pan` | L100 to R100 | Center | linear | 0.02 / 0.1, on a grid of 0.02 | L50 / C / R50, a ratio or % (e.g. -0.5, 20%) |
| zone | `voice_mode` | Poly to Mono | Poly | whole | 1 / 1, on a grid of 1 | a name or its index |
| zone | `legato` | Off to On | Off | whole | 1 / 1, on a grid of 1 | on or off |
| zone | `glide` | 0.0 ms to 2.00 s | 0.0 ms | linear | 5 / 50, on a grid of 1 | ms or s (e.g. 25ms, 0.4s) |
| zone | `pitch_tracking` | Chromatic to Fixed | Chromatic | whole | 1 / 1, on a grid of 1 | a name or its index |
| zone | `phase_reset` | Off to On | Off | whole | 1 / 1, on a grid of 1 | on or off |
| zone | `root_midi` | C-1 (0) to G9 (127) | C4 (60) | whole | 1 / 12, on a grid of 1 | MIDI number or note name (e.g. 60, C3, F#4) |
| module | `vco.waveform` | Sine to Pulse | Saw | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `vco.tune` | -48.0 st to +48.0 st | +0.0 st | linear | 1 / 12, on a grid of 1 | semitones (e.g. -12, +7st) |
| module | `vco.fine` | -100 ct to +100 ct | +0 ct | linear | 1 / 10, on a grid of 1 | cents (e.g. -12, +7ct) |
| module | `vco.pulse_width` | 5% to 95% | 50% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `vco.phase` | 0° to 360° | 0° | linear | 5 / 45, each on its own grid | degrees (e.g. 90, 180°) |
| module | `vco.level` | 0% to 100% | 75% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `vco.vco_pitch_track` | Chromatic to Fixed | Chromatic | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `vco.fixed_hz` | 20 Hz to 20.00 kHz | 440 Hz | logarithmic | ×1.1 / ×1.5 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| module | `vco.unison_voices` | 1 to 7 | 1 | whole | 1 / 1, on a grid of 1 | a number (e.g. 2, 0.5) |
| module | `vco.unison_detune` | +0 ct to +50 ct | +12 ct | linear | 1 / 10, on a grid of 1 | cents (e.g. -12, +7ct) |
| module | `vco.unison_width` | 0% to 100% | 70% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `sampler.root_midi` | C-1 (0) to G9 (127) | C4 (60) | whole | 1 / 12, on a grid of 1 | MIDI number or note name (e.g. 60, C3, F#4) |
| module | `sampler.coarse_tune` | -48 st to +48 st | +0 st | whole | 1 / 12, on a grid of 1 | semitones (e.g. -12, +7st) |
| module | `sampler.fine` | -100 ct to +100 ct | +0 ct | linear | 1 / 10, on a grid of 1 | cents (e.g. -12, +7ct) |
| module | `sampler.loop_mode` | One-Shot / Off to Ping-Pong | One-Shot / Off | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `sampler.loop_xfade` | 0.0 ms to 100.0 ms | 4.0 ms | linear | 1 / 5, added | ms or s (e.g. 25ms, 0.4s) |
| module | `sampler.one_shot` | Off to On | On | whole | 1 / 1, on a grid of 1 | on or off |
| module | `sampler.level` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `noise.noise_color` | White to Pink | White | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `noise.highpass_hz` | 20 Hz to 18.00 kHz | 20 Hz | logarithmic | ×1.1 / ×1.5 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| module | `noise.lowpass_hz` | 20 Hz to 20.00 kHz | 20.00 kHz | logarithmic | ×1.1 / ×1.5 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| module | `noise.level` | 0% to 100% | 50% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `env.env_mode` | ADSR to Hold-Decay | ADSR | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `env.attack` | 0.1 ms to 10.00 s | 4.0 ms | logarithmic | ×1.1 / ×1.5 | ms or s (e.g. 25ms, 0.4s) |
| module | `env.hold` | 0.0 ms to 500.0 ms | 0.0 ms | linear | 0.5 / 5, on a grid of 0.5 | ms or s (e.g. 25ms, 0.4s) |
| module | `env.decay` | 1.0 ms to 20.00 s | 250.0 ms | logarithmic | ×1.1 / ×1.5 | ms or s (e.g. 25ms, 0.4s) |
| module | `env.sustain` | 0% to 100% | 70% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `env.release` | 1.0 ms to 20.00 s | 180.0 ms | logarithmic | ×1.1 / ×1.5 | ms or s (e.g. 25ms, 0.4s) |
| module | `env.trigger_mode` | Gate to One-shot | Gate | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `env.delay_ms` | 0.0 ms to 500.0 ms | 0.0 ms | linear | 5 / 50, on a grid of 1 | ms or s (e.g. 25ms, 0.4s) |
| module | `env.bursts` | 1 to 8 | 1 | whole | 1 / 1, on a grid of 1 | a number (e.g. 2, 0.5) |
| module | `env.burst_spacing_ms` | 2.0 ms to 50.0 ms | 10.0 ms | linear | 0.5 / 5, on a grid of 0.5 | ms or s (e.g. 25ms, 0.4s) |
| module | `lfo.lfo_shape` | Sine to Sample/Hold | Sine | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `lfo.lfo_rate` | 0.01 Hz to 40 Hz | 1.00 Hz | logarithmic | ×1.1 / ×1.5 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| module | `lfo.lfo_sync` | Off to On | Off | whole | 1 / 1, on a grid of 1 | on or off |
| module | `lfo.lfo_division` | 1/64 to 4/1 | 1/1 | listed | 1 / 1 places along its order | one of its listed values, as written |
| module | `lfo.lfo_retrigger` | Off to On | On | whole | 1 / 1, on a grid of 1 | on or off |
| module | `lfo.lfo_bipolar` | Off to On | On | whole | 1 / 1, on a grid of 1 | on or off |
| module | `filter.filter_mode` | Low-pass to LP 6dB | Low-pass | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `filter.cutoff` | 20 Hz to 20.00 kHz | 7.00 kHz | logarithmic | ×1.1 / ×1.5 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| module | `filter.resonance` | 0% to 95% | 12% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `filter.drive` | 0% to 100% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `filter.key_track` | 0% to 100% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `filter.vel_amount` | +0.00 oct to +4.00 oct | +0.00 oct | linear | 0.05 / 0.5, on a grid of 0.05 | octaves (e.g. +2.0, -0.5oct) |
| module | `filter.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `vca.vca_gain` | 0% to 200% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `vca.vca_bias` | 0% to 100% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `drive.drive_mode` | Tape to Fold | Tape | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `drive.drive` | 0% to 100% | 35% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `drive.asymmetry` | -100% to +100% | 0% | linear | 0.01 / 0.05 of the range | a ratio or % to either side (e.g. +25%, -0.5, center) |
| module | `drive.tone_hz` | 600 Hz to 18.00 kHz | 12.00 kHz | logarithmic | ×1.1 / ×1.5 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| module | `drive.output_db` | -12.0 dB to +6.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| module | `drive.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `lofi.bits` | 2.0 bit to 24 bit (Off) | 12.0 bit | linear | 0.5 / 2, on a grid of 0.5 | bits (e.g. 8, 12 bit) |
| module | `lofi.sample_rate_hz` | 500 Hz to 48.00 kHz | 16.00 kHz | logarithmic | ×1.1 / ×1.5 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| module | `lofi.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `resonator.resonator_mode` | String to Plate | String | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `resonator.vco_pitch_track` | Chromatic to Fixed | Chromatic | whole | 1 / 1, on a grid of 1 | a name or its index |
| module | `resonator.tune` | -48.0 st to +48.0 st | +0.0 st | linear | 1 / 12, on a grid of 1 | semitones (e.g. -12, +7st) |
| module | `resonator.fine` | -100 ct to +100 ct | +0 ct | linear | 1 / 10, on a grid of 1 | cents (e.g. -12, +7ct) |
| module | `resonator.fixed_hz` | 20 Hz to 20.00 kHz | 440 Hz | logarithmic | ×1.1 / ×1.5 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| module | `resonator.structure` | 0% to 100% | 50% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `resonator.resonator_decay` | 15.0 ms to 8.00 s | 900.0 ms | logarithmic | ×1.1 / ×1.5 | ms or s (e.g. 25ms, 0.4s) |
| module | `resonator.brightness` | 0% to 100% | 65% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `resonator.position` | 0% to 100% | 35% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `resonator.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| module | `out.gain_db` | -36.0 dB to +12.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| module | `out.pan` | L100 to R100 | Center | linear | 0.02 / 0.1, on a grid of 0.02 | L50 / C / R50, a ratio or % (e.g. -0.5, 20%) |
| module | `out.spread` | 0% to 100% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `delay.delay_mode` | Ping-Pong to Stereo | Ping-Pong | whole | 1 / 1, on a grid of 1 | a name or its index |
| effect | `delay.time` | 0.50 steps to 32.0 steps | 3.00 steps | linear | 0.25 / 1, on a grid of 0.25 | 16th-note steps or a note fraction (e.g. 3, 1.5, 3/16, 1/8) |
| effect | `delay.feedback` | 0% to 88% | 30% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `delay.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `reverb.size` | 0% to 100% | 55% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `reverb.decay` | 0.20 s to 12.00 s | 2.40 s | linear | 0.1 / 0.5, on a grid of 0.1 | s or ms (e.g. 2.5s, 400ms) |
| effect | `reverb.damping` | 500 Hz to 18.00 kHz | 6.00 kHz | logarithmic | ×1.08 / ×1.35 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| effect | `reverb.predelay` | 0.0 ms to 120.0 ms | 12.0 ms | linear | 1 / 10, on a grid of 1 | ms or s (e.g. 25ms, 0.4s) |
| effect | `reverb.mix` | 0% to 100% | 25% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `reverb.width` | 0% to 100% | 80% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `eq.hpf` | 20 Hz to 600 Hz | 20 Hz | logarithmic | ×1.08 / ×1.35 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| effect | `eq.low` | -12.0 dB to +12.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| effect | `eq.mid` | -12.0 dB to +12.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| effect | `eq.mid_hz` | 160 Hz to 6.00 kHz | 1.00 kHz | logarithmic | ×1.08 / ×1.35 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| effect | `eq.mid_q` | 0.30 to 8.00 | 0.80 | logarithmic | ×1.1 / ×1.45 | Q (e.g. 0.7, 2.5, 6.0) |
| effect | `eq.high` | -12.0 dB to +12.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| effect | `chorus.rate` | 0.05 Hz to 6.00 Hz | 0.55 Hz | logarithmic | ×1.08 / ×1.35 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| effect | `chorus.depth` | 0% to 100% | 45% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `chorus.width` | 0% to 100% | 85% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `chorus.mix` | 0% to 100% | 40% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `drive.drive_mode` | Tape to Fold | Tape | whole | 1 / 1, on a grid of 1 | a name or its index |
| effect | `drive.drive` | 0% to 100% | 35% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `drive.asymmetry` | -100% to +100% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| effect | `drive.tone` | 600 Hz to 18.00 kHz | 7.50 kHz | logarithmic | ×1.08 / ×1.35 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| effect | `drive.output` | -12.0 dB to +6.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| effect | `drive.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `filter.filter_mode` | Low-pass to LP 6dB | Low-pass | whole | 1 / 1, on a grid of 1 | a name or its index |
| effect | `filter.cutoff` | 20 Hz to 18.00 kHz | 1.60 kHz | logarithmic | ×1.08 / ×1.35 | Hz or kHz (e.g. 1200hz, 1.8khz) |
| effect | `filter.resonance` | 0% to 95% | 35% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `filter.drive` | 0% to 100% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `filter.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `filter.env_pattern` | 00 Neutral Pulse to 127 Neutral Pulse | 00 Neutral Pulse | whole | 1 / 5 places along its order | a groove's number or name |
| effect | `filter.env_amount` | -4.00 oct to +4.00 oct | Off | linear | 0.1 / 0.5, on a grid of 0.1 | octaves (e.g. +2.5, -1.5, off) |
| effect | `filter.env_decay` | 15.0 ms to 1.50 s | 240.0 ms | logarithmic | ×1.12 / ×1.4, to a whole number | ms or s (e.g. 25ms, 0.4s) |
| effect | `compressor.threshold` | -48.0 dB to 0.0 dB | -14.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| effect | `compressor.ratio` | 1.0:1 to 20.0:1 | 4.0:1 | logarithmic | 0.5 / 2, on a grid of 0.5 | ratio (e.g. 4, 8:1) |
| effect | `compressor.attack` | 0.5 ms to 100.0 ms | 8.0 ms | logarithmic | ×1.12 / ×1.4, to a tenth below ten and a whole number above | ms or s (e.g. 25ms, 0.4s) |
| effect | `compressor.release` | 10.0 ms to 1.00 s | 120.0 ms | logarithmic | ×1.12 / ×1.4, to a tenth below ten and a whole number above | ms or s (e.g. 25ms, 0.4s) |
| effect | `compressor.makeup` | -6.0 dB to +24.0 dB | +2.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| effect | `compressor.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| effect | `limiter.ceiling` | -18.0 dB to -0.1 dB | -0.3 dB | linear | 0.1 / 1, on a grid of 0.1 | dB (e.g. -6db, +3db, 0db) |
| effect | `limiter.input_drive` | 0.0 dB to +24.0 dB | 0.0 dB | linear | 0.5 / 2, on a grid of 0.5 | dB (e.g. -6db, +3db, 0db) |
| effect | `limiter.release` | 10.0 ms to 1.00 s | 80.0 ms | logarithmic | ×1.12 / ×1.4, to a tenth below ten and a whole number above | ms or s (e.g. 25ms, 0.4s) |
| effect | `limiter.mix` | 0% to 100% | 100% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| cable | `in` | -200% to +200% | +100% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `pitch_cv` | -48.0 st to +48.0 st | +12.0 st | linear | 1 / 12, on a grid of 1 | semitones (e.g. -12, +7st) |
| cable | `fm_in` | -100% to +100% | +35% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `pw_cv` | -45% to +45% | +20% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `trig_in` | -2.00 to +2.00 | +1.00 | linear | 0.05 / 0.25, on a grid of 0.05 | a number (e.g. 2, 0.5) |
| cable | `vco.cv` | -200% to +200% | +100% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `sampler.cv` | -200% to +200% | +100% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `noise.cv` | -200% to +200% | +100% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `env.cv` | -200% to +200% | +100% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `lfo.cv` | -200% to +200% | +100% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `filter.cv` | -6.00 oct to +6.00 oct | +2.00 oct | linear | 0.05 / 0.5, on a grid of 0.05 | octaves (e.g. +2.0, -0.5oct) |
| cable | `vca.cv` | -200% to +200% | +100% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `drive.cv` | -100% to +100% | +50% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `lofi.cv` | -200% to +200% | +100% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `resonator.cv` | -100% to +100% | +35% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| cable | `out.cv` | -100% to +100% | +50% | linear | 0.02 / 0.1, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| out | `gain` | -inf dB to +6.0 dB | +0.0 dB | fader | 1 dB / 3 dB | dB or % of unity (e.g. 0, -3, -inf, 50%) |
| out | `pan` | L100 to R100 | Center | linear | 0.01 / 0.1, on a grid of 0.01 | L50 / C / R50, a ratio or % (e.g. -0.5, 20%) |
| send | `level` | 0% to 100% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| mod link | `depth` | -100% to +100% | 0% | linear | 0.01 / 0.05, on a grid of 0.01 | a ratio or % to either side (e.g. +25%, -0.5, center) |
| duck | `depth` | 0% to 100% | 0% | linear | 0.01 / 0.1, on a grid of 0.01 | a ratio or % (e.g. 0.5, 50%) |
| duck | `recovery` | 10.0 ms to 2.00 s | 120.0 ms | linear | 5 / 50, on a grid of 1 | ms or s (e.g. 25ms, 0.4s) |
