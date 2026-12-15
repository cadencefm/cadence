//! Strongly-typed ReBirth RB-338 song representation shared by both binary parsers.
//!
//! Every range-constrained quantity (knob position, pattern slot, step length, delay step
//! count, track position, voice selector, routing target) is established when bytes are
//! parsed so downstream conversion works only with valid values.

use crate::Version;
use cadence_music::tempo::MAX_BARS;
use std::collections::BTreeMap;

/// ReBirth hardware patterns are 16 sixteenth-note steps per 4/4 bar.
pub(crate) const STEPS_PER_BAR: usize = 16;

/// Hardware pattern slots per ReBirth device (`A1..D8`).
pub(crate) const PATTERN_COUNT: usize = 32;

/// `GLOB` loop marker tick resolution (768 ticks per 4/4 bar).
pub(crate) const TICKS_PER_BAR: u32 = 768;

/// Automation event resolution (32nd notes: 32 positions per bar, 2 per 16th-note step).
pub(crate) const POS_PER_BAR: u32 = 32;

/// Upper bound on automation event positions (1000 bars × 32 positions/bar).
pub(crate) const MAX_POS: u32 = 32_000;

/// Maximum ReBirth song bars represented in Cadence.
const MAX_SONG_BARS: usize = MAX_BARS;

/// A ReBirth 7-bit knob position, guaranteed within `0..=127`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Knob(u8);

impl Knob {
    pub(crate) const ZERO: Self = Self(0);
    pub(crate) const CENTER: Self = Self(64);
    pub(crate) const MAX: Self = Self(127);

    #[inline]
    pub(crate) const fn clamped(raw: u8) -> Self {
        Self(if raw > 127 { 127 } else { raw })
    }

    #[inline]
    pub(crate) const fn try_new(raw: u8) -> Option<Self> {
        if raw <= 127 {
            Some(Self(raw))
        } else {
            None
        }
    }

    /// Pre-4.2 IFF 808 tom tuning byte transform (`(v / 2) + 32`).
    #[inline]
    pub(crate) const fn from_pre_42_tom(raw: u8) -> Self {
        Self::clamped((raw / 2).saturating_add(32))
    }

    /// ReBirth 1.x signed 808 tom tuning byte transform (`(raw as i8) / 2 + 64`).
    #[inline]
    pub(crate) const fn from_1x_signed_tom(raw: u8) -> Self {
        let signed = (raw as i8) as i16;
        let shifted = (signed / 2) + 64;
        if shifted <= 0 {
            Self::ZERO
        } else if shifted >= 127 {
            Self::MAX
        } else {
            Self(shifted as u8)
        }
    }

    #[inline]
    pub(crate) const fn get(self) -> u8 {
        self.0
    }

    #[inline]
    pub(crate) fn unit(self) -> f32 {
        f32::from(self.0) / 127.0
    }
}

/// A ReBirth pattern bank slot (`A1..D8`), guaranteed within `0..=31`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PatternSlot(u8);

impl PatternSlot {
    pub(crate) const FIRST: Self = Self(0);

    #[inline]
    pub(crate) const fn clamped(raw: u8) -> Self {
        Self(if raw >= PATTERN_COUNT as u8 {
            (PATTERN_COUNT - 1) as u8
        } else {
            raw
        })
    }

    #[inline]
    pub(crate) const fn try_new(raw: u8) -> Option<Self> {
        if raw < PATTERN_COUNT as u8 {
            Some(Self(raw))
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }

    pub(crate) fn label(self) -> String {
        let bank = (b'A' + (self.0 / 8)) as char;
        let slot = (self.0 % 8) + 1;
        format!("{bank}{slot}")
    }
}

/// Pattern step count, guaranteed within `1..=16`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StepCount(u8);

impl StepCount {
    pub(crate) const FULL: Self = Self(16);

    #[inline]
    pub(crate) const fn clamped(raw: u8) -> Self {
        if raw < 1 {
            Self(1)
        } else if raw > 16 {
            Self(16)
        } else {
            Self(raw)
        }
    }

    #[inline]
    pub(crate) const fn len(self) -> usize {
        self.0 as usize
    }

    #[inline]
    pub(crate) const fn get(self) -> u8 {
        self.0
    }
}

impl Default for StepCount {
    fn default() -> Self {
        Self::FULL
    }
}

/// TB-303 step pitch offset within an octave, guaranteed within `0..=12`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct NoteOffset(u8);

impl NoteOffset {
    #[inline]
    pub(crate) const fn clamped(raw: u8) -> Self {
        Self(if raw > 12 { 12 } else { raw })
    }

    #[inline]
    pub(crate) const fn get(self) -> u8 {
        self.0
    }
}

/// ReBirth Delay step count, guaranteed within `1..=32`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct DelaySteps(u8);

impl DelaySteps {
    pub(crate) const DEFAULT: Self = Self(3);

    #[inline]
    pub(crate) const fn clamped(raw: u8) -> Self {
        if raw < 1 {
            Self(1)
        } else if raw > 32 {
            Self(32)
        } else {
            Self(raw)
        }
    }

    #[inline]
    pub(crate) const fn try_new(raw: u8) -> Option<Self> {
        if raw >= 1 && raw <= 32 {
            Some(Self(raw))
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn get(self) -> u8 {
        self.0
    }
}

impl Default for DelaySteps {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Automation event position in 32nd-note ticks, guaranteed strictly less than [`MAX_POS`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TrackPos(u32);

impl TrackPos {
    #[inline]
    pub(crate) const fn try_new(pos: u32) -> Option<Self> {
        if pos < MAX_POS {
            Some(Self(pos))
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn get(self) -> u32 {
        self.0
    }

    /// 16th-note step at which this 32nd-note event takes effect (`step <= s <=> pos <= 2*s`).
    #[inline]
    pub(crate) const fn step(self) -> u32 {
        self.0.div_ceil(2)
    }

    /// Bar index containing this event (`0`-based).
    #[inline]
    pub(crate) const fn bar(self) -> usize {
        (self.0 / POS_PER_BAR) as usize
    }
}

/// One timed event on a ReBirth automation track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Timed<E> {
    pub pos: TrackPos,
    pub event: E,
}

/// The four ReBirth mixer channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Channel {
    SynthA,
    SynthB,
    Drum808,
    Drum909,
}

impl Channel {
    pub(crate) const ALL: [Self; 4] = [Self::SynthA, Self::SynthB, Self::Drum808, Self::Drum909];
    pub(crate) const V1_CHANNELS: [Self; 3] = [Self::SynthA, Self::SynthB, Self::Drum808];

    #[inline]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::SynthA => 0,
            Self::SynthB => 1,
            Self::Drum808 => 2,
            Self::Drum909 => 3,
        }
    }

    #[inline]
    pub(crate) const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::SynthA),
            1 => Some(Self::SynthB),
            2 => Some(Self::Drum808),
            3 => Some(Self::Drum909),
            _ => None,
        }
    }

    #[inline]
    pub(crate) const fn is_synth(self) -> bool {
        matches!(self, Self::SynthA | Self::SynthB)
    }

    #[inline]
    pub(crate) const fn rack_name(self) -> &'static str {
        match self {
            Self::SynthA => "TB-303 A",
            Self::SynthB => "TB-303 B",
            Self::Drum808 => "TR-808",
            Self::Drum909 => "TR-909",
        }
    }

    #[inline]
    pub(crate) const fn prefix(self) -> &'static str {
        match self {
            Self::SynthA => "303A",
            Self::SynthB => "303B",
            Self::Drum808 => "808",
            Self::Drum909 => "909",
        }
    }
}

/// Delay time grid mode (`0` = eighth-note triplets, `1` = straight 16th notes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum DelayGrid {
    EighthTriplet,
    #[default]
    Sixteenth,
}

impl DelayGrid {
    #[inline]
    pub(crate) const fn from_flag(flag: u8) -> Self {
        if flag == 0 {
            Self::EighthTriplet
        } else {
            Self::Sixteenth
        }
    }
}

/// TB-303 oscillator waveform switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Waveform303 {
    #[default]
    Saw,
    Pulse,
}

impl Waveform303 {
    #[inline]
    pub(crate) const fn from_flag(flag: u8) -> Self {
        if flag == 0 {
            Self::Saw
        } else {
            Self::Pulse
        }
    }
}

/// PCF filter response switch (`0` = BandPass, `1` = LowPass).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum PcfMode {
    BandPass,
    #[default]
    LowPass,
}

impl PcfMode {
    #[inline]
    pub(crate) const fn from_flag(flag: u8) -> Self {
        if flag == 1 {
            Self::LowPass
        } else {
            Self::BandPass
        }
    }
}

/// Which mixer channel (if any) receives the shared Pattern Controlled Filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum PcfTarget {
    #[default]
    Off,
    Channel(Channel),
}

impl PcfTarget {
    #[inline]
    pub(crate) const fn from_v2_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Off),
            1 => Some(Self::Channel(Channel::SynthA)),
            2 => Some(Self::Channel(Channel::SynthB)),
            3 => Some(Self::Channel(Channel::Drum808)),
            4 => Some(Self::Channel(Channel::Drum909)),
            _ => None,
        }
    }

    #[inline]
    pub(crate) const fn from_v1_code(code: u8) -> Self {
        match code {
            0 => Self::Channel(Channel::SynthA),
            1 => Self::Channel(Channel::SynthB),
            2 => Self::Channel(Channel::Drum808),
            _ => Self::Off,
        }
    }
}

/// Which destination (if any) receives the shared Compressor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum CompTarget {
    #[default]
    Off,
    Master,
    Channel(Channel),
}

impl CompTarget {
    #[inline]
    pub(crate) const fn from_v2_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Off),
            1 => Some(Self::Master),
            2 => Some(Self::Channel(Channel::SynthA)),
            3 => Some(Self::Channel(Channel::SynthB)),
            4 => Some(Self::Channel(Channel::Drum808)),
            5 => Some(Self::Channel(Channel::Drum909)),
            _ => None,
        }
    }
}

/// The five TR-808 alternate-voice selector switches (`LT/LC`, `MT/MC`, `HT/HC`, `RS/CL`, `CP/MA`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Selector808 {
    LowTom,
    MidTom,
    HighTom,
    Rimshot,
    Clap,
}

impl Selector808 {
    pub(crate) const ALL: [Self; 5] = [
        Self::LowTom,
        Self::MidTom,
        Self::HighTom,
        Self::Rimshot,
        Self::Clap,
    ];

    #[inline]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::LowTom => 0,
            Self::MidTom => 1,
            Self::HighTom => 2,
            Self::Rimshot => 3,
            Self::Clap => 4,
        }
    }

    /// Pattern voice column index (`0..11`) governed by this selector.
    #[inline]
    pub(crate) const fn pattern_voice(self) -> usize {
        match self {
            Self::LowTom => 2,  // LT
            Self::MidTom => 3,  // MT
            Self::HighTom => 4, // HT
            Self::Rimshot => 5, // RS
            Self::Clap => 6,    // CP
        }
    }
}

/// TR-808 voice selector position (`0` UP = Alt `LC/MC/HC/CL/MA`, non-zero DN = Primary `LT/MT/HT/RS/CP`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum SelectorChoice {
    #[default]
    Alt,
    Primary,
}

impl SelectorChoice {
    #[inline]
    pub(crate) const fn from_flag(flag: u8) -> Self {
        if flag == 0 {
            Self::Alt
        } else {
            Self::Primary
        }
    }
}

/// Continuous TB-303 front-panel knobs (`0..=127`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tb303Knob {
    Tune,
    Cutoff,
    Resonance,
    EnvMod,
    Decay,
    Accent,
}

/// Continuous TR-808 front-panel voice knobs (`0..=127`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tr808Knob {
    BdLevel,
    BdTone,
    BdDecay,
    SdLevel,
    SdTone,
    SdSnappy,
    LtLevel,
    LtTune,
    MtLevel,
    MtTune,
    HtLevel,
    HtTune,
    RsLevel,
    CpLevel,
    CbLevel,
    CyLevel,
    CyTone,
    CyDecay,
    OhLevel,
    OhDecay,
    ChLevel,
}

impl Tr808Knob {
    pub(crate) const COUNT: usize = 21;

    #[inline]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::BdLevel => 0,
            Self::BdTone => 1,
            Self::BdDecay => 2,
            Self::SdLevel => 3,
            Self::SdTone => 4,
            Self::SdSnappy => 5,
            Self::LtLevel => 6,
            Self::LtTune => 7,
            Self::MtLevel => 8,
            Self::MtTune => 9,
            Self::HtLevel => 10,
            Self::HtTune => 11,
            Self::RsLevel => 12,
            Self::CpLevel => 13,
            Self::CbLevel => 14,
            Self::CyLevel => 15,
            Self::CyTone => 16,
            Self::CyDecay => 17,
            Self::OhLevel => 18,
            Self::OhDecay => 19,
            Self::ChLevel => 20,
        }
    }
}

/// Continuous TR-909 front-panel voice knobs (`0..=127`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tr909Knob {
    BdLevel,
    BdTune,
    BdAttack,
    BdDecay,
    SdLevel,
    SdTune,
    SdTone,
    SdSnappy,
    LtLevel,
    LtTune,
    LtDecay,
    MtLevel,
    MtTune,
    MtDecay,
    HtLevel,
    HtTune,
    HtDecay,
    RsLevel,
    CpLevel,
    HhLevel,
    ChDecay,
    OhDecay,
    CrLevel,
    CrTune,
    RdLevel,
    RdTune,
}

impl Tr909Knob {
    pub(crate) const COUNT: usize = 26;

    #[inline]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::BdLevel => 0,
            Self::BdTune => 1,
            Self::BdAttack => 2,
            Self::BdDecay => 3,
            Self::SdLevel => 4,
            Self::SdTune => 5,
            Self::SdTone => 6,
            Self::SdSnappy => 7,
            Self::LtLevel => 8,
            Self::LtTune => 9,
            Self::LtDecay => 10,
            Self::MtLevel => 11,
            Self::MtTune => 12,
            Self::MtDecay => 13,
            Self::HtLevel => 14,
            Self::HtTune => 15,
            Self::HtDecay => 16,
            Self::RsLevel => 17,
            Self::CpLevel => 18,
            Self::HhLevel => 19,
            Self::ChDecay => 20,
            Self::OhDecay => 21,
            Self::CrLevel => 22,
            Self::CrTune => 23,
            Self::RdLevel => 24,
            Self::RdTune => 25,
        }
    }
}

/// One step of a TB-303 pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tb303Step {
    pub note: NoteOffset,
    pub slide: bool,
    pub accent: bool,
    pub up: bool,
    pub down: bool,
    pub rest: bool,
}

impl Default for Tb303Step {
    fn default() -> Self {
        Self {
            note: NoteOffset::clamped(0),
            slide: false,
            accent: false,
            up: false,
            down: false,
            rest: true,
        }
    }
}

/// One TB-303 pattern (1..=16 steps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tb303Pattern {
    pub shuffle: bool,
    pub length: StepCount,
    pub steps: [Tb303Step; 16],
}

impl Default for Tb303Pattern {
    fn default() -> Self {
        Self {
            shuffle: false,
            length: StepCount::FULL,
            steps: [Tb303Step::default(); 16],
        }
    }
}

/// Initial TB-303 panel state and its 32-slot pattern bank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tb303Device {
    pub enabled: bool,
    pub pattern: PatternSlot,
    pub tune: Knob,
    pub cutoff: Knob,
    pub resonance: Knob,
    pub env_mod: Knob,
    pub decay: Knob,
    pub accent: Knob,
    pub waveform: Waveform303,
    pub patterns: Box<[Tb303Pattern; PATTERN_COUNT]>,
}

impl Tb303Device {
    #[inline]
    pub(crate) const fn knob(&self, knob: Tb303Knob) -> Knob {
        match knob {
            Tb303Knob::Tune => self.tune,
            Tb303Knob::Cutoff => self.cutoff,
            Tb303Knob::Resonance => self.resonance,
            Tb303Knob::EnvMod => self.env_mod,
            Tb303Knob::Decay => self.decay,
            Tb303Knob::Accent => self.accent,
        }
    }

    #[inline]
    pub(crate) fn pattern(&self, slot: PatternSlot) -> &Tb303Pattern {
        let [first, ..] = self.patterns.as_ref();
        self.patterns.get(slot.index()).unwrap_or(first)
    }
}

impl Default for Tb303Device {
    fn default() -> Self {
        Self {
            enabled: true,
            pattern: PatternSlot::FIRST,
            tune: Knob::CENTER,
            cutoff: Knob::clamped(20),
            resonance: Knob::clamped(90),
            env_mod: Knob::clamped(20),
            decay: Knob::clamped(100),
            accent: Knob::CENTER,
            waveform: Waveform303::Saw,
            patterns: Box::new(std::array::from_fn(|_| Tb303Pattern::default())),
        }
    }
}

/// One voice trigger in a TR-808 step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DrumHit808 {
    #[default]
    Rest,
    Hit,
}

impl DrumHit808 {
    #[inline]
    pub(crate) const fn from_flag(raw: u8) -> Self {
        if raw == 0 {
            Self::Rest
        } else {
            Self::Hit
        }
    }

    #[inline]
    pub(crate) const fn is_hit(self) -> bool {
        matches!(self, Self::Hit)
    }
}

/// One step of a TR-808 pattern: global accent plus 11 voices in ReBirth order
/// (`BD, SD, LT, MT, HT, RS, CP, CB, CY, OH, CH`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tr808Step {
    pub accent: bool,
    pub voices: [DrumHit808; 11],
}

/// One TR-808 pattern (1..=16 steps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tr808Pattern {
    pub shuffle: bool,
    pub length: StepCount,
    pub steps: [Tr808Step; 16],
}

impl Default for Tr808Pattern {
    fn default() -> Self {
        Self {
            shuffle: false,
            length: StepCount::FULL,
            steps: [Tr808Step::default(); 16],
        }
    }
}

/// Initial TR-808 panel state and its 32-slot pattern bank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tr808Device {
    pub enabled: bool,
    pub pattern: PatternSlot,
    pub accent: Knob,
    pub selectors: [SelectorChoice; 5],
    pub knobs: [Knob; Tr808Knob::COUNT],
    pub patterns: Box<[Tr808Pattern; PATTERN_COUNT]>,
}

impl Tr808Device {
    #[inline]
    pub(crate) fn knob(&self, knob: Tr808Knob) -> Knob {
        self.knobs.get(knob.index()).copied().unwrap_or(Knob::CENTER)
    }

    #[inline]
    pub(crate) fn set_knob(&mut self, knob: Tr808Knob, val: Knob) {
        if let Some(slot) = self.knobs.get_mut(knob.index()) {
            *slot = val;
        }
    }

    #[inline]
    pub(crate) fn selector(&self, sel: Selector808) -> SelectorChoice {
        self.selectors
            .get(sel.index())
            .copied()
            .unwrap_or(SelectorChoice::Alt)
    }

    #[inline]
    pub(crate) fn set_selector(&mut self, sel: Selector808, choice: SelectorChoice) {
        if let Some(slot) = self.selectors.get_mut(sel.index()) {
            *slot = choice;
        }
    }

    #[inline]
    pub(crate) fn pattern(&self, slot: PatternSlot) -> &Tr808Pattern {
        let [first, ..] = self.patterns.as_ref();
        self.patterns.get(slot.index()).unwrap_or(first)
    }
}

impl Default for Tr808Device {
    fn default() -> Self {
        let mut dev = Self {
            enabled: true,
            pattern: PatternSlot::FIRST,
            accent: Knob::clamped(40),
            selectors: [SelectorChoice::Alt; 5],
            knobs: [Knob::clamped(100); Tr808Knob::COUNT],
            patterns: Box::new(std::array::from_fn(|_| Tr808Pattern::default())),
        };
        for knob in [
            Tr808Knob::BdTone,
            Tr808Knob::BdDecay,
            Tr808Knob::SdTone,
            Tr808Knob::SdSnappy,
            Tr808Knob::LtTune,
            Tr808Knob::MtTune,
            Tr808Knob::HtTune,
        ] {
            dev.set_knob(knob, Knob::CENTER);
        }
        dev.set_knob(Tr808Knob::CyTone, Knob::ZERO);
        dev
    }
}

/// One voice trigger in a TR-909 step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DrumHit909 {
    #[default]
    Rest,
    Normal,
    Accent,
    Flam,
}

impl DrumHit909 {
    #[inline]
    pub(crate) const fn from_byte(raw: u8) -> Self {
        match raw {
            0 => Self::Rest,
            1 => Self::Normal,
            2 => Self::Accent,
            _ => Self::Flam,
        }
    }

    #[inline]
    pub(crate) const fn is_hit(self) -> bool {
        !matches!(self, Self::Rest)
    }

    #[inline]
    pub(crate) const fn is_accent(self) -> bool {
        matches!(self, Self::Accent)
    }

    #[inline]
    pub(crate) const fn is_flam(self) -> bool {
        matches!(self, Self::Flam)
    }
}

/// One step of a TR-909 pattern: global accent plus 11 voices in ReBirth order
/// (`BD, SD, LT, MT, HT, RS, CP, CH, OH, CC, RC`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tr909Step {
    pub accent: bool,
    pub voices: [DrumHit909; 11],
}

/// One TR-909 pattern (1..=16 steps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tr909Pattern {
    pub shuffle: bool,
    pub length: StepCount,
    pub steps: [Tr909Step; 16],
}

impl Default for Tr909Pattern {
    fn default() -> Self {
        Self {
            shuffle: false,
            length: StepCount::FULL,
            steps: [Tr909Step::default(); 16],
        }
    }
}

/// Initial TR-909 panel state and its 32-slot pattern bank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tr909Device {
    pub enabled: bool,
    pub pattern: PatternSlot,
    pub accent: Knob,
    pub flam: Knob,
    pub knobs: [Knob; Tr909Knob::COUNT],
    pub patterns: Box<[Tr909Pattern; PATTERN_COUNT]>,
}

impl Tr909Device {
    #[inline]
    pub(crate) fn knob(&self, knob: Tr909Knob) -> Knob {
        self.knobs.get(knob.index()).copied().unwrap_or(Knob::CENTER)
    }

    #[inline]
    pub(crate) fn set_knob(&mut self, knob: Tr909Knob, val: Knob) {
        if let Some(slot) = self.knobs.get_mut(knob.index()) {
            *slot = val;
        }
    }

    #[inline]
    pub(crate) fn pattern(&self, slot: PatternSlot) -> &Tr909Pattern {
        let [first, ..] = self.patterns.as_ref();
        self.patterns.get(slot.index()).unwrap_or(first)
    }
}

impl Default for Tr909Device {
    fn default() -> Self {
        let mut dev = Self {
            enabled: true,
            pattern: PatternSlot::FIRST,
            accent: Knob::clamped(32),
            flam: Knob::CENTER,
            knobs: [Knob::clamped(100); Tr909Knob::COUNT],
            patterns: Box::new(std::array::from_fn(|_| Tr909Pattern::default())),
        };
        for k in [
            Tr909Knob::BdTune,
            Tr909Knob::BdAttack,
            Tr909Knob::SdTune,
            Tr909Knob::SdTone,
            Tr909Knob::SdSnappy,
            Tr909Knob::LtTune,
            Tr909Knob::MtTune,
            Tr909Knob::HtTune,
            Tr909Knob::CrTune,
            Tr909Knob::RdTune,
        ] {
            dev.set_knob(k, Knob::CENTER);
        }
        for k in [
            Tr909Knob::BdDecay,
            Tr909Knob::LtDecay,
            Tr909Knob::MtDecay,
            Tr909Knob::HtDecay,
            Tr909Knob::OhDecay,
        ] {
            dev.set_knob(k, Knob::MAX);
        }
        dev.set_knob(Tr909Knob::ChDecay, Knob::clamped(32));
        dev
    }
}

/// Initial state of one mixer strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MixerChannelInit {
    pub enabled: bool,
    pub level: Knob,
    pub pan: Knob,
    pub delay_send: Knob,
    pub dist_on: bool,
}

impl Default for MixerChannelInit {
    fn default() -> Self {
        Self {
            enabled: true,
            level: Knob::clamped(100),
            pan: Knob::CENTER,
            delay_send: Knob::ZERO,
            dist_on: false,
        }
    }
}

/// Initial mixer and shared-effect routing state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MixerInit {
    pub master_level: Knob,
    pub comp_target: CompTarget,
    pub pcf_target: PcfTarget,
    pub channels: [MixerChannelInit; 4],
}

impl MixerInit {
    #[inline]
    pub(crate) fn channel(&self, ch: Channel) -> MixerChannelInit {
        self.channels
            .get(ch.index())
            .copied()
            .unwrap_or_default()
    }
}

impl Default for MixerInit {
    fn default() -> Self {
        Self {
            master_level: Knob::clamped(100),
            comp_target: CompTarget::Off,
            pcf_target: PcfTarget::Off,
            channels: [MixerChannelInit::default(); 4],
        }
    }
}

/// Initial Delay unit state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DelayInit {
    pub enabled: bool,
    pub steps: DelaySteps,
    pub grid: DelayGrid,
    pub feedback: Knob,
    pub pan: Knob,
}

impl Default for DelayInit {
    fn default() -> Self {
        Self {
            enabled: true,
            steps: DelaySteps::DEFAULT,
            grid: DelayGrid::Sixteenth,
            feedback: Knob::clamped(80),
            pan: Knob::CENTER,
        }
    }
}

/// Initial Distortion unit state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DistInit {
    pub enabled: bool,
    pub amount: Knob,
    pub shape: Knob,
}

impl Default for DistInit {
    fn default() -> Self {
        Self {
            enabled: true,
            amount: Knob::clamped(70),
            shape: Knob::ZERO,
        }
    }
}

/// Initial Pattern Controlled Filter (PCF) state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PcfInit {
    pub enabled: bool,
    pub cutoff: Knob,
    pub resonance: Knob,
    pub env_amount: Knob,
    pub env_pattern: Knob,
    pub env_decay: Knob,
    pub mode: PcfMode,
}

impl Default for PcfInit {
    fn default() -> Self {
        Self {
            enabled: true,
            cutoff: Knob::clamped(70),
            resonance: Knob::CENTER,
            env_amount: Knob::clamped(40),
            env_pattern: Knob::clamped(24),
            env_decay: Knob::clamped(90),
            mode: PcfMode::LowPass,
        }
    }
}

/// Initial Compressor unit state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CompInit {
    pub enabled: bool,
    pub amount: Knob,
    pub threshold: Knob,
}

impl Default for CompInit {
    fn default() -> Self {
        Self {
            enabled: true,
            amount: Knob::clamped(70),
            threshold: Knob::CENTER,
        }
    }
}

/// Typed automation events on the Mixer track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MixerEvent {
    MasterLevel(Knob),
    CompTarget(CompTarget),
    PcfTarget(PcfTarget),
    ChannelEnable(Channel, bool),
    ChannelLevel(Channel, Knob),
    ChannelPan(Channel, Knob),
    ChannelSend(Channel, Knob),
    ChannelDist(Channel, bool),
}

/// Typed automation events on a TB-303 track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tb303Event {
    Enable(bool),
    Pattern(PatternSlot),
    Knob(Tb303Knob, Knob),
    Waveform(Waveform303),
}

/// Typed automation events on the TR-808 track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tr808Event {
    Enable(bool),
    Pattern(PatternSlot),
    Accent(Knob),
    Selector(Selector808, SelectorChoice),
    Knob(Tr808Knob, Knob),
}

/// Typed automation events on the TR-909 track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tr909Event {
    Enable(bool),
    Pattern(PatternSlot),
    Accent(Knob),
    Flam(Knob),
    Knob(Tr909Knob, Knob),
}

/// Typed automation events on the Delay track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DelayEvent {
    Enable(bool),
    Steps(DelaySteps),
    Grid(DelayGrid),
    Feedback(Knob),
    Pan(Knob),
}

/// Typed automation events on the Distortion track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DistEvent {
    Enable(bool),
    Amount(Knob),
    Shape(Knob),
}

/// Typed automation events on the PCF track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PcfEvent {
    Enable(bool),
    Cutoff(Knob),
    Resonance(Knob),
    EnvAmount(Knob),
    EnvPattern(Knob),
    EnvDecay(Knob),
    Mode(PcfMode),
}

/// Typed automation events on the Compressor track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompEvent {
    Enable(bool),
    Amount(Knob),
    Threshold(Knob),
}

/// All nine ReBirth Song Mode automation streams, stably sorted by [`TrackPos`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AutomationTracks {
    pub mixer: Vec<Timed<MixerEvent>>,
    pub tb303: [Vec<Timed<Tb303Event>>; 2],
    pub tr808: Vec<Timed<Tr808Event>>,
    pub tr909: Vec<Timed<Tr909Event>>,
    pub delay: Vec<Timed<DelayEvent>>,
    pub dist: Vec<Timed<DistEvent>>,
    pub pcf: Vec<Timed<PcfEvent>>,
    pub comp: Vec<Timed<CompEvent>>,
}

impl AutomationTracks {
    pub(crate) fn sort_all(&mut self) {
        self.mixer.sort_by_key(|ev| ev.pos);
        self.tb303[0].sort_by_key(|ev| ev.pos);
        self.tb303[1].sort_by_key(|ev| ev.pos);
        self.tr808.sort_by_key(|ev| ev.pos);
        self.tr909.sort_by_key(|ev| ev.pos);
        self.delay.sort_by_key(|ev| ev.pos);
        self.dist.sort_by_key(|ev| ev.pos);
        self.pcf.sort_by_key(|ev| ev.pos);
        self.comp.sort_by_key(|ev| ev.pos);
    }

    pub(crate) fn max_bar(&self) -> Option<usize> {
        fn last_bar<E>(events: &[Timed<E>]) -> Option<usize> {
            events.iter().map(|ev| ev.pos.bar() + 1).max()
        }
        [
            last_bar(&self.mixer),
            last_bar(&self.tb303[0]),
            last_bar(&self.tb303[1]),
            last_bar(&self.tr808),
            last_bar(&self.tr909),
            last_bar(&self.delay),
            last_bar(&self.dist),
            last_bar(&self.pcf),
            last_bar(&self.comp),
        ]
        .into_iter()
        .flatten()
        .max()
    }
}

/// A parsed ReBirth RB-338 song independent of container format (2.0 IFF or 1.x SMF).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RbsSong {
    pub version: Version,
    pub title: String,
    pub song_mode: bool,
    pub loop_on: bool,
    pub bpm_millis: u32,
    pub loop_start_bar: u32,
    pub loop_end_bar: u32,
    pub shuffle: Knob,
    pub vintage: bool,
    pub mixer: MixerInit,
    pub delay: DelayInit,
    pub dist: DistInit,
    pub pcf: PcfInit,
    pub comp: CompInit,
    pub tb303: [Tb303Device; 2],
    pub tr808: Tr808Device,
    /// Present on ReBirth 2.0 songs (`version.major >= 4`), absent on ReBirth 1.x songs.
    pub tr909: Option<Tr909Device>,
    pub tracks: AutomationTracks,
}

impl RbsSong {
    pub(crate) fn new_v2(version: Version) -> Self {
        Self {
            version,
            title: String::new(),
            song_mode: true,
            loop_on: true,
            bpm_millis: 120_000,
            loop_start_bar: 0,
            loop_end_bar: 4,
            shuffle: Knob::ZERO,
            vintage: false,
            mixer: MixerInit::default(),
            delay: DelayInit::default(),
            dist: DistInit::default(),
            pcf: PcfInit::default(),
            comp: CompInit::default(),
            tb303: [Tb303Device::default(), Tb303Device::default()],
            tr808: Tr808Device::default(),
            tr909: Some(Tr909Device::default()),
            tracks: AutomationTracks::default(),
        }
    }

    pub(crate) fn new_v1() -> Self {
        let mut mixer = MixerInit::default();
        if let Some(ch) = mixer.channels.get_mut(Channel::Drum909.index()) {
            ch.enabled = false;
        }
        Self {
            version: Version {
                major: 3,
                minor: 1,
                revision: 0,
            },
            title: String::new(),
            song_mode: true,
            loop_on: true,
            bpm_millis: 120_000,
            loop_start_bar: 0,
            loop_end_bar: 4,
            shuffle: Knob::ZERO,
            vintage: true,
            mixer,
            delay: DelayInit::default(),
            dist: DistInit::default(),
            pcf: PcfInit::default(),
            comp: CompInit::default(),
            tb303: [Tb303Device::default(), Tb303Device::default()],
            tr808: Tr808Device::default(),
            tr909: None,
            tracks: AutomationTracks::default(),
        }
    }

    /// Active channels for this song (3 for ReBirth 1.x, 4 for ReBirth 2.0).
    pub(crate) fn channels(&self) -> &'static [Channel] {
        if self.tr909.is_some() {
            &Channel::ALL
        } else {
            &Channel::V1_CHANNELS
        }
    }

    /// Effective song length in bars.
    pub(crate) fn song_bars(&self) -> usize {
        if !self.song_mode {
            return 4;
        }
        if self.loop_on && self.loop_end_bar > 0 {
            return (self.loop_end_bar as usize).clamp(1, MAX_SONG_BARS);
        }
        let max_bar = self.tracks.max_bar().unwrap_or(4);
        max_bar.clamp(1, MAX_SONG_BARS)
    }

    /// Effective value at tick 0 (in song mode, any tick-0 automation overrides `fallback`).
    pub(crate) fn initial_of<E, T: Copy>(
        &self,
        events: &[Timed<E>],
        fallback: T,
        extract: impl Fn(&E) -> Option<T>,
    ) -> T {
        if !self.song_mode {
            return fallback;
        }
        let mut value = None;
        for ev in events {
            if ev.pos.get() > 0 {
                break;
            }
            if let Some(v) = extract(&ev.event) {
                value = Some(v);
            }
        }
        value.unwrap_or(fallback)
    }

    /// Step-indexed breakpoint series (`0..total_steps`) for one control on an automation track.
    pub(crate) fn series_of<E, T: Copy>(
        &self,
        events: &[Timed<E>],
        init: T,
        total_steps: u32,
        extract: impl Fn(&E) -> Option<T>,
    ) -> BTreeMap<u32, T> {
        let mut map = BTreeMap::new();
        map.insert(0, init);
        if !self.song_mode {
            return map;
        }
        for ev in events {
            if let Some(v) = extract(&ev.event) {
                let step = ev.pos.step();
                if step < total_steps {
                    map.insert(step, v);
                }
            }
        }
        map
    }
}

/// Decode a NUL-terminated Latin-1 / Windows-1252 string field.
pub(crate) fn decode_zstring(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let prefix = slice.get(..end).unwrap_or(slice);
    prefix
        .iter()
        .map(|&b| char::from(b))
        .collect::<String>()
        .trim()
        .to_string()
}

/// Read a big-endian `u32` safely without panicking.
#[inline]
pub(crate) fn read_u32_be(bytes: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let slice = bytes.get(off..end)?;
    let arr: [u8; 4] = slice.try_into().ok()?;
    Some(u32::from_be_bytes(arr))
}

/// Read a big-endian `u16` safely without panicking.
#[inline]
pub(crate) fn read_u16_be(bytes: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let slice = bytes.get(off..end)?;
    let arr: [u8; 2] = slice.try_into().ok()?;
    Some(u16::from_be_bytes(arr))
}
