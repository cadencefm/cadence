//! Repeat a key over one row of a scrolled Bank and keep acting on that row.
use super::*;

fn move_to(app: &mut App, pointer: &mut PointerController, [x, y]: [f32; 2]) {
    let (frame, dl) = render_frame(app);
    let mods = PointerMods::default();
    pointer.handle_event_at(
        Instant::now(),
        PointerEvent::Move { x, y, mods },
        app,
        &frame,
        dl.hits(),
    );
}

/// A Bank scrolled down to its last phrase and last lane.
fn scrolled_bank() -> App {
    let mut app = demo_app("bank_keys");
    let last_lane = app.project().lanes.len() - 1;
    app.select_bank_slot(last_lane, 0);
    let last = app.visible_nodes().last().unwrap().id;
    app.apply(Action::SelectNode { node: last }).unwrap();
    app.open_deck(DeckKind::Bank).unwrap();
    let viewport = cadence_gui::display::Rect::new(0.0, 0.0, VIEWPORT_W, VIEWPORT_H);
    cadence_gui::layout::apply_pane_metrics(&mut app, viewport);
    app
}

fn rows(app: &mut App, pick: impl Fn(&BankHit) -> bool) -> Vec<(BankHit, [f32; 2])> {
    let (_, dl) = render_frame(app);
    let hits: Vec<_> = dl
        .hits()
        .entries()
        .iter()
        .filter_map(|region| match region.target {
            HitTarget::Bank(hit) if pick(&hit) => Some(hit),
            _ => None,
        })
        .collect();
    hits.into_iter()
        .map(|hit| (hit, visible_hit_point(&dl, HitTarget::Bank(hit))))
        .collect()
}

#[test]
fn a_key_over_a_scrolled_bank_row_keeps_that_row_under_the_pointer() {
    type Pick = fn(&BankHit) -> bool;
    let phrase: Pick = |hit| matches!(hit, BankHit::MaterialRow(_));
    let slot: Pick = |hit| matches!(hit, BankHit::LaunchSlot { .. });
    for pick in [phrase, slot] {
        let shown = rows(&mut scrolled_bank(), pick);
        let rows = [shown[0], shown[shown.len() - 1]];
        for ((row, at), click) in rows.into_iter().flat_map(|r| [(r, false), (r, true)]) {
            let mut app = scrolled_bank();
            let mut pointer = PointerController::new();
            move_to(&mut app, &mut pointer, at);
            let object = app.hover_context().entity;
            assert!(object.is_some(), "{row:?}");
            if click {
                let (frame, dl) = render_frame(&app);
                click_target(&mut pointer, &mut app, &frame, &dl, HitTarget::Bank(row));
            } else {
                app.press_keys(["s"]).unwrap();
            }
            move_to(&mut app, &mut pointer, at);
            assert_eq!(app.hover_context().entity, object, "{row:?} click {click}");
        }
    }
}
