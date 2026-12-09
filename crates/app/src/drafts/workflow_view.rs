//! Choice list builders, default naming, view projection, and shortcut tests for `WorkflowDraft`.
use super::form::{
    is_name, is_picker, parse_section_feel, parse_section_key, parse_section_tempo,
    parse_section_time_signature, unique_name, DraftCandidate, DraftField, DraftFieldView,
    DraftView,
};
use super::plan::WorkflowKind;
use super::workflow::{
    BounceActionChoice, BounceScopeKind, BounceTargetKind, Candidate, Choice, KitSourceChoice,
    ModTargetNode, RecordActionChoice, RefChoice, SamplerSourceChoice, WorkflowDraft,
};
use cadence_core::macros::{MacroControl, MAX_PROJECT_MACROS};
use cadence_core::material::{NodeType, PhaseMode, Project, ValueUnit};
use cadence_core::mixer::{ChannelKind, ChannelParam, ChannelRef, MAX_INSERTS};
use cadence_core::music::{note_name, scale_label};
use cadence_core::params::{ConductorSlotParam, ParamAddress, VoiceSlotParam};
use cadence_core::rack::{RackParam, RackTemplate, ZoneParam};

fn candidate_query_rank(candidate: &Candidate, query: &str) -> u8 {
    let label = candidate.view.label.trim().to_lowercase();
    let preset_id = match &candidate.choice {
        Choice::Preset(Some(id))
        | Choice::SamplerSource(SamplerSourceChoice::Preset(id))
        | Choice::KitSource(KitSourceChoice::Preset(id)) => Some(id.to_lowercase()),
        _ => None,
    };
    if label == query || preset_id.as_deref() == Some(query) {
        return 0;
    }
    if label.starts_with(query) || preset_id.as_deref().is_some_and(|id| id.starts_with(query)) {
        return 1;
    }
    2
}

fn channel_display_name(project: &Project, ch: ChannelRef) -> String {
    match ch {
        ChannelRef::Master => "Master".into(),
        ChannelRef::Channel(id) => project
            .channel(id)
            .map_or_else(|| format!("Missing #{id}"), |c| c.name.clone()),
    }
}

fn push_all_channels(project: &Project, out: &mut Vec<Candidate>) {
    for c in &project.mixer.channels {
        out.push(Candidate {
            view: DraftCandidate {
                id: Some(c.id),
                key: None,
                label: c.name.clone(),
                detail: format!(
                    "{} · {}/{MAX_INSERTS} inserts · #{}",
                    c.kind.label(),
                    c.inserts.len(),
                    c.id
                ),
            },
            choice: Choice::ChannelRef(ChannelRef::Channel(c.id)),
        });
    }
    out.push(Candidate {
        view: DraftCandidate {
            id: None,
            key: None,
            label: "Master".into(),
            detail: format!(
                "Master bus · {}/{MAX_INSERTS} inserts",
                project.mixer.master.inserts.len()
            ),
        },
        choice: Choice::ChannelRef(ChannelRef::Master),
    });
}

fn push_typed_nodes(
    project: &Project,
    want: NodeType,
    type_tag: &str,
    mut emit: impl FnMut(u64, String, String),
) {
    let counts = project.pointer_counts();
    let mut named_or_shared = Vec::new();
    let mut inline_nodes = Vec::new();
    for n in &project.nodes {
        if project.node_type(n.id).ok() != Some(want) {
            continue;
        }
        let ptrs = counts.get(&n.id).copied().unwrap_or(0);
        let is_visible = n.is_named() || ptrs >= 2;
        let label = n.display_name();
        let period = project.node_period(n.id).unwrap_or(0);
        let detail = if is_visible {
            format!("{type_tag} · {period} steps · #{}", n.id)
        } else {
            format!("{type_tag} · {period} steps · inline · #{}", n.id)
        };
        if is_visible {
            named_or_shared.push((n.id, label, detail));
        } else {
            inline_nodes.push((n.id, label, detail));
        }
    }
    for (id, label, detail) in named_or_shared.into_iter().chain(inline_nodes) {
        emit(id, label, detail);
    }
}

impl WorkflowDraft {
    pub(super) fn choices(&self, project: &Project, field: DraftField) -> Vec<Candidate> {
        let mut out = Vec::new();
        let mut existing = |id, label: String, detail: String| {
            out.push(Candidate {
                view: DraftCandidate {
                    id: Some(id),
                    key: None,
                    label,
                    detail,
                },
                choice: Choice::Reference(RefChoice::Existing(id)),
            })
        };
        match field {
            DraftField::Node => {
                push_typed_nodes(project, NodeType::Notes, "Notes", |id, label, detail| {
                    existing(id, label, detail);
                });
            }
            DraftField::Instrument => {
                for i in &project.instruments {
                    existing(
                        i.id,
                        i.name.clone(),
                        format!(
                            "Rack ({}z) → {} · #{}",
                            i.rack.zones.len(),
                            project
                                .channel(i.channel)
                                .map_or("Missing channel", |c| c.name.as_str()),
                            i.id
                        ),
                    );
                }
            }
            DraftField::Channel => {
                for c in &project.mixer.channels {
                    if c.kind == ChannelKind::Audio {
                        existing(
                            c.id,
                            c.name.clone(),
                            format!(
                                "Audio channel · {} instrument(s) · #{}",
                                project
                                    .instruments
                                    .iter()
                                    .filter(|i| i.channel == c.id)
                                    .count(),
                                c.id
                            ),
                        );
                    }
                }
            }
            DraftField::Lane => {
                for l in &project.lanes {
                    let inst_name = project
                        .instrument(l.instrument)
                        .map_or("Missing", |i| i.name.as_str());
                    existing(
                        l.id,
                        l.name.clone(),
                        format!(
                            "{inst_name} · {} placements · {} launch · #{}",
                            l.placements.len(),
                            l.launch.len(),
                            l.id
                        ),
                    );
                }
            }
            DraftField::SectionHarmony => {
                let song_harmony = project.harmony.and_then(|id| project.node(id)).map_or_else(
                    || "Inherit song harmony (none set)".into(),
                    |n| format!("Inherit song harmony ({})", n.display_name()),
                );
                out.push(Candidate {
                    view: DraftCandidate {
                        id: None,
                        key: Some('n'),
                        label: "None (Song)".into(),
                        detail: song_harmony,
                    },
                    choice: Choice::OptionalId(None),
                });
                push_typed_nodes(
                    project,
                    NodeType::Values(ValueUnit::Degrees),
                    "Degrees",
                    |id, label, detail| {
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: Some(id),
                                key: None,
                                label,
                                detail,
                            },
                            choice: Choice::OptionalId(Some(id)),
                        });
                    },
                );
            }
            DraftField::InstrumentKind => {
                for (key, label, tmpl, detail) in [
                    (
                        's',
                        "Synth",
                        RackTemplate::Synth,
                        "Init Synth Rack (VCO → Filter → VCA → Out) or Rack presets",
                    ),
                    (
                        'm',
                        "Sampler",
                        RackTemplate::Sampler,
                        "Blank Sampler Rack, Sample Browser, or Rack presets",
                    ),
                    (
                        'd',
                        "Kit / Multi-Zone",
                        RackTemplate::Kit,
                        "Blank sample or synth multi-zone Kit Rack, folder import, or Kit presets",
                    ),
                    (
                        'u',
                        "Modular",
                        RackTemplate::Modular,
                        "Blank Eurorack Modular canvas (Out module ready to patch)",
                    ),
                ] {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: label.into(),
                            detail: detail.into(),
                        },
                        choice: Choice::Template(tmpl),
                    });
                }
            }
            DraftField::Preset => {
                if let Some(sound) = self.sound() {
                    let default_label = sound.rack_template.default_preset_name();
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: None,
                            label: default_label.into(),
                            detail: format!(
                                "init · neutral {} Rack template · A auditions",
                                sound.rack_template.label()
                            ),
                        },
                        choice: Choice::Preset(None),
                    });
                    for preset in &sound.rack_presets {
                        let cat = preset.category.as_deref().unwrap_or("Rack");
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: None,
                                key: None,
                                label: preset.name.clone(),
                                detail: format!("{} · {cat} preset · A auditions", preset.id),
                            },
                            choice: Choice::Preset(Some(preset.id.clone())),
                        });
                    }
                }
            }
            DraftField::Sample => {
                if let Some(sound) = self.sound() {
                    if let Some((path, label)) = &sound.sample {
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: None,
                                key: None,
                                label: label.clone(),
                                detail: format!("Selected sample · {path}"),
                            },
                            choice: Choice::SamplerSource(SamplerSourceChoice::SelectedSample),
                        });
                    }
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some('s'),
                            label: "Blank Sampler".into(),
                            detail:
                                "Empty neutral Sampler Rack · assign a sample later with B (Sample Browser)"
                                    .into(),
                        },
                        choice: Choice::SamplerSource(SamplerSourceChoice::Blank),
                    });
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some('b'),
                            label: if sound.sample.is_some() {
                                "Browse / replace sample file…".into()
                            } else {
                                "Browse sample files…".into()
                            },
                            detail: "Open Sample Browser to audition & choose an audio file".into(),
                        },
                        choice: Choice::SamplerSource(SamplerSourceChoice::Browse),
                    });
                    for preset in &sound.rack_presets {
                        let cat = preset.category.as_deref().unwrap_or("Rack");
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: None,
                                key: None,
                                label: preset.name.clone(),
                                detail: format!("{} · {cat} preset", preset.id),
                            },
                            choice: Choice::SamplerSource(SamplerSourceChoice::Preset(
                                preset.id.clone(),
                            )),
                        });
                    }
                }
            }
            DraftField::KitSource => {
                if let Some(sound) = self.sound() {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some('b'),
                            label: "Blank Kit".into(),
                            detail:
                                "Empty sample-based multi-zone Kit Rack · add zones via C or Cmd/Ctrl+B"
                                    .into(),
                        },
                        choice: Choice::KitSource(KitSourceChoice::Blank),
                    });
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some('s'),
                            label: "Blank Synth Kit".into(),
                            detail:
                                "Pure-synthesis starter drum zones (BD, SD, CH, OH with hat choke group)"
                                    .into(),
                        },
                        choice: Choice::KitSource(KitSourceChoice::BlankSynth),
                    });
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some('f'),
                            label: "Sample folder…".into(),
                            detail:
                                "Import a folder of audio files with RIFF inst/smpl & key splits"
                                    .into(),
                        },
                        choice: Choice::KitSource(KitSourceChoice::Folder),
                    });
                    for kit in sound.rack_presets.iter().filter(|p| p.is_kit) {
                        let cat = kit.category.as_deref().unwrap_or("Rack");
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: None,
                                key: None,
                                label: kit.name.clone(),
                                detail: format!("{} · {cat} preset", kit.id),
                            },
                            choice: Choice::KitSource(KitSourceChoice::Preset(kit.id.clone())),
                        });
                    }
                }
            }
            DraftField::Phase => {
                for (key, label, mode, detail) in [
                    (
                        's',
                        "Song",
                        PhaseMode::Song,
                        "Follow song time; keep source cycles across placements",
                    ),
                    (
                        'r',
                        "Restart",
                        PhaseMode::Restart,
                        "Start this occurrence's source clock at its beginning",
                    ),
                ] {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: label.into(),
                            detail: detail.into(),
                        },
                        choice: Choice::Phase(mode),
                    });
                }
            }
            DraftField::ChannelKind => {
                for (key, label, kind, detail) in [
                    (
                        'u',
                        "Audio",
                        ChannelKind::Audio,
                        "Instrument destination channel with sends & inserts",
                    ),
                    (
                        'g',
                        "Group",
                        ChannelKind::Group,
                        "Submix bus (supports Audio → Group and Group → Group DAG)",
                    ),
                    (
                        'r',
                        "Return",
                        ChannelKind::Return,
                        "Parallel FX return bus fed by channel sends → Master",
                    ),
                ] {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: label.into(),
                            detail: detail.into(),
                        },
                        choice: Choice::ChannelKind(kind),
                    });
                }
            }
            DraftField::ChannelOutput => {
                out.push(Candidate {
                    view: DraftCandidate {
                        id: None,
                        key: None,
                        label: "Master".into(),
                        detail: "Route directly to Master bus".into(),
                    },
                    choice: Choice::ChannelRef(ChannelRef::Master),
                });
                for c in &project.mixer.channels {
                    if c.kind == ChannelKind::Group {
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: Some(c.id),
                                key: None,
                                label: c.name.clone(),
                                detail: format!(
                                    "Group bus → {} · #{}",
                                    channel_display_name(project, c.output),
                                    c.id
                                ),
                            },
                            choice: Choice::ChannelRef(ChannelRef::Channel(c.id)),
                        });
                    }
                }
            }
            DraftField::EffectKind => {
                for (key, label, id, detail) in [
                    (
                        'e',
                        "EQ",
                        "eq",
                        "Parametric 3-band EQ + HPF + sweepable mid Q",
                    ),
                    (
                        'f',
                        "Filter",
                        "filter",
                        "Node-Controlled Filter (SVF / Acid 303 + rhythmic env)",
                    ),
                    (
                        'c',
                        "Compressor",
                        "comp",
                        "Feed-forward bus compressor with live GR metering",
                    ),
                    (
                        'l',
                        "Limiter",
                        "limiter",
                        "Brickwall lookahead studio peak limiter",
                    ),
                    (
                        'd',
                        "Drive",
                        "drive",
                        "Analog saturation / overdrive + tone LPF",
                    ),
                    ('t', "Delay", "delay", "Tempo-synced stereo ping-pong delay"),
                    ('h', "Chorus", "chorus", "Stereo modulated BBD-style chorus"),
                    ('r', "Reverb", "reverb", "Coprime FDN stereo studio reverb"),
                ] {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: label.into(),
                            detail: detail.into(),
                        },
                        choice: Choice::EffectKind(id),
                    });
                }
            }
            DraftField::EffectChannel | DraftField::DuckTarget => {
                push_all_channels(project, &mut out);
            }
            DraftField::SendSource => {
                for c in &project.mixer.channels {
                    if c.kind != ChannelKind::Return {
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: Some(c.id),
                                key: None,
                                label: c.name.clone(),
                                detail: format!(
                                    "{} · {} sends · #{}",
                                    c.kind.label(),
                                    c.sends.len(),
                                    c.id
                                ),
                            },
                            choice: Choice::ExistingId(c.id),
                        });
                    }
                }
            }
            DraftField::SendTarget => {
                for c in &project.mixer.channels {
                    if c.kind == ChannelKind::Return {
                        let current_send = self
                            .mixer()
                            .and_then(|m| m.send_source)
                            .and_then(|src| project.channel(src))
                            .and_then(|ch| ch.sends.iter().find(|s| s.target == c.id))
                            .map(|s| format!(" · current {:.0}%", s.amount * 100.0))
                            .unwrap_or_default();
                        existing(
                            c.id,
                            c.name.clone(),
                            format!(
                                "Return bus · {} inserts{current_send} · #{}",
                                c.inserts.len(),
                                c.id
                            ),
                        );
                    }
                }
            }
            DraftField::DuckSource => {
                for l in &project.lanes {
                    let inst_name = project
                        .instrument(l.instrument)
                        .map_or("Missing", |i| i.name.as_str());
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(l.id),
                            key: None,
                            label: l.name.clone(),
                            detail: format!("Lane → {inst_name} · #{}", l.id),
                        },
                        choice: Choice::ExistingId(l.id),
                    });
                }
            }
            DraftField::ModNode => {
                push_typed_nodes(
                    project,
                    NodeType::Values(ValueUnit::Normalized),
                    "Values",
                    |id, label, detail| {
                        existing(id, label, detail);
                    },
                );
            }
            DraftField::ModTarget => {
                for inst in &project.instruments {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(inst.id),
                            key: None,
                            label: inst.name.clone(),
                            detail: format!("Rack ({}z) · #{}", inst.rack.zones.len(), inst.id),
                        },
                        choice: Choice::ModTargetNode(ModTargetNode::Instrument(inst.id)),
                    });
                }
                for ch in &project.mixer.channels {
                    for dev in &ch.inserts {
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: Some(dev.id),
                                key: None,
                                label: format!("{} · {}", ch.name, dev.name),
                                detail: format!(
                                    "Insert FX ({}) · #{}",
                                    dev.kind.short_tag(),
                                    dev.id
                                ),
                            },
                            choice: Choice::ModTargetNode(ModTargetNode::Effect(dev.id)),
                        });
                    }
                }
                for dev in &project.mixer.master.inserts {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(dev.id),
                            key: None,
                            label: format!("Master · {}", dev.name),
                            detail: format!("Master FX ({}) · #{}", dev.kind.short_tag(), dev.id),
                        },
                        choice: Choice::ModTargetNode(ModTargetNode::Effect(dev.id)),
                    });
                }
                for ch in &project.mixer.channels {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(ch.id),
                            key: None,
                            label: ch.name.clone(),
                            detail: format!("{} channel · #{}", ch.kind.label(), ch.id),
                        },
                        choice: Choice::ModTargetNode(ModTargetNode::Channel(ChannelRef::Channel(
                            ch.id,
                        ))),
                    });
                }
                out.push(Candidate {
                    view: DraftCandidate {
                        id: None,
                        key: None,
                        label: "Master".into(),
                        detail: "Master output bus".into(),
                    },
                    choice: Choice::ModTargetNode(ModTargetNode::Channel(ChannelRef::Master)),
                });
                for idx in 0..MAX_PROJECT_MACROS {
                    let index = idx as u8;
                    let (label, detail) = match project.macro_control(index) {
                        Some(mac) => (
                            format!("M{} · {}", idx + 1, mac.name),
                            format!("Project Macro · {} bindings", mac.bindings.len()),
                        ),
                        None => (
                            format!("M{} · {}", idx + 1, MacroControl::default_name(index)),
                            "Project Macro · unassigned (auto-creates slot)".into(),
                        ),
                    };
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: None,
                            label,
                            detail,
                        },
                        choice: Choice::ModTargetNode(ModTargetNode::Macro(index)),
                    });
                }
                // Score targets: transform Nodes, Lanes, Song conductor, and Sections!
                for node in &project.nodes {
                    let params = node.body.supported_params();
                    if params.is_empty() {
                        continue;
                    }
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(node.id),
                            key: None,
                            label: node.display_name(),
                            detail: format!(
                                "Score node ({}) · {} param(s) · #{}",
                                node.body.label(),
                                params.len(),
                                node.id
                            ),
                        },
                        choice: Choice::ModTargetNode(ModTargetNode::Node(node.id)),
                    });
                }
                for lane in &project.lanes {
                    let inst_name = project
                        .instrument(lane.instrument)
                        .map_or("Missing", |i| i.name.as_str());
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(lane.id),
                            key: None,
                            label: lane.name.clone(),
                            detail: format!(
                                "Score lane ({inst_name}) · Transpose/Dynamics/Feel · #{}",
                                lane.id
                            ),
                        },
                        choice: Choice::ModTargetNode(ModTargetNode::Lane(lane.id)),
                    });
                }
                out.push(Candidate {
                    view: DraftCandidate {
                        id: None,
                        key: None,
                        label: "Song".into(),
                        detail: "Score conductor · Tempo / Feel".into(),
                    },
                    choice: Choice::ModTargetNode(ModTargetNode::Song),
                });
                for sec in &project.sections {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(sec.id),
                            key: None,
                            label: sec.name.clone(),
                            detail: format!("Score section · Tempo / Feel · #{}", sec.id),
                        },
                        choice: Choice::ModTargetNode(ModTargetNode::Section(sec.id)),
                    });
                }
                for lane in &project.lanes {
                    for pl in &lane.placements {
                        let nname = project
                            .node(pl.node)
                            .map_or_else(|| format!("Node #{}", pl.node), |n| n.display_name());
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: Some(pl.id),
                                key: None,
                                label: format!("{} · {} #{}", lane.name, nname, pl.id),
                                detail: "Placement voice · Transpose / Dynamics / Feel".into(),
                            },
                            choice: Choice::ModTargetNode(ModTargetNode::Placement(pl.id)),
                        });
                    }
                }
                for item in project.sheet_items() {
                    if let Some(pl) = item.as_play() {
                        let lname = project
                            .lane(item.lane())
                            .map_or("Lane", |l| l.name.as_str());
                        let nname = project
                            .node(pl.node)
                            .map_or_else(|| format!("Node #{}", pl.node), |n| n.display_name());
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: Some(pl.id),
                                key: None,
                                label: format!("{lname} · {nname} #{}", pl.id),
                                detail: "Placement voice · Transpose / Dynamics / Feel".into(),
                            },
                            choice: Choice::ModTargetNode(ModTargetNode::Placement(pl.id)),
                        });
                    }
                }
            }
            DraftField::ModParam => {
                if let Some(node) = self.modulation().and_then(|m| m.target_node) {
                    match node {
                        ModTargetNode::Instrument(inst_id) => {
                            if let Some(inst) = project.instrument(inst_id) {
                                let rack = &inst.rack;
                                let multi_zone = rack.zones.len() > 1;
                                for p in RackParam::ALL {
                                    out.push(Candidate {
                                        view: DraftCandidate {
                                            id: None,
                                            key: None,
                                            label: format!("Rack · {}", p.label()),
                                            detail: format!("{} · {}", p.module(), p.name()),
                                        },
                                        choice: Choice::ModTarget(ParamAddress::Rack {
                                            instrument: inst_id,
                                            param: p,
                                        }),
                                    });
                                }
                                for zone in &rack.zones {
                                    for zp in ZoneParam::ALL
                                        .iter()
                                        .copied()
                                        .filter(|p| p.is_automatable())
                                    {
                                        let label = if multi_zone {
                                            format!("z{} {} · {}", zone.id, zone.name, zp.label())
                                        } else {
                                            format!("Zone · {}", zp.label())
                                        };
                                        out.push(Candidate {
                                            view: DraftCandidate {
                                                id: None,
                                                key: None,
                                                label,
                                                detail: format!("z{} · {}", zone.id, zp.name()),
                                            },
                                            choice: Choice::ModTarget(ParamAddress::Zone {
                                                instrument: inst_id,
                                                zone: zone.id,
                                                param: zp,
                                            }),
                                        });
                                    }
                                    for m in &zone.modules {
                                        for &mp in m.kind.tag().params() {
                                            if !mp.is_automatable() {
                                                continue;
                                            }
                                            let label = if multi_zone {
                                                format!("{}.{} · {}", zone.name, m.name, mp.label())
                                            } else {
                                                format!("{} · {}", m.name, mp.label())
                                            };
                                            out.push(Candidate {
                                                view: DraftCandidate {
                                                    id: None,
                                                    key: None,
                                                    label,
                                                    detail: format!(
                                                        "{} · {}",
                                                        m.kind.tag().short_badge(),
                                                        mp.name()
                                                    ),
                                                },
                                                choice: Choice::ModTarget(ParamAddress::Module {
                                                    instrument: inst_id,
                                                    zone: zone.id,
                                                    module: m.id,
                                                    param: mp,
                                                }),
                                            });
                                        }
                                    }
                                    for c in &zone.cables {
                                        let from = zone.module(c.from_module).map_or_else(
                                            || format!("m{}", c.from_module),
                                            |m| m.name.clone(),
                                        );
                                        let to = zone.module(c.to_module).map_or_else(
                                            || format!("m{}", c.to_module),
                                            |m| m.name.clone(),
                                        );
                                        out.push(Candidate {
                                            view: DraftCandidate {
                                                id: None,
                                                key: None,
                                                label: format!(
                                                    "Cable c{} · {from} → {to}.{}",
                                                    c.id,
                                                    c.to_port.slug()
                                                ),
                                                detail: format!("z{} attenuverter", zone.id),
                                            },
                                            choice: Choice::ModTarget(ParamAddress::Cable {
                                                instrument: inst_id,
                                                zone: zone.id,
                                                cable: c.id,
                                            }),
                                        });
                                    }
                                }
                            }
                        }
                        ModTargetNode::Effect(dev_id) => {
                            if let Some((_, dev)) = project.device(dev_id) {
                                for &ep in dev.params() {
                                    out.push(Candidate {
                                        view: DraftCandidate {
                                            id: None,
                                            key: None,
                                            label: ep.label().into(),
                                            detail: format!("{} · {}", dev.name, ep.name()),
                                        },
                                        choice: Choice::ModTarget(ParamAddress::Effect {
                                            device: dev_id,
                                            param: ep,
                                        }),
                                    });
                                }
                            }
                        }
                        ModTargetNode::Channel(ch) => {
                            out.push(Candidate {
                                view: DraftCandidate {
                                    id: None,
                                    key: None,
                                    label: "Gain".into(),
                                    detail: format!(
                                        "{} channel gain scale (multiplies fader & duck)",
                                        channel_display_name(project, ch)
                                    ),
                                },
                                choice: Choice::ModTarget(ParamAddress::Channel {
                                    channel: ch,
                                    param: ChannelParam::Gain,
                                }),
                            });
                            out.push(Candidate {
                                view: DraftCandidate {
                                    id: None,
                                    key: None,
                                    label: "Pan".into(),
                                    detail: format!(
                                        "{} stereo balance",
                                        channel_display_name(project, ch)
                                    ),
                                },
                                choice: Choice::ModTarget(ParamAddress::Channel {
                                    channel: ch,
                                    param: ChannelParam::Pan,
                                }),
                            });
                            if let ChannelRef::Channel(cid) = ch {
                                if project
                                    .channel(cid)
                                    .is_some_and(|c| c.kind != ChannelKind::Return)
                                {
                                    for ret in project
                                        .mixer
                                        .channels
                                        .iter()
                                        .filter(|c| c.kind == ChannelKind::Return)
                                    {
                                        out.push(Candidate {
                                            view: DraftCandidate {
                                                id: Some(ret.id),
                                                key: None,
                                                label: format!("Send → {}", ret.name),
                                                detail: format!(
                                                    "Automate send level to Return #{}",
                                                    ret.id
                                                ),
                                            },
                                            choice: Choice::ModTarget(ParamAddress::Send {
                                                channel: ch,
                                                target: ret.id,
                                            }),
                                        });
                                    }
                                }
                            }
                        }
                        ModTargetNode::Macro(index) => {
                            out.push(Candidate {
                                view: DraftCandidate {
                                    id: None,
                                    key: None,
                                    label: format!("M{} Value", usize::from(index) + 1),
                                    detail: "Project Macro position (0..100%)".into(),
                                },
                                choice: Choice::ModTarget(ParamAddress::Macro { index }),
                            });
                        }
                        ModTargetNode::Node(node_id) => {
                            if let Some(target_node) = project.node(node_id) {
                                for &np in target_node.body.supported_params() {
                                    out.push(Candidate {
                                        view: DraftCandidate {
                                            id: None,
                                            key: None,
                                            label: np.label().into(),
                                            detail: format!(
                                                "Score parameter · {} ({})",
                                                target_node.display_name(),
                                                np.slug()
                                            ),
                                        },
                                        choice: Choice::ModTarget(ParamAddress::Node {
                                            node: node_id,
                                            param: np,
                                        }),
                                    });
                                }
                            }
                        }
                        ModTargetNode::Lane(lane_id) => {
                            let lname = project.lane(lane_id).map_or("Lane", |l| l.name.as_str());
                            for &slot in VoiceSlotParam::ALL {
                                out.push(Candidate {
                                    view: DraftCandidate {
                                        id: None,
                                        key: None,
                                        label: slot.label().into(),
                                        detail: format!(
                                            "Voice slot on '{lname}' ({})",
                                            slot.slug()
                                        ),
                                    },
                                    choice: Choice::ModTarget(ParamAddress::Lane {
                                        lane: lane_id,
                                        slot,
                                    }),
                                });
                            }
                        }
                        ModTargetNode::Placement(placement_id) => {
                            let pl_label =
                                format_mod_node(project, ModTargetNode::Placement(placement_id));
                            for &slot in VoiceSlotParam::ALL {
                                out.push(Candidate {
                                    view: DraftCandidate {
                                        id: None,
                                        key: None,
                                        label: slot.label().into(),
                                        detail: format!(
                                            "Voice slot on placement '{pl_label}' ({})",
                                            slot.slug()
                                        ),
                                    },
                                    choice: Choice::ModTarget(ParamAddress::Placement {
                                        placement: placement_id,
                                        slot,
                                    }),
                                });
                            }
                        }
                        ModTargetNode::Song => {
                            for &slot in ConductorSlotParam::ALL {
                                out.push(Candidate {
                                    view: DraftCandidate {
                                        id: None,
                                        key: None,
                                        label: slot.label().into(),
                                        detail: format!("Song conductor ({})", slot.slug()),
                                    },
                                    choice: Choice::ModTarget(ParamAddress::Song { slot }),
                                });
                            }
                        }
                        ModTargetNode::Section(sec_id) => {
                            let sname = project
                                .section(sec_id)
                                .map_or("Section", |s| s.name.as_str());
                            for &slot in ConductorSlotParam::ALL {
                                out.push(Candidate {
                                    view: DraftCandidate {
                                        id: None,
                                        key: None,
                                        label: slot.label().into(),
                                        detail: format!(
                                            "Section conductor on '{sname}' ({})",
                                            slot.slug()
                                        ),
                                    },
                                    choice: Choice::ModTarget(ParamAddress::Section {
                                        section: sec_id,
                                        slot,
                                    }),
                                });
                            }
                        }
                    }
                }
            }
            DraftField::PresetCategory => {
                for (key, cat, detail) in [
                    ('s', "Synth", "Subtractive / FM / polyphonic synth patch"),
                    ('m', "Sampler", "Single-zone sample instrument"),
                    ('d', "Drums", "Single-voice drum or percussion synth"),
                    ('t', "Kit", "Multi-zone drum kit or key-mapped instrument"),
                    ('u', "Modular", "Complex custom Eurorack patch"),
                ] {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: cat.into(),
                            detail: detail.into(),
                        },
                        choice: Choice::PresetCategory(cat),
                    });
                }
            }
            DraftField::BounceAction => {
                if let Some(capture) = self.capture() {
                    let scope_desc = self.bounce_scope_summary(project);
                    let target_desc = self.bounce_target_summary(project);
                    for (key, act, label, detail) in [
                        (
                            'b',
                            BounceActionChoice::BounceNow,
                            "Bounce now",
                            format!("{scope_desc} → {target_desc}"),
                        ),
                        (
                            's',
                            BounceActionChoice::EditScope,
                            "Change scope",
                            format!("Current: {scope_desc} (Lane / Node / Range)"),
                        ),
                        (
                            'r',
                            BounceActionChoice::EditRange,
                            "Edit bar range",
                            format!("Current range: bars {}", capture.range),
                        ),
                        (
                            't',
                            BounceActionChoice::EditTarget,
                            "Change target",
                            format!(
                                "Current: {target_desc} (New Sampler / Replace Zone / New Zone)"
                            ),
                        ),
                        (
                            'n',
                            BounceActionChoice::EditName,
                            "Edit name",
                            format!(
                                "Current: {}",
                                if self.name.trim().is_empty() {
                                    "Auto"
                                } else {
                                    self.name.trim()
                                }
                            ),
                        ),
                        (
                            'l',
                            BounceActionChoice::EditCreateLane,
                            "Arrange lane",
                            format!(
                                "Current: {}",
                                if capture.create_lane { "Yes" } else { "No" }
                            ),
                        ),
                    ] {
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: None,
                                key: Some(key),
                                label: label.into(),
                                detail,
                            },
                            choice: Choice::BounceAction(act),
                        });
                    }
                }
            }
            DraftField::BounceScope => {
                let range_str = self.capture().map_or("1..1", |c| c.range.as_str());
                for (key, kind, label, detail) in [
                    (
                        'r',
                        BounceScopeKind::Range,
                        "Bar range",
                        format!("Render arrangement bars ({range_str})"),
                    ),
                    (
                        'l',
                        BounceScopeKind::Lane,
                        "Lane",
                        "Render one isolated Lane through its instrument & FX".to_string(),
                    ),
                    (
                        'n',
                        BounceScopeKind::Node,
                        "Node",
                        "Render one Notes node through the active instrument".to_string(),
                    ),
                ] {
                    if kind == BounceScopeKind::Lane && project.lanes.is_empty() {
                        continue;
                    }
                    if kind == BounceScopeKind::Node
                        && !project
                            .nodes
                            .iter()
                            .any(|n| project.node_type(n.id).ok() == Some(NodeType::Notes))
                    {
                        continue;
                    }
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: label.into(),
                            detail,
                        },
                        choice: Choice::BounceScopeKind(kind),
                    });
                }
            }
            DraftField::BounceLane => {
                for l in &project.lanes {
                    let inst_name = project
                        .instrument(l.instrument)
                        .map_or("Missing", |i| i.name.as_str());
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(l.id),
                            key: None,
                            label: l.name.clone(),
                            detail: format!("Lane → {inst_name} · #{}", l.id),
                        },
                        choice: Choice::ExistingId(l.id),
                    });
                }
            }
            DraftField::BounceNode => {
                push_typed_nodes(project, NodeType::Notes, "Notes", |id, label, detail| {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(id),
                            key: None,
                            label,
                            detail,
                        },
                        choice: Choice::ExistingId(id),
                    });
                });
            }
            DraftField::BounceTarget => {
                for (key, kind, label, detail) in [
                    (
                        's',
                        BounceTargetKind::NewSampler,
                        "New Sampler",
                        "Create a brand-new Sampler Rack instrument + Audio channel",
                    ),
                    (
                        'z',
                        BounceTargetKind::ReplaceZone,
                        "Replace Zone",
                        "Load bounced WAV directly into an existing Rack zone",
                    ),
                    (
                        'n',
                        BounceTargetKind::NewZoneMidi,
                        "New Zone + MIDI",
                        "Append a brand-new zone at a chosen MIDI note on a Rack",
                    ),
                ] {
                    if kind != BounceTargetKind::NewSampler && project.instruments.is_empty() {
                        continue;
                    }
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: label.into(),
                            detail: detail.into(),
                        },
                        choice: Choice::BounceTargetKind(kind),
                    });
                }
            }
            DraftField::BounceZoneInstrument => {
                for inst in &project.instruments {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: Some(inst.id),
                            key: None,
                            label: inst.name.clone(),
                            detail: format!("Rack ({}z) · #{}", inst.rack.zones.len(), inst.id),
                        },
                        choice: Choice::ExistingId(inst.id),
                    });
                }
            }
            DraftField::BounceZone => {
                if let Some(inst) = self
                    .capture()
                    .and_then(|c| c.zone_instrument)
                    .and_then(|id| project.instrument(id))
                {
                    for (idx, z) in inst.rack.zones.iter().enumerate() {
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: None,
                                key: None,
                                label: format!("z{} · {}", z.id, z.name),
                                detail: format!(
                                    "{}..{} (root {})",
                                    note_name(z.low_midi),
                                    note_name(z.high_midi),
                                    note_name(z.root_midi)
                                ),
                            },
                            choice: Choice::BounceZoneIndex(idx),
                        });
                    }
                }
            }
            DraftField::BounceCreateLane => {
                let (no_detail, yes_label, yes_detail) = if self.kind == WorkflowKind::Record {
                    (
                        "Create Sampler Rack only (no Arrangement placement)",
                        "Yes (Arrange)",
                        "Create Sampler + inline trigger Notes + Lane placement at punch-in",
                    )
                } else {
                    (
                        "Bounce WAV into target only",
                        "Yes",
                        "Also create an inline trigger Notes node, Lane, and placement",
                    )
                };
                for (key, val, label, detail) in [
                    ('n', false, "No", no_detail),
                    ('y', true, yes_label, yes_detail),
                ] {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: label.into(),
                            detail: detail.into(),
                        },
                        choice: Choice::Bool(val),
                    });
                }
            }
            DraftField::RecordAction => {
                if let Some(capture) = self.capture() {
                    let target_desc = self.bounce_target_summary(project);
                    let bars_desc = if capture.record_mode == crate::recording::RecordingMode::Free
                    {
                        "manual stop".into()
                    } else if capture.record_bars.trim().is_empty() {
                        "open / loop".into()
                    } else {
                        format!("{} bars", capture.record_bars.trim())
                    };
                    for (key, act, label, detail) in [
                        (
                            'r',
                            RecordActionChoice::RecordNow,
                            "Record now",
                            format!(
                                "{} ({bars_desc}) → {target_desc}",
                                capture.record_mode.label()
                            ),
                        ),
                        (
                            'm',
                            RecordActionChoice::EditMode,
                            "Timing mode",
                            format!(
                                "Current: {} (Quantized / 1-Bar Count-in / Free)",
                                capture.record_mode.label()
                            ),
                        ),
                        (
                            'b',
                            RecordActionChoice::EditBars,
                            "Length (bars)",
                            format!("Current: {bars_desc} (1..=64 or blank for open/loop)"),
                        ),
                        (
                            't',
                            RecordActionChoice::EditTarget,
                            "Change target",
                            format!(
                                "Current: {target_desc} (New Sampler / Replace Zone / New Zone)"
                            ),
                        ),
                        (
                            'n',
                            RecordActionChoice::EditName,
                            "Edit name",
                            format!(
                                "Current: {}",
                                if self.name.trim().is_empty() {
                                    "Auto"
                                } else {
                                    self.name.trim()
                                }
                            ),
                        ),
                        (
                            'p',
                            RecordActionChoice::EditArrange,
                            "Place in Arrange",
                            format!(
                                "Current: {}",
                                if capture.create_lane { "Yes" } else { "No" }
                            ),
                        ),
                    ] {
                        out.push(Candidate {
                            view: DraftCandidate {
                                id: None,
                                key: Some(key),
                                label: label.into(),
                                detail,
                            },
                            choice: Choice::RecordAction(act),
                        });
                    }
                }
            }
            DraftField::RecordMode => {
                for (key, mode, detail) in [
                    (
                        'q',
                        crate::recording::RecordingMode::Quantized,
                        "Start transport & punch in on bar/loop boundary",
                    ),
                    (
                        'c',
                        crate::recording::RecordingMode::CountIn,
                        "1-bar count-in before punching in on the beat",
                    ),
                    (
                        'f',
                        crate::recording::RecordingMode::Free,
                        "Record immediately without starting transport",
                    ),
                ] {
                    out.push(Candidate {
                        view: DraftCandidate {
                            id: None,
                            key: Some(key),
                            label: mode.label().into(),
                            detail: detail.into(),
                        },
                        choice: Choice::RecordMode(mode),
                    });
                }
            }
            _ => {}
        }
        let new = match field {
            DraftField::Node => Some((
                "New Notes (inline)",
                "Blank unnamed 1-pointer Notes node; enter notes right after creation",
            )),
            DraftField::Instrument => Some((
                "New instrument",
                "Stage a Modular Rack (Synth, Sampler, Kit, or Modular) with an Audio destination",
            )),
            DraftField::Channel => Some((
                "New Audio channel",
                "Independent channel, initially routed to Master",
            )),
            DraftField::SendTarget => Some((
                "New Return channel",
                "Parallel FX return routed to Master; add reverb/delay after",
            )),
            DraftField::Lane => Some((
                "New lane",
                "Independent arrangement lane with its instrument",
            )),
            DraftField::ModNode => Some((
                "New inline Values curve",
                "Unnamed 16-step normalized Ramp curve owned by this modulation",
            )),
            _ => None,
        };
        if let Some((label, detail)) = new {
            out.push(Candidate {
                view: DraftCandidate {
                    id: None,
                    key: Some('n'),
                    label: format!("+ {label}"),
                    detail: format!("{detail} · staged until acceptance"),
                },
                choice: Choice::Reference(RefChoice::New),
            });
        }
        if field == self.field && !self.input.query.trim().is_empty() {
            let trimmed = self.input.query.trim().to_lowercase();
            let tokens: Vec<_> = trimmed.split_whitespace().map(str::to_string).collect();
            out.retain(|c| {
                let text = format!("{} {}", c.view.label, c.view.detail).to_lowercase();
                tokens.iter().all(|t| text.contains(t))
            });
            out.sort_by_key(|c| candidate_query_rank(c, &trimmed));
        }
        out
    }

    pub(super) fn name_default(&self, project: &Project, field: DraftField) -> String {
        let base = self.lane_name(project);
        match field {
            DraftField::InstrumentName => unique_name(
                if self.kind == WorkflowKind::PlacedLane {
                    &self.name
                } else {
                    &base
                },
                project.instruments.iter().map(|i| i.name.as_str()),
                120,
            ),
            DraftField::ChannelName => {
                if self.kind == WorkflowKind::Send {
                    return unique_name(
                        "Return",
                        project.mixer.channels.iter().map(|c| c.name.as_str()),
                        80,
                    );
                }
                let instrument_name = self.instrument_name(project);
                unique_name(
                    if self.kind == WorkflowKind::PlacedLane {
                        &self.name
                    } else {
                        &instrument_name
                    },
                    project.mixer.channels.iter().map(|c| c.name.as_str()),
                    80,
                )
            }
            DraftField::LaneName => unique_name(
                &self.name,
                project.lanes.iter().map(|l| l.name.as_str()),
                120,
            ),
            _ => self.name.clone(),
        }
    }

    pub(super) fn lane_name(&self, project: &Project) -> String {
        if self.kind == WorkflowKind::Place {
            let lane_name = self.placement().map_or("", |p| p.lane_name.as_str());
            if lane_name.is_empty() {
                unique_name(
                    &self.name,
                    project.lanes.iter().map(|l| l.name.as_str()),
                    120,
                )
            } else {
                lane_name.to_string()
            }
        } else {
            self.name.clone()
        }
    }

    pub(super) fn instrument_name(&self, project: &Project) -> String {
        let inst_name = self.sound().map_or("", |s| s.instrument_name.as_str());
        if self.kind == WorkflowKind::Instrument {
            self.name.clone()
        } else if inst_name.is_empty() {
            unique_name(
                &self.lane_name(project),
                project.instruments.iter().map(|i| i.name.as_str()),
                120,
            )
        } else {
            inst_name.to_string()
        }
    }

    pub(super) fn named_text(&self, project: &Project, field: DraftField) -> String {
        let value = match field {
            DraftField::InstrumentName => self.sound().map_or("", |s| s.instrument_name.as_str()),
            DraftField::ChannelName => self.channel_name_text().unwrap_or(""),
            DraftField::LaneName => self.placement().map_or("", |p| p.lane_name.as_str()),
            _ => self.name.as_str(),
        };
        if value.is_empty() {
            self.name_default(project, field)
        } else {
            value.to_string()
        }
    }

    pub fn view(&self, project: &Project) -> DraftView {
        let choices = self.choices(project, self.field);
        let current_choice = self.selected_choice(self.field);
        let selected = choices
            .iter()
            .position(|c| Some(&c.choice) == current_choice.as_ref());
        let mut summary = match self.kind {
            WorkflowKind::Instrument => format!(
                "{} → {} · new instrument, one transaction",
                self.instrument_name(project),
                self.field_value(project, DraftField::Channel)
            ),
            WorkflowKind::Lane => {
                let transpose = self.placement().map_or("0", |p| p.voice_transpose.as_str());
                let dynamics = self
                    .placement()
                    .map_or("100%", |p| p.voice_dynamics.as_str());
                format!(
                    "Lane '{}' → {} · transpose {} · dyn {}",
                    self.name,
                    self.field_value(project, DraftField::Instrument),
                    transpose,
                    dynamics,
                )
            }
            WorkflowKind::RenameLane(_) => {
                format!(
                    "Rename lane to '{}' (preserves placements, launch slots & ID)",
                    self.name
                )
            }
            WorkflowKind::AddLaunchable(lane) => {
                let l_name = project.lane(lane).map_or("Lane", |l| l.name.as_str());
                let phase = self.placement().map_or(PhaseMode::Song, |p| p.phase);
                let offset = self
                    .placement()
                    .and_then(|p| p.offset.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                format!(
                    "Add {} to '{l_name}' launch slots · {:?} {:+} steps",
                    self.field_value(project, DraftField::Node),
                    phase,
                    offset
                )
            }
            WorkflowKind::EditLaunchable { lane, node } => {
                let l_name = project.lane(lane).map_or("Lane", |l| l.name.as_str());
                let n_name = project
                    .node(node)
                    .map_or_else(|| "Node".to_string(), |n| n.display_name());
                let phase = self.placement().map_or(PhaseMode::Song, |p| p.phase);
                let offset = self
                    .placement()
                    .and_then(|p| p.offset.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                format!(
                    "Launch '{n_name}' on '{l_name}' · {:?} {:+} steps",
                    phase, offset
                )
            }
            WorkflowKind::FreezeNode(id) => {
                let src = project
                    .node(id)
                    .map_or_else(|| "Node".to_string(), |n| n.display_name());
                let node_len = self.placement().map_or("16", |p| p.node_length.as_str());
                let start = self.start_text().unwrap_or("1");
                format!(
                    "Freeze '{src}' → literal '{}' ({node_len} steps from {start})",
                    self.name
                )
            }
            WorkflowKind::Place => {
                let start = self.start_text().unwrap_or("1");
                let duration = self.duration_text().unwrap_or("1");
                let phase = self.placement().map_or(PhaseMode::Song, |p| p.phase);
                let offset = self
                    .placement()
                    .and_then(|p| p.offset.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                format!(
                    "{} → {} · start {start} · length {duration} · {:?} {:+} steps",
                    self.field_value(project, DraftField::Node),
                    self.field_value(project, DraftField::Lane),
                    phase,
                    offset
                )
            }
            WorkflowKind::PlacedLane => {
                let start = self.start_text().unwrap_or("1");
                let duration = self.duration_text().unwrap_or("1");
                let phase = self.placement().map_or(PhaseMode::Song, |p| p.phase);
                let offset = self
                    .placement()
                    .and_then(|p| p.offset.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                format!(
                    "{} ({}) on lane '{}' · start {start} · length {duration} · {:?} {:+} steps",
                    self.field_value(project, DraftField::Node),
                    self.field_value(project, DraftField::Instrument),
                    self.name,
                    phase,
                    offset
                )
            }
            WorkflowKind::Section | WorkflowKind::EditSection(_) => {
                let mut extras = Vec::new();
                if let Some(section) = self.section() {
                    if let Ok(Some(k)) = parse_section_key(
                        &section.key,
                        &project.scale,
                        section.key_custom_scale.as_deref(),
                    ) {
                        extras.push(format!(
                            "{} {}",
                            note_name(k.root_midi),
                            scale_label(&k.scale)
                        ));
                    }
                    if let Some(n) = section.harmony.and_then(|id| project.node(id)) {
                        extras.push(format!("follows {}", n.display_name()));
                    }
                    if let Ok(Some(bpm)) = parse_section_tempo(&section.tempo) {
                        extras.push(ConductorSlotParam::Tempo.format_native(bpm as f32));
                    }
                    if let Ok(Some(feel)) = parse_section_feel(&section.feel) {
                        if feel <= 0.0001 {
                            extras.push("straight".into());
                        } else {
                            extras.push(format!("swing {:.0}%", feel * 100.0));
                        }
                    }
                    if let Ok(Some(ts)) = parse_section_time_signature(&section.time_signature) {
                        extras.push(ts.label());
                    }
                }
                let suffix = if extras.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", extras.join(" · "))
                };
                format!(
                    "Section {} · start {} · length {}{suffix} · jump with Alt+1–0",
                    self.name,
                    self.start_text().unwrap_or("1"),
                    self.duration_text().unwrap_or("1")
                )
            }
            WorkflowKind::Channel => {
                let kind = self.mixer().map_or(ChannelKind::Audio, |m| m.channel_kind);
                let out = self
                    .mixer()
                    .map_or(ChannelRef::Master, |m| m.channel_output);
                format!(
                    "{} channel '{}' → {}",
                    kind.label(),
                    self.name,
                    if kind == ChannelKind::Return {
                        "Master".into()
                    } else {
                        channel_display_name(project, out)
                    }
                )
            }
            WorkflowKind::RenameInstrument(_) => {
                format!(
                    "Rename instrument to '{}' (preserves lanes, routing & ID)",
                    self.name
                )
            }
            WorkflowKind::RenameChannel(_) => {
                format!(
                    "Rename mixer channel to '{}' (preserves routing & ID)",
                    self.name
                )
            }
            WorkflowKind::RenameEffect(_) => {
                format!(
                    "Rename effect device to '{}' (preserves parameters, modulations & ID)",
                    self.name
                )
            }
            WorkflowKind::RenameMacro(index) => {
                format!(
                    "Rename M{} to '{}' (preserves bindings & automation)",
                    usize::from(index) + 1,
                    self.name
                )
            }
            WorkflowKind::Effect => format!(
                "Insert {} onto {}",
                self.mixer().map_or("eq", |m| m.effect_kind),
                channel_display_name(
                    project,
                    self.mixer()
                        .map_or(ChannelRef::Master, |m| m.effect_channel)
                )
            ),
            WorkflowKind::MoveEffect(dev_id) => {
                let dev_name = project
                    .device(dev_id)
                    .map_or_else(|| format!("Device #{dev_id}"), |(_, d)| d.name.clone());
                format!(
                    "Move {dev_name} → {} slot {}",
                    channel_display_name(
                        project,
                        self.mixer()
                            .map_or(ChannelRef::Master, |m| m.effect_channel)
                    ),
                    self.mixer().map_or("1", |m| m.effect_slot.as_str())
                )
            }
            WorkflowKind::Send => format!(
                "{} → {} @ {}",
                self.field_value(project, DraftField::SendSource),
                self.field_value(project, DraftField::SendTarget),
                self.mixer().map_or("30%", |m| m.send_amount.as_str())
            ),
            WorkflowKind::Duck | WorkflowKind::EditDuck(_) => format!(
                "Duck '{}' · {} → {} · {} / {}",
                self.name,
                self.field_value(project, DraftField::DuckSource),
                channel_display_name(
                    project,
                    self.mixer().map_or(ChannelRef::Master, |m| m.duck_target)
                ),
                self.mixer().map_or("50%", |m| m.duck_depth.as_str()),
                self.mixer().map_or("160ms", |m| m.duck_recovery.as_str())
            ),
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => format!(
                "Mod '{}' · {} → {} ({})",
                self.named_text(project, DraftField::Name),
                self.field_value(project, DraftField::ModNode),
                self.field_value(project, DraftField::ModTarget),
                self.field_value(project, DraftField::ModParam),
            ),
            WorkflowKind::ZoneImportFolder(id) => format!(
                "Import audio folder into {} zones · {}",
                project.instrument(id).map_or("Rack", |i| i.name.as_str()),
                self.field_value(project, DraftField::SampleFolder)
            ),
            WorkflowKind::SavePreset(id) => format!(
                "Save '{}' ({}) preset from {}",
                self.name.trim(),
                self.sound().map_or("Synth", |s| s.preset_category),
                project.instrument(id).map_or("Rack", |i| i.name.as_str()),
            ),
            WorkflowKind::Bounce => format!(
                "Bounce {} → {}{}",
                self.bounce_scope_summary(project),
                self.bounce_target_summary(project),
                if self.capture().is_some_and(|c| c.create_lane) {
                    " · +Arrange lane"
                } else {
                    ""
                }
            ),
            WorkflowKind::Record => format!(
                "Record {} → {}{}",
                self.capture()
                    .map_or("Quantized", |c| c.record_mode.label()),
                self.bounce_target_summary(project),
                if self.capture().is_some_and(|c| c.create_lane) {
                    " · +Arrange clip"
                } else {
                    ""
                }
            ),
        };
        if self.field == DraftField::Sample {
            summary = format!(
                "Assign selected sample to {} only when this complete draft is accepted",
                self.instrument_name(project)
            );
        }
        let preview_node = match self.kind {
            WorkflowKind::Place | WorkflowKind::PlacedLane | WorkflowKind::AddLaunchable(_) => {
                match self.placement().and_then(|p| p.node) {
                    Some(RefChoice::Existing(id)) => Some(id),
                    _ => None,
                }
            }
            WorkflowKind::FreezeNode(id) => Some(id),
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => {
                match self.modulation().and_then(|m| m.node) {
                    Some(RefChoice::Existing(id)) => Some(id),
                    _ => None,
                }
            }
            _ => None,
        };
        let preview = preview_node
            .and_then(|id| {
                project.node(id).map(|n| {
                    vec![format!(
                        "Material: {} · {} steps",
                        n.display_name(),
                        project.node_period(id).unwrap_or(0)
                    )]
                })
            })
            .unwrap_or_default();
        let esc_label = if !self.input.query.is_empty() {
            "clear filter"
        } else {
            "cancel"
        };
        let hints = if self.input.searching {
            vec![
                ("type", "filter"),
                ("↑/↓", "choose"),
                ("Tab", "keep filter"),
                ("Enter", "apply filter"),
                ("Ctrl+u", "clear"),
                ("Shift+Tab", "back"),
                ("Esc", "clear filter"),
            ]
        } else if self.field == DraftField::Sample {
            vec![
                ("↑/↓", "choose"),
                ("/", "filter"),
                ("b", "browse files"),
                ("s", "blank sampler"),
                ("Enter", "accept"),
                ("Cmd/Ctrl+Enter", "commit"),
                ("Shift+Tab", "back"),
                ("Esc", esc_label),
            ]
        } else if self.field == DraftField::Preset {
            vec![
                ("↑/↓", "preset"),
                ("/", "filter"),
                ("A", "audition"),
                ("Enter", "accept"),
                ("Cmd/Ctrl+Enter", "commit"),
                ("Shift+Tab", "back"),
                ("Esc", esc_label),
            ]
        } else if matches!(self.field, DraftField::ChannelKind | DraftField::EffectKind) {
            vec![
                ("shortcut", "choose"),
                ("↑/↓", "select"),
                ("Enter", "accept"),
                ("Cmd/Ctrl+Enter", "commit"),
                ("Shift+Tab", "back"),
                ("Esc", esc_label),
            ]
        } else if is_picker(self.field) {
            vec![
                ("↑/↓", "choose"),
                ("/", "filter"),
                ("Enter", "accept"),
                ("Cmd/Ctrl+Enter", "commit"),
                ("Shift+Tab", "back"),
                ("Esc", esc_label),
            ]
        } else if self.field == DraftField::SampleFolder {
            vec![
                (
                    "type",
                    if self.input.replace_on_type {
                        "replace folder path"
                    } else {
                        "edit folder path"
                    },
                ),
                ("Ctrl+f", "browse folder"),
                ("Enter", "accept"),
                ("Cmd/Ctrl+Enter", "commit"),
                ("Shift+Tab", "back"),
                ("Esc", "cancel draft"),
            ]
        } else {
            vec![
                (
                    "type",
                    if self.input.replace_on_type {
                        "replace selected text"
                    } else {
                        "edit field"
                    },
                ),
                ("Enter", "accept"),
                ("Cmd/Ctrl+Enter", "commit"),
                ("Shift+Tab", "back"),
                ("Esc", "cancel draft"),
            ]
        };
        let candidates: Vec<DraftCandidate> = choices.into_iter().map(|c| c.view).collect();
        DraftView {
            title: self.kind.title().into(),
            fields: self
                .fields()
                .into_iter()
                .map(|field| DraftFieldView {
                    label: if field == DraftField::BounceCreateLane
                        && self.kind == WorkflowKind::Record
                    {
                        "Place in Arrange".into()
                    } else if field == DraftField::BounceTarget && self.kind == WorkflowKind::Record
                    {
                        "Record target".into()
                    } else {
                        field.label().into()
                    },
                    value: self.field_value(project, field),
                    active: field == self.field,
                })
                .collect(),
            field: self.field,
            field_label: self.field.label().into(),
            input: self.field.workflow_input_kind(),
            text: self.text().unwrap_or("").into(),
            replace_on_type: self.input.replace_on_type,
            query: self.input.query.clone(),
            searching: self.input.searching,
            selected,
            candidates,
            scroll_offset: None,
            summary,
            preview,
            error: self.input.error.clone(),
            can_commit: true,
            hints,
        }
    }

    fn bounce_scope_summary(&self, project: &Project) -> String {
        let Some(capture) = self.capture() else {
            return "Range".into();
        };
        match capture.scope_kind {
            BounceScopeKind::Lane => capture
                .lane
                .and_then(|id| project.lane(id))
                .map_or_else(|| "Lane".into(), |l| format!("Lane '{}'", l.name)),
            BounceScopeKind::Node => capture
                .node
                .and_then(|id| project.node(id))
                .map_or_else(|| "Node".into(), |n| format!("Node '{}'", n.display_name())),
            BounceScopeKind::Range => format!("Bars {}", capture.range),
        }
    }

    fn bounce_target_summary(&self, project: &Project) -> String {
        let Some(capture) = self.capture() else {
            return "New Sampler".into();
        };
        match capture.target_kind {
            BounceTargetKind::NewSampler => "New Sampler".into(),
            BounceTargetKind::ReplaceZone => {
                let inst = capture
                    .zone_instrument
                    .and_then(|id| project.instrument(id));
                match inst {
                    Some(i) => {
                        let idx = i.rack.clamp_zone_index(capture.zone_index);
                        let z = &i.rack.zones[idx];
                        format!("Replace {} · z{} {}", i.name, z.id, z.name)
                    }
                    None => "Replace Zone".into(),
                }
            }
            BounceTargetKind::NewZoneMidi => {
                let iname = capture
                    .zone_instrument
                    .and_then(|id| project.instrument(id))
                    .map_or("Rack", |i| i.name.as_str());
                format!("New Zone {iname} @ {}", capture.zone_midi)
            }
        }
    }

    fn field_value(&self, project: &Project, field: DraftField) -> String {
        if field == DraftField::Name
            && matches!(self.kind, WorkflowKind::Bounce | WorkflowKind::Record)
        {
            return if self.name.trim().is_empty() {
                "Auto".into()
            } else {
                self.name.clone()
            };
        }
        if is_name(field) {
            return self.named_text(project, field);
        }
        match field {
            DraftField::NodeLength => format!(
                "{} steps",
                self.placement().map_or("16", |p| p.node_length.as_str())
            ),
            DraftField::VoiceTranspose => format!(
                "{} st",
                self.placement().map_or("0", |p| p.voice_transpose.as_str())
            ),
            DraftField::VoiceDynamics => self
                .placement()
                .map_or_else(|| "100%".into(), |p| p.voice_dynamics.clone()),
            DraftField::Start => self.start_text().unwrap_or("1").to_string(),
            DraftField::Duration => self.duration_text().unwrap_or("1").to_string(),
            DraftField::SectionKey => {
                let key = self.section().map_or("", |s| s.key.as_str());
                if key.trim().is_empty() {
                    format!(
                        "Song ({} {})",
                        note_name(project.root_midi),
                        scale_label(&project.scale)
                    )
                } else {
                    key.to_string()
                }
            }
            DraftField::SectionHarmony => self
                .section()
                .and_then(|s| s.harmony)
                .and_then(|id| project.node(id))
                .map_or_else(|| "None (Song)".into(), |n| n.display_name()),
            DraftField::SectionTempo => {
                let tempo = self.section().map_or("", |s| s.tempo.as_str());
                if tempo.trim().is_empty() {
                    format!(
                        "Song ({})",
                        ConductorSlotParam::Tempo.format_native(project.bpm as f32)
                    )
                } else {
                    tempo.to_string()
                }
            }
            DraftField::SectionFeel => {
                let feel = self.section().map_or("", |s| s.feel.as_str());
                if feel.trim().is_empty() {
                    match project.feel {
                        Some(f) if f > 0.0001 => format!("Song ({:.0}%)", f * 100.0),
                        _ => "Song (straight)".into(),
                    }
                } else {
                    feel.to_string()
                }
            }
            DraftField::SectionTimeSignature => {
                let ts = self.section().map_or("", |s| s.time_signature.as_str());
                if ts.trim().is_empty() {
                    format!("Song ({})", project.time_signature.label())
                } else {
                    ts.to_string()
                }
            }
            DraftField::Offset => format!(
                "{} steps",
                self.placement().map_or("0", |p| p.offset.as_str())
            ),
            DraftField::InstrumentKind => self
                .sound()
                .map_or(RackTemplate::Synth, |s| s.rack_template)
                .label()
                .into(),
            DraftField::Preset => match self.sound() {
                Some(sound) => match &sound.preset {
                    None => sound.rack_template.default_preset_name().into(),
                    Some(id) => sound
                        .rack_presets
                        .iter()
                        .find(|p| &p.id == id)
                        .map_or_else(|| id.clone(), |p| p.name.clone()),
                },
                None => RackTemplate::Synth.default_preset_name().into(),
            },
            DraftField::KitSource => match self.sound() {
                Some(sound) => match &sound.kit_source {
                    KitSourceChoice::Blank => "Blank Kit".into(),
                    KitSourceChoice::BlankSynth => "Blank Synth Kit".into(),
                    KitSourceChoice::Preset(id) => sound
                        .rack_presets
                        .iter()
                        .find(|p| &p.id == id)
                        .map_or_else(|| id.clone(), |p| p.name.clone()),
                    KitSourceChoice::Folder => "Sample folder…".into(),
                },
                None => "Blank Kit".into(),
            },
            DraftField::Sample => match self.sound() {
                Some(sound) => match &sound.sampler_source {
                    SamplerSourceChoice::SelectedSample => sound
                        .sample
                        .as_ref()
                        .map_or("Blank Sampler".into(), |(_, label)| label.clone()),
                    SamplerSourceChoice::Blank => "Blank Sampler".into(),
                    SamplerSourceChoice::Browse => "Browse sample files…".into(),
                    SamplerSourceChoice::Preset(id) => sound
                        .rack_presets
                        .iter()
                        .find(|p| &p.id == id)
                        .map_or_else(|| id.clone(), |p| p.name.clone()),
                },
                None => "Blank Sampler".into(),
            },
            DraftField::SampleFolder => {
                let folder = self.sound().map_or("", |s| s.sample_folder.as_str());
                if folder.trim().is_empty() {
                    "Enter folder path…".into()
                } else {
                    folder.to_string()
                }
            }
            DraftField::Phase => format!(
                "{:?}",
                self.placement().map_or(PhaseMode::Song, |p| p.phase)
            ),
            DraftField::ChannelKind => self
                .mixer()
                .map_or(ChannelKind::Audio, |m| m.channel_kind)
                .label()
                .into(),
            DraftField::ChannelOutput => channel_display_name(
                project,
                self.mixer()
                    .map_or(ChannelRef::Master, |m| m.channel_output),
            ),
            DraftField::EffectKind => self
                .mixer()
                .map_or("eq", |m| m.effect_kind)
                .to_ascii_uppercase(),
            DraftField::EffectChannel => channel_display_name(
                project,
                self.mixer()
                    .map_or(ChannelRef::Master, |m| m.effect_channel),
            ),
            DraftField::EffectSlot => format!(
                "slot {}",
                self.mixer().map_or("1", |m| m.effect_slot.as_str())
            ),
            DraftField::SendSource => self.mixer().and_then(|m| m.send_source).map_or_else(
                || "Choose…".into(),
                |id| channel_display_name(project, ChannelRef::Channel(id)),
            ),
            DraftField::SendAmount => self
                .mixer()
                .map_or_else(|| "30%".into(), |m| m.send_amount.clone()),
            DraftField::DuckSource => self.mixer().and_then(|m| m.duck_source).map_or_else(
                || "Choose…".into(),
                |id| {
                    project
                        .lane(id)
                        .map_or_else(|| format!("Missing #{id}"), |l| l.name.clone())
                },
            ),
            DraftField::DuckTarget => channel_display_name(
                project,
                self.mixer().map_or(ChannelRef::Master, |m| m.duck_target),
            ),
            DraftField::DuckDepth => self
                .mixer()
                .map_or_else(|| "50%".into(), |m| m.duck_depth.clone()),
            DraftField::DuckRecovery => self
                .mixer()
                .map_or_else(|| "160ms".into(), |m| m.duck_recovery.clone()),
            DraftField::ModTarget => self
                .modulation()
                .and_then(|m| m.target_node)
                .map_or_else(|| "Choose…".into(), |n| format_mod_node(project, n)),
            DraftField::ModParam => self
                .modulation()
                .and_then(|m| m.target)
                .map_or_else(|| "Choose…".into(), |t| format_mod_param(project, t)),
            DraftField::PresetCategory => {
                self.sound().map_or("Synth", |s| s.preset_category).into()
            }
            DraftField::BounceAction => match self.capture().map(|c| c.bounce_action) {
                Some(BounceActionChoice::EditScope) => "Change scope".into(),
                Some(BounceActionChoice::EditRange) => "Edit bar range".into(),
                Some(BounceActionChoice::EditTarget) => "Change target".into(),
                Some(BounceActionChoice::EditName) => "Edit name".into(),
                Some(BounceActionChoice::EditCreateLane) => "Arrange lane".into(),
                _ => "Bounce now".into(),
            },
            DraftField::BounceScope => match self.capture().map(|c| c.scope_kind) {
                Some(BounceScopeKind::Lane) => "Lane".into(),
                Some(BounceScopeKind::Node) => "Node".into(),
                _ => "Bar range".into(),
            },
            DraftField::BounceLane => self
                .capture()
                .and_then(|c| c.lane)
                .and_then(|id| project.lane(id))
                .map_or_else(|| "Choose…".into(), |l| l.name.clone()),
            DraftField::BounceNode => self
                .capture()
                .and_then(|c| c.node)
                .and_then(|id| project.node(id))
                .map_or_else(|| "Choose…".into(), |n| n.display_name()),
            DraftField::BounceRange => self
                .capture()
                .map_or_else(|| "1..1".into(), |c| c.range.clone()),
            DraftField::BounceTarget => match self.capture().map(|c| c.target_kind) {
                Some(BounceTargetKind::ReplaceZone) => "Replace Zone".into(),
                Some(BounceTargetKind::NewZoneMidi) => "New Zone + MIDI".into(),
                _ => "New Sampler".into(),
            },
            DraftField::BounceZoneInstrument => self
                .capture()
                .and_then(|c| c.zone_instrument)
                .and_then(|id| project.instrument(id))
                .map_or_else(|| "Choose…".into(), |i| i.name.clone()),
            DraftField::BounceZone => self
                .capture()
                .and_then(|c| {
                    c.zone_instrument
                        .and_then(|id| project.instrument(id))
                        .map(|i| {
                            let idx = i.rack.clamp_zone_index(c.zone_index);
                            let z = &i.rack.zones[idx];
                            format!("z{} · {}", z.id, z.name)
                        })
                })
                .unwrap_or_else(|| "Choose…".into()),
            DraftField::BounceZoneMidi => self
                .capture()
                .map_or_else(|| "C4".into(), |c| c.zone_midi.clone()),
            DraftField::BounceCreateLane => {
                if self.capture().is_some_and(|c| c.create_lane) {
                    if self.kind == WorkflowKind::Record {
                        "Yes (Arrange)".into()
                    } else {
                        "Yes".into()
                    }
                } else {
                    "No".into()
                }
            }
            DraftField::RecordAction => match self.capture().map(|c| c.record_action) {
                Some(RecordActionChoice::EditMode) => "Timing mode".into(),
                Some(RecordActionChoice::EditBars) => "Length (bars)".into(),
                Some(RecordActionChoice::EditTarget) => "Change target".into(),
                Some(RecordActionChoice::EditName) => "Edit name".into(),
                Some(RecordActionChoice::EditArrange) => "Place in Arrange".into(),
                _ => "Record now".into(),
            },
            DraftField::RecordMode => self
                .capture()
                .map_or("Quantized", |c| c.record_mode.label())
                .into(),
            DraftField::RecordBars => {
                let bars = self.capture().map_or("", |c| c.record_bars.as_str());
                if bars.trim().is_empty() {
                    "Open / Loop".into()
                } else {
                    format!("{} bars", bars.trim())
                }
            }
            reference => match self.reference(reference) {
                Some(RefChoice::Existing(id)) => match reference {
                    DraftField::Node | DraftField::ModNode => project
                        .node(id)
                        .map(cadence_core::material::Node::display_name),
                    DraftField::Instrument => project.instrument(id).map(|i| i.name.clone()),
                    DraftField::Channel | DraftField::SendTarget => {
                        project.channel(id).map(|c| c.name.clone())
                    }
                    DraftField::Lane => project.lane(id).map(|l| l.name.clone()),
                    _ => None,
                }
                .unwrap_or_else(|| format!("Missing #{id}")),
                Some(RefChoice::New) => format!(
                    "+ New {}",
                    match reference {
                        DraftField::Node => "Notes (inline)",
                        DraftField::ModNode => "inline Values curve",
                        DraftField::Instrument => "instrument",
                        DraftField::Channel => "Audio channel",
                        DraftField::SendTarget => "Return channel",
                        DraftField::Lane => "lane",
                        _ => "object",
                    }
                ),
                None => "Choose…".into(),
            },
        }
    }

    pub(super) fn default_modulation_name(&self, project: &Project) -> String {
        let base = match self.modulation().and_then(|m| m.target) {
            Some(target) => {
                let node = format_mod_node(project, ModTargetNode::from_address(target));
                let param = format_mod_param(project, target);
                format!("{node} {param}")
            }
            None => "Mod".into(),
        };
        unique_name(
            &base,
            project.modulations.iter().map(|m| m.name.as_str()),
            120,
        )
    }
}

fn format_mod_node(project: &Project, node: ModTargetNode) -> String {
    match node {
        ModTargetNode::Instrument(id) => project
            .instrument(id)
            .map_or_else(|| format!("Inst #{id}"), |i| i.name.clone()),
        ModTargetNode::Effect(id) => project.device(id).map_or_else(
            || format!("FX #{id}"),
            |(ch, d)| format!("{} · {}", channel_display_name(project, ch), d.name),
        ),
        ModTargetNode::Channel(ch) => channel_display_name(project, ch),
        ModTargetNode::Macro(index) => project.macro_control(index).map_or_else(
            || format!("M{}", usize::from(index) + 1),
            |m| format!("M{} {}", usize::from(index) + 1, m.name),
        ),
        ModTargetNode::Node(id) => project
            .node(id)
            .map_or_else(|| format!("Node #{id}"), |n| n.display_name()),
        ModTargetNode::Lane(id) => project
            .lane(id)
            .map_or_else(|| format!("Lane #{id}"), |l| l.name.clone()),
        ModTargetNode::Placement(id) => project.any_placement(id).map_or_else(
            || format!("Placement #{id}"),
            |(lane_id, pl)| {
                let lname = project
                    .lane(lane_id)
                    .map_or_else(|| format!("Lane #{lane_id}"), |l| l.name.clone());
                let nname = project
                    .node(pl.node)
                    .map_or_else(|| format!("Node #{}", pl.node), |n| n.display_name());
                format!("{lname} · {nname} #{id}")
            },
        ),
        ModTargetNode::Song => "Song".into(),
        ModTargetNode::Section(id) => project
            .section(id)
            .map_or_else(|| format!("Section #{id}"), |s| s.name.clone()),
    }
}

fn format_mod_param(project: &Project, target: ParamAddress) -> String {
    if let Some((instrument, ip)) = target.as_instrument() {
        return crate::links_ui::format_instrument_param_short(project, instrument, ip);
    }
    match target {
        ParamAddress::Effect { param, .. } => param.label().into(),
        ParamAddress::Channel { param, .. } => param.label().into(),
        ParamAddress::Send { target, .. } => format!(
            "Send → {}",
            channel_display_name(project, ChannelRef::Channel(target))
        ),
        ParamAddress::Macro { index } => format!("M{} Value", usize::from(index) + 1),
        ParamAddress::Node { param, .. } => param.label().into(),
        ParamAddress::Lane { slot, .. } | ParamAddress::Placement { slot, .. } => {
            slot.label().into()
        }
        ParamAddress::Song { slot } | ParamAddress::Section { slot, .. } => slot.label().into(),
        ParamAddress::Rack { .. }
        | ParamAddress::Zone { .. }
        | ParamAddress::Module { .. }
        | ParamAddress::Cable { .. } => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::plan::WorkflowContext;
    use super::*;
    use cadence_core::presets::PresetCatalog;
    use std::collections::HashSet;

    #[test]
    fn workflow_picker_shortcuts_never_collide_with_navigation_or_each_other() {
        // Reserved choice-picker navigation & action keys matched before shortcut lookup
        // in `WorkflowDraft::handle_key` (`j` Down, `k` Up, `/` Search, `A` Audition).
        const RESERVED: [char; 4] = ['j', 'k', '/', 'a'];
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        let inst_id = project.instruments[0].id;
        let representative_kinds = [
            WorkflowKind::PlacedLane,
            WorkflowKind::Section,
            WorkflowKind::Channel,
            WorkflowKind::Effect,
            WorkflowKind::Send,
            WorkflowKind::Modulation,
            WorkflowKind::SavePreset(inst_id),
            WorkflowKind::Bounce,
            WorkflowKind::Record,
        ];

        let mut total_shortcuts = 0usize;
        for kind in representative_kinds {
            let draft = WorkflowDraft::new(kind, &project, WorkflowContext::default(), &presets);
            for field in DraftField::ALL {
                let mut seen = HashSet::new();
                for candidate in draft.choices(&project, field) {
                    if let Some(key) = candidate.view.key {
                        let lower = key.to_ascii_lowercase();
                        assert_eq!(
                            key, lower,
                            "{kind:?}/{field:?} candidate '{}' shortcut '{key}' must be lowercase",
                            candidate.view.label
                        );
                        assert!(
                            !RESERVED.contains(&lower),
                            "{kind:?}/{field:?} candidate '{}' shortcut '{key}' collides with reserved navigation key {RESERVED:?}",
                            candidate.view.label
                        );
                        assert!(
                            seen.insert(lower),
                            "{kind:?}/{field:?} has duplicate choice shortcut '{key}' (on '{}')",
                            candidate.view.label
                        );
                        total_shortcuts += 1;
                    }
                }
            }
        }
        assert!(
            total_shortcuts >= 20,
            "expected at least 20 workflow choice shortcuts across DraftField::ALL, got {total_shortcuts}"
        );
    }
}
