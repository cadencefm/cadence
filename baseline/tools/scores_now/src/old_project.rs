//! Reads a project file in the format of the reference commit and makes the project it
//! describes with the rebuilt model, one edit at a time.
//!
//! This is comparison tooling: it exists so that a project's golden score table has a
//! compiled score to be compared with. Whatever a file holds that the model has no
//! place for, or refuses, is left out of the project and listed, each with what the
//! model said. A file that does not have the form the reference commit writes is not
//! read at all.

use cadence_dsp::biquad::EqPatch;
use cadence_dsp::chorus::ChorusPatch;
use cadence_dsp::delay::DelayPatch;
use cadence_dsp::dynamics::{CompressorPatch, LimiterPatch};
use cadence_dsp::filter::FilterPatch;
use cadence_dsp::reverb::ReverbPatch;
use cadence_dsp::saturate::DrivePatch;
use cadence_id::{
    CableId, DuckId, EffectId, InstanceId, ItemId, LaneId, LinkId, ModulationId, ModulatorId,
    ModuleId, NodeId, RackId, SectionId, ZoneId,
};
use cadence_model::address::{Address, Target};
use cadence_model::arrangement::context::{ConductorParam, VoiceContext, VoiceParam};
use cadence_model::arrangement::item::{ContextMode, Item, Play, What};
use cadence_model::arrangement::lane::{self, Lane, Launch};
use cadence_model::arrangement::param::ContextParam;
use cadence_model::arrangement::section::{Instance, Section, Setting, SettingsRef};
use cadence_model::arrangement::{self, SheetRef};
use cadence_model::groove_bank::GrooveBankRef;
use cadence_model::macros::{self, Binding, Macro, MacroSlot};
use cadence_model::material::kind::ValueUnit;
use cadence_model::material::node::{Body, Node};
use cadence_model::material::nodes;
use cadence_model::material::transform::Transform;
use cadence_model::modulation::{self, Modulation};
use cadence_model::project::{Draft, Edit, Project};
use cadence_model::song;
use cadence_model::timing::{Boundary, EditTiming, LiveTiming};
use cadence_music::curve::Point;
use cadence_music::key::Key;
use cadence_music::note::{
    Note, NoteGate, Offset, Probability, Retrigger, StepCondition, Tone, Tones, Velocity, Written,
};
use cadence_music::pitch::{Degree, Pitch};
use cadence_music::scale::Scale;
use cadence_music::tempo::BarCount;
use cadence_music::time::TimeSignature;
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::name::Name;
use cadence_notation::note::MidiNote;
use cadence_sound::control::{InstrumentParam, MarkerRef};
use cadence_sound::filter_grooves::{FilterGroove, GrooveBank, GrooveSlot, StepsPerBar};
use cadence_sound::instrument::graph::Refused as GraphRefused;
use cadence_sound::instrument::{
    Cable, ChokeGroup, DriveModule, EnvModule, FilterModule, Graph, Instrument, KeyRange,
    LfoModule, LoFiModule, Module, ModuleKind, ModuleParam, NoiseModule, OutModule, PanelPin,
    RackParam, ResonatorModule, SampleMarker, SamplerModule, SamplerParams, VcaModule, VcoModule,
    VelocityRange, VoiceSettings, Zone, ZoneParam,
};
use cadence_sound::mixer::{
    self, Duck, EffectDevice, EffectKind, FilterEffect, LiveFlags, MixerParam, ModKind, ModLink,
    ModTarget, Modulator, Rack, StripParam, StripRef,
};
use cadence_sound::sample::SampleSlice;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::fmt::Display;
use std::path::Path;

type Json = serde_json::Value;

/// Why a file was not read: it does not have the form the reference commit writes.
type Unreadable = String;

/// A project made from a file, the flags the file holds, and what was left out.
pub struct Read {
    pub project: Project,
    pub flags: LiveFlags,
    /// Everything the file holds that is not in the project, each with why.
    pub left_out: Vec<String>,
}

/// Which fields of a file have been read, so that the ones nothing read can be listed.
#[derive(Default)]
struct Doc {
    read: RefCell<HashSet<String>>,
}

/// One object of a file, and where in the file it is.
struct Obj<'a> {
    doc: &'a Doc,
    at: String,
    fields: &'a serde_json::Map<String, Json>,
}

/// An identity of the model, made from the number a file gives it.
trait Ident: Sized + Copy {
    fn numbered(number: u64) -> Option<Self>;
}

macro_rules! ident {
    ($raw:ty: $($id:ty),+) => {$(
        impl Ident for $id {
            fn numbered(number: u64) -> Option<Self> {
                <$id>::new(<$raw>::try_from(number).ok()?)
            }
        }
    )+};
}

ident!(u64: RackId, EffectId, DuckId, LaneId, NodeId, ModulationId, SectionId, InstanceId, ItemId);
ident!(u16: ModulatorId, LinkId, ZoneId, ModuleId, CableId);

/// The choice a file names by its slug.
pub fn choice<T: ChoiceEnum>(slug: &str) -> Option<T> {
    T::ALL.iter().copied().find(|choice| choice.slug() == slug)
}

impl<'a> Obj<'a> {
    fn of(doc: &'a Doc, at: String, json: &'a Json) -> Result<Self, Unreadable> {
        let fields = json.as_object();
        let fields = fields.ok_or_else(|| format!("{at}: not an object"))?;
        Ok(Self { doc, at, fields })
    }

    fn path(&self, key: &str) -> String {
        format!("{}/{key}", self.at)
    }

    /// The field, when it is there and is not null.
    fn get(&self, key: &str) -> Option<&'a Json> {
        self.doc.read.borrow_mut().insert(self.path(key));
        self.fields.get(key).filter(|value| !value.is_null())
    }

    fn need(&self, key: &str) -> Result<&'a Json, Unreadable> {
        self.get(key)
            .ok_or_else(|| format!("{}: missing", self.path(key)))
    }

    fn wrong(&self, key: &str, wanted: &str) -> Unreadable {
        format!("{}: not {wanted}", self.path(key))
    }

    fn opt_f32(&self, key: &str) -> Result<Option<f32>, Unreadable> {
        let number = |value: &Json| value.as_f64().ok_or_else(|| self.wrong(key, "a number"));
        Ok(self.get(key).map(number).transpose()?.map(|n| n as f32))
    }

    fn f32(&self, key: &str) -> Result<f32, Unreadable> {
        self.need(key)?;
        Ok(self.opt_f32(key)?.unwrap_or_default())
    }

    fn opt_int<T: TryFrom<i64>>(&self, key: &str) -> Result<Option<T>, Unreadable> {
        let whole = |value: &Json| {
            let number = value.as_i64().and_then(|number| T::try_from(number).ok());
            number.ok_or_else(|| self.wrong(key, "a whole number that fits"))
        };
        self.get(key).map(whole).transpose()
    }

    fn int<T: TryFrom<i64>>(&self, key: &str) -> Result<T, Unreadable> {
        let held = self.opt_int(key)?;
        held.ok_or_else(|| format!("{}: missing", self.path(key)))
    }

    fn u64(&self, key: &str) -> Result<u64, Unreadable> {
        let number = self.need(key)?.as_u64();
        number.ok_or_else(|| self.wrong(key, "a count"))
    }

    fn opt_bool(&self, key: &str) -> Result<Option<bool>, Unreadable> {
        let flag = |value: &Json| value.as_bool().ok_or_else(|| self.wrong(key, "a flag"));
        self.get(key).map(flag).transpose()
    }

    fn bool(&self, key: &str) -> Result<bool, Unreadable> {
        self.need(key)?;
        Ok(self.opt_bool(key)?.unwrap_or_default())
    }

    fn opt_str(&self, key: &str) -> Result<Option<&'a str>, Unreadable> {
        let text = |value: &'a Json| value.as_str().ok_or_else(|| self.wrong(key, "text"));
        self.get(key).map(text).transpose()
    }

    fn str(&self, key: &str) -> Result<&'a str, Unreadable> {
        self.need(key)?;
        Ok(self.opt_str(key)?.unwrap_or_default())
    }

    fn opt_choice<T: ChoiceEnum>(&self, key: &str) -> Result<Option<T>, Unreadable> {
        let Some(slug) = self.opt_str(key)? else {
            return Ok(None);
        };
        let named = choice(slug);
        named
            .map(Some)
            .ok_or_else(|| format!("{}: {slug:?} names no choice here", self.path(key)))
    }

    fn choice<T: ChoiceEnum>(&self, key: &str) -> Result<T, Unreadable> {
        let held = self.opt_choice(key)?;
        held.ok_or_else(|| format!("{}: missing", self.path(key)))
    }

    fn opt_id<T: Ident>(&self, key: &str) -> Result<Option<T>, Unreadable> {
        if self.get(key).is_none() {
            return Ok(None);
        }
        let number = self.u64(key)?;
        let id = T::numbered(number);
        id.map(Some)
            .ok_or_else(|| format!("{}: {number} is no identity", self.path(key)))
    }

    fn id<T: Ident>(&self, key: &str) -> Result<T, Unreadable> {
        let held = self.opt_id(key)?;
        held.ok_or_else(|| format!("{}: missing", self.path(key)))
    }

    /// The items of a list, or none when the field is not there.
    fn values(&self, key: &str) -> Result<&'a [Json], Unreadable> {
        match self.get(key) {
            None => Ok(&[]),
            Some(value) => {
                let list = value.as_array().ok_or_else(|| self.wrong(key, "a list"))?;
                Ok(list.as_slice())
            }
        }
    }

    /// The objects of a list, or none when the field is not there.
    fn list(&self, key: &str) -> Result<Vec<Obj<'a>>, Unreadable> {
        let values = self.values(key)?.iter().enumerate();
        let objects = values.map(|(n, value)| {
            let at = format!("{}[{n}]", self.path(key));
            Obj::of(self.doc, at, value)
        });
        objects.collect()
    }

    fn ids<T: Ident>(&self, key: &str) -> Result<Vec<T>, Unreadable> {
        let ids = self.values(key)?.iter().map(|value| {
            let id = value.as_u64().and_then(T::numbered);
            id.ok_or_else(|| self.wrong(key, "a list of identities"))
        });
        ids.collect()
    }

    fn opt_obj(&self, key: &str) -> Result<Option<Obj<'a>>, Unreadable> {
        let object = |value| Obj::of(self.doc, self.path(key), value);
        self.get(key).map(object).transpose()
    }

    fn obj(&self, key: &str) -> Result<Obj<'a>, Unreadable> {
        let held = self.opt_obj(key)?;
        held.ok_or_else(|| format!("{}: missing", self.path(key)))
    }

    /// Counts every field beneath as read: for an object left out whole, which is
    /// listed once and not field by field.
    fn skip(&self) {
        fn beneath(read: &mut HashSet<String>, at: &str, json: &Json) {
            match json {
                Json::Object(fields) => {
                    for (key, value) in fields {
                        let path = format!("{at}/{key}");
                        beneath(read, &path, value);
                        read.insert(path);
                    }
                }
                Json::Array(items) => {
                    for (n, item) in items.iter().enumerate() {
                        beneath(read, &format!("{at}[{n}]"), item);
                    }
                }
                _ => {}
            }
        }
        let mut read = self.doc.read.borrow_mut();
        for (key, value) in self.fields {
            let path = self.path(key);
            beneath(&mut read, &path, value);
            read.insert(path);
        }
    }
}

/// Every field under `json` that nothing read.
fn unread(doc: &Doc, at: &str, json: &Json, out: &mut Vec<String>) {
    match json {
        Json::Object(fields) => {
            for (key, value) in fields {
                let path = format!("{at}/{key}");
                if doc.read.borrow().contains(&path) {
                    unread(doc, &path, value, out);
                } else {
                    out.push(format!("{path}: the reader reads no such field"));
                }
            }
        }
        Json::Array(items) => {
            for (n, item) in items.iter().enumerate() {
                unread(doc, &format!("{at}[{n}]"), item, out);
            }
        }
        _ => {}
    }
}

fn open(path: &Path) -> Result<Json, Unreadable> {
    let text = std::fs::read_to_string(path);
    let text = text.map_err(|why| format!("{}: {why}", path.display()))?;
    serde_json::from_str(&text).map_err(|why| format!("{}: {why}", path.display()))
}

/// The groove bank a groove file holds.
pub fn grooves(path: &Path) -> Result<GrooveBank, Unreadable> {
    let json = open(path)?;
    let doc = Doc::default();
    let file = Obj::of(&doc, String::new(), &json)?;
    if file.u64("version")? != 1 {
        return Err("a groove file of another version".into());
    }
    let mut grooves = Vec::new();
    for groove in file.list("grooves")? {
        let whole = |why: String| format!("{}: {why}", groove.at);
        let slot = GrooveSlot::new(groove.int("id")?);
        let slot = slot.ok_or_else(|| whole("no such slot".into()))?;
        let name = Name::new(groove.str("name")?).map_err(|why| whole(why.to_string()))?;
        let category = Name::new(groove.str("category")?);
        let category = category.map_err(|why| whole(why.to_string()))?;
        let resolution = StepsPerBar::new(groove.int("resolution")?);
        let resolution = resolution.ok_or_else(|| whole("no such resolution".into()))?;
        let smooth = groove.bool("smooth_attack")?;
        let steps = groove.values("steps")?.iter().map(|step| {
            let level = step.as_u64().and_then(|level| u8::try_from(level).ok());
            level.ok_or_else(|| whole("a step that is no level".into()))
        });
        let steps: Vec<u8> = steps.collect::<Result<_, _>>()?;
        if groove.int::<usize>("length")? != steps.len() {
            return Err(whole("a length that is not its number of steps".into()));
        }
        let groove = FilterGroove::new(slot, name, category, resolution, smooth, steps);
        grooves.push(groove.map_err(|why| whole(format!("{why:?}")))?);
    }
    let mut unread_fields = Vec::new();
    unread(&doc, "", &json, &mut unread_fields);
    if let Some(field) = unread_fields.first() {
        return Err(field.clone());
    }
    GrooveBank::new(grooves).map_err(|why| format!("{why:?}"))
}

/// The project a file describes, with what of it was left out.
pub fn read(path: &Path) -> Result<Read, Unreadable> {
    read_value(&open(path)?)
}

/// The definition of a node an object of a file gives, with what of it was left out.
pub fn body(json: &Json) -> Result<(Option<Body>, Vec<String>), Unreadable> {
    let doc = Doc::default();
    let body = Obj::of(&doc, String::new(), json)?;
    let mut reader = Reader::titled("A node");
    let made = reader.body("the node", &body)?;
    unread(&doc, "", json, &mut reader.left_out);
    Ok((made, reader.left_out))
}

/// The project a file's contents describe, with what of it was left out.
pub fn read_value(json: &Json) -> Result<Read, Unreadable> {
    let doc = Doc::default();
    let file = Obj::of(&doc, String::new(), json)?;
    if file.u64("version")? != 3 {
        return Err("a project file of another version".into());
    }
    let mut reader = Reader::titled(file.str("title")?);
    reader.song(&file)?;
    let nodes = reader.nodes(&file)?;
    let racks = file.list("racks")?;
    let master = file.obj("master")?;
    for rack in &racks {
        reader.rack(rack)?;
    }
    reader.master(&master)?;
    for rack in &racks {
        reader.strip(rack)?;
    }
    reader.conductor(&file)?;
    let lanes = file.list("lanes")?;
    for lane in &lanes {
        reader.lane(lane)?;
    }
    for rack in racks.iter().chain([&master]) {
        reader.modulators(rack)?;
    }
    let sections = file.list("sections")?;
    let instances = file.list("instances")?;
    for section in &sections {
        reader.section(section)?;
    }
    for instance in &instances {
        reader.instance(instance)?;
    }
    for lane in &lanes {
        reader.placements(lane)?;
    }
    for section in &sections {
        let id: SectionId = section.id("id")?;
        reader.items(section, "items", SheetRef::Section(id))?;
    }
    for instance in &instances {
        let id: InstanceId = instance.id("id")?;
        reader.items(instance, "overrides", SheetRef::Instance(id))?;
    }
    for duck in file.list("ducks")? {
        reader.duck(&duck)?;
    }
    for held in file.list("macros")? {
        reader.held(&held)?;
    }
    for modulation in file.list("modulations")? {
        reader.modulation(&modulation)?;
    }
    for section in &sections {
        let id: SectionId = section.id("id")?;
        reader.settings(section, SettingsRef::Section(id))?;
    }
    for instance in &instances {
        let id: InstanceId = instance.id("id")?;
        reader.settings(instance, SettingsRef::Instance(id))?;
    }
    let flags = reader.flags(&file)?;
    unread(&doc, "", json, &mut reader.left_out);
    reader.finish(flags, &nodes)
}

struct Reader {
    draft: Draft,
    left_out: Vec<String>,
}

/// What one tone of a file is, before the model has taken it.
struct ToneRead {
    pitch: Option<Pitch>,
    velocity: f32,
    gate: f32,
}

impl Reader {
    fn titled(title: &str) -> Self {
        let mut left_out = Vec::new();
        let name = Name::new(title).unwrap_or_else(|why| {
            left_out.push(format!("song title {title:?}: {why}"));
            cadence_notation::name!("Untitled")
        });
        Self {
            draft: Project::titled(name).draft(),
            left_out,
        }
    }

    fn leave(&mut self, what: impl Display, why: impl Display) {
        self.left_out.push(format!("{what}: {why}"));
    }

    /// Makes one change when the project is whole with it, and otherwise leaves it out
    /// and says why. Each change is made after everything it needs, so that what is
    /// refused is the change and nothing made before it.
    fn make(&mut self, what: impl Display, edit: impl Into<Edit>) -> bool {
        let moved = self.draft.parts().driven().count();
        let mut next = self.draft.clone();
        let made = next.apply(edit.into());
        let made = made.and_then(|()| next.clone().finish().map(drop));
        match made {
            Ok(()) => {
                // A change lets go of whatever moved or held something it takes
                // away, and says nothing of it. Nothing here should take anything away.
                let still = next.parts().driven().count();
                if still < moved {
                    let gone = moved - still;
                    self.leave(
                        &what,
                        format!("made, and {gone} moved or held let go by it"),
                    );
                }
                self.draft = next;
                true
            }
            Err(why) => {
                self.leave(what, format!("refused, {why:?}"));
                false
            }
        }
    }

    /// The name the model makes of a file's text, or none with the reason listed.
    fn name<const MAX: usize>(&mut self, what: impl Display, text: &str) -> Option<Name<MAX>> {
        match Name::new(text) {
            Ok(name) => Some(name),
            Err(why) => {
                self.leave(format!("{what}, the name {text:?}"), why);
                None
            }
        }
    }

    /// What `made` is when the model made it, or none with what was offered listed.
    fn kept<T>(&mut self, what: impl Display, offered: impl Display, made: Option<T>) -> Option<T> {
        if made.is_none() {
            self.leave(what, format!("{offered} is refused"));
        }
        made
    }

    fn finish(mut self, flags: LiveFlags, nodes: &[NodeId]) -> Result<Read, Unreadable> {
        let moved = self.draft.parts().driven().count();
        let project = self.draft.finish();
        let project = project.map_err(|why| format!("the project is not whole: {why:?}"))?;
        let still = project.parts().driven().count();
        if still < moved {
            let gone = moved - still;
            let why = format!("{gone} moved or held let go by Draft::finish");
            self.left_out.push(format!("the project: {why}"));
        }
        for &node in nodes {
            if project.nodes().get(node).is_none() {
                let why =
                    "it has no name and nothing reads it, and Draft::finish keeps no such node";
                self.left_out.push(format!("node {node}: {why}"));
            }
        }
        Ok(Read {
            project,
            flags,
            left_out: self.left_out,
        })
    }

    // The song's own settings.

    fn song(&mut self, file: &Obj) -> Result<(), Unreadable> {
        self.make("song bpm", song::Edit::Tempo(file.f32("bpm")?));
        let meter = file.obj("time_signature")?;
        if let Some(meter) = self.meter("song time_signature", &meter)? {
            self.make("song time_signature", song::Edit::TimeSignature(meter));
        }
        if let Some(key) = self.key("song key", file)? {
            self.make("song key", song::Edit::Key(key));
        }
        let bars: usize = file.int("bars")?;
        if let Some(bars) = self.kept("song bars", bars, BarCount::new(bars)) {
            self.make("song bars", song::Edit::Bars(bars));
        }
        self.make("song end", song::Edit::End(file.choice("end")?));
        if let Some(feel) = file.opt_f32("feel")? {
            self.make(format!("song feel {feel}"), song::Edit::Feel(Some(feel)));
        }
        if let Some(bank) = file.opt_obj("groove_bank")? {
            let (path, fingerprint) = (bank.str("path")?, bank.str("fingerprint")?);
            let what = format!("song groove_bank {path:?} {fingerprint:?}");
            match fingerprint.parse() {
                Err(why) => self.leave(what, why),
                Ok(fingerprint) => match GrooveBankRef::new(path, fingerprint) {
                    Err(why) => self.leave(what, format!("{why:?}")),
                    Ok(bank) => drop(self.make(what, song::Edit::GrooveBank(Some(bank)))),
                },
            }
        }
        Ok(())
    }

    /// What the song reads its nodes for: its harmony, and when a launch lands.
    fn conductor(&mut self, file: &Obj) -> Result<(), Unreadable> {
        if let Some(harmony) = file.opt_id::<NodeId>("harmony")? {
            let what = format!("song harmony, node {harmony}");
            self.make(what, song::Edit::Harmony(Some(harmony)));
        }
        let Some(timing) = file.opt_obj("timing")? else {
            return Ok(());
        };
        let launch = timing.obj("launch")?;
        let launch = match launch.str("at")? {
            "now" => Boundary::Now,
            "beat" => Boundary::Beat,
            "bar" => Boundary::Bar,
            "bars" => Boundary::Bars {
                count: launch.int("count")?,
            },
            "cycle" => Boundary::Cycle {
                node: launch.id("node")?,
            },
            other => return Err(format!("{}: {other:?} is no boundary", launch.at)),
        };
        let edits = match timing.str("edits")? {
            "now" => EditTiming::Now,
            "launch" => EditTiming::Launch,
            other => return Err(format!("{}: {other:?} is no edit timing", timing.at)),
        };
        let timing = LiveTiming {
            launch,
            edits,
            late_tolerance_steps: timing.int("late_tolerance_steps")?,
        };
        self.make(
            format!("song timing {timing:?}"),
            song::Edit::Timing(timing),
        );
        Ok(())
    }

    fn meter(&mut self, what: &str, meter: &Obj) -> Result<Option<TimeSignature>, Unreadable> {
        let (numerator, denominator) = (meter.int("numerator")?, meter.int("denominator")?);
        Ok(match TimeSignature::new(numerator, denominator) {
            Ok(meter) => Some(meter),
            Err(why) => {
                self.leave(what, format!("{numerator}/{denominator} is refused, {why}"));
                None
            }
        })
    }

    /// The key an object's `root_midi` and `scale` give.
    fn key(&mut self, what: &str, from: &Obj) -> Result<Option<Key>, Unreadable> {
        let root: u8 = from.int("root_midi")?;
        let scale = from.values("scale")?.iter().map(|semitones| {
            let semitones = semitones.as_i64().and_then(|n| i8::try_from(n).ok());
            semitones.ok_or_else(|| from.wrong("scale", "a list of semitones"))
        });
        let scale: Vec<i8> = scale.collect::<Result<_, _>>()?;
        let root = self.kept(what, format!("root {root}"), MidiNote::new(root));
        let scale = self.kept(what, format!("scale {scale:?}"), Scale::new(&scale).ok());
        Ok(root.zip(scale).map(|(root, scale)| Key::new(root, scale)))
    }

    // Nodes.

    /// Adds the file's nodes, each after the ones it reads, and gives the ones added.
    fn nodes(&mut self, file: &Obj) -> Result<Vec<NodeId>, Unreadable> {
        let mut waiting = Vec::new();
        for node in file.list("nodes")? {
            let id: NodeId = node.id("id")?;
            let name = node.opt_str("name")?;
            let what = match name {
                Some(name) => format!("node {id} {name:?}"),
                None => format!("node {id}"),
            };
            let name = name.and_then(|name| self.name(&what, name));
            let Some(body) = self.body(&what, &node.obj("body")?)? else {
                node.skip();
                continue;
            };
            match Node::new(id, name, body) {
                Ok(node) => waiting.push((what, node)),
                Err(why) => self.leave(what, format!("refused, {why:?}")),
            }
        }
        let mut offered: HashSet<NodeId> = HashSet::new();
        let mut added = Vec::new();
        while !waiting.is_empty() {
            let ready = |node: &Node| node.body().inputs().all(|input| offered.contains(&input));
            let next = waiting.iter().position(|(_, node)| ready(node));
            // A node that reads one the file does not have, or reads itself by way of
            // others, is offered as it is for the model to refuse.
            let (what, node) = waiting.remove(next.unwrap_or(0));
            let id = node.id();
            offered.insert(id);
            if self.make(what, nodes::Edit::Add(node)) {
                added.push(id);
            }
        }
        Ok(added)
    }

    fn body(&mut self, what: &str, body: &Obj) -> Result<Option<Body>, Unreadable> {
        let unit = |body: &Obj| match body.str("unit")? {
            "degrees" => Ok(ValueUnit::Degrees),
            "normalized" => Ok(ValueUnit::Normalized),
            other => Err(format!("{}: {other:?} is no unit", body.at)),
        };
        Ok(Some(match body.str("type")? {
            "notes" => Body::Notes {
                length_steps: body.int("length_steps")?,
                written: self.events(what, body, "events")?.into_iter().collect(),
            },
            "rhythm" => {
                let steps = body.values("steps")?.iter().map(|step| {
                    let hit = step.as_bool();
                    hit.ok_or_else(|| body.wrong("steps", "a list of flags"))
                });
                Body::Rhythm {
                    steps: steps.collect::<Result<_, _>>()?,
                }
            }
            "values" => {
                let points = body.list("points")?;
                let points = points.iter().map(|point| {
                    Ok(Point {
                        step: point.int("step")?,
                        value: point.f32("value")?,
                    })
                });
                Body::Values {
                    unit: unit(body)?,
                    period: body.int("period")?,
                    mode: body.choice("mode")?,
                    points: points.collect::<Result<_, Unreadable>>()?,
                }
            }
            "seeded_values" => Body::SeededValues {
                unit: unit(body)?,
                period: body.int("period")?,
                seed: body.u64("seed")?,
                min: body.f32("min")?,
                max: body.f32("max")?,
            },
            "euclidean" => Body::Euclidean {
                pulses: body.int("pulses")?,
                steps: body.int("steps")?,
                rotation: body.int("rotation")?,
            },
            "apply" => {
                let Some(transform) = self.transform(what, &body.obj("op")?)? else {
                    return Ok(None);
                };
                Body::Apply {
                    transform,
                    bypassed: body.opt_bool("bypassed")?.unwrap_or(false),
                    main: body.id("main")?,
                    sides: body.ids("side")?,
                }
            }
            "variation" => Body::Variation {
                base: body.id("base")?,
                changes: self.changes(what, body, "changes")?,
            },
            other => return Err(format!("{}: {other:?} is no kind of node", body.at)),
        }))
    }

    fn transform(&mut self, what: &str, op: &Obj) -> Result<Option<Transform>, Unreadable> {
        Ok(Some(match op.str("op")? {
            "follow" => Transform::Follow,
            "mask" => Transform::Mask,
            "transpose" => Transform::Transpose {
                semitones: op.int("semitones")?,
            },
            "velocity" => Transform::Velocity {
                scale: op.f32("scale")?,
            },
            "shape" => Transform::Shape,
            "control" => {
                let target = op.str("target")?;
                let Some(target) = self.name(format!("{what}, control"), target) else {
                    return Ok(None);
                };
                Transform::Control { target }
            }
            "notes_from_values" => {
                let (velocity, gate) = (op.f32("velocity")?, op.f32("gate")?);
                let made = Velocity::new(velocity).zip(NoteGate::new(gate));
                let offered = format!("velocity {velocity} with gate {gate}");
                let Some((velocity, gate)) = self.kept(what, offered, made) else {
                    return Ok(None);
                };
                Transform::NotesFromValues {
                    degree_offset: op.int("degree_offset")?,
                    velocity,
                    gate,
                }
            }
            "time_scale" => Transform::TimeScale {
                num: op.int("num")?,
                den: op.int("den")?,
            },
            "swing" => Transform::Swing {
                amount: op.f32("amount")?,
            },
            "ratchet" => Transform::Ratchet {
                count: op.int("count")?,
            },
            "shift" => Transform::Shift {
                steps: op.int("steps")?,
            },
            "reverse" => Transform::Reverse,
            "chance" => Transform::Chance {
                probability: op.f32("probability")?,
                seed: op.int("seed")?,
            },
            "every" => Transform::Every {
                interval: op.int("interval")?,
            },
            "arp" => Transform::Arp {
                mode: op.choice("mode")?,
                rate: op.int("rate")?,
            },
            "range_fold" => Transform::RangeFold {
                low_midi: op.int("low_midi")?,
                high_midi: op.int("high_midi")?,
            },
            "concat" => Transform::Concat,
            "stack" => Transform::Stack,
            other => return Err(format!("{}: {other:?} is no transform", op.at)),
        }))
    }

    fn tone(from: &Obj) -> Result<ToneRead, Unreadable> {
        let degree = from.opt_int::<i16>("degree")?;
        let accidental = from.opt_int::<i8>("accidental")?;
        let midi = from.opt_int::<u8>("midi")?;
        let pitch = match (degree, midi) {
            (Some(degree), None) => Degree::new(degree, accidental.unwrap_or(0)).map(Pitch::Degree),
            (None, Some(midi)) if accidental.is_none() => MidiNote::new(midi).map(Pitch::Midi),
            _ => return Err(format!("{}: neither a degree nor a fixed note", from.at)),
        };
        Ok(ToneRead {
            pitch,
            velocity: from
                .opt_f32("velocity")?
                .unwrap_or(Velocity::DEFAULT.as_f32()),
            gate: from.opt_f32("gate")?.unwrap_or(NoteGate::DEFAULT.as_f32()),
        })
    }

    /// The notes a list of events writes, each with its step.
    fn events(
        &mut self,
        what: &str,
        from: &Obj,
        key: &str,
    ) -> Result<Vec<(u32, Note)>, Unreadable> {
        let mut notes = Vec::new();
        for event in from.list(key)? {
            let step: u32 = event.int("step")?;
            let mut tones = vec![Self::tone(&event)?];
            for tone in event.list("chord")? {
                tones.push(Self::tone(&tone)?);
            }
            let offset = event.opt_f32("offset")?.unwrap_or(0.0);
            let condition = event.opt_obj("condition")?;
            let (turn, every) = match &condition {
                Some(condition) => (condition.int("turn")?, condition.int("every")?),
                None => (1, 1),
            };
            let probability = event.opt_f32("probability")?.unwrap_or(1.0);
            let retrigger: u8 = event.opt_int("retrigger")?.unwrap_or(1);
            let what = format!("{what}, the note at step {step}");

            let made = tones.iter().map(|tone| {
                let pitch = tone.pitch?;
                let velocity = Velocity::new(tone.velocity)?;
                let gate = NoteGate::new(tone.gate)?;
                Some(Tone {
                    pitch,
                    velocity,
                    gate,
                })
            });
            let made: Option<Vec<Tone>> = made.collect();
            let made = made.and_then(|tones| Tones::new(&tones));
            let offered = format!("{} tones as written", tones.len());
            let Some(tones) = self.kept(&what, offered, made) else {
                continue;
            };
            let made = Offset::new(offset);
            let Some(offset) = self.kept(&what, format!("offset {offset}"), made) else {
                continue;
            };
            let made = StepCondition::new(turn, every);
            let offered = format!("condition {turn} of {every}");
            let Some(condition) = self.kept(&what, offered, made) else {
                continue;
            };
            let made = Probability::new(probability);
            let offered = format!("probability {probability}");
            let Some(probability) = self.kept(&what, offered, made) else {
                continue;
            };
            let made = Retrigger::new(retrigger);
            let Some(retrigger) = self.kept(&what, format!("retrigger {retrigger}"), made) else {
                continue;
            };
            notes.push((
                step,
                Note {
                    offset,
                    tones,
                    condition,
                    probability,
                    retrigger,
                },
            ));
        }
        Ok(notes)
    }

    /// What a list of step changes writes over other notes: at each step its notes, or
    /// a rest when it has none.
    fn changes(&mut self, what: &str, from: &Obj, key: &str) -> Result<Written, Unreadable> {
        let mut steps: Vec<(u32, Vec<Note>)> = Vec::new();
        for change in from.list(key)? {
            let step: u32 = change.int("step")?;
            let notes = self.events(what, &change, "events")?;
            let own = notes.iter().all(|(at, _)| *at == step);
            if !own {
                return Err(format!("{}: an event of another step", change.at));
            }
            steps.push((step, notes.into_iter().map(|(_, note)| note).collect()));
        }
        let steps = steps.iter().map(|(step, notes)| (*step, notes.as_slice()));
        Ok(steps.collect())
    }

    // Racks and what they play notes with.

    fn rack(&mut self, rack: &Obj) -> Result<(), Unreadable> {
        let id: RackId = rack.id("id")?;
        let name = rack.str("name")?;
        let what = format!("rack {id} {name:?}");
        let role = rack.str("role")?;
        let voice = rack.opt_obj("voice")?;
        let instrument = match (role, voice) {
            ("voice", Some(voice)) => match self.instrument(&what, &voice)? {
                Some(instrument) => Some(instrument),
                None => {
                    voice.skip();
                    return Ok(());
                }
            },
            ("bus" | "return", None) => None,
            _ => return Err(format!("{}: a {role} with or without a voice", rack.at)),
        };
        let Some(name) = self.name(&what, name) else {
            return Ok(());
        };
        let made = match instrument {
            Some(instrument) => Rack::playing(id, name, instrument),
            None => Rack::empty(id, name),
        };
        self.make(what, mixer::Edit::AddRack(made));
        Ok(())
    }

    fn instrument(&mut self, what: &str, voice: &Obj) -> Result<Option<Instrument>, Unreadable> {
        let kit_name = voice.opt_str("kit_name")?.unwrap_or("");
        let kit_name = match kit_name {
            "" => None,
            name => self.name(format!("{what}, kit"), name),
        };
        let mut zones = Vec::new();
        for zone in voice.list("zones")? {
            let id: ZoneId = zone.id("id")?;
            match self.zone(&format!("{what}, zone {id}"), &zone)? {
                Some(made) => zones.push((id, made)),
                None => zone.skip(),
            }
        }
        let mut instrument = match Instrument::new(kit_name, zones) {
            Ok(instrument) => instrument,
            Err(why) => {
                self.leave(what, format!("its instrument is refused, {why:?}"));
                return Ok(None);
            }
        };
        let own = [
            (RackParam::Gain, "gain_db"),
            (RackParam::Pan, "pan"),
            (RackParam::Tune, "tune_semitones"),
            (RackParam::Cutoff, "cutoff_hz"),
            (RackParam::Resonance, "resonance"),
        ];
        for (param, key) in own {
            let Some(value) = voice.opt_f32(key)? else {
                continue;
            };
            let set = instrument.set_param(InstrumentParam::Rack { param }, value);
            if let Err(why) = set {
                self.leave(format!("{what}, {key} {value}"), format!("refused, {why}"));
            }
        }
        for (n, pin) in voice.list("panel_pins")?.iter().enumerate() {
            let label = pin.opt_str("label")?.unwrap_or("");
            let what = format!("{what}, panel pin {n} {label:?}");
            let label = match label {
                "" => None,
                label => self.name(&what, label),
            };
            let target = pin.obj("target")?;
            let made = match target.str("scope")? {
                "rack" => self
                    .param::<RackParam>(&what, &target)?
                    .map(|param| PanelPin::rack(param, label)),
                "zone" => {
                    let zone = target.id("zone")?;
                    let param = self.param::<ZoneParam>(&what, &target)?;
                    param.map(|param| PanelPin::zone(zone, param, label))
                }
                "module" => {
                    let (zone, module) = (target.id("zone")?, target.id("module")?);
                    let slug = target.str("param")?;
                    match (choice::<ModuleParam>(slug), choice::<SampleMarker>(slug)) {
                        (Some(param), _) => Some(PanelPin::module(zone, module, param, label)),
                        (None, Some(marker)) => Some(PanelPin::marker(zone, module, marker, label)),
                        (None, None) => {
                            self.leave(&what, format!("no parameter is called {slug:?}"));
                            None
                        }
                    }
                }
                "cable" => Some(PanelPin::cable(
                    target.id("zone")?,
                    target.id("cable")?,
                    label,
                )),
                other => return Err(format!("{}: {other:?} is no scope", target.at)),
            };
            let Some(pin) = made else {
                continue;
            };
            if let Err(why) = instrument.pin(pin, None) {
                self.leave(what, format!("refused, {why:?}"));
            }
        }
        Ok(Some(instrument))
    }

    /// The parameter an object's `param` names by its slug.
    fn param<T: ChoiceEnum>(&mut self, what: &str, from: &Obj) -> Result<Option<T>, Unreadable> {
        let slug = from.str("param")?;
        let named = choice(slug);
        if named.is_none() {
            self.leave(what, format!("no parameter is called {slug:?}"));
        }
        Ok(named)
    }

    fn zone(&mut self, what: &str, zone: &Obj) -> Result<Option<Zone>, Unreadable> {
        let name = zone.str("name")?;
        let mut modules = Vec::new();
        let mut samplers = Vec::new();
        for module in zone.list("modules")? {
            let id: ModuleId = module.id("id")?;
            let name = module.str("name")?;
            let what = format!("{what}, module {id} {name:?}");
            let kind = self.module_kind(&what, &module.obj("kind")?)?;
            let bypassed = module.opt_bool("bypassed")?.unwrap_or(false);
            let Some(name) = self.name(&what, name) else {
                continue;
            };
            let kind = match kind.check() {
                Ok(held) => held,
                Err(why) => {
                    self.leave(what, format!("its settings are refused, {why:?}"));
                    continue;
                }
            };
            if matches!(kind, ModuleKind::Sampler(_)) {
                samplers.push((id, kind.clone()));
            }
            modules.push(Module {
                id,
                name,
                kind,
                bypassed,
            });
        }
        let mut graph = loop {
            let refused = match Graph::new(modules.clone(), Vec::new()) {
                Ok(graph) => break graph,
                Err(refused) => refused,
            };
            let module = match refused {
                GraphRefused::ModuleTwice(module)
                | GraphRefused::NotBypassable(module)
                | GraphRefused::Malformed(module, _) => module,
                _ => {
                    self.leave(what, format!("its modules are refused, {refused:?}"));
                    return Ok(None);
                }
            };
            let Some(last) = modules.iter().rposition(|held| held.id == module) else {
                return Err(format!("{}: a refusal that names no module", zone.at));
            };
            modules.remove(last);
            samplers.retain(|(id, _)| modules.iter().any(|held| held.id == *id));
            self.leave(
                format!("{what}, module {module}"),
                format!("refused, {refused:?}"),
            );
        };
        for cable in zone.list("cables")? {
            let id: CableId = cable.id("id")?;
            let (from, to): (ModuleId, ModuleId) =
                (cable.id("from_module")?, cable.id("to_module")?);
            if cable.opt_str("from_port")?.unwrap_or("out") != "out" {
                return Err(format!("{}: from a port that is no output", cable.at));
            }
            let amount = cable.f32("amount")?;
            let port = cable.str("to_port")?;
            let what = format!("{what}, cable {id} from module {from} to {port} of module {to}");
            let Some(to_port) = self.kept(&what, format!("the port {port:?}"), choice(port)) else {
                continue;
            };
            if let Err(why) = graph.add_cable(Cable::new(id, from, to, to_port, amount)) {
                self.leave(format!("{what} at {amount}"), format!("refused, {why:?}"));
            }
        }
        let Some(name) = self.name(what, name) else {
            return Ok(None);
        };
        let mut made = Zone::new(name, graph);

        let (low, high): (u8, u8) = (zone.int("low_midi")?, zone.int("high_midi")?);
        let keys = self.kept(
            what,
            format!("keys {low} to {high}"),
            KeyRange::new(low, high),
        );
        if let Some(keys) = keys {
            made.set_keys(keys);
        }
        // Moving a zone's root moves its samplers' roots with it, so each sampler is
        // given the root the file wrote for it once the zone's is where the file has it.
        let root: u8 = zone.int("root_midi")?;
        if self
            .kept(what, format!("root {root}"), MidiNote::new(root))
            .is_some()
        {
            made.move_root(root);
            for (id, settings) in samplers {
                if let Err(why) = made.graph_mut().set_settings(id, settings) {
                    self.leave(format!("{what}, module {id}"), format!("refused, {why:?}"));
                }
            }
        }
        let low = zone.opt_f32("low_vel")?.unwrap_or(0.0);
        let high = zone.opt_f32("high_vel")?.unwrap_or(1.0);
        let offered = format!("velocities {low} to {high}");
        if let Some(velocities) = self.kept(what, offered, VelocityRange::new(low, high)) {
            made.set_velocities(velocities);
        }
        for (param, key) in [(ZoneParam::Gain, "gain_db"), (ZoneParam::Pan, "pan")] {
            let Some(value) = zone.opt_f32(key)? else {
                continue;
            };
            if let Err(why) = made.set_param(param, value) {
                self.leave(format!("{what}, {key} {value}"), format!("refused, {why}"));
            }
        }
        if let Some(group) = zone.opt_int::<u8>("choke_group")? {
            let made_group = ChokeGroup::new(group);
            let group = self.kept(what, format!("choke group {group}"), made_group);
            made.set_choke_group(group);
        }
        made.set_muted(zone.opt_bool("muted")?.unwrap_or(false));
        made.set_solo(zone.opt_bool("solo")?.unwrap_or(false));

        let voice = zone.obj("voice")?;
        let glide = voice.f32("glide_ms")?;
        let settings = VoiceSettings::default()
            .with_voice_mode(voice.choice("voice_mode")?)
            .with_legato(voice.bool("legato")?)
            .with_pitch_tracking(voice.choice("pitch_tracking")?)
            .with_phase_reset(voice.bool("phase_reset")?);
        made.set_voice(match settings.with_glide_ms(glide) {
            Ok(settings) => settings,
            Err(why) => {
                self.leave(format!("{what}, glide {glide}"), format!("refused, {why}"));
                settings
            }
        });
        Ok(Some(made))
    }

    fn module_kind(&mut self, what: &str, kind: &Obj) -> Result<ModuleKind, Unreadable> {
        Ok(match kind.str("type")? {
            "vco" => ModuleKind::Vco(VcoModule {
                waveform: kind.choice("waveform")?,
                tune_semitones: kind.f32("tune_semitones")?,
                fine_cents: kind.f32("fine_cents")?,
                pulse_width: kind.f32("pulse_width")?,
                phase_deg: kind.f32("phase_deg")?,
                level: kind.f32("level")?,
                pitch_tracking: kind.choice("pitch_tracking")?,
                fixed_hz: kind.f32("fixed_hz")?,
                unison_voices: kind.int("unison_voices")?,
                unison_detune_cents: kind.f32("unison_detune_cents")?,
                unison_width: kind.f32("unison_width")?,
            }),
            "sampler" => {
                let mut slices = Vec::new();
                for slice in kind.list("slices")? {
                    let frame: usize = slice.int("frame")?;
                    let label = slice.opt_str("label")?;
                    let what = format!("{what}, slice at frame {frame}");
                    let label = label.and_then(|label| self.name(what, label));
                    slices.push(SampleSlice { frame, label });
                }
                ModuleKind::Sampler(SamplerModule {
                    path: kind.opt_str("path")?.map(str::to_owned),
                    params: SamplerParams {
                        root_midi: kind.int("root_midi")?,
                        coarse_semitones: kind.int("coarse_semitones")?,
                        fine_cents: kind.f32("fine_cents")?,
                        sample_start: kind.int("sample_start")?,
                        sample_end: kind.int("sample_end")?,
                        loop_mode: kind.choice("loop_mode")?,
                        loop_start: kind.int("loop_start")?,
                        loop_end: kind.int("loop_end")?,
                        loop_xfade_ms: kind.f32("loop_xfade_ms")?,
                        one_shot: kind.bool("one_shot")?,
                        level: kind.f32("level")?,
                    },
                    slices: slices.into_iter().collect(),
                })
            }
            "noise" => ModuleKind::Noise(NoiseModule {
                color: kind.choice("color")?,
                highpass_hz: kind.f32("highpass_hz")?,
                lowpass_hz: kind.f32("lowpass_hz")?,
                level: kind.f32("level")?,
            }),
            "env" => ModuleKind::Env(Self::env(kind)?),
            "lfo" => ModuleKind::Lfo(Self::lfo(kind)?),
            "filter" => ModuleKind::Filter(FilterModule {
                mode: kind.choice("mode")?,
                cutoff_hz: kind.f32("cutoff_hz")?,
                resonance: kind.f32("resonance")?,
                drive: kind.f32("drive")?,
                key_tracking: kind.f32("key_tracking")?,
                vel_amount: kind.f32("vel_amount")?,
                mix: kind.f32("mix")?,
            }),
            "vca" => ModuleKind::Vca(VcaModule {
                gain: kind.f32("gain")?,
                bias: kind.f32("bias")?,
            }),
            "drive" => ModuleKind::Drive(DriveModule {
                mode: kind.choice("mode")?,
                drive: kind.f32("drive")?,
                asymmetry: kind.f32("asymmetry")?,
                block_dc: false,
                tone_hz: kind.f32("tone_hz")?,
                output_db: kind.f32("output_db")?,
                mix: kind.f32("mix")?,
            }),
            "lofi" => ModuleKind::LoFi(LoFiModule {
                bits: kind.f32("bits")?,
                rate_hz: kind.f32("rate_hz")?,
                mix: kind.f32("mix")?,
            }),
            "resonator" => ModuleKind::Resonator(ResonatorModule {
                mode: kind.choice("mode")?,
                pitch_tracking: kind.choice("pitch_tracking")?,
                tune_semitones: kind.f32("tune_semitones")?,
                fine_cents: kind.f32("fine_cents")?,
                fixed_hz: kind.f32("fixed_hz")?,
                structure: kind.f32("structure")?,
                decay_ms: kind.f32("decay_ms")?,
                brightness: kind.f32("brightness")?,
                position: kind.f32("position")?,
                mix: kind.f32("mix")?,
            }),
            "out" => ModuleKind::Out(OutModule {
                gain_db: kind.f32("gain_db")?,
                pan: kind.f32("pan")?,
                spread: kind.f32("spread")?,
            }),
            other => return Err(format!("{}: {other:?} is no kind of module", kind.at)),
        })
    }

    fn env(kind: &Obj) -> Result<EnvModule, Unreadable> {
        Ok(EnvModule {
            mode: kind.choice("mode")?,
            attack_ms: kind.f32("attack_ms")?,
            hold_ms: kind.f32("hold_ms")?,
            decay_ms: kind.f32("decay_ms")?,
            sustain: kind.f32("sustain")?,
            release_ms: kind.f32("release_ms")?,
            trigger_mode: kind.choice("trigger_mode")?,
            delay_ms: kind.f32("delay_ms")?,
            bursts: kind.int("bursts")?,
            burst_spacing_ms: kind.f32("burst_spacing_ms")?,
        })
    }

    fn lfo(kind: &Obj) -> Result<LfoModule, Unreadable> {
        Ok(LfoModule {
            shape: kind.choice("shape")?,
            rate_hz: kind.f32("rate_hz")?,
            sync: kind.bool("sync")?,
            division_steps: kind.f32("division_steps")?,
            retrigger: kind.bool("retrigger")?,
            bipolar: kind.bool("bipolar")?,
        })
    }

    // Strips: effects, faders, where a rack's sound goes.

    fn strip_ref(from: &Obj, key: &str) -> Result<StripRef, Unreadable> {
        let Some(named) = from.opt_obj(key)? else {
            return Ok(StripRef::Master);
        };
        match named.str("kind")? {
            "master" => Ok(StripRef::Master),
            "rack" => Ok(StripRef::Rack(named.id("id")?)),
            other => Err(format!("{}: {other:?} is no strip", named.at)),
        }
    }

    fn master(&mut self, master: &Obj) -> Result<(), Unreadable> {
        if master.str("role")? != "master" || master.u64("id")? != 0 {
            return Err(format!("{}: not a master", master.at));
        }
        if master.opt_obj("voice")?.is_some() {
            return Err(format!("{}: a master that plays notes", master.at));
        }
        let name = master.str("name")?;
        if let Some(name) = self.name("master", name) {
            let strip = StripRef::Master;
            self.make("master name", mixer::Edit::Rename { strip, name });
        }
        self.strip_of("master".into(), StripRef::Master, master)?;
        let Some(out) = master.opt_obj("out")? else {
            return Ok(());
        };
        if Self::strip_ref(&out, "output")? != StripRef::Master {
            return Err(format!("{}: a master with an output", out.at));
        }
        for send in out.list("sends")? {
            let (target, amount) = (send.u64("target")?, send.f32("amount")?);
            let why = "the master is a strip, and a strip has no sends";
            self.leave(format!("master send to rack {target} at {amount}"), why);
        }
        Ok(())
    }

    fn strip(&mut self, rack: &Obj) -> Result<(), Unreadable> {
        let id: RackId = rack.id("id")?;
        let what = format!("rack {id}");
        self.strip_of(what.clone(), StripRef::Rack(id), rack)?;
        let Some(out) = rack.opt_obj("out")? else {
            return Ok(());
        };
        let to = Self::strip_ref(&out, "output")?;
        if to != StripRef::Master {
            let what = format!("{what}, output to {to}");
            self.make(what, mixer::Edit::Output { rack: id, to });
        }
        for send in out.list("sends")? {
            let (target, amount): (RackId, f32) = (send.id("target")?, send.f32("amount")?);
            let what = format!("{what}, send to rack {target} at {amount}");
            let param = MixerParam::Send { rack: id, target };
            self.make(what, Edit::set(Address::Mixer(param), amount));
        }
        Ok(())
    }

    /// A strip's effects, fader and pan.
    fn strip_of(&mut self, what: String, strip: StripRef, from: &Obj) -> Result<(), Unreadable> {
        for device in from.list("chain")? {
            let id: EffectId = device.id("id")?;
            let name = device.str("name")?;
            let what = format!("{what}, effect {id} {name:?}");
            let bypassed = device.bool("bypassed")?;
            let settings = Self::effect_kind(&device.obj("kind")?)?;
            let Some(settings) = settings else {
                device.skip();
                self.leave(what, "its filter follows a groove slot no bank has");
                continue;
            };
            let Some(name) = self.name(&what, name) else {
                continue;
            };
            match EffectDevice::new(id, name, bypassed, settings) {
                Ok(effect) => {
                    let slot = None;
                    let edit = mixer::Edit::AddEffect {
                        strip,
                        effect,
                        slot,
                    };
                    self.make(what, edit);
                }
                Err(why) => self.leave(what, format!("its settings are refused, {why}")),
            }
        }
        let Some(out) = from.opt_obj("out")? else {
            return Ok(());
        };
        for (param, key) in [(StripParam::Gain, "gain"), (StripParam::Pan, "pan")] {
            let Some(value) = out.opt_f32(key)? else {
                continue;
            };
            let address = Address::Mixer(MixerParam::Strip { strip, param });
            self.make(format!("{what}, {key} {value}"), Edit::set(address, value));
        }
        Ok(())
    }

    /// The settings of an effect, unless it is a filter naming a slot no bank has.
    fn effect_kind(kind: &Obj) -> Result<Option<EffectKind>, Unreadable> {
        let patch = kind.obj("patch")?;
        Ok(Some(match kind.str("type")? {
            "delay" => EffectKind::Delay(DelayPatch {
                mode: patch.choice("mode")?,
                steps: patch.f32("steps")?,
                feedback: patch.f32("feedback")?,
                mix: patch.f32("mix")?,
                // The released format has no high cut; a delay read from it rests open.
                ..DelayPatch::default()
            }),
            "reverb" => EffectKind::Reverb(ReverbPatch {
                size: patch.f32("size")?,
                decay_seconds: patch.f32("decay_seconds")?,
                damping_hz: patch.f32("damping_hz")?,
                predelay_ms: patch.f32("predelay_ms")?,
                mix: patch.f32("mix")?,
                width: patch.f32("width")?,
            }),
            "eq" => EffectKind::Eq(EqPatch {
                hpf_hz: patch.f32("hpf_hz")?,
                low_db: patch.f32("low_db")?,
                mid_db: patch.f32("mid_db")?,
                mid_hz: patch.f32("mid_hz")?,
                mid_q: patch.f32("mid_q")?,
                high_db: patch.f32("high_db")?,
            }),
            "chorus" => EffectKind::Chorus(ChorusPatch {
                rate_hz: patch.f32("rate_hz")?,
                depth: patch.f32("depth")?,
                width: patch.f32("width")?,
                mix: patch.f32("mix")?,
                ..ChorusPatch::default()
            }),
            "drive" => EffectKind::Drive(DrivePatch {
                mode: patch.choice("mode")?,
                drive: patch.f32("drive")?,
                asymmetry: patch.f32("asymmetry")?,
                tone_hz: patch.f32("tone_hz")?,
                output_db: patch.f32("output_db")?,
                mix: patch.f32("mix")?,
                // Nor a DC block: a drive read from it has none set.
                block_dc: false,
            }),
            "filter" => {
                let Some(env_pattern) = GrooveSlot::new(patch.int("env_pattern")?) else {
                    return Ok(None);
                };
                EffectKind::Filter(FilterEffect {
                    patch: FilterPatch {
                        mode: patch.choice("mode")?,
                        cutoff_hz: patch.f32("cutoff_hz")?,
                        resonance: patch.f32("resonance")?,
                        drive: patch.f32("drive")?,
                        mix: patch.f32("mix")?,
                        env_amount: patch.f32("env_amount")?,
                        env_decay_ms: patch.f32("env_decay_ms")?,
                    },
                    env_pattern,
                    env_node_id: patch.opt_id("env_node_id")?,
                })
            }
            "compressor" => EffectKind::Compressor(CompressorPatch {
                threshold_db: patch.f32("threshold_db")?,
                ratio: patch.f32("ratio")?,
                attack_ms: patch.f32("attack_ms")?,
                release_ms: patch.f32("release_ms")?,
                makeup_db: patch.f32("makeup_db")?,
                mix: patch.f32("mix")?,
            }),
            "limiter" => EffectKind::Limiter(LimiterPatch {
                ceiling_db: patch.f32("ceiling_db")?,
                input_drive_db: patch.f32("input_drive_db")?,
                release_ms: patch.f32("release_ms")?,
                mix: patch.f32("mix")?,
            }),
            other => return Err(format!("{}: {other:?} is no kind of effect", kind.at)),
        }))
    }

    /// A strip's modulators and the links from them.
    fn modulators(&mut self, from: &Obj) -> Result<(), Unreadable> {
        let (strip, what) = match from.u64("id")? {
            0 => (StripRef::Master, "master".to_owned()),
            _ => {
                let id: RackId = from.id("id")?;
                (StripRef::Rack(id), format!("rack {id}"))
            }
        };
        for modulator in from.list("modulators")? {
            let id: ModulatorId = modulator.id("id")?;
            let name = modulator.str("name")?;
            let what = format!("{what}, modulator {id} {name:?}");
            let kind = modulator.obj("kind")?;
            let kind = match kind.str("type")? {
                "lfo" => ModKind::Lfo(Self::lfo(&kind)?),
                "env" => ModKind::Env(Self::env(&kind)?),
                other => return Err(format!("{}: {other:?} is no modulator", kind.at)),
            };
            let bypassed = modulator.opt_bool("bypassed")?.unwrap_or(false);
            let trigger = modulator.opt_id("trigger_lane")?;
            let Some(name) = self.name(&what, name) else {
                continue;
            };
            match Modulator::new(id, name, kind, bypassed, trigger) {
                Ok(modulator) => {
                    let edit = mixer::Edit::AddModulator { strip, modulator };
                    self.make(what, edit);
                }
                Err(why) => self.leave(what, format!("its settings are refused, {why}")),
            }
        }
        for link in from.list("mod_links")? {
            let id: LinkId = link.id("id")?;
            let what = format!("{what}, modulation link {id}");
            let target = link.obj("target")?;
            let target = match target.str("scope")? {
                "out" => self
                    .param(&what, &target)?
                    .map(|param| ModTarget::Strip { param }),
                "send" => Some(ModTarget::Send {
                    target: target.id("target")?,
                }),
                "effect" => {
                    let device = target.id("device")?;
                    let param = self.param(&what, &target)?;
                    param.map(|param| ModTarget::Effect { device, param })
                }
                other => return Err(format!("{}: {other:?} is no scope", target.at)),
            };
            let (from_mod, amount) = (link.id("from_mod")?, link.f32("amount")?);
            let Some(target) = target else {
                continue;
            };
            match ModLink::new(id, from_mod, target, amount) {
                Ok(link) => drop(self.make(what, mixer::Edit::AddLink { strip, link })),
                Err(why) => self.leave(what, format!("the depth {amount} is refused, {why}")),
            }
        }
        Ok(())
    }

    fn duck(&mut self, duck: &Obj) -> Result<(), Unreadable> {
        let id: DuckId = duck.id("id")?;
        let name = duck.str("name")?;
        let what = format!("duck {id} {name:?}");
        let source: LaneId = duck.id("source_lane")?;
        let target = Self::strip_ref(duck, "target")?;
        let (depth, recovery) = (duck.f32("depth")?, duck.f32("recovery_ms")?);
        let Some(name) = self.name(&what, name) else {
            return Ok(());
        };
        match Duck::new(id, name, source, target, depth, recovery) {
            Ok(duck) => drop(self.make(what, mixer::Edit::PutDuck(duck))),
            Err(why) => self.leave(what, format!("refused, {why}")),
        }
        Ok(())
    }

    // The arrangement.

    /// What an object's `voice` sets, as far as the model takes it.
    fn voice(&mut self, what: &str, from: &Obj) -> Result<Vec<(VoiceParam, f32)>, Unreadable> {
        let Some(voice) = from.opt_obj("voice")? else {
            return Ok(Vec::new());
        };
        let transpose = voice.opt_int::<i16>("transpose")?.map(f32::from);
        let set = [
            (VoiceParam::Transpose, transpose),
            (VoiceParam::Dynamics, voice.opt_f32("dynamics")?),
            (VoiceParam::Feel, voice.opt_f32("feel")?),
        ];
        let mut taken = Vec::new();
        for (param, value) in set {
            let Some(value) = value else {
                continue;
            };
            match param.spec().check(value) {
                Ok(held) => taken.push((param, held)),
                Err(why) => {
                    let what = format!("{what}, {} {value}", param.slug());
                    self.leave(what, format!("refused, {why}"));
                }
            }
        }
        Ok(taken)
    }

    fn lane(&mut self, lane: &Obj) -> Result<(), Unreadable> {
        let id: LaneId = lane.id("id")?;
        let name = lane.str("name")?;
        let what = format!("lane {id} {name:?}");
        let rack: RackId = lane.id("rack")?;
        let voice = self.voice(&what, lane)?;
        let mut launches = Vec::new();
        for launch in lane.list("launch")? {
            launches.push(Launch {
                node: launch.id("node")?,
                phase: launch.opt_choice("phase")?.unwrap_or_default(),
                offset: launch.opt_int("offset_steps")?.unwrap_or(0),
            });
        }
        let name = self.name(&what, name);
        let made = name.is_some_and(|name| {
            self.make(&what, arrangement::Edit::AddLane(Lane::new(id, name, rack)))
        });
        for (param, value) in voice {
            let what = format!("{what}, {} {value}", param.slug());
            let param = ContextParam::Lane { lane: id, param };
            match made {
                true => drop(self.make(what, Edit::set(Address::Arrangement(param), value))),
                false => self.leave(what, "its lane is not in the project"),
            }
        }
        for launch in launches {
            let what = format!("{what}, launch of node {}", launch.node);
            let edit = lane::Edit::Launch(launch);
            match made {
                true => drop(self.make(what, arrangement::Edit::Lane { lane: id, edit })),
                false => self.leave(what, "its lane is not in the project"),
            }
        }
        Ok(())
    }

    /// The items a lane has on the song's own sheet.
    fn placements(&mut self, lane: &Obj) -> Result<(), Unreadable> {
        let id: LaneId = lane.id("id")?;
        for placement in lane.list("placements")? {
            self.play(id, &placement, SheetRef::Song)?;
        }
        Ok(())
    }

    /// The items a section or an instance has on its sheet.
    fn items(&mut self, from: &Obj, key: &str, at: SheetRef) -> Result<(), Unreadable> {
        for item in from.list(key)? {
            let lane: LaneId = item.id("lane")?;
            match item.str("kind")? {
                "play" => self.play(lane, &item.obj("placement")?, at)?,
                "silence" => {
                    let id: ItemId = item.id("id")?;
                    let (start, length) = (item.int("start_step")?, item.int("length_steps")?);
                    let what = format!("silence {id} on lane {lane} of {}", sheet(at));
                    self.item(what, at, Item::new(id, lane, start, length, What::Silence));
                }
                other => return Err(format!("{}: {other:?} is no kind of item", item.at)),
            }
        }
        Ok(())
    }

    fn item<E: std::fmt::Debug>(&mut self, what: String, at: SheetRef, item: Result<Item, E>) {
        match item {
            Ok(item) => drop(self.make(what, arrangement::Edit::AddItem { at, item })),
            Err(why) => self.leave(what, format!("refused, {why:?}")),
        }
    }

    fn play(&mut self, lane: LaneId, placement: &Obj, at: SheetRef) -> Result<(), Unreadable> {
        let id: ItemId = placement.id("id")?;
        let node: NodeId = placement.id("node")?;
        let what = format!(
            "item {id} on lane {lane} of {}, playing node {node}",
            sheet(at)
        );
        let context = match placement.opt_obj("context")? {
            None => ContextMode::Follow,
            Some(context) => match context.str("mode")? {
                "follow" => ContextMode::Follow,
                "own" => ContextMode::Own,
                "instance" => ContextMode::Instance(context.id("instance")?),
                other => return Err(format!("{}: {other:?} is no context", context.at)),
            },
        };
        let mut voice = VoiceContext::default();
        for (param, value) in self.voice(&what, placement)? {
            voice = voice
                .with(param, Some(value))
                .map_err(|why| format!("{}: a checked value refused, {why}", placement.at))?;
        }
        let play = Play {
            node,
            phase: placement.opt_choice("phase")?.unwrap_or_default(),
            offset: placement.opt_int("offset_steps")?.unwrap_or(0),
            context,
            voice,
            exceptions: self.changes(&what, placement, "exceptions")?,
        };
        let (start, length) = (placement.int("start_step")?, placement.int("length_steps")?);
        self.item(
            what,
            at,
            Item::new(id, lane, start, length, What::Play(play)),
        );
        Ok(())
    }

    fn section(&mut self, section: &Obj) -> Result<(), Unreadable> {
        let id: SectionId = section.id("id")?;
        let name = section.str("name")?;
        let what = format!("section {id} {name:?}");
        let length = section.int("length_steps")?;
        if let Some(name) = self.name(&what, name) {
            let edit = arrangement::Edit::AddSection(Section::new(id, name, length));
            self.make(what, edit);
        }
        Ok(())
    }

    fn instance(&mut self, instance: &Obj) -> Result<(), Unreadable> {
        let id: InstanceId = instance.id("id")?;
        let (section, start): (SectionId, u32) =
            (instance.id("section")?, instance.int("start_step")?);
        let what = format!("instance {id} of section {section} at step {start}");
        let edit = arrangement::Edit::AddInstance(Instance::new(id, section, start));
        self.make(what, edit);
        Ok(())
    }

    /// What a section or an instance sets for as long as it plays.
    fn settings(&mut self, from: &Obj, at: SettingsRef) -> Result<(), Unreadable> {
        let what = match at {
            SettingsRef::Section(id) => format!("section {id}"),
            SettingsRef::Instance(id) => format!("instance {id}"),
        };
        let setting = |setting| arrangement::Edit::Setting { at, setting };
        if let Some(conductor) = from.opt_obj("conductor")? {
            if let Some(key) = conductor.opt_obj("key")? {
                let what = format!("{what}, key");
                if let Some(key) = self.key(&what, &key)? {
                    self.make(what, setting(Setting::Key(Some(key))));
                }
            }
            if let Some(harmony) = conductor.opt_id::<NodeId>("harmony")? {
                let what = format!("{what}, harmony, node {harmony}");
                self.make(what, setting(Setting::Harmony(Some(harmony))));
            }
            if let Some(meter) = conductor.opt_obj("time_signature")? {
                let what = format!("{what}, time_signature");
                if let Some(meter) = self.meter(&what, &meter)? {
                    self.make(what, setting(Setting::TimeSignature(Some(meter))));
                }
            }
            let set = [
                (ConductorParam::Tempo, conductor.opt_f32("tempo")?),
                (ConductorParam::Feel, conductor.opt_f32("feel")?),
            ];
            for (param, value) in set {
                let Some(value) = value else {
                    continue;
                };
                let what = format!("{what}, {} {value}", param.slug());
                let param = ContextParam::Conductor { at, param };
                self.make(what, Edit::set(Address::Arrangement(param), value));
            }
        }
        for (n, pin) in from.values("values")?.iter().enumerate() {
            let path = format!("{}[{n}]", from.path("values"));
            let pair = pin.as_array().filter(|pair| pair.len() == 2);
            let pair = pair.ok_or_else(|| format!("{path}: not an address and a value"))?;
            let value = pair[1].as_f64();
            let value = value.ok_or_else(|| format!("{path}: not a value"))? as f32;
            let address = Obj::of(from.doc, format!("{path}[0]"), &pair[0])?;
            let what = format!("{what}, pin of {} at {value}", pair[0]);
            match self.target(&what, &address)? {
                None => {}
                Some(Target::Param(address)) => {
                    let value = Some(value);
                    self.make(what, setting(Setting::Pin { address, value }));
                }
                Some(Target::Marker { .. }) => {
                    let why = "a pin holds an Address, and a sampler's marker has none";
                    self.leave(what, why);
                }
            }
        }
        for (n, pair) in from.values("node_overrides")?.iter().enumerate() {
            let path = format!("{}[{n}]", from.path("node_overrides"));
            let ids = pair.as_array().filter(|pair| pair.len() == 2).map(|pair| {
                let id = |value: &Json| value.as_u64().and_then(NodeId::numbered);
                id(&pair[0]).zip(id(&pair[1]))
            });
            let (node, stand_in) = ids
                .flatten()
                .ok_or_else(|| format!("{path}: not two nodes"))?;
            let what = format!("{what}, node {stand_in} standing in for node {node}");
            let stand_in = Some(stand_in);
            self.make(what, setting(Setting::StandIn { node, stand_in }));
        }
        Ok(())
    }

    // What moves parameters.

    /// What an address of the file names in the model. None, with the reason listed,
    /// when the model has no such thing.
    fn target(&mut self, what: &str, from: &Obj) -> Result<Option<Target>, Unreadable> {
        let on_rack = |rack: RackId, param: InstrumentParam| {
            Some(Target::Param(Address::Instrument { rack, param }))
        };
        let mixed = |param: MixerParam| Some(Target::Param(Address::Mixer(param)));
        let context = |param: ContextParam| Some(Target::Param(Address::Arrangement(param)));
        Ok(match from.str("kind")? {
            "rack" => {
                let rack = from.id("rack")?;
                let param = self.param(what, from)?;
                param.and_then(|param| on_rack(rack, InstrumentParam::Rack { param }))
            }
            "zone" => {
                let (rack, zone) = (from.id("rack")?, from.id("zone")?);
                let param = self.param(what, from)?;
                param.and_then(|param| on_rack(rack, InstrumentParam::Zone { zone, param }))
            }
            "module" => {
                let (rack, zone, module) = (from.id("rack")?, from.id("zone")?, from.id("module")?);
                let slug = from.str("param")?;
                match (choice::<ModuleParam>(slug), choice::<SampleMarker>(slug)) {
                    (Some(param), _) => {
                        let param = InstrumentParam::Module {
                            zone,
                            module,
                            param,
                        };
                        on_rack(rack, param)
                    }
                    (None, Some(marker)) => {
                        let at = MarkerRef {
                            zone,
                            module,
                            marker,
                        };
                        Some(Target::Marker { rack, at })
                    }
                    (None, None) => {
                        self.leave(what, format!("no parameter is called {slug:?}"));
                        None
                    }
                }
            }
            "cable" => {
                let (rack, zone, cable) = (from.id("rack")?, from.id("zone")?, from.id("cable")?);
                on_rack(rack, InstrumentParam::Cable { zone, cable })
            }
            "out" => {
                let strip = Self::strip_ref(from, "rack")?;
                let param = self.param(what, from)?;
                param.and_then(|param| mixed(MixerParam::Strip { strip, param }))
            }
            "send" => match Self::strip_ref(from, "rack")? {
                StripRef::Rack(rack) => {
                    let target = from.id("target")?;
                    mixed(MixerParam::Send { rack, target })
                }
                StripRef::Master => {
                    from.u64("target")?;
                    self.leave(what, "the master is a strip, and a strip has no sends");
                    None
                }
            },
            "effect" => {
                let device = from.id("device")?;
                let param = self.param(what, from)?;
                param.and_then(|param| mixed(MixerParam::Effect { device, param }))
            }
            "rack_mod" => {
                let (strip, modulator) = (Self::strip_ref(from, "rack")?, from.id("modulator")?);
                let param = self.param(what, from)?;
                param.and_then(|param| {
                    mixed(MixerParam::Modulator {
                        strip,
                        modulator,
                        param,
                    })
                })
            }
            "rack_mod_link" => {
                let (strip, link) = (Self::strip_ref(from, "rack")?, from.id("link")?);
                mixed(MixerParam::ModLink { strip, link })
            }
            "macro" => {
                let index: u8 = from.int("index")?;
                let slot = index.checked_add(1).and_then(MacroSlot::new);
                let slot = self.kept(what, format!("macro index {index}"), slot);
                slot.map(|slot| Target::Param(Address::Macro(slot)))
            }
            "node" => {
                let node = from.id("node")?;
                let param = self.param(what, from)?;
                param.map(|param| Target::Param(Address::Node { node, param }))
            }
            "lane" => {
                let lane = from.id("lane")?;
                let param = self.slot(what, from)?;
                param.and_then(|param| context(ContextParam::Lane { lane, param }))
            }
            "placement" => {
                let item = from.id("placement")?;
                let param = self.slot(what, from)?;
                param.and_then(|param| context(ContextParam::Item { item, param }))
            }
            "song" => {
                let param = self.slot(what, from)?;
                param.map(|param| Target::Param(Address::Song(param)))
            }
            "section" => {
                let at = SettingsRef::Section(from.id("section")?);
                let param = self.slot(what, from)?;
                param.and_then(|param| context(ContextParam::Conductor { at, param }))
            }
            other => return Err(format!("{}: {other:?} is no kind of address", from.at)),
        })
    }

    /// The setting an object's `slot` names by its slug.
    fn slot<T: ChoiceEnum>(&mut self, what: &str, from: &Obj) -> Result<Option<T>, Unreadable> {
        let slug = from.str("slot")?;
        let named = choice(slug);
        if named.is_none() {
            self.leave(what, format!("no setting is called {slug:?}"));
        }
        Ok(named)
    }

    fn held(&mut self, held: &Obj) -> Result<(), Unreadable> {
        let index: u8 = held.int("index")?;
        let name = held.str("name")?;
        let value = held.f32("value")?;
        let bindings = held.list("bindings")?;
        let what = format!("macro {index} {name:?}");
        let slot = index.checked_add(1).and_then(MacroSlot::new);
        let slot = self.kept(&what, format!("index {index}"), slot);
        let name = self.name(&what, name);
        let made = slot.zip(name).and_then(|(slot, name)| {
            let turned = Macro::new(name).turned(value);
            match turned {
                Ok(held) => Some((slot, held)),
                Err(why) => {
                    self.leave(&what, format!("turned to {value} is refused, {why}"));
                    None
                }
            }
        });
        let added = made.and_then(|(slot, held)| {
            let added = self.make(&what, macros::Edit::Add { slot, held });
            added.then_some(slot)
        });
        for binding in bindings {
            let (from, to) = (binding.f32("min")?, binding.f32("max")?);
            let address = binding.obj("target")?;
            let what = format!(
                "{what}, binding of {} from {from} to {to}",
                Json::Object(address.fields.clone())
            );
            let target = self.target(&what, &address)?;
            let (Some(slot), Some(target)) = (added, target) else {
                if added.is_none() {
                    self.leave(what, "its macro is not in the project");
                }
                continue;
            };
            match Binding::new(target, from, to) {
                Ok(binding) => drop(self.make(what, macros::Edit::Bind { slot, binding })),
                Err(why) => self.leave(what, format!("refused, {why:?}")),
            }
        }
        Ok(())
    }

    fn modulation(&mut self, modulation: &Obj) -> Result<(), Unreadable> {
        let id: ModulationId = modulation.id("id")?;
        let name = modulation.str("name")?;
        let node: NodeId = modulation.id("node")?;
        let address = modulation.obj("target")?;
        let what = format!(
            "modulation {id} {name:?} of {} by node {node}",
            Json::Object(address.fields.clone())
        );
        let target = self.target(&what, &address)?;
        let name = self.name(&what, name);
        if let Some((target, name)) = target.zip(name) {
            let modulation = Modulation {
                id,
                name,
                target,
                node,
            };
            self.make(what, modulation::Edit::Add(modulation));
        }
        Ok(())
    }

    fn flags(&mut self, file: &Obj) -> Result<LiveFlags, Unreadable> {
        let Some(flags) = file.opt_obj("flags")? else {
            return Ok(LiveFlags::default());
        };
        let lanes = |key| Ok::<BTreeSet<LaneId>, Unreadable>(flags.ids(key)?.into_iter().collect());
        let racks = |key| Ok::<BTreeSet<RackId>, Unreadable>(flags.ids(key)?.into_iter().collect());
        Ok(LiveFlags {
            muted_lanes: lanes("muted_lanes")?,
            solo_lanes: lanes("solo_lanes")?,
            muted_racks: racks("muted_racks")?,
            solo_racks: racks("solo_racks")?,
            master_muted: flags.opt_bool("master_muted")?.unwrap_or(false),
        })
    }
}

fn sheet(at: SheetRef) -> String {
    match at {
        SheetRef::Song => "the song".into(),
        SheetRef::Section(id) => format!("section {id}"),
        SheetRef::Instance(id) => format!("instance {id}"),
    }
}
