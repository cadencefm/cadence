//! Authoring choices retain their typed identity while a sheet is open.
use super::*;
use crate::App;
use cadence_core::material::{NodeBody, SectionInstance};
use cadence_core::mixer::{OutParam, Rack};
use cadence_core::params::VoiceSlotParam;
use cadence_core::presets::PresetEntry;
use cadence_core::rack::RackPatch;

fn draft(project: &Project, kind: WorkflowKind) -> WorkflowDraft {
    WorkflowDraft::new(
        kind,
        project,
        WorkflowContext::default(),
        &PresetCatalog::empty(),
    )
}

fn select(draft: &mut WorkflowDraft, project: &Project, field: DraftField, choice: Choice) {
    draft.enter(project, field);
    let row = draft
        .choices(project, field)
        .iter()
        .position(|item| item.choice == choice)
        .unwrap_or_else(|| panic!("no candidate for {choice:?}"));
    assert!(draft.select_candidate_row(project, row));
    assert_eq!(draft.selected_choice(field), Some(choice));
}

#[test]
fn removed_references_never_accept_a_neighbor_or_a_create_row() {
    let song = Project::demo();
    let removed = Project::empty();
    use WorkflowKind::*;
    for (kind, field, choice) in [
        (
            Place,
            DraftField::Node,
            Choice::Node(RefChoice::Existing(1)),
        ),
        (
            Place,
            DraftField::Lane,
            Choice::Lane(RefChoice::Existing(1)),
        ),
        (Lane, DraftField::Rack, Choice::Rack(RefChoice::Existing(1))),
        (
            Section,
            DraftField::SectionHarmony,
            Choice::SectionHarmony(Some(2)),
        ),
        (
            BusRack,
            DraftField::RackOutput,
            Choice::RackOutput(RackRef::Rack(4)),
        ),
        (
            Effect,
            DraftField::EffectRack,
            Choice::EffectRack(RackRef::Rack(1)),
        ),
        (Send, DraftField::SendSource, Choice::SendSource(4)),
        (
            Send,
            DraftField::SendTarget,
            Choice::SendTarget(RefChoice::Existing(5)),
        ),
        (Duck, DraftField::DuckSource, Choice::DuckSource(3)),
        (
            Duck,
            DraftField::DuckTarget,
            Choice::DuckTarget(RackRef::Rack(4)),
        ),
        (
            Modulation,
            DraftField::ModNode,
            Choice::ModNode(RefChoice::Existing(7)),
        ),
        (
            Modulation,
            DraftField::ModTarget,
            Choice::ModTarget(ModTargetNode::Lane(1)),
        ),
        (
            Modulation,
            DraftField::ModParam,
            Choice::ModParam(ParamRef::Out {
                rack: RackRef::Rack(1),
                param: OutParam::Pan,
            }),
        ),
        (
            Bounce,
            DraftField::BounceScope,
            Choice::BounceScope(BounceScopeKind::Lane),
        ),
        (
            Bounce,
            DraftField::BounceTarget,
            Choice::BounceTarget(BounceTargetKind::ReplaceZone),
        ),
        (Bounce, DraftField::BounceLane, Choice::BounceLane(2)),
        (Bounce, DraftField::BounceNode, Choice::BounceNode(6)),
        (
            Bounce,
            DraftField::BounceZoneRack,
            Choice::BounceZoneRack(1),
        ),
        (Record, DraftField::BounceZone, Choice::BounceZone(1)),
    ] {
        let mut sheet = draft(&song, kind);
        select(&mut sheet, &song, field, choice.clone());
        sheet.enter(&removed, field);
        assert_eq!(sheet.selected_choice(field), Some(choice));
        assert!(sheet.view(&removed).selected.is_none(), "{field:?}");
        assert!(sheet.validate_field(&removed, field).is_err(), "{field:?}");
    }
}

#[test]
fn identically_named_owners_retain_their_parameter_kind_and_detect_incompatible_changes() {
    let mut song = Project::demo();
    song.racks[0].name = song.lanes[0].name.clone();
    let mut sheet = draft(&song, WorkflowKind::Modulation);
    let field = DraftField::ModTarget;
    select(
        &mut sheet,
        &song,
        field,
        Choice::ModTarget(ModTargetNode::Lane(1)),
    );
    sheet.input.query = song.lanes[0].name.clone();
    let visible = sheet.view(&song);
    let selected = visible.selected.unwrap();
    assert!(visible
        .candidates
        .iter()
        .enumerate()
        .any(|(i, c)| i != selected
            && c.id == visible.candidates[selected].id
            && c.label == visible.candidates[selected].label));
    let target = ParamRef::Lane {
        lane: 1,
        slot: VoiceSlotParam::Dynamics,
    };
    select(
        &mut sheet,
        &song,
        DraftField::ModParam,
        Choice::ModParam(target),
    );
    song.lanes.reverse();
    assert!(
        matches!(sheet.plan(&song).unwrap(), WorkflowPlan::Modulation {target: chosen, ..} if chosen == target)
    );
    song.lanes.retain(|lane| lane.id != 1);
    assert!(sheet.choices(&song, DraftField::ModParam).is_empty());
    assert!(sheet.plan(&song).is_err());

    let mut song = Project::demo();
    let mut send = draft(&song, WorkflowKind::Send);
    select(
        &mut send,
        &song,
        DraftField::SendSource,
        Choice::SendSource(1),
    );
    song.racks[0] = Rack::return_rack(1, "Saw");
    assert!(send.plan(&song).is_err());
    let mut bounce = draft(&song, WorkflowKind::Bounce);
    select(
        &mut bounce,
        &song,
        DraftField::BounceScope,
        Choice::BounceScope(BounceScopeKind::Node),
    );
    select(
        &mut bounce,
        &song,
        DraftField::BounceNode,
        Choice::BounceNode(6),
    );
    song.node_mut(6).unwrap().body = NodeBody::Rhythm { steps: vec![true] };
    assert!(bounce.plan(&song).is_err());
}

#[test]
fn reselecting_an_owner_does_not_replace_a_missing_parameter_or_zone() {
    let mut song = Project::demo();
    let rack = RackRef::Rack(1);
    let mut sheet = draft(&song, WorkflowKind::Modulation);
    let target = ParamRef::Send { rack, target: 5 };
    select(
        &mut sheet,
        &song,
        DraftField::ModParam,
        Choice::ModParam(target),
    );
    song.racks.retain(|r| r.id != 5);
    select(
        &mut sheet,
        &song,
        DraftField::ModTarget,
        Choice::ModTarget(ModTargetNode::Rack(rack)),
    );
    assert!(sheet.plan(&song).is_err());
    sheet.enter(&song, DraftField::ModParam);
    sheet.move_choice(&song, 1);
    assert_eq!(sheet.view(&song).selected, Some(0));

    let mut sheet = draft(&song, WorkflowKind::Record);
    select(
        &mut sheet,
        &song,
        DraftField::BounceTarget,
        Choice::BounceTarget(BounceTargetKind::ReplaceZone),
    );
    let patch = song.rack_mut(1).unwrap().voice_patch_mut().unwrap();
    let old_id = patch.first_zone().id();
    patch.reid_zone(old_id, 2).unwrap();
    select(
        &mut sheet,
        &song,
        DraftField::BounceZoneRack,
        Choice::BounceZoneRack(1),
    );
    assert!(sheet.plan(&song).is_err());
    select(
        &mut sheet,
        &song,
        DraftField::BounceZone,
        Choice::BounceZone(2),
    );
    assert!(sheet.plan(&song).is_ok());
}

#[test]
fn duplicate_preset_labels_select_exact_ids_in_every_sound_picker() {
    let song = Project::empty();
    let entries = ["first", "second"].map(|id| PresetEntry {
        id: id.into(),
        name: "Chime".into(),
        category: Some("Kit".into()),
        path: format!("/virtual/{id}.json").into(),
        patch: RackPatch::default_synth_kit(),
    });
    let presets = PresetCatalog::from_entries(vec![], entries.into(), vec![]);
    for (template, field, choice) in [
        (
            RackTemplate::Synth,
            DraftField::Preset,
            Choice::Preset(Some("second".into())),
        ),
        (
            RackTemplate::Sampler,
            DraftField::Sample,
            Choice::Sample(SamplerSourceChoice::Preset("second".into())),
        ),
        (
            RackTemplate::Kit,
            DraftField::KitSource,
            Choice::KitSource(KitSourceChoice::Preset("second".into())),
        ),
    ] {
        let mut sheet = WorkflowDraft::new(
            WorkflowKind::Rack,
            &song,
            WorkflowContext::default(),
            &presets,
        );
        sheet.set_choice(&song, Choice::RackTemplate(template));
        select(&mut sheet, &song, field, choice);
        sheet.form.sound_mut().unwrap().rack_presets.reverse();
        let view = sheet.view(&song);
        assert!(view.candidates[view.selected.unwrap()]
            .detail
            .starts_with("second"));
        assert!(
            matches!(sheet.plan(&song).unwrap(), WorkflowPlan::Rack(RackSpec{sound: SoundChoice::Preset(id),..}) if id == "second")
        );
        sheet
            .form
            .sound_mut()
            .unwrap()
            .rack_presets
            .retain(|p| p.id != "second");
        assert!(sheet.plan(&song).is_err());
        if field == DraftField::Preset {
            let audition = KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE);
            assert_eq!(sheet.handle_key(&song, audition), WorkflowOutcome::Continue);
            assert!(sheet.input.error.is_some());
        }
    }
}

#[test]
fn edit_sheets_retain_the_original_visit_slot_and_exact_values() {
    let mut song = Project::demo();
    song.instances[1] = SectionInstance::new(2, 1, 64);
    let conductor = &mut song.sections[0].conductor;
    conductor.tempo = Some(133.3456789);
    conductor.feel = Some(0.163789);
    let visit = WorkflowDraft::new(
        WorkflowKind::EditSection(1),
        &song,
        WorkflowContext {
            arrange_step: 80,
            ..Default::default()
        },
        &PresetCatalog::empty(),
    );
    song.instances[1].start_step = 128;
    song.instances[0].start_step = 64;
    let WorkflowPlan::Section {
        instance,
        conductor,
        ..
    } = visit.plan(&song).unwrap()
    else {
        panic!()
    };
    assert_eq!(instance, Some(2));
    assert_eq!(conductor, song.sections[0].conductor);
    song.instances.pop();
    assert!(visit.plan(&song).is_err());

    let slot = draft(&song, WorkflowKind::EditLaunchable { lane: 1, node: 1 });
    song.lanes[0].launch.reverse();
    assert!(slot.plan(&song).is_ok());
    song.lanes[0].launch.retain(|entry| entry.node != 1);
    assert!(slot.plan(&song).is_err());

    song.ducks[0].set_depth(0.753456).unwrap();
    song.ducks[0].set_recovery_ms(148.375).unwrap();
    let WorkflowPlan::Duck {
        depth, recovery_ms, ..
    } = draft(&song, WorkflowKind::EditDuck(1)).plan(&song).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (depth, recovery_ms),
        (song.ducks[0].depth(), song.ducks[0].recovery_ms())
    );
}

fn session() -> App {
    App::new_in_memory(Project::demo(), "studio.json".into()).unwrap()
}

#[test]
fn a_send_uses_the_same_amount_and_undo_in_a_sheet_and_a_command() {
    let mut sheet = session();
    let mut direct = session();
    sheet
        .studio(crate::StudioCommand::OpenRack(RackRef::Rack(4)))
        .unwrap();
    sheet
        .studio(crate::StudioCommand::Workflow(WorkflowKind::Send))
        .unwrap();
    sheet
        .press_keys([
            "Enter",
            "Enter",
            "1",
            "2",
            ".",
            "3",
            "4",
            "%",
            "Shift+Tab",
            "Enter",
            "Ctrl+Enter",
        ])
        .unwrap();
    let amount = 0.1234;
    direct
        .author(crate::RackOp::SetRackSend {
            rack: 4,
            target: 5,
            amount: Some(amount),
        })
        .unwrap();
    assert_eq!(sheet.document().project(), direct.document().project());
    assert_eq!(sheet.document().revision(), 1);
    sheet
        .studio(crate::StudioCommand::Workflow(WorkflowKind::Send))
        .unwrap();
    sheet.press_keys(["Ctrl+Enter"]).unwrap();
    assert_eq!(sheet.document().revision(), 1);
    sheet.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(sheet.document().project(), &Project::demo());
}

#[test]
fn direct_and_sheet_modulation_materialize_a_missing_macro_in_one_edit() {
    let target = ParamRef::Macro { index: 3 };
    let mut sheet = session();
    let mut direct = session();
    sheet.view(crate::ViewOp::SelectNode { node: 7 }).unwrap();
    crate::pointer::choose_petal(
        &mut sheet,
        crate::RadialTarget::FocusedParam { address: target },
        |cmd| matches!(cmd,crate::RadialCommand::AttachModulation{address,..} if *address==target),
    );
    sheet.press_keys(["Ctrl+Enter"]).unwrap();
    assert!(sheet.document().project().macro_control(3).is_some());
    let name = sheet
        .document()
        .project()
        .modulations
        .last()
        .unwrap()
        .name
        .clone();
    direct
        .author(crate::ParamOp::AddModulation {
            name,
            target,
            node: 7,
        })
        .unwrap();
    assert_eq!(direct.document().project(), sheet.document().project());
    for app in [&mut direct, &mut sheet] {
        assert_eq!(app.document().revision(), 1);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &Project::demo());
    }
    assert!(direct
        .author(crate::ParamOp::AddModulation {
            name: "Invalid".into(),
            target,
            node: 1
        })
        .is_err());
    assert!(direct.document().project().macro_control(3).is_none());
}

#[test]
fn every_insert_choice_matches_the_direct_effect_on_a_return() {
    let song = Project::demo();
    let choices = draft(&song, WorkflowKind::Effect).choices(&song, DraftField::EffectKind);
    assert_eq!(choices.len(), EffectKindTag::ALL.len());
    for row in choices {
        let Choice::EffectKind(kind) = row.choice else {
            panic!()
        };
        let mut sheet = session();
        let mut direct = session();
        let rack = RackRef::Rack(5);
        sheet.studio(crate::StudioCommand::OpenRack(rack)).unwrap();
        sheet
            .studio(crate::StudioCommand::Workflow(WorkflowKind::Effect))
            .unwrap();
        sheet
            .press_keys([row.view.key.unwrap().to_string(), "Ctrl+Enter".into()])
            .unwrap();
        direct
            .author(crate::RackOp::AddEffect { rack, kind })
            .unwrap();
        assert_eq!(
            sheet.document().project(),
            direct.document().project(),
            "{kind:?}"
        );
        assert_eq!(sheet.document().revision(), 1);
    }
}

#[test]
fn a_lane_keeps_near_unity_dynamics_and_signed_transposition() {
    let mut sheet = session();
    let mut direct = session();
    sheet
        .studio(crate::StudioCommand::OpenRack(RackRef::Rack(1)))
        .unwrap();
    sheet
        .studio(crate::StudioCommand::Workflow(WorkflowKind::Lane))
        .unwrap();
    sheet
        .press_keys([
            "Enter",
            "Enter",
            "-",
            "1",
            "2",
            "Enter",
            "0",
            ".",
            "9",
            "9",
            "9",
            "9",
            "9",
            "Ctrl+Enter",
        ])
        .unwrap();
    let lane = sheet.document().project().lanes.last().unwrap();
    direct
        .author(crate::ScoreEdit::CreateLane {
            name: lane.name.clone(),
            rack: 1,
        })
        .unwrap();
    direct
        .author(crate::ScoreEdit::UpdateLane {
            lane: lane.id,
            rack: None,
            voice: Some(crate::VoiceSlots {
                transpose: Some(-12),
                dynamics: Some(0.99999),
                feel: None,
            }),
        })
        .unwrap();
    assert_eq!(sheet.document().project(), direct.document().project());
    assert_eq!(sheet.document().revision(), 1);
}

#[test]
fn changing_a_launch_offset_preserves_its_section_clock() {
    let mut song = Project::demo();
    let lane = &mut song.lanes[0];
    let slot = &mut lane.launch[0];
    slot.phase = PhaseMode::Section;
    let kind = WorkflowKind::EditLaunchable {
        lane: lane.id,
        node: slot.node,
    };
    let mut menu = draft(&song, kind);
    menu.form.placement_mut().unwrap().offset = "3".to_owned();
    let WorkflowPlan::EditLaunchable { entry, .. } = menu.plan(&song).unwrap() else {
        panic!()
    };
    assert_eq!((entry.phase, entry.offset_steps), (PhaseMode::Section, 3));
    let mut placed = draft(&song, WorkflowKind::Place);
    placed.form.placement_mut().unwrap().phase = PhaseMode::Section;
    assert!(placed
        .selected_index(DraftField::Phase, &placed.choices(&song, DraftField::Phase))
        .is_none());
}
