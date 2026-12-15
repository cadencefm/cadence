//! A zone's graph: its modules and the cables between them.

use super::cable::{Cable, InPort};
use super::compile::{compile, CompiledGraph};
use super::modules::{
    cable_amount_spec, Malformed, Module, ModuleKind, ModuleKindTag, OutModule, SamplerModule,
};
use super::params::{ModuleParam, SampleMarker};
use super::PartName;
use cadence_id::{id, CableId, ModuleId};
use cadence_notation::name;
use cadence_notation::spec::{Refusal, Spec};

/// The most modules a graph holds.
pub const MAX_MODULES_PER_ZONE: usize = 24;
/// The most of them that are resonators.
pub const MAX_RESONATORS_PER_ZONE: usize = 4;
/// The most cables a graph holds.
pub const MAX_CABLES_PER_ZONE: usize = 64;

/// What a graph holds so many of and no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// [`MAX_MODULES_PER_ZONE`].
    Modules,
    /// [`MAX_RESONATORS_PER_ZONE`].
    Resonators,
    /// [`MAX_CABLES_PER_ZONE`].
    Cables,
}

impl Limit {
    /// The most a graph holds of what this limits.
    const fn most(self) -> usize {
        match self {
            Self::Modules => MAX_MODULES_PER_ZONE,
            Self::Resonators => MAX_RESONATORS_PER_ZONE,
            Self::Cables => MAX_CABLES_PER_ZONE,
        }
    }

    /// Whether a graph holds `count` of what this limits, or why it does not.
    pub(super) const fn holds(self, count: usize) -> Result<(), Refused> {
        if count > self.most() {
            Err(Refused::Full(self))
        } else {
            Ok(())
        }
    }
}

/// Why modules and cables are not a graph, or why a graph did not take a change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// More of something than a graph holds.
    Full(Limit),
    /// Two modules with one identity.
    ModuleTwice(ModuleId),
    /// Two cables with one identity.
    CableTwice(CableId),
    /// A module that is named and is not there.
    NoModule(ModuleId),
    /// A cable that is named and is not there.
    NoCable(CableId),
    /// A graph has one output. This is how many it would have had.
    Outputs(usize),
    /// A module the signal cannot pass by, bypassed.
    NotBypassable(ModuleId),
    /// A module whose settings cannot go in a zone.
    Malformed(ModuleId, Malformed),
    /// Settings of another kind than the module they were offered to.
    OtherKind {
        module: ModuleId,
        is: ModuleKindTag,
        offered: ModuleKindTag,
    },
    /// A cable from a module that has no output.
    NoOutput { cable: CableId, module: ModuleId },
    /// A cable into an input its module does not have.
    NoInput {
        cable: CableId,
        module: ModuleId,
        port: InPort,
    },
    /// A cable carrying an amount the input it arrives at refuses.
    Amount { cable: CableId, refusal: Refusal },
    /// A cable between two ports that `with` already runs between.
    SameRun { cable: CableId, with: CableId },
}

/// The modules of a zone and the cables between them.
///
/// It has between one and [`MAX_MODULES_PER_ZONE`] modules, no two with one identity,
/// each with settings that can go in a zone, exactly one of them the output and at
/// most [`MAX_RESONATORS_PER_ZONE`] of them resonators. It has at most
/// [`MAX_CABLES_PER_ZONE`] cables, no two with one identity or between the same two
/// ports, each from a module with an output into an input its module has, carrying an
/// amount that input accepts. A cable may run forwards, backwards or into the module
/// it came from. Every change keeps all of this or is refused.
///
/// Every change works out again the order it runs in, with lists of its own on the heap.
/// A graph is changed away from the audio thread, which only follows the order it is
/// handed.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    modules: Vec<Module>,
    cables: Vec<Cable>,
    /// Where the output is among the modules.
    out: usize,
    /// The modules and cables in the order they run, as they now are. It is large, and
    /// kept apart so that a graph, and the zone that holds it, stay small to move.
    compiled: Box<CompiledGraph>,
}

impl Graph {
    /// The sampler of [`Self::sample_player`], and the output it is cabled to.
    pub const SAMPLER: ModuleId = id!(ModuleId(1));
    pub const OUT: ModuleId = id!(ModuleId(2));

    /// A sampler with no sample yet, cabled to the output.
    pub fn sample_player() -> Self {
        Self::of(
            vec![
                Module::new(
                    Self::SAMPLER,
                    name!("Sampler"),
                    ModuleKind::Sampler(SamplerModule::default()),
                ),
                Module::new(
                    Self::OUT,
                    name!("Out"),
                    ModuleKind::Out(OutModule::default()),
                ),
            ],
            vec![Cable::new(
                CableId::FIRST,
                Self::SAMPLER,
                Self::OUT,
                InPort::In,
                1.0,
            )],
            1,
        )
    }

    /// A graph of modules and cables that are known to make one, with its output at
    /// `out` among the modules.
    pub(super) fn of(modules: Vec<Module>, cables: Vec<Cable>, out: usize) -> Self {
        let compiled = Box::new(compile(&modules, &cables, out));
        Self {
            modules,
            cables,
            out,
            compiled,
        }
    }

    /// The graph of these modules and cables.
    pub fn new(modules: Vec<Module>, cables: Vec<Cable>) -> Result<Self, Refused> {
        Limit::Modules.holds(modules.len())?;
        Limit::Cables.holds(cables.len())?;
        let mut held: Vec<Module> = Vec::with_capacity(modules.len());
        for module in modules {
            let module = sound(module)?;
            if held.iter().any(|earlier| earlier.id == module.id) {
                return Err(Refused::ModuleTwice(module.id));
            }
            held.push(module);
        }
        let modules = held;
        let first = modules
            .iter()
            .position(|module| module.kind.tag() == ModuleKindTag::Out);
        let out = the_output(first, count(&modules, ModuleKindTag::Out))?;
        Limit::Resonators.holds(count(&modules, ModuleKindTag::Resonator))?;
        let mut graph = Self::of(modules, Vec::new(), out);
        for cable in cables {
            let held = graph.fits(cable)?;
            graph.cables.push(held);
        }
        graph.put_in_order();
        Ok(graph)
    }

    /// The graph in the order it runs. It is this graph's own and follows every change
    /// to it, so a zone and the order its modules run in are never two things.
    #[inline]
    pub fn compiled(&self) -> &CompiledGraph {
        &self.compiled
    }

    /// Works the order out again after the modules or the cables have changed.
    fn put_in_order(&mut self) {
        *self.compiled = compile(&self.modules, &self.cables, self.out);
    }

    /// The modules, in the order they were added.
    #[inline]
    pub fn modules(&self) -> &[Module] {
        &self.modules
    }

    /// The cables, in the order they were added.
    #[inline]
    pub fn cables(&self) -> &[Cable] {
        &self.cables
    }

    pub fn module(&self, id: ModuleId) -> Option<&Module> {
        self.modules.iter().find(|module| module.id == id)
    }

    pub fn cable(&self, id: CableId) -> Option<&Cable> {
        self.cables.iter().find(|cable| cable.id == id)
    }

    /// The output, which every graph has.
    #[inline]
    pub fn out(&self) -> &Module {
        &self.modules[self.out]
    }

    /// The sampler with this identity, when there is a module with it and it is one.
    pub fn sampler(&self, id: ModuleId) -> Option<&SamplerModule> {
        match &self.module(id)?.kind {
            ModuleKind::Sampler(sampler) => Some(sampler),
            _ => None,
        }
    }

    /// The samplers, in the order of the modules.
    pub fn samplers(&self) -> impl Iterator<Item = (ModuleId, &SamplerModule)> + '_ {
        self.modules.iter().filter_map(|module| match &module.kind {
            ModuleKind::Sampler(sampler) => Some((module.id, sampler)),
            _ => None,
        })
    }

    /// An identity no module here has yet, unless there are none left.
    pub fn next_module_id(&self) -> Option<ModuleId> {
        ModuleId::after(self.modules.iter().map(|module| module.id))
    }

    /// An identity no cable here has yet, unless there are none left.
    pub fn next_cable_id(&self) -> Option<CableId> {
        CableId::after(self.cables.iter().map(|cable| cable.id))
    }

    /// What the amount of one of the cables may be, which the input it arrives at
    /// decides. Nothing when there is no such cable.
    pub fn cable_spec(&self, id: CableId) -> Option<Spec<'static>> {
        let cable = self.cable(id)?;
        let target = self.module(cable.to_module)?.kind.tag();
        Some(*cable_amount_spec(target, cable.to_port))
    }

    /// Adds a module after the others.
    pub fn add_module(&mut self, module: Module) -> Result<(), Refused> {
        let module = sound(module)?;
        if self.module(module.id).is_some() {
            return Err(Refused::ModuleTwice(module.id));
        }
        Limit::Modules.holds(self.modules.len() + 1)?;
        let kind = module.kind.tag();
        one_output(1 + usize::from(kind == ModuleKindTag::Out))?;
        let resonators = count(&self.modules, ModuleKindTag::Resonator);
        Limit::Resonators.holds(resonators + usize::from(kind == ModuleKindTag::Resonator))?;
        self.modules.push(module);
        self.put_in_order();
        Ok(())
    }

    /// Takes a module out, and with it every cable that ran from it or into it. Gives
    /// the module. The output stays.
    pub fn remove_module(&mut self, id: ModuleId) -> Result<Module, Refused> {
        let at = self.position(id)?;
        one_output(usize::from(at != self.out))?;
        let removed = self.modules.remove(at);
        if at < self.out {
            self.out -= 1;
        }
        self.cables
            .retain(|cable| cable.from_module != id && cable.to_module != id);
        self.put_in_order();
        Ok(removed)
    }

    pub fn rename_module(&mut self, id: ModuleId, name: PartName) -> Result<(), Refused> {
        let at = self.position(id)?;
        self.modules[at].name = name;
        Ok(())
    }

    /// Has the signal pass a module by, or go through it again.
    pub fn set_bypass(&mut self, id: ModuleId, bypassed: bool) -> Result<(), Refused> {
        let at = self.position(id)?;
        if bypassed && !self.modules[at].kind.tag().is_bypassable() {
            return Err(Refused::NotBypassable(id));
        }
        self.modules[at].bypassed = bypassed;
        self.put_in_order();
        Ok(())
    }

    /// Gives a module other settings of the kind it is, and gives back the ones it
    /// had. This is how a sampler is given a sample, cropped, looped and sliced.
    pub fn set_settings(
        &mut self,
        id: ModuleId,
        settings: ModuleKind,
    ) -> Result<ModuleKind, Refused> {
        let at = self.position(id)?;
        let is = self.modules[at].kind.tag();
        if settings.tag() != is {
            return Err(Refused::OtherKind {
                module: id,
                is,
                offered: settings.tag(),
            });
        }
        let held = settings
            .check()
            .map_err(|malformed| Refused::Malformed(id, malformed))?;
        Ok(std::mem::replace(&mut self.modules[at].kind, held))
    }

    /// Adds a cable after the others.
    pub fn add_cable(&mut self, cable: Cable) -> Result<(), Refused> {
        Limit::Cables.holds(self.cables.len() + 1)?;
        let held = self.fits(cable)?;
        self.cables.push(held);
        self.put_in_order();
        Ok(())
    }

    /// Gives a cable the amount its input holds for `amount`, or says why it cannot:
    /// there is no such cable, or its input refuses the amount.
    pub fn set_amount(&mut self, id: CableId, amount: f32) -> Result<(), Refused> {
        let spec = self.cable_spec(id).ok_or(Refused::NoCable(id))?;
        let held = spec
            .check(amount)
            .map_err(|refusal| Refused::Amount { cable: id, refusal })?;
        self.store_cable_amount(id, held);
        Ok(())
    }

    /// Takes a cable out, and gives it.
    pub fn remove_cable(&mut self, id: CableId) -> Result<Cable, Refused> {
        let at = self
            .cables
            .iter()
            .position(|cable| cable.id == id)
            .ok_or(Refused::NoCable(id))?;
        let removed = self.cables.remove(at);
        self.put_in_order();
        Ok(removed)
    }

    /// `cable` as it could be added, carrying the amount its input holds for what it
    /// carries, or why it could not: it is here already, or another is between its two
    /// ports, or it does not run from an output into an input that is there and accepts
    /// what it carries.
    fn fits(&self, cable: Cable) -> Result<Cable, Refused> {
        let id = cable.id;
        if self.cable(id).is_some() {
            return Err(Refused::CableTwice(id));
        }
        let from = self
            .module(cable.from_module)
            .ok_or(Refused::NoModule(cable.from_module))?;
        let to = self
            .module(cable.to_module)
            .ok_or(Refused::NoModule(cable.to_module))?;
        let held = wired(cable, from.kind.tag(), to.kind.tag())?;
        for other in &self.cables {
            runs_beside(&held, other)?;
        }
        Ok(held)
    }

    fn position(&self, id: ModuleId) -> Result<usize, Refused> {
        self.modules
            .iter()
            .position(|module| module.id == id)
            .ok_or(Refused::NoModule(id))
    }

    /// The value of one of a module's parameters, or nothing when there is no such
    /// module or its kind has no such parameter.
    pub fn module_param(&self, id: ModuleId, param: ModuleParam) -> Option<f32> {
        self.module(id)?.kind.param(param)
    }

    /// Stores a value that the parameter's specification has accepted. A module that
    /// is not there, or has no such parameter, is left alone.
    pub(super) fn store_module_param(&mut self, id: ModuleId, param: ModuleParam, value: f32) {
        if let Some(module) = self.modules.iter_mut().find(|module| module.id == id) {
            module.kind.settings_mut().store(param, value);
        }
    }

    /// Stores an amount that the cable's specification has accepted. A cable that is
    /// not there is left alone.
    pub(super) fn store_cable_amount(&mut self, id: CableId, amount: f32) {
        if let Some(cable) = self.cables.iter_mut().find(|cable| cable.id == id) {
            cable.amount = amount;
            self.compiled.set_amount(id, amount);
        }
    }

    /// Moves one of a sampler's markers to `frame` in its sample of `frames` frames,
    /// stopping short of the marker opposite. Gives the frame it comes to rest at, or
    /// nothing when there is no such sampler or no sample is loaded.
    pub(super) fn move_marker(
        &mut self,
        id: ModuleId,
        marker: SampleMarker,
        frame: usize,
        frames: usize,
    ) -> Option<usize> {
        let module = self.modules.iter_mut().find(|module| module.id == id)?;
        let ModuleKind::Sampler(sampler) = &mut module.kind else {
            return None;
        };
        sampler.params.move_marker(marker, frame, frames)
    }

    /// The lowest and the highest root of its samplers other than `but`, when it has
    /// any.
    pub(super) fn sampler_roots(&self, but: Option<ModuleId>) -> Option<(u8, u8)> {
        let others = self.samplers().filter(|(id, _)| Some(*id) != but);
        let mut roots = others.map(|(_, sampler)| sampler.params.root_midi);
        let first = roots.next()?;
        Some(roots.fold((first, first), |(low, high), root| {
            (low.min(root), high.max(root))
        }))
    }

    /// Moves the root of every sampler other than `but` by `keys`, no further than the
    /// lowest key or the top one.
    pub(super) fn move_sampler_roots(&mut self, keys: i16, but: Option<ModuleId>) {
        let others = self
            .modules
            .iter_mut()
            .filter(|module| Some(module.id) != but);
        for module in others {
            if let ModuleKind::Sampler(sampler) = &mut module.kind {
                sampler.params.move_root(keys);
            }
        }
    }
}

/// `cable` as a graph takes it between a module of the kind `from` and one of the kind
/// `to`, or why it does not: it runs from a module with an output into an input the
/// other has, and carries the amount that input holds for its amount.
pub(super) const fn wired(
    cable: Cable,
    from: ModuleKindTag,
    to: ModuleKindTag,
) -> Result<Cable, Refused> {
    if !from.has_output() {
        return Err(Refused::NoOutput {
            cable: cable.id,
            module: cable.from_module,
        });
    }
    if !to.accepts_in_port(cable.to_port) {
        return Err(Refused::NoInput {
            cable: cable.id,
            module: cable.to_module,
            port: cable.to_port,
        });
    }
    match cable_amount_spec(to, cable.to_port).check(cable.amount) {
        Ok(amount) => Ok(Cable { amount, ..cable }),
        Err(refusal) => Err(Refused::Amount {
            cable: cable.id,
            refusal,
        }),
    }
}

/// Whether a graph of so many outputs has the one output a graph has, or why not.
pub(super) const fn one_output(outputs: usize) -> Result<(), Refused> {
    if outputs == 1 {
        Ok(())
    } else {
        Err(Refused::Outputs(outputs))
    }
}

/// Where among a graph's modules its one output is, given where the first output among
/// them is and how many of them are outputs, or why the graph would not have the one
/// output a graph has: [`one_output`], or none found.
pub(super) const fn the_output(first: Option<usize>, outputs: usize) -> Result<usize, Refused> {
    match (one_output(outputs), first) {
        (Ok(()), Some(at)) => Ok(at),
        (Ok(()), None) => Err(Refused::Outputs(0)),
        (Err(refused), _) => Err(refused),
    }
}

/// `cable` beside `other` in a graph, or why it may not be: the two run between the
/// same two ports.
pub(super) const fn runs_beside(cable: &Cable, other: &Cable) -> Result<(), Refused> {
    if other.runs_with(cable) {
        Err(Refused::SameRun {
            cable: cable.id,
            with: other.id,
        })
    } else {
        Ok(())
    }
}

/// A module as it may be in a graph, with its settings as they go in a zone, or why it
/// may not: its settings cannot go in a zone, or it is bypassed and the signal cannot
/// pass it by.
fn sound(module: Module) -> Result<Module, Refused> {
    if module.bypassed && !module.kind.tag().is_bypassable() {
        return Err(Refused::NotBypassable(module.id));
    }
    let id = module.id;
    let kind = module.kind.check();
    let kind = kind.map_err(|malformed| Refused::Malformed(id, malformed))?;
    Ok(Module { kind, ..module })
}

fn count(modules: &[Module], kind: ModuleKindTag) -> usize {
    modules
        .iter()
        .filter(|module| module.kind.tag() == kind)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instrument::modules::{
        FilterModule, ResonatorModule, SamplerParams, VcaModule, VcoModule,
    };
    use cadence_notation::spec::Span;

    fn vco(id: ModuleId) -> Module {
        Module::new(id, name!("VCO"), ModuleKind::Vco(VcoModule::default()))
    }
    fn filter(id: ModuleId) -> Module {
        Module::new(
            id,
            name!("Filter"),
            ModuleKind::Filter(FilterModule::default()),
        )
    }
    fn out(id: ModuleId) -> Module {
        Module::new(id, name!("Out"), ModuleKind::Out(OutModule::default()))
    }
    fn resonator(id: ModuleId) -> Module {
        Module::new(
            id,
            name!("Resonator"),
            ModuleKind::Resonator(ResonatorModule::default()),
        )
    }

    /// An oscillator through a filter to the output.
    fn voice() -> Graph {
        Graph::new(
            vec![vco(m!(1)), filter(m!(2)), out(m!(3))],
            vec![
                Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                Cable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
            ],
        )
        .unwrap()
    }

    #[test]
    fn the_sample_player_is_a_graph_its_parts_would_make() {
        let player = Graph::sample_player();
        assert_eq!(
            Graph::new(player.modules().to_vec(), player.cables().to_vec()),
            Ok(player.clone())
        );
        assert_eq!(player.out().id, Graph::OUT);
        assert!(player.sampler(Graph::SAMPLER).is_some());
    }

    #[test]
    fn a_graph_has_one_output() {
        assert_eq!(Graph::new(Vec::new(), Vec::new()), Err(Refused::Outputs(0)));
        assert_eq!(
            Graph::new(vec![vco(m!(1))], Vec::new()),
            Err(Refused::Outputs(0))
        );
        assert_eq!(
            Graph::new(vec![out(m!(1)), out(m!(2))], Vec::new()),
            Err(Refused::Outputs(2))
        );
        let mut graph = voice();
        assert_eq!(graph.add_module(out(m!(9))), Err(Refused::Outputs(2)));
        assert_eq!(graph.remove_module(m!(3)), Err(Refused::Outputs(0)));
        assert_eq!(
            graph.set_bypass(m!(3), true),
            Err(Refused::NotBypassable(m!(3)))
        );
        let mut bypassed = out(m!(1));
        bypassed.bypassed = true;
        assert_eq!(
            Graph::new(vec![bypassed], Vec::new()),
            Err(Refused::NotBypassable(m!(1)))
        );
        assert_eq!(graph, voice());
    }

    #[test]
    fn a_graph_holds_so_many_modules_and_no_two_with_one_identity() {
        assert_eq!(
            Graph::new(vec![vco(m!(1)), vco(m!(1)), out(m!(2))], Vec::new()),
            Err(Refused::ModuleTwice(m!(1)))
        );
        let mut graph = voice();
        assert_eq!(
            graph.add_module(vco(m!(2))),
            Err(Refused::ModuleTwice(m!(2)))
        );
        while graph.modules().len() < MAX_MODULES_PER_ZONE {
            let id = graph.next_module_id().unwrap();
            assert_eq!(graph.add_module(vco(id)), Ok(()));
        }
        let id = graph.next_module_id().unwrap();
        assert_eq!(
            graph.add_module(vco(id)),
            Err(Refused::Full(Limit::Modules))
        );
        let mut modules = graph.modules().to_vec();
        modules.push(vco(id));
        assert_eq!(
            Graph::new(modules, Vec::new()),
            Err(Refused::Full(Limit::Modules))
        );
    }

    #[test]
    fn a_graph_holds_so_many_resonators() {
        let mut graph = voice();
        for _ in 0..MAX_RESONATORS_PER_ZONE {
            let id = graph.next_module_id().unwrap();
            assert_eq!(graph.add_module(resonator(id)), Ok(()));
        }
        let id = graph.next_module_id().unwrap();
        assert_eq!(
            graph.add_module(resonator(id)),
            Err(Refused::Full(Limit::Resonators))
        );
        let mut modules = graph.modules().to_vec();
        modules.push(resonator(id));
        assert_eq!(
            Graph::new(modules, Vec::new()),
            Err(Refused::Full(Limit::Resonators))
        );
    }

    #[test]
    fn a_module_goes_in_with_settings_that_can_go_in_a_zone() {
        let hot = Module::new(
            m!(4),
            name!("Hot"),
            ModuleKind::Vco(VcoModule {
                level: 7.0,
                ..VcoModule::default()
            }),
        );
        let mut graph = voice();
        let Err(Refused::Malformed(module, Malformed::Param(unfit))) =
            graph.add_module(hot.clone())
        else {
            panic!("a level of seven is no level");
        };
        assert_eq!((module, unfit.param), (m!(4), ModuleParam::Level));
        assert!(matches!(
            Graph::new(vec![hot, out(m!(5))], Vec::new()),
            Err(Refused::Malformed(_, Malformed::Param(_)))
        ));

        let backwards = SamplerModule {
            params: SamplerParams {
                sample_start: 200,
                sample_end: 100,
                ..SamplerParams::default()
            },
            ..SamplerModule::default()
        };
        let mut player = Graph::sample_player();
        assert_eq!(
            player.set_settings(Graph::SAMPLER, ModuleKind::Sampler(backwards)),
            Err(Refused::Malformed(Graph::SAMPLER, Malformed::Crop))
        );
        let nameless = SamplerModule {
            path: Some("  ".into()),
            ..SamplerModule::default()
        };
        assert_eq!(
            player.set_settings(Graph::SAMPLER, ModuleKind::Sampler(nameless)),
            Err(Refused::Malformed(Graph::SAMPLER, Malformed::Path))
        );
        assert_eq!(player, Graph::sample_player());
    }

    #[test]
    fn a_module_takes_other_settings_of_its_own_kind() {
        let mut graph = voice();
        let brighter = ModuleKind::Filter(FilterModule {
            cutoff_hz: 9_000.0,
            ..FilterModule::default()
        });
        assert_eq!(
            graph.set_settings(m!(2), brighter.clone()),
            Ok(ModuleKind::Filter(FilterModule::default()))
        );
        assert_eq!(
            graph.module(m!(2)).map(|module| &module.kind),
            Some(&brighter)
        );
        assert_eq!(
            graph.set_settings(m!(2), ModuleKind::Vca(VcaModule::default())),
            Err(Refused::OtherKind {
                module: m!(2),
                is: ModuleKindTag::Filter,
                offered: ModuleKindTag::Vca,
            })
        );
        assert_eq!(
            graph.set_settings(m!(8), brighter),
            Err(Refused::NoModule(m!(8)))
        );
    }

    #[test]
    fn a_cable_runs_from_an_output_into_an_input_that_is_there() {
        let mut graph = voice();
        let cable = |id, from, to, port| Cable::new(id, from, to, port, 1.0);
        assert_eq!(
            graph.add_cable(cable(c!(1), m!(1), m!(3), InPort::In)),
            Err(Refused::CableTwice(c!(1)))
        );
        assert_eq!(
            graph.add_cable(cable(c!(3), m!(9), m!(3), InPort::In)),
            Err(Refused::NoModule(m!(9)))
        );
        assert_eq!(
            graph.add_cable(cable(c!(3), m!(1), m!(9), InPort::In)),
            Err(Refused::NoModule(m!(9)))
        );
        assert_eq!(
            graph.add_cable(cable(c!(3), m!(3), m!(2), InPort::In)),
            Err(Refused::NoOutput {
                cable: c!(3),
                module: m!(3),
            })
        );
        assert_eq!(
            graph.add_cable(cable(c!(3), m!(1), m!(2), InPort::PwCv)),
            Err(Refused::NoInput {
                cable: c!(3),
                module: m!(2),
                port: InPort::PwCv,
            })
        );
        assert_eq!(
            graph.add_cable(cable(c!(3), m!(1), m!(2), InPort::In)),
            Err(Refused::SameRun {
                cable: c!(3),
                with: c!(1),
            })
        );
        assert!(matches!(
            graph.add_cable(Cable::new(c!(3), m!(1), m!(2), InPort::Cv, f32::NAN)),
            Err(Refused::Amount { cable, refusal: Refusal::NotFinite }) if cable == c!(3)
        ));
        assert_eq!(graph, voice());
        // Backwards, and into the module it came from.
        assert_eq!(
            graph.add_cable(cable(c!(3), m!(2), m!(1), InPort::FmIn)),
            Ok(())
        );
        assert_eq!(
            graph.add_cable(cable(c!(4), m!(2), m!(2), InPort::Cv)),
            Ok(())
        );
    }

    #[test]
    fn a_cable_takes_an_amount_its_input_holds() {
        let mut graph = voice();
        // A cable into a filter's signal input carries from -200% to 200%.
        assert_eq!(graph.set_amount(c!(1), -1.5), Ok(()));
        assert_eq!(graph.cable(c!(1)).map(|cable| cable.amount), Some(-1.5));
        let compiled = graph.compiled();
        let at = compiled.cable_index_for_id(c!(1)).unwrap();
        assert_eq!(compiled.cables()[at].amount, -1.5);
        let before = graph.clone();
        assert_eq!(
            graph.set_amount(c!(1), 2.5),
            Err(Refused::Amount {
                cable: c!(1),
                refusal: Refusal::OutOfRange(Span::new(-2.0, 2.0)),
            })
        );
        assert!(matches!(
            graph.set_amount(c!(2), f32::NAN),
            Err(Refused::Amount { cable, refusal: Refusal::NotFinite }) if cable == c!(2)
        ));
        assert_eq!(graph.set_amount(c!(9), 1.0), Err(Refused::NoCable(c!(9))));
        assert_eq!(graph, before);
    }

    #[test]
    fn a_graph_holds_so_many_cables() {
        let mut modules = vec![out(m!(1))];
        modules.extend(
            (2..=MAX_MODULES_PER_ZONE as u16)
                .filter_map(ModuleId::new)
                .map(vco),
        );
        let mut graph = Graph::new(modules, Vec::new()).unwrap();
        // Every oscillator into three inputs of every other is more than a graph holds.
        let runs = graph
            .modules()
            .iter()
            .skip(1)
            .flat_map(|from| {
                graph.modules().iter().skip(1).flat_map(move |to| {
                    [InPort::PitchCv, InPort::FmIn, InPort::PwCv].map(|port| (from.id, to.id, port))
                })
            })
            .collect::<Vec<_>>();
        for &(from, to, port) in runs.iter().take(MAX_CABLES_PER_ZONE) {
            let id = graph.next_cable_id().unwrap();
            assert_eq!(graph.add_cable(Cable::new(id, from, to, port, 0.0)), Ok(()));
        }
        let (from, to, port) = runs[MAX_CABLES_PER_ZONE];
        let id = graph.next_cable_id().unwrap();
        let one_more = Cable::new(id, from, to, port, 0.0);
        assert_eq!(graph.add_cable(one_more), Err(Refused::Full(Limit::Cables)));
        let mut cables = graph.cables().to_vec();
        cables.push(one_more);
        assert_eq!(
            Graph::new(graph.modules().to_vec(), cables),
            Err(Refused::Full(Limit::Cables))
        );
    }

    #[test]
    fn a_module_leaves_with_its_cables_and_the_output_is_still_found() {
        let mut graph = Graph::new(
            vec![vco(m!(1)), out(m!(2)), filter(m!(3))],
            vec![
                Cable::new(c!(1), m!(1), m!(3), InPort::In, 1.0),
                Cable::new(c!(2), m!(3), m!(2), InPort::In, 1.0),
                Cable::new(c!(3), m!(1), m!(2), InPort::In, 0.5),
            ],
        )
        .unwrap();
        assert_eq!(
            graph.remove_module(m!(1)).map(|module| module.id),
            Ok(m!(1))
        );
        assert_eq!(graph.out().id, m!(2));
        assert_eq!(
            graph
                .cables()
                .iter()
                .map(|cable| cable.id)
                .collect::<Vec<_>>(),
            [c!(2)]
        );
        assert_eq!(
            graph.remove_module(m!(3)).map(|module| module.id),
            Ok(m!(3))
        );
        assert_eq!(graph.out().id, m!(2));
        assert!(graph.cables().is_empty());
        assert_eq!(graph.remove_module(m!(3)), Err(Refused::NoModule(m!(3))));
        assert_eq!(graph.remove_cable(c!(2)), Err(Refused::NoCable(c!(2))));
        assert_eq!(
            graph.rename_module(m!(7), name!("Gone")),
            Err(Refused::NoModule(m!(7)))
        );
        assert_eq!(graph.set_bypass(m!(7), true), Err(Refused::NoModule(m!(7))));
    }

    #[test]
    fn the_signal_passes_by_a_module_that_can_be_passed_by() {
        let mut graph = voice();
        assert_eq!(graph.set_bypass(m!(2), true), Ok(()));
        assert_eq!(
            graph.module(m!(2)).map(|module| module.bypassed),
            Some(true)
        );
        assert_eq!(graph.rename_module(m!(2), name!("Low Pass")), Ok(()));
        assert_eq!(
            graph.module(m!(2)).map(|module| module.name.clone()),
            Some(name!("Low Pass"))
        );
    }
}
