//! Pure mathematical parameter calibration curves for TB-303, TR-808, TR-909, Mixer, and FX,
//! composing `cadence_core::dsp` and `cadence_core::graph::{ParamSpec, wire_param_specs}` SPOTs.

use cadence_core::dsp::{db_to_lin, lin_to_db, norm_to_log};
use cadence_core::filter_patterns::FILTER_ENV_PATTERN_COUNT;
use cadence_core::graph::{wire_param_specs, NodeBody, ParamId, WIRE_PARAM_AMOUNT};
use cadence_core::rack::{FilterMode, Waveform};

// ---------------------------------------------------------------------------
// SPOT Graph Parameter Normalization Helpers
// ---------------------------------------------------------------------------

#[inline]
pub(super) fn norm_node_param(sample_body: &NodeBody, pid: ParamId, native: f32) -> f32 {
    sample_body
        .param_spec(pid)
        .map_or(0.0, |spec| spec.normalize(native))
}

#[inline]
pub(super) fn write_node_native(body: &mut NodeBody, pid: ParamId, native: f32) {
    let norm = norm_node_param(body, pid, native);
    let _ = body.write_param_norm(pid, norm);
}

#[inline]
pub(super) fn norm_wire_amount(amount: f32) -> f32 {
    wire_param_specs()
        .get(usize::from(WIRE_PARAM_AMOUNT.0))
        .map_or(cadence_core::graph::WIRE_AMOUNT_DEFAULT_NORM, |spec| {
            spec.normalize(amount)
        })
}

// ---------------------------------------------------------------------------
// TB-303 Calibration
// ---------------------------------------------------------------------------

/// Normal TB-303 step velocity — sits cleanly below `cadence_core::dsp::ACID_ACCENT_THRESHOLD`
/// (`0.85`) so non-accented notes retain their full authored filter envelope decay.
pub(super) const RBS_303_NORMAL_VEL: f32 = 0.64;
/// Accented TB-303 step velocity — drives `acid_accent_amount(1.0) == 1.0` for crisp Acid Ladder
/// accent decay snap, resonance boost, and filter `vel_amount` octave sweep.
pub(super) const RBS_303_ACCENT_VEL: f32 = 1.0;

pub(super) const RBS_303_DRIVE: f32 = 0.30;
/// Official ReBirth 2.0.1 Owner's Manual (`p. 170`): enabling "Vintage ReBirth Synth Sound"
/// (`GLOB[482] != 0`, auto-set on ReBirth 1.x songs) shortens the TB-303 filter envelope decay.
pub(super) const RBS_303_VINTAGE_DECAY_SCALE: f32 = 0.72;

pub(super) fn rbs_303_tune(v: u8) -> f32 {
    const TUNE_TAB: [i8; 32] = [
        -12, -12, -11, -10, -9, -8, -7, -6, -5, -4, -3, -2, -1, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6,
        7, 8, 9, 10, 11, 12, 12,
    ];
    f32::from(TUNE_TAB[(v.min(127) >> 2) as usize])
}

pub(super) fn rbs_303_cutoff_hz(v: u8) -> f32 {
    let t = f32::from(v.min(127)) / 127.0;
    norm_to_log(t, 220.0, 5600.0).clamp(20.0, 20_000.0)
}

pub(super) fn rbs_303_resonance(v: u8) -> f32 {
    (f32::from(v.min(127)) / 127.0 * 0.92).clamp(0.0, 0.95)
}

/// Maps ReBirth 303 `EnvMod` (`0..=127`) onto `Filter Env -> Filter.Cv` `SmartWire` amount
/// (`0.25..=2.00`, strictly within `WirePayload::Signal` `-4.0..=4.0` bounds).
pub(super) fn rbs_303_env_mod_wire_amount(v: u8) -> f32 {
    (0.25 + (f32::from(v.min(127)) / 127.0) * 1.75).clamp(0.0, 2.0)
}

pub(super) fn rbs_303_decay_ms(v: u8) -> f32 {
    let t = f32::from(v.min(127)) / 127.0;
    norm_to_log(t, 65.0, 1200.0).clamp(1.0, 20_000.0)
}

pub(super) fn rbs_303_decay_ms_for_mode(v: u8, vintage: bool) -> f32 {
    let base = rbs_303_decay_ms(v);
    if vintage {
        (base * RBS_303_VINTAGE_DECAY_SCALE).clamp(1.0, 20_000.0)
    } else {
        base
    }
}

pub(super) fn rbs_303_accent(v: u8) -> f32 {
    (f32::from(v.min(127)) / 127.0 * 3.2).clamp(0.0, 4.0)
}

pub(super) fn rbs_303_waveform_f32(v: u8) -> f32 {
    let wf = if v == 0 {
        Waveform::Saw
    } else {
        Waveform::Pulse
    };
    wf.to_index() as f32
}

// ---------------------------------------------------------------------------
// Mixer, Delay, PCF, Distortion, and Compressor Calibration
// ---------------------------------------------------------------------------

pub(super) const RBS_SYNTH_CHANNEL_GAIN_SCALE: f32 = 1.0;
pub(super) const RBS_DRUM_CHANNEL_GAIN_SCALE: f32 = 0.94;
pub(super) const RBS_ECHO_RETURN_GAIN: f32 = 1.0;
pub(super) const RBS_ECHO_SEND_SCALE: f32 = 0.76;
pub(super) const RBS_MASTER_GAIN_SCALE: f32 = 0.88;
pub(super) const RBS_MASTER_GAIN_MAX: f32 = 0.96;
pub(super) const RBS_303_VOICE_GAIN_DB: f32 = -6.0;
pub(super) const RBS_DRUM_KIT_GAIN_DB: f32 = -8.0;

/// Total octave span of `Filter` `Cutoff` (`LogHz(20..20_000)` = `log2(1000)` octaves),
/// used to convert PCF octave modulation depth into exact normalized `LogHz` additive depth.
pub(super) const FILTER_LOG_OCTAVE_SPAN: f32 = 9.965_784;

pub(super) fn rbs_pan(v: u8) -> f32 {
    ((f32::from(v.min(127)) - 64.0) / 63.0).clamp(-1.0, 1.0)
}

pub(super) fn rbs_level(v: u8) -> f32 {
    (f32::from(v.min(127)) / 127.0).clamp(0.0, 1.0)
}

pub(super) fn rbs_master_gain(v: u8) -> f32 {
    (rbs_level(v) * RBS_MASTER_GAIN_SCALE).clamp(0.0, RBS_MASTER_GAIN_MAX)
}

pub(super) fn rbs_channel_gain_scale(dev_idx: usize) -> f32 {
    if dev_idx < 2 {
        RBS_SYNTH_CHANNEL_GAIN_SCALE
    } else {
        RBS_DRUM_CHANNEL_GAIN_SCALE
    }
}

pub(super) fn rbs_delay_feedback(v: u8) -> f32 {
    (f32::from(v.min(127)) / 127.0 * 0.85).clamp(0.0, 0.88)
}

/// Convert ReBirth Delay `(steps, mode)` into `DelayPatch.steps` (16th-note steps).
/// `mode == 1`: straight 16th steps (`1..=32`); `mode == 0`: eighth-note triplets (`4/3` 16ths).
pub(super) fn rbs_delay_steps(steps: u8, mode: u8) -> f32 {
    let s = f32::from(steps.clamp(1, 32));
    let raw = if mode == 0 { s * (4.0 / 3.0) } else { s };
    raw.clamp(0.5, 32.0)
}

pub(super) fn rbs_pcf_cutoff_hz(v: u8) -> f32 {
    let t = f32::from(v.min(127)) / 127.0;
    norm_to_log(t, 22.0, 4400.0).clamp(20.0, 18_000.0)
}

pub(super) fn rbs_pcf_resonance(v: u8) -> f32 {
    (f32::from(v.min(127)) / 127.0 * 0.82).clamp(0.0, 0.95)
}

/// PCF octave sweep depth (`0.0..=3.8` octaves) converted to normalized `Filter.Cutoff` wire amount.
pub(super) fn rbs_pcf_env_wire_amount(v: u8) -> f32 {
    let octaves = (f32::from(v.min(127)) / 127.0 * 3.8).clamp(0.0, 4.0);
    (octaves / FILTER_LOG_OCTAVE_SPAN).clamp(0.0, 1.0)
}

pub(super) fn rbs_pcf_env_pattern(v: u8) -> u8 {
    v.min((FILTER_ENV_PATTERN_COUNT - 1) as u8)
}

pub(super) fn rbs_pcf_decay_ms(v: u8) -> f32 {
    let t = f32::from(v.min(127)) / 127.0;
    norm_to_log(t, 25.0, 1200.0).clamp(15.0, 1500.0)
}

pub(super) fn rbs_pcf_filter_mode(v: u8) -> FilterMode {
    if v == 1 {
        FilterMode::LowPass
    } else {
        FilterMode::BandPass
    }
}

pub(super) fn rbs_pcf_filter_mode_f32(v: u8) -> f32 {
    rbs_pcf_filter_mode(v).to_index() as f32
}

pub(super) fn rbs_dist_drive(amount: u8, shape: u8) -> f32 {
    let amt = f32::from(amount.min(127)) / 127.0;
    let shp = f32::from(shape.min(127)) / 127.0;
    (amt * (0.72 + 0.28 * shp.powf(0.55))).clamp(0.0, 1.0)
}

pub(super) fn rbs_dist_tone_hz(shape: u8) -> f32 {
    let t = f32::from(shape.min(127)) / 127.0;
    norm_to_log(t.powf(0.6), 9_500.0, 18_000.0).clamp(600.0, 18_000.0)
}

pub(super) fn rbs_dist_output_db(drive: f32) -> f32 {
    (-11.0 * drive.clamp(0.0, 1.0).powf(0.65)).clamp(-12.0, 0.0)
}

pub(super) fn rbs_comp_threshold_db(v: u8) -> f32 {
    (-36.0 + (f32::from(v.min(127)) / 127.0) * 26.0).clamp(-48.0, 0.0)
}

pub(super) fn rbs_comp_ratio(v: u8) -> f32 {
    (1.5 + (f32::from(v.min(127)) / 127.0) * 10.5).clamp(1.0, 20.0)
}

// ---------------------------------------------------------------------------
// TR-808 & TR-909 Drum Velocity, Flam, and Zone Calibration
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DrumVelocities {
    pub normal: f32,
    pub accent: f32,
    pub flam_grace_normal: f32,
    pub flam_grace_accent: f32,
}

pub(super) fn rbs_drum_velocities(accent_knob: u8) -> DrumVelocities {
    let a = f32::from(accent_knob.min(127)) / 127.0;
    let normal = 0.66_f32;
    let accent = (normal + a * 0.34).clamp(normal, 1.0);
    DrumVelocities {
        normal,
        accent,
        flam_grace_normal: (normal * 0.86).clamp(0.30, 0.95),
        flam_grace_accent: (accent * 0.86).clamp(0.30, 0.98),
    }
}

/// Hardware TR-909 flam interval (`10..=42 ms`) converted to `NoteSpan.micro` (`4..=45%` of a step).
pub(super) fn rbs_909_flam_micro(flam_interval: u8, song_bpm: f64) -> i8 {
    let flam_ms = 10.0 + (f32::from(flam_interval.min(127)) / 127.0) * 32.0;
    let step_ms = 15_000.0 / (super::clamp_bpm(song_bpm) as f32);
    let pct = (flam_ms / step_ms * 100.0).round().clamp(4.0, 45.0);
    pct as i8
}

pub(super) const RBS_SAMPLE_DECAY_SUSTAIN_THRESHOLD: f32 = 0.72;
pub(super) const RBS_SAMPLE_DECAY_SCALE: f32 = 2.6;
pub(super) const TR808_CY_SYNTH_DECAY_SCALE: f32 = 0.82;
pub(super) const TR808_OH_SYNTH_DECAY_SCALE: f32 = 0.80;

pub(super) fn rbs_sample_decay_ms(synth_decay_ms: f32) -> f32 {
    if synth_decay_ms.is_finite() {
        (synth_decay_ms * RBS_SAMPLE_DECAY_SCALE).clamp(35.0, 10_000.0)
    } else {
        400.0
    }
}

/// Per-zone linear output `Vca` gain (`0.0..=2.0`) combining ReBirth voice level, voice trim dB,
/// and nominal kit headroom (`RBS_DRUM_KIT_GAIN_DB = -8.0 dB`).
pub(super) fn rbs_zone_vca_gain(v: u8, trim_db: f32) -> f32 {
    if v == 0 {
        return 0.0;
    }
    let ratio = f32::from(v.min(127)) / 100.0;
    let voice_db = lin_to_db(ratio).clamp(-60.0, 6.0);
    let total_db = (voice_db + trim_db + RBS_DRUM_KIT_GAIN_DB).clamp(-60.0, 6.0);
    db_to_lin(total_db).clamp(0.0, 2.0)
}

pub(super) fn rbs_presence_cutoff_hz(v: u8) -> f32 {
    let t = (f32::from(v.min(127)) / 127.0).clamp(0.0, 1.0);
    if t < 0.85 {
        norm_to_log(t / 0.85, 3600.0, 20_000.0).clamp(30.0, 20_000.0)
    } else {
        20_000.0
    }
}

pub(super) fn rbs_808_bd_cutoff_hz(v: u8, is_sample: bool) -> f32 {
    let t = f32::from(v.min(127)) / 127.0;
    if is_sample {
        norm_to_log(t, 320.0, 20_000.0).clamp(30.0, 20_000.0)
    } else {
        (600.0 + t * 7000.0).clamp(30.0, 20_000.0)
    }
}

pub(super) fn rbs_808_bd_decay_ms(v: u8) -> f32 {
    140.0 + (f32::from(v.min(127)) / 127.0) * 780.0
}

pub(super) fn rbs_808_sd_cutoff_hz(v: u8, is_sample: bool) -> f32 {
    let t = f32::from(v.min(127)) / 127.0;
    if is_sample {
        norm_to_log(t, 2800.0, 20_000.0).clamp(30.0, 20_000.0)
    } else {
        (3200.0 + t * 10_500.0).clamp(30.0, 20_000.0)
    }
}

pub(super) fn rbs_808_sd_snappy_noise(v: u8) -> f32 {
    (0.15 + (f32::from(v.min(127)) / 127.0) * 0.78).clamp(0.0, 1.0)
}

pub(super) fn rbs_808_tom_tune(v: u8) -> f32 {
    ((f32::from(v.min(127)) - 64.0) / 16.0).clamp(-4.0, 4.0)
}

pub(super) fn rbs_808_cy_cutoff_hz(v: u8, is_sample: bool) -> f32 {
    let t = f32::from(v.min(127)) / 127.0;
    if is_sample {
        norm_to_log(t, 3600.0, 20_000.0).clamp(30.0, 20_000.0)
    } else {
        (3200.0 + t * 5800.0).clamp(30.0, 20_000.0)
    }
}

pub(super) fn rbs_808_cy_decay_ms(v: u8) -> f32 {
    240.0 + (f32::from(v.min(127)) / 127.0) * 1050.0
}

pub(super) fn rbs_808_oh_decay_ms(v: u8) -> f32 {
    90.0 + (f32::from(v.min(127)) / 127.0) * 480.0
}

pub(super) fn rbs_909_bd_tune(v: u8) -> f32 {
    ((f32::from(v.min(127)) - 64.0) / 64.0) * 3.0
}

pub(super) fn rbs_909_bd_attack_noise(v: u8) -> f32 {
    (0.05 + (f32::from(v.min(127)) / 127.0) * 0.34).clamp(0.0, 1.0)
}

pub(super) fn rbs_909_bd_decay_ms(v: u8) -> f32 {
    110.0 + (f32::from(v.min(127)) / 127.0) * 320.0
}

pub(super) fn rbs_909_sd_tune(v: u8) -> f32 {
    ((f32::from(v.min(127)) - 64.0) / 64.0) * 5.0
}

pub(super) fn rbs_909_sd_cutoff_hz(v: u8, is_sample: bool) -> f32 {
    let t = f32::from(v.min(127)) / 127.0;
    if is_sample {
        norm_to_log(t, 3200.0, 20_000.0).clamp(30.0, 20_000.0)
    } else {
        (4500.0 + t * 11_000.0).clamp(30.0, 20_000.0)
    }
}

pub(super) fn rbs_909_sd_snappy_noise(v: u8) -> f32 {
    (0.20 + (f32::from(v.min(127)) / 127.0) * 0.75).clamp(0.0, 1.0)
}

pub(super) fn rbs_909_pitch_tune(v: u8) -> f32 {
    ((f32::from(v.min(127)) - 64.0) / 12.0).clamp(-5.33, 5.33)
}

pub(super) fn rbs_909_tom_decay_ms(v: u8) -> f32 {
    75.0 + (f32::from(v.min(127)) / 127.0) * 260.0
}

pub(super) fn rbs_909_ch_decay_ms(v: u8) -> f32 {
    20.0 + (f32::from(v.min(127)) / 127.0) * 95.0
}

pub(super) fn rbs_909_oh_decay_ms(v: u8) -> f32 {
    90.0 + (f32::from(v.min(127)) / 127.0) * 420.0
}

pub(super) fn bank_slot_label(pattern_idx: usize) -> String {
    let bank = (b'A' + (pattern_idx / 8) as u8) as char;
    let slot = (pattern_idx % 8) + 1;
    format!("{bank}{slot}")
}

pub(super) fn push_notice_once(notices: &mut Vec<String>, msg: String) {
    if !notices.iter().any(|existing| existing == &msg) {
        notices.push(msg);
    }
}
