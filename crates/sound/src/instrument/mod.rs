//! What a rack plays notes with: zones of modules and cables, the pins on its panel,
//! and the value of every parameter an address on it names.

/// The zone, module or cable that a built-in template or a test numbers, as its identity.
macro_rules! z {
    ($n:literal) => {
        cadence_id::id!(ZoneId($n))
    };
}
macro_rules! m {
    ($n:literal) => {
        cadence_id::id!(ModuleId($n))
    };
}
macro_rules! c {
    ($n:literal) => {
        cadence_id::id!(CableId($n))
    };
}

pub(crate) mod cable;
pub(crate) mod compile;
pub mod drum_keys;
mod edit;
pub mod graph;
pub(crate) mod modules;
pub(crate) mod params;
pub(crate) mod range;
pub mod samples;
pub(crate) mod templates;
pub(crate) mod voice;
pub(crate) mod zone;

#[cfg(test)]
mod tests;

pub use cable::{Cable, InPort, OutPort};
pub use compile::{Column, CompiledCable, CompiledGraph, CompiledOp};
pub use edit::{Edit, GraphEdit, ZoneEdit};
pub use graph::{Graph, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE, MAX_RESONATORS_PER_ZONE};
pub use modules::{
    cable_amount_spec, cable_signal_level, DriveModule, EnvModule, FilterModule, FrameControls,
    FrameValue, LfoModule, LfoShape, LoFiModule, Malformed, Marker, Module, ModuleKind,
    ModuleKindTag, ModuleSettings, NoiseModule, OutModule, ResonatorModule, SamplerModule,
    SamplerParams, VcaModule, VcoModule, MAX_PATH_BYTES, OUT_MAX_GAIN_DB, OUT_MIN_GAIN_DB,
};
pub use params::{ModuleParam, RackParam, SampleMarker, UpdatePolicy, ZoneParam, LFO_DIVISION};
pub use range::{ChokeGroup, KeyRange, MidiVelocities, VelocityRange, TOP_KEY};
pub use templates::RackTemplate;
pub use voice::{PitchTracking, VoiceMode, VoiceSettings};
pub use zone::Zone;

use crate::control::{Control, InstrumentParam, MarkerRef, Undrivable};
use crate::param::ParamError;
use cadence_id::{ModuleId, ZoneId};
use cadence_notation::name::Name;
use cadence_notation::spec::Spec;

/// The most zones an instrument has.
pub const MAX_ZONES: usize = 32;
/// The most pins on its panel.
pub const MAX_PANEL_PINS: usize = 16;

/// What a zone, a module or a pin on the panel is called.
pub type PartName = Name<32>;

/// What a kit is called.
pub type KitName = Name<64>;

/// One control brought out to the instrument's panel. An instrument checks it on the
/// way in: it is plain data until then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelPin {
    pub target: Control,
    /// What the pin is called on the panel. Without one it goes by what it drives.
    pub label: Option<PartName>,
}

impl PanelPin {
    pub fn module(
        zone: ZoneId,
        module: ModuleId,
        param: ModuleParam,
        label: Option<PartName>,
    ) -> Self {
        Self {
            target: InstrumentParam::Module {
                zone,
                module,
                param,
            }
            .into(),
            label,
        }
    }

    pub fn cable(zone: ZoneId, cable: cadence_id::CableId, label: Option<PartName>) -> Self {
        Self {
            target: InstrumentParam::Cable { zone, cable }.into(),
            label,
        }
    }

    pub fn zone(zone: ZoneId, param: ZoneParam, label: Option<PartName>) -> Self {
        Self {
            target: InstrumentParam::Zone { zone, param }.into(),
            label,
        }
    }

    pub fn marker(
        zone: ZoneId,
        module: ModuleId,
        marker: SampleMarker,
        label: Option<PartName>,
    ) -> Self {
        Self {
            target: MarkerRef {
                zone,
                module,
                marker,
            }
            .into(),
            label,
        }
    }

    pub fn rack(param: RackParam, label: Option<PartName>) -> Self {
        Self {
            target: InstrumentParam::Rack { param }.into(),
            label,
        }
    }

    pub fn display_label(&self) -> &str {
        match &self.label {
            Some(label) => label,
            None => self.target.short_label(),
        }
    }
}

/// What an instrument holds so many of and no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// [`MAX_ZONES`].
    Zones,
    /// [`MAX_PANEL_PINS`].
    Pins,
}

/// Why zones are not an instrument, or why an instrument did not take a change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// An instrument has a zone. This would have left it none.
    NoZones,
    /// More of something than an instrument holds.
    Full(Limit),
    /// Two zones with one identity.
    ZoneTwice(ZoneId),
    /// A zone that is named and is not there.
    NoZone(ZoneId),
    /// A place among the zones, or on the panel, past the end.
    NoPosition(usize),
    /// A pin on something the instrument does not have.
    PinsNothing(Control),
    /// Two pins on one control.
    PinTwice(Control),
    /// A control that is named and has no pin.
    NotPinned(Control),
    /// A change one zone's graph refused.
    Graph { zone: ZoneId, why: graph::Refused },
    /// A parameter that is not there, or a value its specification refuses.
    Param {
        param: InstrumentParam,
        why: ParamError,
    },
}

/// What a rack plays notes with.
///
/// It has between one and [`MAX_ZONES`] zones, no two with one identity: a synth or a
/// sampler has one, a kit or a multisample one for each pad or split. Its own
/// parameters hold values their specifications accept. Its panel has at most
/// [`MAX_PANEL_PINS`] pins, each on something the instrument has and no two on one
/// control. Every change keeps all of this or is refused, and a pin on something that
/// is taken away goes with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    kit_name: Option<KitName>,
    zones: Vec<(ZoneId, Zone)>,
    gain_db: f32,
    pan: f32,
    tune_semitones: f32,
    cutoff_hz: f32,
    resonance: f32,
    panel_pins: Vec<PanelPin>,
}

impl Instrument {
    /// An instrument of these zones, called `kit_name` if it is a kit, with its own
    /// parameters at rest and nothing on its panel.
    pub fn new(kit_name: Option<KitName>, zones: Vec<(ZoneId, Zone)>) -> Result<Self, Refused> {
        if zones.is_empty() {
            return Err(Refused::NoZones);
        }
        if zones.len() > MAX_ZONES {
            return Err(Refused::Full(Limit::Zones));
        }
        for (at, (id, _)) in zones.iter().enumerate() {
            if zones[..at].iter().any(|(earlier, _)| earlier == id) {
                return Err(Refused::ZoneTwice(*id));
            }
        }
        Ok(Self::at_rest(kit_name, zones))
    }

    /// An instrument of one zone, the first.
    pub fn of(zone: Zone) -> Self {
        Self::at_rest(None, vec![(ZoneId::FIRST, zone)])
    }

    /// These zones with the instrument's own parameters at rest and nothing on the
    /// panel. Whoever calls has seen to it that there is a zone, no more than an
    /// instrument has, and no identity twice.
    fn at_rest(kit_name: Option<KitName>, zones: Vec<(ZoneId, Zone)>) -> Self {
        let rest = |param: RackParam| param.spec().default();
        Self {
            kit_name,
            zones,
            gain_db: rest(RackParam::Gain),
            pan: rest(RackParam::Pan),
            tune_semitones: rest(RackParam::Tune),
            cutoff_hz: rest(RackParam::Cutoff),
            resonance: rest(RackParam::Resonance),
            panel_pins: Vec::new(),
        }
    }

    pub fn kit_name(&self) -> Option<&KitName> {
        self.kit_name.as_ref()
    }

    pub fn set_kit_name(&mut self, name: Option<KitName>) {
        self.kit_name = name;
    }

    /// The zones and which each is, in their order.
    #[inline]
    pub fn zones(&self) -> &[(ZoneId, Zone)] {
        &self.zones
    }

    /// The first zone, which every instrument has.
    #[inline]
    pub fn first(&self) -> (ZoneId, &Zone) {
        let (id, zone) = &self.zones[0];
        (*id, zone)
    }

    pub fn zone(&self, id: ZoneId) -> Option<&Zone> {
        self.zones
            .iter()
            .find_map(|(zone_id, zone)| (*zone_id == id).then_some(zone))
    }

    /// Where a zone is in the order.
    pub fn zone_index(&self, id: ZoneId) -> Option<usize> {
        self.zones.iter().position(|(zone_id, _)| *zone_id == id)
    }

    /// An identity no zone here has yet, unless there are none left.
    pub fn next_zone_id(&self) -> Option<ZoneId> {
        ZoneId::after(self.zones.iter().map(|(id, _)| *id))
    }

    #[inline]
    pub const fn gain_db(&self) -> f32 {
        self.gain_db
    }

    #[inline]
    pub const fn pan(&self) -> f32 {
        self.pan
    }

    #[inline]
    pub const fn tune_semitones(&self) -> f32 {
        self.tune_semitones
    }

    #[inline]
    pub const fn cutoff_hz(&self) -> f32 {
        self.cutoff_hz
    }

    #[inline]
    pub const fn resonance(&self) -> f32 {
        self.resonance
    }

    /// The pins on the panel, in their order.
    #[inline]
    pub fn panel_pins(&self) -> &[PanelPin] {
        &self.panel_pins
    }

    /// Every sampler in every zone, with the zone it is in.
    pub fn samplers(&self) -> impl Iterator<Item = (ZoneId, &Zone, ModuleId, &SamplerModule)> + '_ {
        self.zones.iter().flat_map(|(id, zone)| {
            zone.graph()
                .samplers()
                .map(move |(module, sampler)| (*id, zone, module, sampler))
        })
    }

    /// Whether this is a kit: several zones each answering to one key, or one zone
    /// under a kit's name. A kit is played by fixed notes, so notes written for it are
    /// absolute. A multisample spreads its zones over ranges of keys and is played by
    /// pitch, so it is not a kit.
    pub fn is_kit(&self) -> bool {
        match self.zones.as_slice() {
            [_] => self.kit_name.is_some(),
            zones => zones.iter().all(|(_, zone)| zone.keys().is_one_key()),
        }
    }

    /// The lowest key any zone answers to: the first pad of a kit.
    pub fn lowest_key(&self) -> u8 {
        let low = |(_, zone): &(ZoneId, Zone)| zone.keys().low();
        let rest = self.zones[1..].iter().map(low);
        rest.fold(low(&self.zones[0]), u8::min)
    }

    /// Whether any zone is soloed.
    pub fn any_zone_solo(&self) -> bool {
        self.zones.iter().any(|(_, zone)| zone.solo())
    }

    /// Whether `zone` is heard among the zones here: a solo anywhere silences every
    /// zone that is not soloed, and otherwise a zone is heard unless it is muted.
    pub fn zone_audible(&self, zone: &Zone) -> bool {
        if self.any_zone_solo() {
            zone.solo()
        } else {
            !zone.muted()
        }
    }

    /// Adds a zone after the others.
    pub fn add_zone(&mut self, id: ZoneId, zone: Zone) -> Result<(), Refused> {
        self.insert_zone(self.zones.len(), id, zone)
    }

    /// Adds a zone at a place in the order.
    pub fn insert_zone(&mut self, at: usize, id: ZoneId, zone: Zone) -> Result<(), Refused> {
        if self.zone(id).is_some() {
            return Err(Refused::ZoneTwice(id));
        }
        if self.zones.len() >= MAX_ZONES {
            return Err(Refused::Full(Limit::Zones));
        }
        if at > self.zones.len() {
            return Err(Refused::NoPosition(at));
        }
        self.zones.insert(at, (id, zone));
        Ok(())
    }

    /// Takes a zone out, and its pins off the panel. Gives the zone. The last zone
    /// stays.
    pub fn remove_zone(&mut self, id: ZoneId) -> Result<Zone, Refused> {
        let at = self.zone_index(id).ok_or(Refused::NoZone(id))?;
        if self.zones.len() == 1 {
            return Err(Refused::NoZones);
        }
        let (_, zone) = self.zones.remove(at);
        self.unpin_what_is_gone();
        Ok(zone)
    }

    /// Moves a zone to another place in the order.
    pub fn move_zone(&mut self, id: ZoneId, to: usize) -> Result<(), Refused> {
        let at = self.zone_index(id).ok_or(Refused::NoZone(id))?;
        if to >= self.zones.len() {
            return Err(Refused::NoPosition(to));
        }
        let zone = self.zones.remove(at);
        self.zones.insert(to, zone);
        Ok(())
    }

    /// Lends a zone to be changed, and gives what `change` gives, or nothing when
    /// there is no such zone. A zone keeps itself whole, and whatever is done to it
    /// it is still the zone it was. Afterwards the pins on what the change took away
    /// are off the panel.
    pub fn change_zone<R>(&mut self, id: ZoneId, change: impl FnOnce(&mut Zone) -> R) -> Option<R> {
        let changed = change(self.zone_mut(id)?);
        self.unpin_what_is_gone();
        Some(changed)
    }

    /// Puts a pin on the panel at `at`, or after the others. A control that is pinned
    /// already is moved, and takes the new label.
    pub fn pin(&mut self, pin: PanelPin, at: Option<usize>) -> Result<(), Refused> {
        if !self.contains(pin.target) {
            return Err(Refused::PinsNothing(pin.target));
        }
        let already = self
            .panel_pins
            .iter()
            .position(|other| other.target == pin.target);
        let others = self.panel_pins.len() - usize::from(already.is_some());
        if others >= MAX_PANEL_PINS {
            return Err(Refused::Full(Limit::Pins));
        }
        let at = at.unwrap_or(others);
        if at > others {
            return Err(Refused::NoPosition(at));
        }
        if let Some(already) = already {
            self.panel_pins.remove(already);
        }
        self.panel_pins.insert(at, pin);
        Ok(())
    }

    /// Takes the pin on a control off the panel, and gives it.
    pub fn unpin(&mut self, control: Control) -> Result<PanelPin, Refused> {
        let pinned = self.panel_pins.iter().position(|pin| pin.target == control);
        let at = pinned.ok_or(Refused::NotPinned(control))?;
        Ok(self.panel_pins.remove(at))
    }

    /// Puts these pins on the panel in place of the ones there, and gives those.
    pub fn set_pins(&mut self, pins: Vec<PanelPin>) -> Result<Vec<PanelPin>, Refused> {
        if pins.len() > MAX_PANEL_PINS {
            return Err(Refused::Full(Limit::Pins));
        }
        for (at, pin) in pins.iter().enumerate() {
            if !self.contains(pin.target) {
                return Err(Refused::PinsNothing(pin.target));
            }
            if pins[..at]
                .iter()
                .any(|earlier| earlier.target == pin.target)
            {
                return Err(Refused::PinTwice(pin.target));
            }
        }
        Ok(std::mem::replace(&mut self.panel_pins, pins))
    }

    fn unpin_what_is_gone(&mut self) {
        let mut pins = std::mem::take(&mut self.panel_pins);
        pins.retain(|pin| self.contains(pin.target));
        self.panel_pins = pins;
    }

    fn zone_mut(&mut self, id: ZoneId) -> Option<&mut Zone> {
        self.zones
            .iter_mut()
            .find_map(|(zone_id, zone)| (*zone_id == id).then_some(zone))
    }

    /// What the parameter at an address may be, resting where a new one rests. Nothing
    /// when the address names nothing here.
    pub fn spec(&self, target: InstrumentParam) -> Option<Spec<'static>> {
        let range = self.range(target)?;
        match target {
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self
                .zone(zone)?
                .graph()
                .module(module)?
                .kind
                .tag()
                .spec(param),
            InstrumentParam::Rack { .. }
            | InstrumentParam::Zone { .. }
            | InstrumentParam::Cable { .. } => Some(range),
        }
    }

    /// [`Instrument::spec`] without regard to where the parameter rests, which is all
    /// that checking or placing a value needs.
    fn range(&self, target: InstrumentParam) -> Option<Spec<'static>> {
        match target {
            InstrumentParam::Rack { param } => Some(param.spec()),
            InstrumentParam::Zone { zone, param } => self.zone(zone).map(|_| param.spec()),
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => {
                let graph = self.zone(zone)?.graph();
                graph.module_param(module, param).map(|_| param.spec())
            }
            InstrumentParam::Cable { zone, cable } => self.zone(zone)?.graph().cable_spec(cable),
        }
    }

    /// The value of the parameter at an address, or nothing when the address names
    /// nothing here.
    pub fn param(&self, target: InstrumentParam) -> Option<f32> {
        match target {
            InstrumentParam::Rack { param } => Some(self.own(param)),
            InstrumentParam::Zone { zone, param } => Some(self.zone(zone)?.param(param)),
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self.zone(zone)?.graph().module_param(module, param),
            InstrumentParam::Cable { zone, cable } => {
                Some(self.zone(zone)?.graph().cable(cable)?.amount)
            }
        }
    }

    /// Whether the parameter at an address would take `value`.
    pub fn check(&self, target: InstrumentParam, value: f32) -> Result<(), ParamError> {
        let range = self.range(target).ok_or(ParamError::Absent)?;
        Ok(range.check(value)?)
    }

    /// Sets the parameter at an address to a value its specification accepts.
    pub fn set_param(&mut self, target: InstrumentParam, value: f32) -> Result<(), ParamError> {
        self.check(target, value)?;
        self.store(target, value);
        Ok(())
    }

    /// Moves the parameter at an address to a place along its dial, from `0.0` to
    /// `1.0`. An address that names nothing is left alone. Nothing is allocated.
    pub fn set_position(&mut self, target: InstrumentParam, position: f32) {
        if let Some(range) = self.range(target) {
            self.store(target, range.denormalize(position));
        }
    }

    fn own(&self, param: RackParam) -> f32 {
        match param {
            RackParam::Gain => self.gain_db,
            RackParam::Pan => self.pan,
            RackParam::Tune => self.tune_semitones,
            RackParam::Cutoff => self.cutoff_hz,
            RackParam::Resonance => self.resonance,
        }
    }

    /// Stores a value that the specification at `target` has accepted.
    fn store(&mut self, target: InstrumentParam, value: f32) {
        match target {
            InstrumentParam::Rack { param } => match param {
                RackParam::Gain => self.gain_db = value,
                RackParam::Pan => self.pan = value,
                RackParam::Tune => self.tune_semitones = value,
                RackParam::Cutoff => self.cutoff_hz = value,
                RackParam::Resonance => self.resonance = value,
            },
            InstrumentParam::Zone { zone, param } => {
                if let Some(zone) = self.zone_mut(zone) {
                    zone.store(param, value);
                }
            }
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => {
                if let Some(zone) = self.zone_mut(zone) {
                    zone.graph_mut().store_module_param(module, param, value);
                }
            }
            InstrumentParam::Cable { zone, cable } => {
                if let Some(zone) = self.zone_mut(zone) {
                    zone.graph_mut().store_cable_amount(cable, value);
                }
            }
        }
    }

    /// One of a sampler's markers, measured against its sample of `frames` frames.
    /// Nothing when there is no such sampler or no sample is loaded.
    pub fn marker(&self, at: MarkerRef, frames: usize) -> Option<Marker> {
        let sampler = self.zone(at.zone)?.graph().sampler(at.module)?;
        sampler.params.marker(at.marker, frames)
    }

    /// Moves one of a sampler's markers to `frame` in its sample of `frames` frames,
    /// stopping short of the marker opposite. Gives the frame it comes to rest at, or
    /// nothing when there is no such sampler or no sample is loaded.
    pub fn move_marker(&mut self, at: MarkerRef, frame: usize, frames: usize) -> Option<usize> {
        let graph = self.zone_mut(at.zone)?.graph_mut();
        graph.move_marker(at.module, at.marker, frame, frames)
    }

    /// Whether `control` names something here.
    pub fn contains(&self, control: Control) -> bool {
        match control {
            Control::Param(target) => self.range(target).is_some(),
            Control::Marker(at) => self
                .zone(at.zone)
                .is_some_and(|zone| zone.graph().sampler(at.module).is_some()),
        }
    }

    /// Whether a macro, a modulation or a note's control may drive `control`: it has
    /// to be here, and able to take a new value while a voice sounds.
    pub fn drivable(&self, control: Control) -> Result<(), Undrivable> {
        if !self.contains(control) {
            return Err(Undrivable::Absent);
        }
        if control.policy().is_automatable() {
            Ok(())
        } else {
            Err(Undrivable::Structural)
        }
    }
}

impl Default for Instrument {
    /// The synth a new rack starts with.
    fn default() -> Self {
        Self::default_synth()
    }
}
