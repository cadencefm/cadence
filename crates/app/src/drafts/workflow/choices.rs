//! A picker owns the association between a form slot and its selectable values.
//! Each row builder accepts only the value type stored by that field.
use super::{
    BounceActionChoice, BounceScopeKind, BounceTargetKind, DraftCandidate, DraftField, Id,
    KitSourceChoice, ModTargetNode, ParamRef, PhaseMode, Project, RackRef, RackRole, RackTemplate,
    RecordActionChoice, RefChoice, SamplerSourceChoice, WorkflowDraft, WorkflowKind,
};
use crate::drafts::workflow_view::{format_mod_node, format_mod_param, rack_display_name};
use crate::drafts::DraftInput;
use crate::recording::{RecordingMode, MAX_RECORDING_BARS};
use cadence_core::macros::{MacroControl, MAX_PROJECT_MACROS};
use cadence_core::material::{NodeType, ValueUnit};
use cadence_core::mixer::{OutParam, MAX_CHAIN_EFFECTS};
use cadence_core::music::note_name;
use cadence_core::params::{ConductorSlotParam, VoiceSlotParam};
use cadence_core::rack::{RackParam, ZoneParam};

pub(in crate::drafts) struct Candidate {
    pub(in crate::drafts) view: DraftCandidate,
    pub(super) choice: Choice,
}

struct Rows<'a, T> {
    items: &'a mut Vec<Candidate>,
    choice: fn(T) -> Choice,
}

impl<T> Rows<'_, T> {
    fn push(&mut self, view: DraftCandidate, value: T) {
        self.items.push(Candidate {
            view,
            choice: (self.choice)(value),
        });
    }

    fn item(&mut self, id: Option<Id>, label: String, detail: String, value: T) {
        self.push(
            DraftCandidate {
                id,
                key: None,
                label,
                detail,
            },
            value,
        );
    }

    fn shortcut(
        &mut self,
        key: char,
        label: impl Into<String>,
        detail: impl Into<String>,
        value: T,
    ) {
        self.push(
            DraftCandidate {
                id: None,
                key: Some(key),
                label: label.into(),
                detail: detail.into(),
            },
            value,
        );
    }
}

impl Rows<'_, RefChoice> {
    fn existing(&mut self, id: Id, label: String, detail: String) {
        self.item(Some(id), label, detail, RefChoice::Existing(id));
    }

    fn create(&mut self, label: &str, detail: &str) {
        self.shortcut(
            'n',
            format!("+ {label}"),
            format!("{detail} · staged until acceptance"),
            RefChoice::New,
        );
    }
}

// A required slot always has a value. An optional slot is cleared when the
// visible list is empty. A selected "None" row (e.g. song harmony) is itself a
// value and belongs to a required slot of type Option<T>.
macro_rules! workflow_pickers {
    (
        required { $( $req:ident($rt:ty) : $rk:ident, $rg:ident/$rw:ident$(.$rs:ident)? => $rb:ident; )* }
        optional { $( $opt:ident($ot:ty) : $ok:ident, $og:ident/$ow:ident.$os:ident => $ob:ident; )* }
    ) => {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub(super) enum Choice {
            $($req($rt),)*
            $($opt($ot),)*
        }

        impl DraftField {
            pub(in crate::drafts) fn picker_input(self) -> Option<DraftInput> {
                match self {
                    $( Self::$req => Some(DraftInput::$rk), )*
                    $( Self::$opt => Some(DraftInput::$ok), )*
                    _ => None,
                }
            }
        }

        impl WorkflowDraft {
            pub(super) fn selected_choice(&self, field: DraftField) -> Option<Choice> {
                match field {
                    $( DraftField::$req => Some(Choice::$req((*self.$rg()?)$(.$rs)?.clone())), )*
                    $( DraftField::$opt => self.$og()?.$os.map(Choice::$opt), )*
                    _ => None,
                }
            }

            fn rows(&self, project: &Project, field: DraftField) -> Vec<Candidate> {
                let mut items = Vec::new();
                match field {
                    $( DraftField::$req if self.$rg().is_some() =>
                        self.$rb(project, &mut Rows { items: &mut items, choice: Choice::$req }), )*
                    $( DraftField::$opt if self.$og().is_some() =>
                        self.$ob(project, &mut Rows { items: &mut items, choice: Choice::$opt }), )*
                    _ => {}
                }
                items
            }

            pub(super) fn clear_selection(&mut self, field: DraftField) {
                match field {
                    $( DraftField::$opt => if let Some(form) = self.form.$ow() { form.$os = None; }, )*
                    _ => {}
                }
            }

            pub(super) fn store(&mut self, choice: Choice) -> Option<DraftField> {
                Some(match choice {
                    $( Choice::$req(value) => {
                        (*self.form.$rw()?)$(.$rs)? = value;
                        DraftField::$req
                    } )*
                    $( Choice::$opt(value) => {
                        self.form.$ow()?.$os = Some(value);
                        DraftField::$opt
                    } )*
                })
            }
        }
    };
}

workflow_pickers! {
    required {
        RackTemplate(RackTemplate): Choice, sound/sound_mut.rack_template => templates;
        Preset(Option<String>): Reference, sound/sound_mut.preset => presets;
        Sample(SamplerSourceChoice): Choice, sound/sound_mut.sampler_source => samples;
        KitSource(KitSourceChoice): Choice, sound/sound_mut.kit_source => kits;
        PresetCategory(&'static str): Choice, sound/sound_mut.preset_category => preset_categories;
        Phase(PhaseMode): Choice, placement/placement_mut.phase => phases;
        SectionHarmony(Option<Id>): Reference, section/section_mut.harmony => harmonies;
        RackOutput(RackRef): Reference, output/output_mut => outputs;
        RackRole(RackRole): Choice, mixer/mixer_mut.rack_role => rack_roles;
        EffectKind(&'static str): Choice, mixer/mixer_mut.effect_kind => effect_kinds;
        EffectRack(RackRef): Reference, mixer/mixer_mut.effect_rack => all_racks;
        DuckTarget(RackRef): Reference, mixer/mixer_mut.duck_target => all_racks;
        BounceAction(BounceActionChoice): Choice, capture/capture_mut.bounce_action => bounce_actions;
        BounceScope(BounceScopeKind): Choice, capture/capture_mut.scope_kind => bounce_scopes;
        BounceTarget(BounceTargetKind): Choice, capture/capture_mut.target_kind => bounce_targets;
        BounceCreateLane(bool): Choice, capture/capture_mut.create_lane => create_lane_options;
        RecordAction(RecordActionChoice): Choice, capture/capture_mut.record_action => record_actions;
        RecordMode(RecordingMode): Choice, capture/capture_mut.record_mode => record_modes;
    }
    optional {
        Node(RefChoice): Reference, placement/placement_mut.node => notes;
        Lane(RefChoice): Reference, placement/placement_mut.lane => lanes;
        Rack(RefChoice): Reference, sound/sound_mut.rack => voice_racks;
        SendSource(Id): Reference, mixer/mixer_mut.send_source => send_sources;
        SendTarget(RefChoice): Reference, mixer/mixer_mut.send_target => returns;
        DuckSource(Id): Reference, mixer/mixer_mut.duck_source => lane_sources;
        ModNode(RefChoice): Reference, modulation/modulation_mut.node => values;
        ModTarget(ModTargetNode): Reference, modulation/modulation_mut.target_node => modulation_targets;
        ModParam(ParamRef): Reference, modulation/modulation_mut.target => modulation_parameters;
        BounceLane(Id): Reference, capture/capture_mut.lane => lane_sources;
        BounceNode(Id): Reference, capture/capture_mut.node => bounce_sources;
        BounceZoneRack(Id): Reference, capture/capture_mut.zone_rack => zone_racks;
        BounceZone(u16): Reference, capture/capture_mut.zone_id => zones;
    }
}

fn candidate_query_rank(candidate: &Candidate, query: &str) -> u8 {
    let label = candidate.view.label.trim().to_lowercase();
    let preset_id = match &candidate.choice {
        Choice::Preset(Some(id))
        | Choice::Sample(SamplerSourceChoice::Preset(id))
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
    pub(in crate::drafts) fn output(&self) -> Option<&RackRef> {
        self.mixer()
            .map(|m| &m.rack_output)
            .or_else(|| self.sound().map(|s| &s.output))
    }

    pub(in crate::drafts) fn choices(
        &self,
        project: &Project,
        field: DraftField,
    ) -> Vec<Candidate> {
        let mut out = self.rows(project, field);
        if field == self.field && !self.input.query.trim().is_empty() {
            let trimmed = self.input.query.trim().to_lowercase();
            out.retain(|c| {
                let text = format!("{} {}", c.view.label, c.view.detail).to_lowercase();
                trimmed.split_whitespace().all(|t| text.contains(t))
            });
            out.sort_by_key(|c| candidate_query_rank(c, &trimmed));
        }
        out
    }

    fn templates(&self, _project: &Project, out: &mut Rows<'_, RackTemplate>) {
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
            out.shortcut(key, label, detail, tmpl);
        }
    }

    fn presets(&self, _project: &Project, out: &mut Rows<'_, Option<String>>) {
        if let Some(sound) = self.sound() {
            let default_label = sound.rack_template.default_preset_name();
            out.item(
                None,
                default_label.into(),
                format!(
                    "init · neutral {} Rack template · A auditions",
                    sound.rack_template.label()
                ),
                None,
            );
            for preset in &sound.rack_presets {
                let cat = preset.category.as_deref().unwrap_or("Rack");
                out.item(
                    None,
                    preset.name.clone(),
                    format!("{} · {cat} preset · A auditions", preset.id),
                    Some(preset.id.clone()),
                );
            }
        }
    }

    fn samples(&self, _project: &Project, out: &mut Rows<'_, SamplerSourceChoice>) {
        if let Some(sound) = self.sound() {
            if let Some((path, label)) = &sound.sample {
                out.item(
                    None,
                    label.clone(),
                    format!("Selected sample · {path}"),
                    SamplerSourceChoice::SelectedSample,
                );
            }
            out.shortcut(
                's',
                "Blank Sampler",
                "Empty neutral Sampler Rack · assign a sample later with B (Sample Browser)",
                SamplerSourceChoice::Blank,
            );
            out.shortcut(
                'b',
                if sound.sample.is_some() {
                    "Browse / replace sample file…"
                } else {
                    "Browse sample files…"
                },
                "Open Sample Browser to audition & choose an audio file",
                SamplerSourceChoice::Browse,
            );
            for preset in &sound.rack_presets {
                let cat = preset.category.as_deref().unwrap_or("Rack");
                out.item(
                    None,
                    preset.name.clone(),
                    format!("{} · {cat} preset", preset.id),
                    SamplerSourceChoice::Preset(preset.id.clone()),
                );
            }
        }
    }

    fn kits(&self, _project: &Project, out: &mut Rows<'_, KitSourceChoice>) {
        if let Some(sound) = self.sound() {
            out.shortcut(
                'b',
                "Blank Kit",
                "Empty sample-based multi-zone Kit Rack · add zones via C or Cmd/Ctrl+B",
                KitSourceChoice::Blank,
            );
            out.shortcut(
                's',
                "Blank Synth Kit",
                "Pure-synthesis starter drum zones (BD, SD, CH, OH with hat choke group)",
                KitSourceChoice::BlankSynth,
            );
            out.shortcut(
                'f',
                "Sample folder…",
                "Import a folder of audio files with RIFF inst/smpl & key splits",
                KitSourceChoice::Folder,
            );
            for kit in sound.rack_presets.iter().filter(|p| p.is_kit) {
                let cat = kit.category.as_deref().unwrap_or("Rack");
                out.item(
                    None,
                    kit.name.clone(),
                    format!("{} · {cat} preset", kit.id),
                    KitSourceChoice::Preset(kit.id.clone()),
                );
            }
        }
    }

    fn preset_categories(&self, _project: &Project, out: &mut Rows<'_, &'static str>) {
        for (key, cat, detail) in [
            ('s', "Synth", "Subtractive / FM / polyphonic synth patch"),
            ('m', "Sampler", "Single-zone sample instrument"),
            ('d', "Drums", "Single-voice drum or percussion synth"),
            ('t', "Kit", "Multi-zone drum kit or key-mapped instrument"),
            ('u', "Modular", "Complex custom Eurorack patch"),
        ] {
            out.shortcut(key, cat, detail, cat);
        }
    }

    fn phases(&self, _project: &Project, out: &mut Rows<'_, PhaseMode>) {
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
            out.shortcut(key, label, detail, mode);
        }
    }

    fn harmonies(&self, project: &Project, out: &mut Rows<'_, Option<Id>>) {
        let song_harmony = project.harmony.and_then(|id| project.node(id)).map_or_else(
            || "Inherit song harmony (none set)".into(),
            |n| format!("Inherit song harmony ({})", n.display_name()),
        );
        out.shortcut('n', "None (Song)", song_harmony, None);
        push_typed_nodes(
            project,
            NodeType::Values(ValueUnit::Degrees),
            "Degrees",
            |id, label, detail| {
                out.item(Some(id), label, detail, Some(id));
            },
        );
    }

    fn rack_roles(&self, _project: &Project, out: &mut Rows<'_, RackRole>) {
        for (key, label, role, detail) in [
            (
                'b',
                "Bus",
                RackRole::Bus,
                "Stereo submix Bus Rack (supports Voice → Bus and Bus → Bus DAG)",
            ),
            (
                'r',
                "Return",
                RackRole::Return,
                "Parallel FX Return Rack fed by sends → Master",
            ),
        ] {
            out.shortcut(key, label, detail, role);
        }
    }

    fn effect_kinds(&self, _project: &Project, out: &mut Rows<'_, &'static str>) {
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
            out.shortcut(key, label, detail, id);
        }
    }

    fn all_racks(&self, project: &Project, out: &mut Rows<'_, RackRef>) {
        for r in &project.racks {
            out.item(
                Some(r.id),
                r.name.clone(),
                format!(
                    "{} · {}/{MAX_CHAIN_EFFECTS} FX · #{}",
                    r.role().label(),
                    r.chain.len(),
                    r.id
                ),
                r.rack_ref(),
            );
        }
        out.item(
            None,
            "Master".into(),
            format!(
                "Master Rack · {}/{MAX_CHAIN_EFFECTS} FX",
                project.master.chain.len()
            ),
            RackRef::Master,
        );
    }

    fn bounce_actions(&self, project: &Project, out: &mut Rows<'_, BounceActionChoice>) {
        if let Some(capture) = self.capture() {
            let scope_desc = self.bounce_scope_summary(project);
            let target_desc = self.bounce_target_summary(project);
            for (key, act, detail) in [
                (
                    'b',
                    BounceActionChoice::BounceNow,
                    format!("{scope_desc} → {target_desc}"),
                ),
                (
                    's',
                    BounceActionChoice::EditScope,
                    format!("Current: {scope_desc} (Lane / Node / Range)"),
                ),
                (
                    'r',
                    BounceActionChoice::EditRange,
                    format!("Current range: bars {}", capture.range),
                ),
                (
                    't',
                    BounceActionChoice::EditTarget,
                    format!("Current: {target_desc} (New Sampler / Replace Zone / New Zone)"),
                ),
                (
                    'n',
                    BounceActionChoice::EditName,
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
                    format!(
                        "Current: {}",
                        if capture.create_lane { "Yes" } else { "No" }
                    ),
                ),
            ] {
                out.shortcut(key, act.label(), detail, act);
            }
        }
    }

    fn bounce_scopes(&self, project: &Project, out: &mut Rows<'_, BounceScopeKind>) {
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
            out.shortcut(key, label, detail, kind);
        }
    }

    fn bounce_targets(&self, project: &Project, out: &mut Rows<'_, BounceTargetKind>) {
        for (key, kind, label, detail) in [
            (
                's',
                BounceTargetKind::NewSampler,
                "New Sampler",
                "Create a brand-new Sampler Sound Rack",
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
            if kind != BounceTargetKind::NewSampler && project.voice_racks().next().is_none() {
                continue;
            }
            out.shortcut(key, label, detail, kind);
        }
    }

    fn create_lane_options(&self, _project: &Project, out: &mut Rows<'_, bool>) {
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
            out.shortcut(key, label, detail, val);
        }
    }

    fn record_actions(&self, project: &Project, out: &mut Rows<'_, RecordActionChoice>) {
        if let Some(capture) = self.capture() {
            let target_desc = self.bounce_target_summary(project);
            let bars_desc = capture.length_label();
            for (key, act, detail) in [
                (
                    'r',
                    RecordActionChoice::RecordNow,
                    format!(
                        "{} ({bars_desc}) → {target_desc}",
                        capture.record_mode.label()
                    ),
                ),
                (
                    'm',
                    RecordActionChoice::EditMode,
                    format!(
                        "Current: {} (Quantized / 1-Bar Count-in / Free)",
                        capture.record_mode.label()
                    ),
                ),
                (
                    'b',
                    RecordActionChoice::EditBars,
                    format!(
                        "Current: {bars_desc} (1..={MAX_RECORDING_BARS} or blank for open/loop)"
                    ),
                ),
                (
                    't',
                    RecordActionChoice::EditTarget,
                    format!("Current: {target_desc} (New Sampler / Replace Zone / New Zone)"),
                ),
                (
                    'n',
                    RecordActionChoice::EditName,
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
                    format!(
                        "Current: {}",
                        if capture.create_lane { "Yes" } else { "No" }
                    ),
                ),
            ] {
                out.shortcut(key, act.label(), detail, act);
            }
        }
    }

    fn record_modes(&self, _project: &Project, out: &mut Rows<'_, RecordingMode>) {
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
            out.shortcut(key, mode.label(), detail, mode);
        }
    }

    fn notes(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        push_typed_nodes(project, NodeType::Notes, "Notes", |id, label, detail| {
            out.existing(id, label, detail);
        });
        out.create(
            "New Notes (inline)",
            "Blank unnamed 1-pointer Notes node; enter notes right after creation",
        );
    }

    fn lanes(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        for l in &project.lanes {
            let rack_name = project.rack(l.rack).map_or("Missing", |r| r.name.as_str());
            out.existing(
                l.id,
                l.name.clone(),
                format!(
                    "{rack_name} · {} placements · {} launch · #{}",
                    l.placements.len(),
                    l.launch.len(),
                    l.id
                ),
            );
        }
        out.create(
            "New lane",
            "Independent arrangement lane targeting a Sound Rack",
        );
    }

    fn voice_racks(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        for r in project.voice_racks() {
            let zones = r.voice_patch().map_or(0, |p| p.zones.len());
            out.existing(
                r.id,
                r.name.clone(),
                format!(
                    "Rack ({zones}z) → {} · #{}",
                    rack_display_name(project, r.out.output),
                    r.id
                ),
            );
        }
        out.create(
            "New Sound Rack",
            "Stage a Sound Rack (Synth, Sampler, Kit, or Modular) with its own Out strip",
        );
    }

    fn send_sources(&self, project: &Project, out: &mut Rows<'_, Id>) {
        for r in &project.racks {
            if r.role().can_send() {
                out.item(
                    Some(r.id),
                    r.name.clone(),
                    format!(
                        "{} · {} sends · #{}",
                        r.role().label(),
                        r.out.sends.len(),
                        r.id
                    ),
                    r.id,
                );
            }
        }
    }

    fn returns(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        for r in &project.racks {
            if r.role() == RackRole::Return {
                let current_send = self
                    .mixer()
                    .and_then(|m| m.send_source)
                    .and_then(|src| project.rack(src))
                    .and_then(|sr| sr.out.sends.iter().find(|s| s.target == r.id))
                    .map(|s| format!(" · current {:.0}%", s.amount * 100.0))
                    .unwrap_or_default();
                out.existing(
                    r.id,
                    r.name.clone(),
                    format!(
                        "Return Rack · {} FX{current_send} · #{}",
                        r.chain.len(),
                        r.id
                    ),
                );
            }
        }
        out.create(
            "New Return Rack",
            "Parallel FX Return Rack routed to Master; add reverb/delay after",
        );
    }

    fn lane_sources(&self, project: &Project, out: &mut Rows<'_, Id>) {
        for l in &project.lanes {
            let rack_name = project.rack(l.rack).map_or("Missing", |r| r.name.as_str());
            out.item(
                Some(l.id),
                l.name.clone(),
                format!("Lane → {rack_name} · #{}", l.id),
                l.id,
            );
        }
    }

    fn values(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        push_typed_nodes(
            project,
            NodeType::Values(ValueUnit::Normalized),
            "Values",
            |id, label, detail| {
                out.existing(id, label, detail);
            },
        );
        out.create(
            "New inline Values curve",
            "Unnamed 16-step normalized Ramp curve owned by this modulation",
        );
    }

    fn modulation_targets(&self, project: &Project, out: &mut Rows<'_, ModTargetNode>) {
        for r in &project.racks {
            let detail = match r.voice_patch() {
                Some(p) => format!("Sound Rack ({}z) · #{}", p.zones.len(), r.id),
                None => format!("{} Rack · #{}", r.role().label(), r.id),
            };
            out.item(
                Some(r.id),
                r.name.clone(),
                detail,
                ModTargetNode::Rack(r.rack_ref()),
            );
        }
        out.item(
            None,
            "Master".into(),
            "Master Rack".into(),
            ModTargetNode::Rack(RackRef::Master),
        );
        for (owner, dev) in project.all_effects_with_owner() {
            let owner_name = rack_display_name(project, owner);
            out.item(
                Some(dev.id),
                format!("{owner_name} · {}", dev.name),
                format!(
                    "{} FX ({}) · #{}",
                    if owner.is_master() { "Master" } else { "Chain" },
                    dev.kind.short_tag(),
                    dev.id
                ),
                ModTargetNode::Effect(dev.id),
            );
        }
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
            out.item(None, label, detail, ModTargetNode::Macro(index));
        }
        // Score targets: transform Nodes, Lanes, Song conductor, and Sections!
        for node in &project.nodes {
            let params = node.body.supported_params();
            if params.is_empty() {
                continue;
            }
            out.item(
                Some(node.id),
                node.display_name(),
                format!(
                    "Score node ({}) · {} param(s) · #{}",
                    node.body.label(),
                    params.len(),
                    node.id
                ),
                ModTargetNode::Node(node.id),
            );
        }
        for lane in &project.lanes {
            let rack_name = project
                .rack(lane.rack)
                .map_or("Missing", |r| r.name.as_str());
            out.item(
                Some(lane.id),
                lane.name.clone(),
                format!(
                    "Score lane ({rack_name}) · Transpose/Dynamics/Feel · #{}",
                    lane.id
                ),
                ModTargetNode::Lane(lane.id),
            );
        }
        out.item(
            None,
            "Song".into(),
            "Score conductor · Tempo / Feel".into(),
            ModTargetNode::Song,
        );
        for sec in &project.sections {
            out.item(
                Some(sec.id),
                sec.name.clone(),
                format!("Score section · Tempo / Feel · #{}", sec.id),
                ModTargetNode::Section(sec.id),
            );
        }
        for lane in &project.lanes {
            for pl in &lane.placements {
                let nname = project
                    .node(pl.node)
                    .map_or_else(|| format!("Node #{}", pl.node), |n| n.display_name());
                out.item(
                    Some(pl.id),
                    format!("{} · {} #{}", lane.name, nname, pl.id),
                    "Placement voice · Transpose / Dynamics / Feel".into(),
                    ModTargetNode::Placement(pl.id),
                );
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
                out.item(
                    Some(pl.id),
                    format!("{lname} · {nname} #{}", pl.id),
                    "Placement voice · Transpose / Dynamics / Feel".into(),
                    ModTargetNode::Placement(pl.id),
                );
            }
        }
    }

    fn voice_parameters(
        &self,
        rack_id: Id,
        patch: &cadence_core::rack::RackPatch,
        out: &mut Rows<'_, ParamRef>,
    ) {
        let multi_zone = patch.zones.len() > 1;
        for p in RackParam::ALL {
            out.item(
                None,
                format!("Rack · {}", p.label()),
                format!("{} · {}", p.module(), p.name()),
                ParamRef::Rack {
                    rack: rack_id,
                    param: p,
                },
            );
        }
        for zone in &patch.zones {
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
                out.item(
                    None,
                    label,
                    format!("z{} · {}", zone.id, zp.name()),
                    ParamRef::Zone {
                        rack: rack_id,
                        zone: zone.id,
                        param: zp,
                    },
                );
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
                    out.item(
                        None,
                        label,
                        format!("{} · {}", m.kind.tag().short_badge(), mp.name()),
                        ParamRef::Module {
                            rack: rack_id,
                            zone: zone.id,
                            module: m.id,
                            param: mp,
                        },
                    );
                }
            }
            for c in &zone.cables {
                let from = zone
                    .module(c.from_module)
                    .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
                let to = zone
                    .module(c.to_module)
                    .map_or_else(|| format!("m{}", c.to_module), |m| m.name.clone());
                out.item(
                    None,
                    format!("Cable c{} · {from} → {to}.{}", c.id, c.to_port.slug()),
                    format!("z{} attenuverter", zone.id),
                    ParamRef::Cable {
                        rack: rack_id,
                        zone: zone.id,
                        cable: c.id,
                    },
                );
            }
        }
    }

    fn rack_parameters(&self, project: &Project, rack_ref: RackRef, out: &mut Rows<'_, ParamRef>) {
        let Some(rack_obj) = project.rack_ref(rack_ref) else {
            return;
        };
        if let (RackRef::Rack(id), Some(patch)) = (rack_ref, rack_obj.voice_patch()) {
            self.voice_parameters(id, patch, out);
        }
        out.item(
            None,
            "Out · Gain".into(),
            format!(
                "{} output gain scale (multiplies fader & duck)",
                rack_obj.name
            ),
            ParamRef::Out {
                rack: rack_ref,
                param: OutParam::Gain,
            },
        );
        out.item(
            None,
            "Out · Pan".into(),
            format!("{} stereo balance", rack_obj.name),
            ParamRef::Out {
                rack: rack_ref,
                param: OutParam::Pan,
            },
        );
        if rack_obj.role().can_send() {
            for ret in project
                .racks
                .iter()
                .filter(|r| r.role() == RackRole::Return)
            {
                out.item(
                    Some(ret.id),
                    format!("Send → {}", ret.name),
                    format!("Automate send level to Return #{}", ret.id),
                    ParamRef::Send {
                        rack: rack_ref,
                        target: ret.id,
                    },
                );
            }
        }

        for source in &rack_obj.modulators {
            for &param in source.kind.params() {
                let target = ParamRef::RackMod {
                    rack: rack_ref,
                    modulator: source.id,
                    param,
                };
                out.item(
                    None,
                    format_mod_param(project, target),
                    format!("{} · {}", source.kind.label(), param.name()),
                    target,
                );
            }
        }
        for link in &rack_obj.mod_links {
            let target = ParamRef::RackModLink {
                rack: rack_ref,
                link: link.id,
            };
            out.item(
                None,
                format_mod_param(project, target),
                format!("Modulation amount · link #{}", link.id),
                target,
            );
        }
    }

    fn modulation_parameters(&self, project: &Project, out: &mut Rows<'_, ParamRef>) {
        if let Some(node) = self.modulation().and_then(|m| m.target_node) {
            match node {
                ModTargetNode::Rack(rack_ref) => self.rack_parameters(project, rack_ref, out),
                ModTargetNode::Effect(dev_id) => {
                    if let Some((_, dev)) = project.device(dev_id) {
                        for &ep in dev.params() {
                            out.item(
                                None,
                                ep.label().into(),
                                format!("{} · {}", dev.name, ep.name()),
                                ParamRef::Effect {
                                    device: dev_id,
                                    param: ep,
                                },
                            );
                        }
                    }
                }
                ModTargetNode::Macro(index) => {
                    out.item(
                        None,
                        format!("M{} Value", usize::from(index) + 1),
                        "Project Macro position (0..100%)".into(),
                        ParamRef::Macro { index },
                    );
                }
                ModTargetNode::Node(node_id) => {
                    if let Some(target_node) = project.node(node_id) {
                        for &np in target_node.body.supported_params() {
                            out.item(
                                None,
                                np.label().into(),
                                format!(
                                    "Score parameter · {} ({})",
                                    target_node.display_name(),
                                    np.slug()
                                ),
                                ParamRef::Node {
                                    node: node_id,
                                    param: np,
                                },
                            );
                        }
                    }
                }
                ModTargetNode::Lane(lane_id) => {
                    let lname = project.lane(lane_id).map_or("Lane", |l| l.name.as_str());
                    for &slot in VoiceSlotParam::ALL {
                        out.item(
                            None,
                            slot.label().into(),
                            format!("Voice slot on '{lname}' ({})", slot.slug()),
                            ParamRef::Lane {
                                lane: lane_id,
                                slot,
                            },
                        );
                    }
                }
                ModTargetNode::Placement(placement_id) => {
                    let pl_label = format_mod_node(project, ModTargetNode::Placement(placement_id));
                    for &slot in VoiceSlotParam::ALL {
                        out.item(
                            None,
                            slot.label().into(),
                            format!("Voice slot on placement '{pl_label}' ({})", slot.slug()),
                            ParamRef::Placement {
                                placement: placement_id,
                                slot,
                            },
                        );
                    }
                }
                ModTargetNode::Song => {
                    for &slot in ConductorSlotParam::ALL {
                        out.item(
                            None,
                            slot.label().into(),
                            format!("Song conductor ({})", slot.slug()),
                            ParamRef::Song { slot },
                        );
                    }
                }
                ModTargetNode::Section(sec_id) => {
                    let sname = project
                        .section(sec_id)
                        .map_or("Section", |s| s.name.as_str());
                    for &slot in ConductorSlotParam::ALL {
                        out.item(
                            None,
                            slot.label().into(),
                            format!("Section conductor on '{sname}' ({})", slot.slug()),
                            ParamRef::Section {
                                section: sec_id,
                                slot,
                            },
                        );
                    }
                }
            }
        }
    }

    fn bounce_sources(&self, project: &Project, out: &mut Rows<'_, Id>) {
        push_typed_nodes(project, NodeType::Notes, "Notes", |id, label, detail| {
            out.item(Some(id), label, detail, id);
        });
    }

    fn zone_racks(&self, project: &Project, out: &mut Rows<'_, Id>) {
        for r in project.voice_racks() {
            let zones = r.voice_patch().map_or(0, |p| p.zones.len());
            out.item(
                Some(r.id),
                r.name.clone(),
                format!("Rack ({zones}z) · #{}", r.id),
                r.id,
            );
        }
    }

    fn zones(&self, project: &Project, out: &mut Rows<'_, u16>) {
        if let Some(patch) = self
            .capture()
            .and_then(|c| c.zone_rack)
            .and_then(|id| project.voice_rack(id))
            .and_then(|r| r.voice_patch())
        {
            for z in &patch.zones {
                out.item(
                    None,
                    format!("z{} · {}", z.id, z.name),
                    format!(
                        "{}..{} (root {})",
                        note_name(z.low_midi),
                        note_name(z.high_midi),
                        note_name(z.root_midi)
                    ),
                    z.id,
                );
            }
        }
    }

    fn outputs(&self, project: &Project, out: &mut Rows<'_, RackRef>) {
        out.item(
            None,
            "Master".into(),
            "Route directly to Master Rack".into(),
            RackRef::Master,
        );
        for r in &project.racks {
            if r.role() == RackRole::Bus {
                out.item(
                    Some(r.id),
                    r.name.clone(),
                    format!(
                        "Bus Rack → {} · #{}",
                        rack_display_name(project, r.out.output),
                        r.id
                    ),
                    r.rack_ref(),
                );
            }
        }
    }
}
