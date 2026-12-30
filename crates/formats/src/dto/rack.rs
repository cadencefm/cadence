//! Strict on-disk `serde` DTOs for Sound Racks, modular voice patches, effects,
//! rack modulators, live performance flags, and standalone Rack presets.

use super::{ChoiceDto, EffectParamDto, InstrumentParamDto, RackRefDto};
use cadence_core::dsp::EnvMode;
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayMode, DelayPatch, DriveMode, DrivePatch, Duck, EffectDevice,
    EffectKind, EqPatch, FilterPatch, LimiterPatch, LiveFlags, OutParam, OutStrip, Rack,
    RackModKind, RackModLink, RackModTarget, RackModulator, RackRole, RackSend, ReverbPatch,
};
use cadence_core::presets::RackPreset;
use cadence_core::rack::{
    DriveModule, EnvModule, FilterMode, FilterModule, InPort, LfoModule, LfoShape, LoFiModule,
    ModuleKind, NoiseColor, NoiseModule, OutModule, OutPort, PanelPin, PatchCable, PitchTracking,
    RackModule, RackPatch, RackZone, ResonatorMode, ResonatorModule, SamplerModule, TriggerMode,
    VcaModule, VcoModule, VoiceMode, VoiceSettings, Waveform,
};
use cadence_core::sampler::{SampleLoopMode, SampleSlice};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

fn default_true() -> bool {
    true
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn default_one() -> f32 {
    1.0
}
fn default_half() -> f32 {
    0.5
}
fn default_one_u8() -> u8 {
    1
}
fn default_cutoff() -> f32 {
    20_000.0
}
fn default_out_port() -> ChoiceDto<OutPort> {
    ChoiceDto(OutPort::Out)
}
fn default_out_target() -> RackRefDto {
    RackRefDto::Master
}
fn default_vco_waveform() -> ChoiceDto<Waveform> {
    ChoiceDto(Waveform::Saw)
}
fn default_vco_level() -> f32 {
    0.75
}
fn default_fixed_hz() -> f32 {
    440.0
}
fn default_unison_detune() -> f32 {
    12.0
}
fn default_unison_width() -> f32 {
    0.7
}
fn default_root_midi() -> u8 {
    60
}
fn default_loop_xfade() -> f32 {
    4.0
}
fn default_noise_hp() -> f32 {
    20.0
}
fn default_noise_lp() -> f32 {
    20_000.0
}
fn default_noise_level() -> f32 {
    0.5
}
fn default_env_attack() -> f32 {
    4.0
}
fn default_env_decay() -> f32 {
    250.0
}
fn default_env_sustain() -> f32 {
    0.7
}
fn default_env_release() -> f32 {
    180.0
}
fn default_burst_spacing() -> f32 {
    10.0
}
fn default_lfo_rate() -> f32 {
    1.0
}
fn default_lfo_div() -> f32 {
    16.0
}
fn default_filter_cutoff() -> f32 {
    7_000.0
}
fn default_filter_res() -> f32 {
    0.12
}
fn default_drive_amount() -> f32 {
    DriveModule::default().drive
}
fn default_tone() -> f32 {
    cadence_core::dsp::TONE_MAX_HZ
}
fn default_lofi_bits() -> f32 {
    12.0
}
fn default_lofi_rate() -> f32 {
    16_000.0
}
fn default_resonator_decay() -> f32 {
    900.0
}
fn default_resonator_brightness() -> f32 {
    0.65
}
fn default_resonator_position() -> f32 {
    0.35
}

// ─── Modular Voice Rack Patch DTOs ──────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleSliceDto {
    pub frame: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl From<&SampleSlice> for SampleSliceDto {
    fn from(s: &SampleSlice) -> Self {
        Self {
            frame: s.frame,
            label: s.label.clone(),
        }
    }
}

impl From<SampleSliceDto> for SampleSlice {
    fn from(dto: SampleSliceDto) -> Self {
        Self {
            frame: dto.frame,
            label: dto.label,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSettingsDto {
    #[serde(default)]
    pub voice_mode: ChoiceDto<VoiceMode>,
    #[serde(default)]
    pub legato: bool,
    #[serde(default)]
    pub glide_ms: f32,
    #[serde(default)]
    pub pitch_tracking: ChoiceDto<PitchTracking>,
    #[serde(default = "default_true")]
    pub phase_reset: bool,
}

impl Default for VoiceSettingsDto {
    fn default() -> Self {
        VoiceSettings::default().into()
    }
}

impl From<VoiceSettings> for VoiceSettingsDto {
    fn from(v: VoiceSettings) -> Self {
        Self {
            voice_mode: v.voice_mode.into(),
            legato: v.legato,
            glide_ms: v.glide_ms,
            pitch_tracking: v.pitch_tracking.into(),
            phase_reset: v.phase_reset,
        }
    }
}

impl From<VoiceSettingsDto> for VoiceSettings {
    fn from(dto: VoiceSettingsDto) -> Self {
        Self {
            voice_mode: dto.voice_mode.into_inner(),
            legato: dto.legato,
            glide_ms: dto.glide_ms,
            pitch_tracking: dto.pitch_tracking.into_inner(),
            phase_reset: dto.phase_reset,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchCableDto {
    pub id: u16,
    pub from_module: u16,
    #[serde(default = "default_out_port")]
    pub from_port: ChoiceDto<OutPort>,
    pub to_module: u16,
    pub to_port: ChoiceDto<InPort>,
    pub amount: f32,
}

impl From<PatchCable> for PatchCableDto {
    fn from(c: PatchCable) -> Self {
        Self {
            id: c.id,
            from_module: c.from_module,
            from_port: c.from_port.into(),
            to_module: c.to_module,
            to_port: c.to_port.into(),
            amount: c.amount,
        }
    }
}

impl From<PatchCableDto> for PatchCable {
    fn from(dto: PatchCableDto) -> Self {
        Self {
            id: dto.id,
            from_module: dto.from_module,
            from_port: dto.from_port.into_inner(),
            to_module: dto.to_module,
            to_port: dto.to_port.into_inner(),
            amount: dto.amount,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelPinDto {
    pub target: InstrumentParamDto,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

impl From<&PanelPin> for PanelPinDto {
    fn from(p: &PanelPin) -> Self {
        Self {
            target: p.target.into(),
            label: p.label.clone(),
        }
    }
}

impl From<PanelPinDto> for PanelPin {
    fn from(dto: PanelPinDto) -> Self {
        Self {
            target: dto.target.into(),
            label: dto.label,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VcoModuleDto {
    #[serde(default = "default_vco_waveform")]
    pub waveform: ChoiceDto<Waveform>,
    #[serde(default)]
    pub tune_semitones: f32,
    #[serde(default)]
    pub fine_cents: f32,
    #[serde(default = "default_half")]
    pub pulse_width: f32,
    #[serde(default)]
    pub phase_deg: f32,
    #[serde(default = "default_vco_level")]
    pub level: f32,
    #[serde(default)]
    pub pitch_tracking: ChoiceDto<PitchTracking>,
    #[serde(default = "default_fixed_hz")]
    pub fixed_hz: f32,
    #[serde(default = "default_one_u8")]
    pub unison_voices: u8,
    #[serde(default = "default_unison_detune")]
    pub unison_detune_cents: f32,
    #[serde(default = "default_unison_width")]
    pub unison_width: f32,
}

impl From<VcoModule> for VcoModuleDto {
    fn from(m: VcoModule) -> Self {
        Self {
            waveform: m.waveform.into(),
            tune_semitones: m.tune_semitones,
            fine_cents: m.fine_cents,
            pulse_width: m.pulse_width,
            phase_deg: m.phase_deg,
            level: m.level,
            pitch_tracking: m.pitch_tracking.into(),
            fixed_hz: m.fixed_hz,
            unison_voices: m.unison_voices,
            unison_detune_cents: m.unison_detune_cents,
            unison_width: m.unison_width,
        }
    }
}

impl From<VcoModuleDto> for VcoModule {
    fn from(dto: VcoModuleDto) -> Self {
        Self {
            waveform: dto.waveform.into_inner(),
            tune_semitones: dto.tune_semitones,
            fine_cents: dto.fine_cents,
            pulse_width: dto.pulse_width,
            phase_deg: dto.phase_deg,
            level: dto.level,
            pitch_tracking: dto.pitch_tracking.into_inner(),
            fixed_hz: dto.fixed_hz,
            unison_voices: dto.unison_voices,
            unison_detune_cents: dto.unison_detune_cents,
            unison_width: dto.unison_width,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SamplerModuleDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default = "default_root_midi")]
    pub root_midi: u8,
    #[serde(default)]
    pub coarse_semitones: i16,
    #[serde(default)]
    pub fine_cents: f32,
    #[serde(default)]
    pub sample_start: usize,
    #[serde(default)]
    pub sample_end: usize,
    #[serde(default)]
    pub loop_mode: ChoiceDto<SampleLoopMode>,
    #[serde(default)]
    pub loop_start: usize,
    #[serde(default)]
    pub loop_end: usize,
    #[serde(default = "default_loop_xfade")]
    pub loop_xfade_ms: f32,
    #[serde(default = "default_true")]
    pub one_shot: bool,
    #[serde(default = "default_true")]
    pub anti_alias: bool,
    #[serde(default = "default_one")]
    pub level: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slices: Vec<SampleSliceDto>,
}

impl From<&SamplerModule> for SamplerModuleDto {
    fn from(m: &SamplerModule) -> Self {
        Self {
            path: m.path.clone(),
            root_midi: m.root_midi,
            coarse_semitones: m.coarse_semitones,
            fine_cents: m.fine_cents,
            sample_start: m.sample_start,
            sample_end: m.sample_end,
            loop_mode: m.loop_mode.into(),
            loop_start: m.loop_start,
            loop_end: m.loop_end,
            loop_xfade_ms: m.loop_xfade_ms,
            one_shot: m.one_shot,
            anti_alias: m.anti_alias,
            level: m.level,
            slices: m.slices.iter().map(Into::into).collect(),
        }
    }
}

impl From<SamplerModuleDto> for SamplerModule {
    fn from(dto: SamplerModuleDto) -> Self {
        Self {
            path: dto.path,
            root_midi: dto.root_midi,
            coarse_semitones: dto.coarse_semitones,
            fine_cents: dto.fine_cents,
            sample_start: dto.sample_start,
            sample_end: dto.sample_end,
            loop_mode: dto.loop_mode.into_inner(),
            loop_start: dto.loop_start,
            loop_end: dto.loop_end,
            loop_xfade_ms: dto.loop_xfade_ms,
            one_shot: dto.one_shot,
            anti_alias: dto.anti_alias,
            level: dto.level,
            slices: dto.slices.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseModuleDto {
    #[serde(default)]
    pub color: ChoiceDto<NoiseColor>,
    #[serde(default = "default_noise_hp")]
    pub highpass_hz: f32,
    #[serde(default = "default_noise_lp")]
    pub lowpass_hz: f32,
    #[serde(default = "default_noise_level")]
    pub level: f32,
}

impl From<NoiseModule> for NoiseModuleDto {
    fn from(m: NoiseModule) -> Self {
        Self {
            color: m.color.into(),
            highpass_hz: m.highpass_hz,
            lowpass_hz: m.lowpass_hz,
            level: m.level,
        }
    }
}

impl From<NoiseModuleDto> for NoiseModule {
    fn from(dto: NoiseModuleDto) -> Self {
        Self {
            color: dto.color.into_inner(),
            highpass_hz: dto.highpass_hz,
            lowpass_hz: dto.lowpass_hz,
            level: dto.level,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvModuleDto {
    #[serde(default)]
    pub mode: ChoiceDto<EnvMode>,
    #[serde(default = "default_env_attack")]
    pub attack_ms: f32,
    #[serde(default)]
    pub hold_ms: f32,
    #[serde(default = "default_env_decay")]
    pub decay_ms: f32,
    #[serde(default = "default_env_sustain")]
    pub sustain: f32,
    #[serde(default = "default_env_release")]
    pub release_ms: f32,
    #[serde(default)]
    pub trigger_mode: ChoiceDto<TriggerMode>,
    #[serde(default)]
    pub delay_ms: f32,
    #[serde(default = "default_one_u8")]
    pub bursts: u8,
    #[serde(default = "default_burst_spacing")]
    pub burst_spacing_ms: f32,
}

impl From<EnvModule> for EnvModuleDto {
    fn from(m: EnvModule) -> Self {
        Self {
            mode: m.mode.into(),
            attack_ms: m.attack_ms,
            hold_ms: m.hold_ms,
            decay_ms: m.decay_ms,
            sustain: m.sustain,
            release_ms: m.release_ms,
            trigger_mode: m.trigger_mode.into(),
            delay_ms: m.delay_ms,
            bursts: m.bursts,
            burst_spacing_ms: m.burst_spacing_ms,
        }
    }
}

impl From<EnvModuleDto> for EnvModule {
    fn from(dto: EnvModuleDto) -> Self {
        Self {
            mode: dto.mode.into_inner(),
            attack_ms: dto.attack_ms,
            hold_ms: dto.hold_ms,
            decay_ms: dto.decay_ms,
            sustain: dto.sustain,
            release_ms: dto.release_ms,
            trigger_mode: dto.trigger_mode.into_inner(),
            delay_ms: dto.delay_ms,
            bursts: dto.bursts,
            burst_spacing_ms: dto.burst_spacing_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LfoModuleDto {
    #[serde(default)]
    pub shape: ChoiceDto<LfoShape>,
    #[serde(default = "default_lfo_rate")]
    pub rate_hz: f32,
    #[serde(default)]
    pub sync: bool,
    #[serde(default = "default_lfo_div")]
    pub division_steps: f32,
    #[serde(default = "default_true")]
    pub retrigger: bool,
    #[serde(default = "default_true")]
    pub bipolar: bool,
}

impl From<LfoModule> for LfoModuleDto {
    fn from(m: LfoModule) -> Self {
        Self {
            shape: m.shape.into(),
            rate_hz: m.rate_hz,
            sync: m.sync,
            division_steps: m.division_steps,
            retrigger: m.retrigger,
            bipolar: m.bipolar,
        }
    }
}

impl From<LfoModuleDto> for LfoModule {
    fn from(dto: LfoModuleDto) -> Self {
        Self {
            shape: dto.shape.into_inner(),
            rate_hz: dto.rate_hz,
            sync: dto.sync,
            division_steps: dto.division_steps,
            retrigger: dto.retrigger,
            bipolar: dto.bipolar,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterModuleDto {
    #[serde(default)]
    pub mode: ChoiceDto<FilterMode>,
    #[serde(default = "default_filter_cutoff")]
    pub cutoff_hz: f32,
    #[serde(default = "default_filter_res")]
    pub resonance: f32,
    #[serde(default)]
    pub drive: f32,
    #[serde(default)]
    pub key_tracking: f32,
    #[serde(default)]
    pub vel_amount: f32,
    #[serde(default = "default_one")]
    pub mix: f32,
}

impl From<FilterModule> for FilterModuleDto {
    fn from(m: FilterModule) -> Self {
        Self {
            mode: m.mode.into(),
            cutoff_hz: m.cutoff_hz,
            resonance: m.resonance,
            drive: m.drive,
            key_tracking: m.key_tracking,
            vel_amount: m.vel_amount,
            mix: m.mix,
        }
    }
}

impl From<FilterModuleDto> for FilterModule {
    fn from(dto: FilterModuleDto) -> Self {
        Self {
            mode: dto.mode.into_inner(),
            cutoff_hz: dto.cutoff_hz,
            resonance: dto.resonance,
            drive: dto.drive,
            key_tracking: dto.key_tracking,
            vel_amount: dto.vel_amount,
            mix: dto.mix,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VcaModuleDto {
    #[serde(default = "default_one")]
    pub gain: f32,
    #[serde(default)]
    pub bias: f32,
}

impl From<VcaModule> for VcaModuleDto {
    fn from(m: VcaModule) -> Self {
        Self {
            gain: m.gain,
            bias: m.bias,
        }
    }
}

impl From<VcaModuleDto> for VcaModule {
    fn from(dto: VcaModuleDto) -> Self {
        Self {
            gain: dto.gain,
            bias: dto.bias,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriveModuleDto {
    #[serde(default)]
    pub mode: ChoiceDto<DriveMode>,
    #[serde(default = "default_drive_amount")]
    pub drive: f32,
    #[serde(default)]
    pub asymmetry: f32,
    #[serde(default = "default_tone")]
    pub tone_hz: f32,
    #[serde(default)]
    pub output_db: f32,
    #[serde(default = "default_one")]
    pub mix: f32,
    #[serde(default)]
    pub dc_block: bool,
}

impl From<DriveModule> for DriveModuleDto {
    fn from(m: DriveModule) -> Self {
        Self {
            mode: m.mode.into(),
            drive: m.drive,
            asymmetry: m.asymmetry,
            tone_hz: m.tone_hz,
            output_db: m.output_db,
            mix: m.mix,
            dc_block: m.dc_block,
        }
    }
}

impl From<DriveModuleDto> for DriveModule {
    fn from(dto: DriveModuleDto) -> Self {
        Self {
            mode: dto.mode.into_inner(),
            drive: dto.drive,
            asymmetry: dto.asymmetry,
            tone_hz: dto.tone_hz,
            output_db: dto.output_db,
            mix: dto.mix,
            dc_block: dto.dc_block,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoFiModuleDto {
    #[serde(default = "default_lofi_bits")]
    pub bits: f32,
    #[serde(default = "default_lofi_rate")]
    pub rate_hz: f32,
    #[serde(default = "default_one")]
    pub mix: f32,
}

impl From<LoFiModule> for LoFiModuleDto {
    fn from(m: LoFiModule) -> Self {
        Self {
            bits: m.bits,
            rate_hz: m.rate_hz,
            mix: m.mix,
        }
    }
}

impl From<LoFiModuleDto> for LoFiModule {
    fn from(dto: LoFiModuleDto) -> Self {
        Self {
            bits: dto.bits,
            rate_hz: dto.rate_hz,
            mix: dto.mix,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResonatorModuleDto {
    #[serde(default)]
    pub mode: ChoiceDto<ResonatorMode>,
    #[serde(default)]
    pub pitch_tracking: ChoiceDto<PitchTracking>,
    #[serde(default)]
    pub tune_semitones: f32,
    #[serde(default)]
    pub fine_cents: f32,
    #[serde(default = "default_fixed_hz")]
    pub fixed_hz: f32,
    #[serde(default = "default_half")]
    pub structure: f32,
    #[serde(default = "default_resonator_decay")]
    pub decay_ms: f32,
    #[serde(default = "default_resonator_brightness")]
    pub brightness: f32,
    #[serde(default = "default_resonator_position")]
    pub position: f32,
    #[serde(default = "default_one")]
    pub mix: f32,
}

impl From<ResonatorModule> for ResonatorModuleDto {
    fn from(m: ResonatorModule) -> Self {
        Self {
            mode: m.mode.into(),
            pitch_tracking: m.pitch_tracking.into(),
            tune_semitones: m.tune_semitones,
            fine_cents: m.fine_cents,
            fixed_hz: m.fixed_hz,
            structure: m.structure,
            decay_ms: m.decay_ms,
            brightness: m.brightness,
            position: m.position,
            mix: m.mix,
        }
    }
}

impl From<ResonatorModuleDto> for ResonatorModule {
    fn from(dto: ResonatorModuleDto) -> Self {
        Self {
            mode: dto.mode.into_inner(),
            pitch_tracking: dto.pitch_tracking.into_inner(),
            tune_semitones: dto.tune_semitones,
            fine_cents: dto.fine_cents,
            fixed_hz: dto.fixed_hz,
            structure: dto.structure,
            decay_ms: dto.decay_ms,
            brightness: dto.brightness,
            position: dto.position,
            mix: dto.mix,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutModuleDto {
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub spread: f32,
    #[serde(default)]
    pub dc_block: bool,
}

impl From<OutModule> for OutModuleDto {
    fn from(m: OutModule) -> Self {
        Self {
            gain_db: m.gain_db,
            pan: m.pan,
            spread: m.spread,
            dc_block: m.dc_block,
        }
    }
}

impl From<OutModuleDto> for OutModule {
    fn from(dto: OutModuleDto) -> Self {
        Self {
            gain_db: dto.gain_db,
            pan: dto.pan,
            spread: dto.spread,
            dc_block: dto.dc_block,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModuleKindDto {
    Vco(VcoModuleDto),
    Sampler(SamplerModuleDto),
    Noise(NoiseModuleDto),
    Env(EnvModuleDto),
    Lfo(LfoModuleDto),
    Filter(FilterModuleDto),
    Vca(VcaModuleDto),
    Drive(DriveModuleDto),
    #[serde(rename = "lofi")]
    LoFi(LoFiModuleDto),
    Resonator(ResonatorModuleDto),
    Out(OutModuleDto),
}

impl From<&ModuleKind> for ModuleKindDto {
    fn from(kind: &ModuleKind) -> Self {
        match kind {
            ModuleKind::Vco(m) => Self::Vco((*m).into()),
            ModuleKind::Sampler(m) => Self::Sampler(m.into()),
            ModuleKind::Noise(m) => Self::Noise((*m).into()),
            ModuleKind::Env(m) => Self::Env((*m).into()),
            ModuleKind::Lfo(m) => Self::Lfo((*m).into()),
            ModuleKind::Filter(m) => Self::Filter((*m).into()),
            ModuleKind::Vca(m) => Self::Vca((*m).into()),
            ModuleKind::Drive(m) => Self::Drive((*m).into()),
            ModuleKind::LoFi(m) => Self::LoFi((*m).into()),
            ModuleKind::Resonator(m) => Self::Resonator((*m).into()),
            ModuleKind::Out(m) => Self::Out((*m).into()),
        }
    }
}

impl From<ModuleKindDto> for ModuleKind {
    fn from(dto: ModuleKindDto) -> Self {
        match dto {
            ModuleKindDto::Vco(m) => Self::Vco(m.into()),
            ModuleKindDto::Sampler(m) => Self::Sampler(m.into()),
            ModuleKindDto::Noise(m) => Self::Noise(m.into()),
            ModuleKindDto::Env(m) => Self::Env(m.into()),
            ModuleKindDto::Lfo(m) => Self::Lfo(m.into()),
            ModuleKindDto::Filter(m) => Self::Filter(m.into()),
            ModuleKindDto::Vca(m) => Self::Vca(m.into()),
            ModuleKindDto::Drive(m) => Self::Drive(m.into()),
            ModuleKindDto::LoFi(m) => Self::LoFi(m.into()),
            ModuleKindDto::Resonator(m) => Self::Resonator(m.into()),
            ModuleKindDto::Out(m) => Self::Out(m.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackModuleDto {
    pub id: u16,
    pub name: String,
    pub kind: ModuleKindDto,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bypassed: bool,
}

impl From<&RackModule> for RackModuleDto {
    fn from(m: &RackModule) -> Self {
        Self {
            id: m.id,
            name: m.name.clone(),
            kind: (&m.kind).into(),
            bypassed: m.bypassed,
        }
    }
}

impl From<RackModuleDto> for RackModule {
    fn from(dto: RackModuleDto) -> Self {
        Self {
            id: dto.id,
            name: dto.name,
            kind: dto.kind.into(),
            bypassed: dto.bypassed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackZoneDto {
    pub id: u16,
    pub name: String,
    pub low_midi: u8,
    pub high_midi: u8,
    pub root_midi: u8,
    #[serde(default)]
    pub low_vel: f32,
    #[serde(default = "default_one")]
    pub high_vel: f32,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choke_group: Option<u8>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub solo: bool,
    #[serde(default)]
    pub voice: VoiceSettingsDto,
    pub modules: Vec<RackModuleDto>,
    #[serde(default)]
    pub cables: Vec<PatchCableDto>,
}

impl From<&RackZone> for RackZoneDto {
    fn from(z: &RackZone) -> Self {
        Self {
            id: z.id,
            name: z.name.clone(),
            low_midi: z.low_midi,
            high_midi: z.high_midi,
            root_midi: z.root_midi,
            low_vel: z.low_vel,
            high_vel: z.high_vel,
            gain_db: z.gain_db,
            pan: z.pan,
            choke_group: z.choke_group,
            muted: z.muted,
            solo: z.solo,
            voice: z.voice.into(),
            modules: z.modules.iter().map(Into::into).collect(),
            cables: z.cables.iter().copied().map(Into::into).collect(),
        }
    }
}

impl From<RackZoneDto> for RackZone {
    fn from(dto: RackZoneDto) -> Self {
        Self {
            id: dto.id,
            name: dto.name,
            low_midi: dto.low_midi,
            high_midi: dto.high_midi,
            root_midi: dto.root_midi,
            low_vel: dto.low_vel,
            high_vel: dto.high_vel,
            gain_db: dto.gain_db,
            pan: dto.pan,
            choke_group: dto.choke_group,
            muted: dto.muted,
            solo: dto.solo,
            voice: dto.voice.into(),
            modules: dto.modules.into_iter().map(Into::into).collect(),
            cables: dto.cables.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackPatchDto {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kit_name: String,
    pub zones: Vec<RackZoneDto>,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub tune_semitones: f32,
    #[serde(default = "default_cutoff")]
    pub cutoff_hz: f32,
    #[serde(default)]
    pub resonance: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panel_pins: Vec<PanelPinDto>,
}

impl From<&RackPatch> for RackPatchDto {
    fn from(p: &RackPatch) -> Self {
        Self {
            kit_name: p.kit_name.clone(),
            zones: p.zones.iter().map(Into::into).collect(),
            gain_db: p.gain_db,
            pan: p.pan,
            tune_semitones: p.tune_semitones,
            cutoff_hz: p.cutoff_hz,
            resonance: p.resonance,
            panel_pins: p.panel_pins.iter().map(Into::into).collect(),
        }
    }
}

impl From<RackPatchDto> for RackPatch {
    fn from(dto: RackPatchDto) -> Self {
        Self {
            kit_name: dto.kit_name,
            zones: dto.zones.into_iter().map(Into::into).collect(),
            gain_db: dto.gain_db,
            pan: dto.pan,
            tune_semitones: dto.tune_semitones,
            cutoff_hz: dto.cutoff_hz,
            resonance: dto.resonance,
            panel_pins: dto.panel_pins.into_iter().map(Into::into).collect(),
        }
    }
}

// ─── Stereo Insert Effects, Sound Rack, Duck, LiveFlags ─────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DelayPatchDto {
    pub mode: ChoiceDto<DelayMode>,
    pub steps: f32,
    pub feedback: f32,
    #[serde(default = "default_tone")]
    pub tone_hz: f32,
    pub mix: f32,
}

impl From<DelayPatch> for DelayPatchDto {
    fn from(p: DelayPatch) -> Self {
        Self {
            mode: p.mode.into(),
            steps: p.steps,
            feedback: p.feedback,
            tone_hz: p.tone_hz,
            mix: p.mix,
        }
    }
}

impl From<DelayPatchDto> for DelayPatch {
    fn from(dto: DelayPatchDto) -> Self {
        Self {
            mode: dto.mode.into_inner(),
            steps: dto.steps,
            feedback: dto.feedback,
            tone_hz: dto.tone_hz,
            mix: dto.mix,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EqPatchDto {
    pub hpf_hz: f32,
    pub low_db: f32,
    pub mid_db: f32,
    pub mid_hz: f32,
    pub mid_q: f32,
    pub high_db: f32,
}

impl From<EqPatch> for EqPatchDto {
    fn from(p: EqPatch) -> Self {
        Self {
            hpf_hz: p.hpf_hz,
            low_db: p.low_db,
            mid_db: p.mid_db,
            mid_hz: p.mid_hz,
            mid_q: p.mid_q,
            high_db: p.high_db,
        }
    }
}

impl From<EqPatchDto> for EqPatch {
    fn from(dto: EqPatchDto) -> Self {
        Self {
            hpf_hz: dto.hpf_hz,
            low_db: dto.low_db,
            mid_db: dto.mid_db,
            mid_hz: dto.mid_hz,
            mid_q: dto.mid_q,
            high_db: dto.high_db,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChorusPatchDto {
    pub rate_hz: f32,
    pub depth: f32,
    pub width: f32,
    #[serde(default = "default_tone")]
    pub tone_hz: f32,
    pub mix: f32,
}

impl From<ChorusPatch> for ChorusPatchDto {
    fn from(p: ChorusPatch) -> Self {
        Self {
            rate_hz: p.rate_hz,
            depth: p.depth,
            width: p.width,
            tone_hz: p.tone_hz,
            mix: p.mix,
        }
    }
}

impl From<ChorusPatchDto> for ChorusPatch {
    fn from(dto: ChorusPatchDto) -> Self {
        Self {
            rate_hz: dto.rate_hz,
            depth: dto.depth,
            width: dto.width,
            tone_hz: dto.tone_hz,
            mix: dto.mix,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrivePatchDto {
    pub mode: ChoiceDto<DriveMode>,
    pub drive: f32,
    pub asymmetry: f32,
    pub tone_hz: f32,
    pub output_db: f32,
    pub mix: f32,
    #[serde(default)]
    pub dc_block: bool,
}

impl From<DrivePatch> for DrivePatchDto {
    fn from(p: DrivePatch) -> Self {
        Self {
            mode: p.mode.into(),
            drive: p.drive,
            asymmetry: p.asymmetry,
            tone_hz: p.tone_hz,
            output_db: p.output_db,
            mix: p.mix,
            dc_block: p.dc_block,
        }
    }
}

impl From<DrivePatchDto> for DrivePatch {
    fn from(dto: DrivePatchDto) -> Self {
        Self {
            mode: dto.mode.into_inner(),
            drive: dto.drive,
            asymmetry: dto.asymmetry,
            tone_hz: dto.tone_hz,
            output_db: dto.output_db,
            mix: dto.mix,
            dc_block: dto.dc_block,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReverbPatchDto {
    pub size: f32,
    pub decay_seconds: f32,
    pub damping_hz: f32,
    pub predelay_ms: f32,
    pub mix: f32,
    pub width: f32,
}

impl From<ReverbPatch> for ReverbPatchDto {
    fn from(p: ReverbPatch) -> Self {
        Self {
            size: p.size,
            decay_seconds: p.decay_seconds,
            damping_hz: p.damping_hz,
            predelay_ms: p.predelay_ms,
            mix: p.mix,
            width: p.width,
        }
    }
}

impl From<ReverbPatchDto> for ReverbPatch {
    fn from(dto: ReverbPatchDto) -> Self {
        Self {
            size: dto.size,
            decay_seconds: dto.decay_seconds,
            damping_hz: dto.damping_hz,
            predelay_ms: dto.predelay_ms,
            mix: dto.mix,
            width: dto.width,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterPatchDto {
    pub mode: ChoiceDto<FilterMode>,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub drive: f32,
    pub mix: f32,
    pub env_pattern: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_node_id: Option<u64>,
    pub env_amount: f32,
    pub env_decay_ms: f32,
}

impl From<FilterPatch> for FilterPatchDto {
    fn from(p: FilterPatch) -> Self {
        Self {
            mode: p.mode.into(),
            cutoff_hz: p.cutoff_hz,
            resonance: p.resonance,
            drive: p.drive,
            mix: p.mix,
            env_pattern: p.env_pattern,
            env_node_id: p.env_node_id,
            env_amount: p.env_amount,
            env_decay_ms: p.env_decay_ms,
        }
    }
}

impl From<FilterPatchDto> for FilterPatch {
    fn from(dto: FilterPatchDto) -> Self {
        Self {
            mode: dto.mode.into_inner(),
            cutoff_hz: dto.cutoff_hz,
            resonance: dto.resonance,
            drive: dto.drive,
            mix: dto.mix,
            env_pattern: dto.env_pattern,
            env_node_id: dto.env_node_id,
            env_amount: dto.env_amount,
            env_decay_ms: dto.env_decay_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompressorPatchDto {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
    pub mix: f32,
}

impl From<CompressorPatch> for CompressorPatchDto {
    fn from(p: CompressorPatch) -> Self {
        Self {
            threshold_db: p.threshold_db,
            ratio: p.ratio,
            attack_ms: p.attack_ms,
            release_ms: p.release_ms,
            makeup_db: p.makeup_db,
            mix: p.mix,
        }
    }
}

impl From<CompressorPatchDto> for CompressorPatch {
    fn from(dto: CompressorPatchDto) -> Self {
        Self {
            threshold_db: dto.threshold_db,
            ratio: dto.ratio,
            attack_ms: dto.attack_ms,
            release_ms: dto.release_ms,
            makeup_db: dto.makeup_db,
            mix: dto.mix,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimiterPatchDto {
    pub ceiling_db: f32,
    pub input_drive_db: f32,
    pub release_ms: f32,
    pub mix: f32,
}

impl From<LimiterPatch> for LimiterPatchDto {
    fn from(p: LimiterPatch) -> Self {
        Self {
            ceiling_db: p.ceiling_db,
            input_drive_db: p.input_drive_db,
            release_ms: p.release_ms,
            mix: p.mix,
        }
    }
}

impl From<LimiterPatchDto> for LimiterPatch {
    fn from(dto: LimiterPatchDto) -> Self {
        Self {
            ceiling_db: dto.ceiling_db,
            input_drive_db: dto.input_drive_db,
            release_ms: dto.release_ms,
            mix: dto.mix,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "patch",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum EffectKindDto {
    Delay(DelayPatchDto),
    Reverb(ReverbPatchDto),
    Eq(EqPatchDto),
    Chorus(ChorusPatchDto),
    Drive(DrivePatchDto),
    Filter(FilterPatchDto),
    Compressor(CompressorPatchDto),
    Limiter(LimiterPatchDto),
}

impl From<EffectKind> for EffectKindDto {
    fn from(k: EffectKind) -> Self {
        match k {
            EffectKind::Delay(p) => Self::Delay(p.into()),
            EffectKind::Reverb(p) => Self::Reverb(p.into()),
            EffectKind::Eq(p) => Self::Eq(p.into()),
            EffectKind::Chorus(p) => Self::Chorus(p.into()),
            EffectKind::Drive(p) => Self::Drive(p.into()),
            EffectKind::Filter(p) => Self::Filter(p.into()),
            EffectKind::Compressor(p) => Self::Compressor(p.into()),
            EffectKind::Limiter(p) => Self::Limiter(p.into()),
        }
    }
}

impl From<EffectKindDto> for EffectKind {
    fn from(dto: EffectKindDto) -> Self {
        match dto {
            EffectKindDto::Delay(p) => Self::Delay(p.into()),
            EffectKindDto::Reverb(p) => Self::Reverb(p.into()),
            EffectKindDto::Eq(p) => Self::Eq(p.into()),
            EffectKindDto::Chorus(p) => Self::Chorus(p.into()),
            EffectKindDto::Drive(p) => Self::Drive(p.into()),
            EffectKindDto::Filter(p) => Self::Filter(p.into()),
            EffectKindDto::Compressor(p) => Self::Compressor(p.into()),
            EffectKindDto::Limiter(p) => Self::Limiter(p.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectDeviceDto {
    pub id: u64,
    pub name: String,
    pub bypassed: bool,
    pub kind: EffectKindDto,
}

impl From<&EffectDevice> for EffectDeviceDto {
    fn from(d: &EffectDevice) -> Self {
        Self {
            id: d.id,
            name: d.name.clone(),
            bypassed: d.bypassed,
            kind: d.kind.into(),
        }
    }
}

impl From<EffectDeviceDto> for EffectDevice {
    fn from(dto: EffectDeviceDto) -> Self {
        Self {
            id: dto.id,
            name: dto.name,
            bypassed: dto.bypassed,
            kind: dto.kind.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackSendDto {
    pub target: u64,
    pub amount: f32,
}

impl From<&RackSend> for RackSendDto {
    fn from(s: &RackSend) -> Self {
        Self {
            target: s.target,
            amount: s.amount,
        }
    }
}

impl From<RackSendDto> for RackSend {
    fn from(dto: RackSendDto) -> Self {
        Self {
            target: dto.target,
            amount: dto.amount,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RackModKindDto {
    Lfo(LfoModuleDto),
    Env(EnvModuleDto),
}

impl From<RackModKind> for RackModKindDto {
    fn from(k: RackModKind) -> Self {
        match k {
            RackModKind::Lfo(m) => Self::Lfo(m.into()),
            RackModKind::Env(m) => Self::Env(m.into()),
        }
    }
}

impl From<RackModKindDto> for RackModKind {
    fn from(dto: RackModKindDto) -> Self {
        match dto {
            RackModKindDto::Lfo(m) => Self::Lfo(m.into()),
            RackModKindDto::Env(m) => Self::Env(m.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackModulatorDto {
    pub id: u16,
    pub name: String,
    pub kind: RackModKindDto,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bypassed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_lane: Option<u64>,
}

impl From<&RackModulator> for RackModulatorDto {
    fn from(m: &RackModulator) -> Self {
        Self {
            id: m.id,
            name: m.name.clone(),
            kind: m.kind.into(),
            bypassed: m.bypassed,
            trigger_lane: m.trigger_lane,
        }
    }
}

impl From<RackModulatorDto> for RackModulator {
    fn from(dto: RackModulatorDto) -> Self {
        Self {
            id: dto.id,
            name: dto.name,
            kind: dto.kind.into(),
            bypassed: dto.bypassed,
            trigger_lane: dto.trigger_lane,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
pub enum RackModTargetDto {
    Out { param: ChoiceDto<OutParam> },
    Send { target: u64 },
    Effect { device: u64, param: EffectParamDto },
}

impl From<RackModTarget> for RackModTargetDto {
    fn from(t: RackModTarget) -> Self {
        match t {
            RackModTarget::Out { param } => Self::Out {
                param: param.into(),
            },
            RackModTarget::Send { target } => Self::Send { target },
            RackModTarget::Effect { device, param } => Self::Effect {
                device,
                param: param.into(),
            },
        }
    }
}

impl From<RackModTargetDto> for RackModTarget {
    fn from(dto: RackModTargetDto) -> Self {
        match dto {
            RackModTargetDto::Out { param } => Self::Out {
                param: param.into_inner(),
            },
            RackModTargetDto::Send { target } => Self::Send { target },
            RackModTargetDto::Effect { device, param } => Self::Effect {
                device,
                param: param.into(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackModLinkDto {
    pub id: u16,
    pub from_mod: u16,
    pub target: RackModTargetDto,
    pub amount: f32,
}

impl From<RackModLink> for RackModLinkDto {
    fn from(l: RackModLink) -> Self {
        Self {
            id: l.id,
            from_mod: l.from_mod,
            target: l.target.into(),
            amount: l.amount,
        }
    }
}

impl From<RackModLinkDto> for RackModLink {
    fn from(dto: RackModLinkDto) -> Self {
        Self {
            id: dto.id,
            from_mod: dto.from_mod,
            target: dto.target.into(),
            amount: dto.amount,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutStripDto {
    pub gain: f32,
    pub pan: f32,
    #[serde(
        default = "default_out_target",
        skip_serializing_if = "RackRefDto::is_master"
    )]
    pub output: RackRefDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<RackSendDto>,
}

impl Default for OutStripDto {
    fn default() -> Self {
        (&OutStrip::default()).into()
    }
}

impl From<&OutStrip> for OutStripDto {
    fn from(o: &OutStrip) -> Self {
        Self {
            gain: o.gain,
            pan: o.pan,
            output: o.output.into(),
            sends: o.sends.iter().map(Into::into).collect(),
        }
    }
}

impl From<OutStripDto> for OutStrip {
    fn from(dto: OutStripDto) -> Self {
        Self {
            gain: dto.gain,
            pan: dto.pan,
            output: dto.output.into(),
            sends: dto.sends.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackDto {
    pub id: u64,
    pub name: String,
    pub role: ChoiceDto<RackRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<RackPatchDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<EffectDeviceDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modulators: Vec<RackModulatorDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mod_links: Vec<RackModLinkDto>,
    #[serde(default)]
    pub out: OutStripDto,
}

impl From<&Rack> for RackDto {
    fn from(r: &Rack) -> Self {
        Self {
            id: r.id,
            name: r.name.clone(),
            role: r.role().into(),
            voice: r.voice_patch().map(Into::into),
            chain: r.chain.iter().map(Into::into).collect(),
            modulators: r.modulators.iter().map(Into::into).collect(),
            mod_links: r.mod_links.iter().copied().map(Into::into).collect(),
            out: (&r.out).into(),
        }
    }
}

impl TryFrom<RackDto> for Rack {
    type Error = anyhow::Error;

    fn try_from(dto: RackDto) -> anyhow::Result<Self> {
        let mut rack = match (dto.role.into_inner(), dto.voice) {
            (RackRole::Voice, Some(voice)) => Rack::voice(dto.id, dto.name, voice.into()),
            (RackRole::Voice, None) => {
                anyhow::bail!("Voice Rack '{}' must have a voice patch", dto.name)
            }
            (RackRole::Bus, None) => Rack::bus(dto.id, dto.name),
            (RackRole::Return, None) => Rack::return_rack(dto.id, dto.name),
            (RackRole::Master, None) => {
                anyhow::ensure!(dto.id == 0, "Master rack must have id 0");
                let mut master = Rack::master();
                master.name = dto.name;
                master
            }
            (role, Some(_)) => anyhow::bail!(
                "{} Rack '{}' cannot have a voice patch",
                role.label(),
                dto.name
            ),
        };
        rack.chain = dto.chain.into_iter().map(Into::into).collect();
        rack.modulators = dto.modulators.into_iter().map(Into::into).collect();
        rack.mod_links = dto.mod_links.into_iter().map(Into::into).collect();
        rack.out = dto.out.into();
        Ok(rack)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DuckDto {
    pub id: u64,
    pub name: String,
    pub source_lane: u64,
    pub target: RackRefDto,
    pub depth: f32,
    pub recovery_ms: f32,
}

impl From<&Duck> for DuckDto {
    fn from(d: &Duck) -> Self {
        Self {
            id: d.id,
            name: d.name.clone(),
            source_lane: d.source_lane,
            target: d.target.into(),
            depth: d.depth,
            recovery_ms: d.recovery_ms,
        }
    }
}

impl From<DuckDto> for Duck {
    fn from(dto: DuckDto) -> Self {
        Self {
            id: dto.id,
            name: dto.name,
            source_lane: dto.source_lane,
            target: dto.target.into(),
            depth: dto.depth,
            recovery_ms: dto.recovery_ms,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveFlagsDto {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub muted_lanes: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub solo_lanes: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub muted_racks: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub solo_racks: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub master_muted: bool,
}

impl LiveFlagsDto {
    pub fn is_empty(&self) -> bool {
        self.muted_lanes.is_empty()
            && self.solo_lanes.is_empty()
            && self.muted_racks.is_empty()
            && self.solo_racks.is_empty()
            && !self.master_muted
    }
}

impl From<&LiveFlags> for LiveFlagsDto {
    fn from(f: &LiveFlags) -> Self {
        Self {
            muted_lanes: f.muted_lanes.clone(),
            solo_lanes: f.solo_lanes.clone(),
            muted_racks: f.muted_racks.clone(),
            solo_racks: f.solo_racks.clone(),
            master_muted: f.master_muted,
        }
    }
}

impl From<LiveFlagsDto> for LiveFlags {
    fn from(dto: LiveFlagsDto) -> Self {
        Self {
            muted_lanes: dto.muted_lanes,
            solo_lanes: dto.solo_lanes,
            muted_racks: dto.muted_racks,
            solo_racks: dto.solo_racks,
            master_muted: dto.master_muted,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackPresetDto {
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub patch: RackPatchDto,
}

impl From<&RackPreset> for RackPresetDto {
    fn from(p: &RackPreset) -> Self {
        Self {
            version: p.version,
            name: p.name.clone(),
            category: p.category.clone(),
            patch: (&p.patch).into(),
        }
    }
}

impl From<RackPresetDto> for RackPreset {
    fn from(dto: RackPresetDto) -> Self {
        Self {
            version: dto.version,
            name: dto.name,
            category: dto.category,
            patch: dto.patch.into(),
        }
    }
}
