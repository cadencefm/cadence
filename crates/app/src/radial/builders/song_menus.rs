//! Menus built from the song and its mute and solo state alone.
use super::*;
use crate::rack::cable_summary;
use cadence_core::mixer::{LiveFlags, Rack};

pub(super) struct SongMenus<'a> {
    project: &'a Project,
    flags: &'a LiveFlags,
}

impl App {
    pub(super) fn song_menus(&self) -> SongMenus<'_> {
        let (project, flags) = (self.doc().project(), self.doc().flags());
        SongMenus { project, flags }
    }
}

impl SongMenus<'_> {
    fn rack_name(&self, rack: RackRef) -> &str {
        self.project.rack_name(rack).unwrap_or("Missing")
    }

    pub(super) fn section(&self, instance_id: Id) -> RadialRing {
        let project = self.project;
        let inst = project.instance(instance_id);
        let section_id = inst.map(|i| i.section).unwrap_or(0);
        let sec = project.section(section_id);
        let sec_name = sec.map_or_else(|| "Section".to_string(), |s| s.name.clone());
        let subtitle = inst.map(|i| {
            let bar = project.bar_map().bar_at_step(u64::from(i.start_step)).bar + 1;
            format!("Instance @ Bar {bar}")
        });

        let mut petals = Vec::new();
        if sec.is_some() {
            petals.push(RadialPetal::sculpt(
                Some('1'),
                "Section Tempo",
                ParamRef::Section {
                    section: section_id,
                    slot: ConductorSlotParam::Tempo,
                },
                Some("Section Tempo".into()),
                false,
            ));
            petals.push(RadialPetal::sculpt(
                Some('2'),
                "Section Feel",
                ParamRef::Section {
                    section: section_id,
                    slot: ConductorSlotParam::Feel,
                },
                Some("Section Feel".into()),
                false,
            ));
        }

        let song_conductor = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Song Tempo",
                ParamRef::Song {
                    slot: ConductorSlotParam::Tempo,
                },
                Some("Song Tempo".into()),
                false,
            ),
            RadialPetal::sculpt(
                Some('2'),
                "Song Feel",
                ParamRef::Song {
                    slot: ConductorSlotParam::Feel,
                },
                Some("Song Feel".into()),
                false,
            ),
        ];

        petals.extend([
            RadialPetal::action(
                'w',
                "Conductor Orbit",
                RadialCommand::OpenSectionDetail { instance_id },
                Some("STAGE".into()),
                false,
            ),
            RadialPetal::subring('s', "Song Conductor", "SONG · CONDUCTOR", song_conductor),
            RadialPetal::action(
                'e',
                "Edit Section",
                RadialCommand::EditSection { section_id },
                None,
                false,
            ),
            RadialPetal::action(
                'd',
                "Append Pass",
                RadialCommand::AppendSectionPass { section_id },
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Delete Section",
                RadialCommand::Object(ObjectVerb::Delete.on(EntityRef::Section(section_id))),
                None,
                true,
            ),
        ]);

        RadialRing::new(format!("SECTION · {sec_name}"), subtitle, petals)
    }

    pub(super) fn new_material(&self, tile: Option<TileId>) -> RadialRing {
        let petals = vec![
            RadialPetal::action(
                'q',
                "New Notes",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Notes,
                },
                Some("PIANO ROLL".into()),
                false,
            ),
            RadialPetal::action(
                'w',
                "New Rhythm",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Rhythm,
                },
                Some("STEPS".into()),
                false,
            ),
            RadialPetal::action(
                'e',
                "New Values",
                RadialCommand::CreateRootMaterial {
                    tile,
                    kind: RootMaterialKind::Values,
                },
                Some("CURVE".into()),
                false,
            ),
            RadialPetal::action(
                'a',
                "Generator…",
                RadialCommand::OpenCreateChooser,
                Some("ALGEBRA".into()),
                false,
            ),
        ];
        RadialRing::new(
            "NEW MATERIAL",
            Some("Standalone root material".into()),
            petals,
        )
    }

    pub(super) fn cable(&self, rack_id: Id, zone_id: u16, cable_id: u16) -> RadialRing {
        let addr = ParamRef::Cable {
            rack: rack_id,
            zone: zone_id,
            cable: cable_id,
        };
        let detail = self
            .project
            .rack(rack_id)
            .and_then(Rack::voice_patch)
            .and_then(|p| p.zone(zone_id))
            .map(|z| cable_summary(z, cable_id))
            .unwrap_or_else(|| format!("Cable #{cable_id}"));

        let petals = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Cable Amount",
                addr,
                Some("Cable Amount".into()),
                false,
            ),
            RadialPetal::action(
                't',
                "MIDI Learn",
                ParamCommand::MidiLearn.on(addr),
                Some("CC".into()),
                false,
            ),
            RadialPetal::action(
                'x',
                "Cut Cable",
                RadialCommand::Object(ObjectVerb::Delete.on(EntityRef::Cable {
                    rack: rack_id,
                    zone: zone_id,
                    cable: cable_id,
                })),
                None,
                true,
            ),
        ];

        RadialRing::new("PATCH CABLE", Some(detail), petals)
    }

    pub(super) fn zone(&self, rack_id: Id, zone_id: u16) -> RadialRing {
        let rack = self.project.rack(rack_id);
        let patch = rack.and_then(|r| r.voice_patch());
        let zone = patch.and_then(|p| p.zone(zone_id));
        let rack_name = rack.map_or_else(|| "Rack".to_string(), |r| r.name.clone());
        let zone_name = zone.map_or_else(|| format!("Zone #{zone_id}"), |z| z.name.clone());
        let can_delete = patch.is_some_and(|p| p.zones.len() > 1);

        let zone_muted = zone.is_some_and(|z| z.muted);
        let zone_solo = zone.is_some_and(|z| z.solo);
        let mut sample_actions = vec![
            RadialPetal::action(
                'r',
                "Rename Zone",
                RadialCommand::Object(ObjectVerb::Rename.on(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                })),
                None,
                false,
            ),
            RadialPetal::action('d', "Mod Links", RadialCommand::ShowModLinks, None, false),
            RadialPetal::action(
                'g',
                "Route Output",
                RadialCommand::RouteRack { rack_id },
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Delete Rack",
                RadialCommand::Object(
                    ObjectVerb::Delete.on(EntityRef::Rack(RackRef::Rack(rack_id))),
                ),
                None,
                true,
            ),
        ];
        sample_actions.splice(1..1, browse_sound_petals(rack_id));

        let mut petals = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Zone Gain",
                ParamRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                    param: ZoneParam::Gain,
                },
                Some("Gain".into()),
                false,
            ),
            RadialPetal::sculpt(
                Some('2'),
                "Zone Pan",
                ParamRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                    param: ZoneParam::Pan,
                },
                Some("Pan".into()),
                false,
            ),
            RadialPetal::action(
                'w',
                if zone_muted {
                    "Unmute Zone"
                } else {
                    "Mute Zone"
                },
                RadialCommand::Object(ObjectVerb::Switch.on(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                })),
                Some(if zone_muted { "MUTED" } else { "M" }.into()),
                false,
            ),
            RadialPetal::action(
                's',
                if zone_solo {
                    "Unsolo Zone"
                } else {
                    "Solo Zone"
                },
                RadialCommand::Object(ObjectVerb::Solo.on(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                })),
                Some(if zone_solo { "SOLO" } else { "S" }.into()),
                false,
            ),
            RadialPetal::subring(
                't',
                "Rack Tone",
                format!("TONE · {rack_name}"),
                rack_tone_petals(rack_id, zone_id),
            ),
            RadialPetal::action(
                'a',
                "Add Zone",
                RadialCommand::RackAddZone { rack_id },
                None,
                false,
            ),
            RadialPetal::subring(
                'f',
                "Patch & Routing",
                format!("RACK · {rack_name}"),
                sample_actions,
            ),
        ];
        if can_delete {
            petals.push(RadialPetal::action(
                'x',
                "Delete Zone",
                RadialCommand::Object(ObjectVerb::Delete.on(EntityRef::Zone {
                    rack: rack_id,
                    zone: zone_id,
                })),
                None,
                true,
            ));
        }

        RadialRing::new(format!("ZONE · {zone_name}"), Some(rack_name), petals)
    }

    pub(super) fn effect(&self, rack: RackRef, device_id: Id) -> RadialRing {
        let dev = self.project.device(device_id).map(|(_, d)| d);
        let dev_name = dev.map_or_else(|| format!("FX #{device_id}"), |d| d.name.clone());
        let bypassed = dev.is_some_and(|d| d.bypassed);
        let is_filter = dev.is_some_and(|d| matches!(d.kind, EffectKind::Filter(_)));
        let rack_name = self.rack_name(rack).to_string();

        let mut all_sculpt = Vec::new();
        if let Some(d) = dev {
            for (i, &param) in d.kind.tag().params().iter().enumerate() {
                let addr = ParamRef::Effect {
                    device: device_id,
                    param,
                };
                if !addr.is_automatable() {
                    continue;
                }
                all_sculpt.push(RadialPetal::sculpt(
                    dynamic_petal_tag(i),
                    param.label(),
                    addr,
                    Some(param.label().into()),
                    false,
                ));
            }
        }

        let mut petals = Vec::new();
        let inline_cap = if is_filter { 3 } else { 4 };
        if all_sculpt.len() <= inline_cap {
            petals.extend(all_sculpt);
        } else {
            let overflow: Vec<RadialPetal> = all_sculpt
                .split_off(inline_cap - 1)
                .into_iter()
                .enumerate()
                .map(|(i, mut p)| {
                    p.tag = dynamic_petal_tag(i);
                    p
                })
                .collect();
            petals.extend(all_sculpt);
            petals.push(RadialPetal::subring(
                's',
                "More Params",
                format!("SCULPT · {dev_name}"),
                overflow,
            ));
        }

        petals.push(RadialPetal::action(
            'w',
            "Toggle Bypass",
            RadialCommand::Object(ObjectVerb::Switch.on(EntityRef::Effect(device_id))),
            Some(if bypassed { "BYP" } else { "OFF" }.into()),
            false,
        ));
        if is_filter {
            petals.push(RadialPetal::action(
                'g',
                "Groove Browser",
                RadialCommand::OpenGrooveBrowser { device_id },
                Some("GROOVE".into()),
                false,
            ));
        }
        petals.push(RadialPetal::subring(
            'a',
            "Add Effect",
            format!("ADD FX · {rack_name}"),
            add_effect_petals(rack),
        ));
        let mut chain_petals = vec![
            RadialPetal::action(
                'w',
                "Move Effect Up",
                RadialCommand::MoveEffect {
                    device_id,
                    delta: -1,
                },
                None,
                false,
            ),
            RadialPetal::action(
                'd',
                "Move Effect Down",
                RadialCommand::MoveEffect {
                    device_id,
                    delta: 1,
                },
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Move to Rack…",
                RadialCommand::MoveEffectRack { device_id },
                Some("RACK".into()),
                false,
            ),
            RadialPetal::action('e', "Mod Links", RadialCommand::ShowModLinks, None, false),
        ];
        if is_filter {
            chain_petals.push(RadialPetal::action(
                'f',
                "Fork Groove Pattern",
                RadialCommand::ForkGroove { device_id },
                None,
                false,
            ));
        }
        petals.push(RadialPetal::subring(
            'c',
            "Chain & Links",
            format!("CHAIN · {dev_name}"),
            chain_petals,
        ));
        petals.push(RadialPetal::action(
            'x',
            "Delete Effect",
            RadialCommand::Object(ObjectVerb::Delete.on(EntityRef::Effect(device_id))),
            None,
            true,
        ));

        RadialRing::new(format!("EFFECT · {dev_name}"), Some(rack_name), petals)
    }

    pub(super) fn add_modulator(&self, rack: RackRef) -> RadialRing {
        RadialRing::new(
            format!("ADD MODULATOR · {}", self.rack_name(rack)),
            Some("Control-rate modulation on this Rack".into()),
            add_rack_modulator_petals(rack),
        )
    }

    pub(super) fn mod_link_petals(&self, rack: RackRef, modulator: u16) -> Vec<RadialPetal> {
        use cadence_core::mixer::{OutParam, RackModTarget};
        let Some(rack_obj) = self.project.rack_ref(rack) else {
            return Vec::new();
        };
        let already_linked = |target: RackModTarget| {
            rack_obj
                .mod_links
                .iter()
                .any(|l| l.from_mod == modulator && l.target == target)
        };
        let mut petals = Vec::new();
        let mut idx = 0usize;
        let mut push_target = |label: String, badge: String, target: RackModTarget| {
            if already_linked(target) {
                return;
            }
            let tag = dynamic_petal_tag(idx).unwrap_or('v');
            idx += 1;
            petals.push(RadialPetal::action(
                tag,
                label,
                RadialCommand::AddRackModLink {
                    rack,
                    from_mod: modulator,
                    target,
                },
                Some(badge),
                false,
            ));
        };

        for param in [OutParam::Pan, OutParam::Gain] {
            push_target(
                format!("Out · {}", param.label()),
                "OUT".into(),
                RackModTarget::Out { param },
            );
        }
        for send in &rack_obj.out.sends {
            let dst = self.rack_name(RackRef::Rack(send.target));
            push_target(
                format!("Send → {dst}"),
                "SEND".into(),
                RackModTarget::Send {
                    target: send.target,
                },
            );
        }
        for dev in &rack_obj.chain {
            let hero = crate::view::effect::curated_effect_hero_params(&dev.kind);
            for &param in hero {
                push_target(
                    format!("{} · {}", dev.name, param.label()),
                    dev.kind.short_tag().into(),
                    RackModTarget::Effect {
                        device: dev.id,
                        param,
                    },
                );
            }
        }
        petals
    }

    pub(super) fn add_mod_link(&self, rack: RackRef, modulator: u16) -> RadialRing {
        let mname = self
            .project
            .rack_ref(rack)
            .and_then(|r| r.modulator(modulator))
            .map_or_else(|| format!("Mod #{modulator}"), |m| m.name.clone());
        let petals = self.mod_link_petals(rack, modulator);
        RadialRing::new(
            format!("BIND TARGET · {mname}"),
            Some(self.rack_name(rack).to_string()),
            petals,
        )
    }

    pub(super) fn modulator(&self, rack: RackRef, modulator: u16) -> RadialRing {
        let Some(rack_obj) = self.project.rack_ref(rack) else {
            return RadialRing::new("MODULATOR", None, Vec::new());
        };
        let Some(m) = rack_obj.modulator(modulator) else {
            return RadialRing::new("MODULATOR", None, Vec::new());
        };
        let rack_name = self.rack_name(rack).to_string();
        let mut petals = Vec::new();
        let sculpt_params: &[ModuleParam] = match m.kind {
            cadence_core::mixer::RackModKind::Lfo(_) => {
                &[ModuleParam::LfoRate, ModuleParam::LfoShape]
            }
            cadence_core::mixer::RackModKind::Env(_) => &[ModuleParam::Attack, ModuleParam::Decay],
        };
        for (i, &param) in sculpt_params.iter().enumerate() {
            petals.push(RadialPetal::sculpt(
                dynamic_petal_tag(i),
                param.label(),
                ParamRef::RackMod {
                    rack,
                    modulator,
                    param,
                },
                Some(param.label().into()),
                false,
            ));
        }
        let bind_petals = self.mod_link_petals(rack, modulator);
        if !bind_petals.is_empty() {
            petals.push(RadialPetal::subring(
                'e',
                "Bind Target",
                format!("BIND TARGET · {}", m.name),
                bind_petals,
            ));
        }
        petals.push(RadialPetal::action(
            'w',
            if m.bypassed { "Enable" } else { "Bypass" },
            RadialCommand::Object(ObjectVerb::Switch.on(EntityRef::RackMod { rack, modulator })),
            Some(if m.bypassed { "BYP" } else { "ON" }.into()),
            false,
        ));
        petals.push(RadialPetal::action(
            'r',
            "Rename Modulator",
            RadialCommand::Object(ObjectVerb::Rename.on(EntityRef::RackMod { rack, modulator })),
            None,
            false,
        ));
        let trig_label = m
            .trigger_lane
            .and_then(|lid| self.project.lane(lid).map(|l| l.name.clone()))
            .unwrap_or_else(|| "Any".into());
        petals.push(RadialPetal::action(
            't',
            "Trigger Lane",
            RadialCommand::CycleRackModulatorTriggerLane { rack, modulator },
            Some(trig_label),
            false,
        ));
        petals.push(RadialPetal::action(
            'x',
            "Delete Modulator",
            RadialCommand::Object(ObjectVerb::Delete.on(EntityRef::RackMod { rack, modulator })),
            None,
            true,
        ));
        RadialRing::new(
            format!("{} · {}", m.kind.label(), m.name),
            Some(rack_name),
            petals,
        )
    }

    pub(super) fn rack(&self, rack: RackRef) -> RadialRing {
        let rack_name = self.rack_name(rack).to_string();
        let muted = self.flags.rack_muted(rack);
        let solo = self.flags.rack_solo(rack);
        let is_master = rack == RackRef::Master;
        let can_send = matches!(
            rack,
            RackRef::Rack(id)
                if self.project.rack(id).is_some_and(|r| r.role().can_send())
        );

        let mut petals = vec![
            RadialPetal::sculpt(
                Some('1'),
                "Fader",
                ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                },
                Some("Fader".into()),
                false,
            ),
            RadialPetal::sculpt(
                Some('2'),
                "Pan",
                ParamRef::Out {
                    rack,
                    param: OutParam::Pan,
                },
                Some("Pan".into()),
                false,
            ),
        ];

        let mut send_petals = Vec::new();
        if let RackRef::Rack(id) = rack {
            if let Some(r) = self.project.rack(id) {
                for (i, send) in r.out.sends.iter().enumerate() {
                    let dst_name = self.rack_name(RackRef::Rack(send.target));
                    send_petals.push(RadialPetal::sculpt(
                        dynamic_petal_tag(i),
                        format!("Send → {dst_name}"),
                        ParamRef::Send {
                            rack,
                            target: send.target,
                        },
                        Some(format!("Send → {dst_name}")),
                        false,
                    ));
                }
            }
        }
        if !send_petals.is_empty() {
            petals.push(RadialPetal::subring(
                'e',
                "Send Levels",
                format!("SENDS · {rack_name}"),
                send_petals,
            ));
        }

        petals.push(RadialPetal::action(
            'w',
            "Toggle Mute",
            RadialCommand::Object(ObjectVerb::Switch.on(EntityRef::Rack(rack))),
            Some(if muted { "MUTED" } else { "OFF" }.into()),
            false,
        ));
        if !is_master {
            petals.push(RadialPetal::action(
                's',
                "Toggle Solo",
                RadialCommand::Object(ObjectVerb::Solo.on(EntityRef::Rack(rack))),
                Some(if solo { "SOLO" } else { "OFF" }.into()),
                false,
            ));
        }
        petals.push(RadialPetal::subring(
            'f',
            "Add Chain FX",
            format!("ADD FX · {rack_name}"),
            add_effect_petals(rack),
        ));

        let mut bus_petals = Vec::new();
        if can_send {
            bus_petals.push(RadialPetal::action(
                'w',
                "Add Send",
                RadialCommand::CreateSend { rack },
                None,
                false,
            ));
        }
        if let RackRef::Rack(id) = rack {
            bus_petals.push(RadialPetal::action(
                'r',
                "Route Output",
                RadialCommand::RouteRack { rack_id: id },
                None,
                false,
            ));
        }
        bus_petals.push(RadialPetal::action(
            'a',
            "Add Bus / Return",
            RadialCommand::AddBusRack,
            None,
            false,
        ));
        bus_petals.push(RadialPetal::action(
            'd',
            "Add Sidechain Duck",
            RadialCommand::AddDuck { target: rack },
            None,
            false,
        ));
        bus_petals.push(RadialPetal::action(
            'e',
            "Open Sound Rack",
            RadialCommand::OpenRack { rack },
            Some("RACK".into()),
            false,
        ));
        bus_petals.push(RadialPetal::action(
            'g',
            "Mod Links",
            RadialCommand::ShowModLinks,
            None,
            false,
        ));
        bus_petals.push(RadialPetal::action(
            'c',
            "Clear Clips",
            RadialCommand::ClearRackMeters { rack },
            None,
            false,
        ));
        bus_petals.push(RadialPetal::subring(
            't',
            "Add Modulator",
            format!("ADD MOD · {rack_name}"),
            add_rack_modulator_petals(rack),
        ));
        petals.push(RadialPetal::subring(
            'r',
            "Routing & Sends",
            format!("ROUTING · {rack_name}"),
            bus_petals,
        ));

        if let RackRef::Rack(id) = rack {
            petals.push(RadialPetal::action(
                'x',
                "Delete Rack",
                RadialCommand::Object(ObjectVerb::Delete.on(EntityRef::Rack(RackRef::Rack(id)))),
                None,
                true,
            ));
        }

        let role = match rack {
            RackRef::Master => "Master Rack",
            RackRef::Rack(id) => match self.project.rack(id).map(|r| r.role()) {
                Some(RackRole::Voice) => "Voice Rack",
                Some(RackRole::Bus) => "Group Bus",
                Some(RackRole::Return) => "Return Bus",
                Some(RackRole::Master) => "Master Rack",
                None => "Rack",
            },
        };

        RadialRing::new(format!("MIXER · {rack_name}"), Some(role.into()), petals)
    }

    pub(super) fn branch_petals(&self, tile: Option<TileId>, node_id: Id) -> Vec<RadialPetal> {
        use BranchPatternPreset::*;
        let Ok(kind) = self.project.node_type(node_id) else {
            return Vec::new();
        };
        let notes = kind == NodeType::Notes;
        [
            ('1', "Variation (Δ)", Variation, "EDIT"),
            ('2', "Octave Up", TransposeUpOctave, "+1 OCT"),
            ('3', "Octave Down", TransposeDownOctave, "-1 OCT"),
            ('4', "Arp ×2", Arp, "ARP"),
            (
                if notes { '5' } else { '2' },
                "Shift +2 Steps",
                Shift,
                "ROT",
            ),
            ('w', "Swing 18%", Swing, "GROOVE"),
            (if notes { 'e' } else { '5' }, "Chance 75%", Chance, "PROB"),
            (if notes { 'r' } else { 'w' }, "Reverse", Reverse, "FLIP"),
        ]
        .into_iter()
        .filter(|(_, _, preset, _)| preset.branch(node_id, kind).is_some())
        .map(|(tag, label, preset, badge)| {
            RadialPetal::action(
                tag,
                label,
                StageCommand::Branch { tile, preset }.on(node_id),
                Some(badge.to_owned()),
                false,
            )
        })
        .collect()
    }

    pub(super) fn branch(&self, tile: Option<TileId>, node_id: Id) -> RadialRing {
        let name = self.project.node_name(node_id);
        RadialRing::new(
            format!("+ BRANCH FROM {name}"),
            Some("Non-destructive child · parent stays linked".into()),
            self.branch_petals(tile, node_id),
        )
    }
}
