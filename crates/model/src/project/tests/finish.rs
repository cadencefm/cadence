//! Finishing a draft takes away, in one pass, every node with no name that nothing reads,
//! and with each what moved it.

use super::*;
use crate::material::transform::NodeParam;

/// The song with `chain` stages, each a shift of one named curve and moved by the next:
/// the first, which an item plays through a lift of the notes, moves the lift. Taking the
/// item away leaves the lift unread, and with it each stage in turn.
fn chained(chain: u64) -> (Project, Edit) {
    let base = id!(NodeId(5));
    let lift = id!(NodeId(6));
    let stage = |at: u64| NodeId::new(7 + at).unwrap();
    let moving = |number: u64, node, param, by| -> Edit {
        let moving = Modulation {
            id: ModulationId::new(number).unwrap(),
            name: name!("Rise"),
            target: Address::Node { node, param }.into(),
            node: by,
        };
        modulation::Edit::Add(moving).into()
    };
    let shape = curve(ValueUnit::Normalized, ValueMode::Hold, 4, 0.5);
    let mut edits = vec![
        add(named(base, name!("Base"), shape)),
        add(unnamed(
            lift,
            apply(Transform::Transpose { semitones: 0 }, NOTES),
        )),
        write(SheetRef::Song, plays(2, 96, lift)),
        moving(1, lift, NodeParam::Transpose, stage(0)),
    ];
    for at in 0..=chain {
        let shift = apply(Transform::Shift { steps: 0 }, base);
        edits.push(add(unnamed(stage(at), shift)));
    }
    for at in 0..chain {
        edits.push(moving(
            2 + at,
            stage(at),
            NodeParam::ShiftSteps,
            stage(at + 1),
        ));
    }
    let song = song().edited(edits).unwrap();
    let take = arrangement::Edit::RemoveItem(ItemId::new(2).unwrap()).into();
    (song, take)
}

/// What finishing the song with the change made takes away, and the work it counts.
fn finished(song: &Project, edit: Edit) -> (Project, Tally) {
    let mut draft = song.draft();
    draft.apply(edit).unwrap();
    let mut tally = Tally::default();
    let project = draft.finish_counting(&mut tally).unwrap();
    (project, tally)
}

#[test]
fn a_chain_of_modulations_reading_what_nothing_else_reads_goes_at_once() {
    for chain in [1, 16, 64] {
        let (song, take) = chained(chain);
        let held = song.nodes().len();
        let (project, tally) = finished(&song, take);
        // The lift, and each of the chain's stages and the one past its end.
        assert_eq!(tally.dropped, chain as usize + 2);
        assert_eq!(project.nodes().len(), held - tally.dropped);
        assert_eq!(project.modulations().iter().count(), 0);
        assert_eq!(project.draft().finish().as_ref(), Ok(&project));
    }
}

#[test]
fn finishing_counts_each_reading_once_and_lowers_no_more_than_it_counted() {
    for chain in [1, 16, 64] {
        let (song, take) = chained(chain);
        let mut draft = song.draft();
        draft.apply(take).unwrap();
        let readings = draft.parts().readers().count();
        let mut tally = Tally::default();
        draft.finish_counting(&mut tally).unwrap();
        assert_eq!(tally.counted, readings);
        // Every reading of a node that goes, and of what moved it, is lowered once.
        assert!(tally.lowered <= readings, "{} of {readings}", tally.lowered);
        assert!(tally.lowered >= tally.dropped - 1);
    }
}
