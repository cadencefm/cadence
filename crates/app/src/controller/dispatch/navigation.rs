//! Resolve named destinations after command routing and preview policy.
use crate::layout::{Deck, Target};
use crate::*;

/// Open the lens requested by the keyboard, a menu, a pointer or the host.
pub(super) fn open_deck(app: &mut App, kind: DeckKind) -> Result<Outcome> {
    match kind {
        DeckKind::Arrange => app.go_to_deck(app.workspace_deck(Workspace::Arrange))?,
        DeckKind::Pattern => app.present_material()?,
        DeckKind::Mixer => {
            let target = Target::Rack(app.rack_for_navigation()?);
            app.go_to_deck(Deck::new(DeckKind::Mixer, target))?;
        }
        DeckKind::Rack => {
            Action::SelectRack {
                rack: app.rack_for_navigation()?,
            }
            .execute(app)?;
        }
        DeckKind::Effect => {
            let Target::Effect(id) = app.live_target_for_kind(kind) else {
                anyhow::bail!("No effect to open");
            };
            Action::SelectEffect { device: id }.execute(app)?;
        }
        DeckKind::Orbit => app.open_orbit(None),
        DeckKind::Sample => return app.open_sample_deck(),
        DeckKind::Output => return Action::SetMonitor { visible: true }.execute(app),
        DeckKind::Take => {
            app.go_to_deck(Deck::song(kind))?;
            app.move_take_cursor(app.takes().cursor_bar);
        }
        DeckKind::Graph | DeckKind::Midi | DeckKind::Bank | DeckKind::Macros => {
            app.go_to_deck(Deck::song(kind))?;
        }
    }
    app.normalize_focus();
    Ok(Outcome::default())
}

pub(super) fn select_node(app: &mut App, id: Id) -> Result<Outcome> {
    ensure!(app.node(id).is_some(), "Node missing");
    let prev_node = app.selected_node();
    app.visit_deck(Deck::new(DeckKind::Pattern, Target::Node(id)), |app| {
        app.suspend_follow()
    })?;
    app.editor.inspect_definition();
    app.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
    Ok(Outcome::default())
}

pub(super) fn select_placement(app: &mut App, id: Id) -> Result<Outcome> {
    let lane = app.set_placement_context(id)?;
    app.set_score_inline(crate::layout::ScoreInlineFocus::Placement(id));
    app.focus_score_material(lane, app.arrange_ui().step)?;
    Ok(Outcome::default())
}

pub(super) fn open_rack(app: &mut App, rack: RackRef) -> Result<Outcome> {
    let rack_obj = app.rack_ref(rack).context("Rack missing")?;
    let name = rack_obj.name.clone();
    let is_voice = rack_obj.role().is_voice();
    let role_label = rack_obj.role().label();
    let prev = match app.detail() {
        Detail::Rack(cur) => cur,
        _ => app.selected_rack(),
    };
    let switched = prev != rack;
    app.visit_deck(Deck::new(DeckKind::Rack, Target::Rack(rack)), |app| {
        app.set_selected_rack(rack)
    })?;
    app.set_rack_chain_focus(rack, RackChainFocus::Overview);
    if switched {
        app.set_control_cursor(0);
    }
    app.set_status(if is_voice {
        format!("Rack '{name}'")
    } else {
        format!("{role_label} Rack '{name}'")
    });
    Ok(Outcome::default())
}

pub(super) fn open_effect(app: &mut App, device: Id) -> Result<Outcome> {
    let (owner, eff) = app.effect(device).context("Effect missing")?;
    let name = eff.name.clone();
    app.visit_deck(Deck::new(DeckKind::Effect, Target::Effect(device)), |app| {
        app.set_selected_rack(owner)
    })?;
    app.set_control_cursor(0);
    app.set_status(format!("Effect '{name}'"));
    Ok(Outcome::default())
}

pub(super) fn open_lane_in_score(app: &mut App, lane: Id) -> Result<Outcome> {
    app.lane(lane).context("Lane missing")?;
    app.visit_deck(app.workspace_deck(Workspace::Arrange), |app| {
        app.select_lane(Some(lane))
    })?;
    app.select_at_cursor();
    Ok(Outcome::default())
}

pub(super) fn open_lane(app: &mut App, id: Id) -> Result<Outcome> {
    let (lane_name, rack_id, rack_name, first_node) = {
        let lane = app.lane(id).context("Lane missing")?;
        let node = lane
            .launch
            .first()
            .map(|l| l.node)
            .or_else(|| lane.placements.first().map(|p| p.node));
        let rack_name = app
            .rack(lane.rack)
            .map_or_else(|| "Unassigned".to_string(), |r| r.name.clone());
        (lane.name.clone(), lane.rack, rack_name, node)
    };
    let prev_node = app.selected_node();
    let rack = RackRef::Rack(rack_id);
    app.visit_deck(Deck::new(DeckKind::Rack, Target::Rack(rack)), |app| {
        app.suspend_follow();
        app.select_lane(Some(id));
        app.set_selected_rack(rack);
        if let Some(node) = first_node {
            app.choose_node(Some(node));
            app.sync_pattern_pitch_for_switched_node(prev_node, EditScope::Definition);
        }
        app.editor.repair_score_event(app.playback.document());
        app.set_score_inline(crate::layout::ScoreInlineFocus::Lane(id));
    })?;
    app.set_control_cursor(0);
    app.set_status(format!("Lane '{lane_name}' · Sound Rack '{rack_name}'"));
    Ok(Outcome::default())
}
