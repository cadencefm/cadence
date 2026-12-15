//! The instruments that are built in: the one a new rack of each kind starts with, the
//! 303, and the voices of the demo song. None reads a file.
//!
//! Each is written in a `static`, through builders that give each zone, module and
//! cable its identity as it is added, so a built-in names its parts by what it was given.
//! What a graph or an instrument would refuse of it stops the build, and making one when
//! the program runs cannot fail.

use super::cable::{Cable, InPort};
use super::graph::{
    wired, Graph, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE, MAX_RESONATORS_PER_ZONE,
};
use super::modules::{
    EnvModule, FilterModule, LfoModule, LfoShape, Module, ModuleKind, ModuleKindTag, NoiseModule,
    OutModule, SamplerModule, VcaModule, VcoModule,
};
use super::params::{ModuleParam, ZoneParam};
use super::range::{ChokeGroup, KeyRange};
use super::voice::{PitchTracking, VoiceMode, VoiceSettings};
use super::{Instrument, KitName, PanelPin, PartName, Zone, MAX_PANEL_PINS, MAX_ZONES};
use cadence_dsp::env::{EnvMode, TriggerMode};
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_id::{CableId, ModuleId, ZoneId};
use cadence_notation::name;

cadence_notation::define_choice_enum! {
    /// The instrument a new rack starts with.
    pub enum RackTemplate {
        Synth => ("synth", "Synth", ["syn", "init", "init_synth"]),
        Sampler => ("sampler", "Sampler", ["smp", "sample", "blank_sampler"]),
        Kit => ("kit", "Kit", ["drums", "blank_kit"]),
        SynthKit => ("synth_kit", "Synth Kit", ["blank_synth_kit", "synth-kit", "drum_synth_kit"]),
        Modular => ("modular", "Modular", ["mod", "blank", "blank_modular", "rack"]),
    }
}

/// A module a built-in patch has: the identity it was given, and its name and settings,
/// lent for as long as the program runs.
#[derive(Clone, Copy)]
struct Part {
    id: ModuleId,
    name: &'static PartName,
    kind: &'static ModuleKind,
}

/// A zone's graph as a built-in writes it, in a constant. Each module added is given the
/// next identity from the first, and each cable the next, so a patch names its parts by
/// what it was given and cannot name one it lacks. Whatever a graph would refuse stops
/// the build: settings a zone would not hold as they are, a second output, more than a
/// graph holds, or a cable from no output, into no input, carrying an amount its input
/// would not hold as it is, or running beside another between the same two ports.
#[derive(Clone, Copy)]
struct Patch {
    parts: [Option<Part>; MAX_MODULES_PER_ZONE],
    added: usize,
    cables: [Option<Cable>; MAX_CABLES_PER_ZONE],
    cabled: usize,
    /// Where the output is among the parts, once there is one.
    out: Option<usize>,
    resonators: usize,
}

impl Patch {
    const EMPTY: Self = Self {
        parts: [None; MAX_MODULES_PER_ZONE],
        added: 0,
        cables: [None; MAX_CABLES_PER_ZONE],
        cabled: 0,
        out: None,
        resonators: 0,
    };

    /// Adds a module called `name` with these settings, and gives the identity it is
    /// given.
    const fn add(&mut self, name: &'static PartName, kind: &'static ModuleKind) -> ModuleId {
        assert!(
            self.added < MAX_MODULES_PER_ZONE,
            "a built-in graph holds no more modules than a graph does"
        );
        assert!(
            kind.is_held(),
            "a built-in module's settings go in a zone as they are"
        );
        match kind.tag() {
            ModuleKindTag::Out => {
                assert!(self.out.is_none(), "a built-in graph has one output");
                self.out = Some(self.added);
            }
            ModuleKindTag::Resonator => {
                self.resonators += 1;
                assert!(
                    self.resonators <= MAX_RESONATORS_PER_ZONE,
                    "a built-in graph holds no more resonators than a graph does"
                );
            }
            _ => {}
        }
        let Some(id) = ModuleId::new(self.added as u16 + 1) else {
            panic!("a module is numbered from one")
        };
        self.parts[self.added] = Some(Part { id, name, kind });
        self.added += 1;
        id
    }

    /// The kind of the module that was given `id` here.
    const fn kind_of(&self, id: ModuleId) -> ModuleKindTag {
        let mut at = 0;
        while at < self.added {
            if let Some(part) = self.parts[at] {
                if part.id.get() == id.get() {
                    return part.kind.tag();
                }
            }
            at += 1;
        }
        panic!("a built-in cable runs between modules its graph has")
    }

    /// Cables `from` to the input `port` of `to`, carrying `amount`, and gives the
    /// identity the cable is given.
    const fn cable(&mut self, from: ModuleId, to: ModuleId, port: InPort, amount: f32) -> CableId {
        assert!(
            self.cabled < MAX_CABLES_PER_ZONE,
            "a built-in graph holds no more cables than a graph does"
        );
        let Some(id) = CableId::new(self.cabled as u16 + 1) else {
            panic!("a cable is numbered from one")
        };
        let cable = Cable::new(id, from, to, port, amount);
        let Ok(held) = wired(cable, self.kind_of(from), self.kind_of(to)) else {
            panic!("a built-in cable runs from an output into an input that takes its amount")
        };
        assert!(
            held.amount == amount,
            "a built-in cable carries an amount its input holds as it is"
        );
        let mut at = 0;
        while at < self.cabled {
            if let Some(earlier) = self.cables[at] {
                assert!(
                    !earlier.runs_with(&cable),
                    "no two built-in cables run between the same two ports"
                );
            }
            at += 1;
        }
        self.cables[self.cabled] = Some(cable);
        self.cabled += 1;
        id
    }

    /// Whether it has a module given `id` whose kind has `param`.
    const fn has_param(&self, id: ModuleId, param: ModuleParam) -> bool {
        let params = self.kind_of(id).params();
        let mut at = 0;
        while at < params.len() {
            if params[at] as usize == param as usize {
                return true;
            }
            at += 1;
        }
        false
    }

    /// Whether it has a cable given `id`.
    const fn has_cable(&self, id: CableId) -> bool {
        id.get() as usize <= self.cabled
    }
}

/// A zone as a built-in writes it, in a constant: its name, its graph, which has its
/// one output, and what it plays.
#[derive(Clone, Copy)]
struct WrittenZone {
    name: &'static PartName,
    patch: Patch,
    out: usize,
    /// The one key it answers to, when it answers to one.
    key: Option<u8>,
    root: Option<u8>,
    choke_group: Option<ChokeGroup>,
    voice: Option<VoiceSettings>,
}

impl WrittenZone {
    /// A zone called `name` sounding `patch`, answering to every key, rooted at middle
    /// C and playing as a new zone does.
    const fn of(name: &'static PartName, patch: Patch) -> Self {
        let Some(out) = patch.out else {
            panic!("a built-in graph has one output")
        };
        Self {
            name,
            patch,
            out,
            key: None,
            root: None,
            choke_group: None,
            voice: None,
        }
    }

    /// Answering to the one key nearest `key`.
    const fn on_key(mut self, key: u8) -> Self {
        self.key = Some(key);
        self
    }

    /// With its root moved to `key`.
    const fn rooted(mut self, key: u8) -> Self {
        self.root = Some(key);
        self
    }

    const fn choking(mut self, group: ChokeGroup) -> Self {
        self.choke_group = Some(group);
        self
    }

    const fn playing(mut self, voice: VoiceSettings) -> Self {
        self.voice = Some(voice);
        self
    }

    /// The zone it writes.
    fn zone(&self) -> Zone {
        let patch = &self.patch;
        let modules = patch.parts.iter().flatten();
        let modules =
            modules.map(|part| Module::new(part.id, part.name.clone(), part.kind.clone()));
        let cables = patch.cables.iter().flatten().copied().collect();
        let graph = Graph::of(modules.collect(), cables, self.out);
        let mut zone = Zone::new(self.name.clone(), graph);
        if let Some(key) = self.key {
            zone.set_keys(KeyRange::nearest(key));
        }
        if let Some(root) = self.root {
            zone.move_root(root);
        }
        if let Some(group) = self.choke_group {
            zone.set_choke_group(Some(group));
        }
        if let Some(voice) = self.voice {
            zone.set_voice(voice);
        }
        zone
    }
}

/// What a built-in puts on its panel.
#[derive(Clone, Copy)]
enum Pin {
    Module {
        zone: ZoneId,
        module: ModuleId,
        param: ModuleParam,
    },
    Cable {
        zone: ZoneId,
        cable: CableId,
    },
    Zone {
        zone: ZoneId,
        param: ZoneParam,
    },
}

impl Pin {
    /// Whether it pins what `other` pins.
    const fn is(self, other: Self) -> bool {
        match (self, other) {
            (
                Self::Module {
                    zone,
                    module,
                    param,
                },
                Self::Module {
                    zone: other_zone,
                    module: other_module,
                    param: other_param,
                },
            ) => {
                zone.get() == other_zone.get()
                    && module.get() == other_module.get()
                    && param as usize == other_param as usize
            }
            (
                Self::Cable { zone, cable },
                Self::Cable {
                    zone: other_zone,
                    cable: other_cable,
                },
            ) => zone.get() == other_zone.get() && cable.get() == other_cable.get(),
            (
                Self::Zone { zone, param },
                Self::Zone {
                    zone: other_zone,
                    param: other_param,
                },
            ) => zone.get() == other_zone.get() && param as usize == other_param as usize,
            _ => false,
        }
    }
}

/// A built-in instrument of `Z` zones as it is written, in a constant. Each zone added
/// is given the next identity from the first, and a pin names a zone, a module or a
/// cable by what it was given. Whatever an instrument would refuse stops the build: a
/// zone more or fewer than it writes, a pin on what it does not have, or one pinned
/// twice.
struct Template<const Z: usize> {
    kit_name: Option<&'static KitName>,
    zones: [Option<(ZoneId, WrittenZone)>; Z],
    added: usize,
    pins: [Option<(Pin, &'static PartName)>; MAX_PANEL_PINS],
    pinned: usize,
}

impl<const Z: usize> Template<Z> {
    const fn new(kit_name: Option<&'static KitName>) -> Self {
        assert!(
            Z >= 1 && Z <= MAX_ZONES,
            "a built-in instrument has a zone and no more than an instrument holds"
        );
        Self {
            kit_name,
            zones: [None; Z],
            added: 0,
            pins: [None; MAX_PANEL_PINS],
            pinned: 0,
        }
    }

    /// Adds a zone, and gives the identity it is given.
    const fn zone(&mut self, zone: WrittenZone) -> ZoneId {
        assert!(self.added < Z, "a built-in instrument writes so many zones");
        let Some(id) = ZoneId::new(self.added as u16 + 1) else {
            panic!("a zone is numbered from one")
        };
        self.zones[self.added] = Some((id, zone));
        self.added += 1;
        id
    }

    /// The patch of the zone that was given `id` here.
    const fn patch(&self, id: ZoneId) -> &Patch {
        let mut at = 0;
        while at < self.added {
            if let Some((given, zone)) = &self.zones[at] {
                if given.get() == id.get() {
                    return &zone.patch;
                }
            }
            at += 1;
        }
        panic!("a built-in pin is on a zone its instrument has")
    }

    /// Puts `pin` on the panel, called `label`.
    const fn pin(&mut self, pin: Pin, label: &'static PartName) {
        assert!(
            self.pinned < MAX_PANEL_PINS,
            "a built-in panel holds no more pins than a panel does"
        );
        let there = match pin {
            Pin::Module {
                zone,
                module,
                param,
            } => self.patch(zone).has_param(module, param),
            Pin::Cable { zone, cable } => self.patch(zone).has_cable(cable),
            Pin::Zone { zone, .. } => {
                self.patch(zone);
                true
            }
        };
        assert!(there, "a built-in pin is on what its instrument has");
        let mut at = 0;
        while at < self.pinned {
            if let Some((earlier, _)) = self.pins[at] {
                assert!(!earlier.is(pin), "a built-in pins nothing twice");
            }
            at += 1;
        }
        self.pins[self.pinned] = Some((pin, label));
        self.pinned += 1;
    }

    /// The template once it has written each of its zones.
    const fn written(self) -> Self {
        assert!(
            self.added == Z,
            "a built-in instrument writes each of its zones"
        );
        self
    }

    /// The instrument it writes.
    fn instrument(&self) -> Instrument {
        let zones = self.zones.iter().flatten();
        let zones = zones.map(|(id, zone)| (*id, zone.zone())).collect();
        let mut instrument = Instrument::at_rest(self.kit_name.cloned(), zones);
        let pins = self.pins.iter().flatten();
        instrument.panel_pins = pins
            .map(|&(pin, label)| {
                let label = Some(label.clone());
                match pin {
                    Pin::Module {
                        zone,
                        module,
                        param,
                    } => PanelPin::module(zone, module, param, label),
                    Pin::Cable { zone, cable } => PanelPin::cable(zone, cable, label),
                    Pin::Zone { zone, param } => PanelPin::zone(zone, param, label),
                }
            })
            .collect();
        instrument
    }
}

/// A name of a built-in, lent for as long as the program runs.
macro_rules! named {
    ($text:literal) => {
        const { &name!($text) }
    };
}

/// A module's settings in a built-in, lent for as long as the program runs.
macro_rules! settings {
    ($kind:expr) => {
        const { &$kind }
    };
}

/// The group a kit's hats choke one another in.
const HATS: ChokeGroup = match ChokeGroup::new(1) {
    Some(group) => group,
    None => panic!("there is a first choke group"),
};

impl Pin {
    const fn module(zone: ZoneId, module: ModuleId, param: ModuleParam) -> Self {
        Self::Module {
            zone,
            module,
            param,
        }
    }

    const fn cable(zone: ZoneId, cable: CableId) -> Self {
        Self::Cable { zone, cable }
    }

    const fn zone(zone: ZoneId, param: ZoneParam) -> Self {
        Self::Zone { zone, param }
    }
}

/// An envelope a drum of the synth kit is struck with: it runs through once, from no
/// sustain, and lets go in 20 ms.
const fn one_shot_env(mode: EnvMode, attack_ms: f32, hold_ms: f32, decay_ms: f32) -> ModuleKind {
    ModuleKind::Env(EnvModule {
        mode,
        attack_ms,
        hold_ms,
        decay_ms,
        sustain: 0.0,
        release_ms: 20.0,
        trigger_mode: TriggerMode::OneShot,
        delay_ms: 0.0,
        bursts: 1,
        burst_spacing_ms: 10.0,
    })
}

/// The high-pass a hat of the synth kit is filtered through.
const fn hat_filter(cutoff_hz: f32) -> ModuleKind {
    ModuleKind::Filter(FilterModule {
        mode: FilterMode::HighPass,
        cutoff_hz,
        resonance: 0.16,
        drive: 0.0,
        key_tracking: 0.0,
        vel_amount: 0.0,
        mix: 1.0,
    })
}

/// A hat of the synth kit, on the one key nearest `key`, choking the other hat: noise
/// through `filter` and an amplifier `env` opens. Gives the zone, its filter and its
/// envelope.
const fn hat(
    name: &'static PartName,
    key: u8,
    filter: &'static ModuleKind,
    env: &'static ModuleKind,
) -> (WrittenZone, ModuleId, ModuleId) {
    let mut patch = Patch::EMPTY;
    let metal = patch.add(
        named!("Hat Metal"),
        settings!(ModuleKind::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 4_800.0,
            lowpass_hz: 17_200.0,
            level: 1.0,
        })),
    );
    let hpf = patch.add(named!("Hat HPF"), filter);
    let hat_env = patch.add(named!("Hat Env"), env);
    let vca = patch.add(
        named!("Hat VCA"),
        settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
    );
    let out = patch.add(
        named!("Out"),
        settings!(ModuleKind::Out(OutModule::DEFAULT)),
    );
    patch.cable(metal, hpf, InPort::In, 1.0);
    patch.cable(hpf, vca, InPort::In, 1.0);
    patch.cable(hat_env, vca, InPort::Cv, 1.0);
    patch.cable(vca, out, InPort::In, 0.85);
    let zone = WrittenZone::of(name, patch)
        .on_key(key)
        .rooted(key)
        .choking(HATS)
        .playing(FIXED_PITCH);
    (zone, hpf, hat_env)
}

/// How a drum of the synth kit and the demo's kick play: at a pitch of their own.
const FIXED_PITCH: VoiceSettings = VoiceSettings::DEFAULT.with_pitch_tracking(PitchTracking::Fixed);

/// How a bass or a lead plays: a note at a time, gliding legato for `glide_ms`.
const fn gliding(glide_ms: f32) -> VoiceSettings {
    let mono = VoiceSettings::DEFAULT
        .with_voice_mode(VoiceMode::Mono)
        .with_legato(true);
    match mono.with_glide_ms(glide_ms) {
        Ok(voice) => voice,
        Err(_) => panic!("a built-in glides for a time the Glide parameter takes"),
    }
}

impl Instrument {
    /// Construct the bare neutral engine template for `template` (zero disk I/O).
    pub fn from_template(template: RackTemplate) -> Self {
        match template {
            RackTemplate::Synth => Self::default_synth(),
            RackTemplate::Sampler => Self::default_sampler(),
            RackTemplate::Kit => Self::default_kit(),
            RackTemplate::SynthKit => Self::default_synth_kit(),
            RackTemplate::Modular => Self::blank_modular(),
        }
    }

    /// Bare neutral subtractive synth Rack:
    /// `VCO 1 (Saw) -> Filter (LP12) -> VCA -> Out`, `Amp Env -> VCA.Cv`, `Filter Env -> Filter.Cv`,
    /// with curated top-level `panel_pins`.
    pub fn default_synth() -> Self {
        static SYNTH: Template<1> = {
            let mut patch = Patch::EMPTY;
            let vco = patch.add(
                named!("VCO 1"),
                settings!(ModuleKind::Vco(VcoModule::DEFAULT)),
            );
            let filter = patch.add(
                named!("Filter"),
                settings!(ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 7_000.0,
                    resonance: 0.12,
                    drive: 0.05,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                })),
            );
            let vca = patch.add(
                named!("VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let amp_env = patch.add(
                named!("Amp Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 4.0,
                    hold_ms: 0.0,
                    decay_ms: 250.0,
                    sustain: 0.7,
                    release_ms: 180.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let filter_env = patch.add(
                named!("Filter Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 2.0,
                    hold_ms: 0.0,
                    decay_ms: 300.0,
                    sustain: 0.0,
                    release_ms: 150.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let out = patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule::DEFAULT)),
            );
            patch.cable(vco, filter, InPort::In, 1.0);
            patch.cable(filter, vca, InPort::In, 1.0);
            patch.cable(vca, out, InPort::In, 1.0);
            patch.cable(amp_env, vca, InPort::Cv, 1.0);
            let env_mod = patch.cable(filter_env, filter, InPort::Cv, 0.0);

            let mut synth = Template::new(None);
            let zone = synth.zone(WrittenZone::of(named!("Synth"), patch));
            synth.pin(
                Pin::module(zone, filter, ModuleParam::Cutoff),
                named!("Cutoff"),
            );
            synth.pin(
                Pin::module(zone, filter, ModuleParam::Resonance),
                named!("Res"),
            );
            synth.pin(Pin::cable(zone, env_mod), named!("Env Mod"));
            synth.pin(
                Pin::module(zone, filter, ModuleParam::Drive),
                named!("Drive"),
            );
            synth.pin(
                Pin::module(zone, amp_env, ModuleParam::Attack),
                named!("Attack"),
            );
            synth.pin(
                Pin::module(zone, amp_env, ModuleParam::Decay),
                named!("Decay"),
            );
            synth.pin(
                Pin::module(zone, amp_env, ModuleParam::Sustain),
                named!("Sustain"),
            );
            synth.pin(
                Pin::module(zone, amp_env, ModuleParam::Release),
                named!("Release"),
            );
            synth.pin(Pin::module(zone, out, ModuleParam::Pan), named!("Pan"));
            synth.pin(
                Pin::module(zone, vco, ModuleParam::Waveform),
                named!("Wave"),
            );
            synth.written()
        };
        SYNTH.instrument()
    }

    /// Bare neutral single-zone Sampler Rack:
    /// `Sampler -> Filter (LP12 @ 18.5 kHz) -> VCA -> Out`, `Amp Env -> VCA.Cv`.
    pub fn default_sampler() -> Self {
        static SAMPLER: Template<1> = {
            let mut patch = Patch::EMPTY;
            let sampler = patch.add(
                named!("Sampler"),
                settings!(ModuleKind::Sampler(SamplerModule::DEFAULT)),
            );
            let filter = patch.add(
                named!("Filter"),
                settings!(ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 18_500.0,
                    resonance: 0.08,
                    drive: 0.0,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                })),
            );
            let vca = patch.add(
                named!("VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let amp_env = patch.add(
                named!("Amp Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.5,
                    hold_ms: 0.0,
                    decay_ms: 350.0,
                    sustain: 0.85,
                    release_ms: 140.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let out = patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule::DEFAULT)),
            );
            patch.cable(sampler, filter, InPort::In, 1.0);
            patch.cable(filter, vca, InPort::In, 1.0);
            patch.cable(vca, out, InPort::In, 1.0);
            patch.cable(amp_env, vca, InPort::Cv, 1.0);

            let mut instrument = Template::new(None);
            let zone = instrument.zone(WrittenZone::of(named!("Sampler"), patch));
            let pins = [
                (sampler, ModuleParam::RootMidi, named!("Root")),
                (sampler, ModuleParam::CoarseTune, named!("Coarse")),
                (filter, ModuleParam::Cutoff, named!("Cutoff")),
                (filter, ModuleParam::Resonance, named!("Res")),
                (amp_env, ModuleParam::Attack, named!("Attack")),
                (amp_env, ModuleParam::Decay, named!("Decay")),
                (amp_env, ModuleParam::Sustain, named!("Sustain")),
                (amp_env, ModuleParam::Release, named!("Release")),
                (out, ModuleParam::Pan, named!("Pan")),
            ];
            let mut at = 0;
            while at < pins.len() {
                let (module, param, label) = pins[at];
                instrument.pin(Pin::module(zone, module, param), label);
                at += 1;
            }
            instrument.written()
        };
        SAMPLER.instrument()
    }

    /// Bare neutral Kit / Multisample Rack with 1 full-range `[Sampler -> Out]` zone
    /// ready for Sample Browser (`B`), `:zone add`, or `:zone import`.
    pub fn default_kit() -> Self {
        let zone = Zone::sample_player(name!("Zone 1"));
        Self::at_rest(Some(name!("Kit")), vec![(ZoneId::FIRST, zone)])
    }

    /// Pure-synthesis 4-zone starter Drum Kit (`BD` 36, `SD` 37, `CH` 42, `OH` 46 with
    /// `CH`/`OH` choking one another, curated `panel_pins`, and zero `Sampler` modules).
    pub fn default_synth_kit() -> Self {
        static SYNTH_KIT: Template<4> = {
            let mut patch = Patch::EMPTY;
            let kick_core = patch.add(
                named!("Kick Core"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Triangle,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 52.0,
                    level: 0.95,
                    ..VcoModule::DEFAULT
                })),
            );
            let pitch_env = patch.add(
                named!("Pitch Env"),
                settings!(one_shot_env(EnvMode::HoldDecay, 0.1, 4.0, 80.0)),
            );
            let body_env = patch.add(
                named!("Body Env"),
                settings!(one_shot_env(EnvMode::Adsr, 0.2, 0.0, 380.0)),
            );
            let body_vca = patch.add(
                named!("Body VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let out = patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule::DEFAULT)),
            );
            patch.cable(pitch_env, kick_core, InPort::PitchCv, 24.0);
            patch.cable(kick_core, body_vca, InPort::In, 1.0);
            patch.cable(body_env, body_vca, InPort::Cv, 1.0);
            patch.cable(body_vca, out, InPort::In, 0.90);
            let bd = WrittenZone::of(named!("BD"), patch)
                .on_key(36)
                .rooted(36)
                .playing(FIXED_PITCH);

            let mut patch = Patch::EMPTY;
            let shell = patch.add(
                named!("Shell VCO"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Triangle,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 176.0,
                    level: 0.85,
                    ..VcoModule::DEFAULT
                })),
            );
            let snap = patch.add(
                named!("Snap Pitch"),
                settings!(one_shot_env(EnvMode::HoldDecay, 0.1, 2.0, 26.0)),
            );
            let wire = patch.add(
                named!("Snappy Wire"),
                settings!(ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 1_450.0,
                    lowpass_hz: 11_500.0,
                    level: 0.90,
                })),
            );
            let snare_env = patch.add(
                named!("Snare Env"),
                settings!(one_shot_env(EnvMode::Adsr, 0.2, 0.0, 195.0)),
            );
            let snare_vca = patch.add(
                named!("Snare VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let out = patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule::DEFAULT)),
            );
            patch.cable(snap, shell, InPort::PitchCv, 10.0);
            patch.cable(shell, snare_vca, InPort::In, 0.72);
            patch.cable(wire, snare_vca, InPort::In, 0.78);
            patch.cable(snare_env, snare_vca, InPort::Cv, 1.0);
            patch.cable(snare_vca, out, InPort::In, 0.88);
            let sd = WrittenZone::of(named!("SD"), patch)
                .on_key(37)
                .rooted(37)
                .playing(FIXED_PITCH);

            let closed_env = settings!(one_shot_env(EnvMode::HoldDecay, 0.2, 4.0, 82.0));
            let (ch, ch_tone, ch_decay) =
                hat(named!("CH"), 42, settings!(hat_filter(3_600.0)), closed_env);
            let open_env = settings!(one_shot_env(EnvMode::HoldDecay, 0.2, 4.0, 460.0));
            let (oh, oh_tone, oh_decay) =
                hat(named!("OH"), 46, settings!(hat_filter(3_000.0)), open_env);

            let mut kit = Template::new(Some(named!("Synth Kit")));
            let bd = kit.zone(bd);
            let sd = kit.zone(sd);
            let ch = kit.zone(ch);
            let oh = kit.zone(oh);
            kit.pin(
                Pin::module(bd, kick_core, ModuleParam::FixedHz),
                named!("BD Tune"),
            );
            kit.pin(
                Pin::module(bd, body_env, ModuleParam::Decay),
                named!("BD Decay"),
            );
            kit.pin(
                Pin::module(sd, shell, ModuleParam::FixedHz),
                named!("SD Tune"),
            );
            kit.pin(
                Pin::module(sd, snare_env, ModuleParam::Decay),
                named!("SD Decay"),
            );
            kit.pin(
                Pin::module(ch, ch_tone, ModuleParam::Cutoff),
                named!("CH Tone"),
            );
            kit.pin(
                Pin::module(ch, ch_decay, ModuleParam::Decay),
                named!("CH Decay"),
            );
            kit.pin(
                Pin::module(oh, oh_tone, ModuleParam::Cutoff),
                named!("OH Tone"),
            );
            kit.pin(
                Pin::module(oh, oh_decay, ModuleParam::Decay),
                named!("OH Decay"),
            );
            kit.written()
        };
        SYNTH_KIT.instrument()
    }

    /// Minimal empty Eurorack canvas (`[Out]`) ready for modular patching from scratch.
    pub fn blank_modular() -> Self {
        static MODULAR: Template<1> = {
            let mut patch = Patch::EMPTY;
            patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule::DEFAULT)),
            );
            let mut modular = Template::new(None);
            modular.zone(WrittenZone::of(named!("Main"), patch));
            modular.written()
        };
        MODULAR.instrument()
    }

    /// Canonical 6-module Acid TB-303 Rack (`VCO -> AcidFilter -> VCA -> Out`,
    /// `Amp Env -> VCA.Cv`, `Filter Env -> AcidFilter.Cv`) with curated 303 `panel_pins`.
    pub fn acid_303() -> Self {
        static ACID: Template<1> = {
            let mut patch = Patch::EMPTY;
            let vco = patch.add(
                named!("VCO"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    level: 0.85,
                    ..VcoModule::DEFAULT
                })),
            );
            let filter = patch.add(
                named!("Acid Filter"),
                settings!(ModuleKind::Filter(FilterModule {
                    mode: FilterMode::AcidLowPass,
                    cutoff_hz: 320.0,
                    resonance: 0.68,
                    drive: 0.25,
                    key_tracking: 0.15,
                    vel_amount: 2.2,
                    mix: 1.0,
                })),
            );
            let vca = patch.add(
                named!("VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let amp_env = patch.add(
                named!("Amp Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.5,
                    hold_ms: 0.0,
                    decay_ms: 360.0,
                    sustain: 0.45,
                    release_ms: 55.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let filter_env = patch.add(
                named!("Filter Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    hold_ms: 0.0,
                    decay_ms: 260.0,
                    sustain: 0.0,
                    release_ms: 60.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let out = patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule::DEFAULT)),
            );
            patch.cable(vco, filter, InPort::In, 1.0);
            patch.cable(filter, vca, InPort::In, 1.0);
            patch.cable(vca, out, InPort::In, 1.0);
            patch.cable(amp_env, vca, InPort::Cv, 1.0);
            let env_mod = patch.cable(filter_env, filter, InPort::Cv, 3.2);

            let mut acid = Template::new(None);
            let zone = WrittenZone::of(named!("Acid 303"), patch).playing(gliding(55.0));
            let zone = acid.zone(zone);
            acid.pin(
                Pin::module(zone, vco, ModuleParam::Waveform),
                named!("Wave"),
            );
            acid.pin(Pin::module(zone, vco, ModuleParam::Tune), named!("Tune"));
            acid.pin(
                Pin::module(zone, filter, ModuleParam::Cutoff),
                named!("Cutoff"),
            );
            acid.pin(
                Pin::module(zone, filter, ModuleParam::Resonance),
                named!("Res"),
            );
            acid.pin(Pin::cable(zone, env_mod), named!("Env Mod"));
            acid.pin(
                Pin::module(zone, filter_env, ModuleParam::Decay),
                named!("Decay"),
            );
            acid.pin(
                Pin::module(zone, filter, ModuleParam::VelAmount),
                named!("Accent"),
            );
            acid.pin(Pin::zone(zone, ZoneParam::Glide), named!("Glide"));
            acid.written()
        };
        ACID.instrument()
    }

    /// Self-contained dual-VCO mono lead Rack used by `Project::demo()`.
    pub fn demo_lead() -> Self {
        static LEAD: Template<1> = {
            let mut patch = Patch::EMPTY;
            let vco_a = patch.add(
                named!("VCO A"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Pulse,
                    pulse_width: 0.42,
                    level: 0.65,
                    ..VcoModule::DEFAULT
                })),
            );
            let vco_b = patch.add(
                named!("VCO B"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    fine_cents: 5.0,
                    level: 0.30,
                    ..VcoModule::DEFAULT
                })),
            );
            let sub = patch.add(
                named!("Sub"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    tune_semitones: -12.0,
                    level: 0.05,
                    ..VcoModule::DEFAULT
                })),
            );
            let filter = patch.add(
                named!("Filter"),
                settings!(ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 5_000.0,
                    resonance: 0.18,
                    drive: 0.05,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                })),
            );
            let vca = patch.add(
                named!("VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let amp_env = patch.add(
                named!("Amp Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 3.0,
                    hold_ms: 0.0,
                    decay_ms: 220.0,
                    sustain: 0.65,
                    release_ms: 240.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let filter_env = patch.add(
                named!("Filter Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 2.0,
                    hold_ms: 0.0,
                    decay_ms: 250.0,
                    sustain: 0.0,
                    release_ms: 150.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let lfo = patch.add(
                named!("LFO"),
                settings!(ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Sine,
                    rate_hz: 5.0,
                    sync: false,
                    division_steps: 16.0,
                    retrigger: true,
                    bipolar: true,
                })),
            );
            let out = patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.2,
                })),
            );
            patch.cable(vco_a, filter, InPort::In, 1.0);
            patch.cable(vco_b, filter, InPort::In, 1.0);
            patch.cable(sub, filter, InPort::In, 1.0);
            patch.cable(filter, vca, InPort::In, 1.0);
            patch.cable(vca, out, InPort::In, 1.0);
            patch.cable(amp_env, vca, InPort::Cv, 1.0);
            let env_mod = patch.cable(filter_env, filter, InPort::Cv, 1.0);
            patch.cable(lfo, vco_a, InPort::PitchCv, 0.07);
            patch.cable(lfo, vco_a, InPort::PwCv, 0.08);

            let mut lead = Template::new(None);
            let zone = lead.zone(WrittenZone::of(named!("Lead"), patch).playing(gliding(45.0)));
            lead.pin(
                Pin::module(zone, vco_a, ModuleParam::Waveform),
                named!("Wave"),
            );
            lead.pin(
                Pin::module(zone, filter, ModuleParam::Cutoff),
                named!("Cutoff"),
            );
            lead.pin(
                Pin::module(zone, filter, ModuleParam::Resonance),
                named!("Res"),
            );
            lead.pin(Pin::cable(zone, env_mod), named!("Env Mod"));
            lead.pin(
                Pin::module(zone, amp_env, ModuleParam::Decay),
                named!("Decay"),
            );
            lead.pin(
                Pin::module(zone, amp_env, ModuleParam::Release),
                named!("Release"),
            );
            lead.pin(Pin::module(zone, out, ModuleParam::Pan), named!("Pan"));
            lead.written()
        };
        LEAD.instrument()
    }

    /// Self-contained warm mono bass Rack used by `Project::demo()`.
    pub fn demo_bass() -> Self {
        static BASS: Template<1> = {
            let mut patch = Patch::EMPTY;
            let vco = patch.add(
                named!("VCO"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    level: 0.90,
                    ..VcoModule::DEFAULT
                })),
            );
            let sub = patch.add(
                named!("Sub"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    tune_semitones: -12.0,
                    level: 0.18,
                    ..VcoModule::DEFAULT
                })),
            );
            let filter = patch.add(
                named!("Filter"),
                settings!(ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 950.0,
                    resonance: 0.08,
                    drive: 0.16,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                })),
            );
            let vca = patch.add(
                named!("VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let amp_env = patch.add(
                named!("Amp Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 3.0,
                    hold_ms: 0.0,
                    decay_ms: 220.0,
                    sustain: 0.9,
                    release_ms: 120.0,
                    trigger_mode: TriggerMode::Gate,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let out = patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule::DEFAULT)),
            );
            patch.cable(vco, filter, InPort::In, 1.0);
            patch.cable(sub, filter, InPort::In, 1.0);
            patch.cable(filter, vca, InPort::In, 1.0);
            patch.cable(vca, out, InPort::In, 1.0);
            patch.cable(amp_env, vca, InPort::Cv, 1.0);

            let mut bass = Template::new(None);
            let zone = bass.zone(WrittenZone::of(named!("Bass"), patch).playing(gliding(35.0)));
            bass.pin(
                Pin::module(zone, filter, ModuleParam::Cutoff),
                named!("Cutoff"),
            );
            bass.pin(
                Pin::module(zone, filter, ModuleParam::Drive),
                named!("Drive"),
            );
            bass.pin(
                Pin::module(zone, amp_env, ModuleParam::Decay),
                named!("Decay"),
            );
            bass.pin(
                Pin::module(zone, amp_env, ModuleParam::Release),
                named!("Release"),
            );
            bass.written()
        };
        BASS.instrument()
    }

    /// Self-contained modular analog kick Rack (Sine VCO + HoldDecay pitch sweep + parallel
    /// post-filter transient click Noise branch) used by `Project::demo()`.
    pub fn demo_kick() -> Self {
        static KICK: Template<1> = {
            let mut patch = Patch::EMPTY;
            let body = patch.add(
                named!("Body VCO"),
                settings!(ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    level: 0.98,
                    ..VcoModule::DEFAULT
                })),
            );
            let pitch_env = patch.add(
                named!("Pitch Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.1,
                    hold_ms: 0.0,
                    decay_ms: 52.0,
                    sustain: 0.0,
                    release_ms: 20.0,
                    trigger_mode: TriggerMode::OneShot,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let filter = patch.add(
                named!("Filter"),
                settings!(ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 11_000.0,
                    resonance: 0.05,
                    drive: 0.12,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                })),
            );
            let body_vca = patch.add(
                named!("Body VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let amp_env = patch.add(
                named!("Amp Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.4,
                    hold_ms: 0.0,
                    decay_ms: 340.0,
                    sustain: 0.0,
                    release_ms: 45.0,
                    trigger_mode: TriggerMode::OneShot,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let click = patch.add(
                named!("Click Noise"),
                settings!(ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 2_800.0,
                    lowpass_hz: 16_000.0,
                    level: 0.12,
                })),
            );
            let click_vca = patch.add(
                named!("Click VCA"),
                settings!(ModuleKind::Vca(VcaModule::DEFAULT)),
            );
            let click_env = patch.add(
                named!("Click Env"),
                settings!(ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.1,
                    hold_ms: 0.0,
                    decay_ms: 7.0,
                    sustain: 0.0,
                    release_ms: 5.0,
                    trigger_mode: TriggerMode::OneShot,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                })),
            );
            let out = patch.add(
                named!("Out"),
                settings!(ModuleKind::Out(OutModule::DEFAULT)),
            );
            let sweep = patch.cable(pitch_env, body, InPort::PitchCv, 31.0);
            patch.cable(body, filter, InPort::In, 1.0);
            patch.cable(filter, body_vca, InPort::In, 1.0);
            patch.cable(amp_env, body_vca, InPort::Cv, 1.0);
            patch.cable(body_vca, out, InPort::In, 1.0);
            patch.cable(click, click_vca, InPort::In, 1.0);
            patch.cable(click_env, click_vca, InPort::Cv, 1.0);
            patch.cable(click_vca, out, InPort::In, 1.0);

            let mut kick = Template::new(None);
            let zone = WrittenZone::of(named!("Kick"), patch)
                .rooted(33)
                .playing(FIXED_PITCH);
            let zone = kick.zone(zone);
            kick.pin(Pin::cable(zone, sweep), named!("Sweep"));
            kick.pin(
                Pin::module(zone, pitch_env, ModuleParam::Decay),
                named!("Pitch Dec"),
            );
            kick.pin(
                Pin::module(zone, amp_env, ModuleParam::Decay),
                named!("Body Dec"),
            );
            kick.pin(
                Pin::module(zone, click, ModuleParam::Level),
                named!("Click"),
            );
            kick.pin(
                Pin::module(zone, filter, ModuleParam::Drive),
                named!("Drive"),
            );
            kick.written()
        };
        KICK.instrument()
    }
}
