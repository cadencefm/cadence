//! Channel destinations, bus roles, sends and insert choices.
use super::{EffectKindTag, Id, Project, RackRef, RackRole, RefChoice, Rows, WorkflowDraft};
use crate::drafts::workflow_view::rack_display_name;
use cadence_core::mixer::MAX_CHAIN_EFFECTS;

impl WorkflowDraft {
    pub(super) fn rack_roles(&self, _project: &Project, out: &mut Rows<'_, RackRole>) {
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

    pub(super) fn effect_kinds(&self, _project: &Project, out: &mut Rows<'_, EffectKindTag>) {
        use EffectKindTag::*;
        for (key, kind) in [
            ('e', Eq),
            ('f', Filter),
            ('c', Compressor),
            ('l', Limiter),
            ('d', Drive),
            ('t', Delay),
            ('h', Chorus),
            ('r', Reverb),
        ] {
            out.shortcut(
                key,
                kind.label(),
                crate::controller::dispatch::effect_description(kind),
                kind,
            );
        }
    }

    pub(super) fn all_racks(&self, project: &Project, out: &mut Rows<'_, RackRef>) {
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

    pub(super) fn send_sources(&self, project: &Project, out: &mut Rows<'_, Id>) {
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

    pub(super) fn returns(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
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

    pub(super) fn outputs(&self, project: &Project, out: &mut Rows<'_, RackRef>) {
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
