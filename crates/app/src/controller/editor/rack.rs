//! Eurorack Modular Rack controller: 3-tab Instrument Deck state (`Panel`, `Patchbay`, `Zones`),
//! 2D Patchbay navigation, and module/cable/pin workflows.
use super::*;

use cadence_core::rack::{
    compile_zone_graph, format_cable_amount, ModuleKindTag, PanelPin, RackPatch, RackZone,
    MAX_PANEL_PINS, PATCHBAY_COLUMNS,
};

cadence_core::define_choice_enum! {
    /// Active tab of the Sound Rack.
    #[derive(Default)]
    pub enum RackTab [array] {
        #[default]
        Panel => ("panel", "Panel", ["quick", "faceplate", "controls"]),
        Patchbay => ("patchbay", "Patchbay", ["patch", "cables", "graph", "modular"]),
        Zones => ("zones", "Zones", ["zone", "map", "kit", "layers"]),
    }
}

/// Focused stage along a Sound Rack's stereo chain (`Overview`, inline `Effect`,
/// inline `Modulator`, or full `Out` strip).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RackChainFocus {
    #[default]
    Overview,
    Effect(Id),
    Modulator(u16),
    Out,
}

impl RackChainFocus {
    pub(crate) fn belongs_to(self, rack: &cadence_core::mixer::Rack) -> bool {
        match self {
            Self::Overview | Self::Out => true,
            Self::Effect(device) => rack.chain.iter().any(|effect| effect.id == device),
            Self::Modulator(id) => rack.modulator(id).is_some(),
        }
    }
}

/// Entry in the horizontal Panel module strip (`None` = `"Quick"` / `"Rack"` overview pill).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RackPanelPill {
    pub module_id: Option<u16>,
    pub name: String,
    pub badge: &'static str,
}

/// Build the 4-column module ID layout (`SOURCES | MODULATORS | PROCESSORS | VCA / OUT`)
/// matching `CompiledZoneGraph::column_layout` (or module declaration order if graph is empty).
pub(crate) fn patchbay_columns(zone: &RackZone) -> [Vec<u16>; PATCHBAY_COLUMNS.len()] {
    let mut cols: [Vec<u16>; PATCHBAY_COLUMNS.len()] = Default::default();
    if let Ok(compiled) = compile_zone_graph(zone) {
        for (op, &col) in compiled.ops.iter().zip(compiled.column_layout.iter()) {
            let c = usize::from(col).min(PATCHBAY_COLUMNS.len() - 1);
            cols[c].push(op.module_id);
        }
        return cols;
    }
    for m in zone.modules() {
        let c = usize::from(m.kind.tag().column()).min(PATCHBAY_COLUMNS.len() - 1);
        cols[c].push(m.id);
    }
    cols
}

/// Build the ordered horizontal Panel pills for `(rack, zone)`.
/// Pill `0` is always the Rack/Quick overview (`module_id: None`, labeled `"Quick"` when pins
/// exist and `"Rack"` when empty) so all 5 Rack-level parameters stay accessible at all times;
/// subsequent pills correspond to every module in `zone.modules()`.
pub(crate) fn rack_panel_pills(rack: &RackPatch, zone: &RackZone) -> Vec<RackPanelPill> {
    let mut pills = Vec::with_capacity(zone.modules().len() + 1);
    pills.push(RackPanelPill {
        module_id: None,
        name: if rack.panel_pins().is_empty() {
            "Rack".into()
        } else {
            "Quick".into()
        },
        badge: if rack.panel_pins().is_empty() {
            "RACK"
        } else {
            "PIN"
        },
    });
    for m in zone.modules() {
        pills.push(RackPanelPill {
            module_id: Some(m.id),
            name: m.name.clone(),
            badge: m.kind.tag().short_badge(),
        });
    }
    pills
}

/// All cables touching `module_id` (outgoing first, then incoming) in declaration order.
pub(crate) fn module_attached_cables(zone: &RackZone, module_id: u16) -> Vec<u16> {
    let mut out: Vec<u16> = zone
        .cables()
        .iter()
        .filter(|c| c.from_module == module_id)
        .map(|c| c.id)
        .collect();
    for c in zone.cables() {
        if c.to_module == module_id && !out.contains(&c.id) {
            out.push(c.id);
        }
    }
    out
}

/// Unique human-friendly module name inside `zone` (e.g. `VCO`, `VCO 2`, `Filter 2`).
pub(crate) fn next_module_name(zone: &RackZone, kind: ModuleKindTag) -> String {
    let base = kind.default_name();
    if !zone
        .modules()
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(base))
    {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !zone
            .modules()
            .iter()
            .any(|m| m.name.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        n += 1;
    }
}

/// Unique human-friendly rack-level modulator name (e.g. `LFO`, `LFO 2`, `Env`, `Env 2`).
pub(crate) fn next_rack_modulator_name(
    rack: &cadence_core::mixer::Rack,
    kind: cadence_core::mixer::RackModKindTag,
) -> String {
    let base = kind.default_name();
    if !rack
        .modulators
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(base))
    {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !rack
            .modulators
            .iter()
            .any(|m| m.name.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        n += 1;
    }
}

impl crate::workspace::Workspace {
    /// Keyboard and command focus resolve the active tile for this Sound Rack.
    /// Frame projection reads each tile directly so siblings stay independent.
    pub fn rack_chain_focus(&self, rack: RackRef) -> RackChainFocus {
        self.rack_ui_for_target(rack)
            .map_or(RackChainFocus::Overview, RackUiState::chain_focus)
    }

    pub(crate) fn active_zone_index(&self, id: Id, patch: &RackPatch) -> usize {
        patch.clamp_zone_index(self.rack_ui_for_rack(id).zone_cursor)
    }

    /// Active zone reference for Voice Rack `rack_id`.
    pub fn active_rack_zone<'a>(&self, project: &'a Project, rack_id: Id) -> Option<&'a RackZone> {
        let patch = project.voice_patch(rack_id)?;
        let idx = self.active_zone_index(rack_id, patch);
        Some(&patch.zones()[idx])
    }

    pub(crate) fn patchbay_cable_summary(&self, zone: &RackZone, cable_id: u16) -> String {
        let Some(c) = zone.cable(cable_id) else {
            return format!("Cable c{cable_id}");
        };
        let from_name = zone
            .module(c.from_module)
            .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
        let (to_name, to_kind) = zone.module(c.to_module).map_or_else(
            || (format!("m{}", c.to_module), ModuleKindTag::Out),
            |m| (m.name.clone(), m.kind.tag()),
        );
        let amt = format_cable_amount(to_kind, c.to_port, c.amount);
        let is_fb = compile_zone_graph(zone)
            .ok()
            .and_then(|g| g.cable_index_for_id(cable_id).map(|i| g.cables[i].feedback))
            .unwrap_or(false);
        let fb = if is_fb { " [z-1]" } else { "" };
        format!(
            "Cable c{cable_id} · {from_name} → {to_name}.{} ({amt}){fb}",
            c.to_port.slug()
        )
    }

    pub(in crate::controller) fn waveform(
        &self,
        project: &Project,
        assets: &AssetCatalogs,
        id: Id,
    ) -> Option<workspace::Visit> {
        let (rack, zone, module) = self.sampler_target_for_rack(project, id)?;
        let key = cadence_core::rack::module_sample_key(rack, zone, module);
        Some(workspace::Visit::Sample {
            key,
            frames: assets.resolved().sample(key).map_or(0, |s| s.frames),
        })
    }

    pub(in crate::controller::editor) fn patchbay_status(
        &self,
        project: &Project,
        rack: Id,
    ) -> Option<String> {
        let zone = self.active_rack_zone(project, rack)?;
        let ui = self.rack_ui_for_rack(rack);
        if let Some(cable) = ui.patchbay_cable_id {
            return Some(self.patchbay_cable_summary(zone, cable));
        }
        let (column, _) = ui.patchbay_position(&patchbay_columns(zone));
        let title = PATCHBAY_COLUMNS[column];
        Some(
            if let Some(module) = ui.patchbay_module(zone).and_then(|id| zone.module(id)) {
                let count = module_attached_cables(zone, module.id).len();
                format!(
                    "Patchbay · {title} · {} ({}) · {count} cable{} · Drag port to patch",
                    module.name,
                    module.kind.tag().short_badge(),
                    if count == 1 { "" } else { "s" }
                )
            } else {
                format!("Patchbay · {title}")
            },
        )
    }

    pub(in crate::controller::editor) fn zone_status(
        &self,
        project: &Project,
        rack: Id,
    ) -> Option<String> {
        use cadence_core::music::note_name;
        let patch = project.voice_patch(rack)?;
        let idx = self.active_zone_index(rack, patch);
        let z = &patch.zones()[idx];
        Some(format!(
            "Zone {}/{}: {} ({}–{}, root {})",
            idx + 1,
            patch.zones().len(),
            z.name(),
            note_name(z.low_midi()),
            note_name(z.high_midi()),
            note_name(z.root_midi())
        ))
    }
}

pub(in crate::controller) enum PatchCommand {
    Connect,
    Amount,
    Delete,
    Open,
    Reset,
}

/// Narrow outcome of a rack patchbay command.
pub(in crate::controller) enum PatchOutcome {
    Done,
    Message(String),
    OpenParameter(ParamRef),
    Author(RackOp),
    Reset(ParamRef),
}

/// Narrow target resolved when initiating inline rename on a Voice Rack.
pub(in crate::controller) enum RackRenameTarget {
    Entity(EntityRef),
    EditDuck(Id),
    Prompt(value_editor::ValuePrompt),
}

impl crate::Editor {
    pub(in crate::controller) fn patch_command(
        &mut self,
        project: &Project,
        rack: Id,
        action: PatchCommand,
    ) -> Result<PatchOutcome> {
        let w = self.workspace();
        let ui = w.rack_ui_for_rack(rack);
        let zone = w
            .active_rack_zone(project, rack)
            .context("Active zone missing")?;
        let id = zone.id();
        let cable = ui.patchbay_cable_id;
        let module = ui.patchbay_module(zone);
        use PatchCommand::*;
        Ok(match (action, cable) {
            (Connect, Some(cable)) => PatchOutcome::Message(
                self.open_rack_repatch_cable_picker(project, rack, id, cable)?,
            ),
            (Connect, None) => PatchOutcome::Message(self.open_rack_connect_cable_picker(
                project,
                rack,
                id,
                module.context("Select a module")?,
            )?),
            (Delete, Some(cable)) => PatchOutcome::Author(RackOp::DisconnectCable {
                rack,
                zone: id,
                cable,
            }),
            (Delete, None) => PatchOutcome::Author(RackOp::RemoveModule {
                rack,
                zone: id,
                module: module.context("Select a module")?,
            }),
            (Open | Amount, Some(cable)) => {
                PatchOutcome::OpenParameter(self.edit_patch_cable(project, rack, id, cable)?)
            }
            (Reset, Some(cable)) => PatchOutcome::Reset(ParamRef::Cable {
                rack,
                zone: id,
                cable,
            }),
            (Reset, None) => PatchOutcome::Done,
            (Open, None) => self
                .open_panel_module(project, rack, module.context("Select a module")?)
                .map_or(PatchOutcome::Done, PatchOutcome::Message),
            (Amount, None) => {
                let attached = module_attached_cables(zone, module.context("Select a module")?);
                match attached.as_slice() {
                    [] => PatchOutcome::Message(
                        "No cables attached to this module · drag between ports to patch".into(),
                    ),
                    [cable] => PatchOutcome::OpenParameter(
                        self.edit_patch_cable(project, rack, id, *cable)?,
                    ),
                    _ => PatchOutcome::Message(
                        self.open_rack_select_cable_picker(project, rack, id, &attached)?,
                    ),
                }
            }
        })
    }

    pub(in crate::controller) fn rename_rack_target(
        &self,
        playback: &Playback,
        assets: &AssetCatalogs,
        rack: Id,
    ) -> Result<RackRenameTarget> {
        let doc = playback.document();
        let project = doc.project();
        let w = self.workspace();
        let fallback = EntityRef::Rack(RackRef::Rack(rack));
        let Some(zone) = w.active_rack_zone(project, rack) else {
            return Ok(RackRenameTarget::Entity(fallback));
        };
        let ui = w.rack_ui_for_rack(rack);
        let control = Controls::new(
            w,
            Parameters::for_edit(playback, assets, w.arrange().step),
            doc.flags(),
        )
        .selected();
        let target = match control.map(|row| row.target) {
            Some(ControlTarget::Effect(id)) => EntityRef::Effect(id),
            Some(ControlTarget::Duck { id, .. }) => return Ok(RackRenameTarget::EditDuck(id)),
            Some(
                ControlTarget::Mute(_)
                | ControlTarget::Solo(_)
                | ControlTarget::RackOutput(_)
                | ControlTarget::Param(ParamRef::Out { .. } | ParamRef::Send { .. }),
            ) => fallback,
            Some(ControlTarget::Zone { .. } | ControlTarget::Param(ParamRef::Zone { .. }))
                if ui.tab == RackTab::Zones =>
            {
                EntityRef::Zone {
                    rack,
                    zone: zone.id(),
                }
            }
            Some(ControlTarget::Param(address))
                if ui.tab == RackTab::Panel && ui.panel_slot == 0 =>
            {
                let pin =
                    address
                        .as_voice()
                        .filter(|(id, _)| *id == rack)
                        .and_then(|(_, param)| {
                            project
                                .voice_patch(rack)?
                                .panel_pins()
                                .iter()
                                .position(|p| p.target == param)
                        });
                if let Some(index) = pin {
                    return value_editor::Fields::new(playback, w, assets)
                        .begin_rack_rename_pin(rack, index)
                        .map(RackRenameTarget::Prompt);
                }
                fallback
            }
            _ => ui
                .focused_module(zone)
                .map_or(fallback, |module| EntityRef::Module {
                    rack,
                    zone: zone.id(),
                    module,
                }),
        };
        Ok(RackRenameTarget::Entity(target))
    }
}

pub(in crate::controller) fn toggle_module_pin(
    project: &Project,
    rack: Id,
    zone: u16,
    module: u16,
) -> Result<RackOp> {
    let patch = project.voice_patch(rack).context("Voice Rack missing")?;
    let target=if let Some(pin)=patch.panel_pins().iter().find(|pin|matches!(pin.target,InstrumentParam::Module{zone:z,module:m,..} if z==zone&&m==module)){
        pin.target
    }else{
        let kind=patch.zone(zone).and_then(|z|z.module(module)).context("Module missing")?.kind.tag();
        let param=kind.params().iter().copied().find(|p|p.is_automatable()).context("Module has no pinnable parameters")?;
        InstrumentParam::Module{zone,module,param}
    };
    toggle_pin(project, ParamRef::from_voice(rack, target))
}

pub(in crate::controller) fn toggle_pin(project: &Project, addr: ParamRef) -> Result<RackOp> {
    let (rack, target) = addr
        .as_voice()
        .context("Only Rack, Zone, Module, or Cable parameters can be pinned to Quick Panel")?;
    let patch = project.voice_patch(rack).context("Sound Rack missing")?;
    if let Some(index) = patch
        .panel_pins()
        .iter()
        .position(|pin| pin.target == target)
    {
        return Ok(RackOp::UnpinControl { rack, index });
    }
    ensure!(
        patch.panel_pins().len() < MAX_PANEL_PINS,
        "Quick Panel already has the maximum {MAX_PANEL_PINS} pins"
    );
    Ok(RackOp::PinControl {
        rack,
        pin: PanelPin {
            target,
            label: default_pin_label(patch, target),
        },
    })
}

pub(crate) fn default_pin_label(rack: &RackPatch, target: InstrumentParam) -> String {
    match target {
        InstrumentParam::Rack { param } => format!("Rack {}", param.label()),
        InstrumentParam::Zone { zone, param } => {
            if rack.zones().len() > 1 {
                let zname = rack
                    .zone(zone)
                    .map_or_else(|| format!("z{zone}"), |z| z.name().to_string());
                format!("{zname} {}", param.label())
            } else {
                param.label().into()
            }
        }
        InstrumentParam::Module {
            zone,
            module,
            param,
        } => {
            let mname = rack
                .zone(zone)
                .and_then(|z| z.module(module))
                .map_or_else(|| format!("m{module}"), |m| m.name.clone());
            format!("{mname} {}", param.label())
        }
        InstrumentParam::Cable { zone, cable } => {
            if let Some(z) = rack.zone(zone) {
                if let Some(c) = z.cable(cable) {
                    let from = z
                        .module(c.from_module)
                        .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
                    let to = z
                        .module(c.to_module)
                        .map_or_else(|| format!("m{}", c.to_module), |m| m.name.clone());
                    return format!("{from}→{to}.{}", c.to_port.short_label());
                }
            }
            format!("Cable c{cable}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounce::{BounceScope, BounceTarget};
    use crate::view::{DeckView, ModuleVisualView, RackLensVisualView};
    use cadence_core::presets::RackPreset;
    use cadence_core::rack::{
        module_sample_key, DriveModule, EnvModule, FilterModule, InPort, LfoModule, LoFiModule,
        ModuleKind, NoiseModule, OutModule, PanelPin, PatchCable, RackModule, RackPatch,
        RackTemplate, ResonatorModule, SamplerModule, VcaModule, VcoModule,
    };
    use cadence_core::runtime::AudioSnapshot;
    use cadence_core::sampler::SampleLoopMode;

    /// Build a minimal valid 16-bit mono PCM WAV with embedded RIFF `smpl` and `inst` chunks
    /// via the authoritative `cadence_core::sampler::write_wav_with_metadata` SPOT codec.
    fn write_synthetic_wav_with_riff_meta(
        path: &Path,
        frames: usize,
        root_midi: u8,
        low_midi: u8,
        high_midi: u8,
        loop_start: u32,
        loop_end: u32,
    ) {
        let samples: Vec<f32> = (0..frames)
            .map(|i| (i as f32 * 0.05).sin() * 0.36)
            .collect();
        let meta = cadence_core::sampler::SampleMetadata {
            root_midi,
            has_root: true,
            low_midi: Some(low_midi),
            high_midi: Some(high_midi),
            low_vel: Some(1),
            high_vel: Some(127),
            loop_mode: SampleLoopMode::Forward,
            loop_start: loop_start as usize,
            loop_end: loop_end as usize,
            ..Default::default()
        };
        cadence_core::sampler::write_wav_with_metadata(path, &samples, None, 48_000, &meta)
            .unwrap();
    }

    fn voice_rack_view(app: &App) -> crate::view::VoiceRackView {
        let snap = AudioSnapshot {
            sample_rate: 48_000,
            ..AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap, "silent");
        fv.decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Rack(r) => match r.visual {
                    RackLensVisualView::Voice(v) => Some(*v),
                    RackLensVisualView::Bus(_) | RackLensVisualView::Missing => None,
                },
                _ => None,
            })
            .expect("VoiceRackView must be visible")
    }

    #[test]
    fn rack_creation_and_modular_actions_roundtrip_with_undo() {
        let mut app = App::new_in_memory(Project::demo(), "rack-actions.json".into()).unwrap();

        // 1. Creating unified Voice Racks from each template.
        for (expected_name, tmpl) in [
            ("LeadX", RackTemplate::Synth),
            ("SmpX", RackTemplate::Sampler),
            ("KitX", RackTemplate::Kit),
            ("RackX", RackTemplate::Modular),
        ] {
            app.author(crate::RackOp::CreateRack {
                name: expected_name.into(),
                role: RackRole::Voice,
                sound: Some(workflow::SoundChoice::Template(tmpl)),
            })
            .unwrap();
            let r = app
                .document()
                .project()
                .racks
                .iter()
                .find(|r| r.name == expected_name)
                .expect("created Sound Rack");
            assert_eq!(r.voice_patch(), Some(&RackPatch::from_template(tmpl)));
        }

        // Focus `LeadX` for modular authoring actions.
        let lead_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "LeadX")
            .unwrap()
            .id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(lead_id)))
            .unwrap();
        let zone0_id = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone()
            .id();
        let initial_mods = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone()
            .modules()
            .len();

        // 2. Module add / rename / remove + Undo.
        app.author(crate::RackOp::AddModule {
            rack: lead_id,
            zone: zone0_id,
            kind: ModuleKindTag::Vco,
            name: Some("Sub Osc".into()),
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .first_zone()
                .modules()
                .len(),
            initial_mods + 1
        );
        let sub_osc_id = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone()
            .modules()
            .iter()
            .find(|m| m.name == "Sub Osc")
            .unwrap()
            .id;
        app.author(crate::RackOp::RenameModule {
            rack: lead_id,
            zone: zone0_id,
            module: sub_osc_id,
            name: "Harm Osc".into(),
        })
        .unwrap();
        assert!(app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone()
            .modules()
            .iter()
            .any(|m| m.name == "Harm Osc"));
        app.author(crate::RackOp::AddModule {
            rack: lead_id,
            zone: zone0_id,
            kind: ModuleKindTag::Drive,
            name: None,
        })
        .unwrap();
        app.author(crate::RackOp::AddModule {
            rack: lead_id,
            zone: zone0_id,
            kind: ModuleKindTag::LoFi,
            name: None,
        })
        .unwrap();
        app.author(crate::RackOp::RemoveModule {
            rack: lead_id,
            zone: zone0_id,
            module: sub_osc_id,
        })
        .unwrap();
        assert!(!app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone()
            .modules()
            .iter()
            .any(|m| m.name == "Harm Osc"));
        app.author(crate::HistoryStep::Undo).unwrap();
        assert!(app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone()
            .modules()
            .iter()
            .any(|m| m.name == "Harm Osc"));

        // 3. Patch & unpatch including feedback cable using ASCII `"z-1"` (never `"z⁻¹"`).
        // Default Synth zone has VCO (#1) -> Filter (#2). Patching Filter -> VCO.fm_in creates feedback.
        app.author(crate::RackOp::ConnectCable {
            rack: lead_id,
            zone: zone0_id,
            from_module: 2,
            to_module: 1,
            to_port: InPort::FmIn,
            amount: 0.5,
        })
        .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        let rv = voice_rack_view(&app);
        assert!(rv.patchbay.has_feedback);
        assert_eq!(rv.patchbay.feedback_badge, "z-1");
        let fb_cable = rv
            .patchbay
            .cables
            .iter()
            .find(|c| c.from_module == 2 && c.to_module == 1 && c.to_port == InPort::FmIn)
            .expect("feedback cable must appear in PatchbayDeckView");
        assert!(fb_cable.feedback);
        assert!(
            fb_cable.label.contains("z-1"),
            "feedback label must use ASCII z-1, got {:?}",
            fb_cable.label
        );
        assert!(!fb_cable.label.contains("z⁻¹"));
        let fb_id = fb_cable.cable_id;

        app.author(crate::RackOp::DisconnectCable {
            rack: lead_id,
            zone: zone0_id,
            cable: fb_id,
        })
        .unwrap();
        assert!(app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone()
            .cable(fb_id)
            .is_none());
        assert!(!voice_rack_view(&app).patchbay.has_feedback);
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();

        // 4. Pin & unpin controls.
        let before_pins = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .panel_pins()
            .len();
        app.author(crate::RackOp::PinControl {
            rack: lead_id,
            pin: PanelPin {
                target: InstrumentParam::Module {
                    zone: zone0_id,
                    module: 1,
                    param: ModuleParam::Tune,
                },
                label: "Osc Pitch".into(),
            },
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .panel_pins()
                .len(),
            before_pins + 1
        );
        let pin_idx = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .panel_pins()
            .iter()
            .position(|p| p.label == "Osc Pitch")
            .unwrap();
        app.author(crate::RackOp::UnpinControl {
            rack: lead_id,
            index: pin_idx,
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .panel_pins()
                .len(),
            before_pins
        );

        // 5. Zone CRUD & continuous parameter actions on any Sound Rack.
        app.author(crate::RackOp::ZoneAdd {
            rack: Some(lead_id),
            name: Some("Kick".into()),
            midi: Some(36),
            sample_path: None,
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .zones()
                .len(),
            2
        );
        app.author(crate::RackOp::ZoneSetRange {
            rack: Some(lead_id),
            low_midi: 36,
            high_midi: 40,
            root_midi: Some(36),
        })
        .unwrap();
        app.author(crate::RackOp::ZoneSetVelocity {
            rack: Some(lead_id),
            low_vel: 0.1,
            high_vel: 0.9,
        })
        .unwrap();
        app.author(crate::RackOp::ZoneSetChoke {
            rack: Some(lead_id),
            choke_group: Some(1),
        })
        .unwrap();
        app.author(crate::RackOp::ZoneRename {
            rack: Some(lead_id),
            name: "Sub Kick".into(),
        })
        .unwrap();
        let z1_id = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .zones()[1]
            .id();
        app.author(crate::ParamOp::SetParam {
            address: ParamRef::Zone {
                rack: lead_id,
                zone: z1_id,
                param: ZoneParam::Gain,
            },
            value: -3.0,
        })
        .unwrap();
        app.author(crate::ParamOp::SetParam {
            address: ParamRef::Zone {
                rack: lead_id,
                zone: z1_id,
                param: ZoneParam::Pan,
            },
            value: 0.25,
        })
        .unwrap();
        let z = &app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .zones()[1];
        assert_eq!(z.name(), "Sub Kick");
        assert_eq!((z.low_midi(), z.high_midi(), z.root_midi()), (36, 40, 36));
        assert!((z.low_vel() - 0.1).abs() < 1e-3 && (z.high_vel() - 0.9).abs() < 1e-3);
        assert_eq!(z.choke_group(), Some(1));
        assert!((z.gain_db() - (-3.0)).abs() < 0.05);
        assert!((z.pan() - 0.25).abs() < 0.02);

        app.author(crate::RackOp::ZoneDuplicate {
            rack: Some(lead_id),
            name: Some("Snare".into()),
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .zones()
                .len(),
            3
        );
        app.author(crate::RackOp::ZoneRemove {
            rack: Some(lead_id),
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .zones()
                .len(),
            2
        );
    }

    #[test]
    fn rack_deck_three_tab_keyboard_ux_panel_patchbay_zones() {
        let mut app = App::new_in_memory(Project::demo(), "rack-ux.json".into()).unwrap();
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);

        // `V` Lens Pie switches tabs: Panel (`w`) -> Patchbay (`e`) -> Zones (`r`) -> Panel (`w`).
        app.press_keys(["v", "e"]).unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
        app.press_keys(["v", "r"]).unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
        app.press_keys(["v", "e"]).unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
        app.press_keys(["v", "w"]).unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);

        // Panel tab: SelectRackModule selects VCO pill; Radial `ToggleRackPin` toggles Quick pin; `C` opens Add Module picker.
        let slot0 = app.editor().workspace().rack_ui().panel_slot;
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SelectRackModule(slot0 + 1)),
        )
        .unwrap();
        assert_eq!(app.editor().workspace().rack_ui().panel_slot, slot0 + 1);
        let rv_panel = voice_rack_view(&app);
        assert!(matches!(rv_panel.visual, ModuleVisualView::Vco { .. }));

        // Toggle Quick pin on focused VCO control via Parameter Bind Pie (`ToggleRackPin`).
        let pins_before = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .panel_pins()
            .len();
        let focused_addr = app.controls().focused_automatable_control_param().unwrap();
        app.open_menu(
            crate::RadialTarget::FocusedParam {
                address: focused_addr,
            },
            crate::RadialOrigin::Keyboard,
        )
        .unwrap();
        app.press_keys(["q"]).unwrap();
        let pins_after = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .panel_pins()
            .len();
        assert_ne!(pins_before, pins_after);

        // `c` opens Add Module picker -> pick item 1 (VCO) with Enter!
        let mods_before = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .modules()
            .len();
        app.press_keys(["c"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .first_zone()
                .modules()
                .len(),
            mods_before + 1
        );

        // Switch to Patchbay with `V -> E`: select column 0 (SOURCES), patch with `d` -> picker -> ValueInput -> Enter.
        app.press_keys(["v", "e"]).unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
        app.pointer_lens(crate::pointer::focused_test_source(&app).sound(
            crate::pointer::SoundOp::SelectPatchbayNode {
                col: 0,
                row: 0,
                open: false,
            },
        ))
        .unwrap();
        let cables_before = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .cables()
            .len();
        let rev_before_cancel = app.document().revision();

        // Cancel cable workflow at ValueInput step with Esc -> ZERO undo / revision change!
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(app.document().revision(), rev_before_cancel);
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .first_zone()
                .cables()
                .len(),
            cables_before
        );

        // Commit cable workflow: `d` -> Enter (choose target) -> type "75%" -> Enter!
        app.press_keys(["d"]).unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
        app.press_keys(["7", "5", "%"]).unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .first_zone()
                .cables()
                .len(),
            cables_before + 1
        );

        // Newly patched cable is automatically selected; adjust its amount via `e` Exact Value Entry and cut via `x`!
        let new_cid = app
            .editor()
            .workspace()
            .rack_ui()
            .patchbay_cable_id
            .expect("newly patched cable selected");
        assert!(app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .cable(new_cid)
            .is_some());
        let amt_before = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .cable(new_cid)
            .unwrap()
            .amount;
        app.press_keys(["e", "4", "0", "%", "Enter"]).unwrap();
        let amt_after = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .cable(new_cid)
            .unwrap()
            .amount;
        assert_ne!(amt_before, amt_after);
        app.press_keys(["x"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert!(app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .cable(new_cid)
            .is_none());

        // Enter on focused module in Patchbay (no cable selected) jumps straight to its Panel!
        assert!(app
            .editor()
            .workspace()
            .rack_ui()
            .patchbay_cable_id
            .is_none());
        let focused_pb_mod = voice_rack_view(&app).patchbay.selected_module.unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);
        let rv_after_jump = voice_rack_view(&app);
        assert!(rv_after_jump
            .modules
            .iter()
            .any(|p| p.active && p.module_id == Some(focused_pb_mod)));

        // Zones tab: `c` opens `"Add Zone…"` picker (`Enter` adds Blank Sampler), `SelectRackZone` selects active zone, `x` deletes zone.
        app.press_keys(["v", "r"]).unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
        app.press_keys(["c"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()
                .len(),
            2
        );
        let z2_id = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .zones()[1]
            .id();
        assert_eq!(voice_rack_view(&app).active_zone_id, z2_id);
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SelectRackZone(0)),
        )
        .unwrap();
        let z1_id = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .id();
        assert_eq!(voice_rack_view(&app).active_zone_id, z1_id);
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SelectRackZone(1)),
        )
        .unwrap();
        assert_eq!(voice_rack_view(&app).active_zone_id, z2_id);
        app.press_keys(["x"]).unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()
                .len(),
            1
        );
    }

    #[test]
    fn sample_browser_loads_wav_with_riff_metadata_and_auto_adds_sampler_module() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let samples_dir = root.join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        let wav_path = samples_dir.join("pad_c3.wav");
        write_synthetic_wav_with_riff_meta(&wav_path, 1024, 48, 44, 52, 100, 400);

        let proj_path = root.join("demo.json");
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
        io.insert_file(&wav_path, std::fs::read(&wav_path).unwrap());
        let mut app = App::with_host_io(
            Project::demo(),
            LiveFlags::default(),
            crate::DocumentPath::Suggested(proj_path),
            lib,
            io,
        )
        .unwrap();
        // Start with a fresh Synth Rack (zero Sampler modules!).
        app.author(crate::RackOp::CreateRack {
            name: "SynthToSample".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Synth)),
        })
        .unwrap();
        let rack_id = app
            .editor()
            .workspace()
            .active_voice_rack(app.document().project())
            .unwrap();
        assert!(app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .modules()
            .iter()
            .all(|m| !matches!(m.kind, ModuleKind::Sampler(_))));

        // Assign via Action::ZoneSetSample (shared SPOT with Sample Browser `B`!)
        app.author(crate::RackOp::ZoneSetSample {
            rack: Some(rack_id),
            path: "samples/pad_c3.wav".into(),
        })
        .unwrap();

        let patch = app.document().project().voice_patch(rack_id).unwrap();
        let zone = patch.first_zone();
        let smp_mod = zone
            .modules()
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .expect("Sampler module must be auto-added");
        let ModuleKind::Sampler(s) = &smp_mod.kind else {
            unreachable!()
        };
        assert_eq!(s.path.as_deref(), Some("samples/pad_c3.wav"));
        assert_eq!(zone.root_midi(), 48);
        assert_eq!(zone.low_midi(), 44);
        assert_eq!(zone.high_midi(), 52);
        assert_eq!(s.loop_mode, SampleLoopMode::Forward);
        assert_eq!(s.loop_start, 100);
        assert_eq!(s.loop_end, 400);
        assert!(app
            .assets()
            .resolved()
            .sample(module_sample_key(rack_id, zone.id(), smp_mod.id))
            .is_some());
        // Auto-wired Sampler -> Out.In
        let out_id = zone.out_module().unwrap().id;
        assert!(zone.cables().iter().any(|c| c.from_module == smp_mod.id
            && c.to_module == out_id
            && c.to_port == InPort::In));

        // Focus Sampler module in Panel -> ModuleVisualView::Sampler has non-empty peaks & loop!
        let module_id = smp_mod.id;
        crate::pointer::select_module(&mut app, rack_id, module_id);
        let rv = voice_rack_view(&app);
        match rv.visual {
            ModuleVisualView::Sampler {
                peaks,
                loop_mode,
                frames,
                ..
            } => {
                assert_eq!(frames, 1024);
                assert!(!peaks.is_empty());
                assert_eq!(loop_mode, SampleLoopMode::Forward);
            }
            other => panic!("expected Sampler visual, got {other:?}"),
        }
    }

    #[test]
    fn preset_browser_unified_rack_categories_bare_defaults_and_zero_undo_cancel() {
        let io = Arc::new(crate::host_io::MemoryHostIo::new("/virtual/studio"));
        io.insert_preset(
            "/virtual/studio/presets/acid-modular.preset.json",
            RackPreset::new(
                "Acid Modular",
                Some("Modular".into()),
                RackPatch::acid_303(),
            ),
        );
        io.insert_preset(
            "/virtual/studio/presets/test-kit.preset.json",
            RackPreset::new("Test Kit", Some("Kit".into()), RackPatch::default_kit()),
        );

        let proj_path = PathBuf::from("/virtual/studio/demo.json");
        let mut app = App::new_with_host_io(Project::demo(), proj_path, io).unwrap();
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        let orig_rack = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .clone();
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        assert!(!app.document().dirty());
        let orig_rev = app.document().revision();

        // Open Preset Browser via Module Radial (`Q -> F -> E`).
        app.press_keys(["q", "f", "e"]).unwrap();
        let pb = app
            .projection(&Default::default())
            .preset_browser()
            .expect("PresetBrowserView open");
        assert_eq!(pb.engine_label, "RACK");
        assert_eq!(pb.active_category, "All");
        assert_eq!(pb.categories.len(), 6);
        for bare_name in [
            "Init Synth",
            "Blank Sampler",
            "Blank Kit",
            "Blank Synth Kit",
            "Blank Modular",
        ] {
            assert!(
                pb.items.iter().any(|i| i.name == bare_name),
                "missing bare default '{bare_name}'"
            );
        }

        // Cycle category right with `Right` -> Synth -> Sampler -> Drums -> Kit -> Modular.
        app.press_keys(["Right", "Right", "Right", "Right"])
            .unwrap();
        let pb_kit = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap();
        assert_eq!(pb_kit.active_category, "Kit");
        assert!(pb_kit.items.iter().any(|i| i.name == "Test Kit"));

        app.press_keys(["Right"]).unwrap();
        let pb_mod = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap();
        assert_eq!(pb_mod.active_category, "Modular");
        assert!(pb_mod.items.iter().any(|i| i.name == "Acid Modular"));

        // Move to Acid Modular (live preview updates active Rack voice) then Esc cancels cleanly!
        let target_idx = pb_mod
            .items
            .iter()
            .position(|i| i.name == "Acid Modular")
            .unwrap();
        app.press_keys(["Home"]).unwrap();
        for _ in 0..target_idx {
            app.press_keys(["Down"]).unwrap();
        }
        assert_eq!(
            app.document().project().voice_patch(rack_id).unwrap(),
            &RackPatch::acid_303()
        );

        // Esc restores exact original patch with ZERO undo entries and clean dirty flag!
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(
            app.document().project().voice_patch(rack_id).unwrap(),
            &orig_rack
        );
        assert!(!app.document().dirty());
        assert_eq!(app.document().revision(), orig_rev);

        // Re-open Preset Browser, filter to Modular, commit Acid Modular with Enter -> ONE undo restores orig!
        app.press_keys(["q", "f", "e", "Right", "Right", "Right", "Right", "Right"])
            .unwrap();
        let pb2 = app
            .projection(&Default::default())
            .preset_browser()
            .unwrap();
        let idx2 = pb2
            .items
            .iter()
            .position(|i| i.name == "Acid Modular")
            .unwrap();
        app.press_keys(["Home"]).unwrap();
        for _ in 0..idx2 {
            app.press_keys(["Down"]).unwrap();
        }
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(
            app.document().project().voice_patch(rack_id).unwrap(),
            &RackPatch::acid_303()
        );
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(
            app.document().project().voice_patch(rack_id).unwrap(),
            &orig_rack
        );
    }

    #[test]
    fn bounce_into_rack_zone_and_new_sampler_rack() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let proj_path = root.join("bounce.json");
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
        let mut app = App::with_host_io(
            Project::demo(),
            LiveFlags::default(),
            crate::DocumentPath::Suggested(proj_path),
            lib,
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();
        let rack_id = app.document().project().voice_racks().next().unwrap().id;

        let zone_id = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .id();

        // A replacement follows the zone selected before rendering began.
        let out = app
            .session(crate::SessionOp::Bounce {
                scope: Some(BounceScope::Range {
                    start_bar: 1,
                    end_bar: 1,
                }),
                name: Some("Lead Resample".into()),
                create_lane: false,
                target: Some(BounceTarget::ReplaceZone {
                    rack: rack_id,
                    zone_id,
                    zone_name: None,
                }),
            })
            .unwrap();
        let req = out.bounce.expect("BounceRequest emitted");
        std::fs::create_dir_all(req.output_path().parent().unwrap()).unwrap();
        write_synthetic_wav_with_riff_meta(req.output_path(), 512, 60, 0, 127, 0, 0);
        io.insert_file(req.output_path(), std::fs::read(req.output_path()).unwrap());
        let mut patch = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .clone();
        let other_id = app
            .document()
            .zone_ids(rack_id)
            .unwrap()
            .allocate()
            .unwrap();
        let mut other = patch.first_zone().clone().with_id(other_id).unwrap();
        other.set_name("Other").unwrap();
        patch.insert_zone(Some(0), other.clone()).unwrap();
        app.author(crate::MaterialEdit::Edit {
            edit: Edit::UpdateRackVoice {
                id: rack_id,
                voice: patch,
            },
        })
        .unwrap();
        app.complete_bounce(&req, 0.25).unwrap();
        let patch = app.document().project().voice_patch(rack_id).unwrap();
        assert_eq!(patch.first_zone(), &other);
        let z0 = &patch.zones()[1];
        assert_eq!(z0.id(), zone_id);
        let smp_mod = z0
            .modules()
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .expect("Sampler added to target Rack zone");
        assert!(app
            .assets()
            .resolved()
            .sample(module_sample_key(rack_id, z0.id(), smp_mod.id))
            .is_some());

        // A missing zone cannot consume a completed bounce, even if another zone remains.
        let mut patch = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .clone();
        patch.remove_zone(zone_id).unwrap();
        app.author(crate::MaterialEdit::Edit {
            edit: Edit::UpdateRackVoice {
                id: rack_id,
                voice: patch,
            },
        })
        .unwrap();
        let before = app.document().project().clone();
        assert!(app
            .complete_bounce(&req, 0.25)
            .unwrap_err()
            .to_string()
            .contains("Target zone"));
        assert_eq!(app.document().project(), &before);

        // Bounce into a new sampler rack.
        let before_count = app.document().project().voice_racks().count();
        let out2 = app
            .session(crate::SessionOp::Bounce {
                scope: Some(BounceScope::Range {
                    start_bar: 1,
                    end_bar: 1,
                }),
                name: Some("Fresh Loop".into()),
                create_lane: false,
                target: Some(BounceTarget::NewSampler),
            })
            .unwrap();
        let req2 = out2.bounce.expect("BounceRequest for NewSampler");
        write_synthetic_wav_with_riff_meta(req2.output_path(), 512, 60, 0, 127, 0, 0);
        io.insert_file(
            req2.output_path(),
            std::fs::read(req2.output_path()).unwrap(),
        );
        app.complete_bounce(&req2, 0.25).unwrap();
        assert_eq!(
            app.document().project().voice_racks().count(),
            before_count + 1
        );
        let new_rack = app.document().project().voice_racks().last().unwrap();
        let new_z = new_rack.voice_patch().unwrap().first_zone();
        let new_smp = new_z
            .modules()
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .unwrap();
        assert!(app
            .assets()
            .resolved()
            .sample(module_sample_key(new_rack.id, new_z.id(), new_smp.id))
            .is_some());
    }

    #[test]
    fn all_twelve_module_visual_views_produce_finite_dsp_curves() {
        let mut rack = RackPatch::default_synth();
        rack.try_edit_zone_at(0, |z| {
            z.replace_graph(
                vec![
                    RackModule::new(1, "VCO", ModuleKind::Vco(VcoModule::default())),
                    RackModule::new(2, "Sampler", ModuleKind::Sampler(SamplerModule::default())),
                    RackModule::new(3, "Noise", ModuleKind::Noise(NoiseModule::default())),
                    RackModule::new(4, "Env", ModuleKind::Env(EnvModule::default())),
                    RackModule::new(5, "LFO", ModuleKind::Lfo(LfoModule::default())),
                    RackModule::new(6, "Filter", ModuleKind::Filter(FilterModule::default())),
                    RackModule::new(7, "VCA", ModuleKind::Vca(VcaModule::default())),
                    RackModule::new(8, "Drive", ModuleKind::Drive(DriveModule::default())),
                    RackModule::new(9, "LoFi", ModuleKind::LoFi(LoFiModule::default())),
                    RackModule::new(
                        10,
                        "Resonator",
                        ModuleKind::Resonator(ResonatorModule::default()),
                    ),
                    RackModule::new(11, "Out", ModuleKind::Out(OutModule::default())),
                ],
                vec![
                    PatchCable::new(1, 1, 6, InPort::In, 1.0),
                    PatchCable::new(2, 6, 7, InPort::In, 1.0),
                    PatchCable::new(3, 1, 7, InPort::Cv, 0.8), // Audio-rate RingMod CV!
                    PatchCable::new(4, 7, 11, InPort::In, 1.0),
                ],
            )
        })
        .unwrap();
        rack.set_panel_pins(vec![PanelPin::module(1, 6, ModuleParam::Cutoff, "Cutoff")])
            .unwrap();

        let mut proj = Project::demo();
        let rack_id = proj.voice_racks().next().unwrap().id;
        proj.apply(Edit::UpdateRackVoice {
            id: rack_id,
            voice: rack,
        })
        .unwrap();
        let mut app = App::new_in_memory(proj, "all-vis.json".into()).unwrap();
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();

        let mut seen = [false; 12];
        for slot in 0..12 {
            app.view(crate::Cursor::Panel(slot)).unwrap();
            let rv = voice_rack_view(&app);
            match rv.visual {
                ModuleVisualView::PinnedOverview {
                    osc_curve,
                    filter_curve,
                    env_curve,
                    ..
                } => {
                    assert!(
                        !osc_curve.is_empty() && !filter_curve.is_empty() && !env_curve.is_empty()
                    );
                    seen[0] = true;
                }
                ModuleVisualView::Vco { curve, .. } => {
                    assert!(curve.iter().all(|v| v.is_finite()));
                    seen[1] = true;
                }
                ModuleVisualView::Sampler { .. } => {
                    seen[2] = true;
                }
                ModuleVisualView::Noise { band_curve, .. } => {
                    assert!(!band_curve.is_empty() && band_curve.iter().all(|v| v.is_finite()));
                    seen[3] = true;
                }
                ModuleVisualView::Env { curve, .. } => {
                    assert!(!curve.is_empty());
                    seen[4] = true;
                }
                ModuleVisualView::Lfo { curve, .. } => {
                    assert!(!curve.is_empty() && curve.iter().all(|v| v.is_finite()));
                    seen[5] = true;
                }
                ModuleVisualView::Filter { curve, .. } => {
                    assert!(!curve.is_empty() && curve.iter().all(|v| v.is_finite()));
                    seen[6] = true;
                }
                ModuleVisualView::Vca {
                    ring_mod,
                    transfer_curve,
                    ..
                } => {
                    assert!(ring_mod);
                    assert!(
                        !transfer_curve.is_empty() && transfer_curve.iter().all(|v| v.is_finite())
                    );
                    seen[7] = true;
                }
                ModuleVisualView::Drive { transfer_curve, .. } => {
                    assert!(
                        !transfer_curve.is_empty() && transfer_curve.iter().all(|v| v.is_finite())
                    );
                    seen[8] = true;
                }
                ModuleVisualView::LoFi { transfer_curve, .. } => {
                    assert!(
                        !transfer_curve.is_empty() && transfer_curve.iter().all(|v| v.is_finite())
                    );
                    seen[9] = true;
                }
                ModuleVisualView::Resonator { modes, .. } => {
                    assert!(
                        !modes.is_empty()
                            && modes
                                .iter()
                                .all(|(x, h, d)| x.is_finite() && h.is_finite() && d.is_finite())
                    );
                    seen[10] = true;
                }
                ModuleVisualView::Out { voice_summary, .. } => {
                    assert!(!voice_summary.is_empty());
                    seen[11] = true;
                }
            }
        }
        assert!(
            seen.iter().all(|&s| s),
            "all 12 ModuleVisualView variants must be covered: {seen:?}"
        );
    }

    #[test]
    fn zones_tab_enter_opens_sample_name_output_and_l_switches_to_panel() {
        let mut app = App::new_in_memory(Project::demo(), "zones-enter.json".into()).unwrap();
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();

        // 1. Activating ZoneControl::SamplePath opens Sample Browser (`+ Add`).
        let sample_idx = app
            .controls()
            .rows()
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    ControlTarget::Zone {
                        field: ZoneControl::SamplePath,
                        ..
                    }
                )
            })
            .expect("SamplePath control present on Zones tab");
        app.view(crate::Cursor::Control(sample_idx)).unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(
            app.bindings().mode_name(),
            "SAMPLES",
            "Enter on SamplePath must open Sample Browser"
        );
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");

        // 2. Enter on ZoneControl::Name opens inline ValueInput rename and commits cleanly.
        let name_idx = app
            .controls()
            .rows()
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    ControlTarget::Zone {
                        field: ZoneControl::Name,
                        ..
                    }
                )
            })
            .expect("Name control present on Zones tab");
        app.view(crate::Cursor::Control(name_idx)).unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(
            app.bindings().mode_name(),
            "VALUE ENTRY",
            "Enter on ZoneControl::Name must open inline rename"
        );
        app.press_keys([crate::KeyStep::text("LeadZone")]).unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .first_zone()
                .name(),
            "LeadZone"
        );

        // 3. Zones tab opens directly on Zone Name (zone selection lives on the horizontal pill
        //    strip via h/l), and V -> W switches cleanly from Zones back to Panel.
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        let first_ctrl = app.controls().rows();
        assert!(
            matches!(
                first_ctrl.first().map(|c| &c.target),
                Some(ControlTarget::Zone {
                    field: ZoneControl::Name,
                    ..
                })
            ),
            "Zones tab must start directly on Zone Name without a redundant Zone selector row"
        );
        app.press_keys(["v", "w"]).unwrap();
        assert_eq!(
            app.editor().workspace().rack_ui().tab,
            RackTab::Panel,
            "V -> W from Zones tab must switch to Panel tab"
        );
    }

    #[test]
    fn rack_zones_crud_add_picker_voice_params_root_param_and_reorder() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let samples_dir = root.join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        let kick_wav = samples_dir.join("kick_c2.wav");
        let hat_wav = samples_dir.join("hat_f#2.wav");
        write_synthetic_wav_with_riff_meta(&kick_wav, 512, 36, 36, 36, 0, 0);
        write_synthetic_wav_with_riff_meta(&hat_wav, 512, 42, 42, 42, 0, 0);

        let proj_path = root.join("zones.json");
        let lib = cadence_core::sampler::SampleLibrary::from_roots(
            std::slice::from_ref(&samples_dir),
            Some(&proj_path),
        );
        let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
        io.insert_file(&kick_wav, std::fs::read(&kick_wav).unwrap());
        io.insert_file(&hat_wav, std::fs::read(&hat_wav).unwrap());
        io.insert_preset(
            root.join("presets/acid-lead.preset.json"),
            RackPreset::new("Acid Lead", Some("Synth".into()), RackPatch::acid_303()),
        );
        let mut app = App::with_host_io(
            Project::demo(),
            LiveFlags::default(),
            crate::DocumentPath::Suggested(proj_path),
            lib,
            io,
        )
        .unwrap();
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);

        // 1. VOICE params + Root Note are exposed directly as first-class ControlTarget::Param!
        let ctrls = app.controls().rows();
        for expected_param in [
            ZoneParam::RootMidi,
            ZoneParam::VoiceMode,
            ZoneParam::Legato,
            ZoneParam::Glide,
            ZoneParam::PitchTracking,
            ZoneParam::PhaseReset,
        ] {
            assert!(
                ctrls.iter().any(|c| matches!(
                    c.target,
                    ControlTarget::Param(ParamRef::Zone { param, .. }) if param == expected_param
                )),
                "Zones tab must expose ZoneParam::{expected_param:?} as ControlTarget::Param"
            );
        }
        // Nudge RootMidi via crate::pointer::DragOp::NudgeControlRow and reset via `0`.
        let root_idx = ctrls
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    ControlTarget::Param(ParamRef::Zone {
                        param: ZoneParam::RootMidi,
                        ..
                    })
                )
            })
            .unwrap();
        app.view(crate::Cursor::Control(root_idx)).unwrap();
        let orig_root = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .root_midi();
        app.pointer_drag(crate::pointer::DragOp::NudgeControlRow {
            row: root_idx,
            delta: 1,
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .first_zone()
                .root_midi(),
            orig_root + 1
        );
        app.press_keys(["0"]).unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .first_zone()
                .root_midi(),
            60
        );

        // 2. `c` opens `"Add Zone…"` picker supporting Blank Sampler (1), Synth Pad (2), Blank Modular (3),
        //    Sample Browser (4), From Preset (5), Load Preset into Active Zone (6), Import Folder (7), Blank Synth Kit (8).
        app.press_keys(["c"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        assert_eq!(
            app.projection(&Default::default())
                .picker()
                .unwrap()
                .items
                .len(),
            8
        );
        app.press_keys(["2"]).unwrap(); // Synth Pad
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()
                .len(),
            2
        );
        app.press_keys(["c", "3"]).unwrap(); // Blank Modular
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()
                .len(),
            3
        );
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()[2]
                .modules()
                .len(),
            1,
            "Blank Modular zone starts with only Out module"
        );

        // From Preset (New Zone) via option 5
        app.press_keys(["c", "5", "Enter"]).unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()
                .len(),
            4
        );

        // Sample Browser via option 4 adds a sample-loaded zone
        app.press_keys(["c", "4"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "SAMPLES");
        app.press_keys(["Enter"]).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.bindings().mode_name() == "SAMPLES" && std::time::Instant::now() < deadline {
            app.poll_browser_updates().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()
                .len(),
            5
        );

        // 3. `d` duplicates active zone right next to it, and `Action::ZoneMove` reorders zones.
        let z_before_dup = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .zones()[app.editor().workspace().rack_ui().zone_cursor]
            .id();
        app.press_keys(["d"]).unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()
                .len(),
            6
        );
        let dup_idx = app.editor().workspace().rack_ui().zone_cursor;
        let dup_id = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .zones()[dup_idx]
            .id();
        assert_ne!(dup_id, z_before_dup);
        app.author(crate::MaterialEdit::Edit {
            edit: Edit::ReorderRackZone {
                rack: rack_id,
                zone: dup_id,
                target_index: dup_idx - 1,
            },
        })
        .unwrap();
        assert_eq!(app.editor().workspace().rack_ui().zone_cursor, dup_idx - 1);
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()[dup_idx - 1]
                .id(),
            dup_id
        );

        // 4. Import Sample Folder via option 7 + `Ctrl+f` shortcut.
        app.press_keys(["c", "7"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "WORKFLOW");
        // Bare 'F' types cleanly into the folder path (e.g. `Funk/`), while `Ctrl+f` opens Finder.
        app.press_keys(["F"]).unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .authoring()
                .unwrap()
                .text,
            "F"
        );
        let dlg_out = app
            .key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL))
            .unwrap();
        let request = dlg_out.file_dialog.unwrap();
        assert_eq!(
            request.description(),
            &FileDialogKind::PickWorkflowSampleFolder
        );
        app.session(request.complete(Some(samples_dir.clone())))
            .unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .authoring()
                .unwrap()
                .text,
            samples_dir.to_string_lossy()
        );
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zones()
                .len(),
            2,
            "Importing folder of 2 synthetic WAVs replaces zones with 2 key-mapped zones"
        );
    }

    #[test]
    fn rack_panel_empty_pins_renames_pin_reorder_cable_repatch_resonator_hotkey_route_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let samples_dir = root.join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        write_synthetic_wav_with_riff_meta(&samples_dir.join("tone_a.wav"), 512, 60, 0, 127, 0, 0);
        write_synthetic_wav_with_riff_meta(&samples_dir.join("tone_b.wav"), 512, 60, 0, 127, 0, 0);

        let proj_path = root.join("rack_lifecycle.json");
        let tone_a = samples_dir.join("tone_a.wav");
        let tone_b = samples_dir.join("tone_b.wav");
        let lib =
            cadence_core::sampler::SampleLibrary::from_roots(&[samples_dir], Some(&proj_path));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(&root));
        io.insert_file(&tone_a, std::fs::read(&tone_a).unwrap());
        io.insert_file(&tone_b, std::fs::read(&tone_b).unwrap());
        let mut app = App::with_host_io(
            Project::demo(),
            LiveFlags::default(),
            crate::DocumentPath::Suggested(proj_path),
            lib,
            io,
        )
        .unwrap();

        // 1. Blank Modular has empty panel_pins, yet pill 0 ("Rack") keeps all 5 RackParam controls accessible!
        app.author(crate::RackOp::CreateRack {
            name: "ModBlank".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Modular)),
        })
        .unwrap();
        let mod_id = app
            .editor()
            .workspace()
            .selection()
            .voice_rack(app.document().project())
            .unwrap();
        let mod_zone_id = app
            .document()
            .project()
            .voice_patch(mod_id)
            .unwrap()
            .first_zone()
            .id();
        app.studio(StudioCommand::OpenRack(RackRef::Rack(mod_id)))
            .unwrap();
        assert!(app
            .document()
            .project()
            .voice_patch(mod_id)
            .unwrap()
            .panel_pins()
            .is_empty());
        let rv = voice_rack_view(&app);
        assert_eq!(rv.modules[0].module_id, None);
        assert_eq!(rv.modules[0].label, "Rack");
        assert_eq!(rv.modules[0].tag, "RACK");
        let ctrls = app.controls().rows();
        for p in RackParam::ALL {
            assert!(
                ctrls.iter().any(|c| matches!(
                    c.target,
                    ControlTarget::Param(ParamRef::Rack { param, .. }) if param == p
                )),
                "Empty panel_pins must still expose RackParam::{p:?} on pill 0"
            );
        }

        // 2. Add Module picker (`c`) hotkey `0` selects #10 (`Resonator`) directly!
        app.press_keys(["c", "0"]).unwrap();
        assert!(
            app.document()
                .project()
                .voice_patch(mod_id)
                .unwrap()
                .first_zone()
                .modules()
                .iter()
                .any(|m| m.kind.tag() == ModuleKindTag::Resonator),
            "Pressing `c` then `0` must add Resonator (#10)"
        );

        // 3. `Ctrl+b` targets the currently focused Sampler module on Panel (when 2 Sampler modules exist)!
        app.author(crate::RackOp::AddModule {
            rack: mod_id,
            zone: mod_zone_id,
            kind: ModuleKindTag::Sampler,
            name: Some("SampA".into()),
        })
        .unwrap();
        app.author(crate::RackOp::AddModule {
            rack: mod_id,
            zone: mod_zone_id,
            kind: ModuleKindTag::Sampler,
            name: Some("SampB".into()),
        })
        .unwrap();
        let samp_b_id = app
            .document()
            .project()
            .voice_patch(mod_id)
            .unwrap()
            .first_zone()
            .modules()
            .iter()
            .find(|m| m.name == "SampB")
            .unwrap()
            .id;
        crate::pointer::select_module(&mut app, mod_id, samp_b_id);
        app.press_keys(["Ctrl+b"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "SAMPLES");
        assert!(
            app.projection(&Default::default())
                .sample_browser()
                .unwrap()
                .destination
                .contains("SampB"),
            "B on Panel must target the focused Sampler module (SampB), got: {}",
            app.projection(&Default::default())
                .sample_browser()
                .unwrap()
                .destination
        );
        app.press_keys(["Esc"]).unwrap();

        // 4. Contextual `r` rename on Panel module pill, Quick Pin label, pin reorder, and pinned badge!
        let lead_id = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(lead_id)))
            .unwrap();
        app.view(crate::Cursor::Panel(0)).unwrap();
        app.view(crate::Cursor::Control(0)).unwrap();
        assert!(!app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .panel_pins()
            .is_empty());
        // Row 0 on Quick pill is a QUICK pin → `r` renames the pin label!
        let pin0_target = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .panel_pins()[0]
            .target;
        app.press_keys([
            crate::KeyStep::text("rMagicCut"),
            crate::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .panel_pins()[0]
                .label,
            "MagicCut"
        );
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .panel_pins()[0]
                .target,
            pin0_target
        );
        let pin = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .panel_pins()[0]
            .clone();
        app.author(crate::MaterialEdit::Edit {
            edit: Edit::PinPanelControl {
                rack: lead_id,
                pin,
                index: Some(1),
            },
        })
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .panel_pins()[1]
                .label,
            "MagicCut"
        );
        assert_eq!(app.editor().workspace().control_cursor(), 1);

        // Select a module pill (`SelectRackModule(1)`): pinned controls carry `ControlView.pinned == true`, and `r` renames module!
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SelectRackModule(1)),
        )
        .unwrap();
        let rv_mod = voice_rack_view(&app);
        let focused_mid = rv_mod
            .modules
            .iter()
            .find(|p| p.active)
            .unwrap()
            .module_id
            .unwrap();
        app.press_keys([
            crate::KeyStep::text("rMainOsc"),
            crate::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .first_zone()
                .module(focused_mid)
                .unwrap()
                .name,
            "MainOsc"
        );
        // Check ControlView.pinned marks pinned params cleanly on a module that has a pinned param.
        let pin_mod = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .panel_pins()
            .iter()
            .find_map(|p| match p.target {
                InstrumentParam::Module { module, .. } => Some(module),
                _ => None,
            });
        if let Some(pm) = pin_mod {
            crate::pointer::select_module(&mut app, lead_id, pm);
            let fv = app.frame_view(&AudioSnapshot::default(), "test");
            let rv = fv
                .decks
                .iter()
                .find_map(|d| match &d.view {
                    crate::view::DeckView::Rack(rv) => Some(rv),
                    _ => None,
                })
                .expect("Sound Rack deck view");
            assert!(
                rv.controls.iter().any(|c| c.pinned),
                "Module pill with a pinned parameter must set ControlView.pinned = true"
            );
        }

        // 5. Patchbay: duplicate cables filtered out of `c` connect picker, AND `c` on a selected cable
        //    re-patches destination preserving exact cable ID, Quick Panel pins, and Macro bindings!
        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
        let z0 = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone()
            .clone();
        let existing_cable = z0.cables()[0];
        // Focus cable's source module and open connect picker (`d`): existing (from -> to.port) must be filtered out!
        let (col, row) = patchbay_columns(&z0)
            .into_iter()
            .enumerate()
            .find_map(|(col, ids)| {
                ids.iter()
                    .position(|id| *id == existing_cable.from_module)
                    .map(|row| (col, row))
            })
            .unwrap();
        let source = crate::pointer::focused_test_source(&app);
        app.pointer_lens(source.sound(crate::pointer::SoundOp::SelectPatchbayNode {
            col,
            row,
            open: false,
        }))
        .unwrap();
        assert!(app
            .editor()
            .workspace()
            .rack_ui()
            .patchbay_cable_id
            .is_none());
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        let existing_dst_name = format!(
            "{}.{}",
            z0.module(existing_cable.to_module).unwrap().name,
            existing_cable.to_port.short_label()
        );
        assert!(
            !app.projection(&Default::default())
                .picker()
                .unwrap()
                .items
                .iter()
                .any(|(name, _, _)| name == &existing_dst_name),
            "Connect-cable picker must filter out already-connected target '{existing_dst_name}'"
        );
        app.press_keys(["Esc"]).unwrap();

        // Pin `existing_cable` and bind it to Macro 1, then select it and press `d` to re-patch!
        let cable_param = InstrumentParam::Cable {
            zone: z0.id(),
            cable: existing_cable.id,
        };
        app.author(crate::RackOp::PinControl {
            rack: lead_id,
            pin: PanelPin {
                target: cable_param,
                label: "SendDepth".into(),
            },
        })
        .unwrap();
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SelectRackCable(existing_cable.id)),
        )
        .unwrap();
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        assert!(app
            .projection(&Default::default())
            .picker()
            .unwrap()
            .title
            .starts_with("RE-PATCH"));
        // Pick item #2 (a different destination port than current item #1).
        app.press_keys(["2"]).unwrap();
        let z0_after = app
            .document()
            .project()
            .voice_patch(lead_id)
            .unwrap()
            .first_zone();
        let repatched = z0_after
            .cable(existing_cable.id)
            .expect("Cable ID must be preserved after re-patch");
        assert!(
            (repatched.to_module, repatched.to_port)
                != (existing_cable.to_module, existing_cable.to_port),
            "Re-patched cable must point to the newly chosen destination"
        );
        assert!(
            app.document()
                .project()
                .voice_patch(lead_id)
                .unwrap()
                .panel_pins()
                .iter()
                .any(|p| p.target == cable_param && p.label == "SendDepth"),
            "Re-patching cable must preserve Quick Panel pin targeting cable ID"
        );

        // 6. Bus route picker routes the Voice Rack to a Bus Rack directly!
        app.author(crate::RackOp::CreateRack {
            name: "AltBus".into(),
            role: RackRole::Bus,
            sound: None,
        })
        .unwrap();
        let alt_bus_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "AltBus")
            .unwrap()
            .id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(lead_id)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        app.press_keys(["q", "f", "g"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        let alt_pos = app
            .projection(&Default::default())
            .picker()
            .unwrap()
            .items
            .iter()
            .position(|(n, _, _)| n == "AltBus")
            .unwrap();
        for _ in 0..alt_pos {
            app.press_keys(["Down"]).unwrap();
        }
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(
            app.document()
                .project()
                .rack(lead_id)
                .unwrap()
                .out()
                .output(),
            RackRef::Rack(alt_bus_id)
        );

        // 7. `Shift+X` on Rack opens Confirm with dependent summary and deletes Rack + dependents atomically!
        let lane_count_before = app.document().project().lanes.len();
        app.press_keys(["X"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "CONFIRM");
        let (_, detail) = app
            .projection(&Default::default())
            .confirm_prompt()
            .expect("Confirm detail for DeleteRack");
        assert!(
            detail.contains("Delete"),
            "Confirm detail must describe Rack deletion: {detail}"
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(app.status(), "Cancelled");
        assert!(app.document().project().rack(lead_id).is_some());

        app.press_keys(["X", "y"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert!(app.document().project().rack(lead_id).is_none());
        assert!(app.document().project().lanes.len() <= lane_count_before);
        // Single `Ctrl+z` restores the deleted Rack and all dependent lanes cleanly!
        app.press_keys(["Ctrl+z"]).unwrap();
        assert!(app.document().project().rack(lead_id).is_some());
        assert_eq!(app.document().project().lanes.len(), lane_count_before);
    }

    #[test]
    fn patchbay_view_projects_live_rack_activity_and_watch_target() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/tmp/patchbay.json"))
            .expect("init app");
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        let zone = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone();
        let zone_id = zone.id();
        let vco_id = zone.modules()[0].id;
        let cable_id = zone.cables()[0].id;

        // Not viewing Patchbay yet -> watch target is None.
        assert_eq!(app.controls().visible_patchbay(), None);

        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);
        assert_eq!(app.controls().visible_patchbay(), None);

        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        assert_eq!(app.controls().visible_patchbay(), Some((rack_id, zone_id)));

        let mut tel = cadence_core::runtime::RackActivityTelemetry::for_zone(rack_id, zone_id);
        tel.set_module_peak(vco_id, 1.25);
        tel.set_cable_peak(cable_id, 0.72);
        let mut snap = AudioSnapshot::default();
        snap.set_rack_activity(tel);

        let fv = app.frame_view(&snap, "test");
        let pb = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(rv) => match &rv.visual {
                    RackLensVisualView::Voice(v) => Some(&v.patchbay),
                    _ => None,
                },
                _ => None,
            })
            .expect("Patchbay deck view");
        let node = pb
            .nodes
            .iter()
            .find(|n| n.module_id == vco_id)
            .expect("module node");
        assert!((node.activity - 1.25).abs() < 1e-6);
        assert!(node.hot, "audio module peak > 1.0 must flag hot headroom");
        let cable = pb
            .cables
            .iter()
            .find(|c| c.cable_id == cable_id)
            .expect("cable view");
        assert!((cable.activity - 0.72).abs() < 1e-6);

        // Switching away to Panel disables watch target cleanly.
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        assert_eq!(app.controls().visible_patchbay(), None);
    }

    #[test]
    fn patchbay_add_module_clears_selected_cable_before_connect() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/tmp/patchbay-add.json"))
            .expect("init app");
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();

        // Select an existing cable so `patchbay_cable_id` is populated.
        let cable_id = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .cables()[0]
            .id;
        app.pointer_lens(
            crate::pointer::focused_test_source(&app)
                .sound(crate::pointer::SoundOp::SelectRackCable(cable_id)),
        )
        .unwrap();
        let mod_ids_before: Vec<u16> = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .modules()
            .iter()
            .map(|m| m.id)
            .collect();

        // Add a new module (`c` -> item `5`, Lfo) and confirm the stale cable selection clears.
        app.press_keys(["c"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        app.press_keys(["5"]).unwrap();
        assert_eq!(app.editor().workspace().rack_ui().patchbay_cable_id, None);

        let zone = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone();
        let added = zone
            .modules()
            .iter()
            .find(|m| !mod_ids_before.contains(&m.id))
            .expect("new module added");
        assert_eq!(
            app.editor().workspace().rack_ui().patchbay_module(zone),
            Some(added.id)
        );

        // Pressing `d` immediately patches from the newly added module rather than re-patching the old cable.
        let added_name = added.name.clone();
        app.press_keys(["d"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        let picker = app
            .projection(&Default::default())
            .picker()
            .expect("connect picker");
        assert!(
            picker
                .title
                .starts_with(&format!("PATCH FROM {added_name}")),
            "expected PATCH FROM {added_name}, got: {}",
            picker.title
        );
    }

    #[test]
    fn patchbay_status_identifies_tab_and_cable_endpoints() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("/tmp/patchbay-status.json"))
                .expect("init app");
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();

        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
        assert!(app.status().contains("Drag between ports to connect"));
        let zone = app
            .editor()
            .workspace()
            .active_rack_zone(app.document().project(), rack_id)
            .unwrap();
        let cable = &zone.cables()[0];
        let summary = app
            .editor()
            .workspace()
            .patchbay_cable_summary(zone, cable.id);
        assert!(summary.contains(&format!("Cable c{}", cable.id)));
        assert!(summary.contains(cable.to_port.slug()));
    }
}

// ─── Rack, Zone, Patchbay, Effect & Mixer Pickers ────────────────────────────
mod rack_pickers {
    use super::*;
    use crate::controller::editor::picker::{Pick, Picker, Row};
    use crate::zones::AddZoneTemplate;
    use cadence_core::rack::{
        cable_default_amount, compile_zone_graph, format_cable_amount, InPort, ModuleKindTag,
        PatchCable,
    };

    impl crate::Editor {
        pub(in crate::controller) fn open_move_effect_rack_picker(
            &mut self,
            document: &Document,
            device: Id,
        ) -> Result<String> {
            let project = document.project();
            let (owner, effect) = project.device(device).context("Effect missing")?;
            let choices = crate::workspace::mixer::strips(project)
                .filter(|r| {
                    r.rack_ref() == owner || r.chain.len() < cadence_core::mixer::MAX_CHAIN_EFFECTS
                })
                .map(|r| {
                    let current = if owner == r.rack_ref() {
                        "current · "
                    } else {
                        ""
                    };
                    (
                        r.rack_ref(),
                        r.name.clone(),
                        format!("{} · {current}{} FX", r.role().label(), r.chain.len()),
                    )
                });
            Ok(self.open_picker(Picker::choices(
                format!("MOVE EFFECT TO RACK · {}", effect.name),
                "Effect rack unchanged",
                choices,
                Some(&owner),
                |rack| Pick::MoveEffect(device, rack),
            )))
        }

        pub(in crate::controller) fn open_filter_env_source_picker(
            &mut self,
            document: &Document,
            device: Id,
        ) -> Result<String> {
            let (_, dev) = document
                .project()
                .device(device)
                .context("Effect missing")?;
            let current_node = match dev.kind {
                cadence_core::mixer::EffectKind::Filter(fp) => fp.env_node_id,
                _ => bail!("Only Filter effects support a rhythmic envelope source"),
            };
            let dev_name = dev.name.clone();
            let bank_count = document.filter_grooves_bank().len();
            let bank_desc = if bank_count == 0 {
                "Built-in bank (empty · neutral pulse)".into()
            } else {
                format!(
                    "Built-in bank ({bank_count} groove{})",
                    if bank_count == 1 { "" } else { "s" }
                )
            };
            let mut items = vec![(None, "Groove Bank".into(), bank_desc)];
            for nid in document.filter_env_node_candidates() {
                if let Some(node) = document.project().node(nid) {
                    let period = document.project().editor_period(nid)?;
                    let detail = if period > 64 {
                        format!("{} · {period} steps (64-step window)", node.body.summary())
                    } else {
                        format!("{} · {period} steps", node.body.summary())
                    };
                    items.push((Some(nid), node.display_name(), detail));
                }
            }
            Ok(self.open_picker(Picker::choices(
                format!("FILTER ENV SOURCE · {dev_name}"),
                "Env source unchanged",
                items,
                Some(&current_node),
                |node| Pick::FilterSource(device, node),
            )))
        }

        pub(in crate::controller) fn open_rack_add_module_picker(
            &mut self,
            project: &Project,
            rack: Id,
        ) -> Result<String> {
            let voice = project.voice_patch(rack).context("Voice Rack missing")?;
            let z_idx = voice.clamp_zone_index(self.workspace().rack_ui_for_rack(rack).zone_cursor);
            let zone = &voice.zones()[z_idx];
            ensure!(
                zone.modules().len() < cadence_core::rack::MAX_MODULES_PER_ZONE,
                "Zone '{}' already has the maximum {} modules",
                zone.name(),
                cadence_core::rack::MAX_MODULES_PER_ZONE
            );
            let zone_id = zone.id();
            let zone_name = zone.name().to_string();
            let items = ModuleKindTag::ADDABLE.iter().copied().map(|tag| {
                let desc = match tag {
                    ModuleKindTag::Vco => "Oscillator · Sine/Tri/Saw/Pulse · FM & PW",
                    ModuleKindTag::Sampler => "Sample player · WAV loop/slice/pitch",
                    ModuleKindTag::Noise => "Noise source · White/Pink",
                    ModuleKindTag::Env => "ADSR / Hold-Decay envelope (CV modulator)",
                    ModuleKindTag::Lfo => "Low-frequency oscillator (free/sync CV)",
                    ModuleKindTag::Filter => "SVF/Acid/6dB filter · Cutoff/Res/CV",
                    ModuleKindTag::Vca => "Voltage-controlled amplifier / RingMod",
                    ModuleKindTag::Drive => "Waveshaper saturation & overdrive",
                    ModuleKindTag::LoFi => "Bitcrusher & sample-rate reducer",
                    ModuleKindTag::Resonator => {
                        "Modal physical resonator · String/Bar/Membrane/Plate"
                    }
                    ModuleKindTag::Out => "Voice output stage",
                };
                (tag, tag.label().into(), desc.into())
            });
            Ok(self.open_picker(Picker::choices(
                format!("ADD MODULE · {zone_name}"),
                "No module added",
                items,
                None,
                |kind| {
                    Pick::action(RackOp::AddModule {
                        rack,
                        zone: zone_id,
                        kind,
                        name: None,
                    })
                },
            )))
        }

        pub(in crate::controller) fn open_rack_add_zone_picker(
            &mut self,
            project: &Project,
            rack: Id,
        ) -> Result<String> {
            let r = project.rack(rack).context("Rack missing")?;
            let voice = r.voice_patch().context("Rack has no voice stage")?;
            let rack_name = r.name.clone();
            let zone = &voice.zones()[self.workspace().active_zone_index(rack, voice)];
            let active_zone = zone.name();
            let items = vec![
                (
                    Pick::ZoneTemplate(rack, AddZoneTemplate::BlankSampler),
                    "Blank Sampler".into(),
                    "New [Sampler → Out] zone ready for sample load".into(),
                ),
                (
                    Pick::ZoneTemplate(rack, AddZoneTemplate::SynthPad),
                    "Synth Pad".into(),
                    "New fixed-pitch Synth drum/percussion voice on next free key".into(),
                ),
                (
                    Pick::ZoneTemplate(rack, AddZoneTemplate::BlankModular),
                    "Blank Modular".into(),
                    "Clean Eurorack canvas (Out module ready to patch)".into(),
                ),
                (
                    Pick::ZoneSample(rack),
                    "Sample Browser…".into(),
                    "Browse audio files and add a new sample-loaded zone".into(),
                ),
                (
                    Pick::PresetBrowser { rack, zone: None },
                    "From Preset (New Zone)…".into(),
                    "Append any single-zone Rack preset as a new zone".into(),
                ),
                (
                    Pick::PresetBrowser {
                        rack,
                        zone: Some(zone.id()),
                    },
                    format!("Load Preset into '{active_zone}'…"),
                    "Replace the active zone's voice from a single-zone preset".into(),
                ),
                (
                    Pick::WorkflowKind(WorkflowKind::ZoneImportFolder(rack)),
                    "Import Sample Folder…".into(),
                    "Scan a folder of audio files into key-mapped kit zones".into(),
                ),
                (
                    Pick::ZoneTemplate(rack, AddZoneTemplate::BlankSynthKit),
                    "Blank Synth Kit".into(),
                    "Seed pure-synthesis starter drum pads (BD, SD, CH, OH with hat choke group)"
                        .into(),
                ),
            ];
            Ok(self.open_picker(Picker::actions(
                format!("ADD ZONE · {rack_name}"),
                "Zones unchanged",
                items,
            )))
        }

        pub(in crate::controller) fn open_rack_zone_preset_picker(
            &mut self,
            project: &Project,
            assets: &AssetCatalogs,
            rack: Id,
            zone: Option<u16>,
        ) -> Result<String> {
            let owner = project.voice_rack(rack).context("Rack missing")?;
            let title = if let Some(id) = zone {
                let name = project
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(id))
                    .context("Zone missing")?
                    .name();
                format!("LOAD PRESET INTO ZONE · {name}")
            } else {
                format!("ADD ZONE FROM PRESET · {}", owner.name)
            };
            let mut entries: Vec<Row<String>> = assets
                .presets()
                .entries()
                .iter()
                .filter(|e| e.patch.zones().len() == 1)
                .map(|e| {
                    let cat = e.category.as_deref().unwrap_or("Rack");
                    let z0 = e.patch.first_zone();
                    (
                        e.id.clone(),
                        e.name.clone(),
                        format!("{cat} · {}m/{}c", z0.modules().len(), z0.cables().len()),
                    )
                })
                .collect();
            entries.sort_by_key(|a| a.1.to_ascii_lowercase());
            ensure!(
                !entries.is_empty(),
                "No single-zone presets available in preset catalog"
            );
            Ok(self.open_picker(Picker::choices(
                title,
                "Zones unchanged",
                entries,
                None,
                |id| Pick::ZonePreset { rack, zone, id },
            )))
        }

        fn rack_cable_target_candidates(
            zone: &cadence_core::rack::RackZone,
            from_module: u16,
            src_tag: ModuleKindTag,
            existing_cable: Option<PatchCable>,
        ) -> Vec<Row<(u16, InPort)>> {
            let mut candidates: Vec<(u8, Row<(u16, InPort)>)> = Vec::new();
            for dst in zone.modules() {
                let dst_tag = dst.kind.tag();
                for &port in dst_tag.in_ports() {
                    let is_current =
                        existing_cable.is_some_and(|c| dst.id == c.to_module && port == c.to_port);
                    let dup = zone.cables().iter().any(|c| {
                        existing_cable.is_none_or(|ec| c.id != ec.id)
                            && c.from_module == from_module
                            && c.to_module == dst.id
                            && c.to_port == port
                    });
                    if dup {
                        continue;
                    }
                    let default_amt = cable_default_amount(dst_tag, port);
                    let mut probe = zone.clone();
                    let probe_id = if let Some(ec) = existing_cable {
                        let mut cables = probe.cables().to_vec();
                        if let Some(c) = cables.iter_mut().find(|c| c.id == ec.id) {
                            c.to_module = dst.id;
                            c.to_port = port;
                            c.amount = default_amt;
                        }
                        let _ = probe.replace_graph(probe.modules().to_vec(), cables);
                        ec.id
                    } else {
                        let cid = probe.next_cable_id();
                        let _ = probe.add_cable(PatchCable::new(
                            cid,
                            from_module,
                            dst.id,
                            port,
                            default_amt,
                        ));
                        cid
                    };
                    let is_feedback = compile_zone_graph(&probe)
                        .ok()
                        .and_then(|g| {
                            g.cables
                                .iter()
                                .find(|c| c.cable_id == probe_id)
                                .map(|c| c.feedback)
                        })
                        .unwrap_or(false);
                    let is_default = dst_tag.default_in_port(src_tag) == Some(port);
                    let rank = if is_current {
                        0
                    } else if dst.id == from_module {
                        4
                    } else if is_feedback {
                        3
                    } else if is_default {
                        1
                    } else {
                        2
                    };
                    let mut detail = format!(
                        "{} · default {}",
                        port.label(),
                        format_cable_amount(dst_tag, port, default_amt)
                    );
                    if is_current {
                        detail.push_str(" (current)");
                    } else if is_feedback {
                        detail.push_str(" [z-1]");
                    } else if existing_cable.is_none() && is_default {
                        detail.push_str(" *");
                    }
                    candidates.push((
                        rank,
                        (
                            (dst.id, port),
                            format!("{}.{}", dst.name, port.short_label()),
                            detail,
                        ),
                    ));
                }
            }
            candidates.sort_by_key(|(rank, _)| *rank);
            candidates.into_iter().map(|(_, item)| item).collect()
        }

        pub(in crate::controller) fn open_rack_repatch_cable_picker(
            &mut self,
            project: &Project,
            rack: Id,
            zone_id: u16,
            cable_id: u16,
        ) -> Result<String> {
            let voice = project.voice_patch(rack).context("Voice Rack missing")?;
            let zone = voice.zone(zone_id).context("Rack zone missing")?;
            let cable = *zone.cable(cable_id).context("Patchbay cable missing")?;
            let src = zone
                .module(cable.from_module)
                .context("Source module missing")?;
            let src_name = src.name.clone();
            let items = Self::rack_cable_target_candidates(
                zone,
                cable.from_module,
                src.kind.tag(),
                Some(cable),
            );
            ensure!(
                !items.is_empty(),
                "No valid destination ports available to re-patch c{cable_id}"
            );
            Ok(self.open_picker(Picker::choices(
                format!("RE-PATCH c{cable_id} FROM {src_name} → TARGET.PORT"),
                "Cables unchanged",
                items,
                Some(&(cable.to_module, cable.to_port)),
                |(to, port)| Pick::Repatch {
                    rack,
                    zone: zone_id,
                    cable: cable_id,
                    to,
                    port,
                },
            )))
        }

        pub(in crate::controller) fn open_rack_connect_cable_picker(
            &mut self,
            project: &Project,
            rack: Id,
            zone_id: u16,
            from_module: u16,
        ) -> Result<String> {
            let voice = project.voice_patch(rack).context("Voice Rack missing")?;
            let zone = voice.zone(zone_id).context("Rack zone missing")?;
            let src = zone.module(from_module).context("Source module missing")?;
            ensure!(
                src.kind.has_output(),
                "Module '{}' ({}) has no output jack",
                src.name,
                src.kind.tag().label()
            );
            ensure!(
                zone.cables().len() < cadence_core::rack::MAX_CABLES_PER_ZONE,
                "Zone '{}' already has the maximum {} cables",
                zone.name(),
                cadence_core::rack::MAX_CABLES_PER_ZONE
            );
            let src_name = src.name.clone();
            let zone_name = zone.name().to_string();
            let items = Self::rack_cable_target_candidates(zone, from_module, src.kind.tag(), None);
            ensure!(
                !items.is_empty(),
                "No valid input ports available in zone '{zone_name}'"
            );
            Ok(self.open_picker(Picker::choices(
                format!("PATCH FROM {src_name} → TARGET.PORT"),
                "Cables unchanged",
                items,
                None,
                |(to, port)| Pick::Patch {
                    rack,
                    zone: zone_id,
                    from: from_module,
                    to,
                    port,
                },
            )))
        }

        pub(in crate::controller) fn open_rack_select_cable_picker(
            &mut self,
            project: &Project,
            rack: Id,
            zone_id: u16,
            attached: &[u16],
        ) -> Result<String> {
            let voice = project.voice_patch(rack).context("Voice Rack missing")?;
            let zone = voice.zone(zone_id).context("Rack zone missing")?;
            let compiled = compile_zone_graph(zone).ok();
            let mut items = Vec::new();
            for &cid in attached {
                let Some(cable) = zone.cable(cid) else {
                    continue;
                };
                let src_name = zone
                    .module(cable.from_module)
                    .map_or("?", |m| m.name.as_str());
                let (dst_name, dst_tag) = zone
                    .module(cable.to_module)
                    .map_or(("?", ModuleKindTag::Out), |m| {
                        (m.name.as_str(), m.kind.tag())
                    });
                let is_fb = compiled
                    .as_ref()
                    .and_then(|g| g.cables.iter().find(|c| c.cable_id == cid))
                    .is_some_and(|c| c.feedback);
                let mut detail = format_cable_amount(dst_tag, cable.to_port, cable.amount);
                if is_fb {
                    detail.push_str(" [z-1]");
                }
                items.push((
                    cid,
                    format!(
                        "#{cid} {src_name} → {dst_name}.{}",
                        cable.to_port.short_label()
                    ),
                    detail,
                ));
            }
            ensure!(!items.is_empty(), "No attached cables found");
            Ok(self.open_picker(Picker::choices(
                "EDIT PATCH CABLE AMOUNT",
                "Cables unchanged",
                items,
                None,
                |cable| Pick::Cable {
                    rack,
                    zone: zone_id,
                    cable,
                },
            )))
        }

        pub(in crate::controller) fn open_mixer_add_picker(
            &mut self,
            project: &Project,
            rack: RackRef,
        ) -> Result<String> {
            let name = workspace::mixer::label(project, rack);
            let mut rows = vec![(
                WorkflowKind::Effect,
                "Add Chain Effect…".into(),
                format!("Add EQ, Filter, Comp, Drive, Delay, Chorus, Reverb, or Limiter on {name}"),
            )];
            if project.rack_ref(rack).is_some_and(|r| r.role().can_send()) {
                rows.push((
                    WorkflowKind::Send,
                    "Add Rack Send…".into(),
                    format!("Route {name} to a Return Rack"),
                ));
            }
            rows.push((
                WorkflowKind::Duck,
                "Add Sidechain Duck…".into(),
                format!("Configure lane-triggered ducking on {name}"),
            ));
            rows.push((
                WorkflowKind::BusRack,
                "Add Bus / Return Rack…".into(),
                "Create a new Bus or Return Sound Rack".into(),
            ));
            Ok(self.open_picker(Picker::choices(
                format!("ADD TO MIXER · {name}"),
                "Nothing added",
                rows,
                None,
                |kind| Pick::Workflow(rack, kind),
            )))
        }
    }
}
