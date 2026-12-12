//! A picker owns the association between a form slot and its selectable values.
//! Each row builder accepts only the value type stored by that field.
use super::{
    BounceActionChoice, BounceScopeKind, BounceTargetKind, DraftCandidate, DraftField, Id,
    KitSourceChoice, ModTargetNode, ParamRef, PhaseMode, Project, RackRef, RackRole, RackTemplate,
    RecordActionChoice, RefChoice, SamplerSourceChoice, WorkflowDraft, WorkflowKind,
};
mod capture;
mod mixer;
mod modulation;
mod score;
mod sound;
use crate::drafts::DraftInput;
use crate::recording::RecordingMode;
use cadence_core::material::{NodeType, ValueUnit};
use cadence_core::mixer::EffectKindTag;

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

            pub(super) fn store(&mut self, choice: Choice) -> Option<(DraftField, bool)> {
                Some(match choice {
                    $( Choice::$req(value) => {
                        let slot = &mut (*self.form.$rw()?)$(.$rs)?;
                        let changed = *slot != value;
                        *slot = value;
                        (DraftField::$req, changed)
                    } )*
                    $( Choice::$opt(value) => {
                        let slot = &mut self.form.$ow()?.$os;
                        let changed = *slot != Some(value);
                        *slot = Some(value);
                        (DraftField::$opt, changed)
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
        EffectKind(EffectKindTag): Choice, mixer/mixer_mut.effect_kind => effect_kinds;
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
        let is_visible = crate::workspace::is_bank_material(n, &counts);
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
}
