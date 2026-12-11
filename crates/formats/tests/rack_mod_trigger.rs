use cadence_formats::dto::{project::EditDto, RackRefDto};
#[test]
fn trigger_update_preserves_omitted_set_and_clear() {
    for trigger_lane in [None, Some(Some(1)), Some(None)] {
        let edit = EditDto::UpdateRackModulator {
            rack: RackRefDto::Master,
            modulator: 1,
            name: None,
            bypassed: None,
            trigger_lane,
        };
        let json = serde_json::to_string(&edit).unwrap();
        let EditDto::UpdateRackModulator {
            trigger_lane: read, ..
        } = serde_json::from_str::<EditDto>(&json).unwrap()
        else {
            panic!()
        };
        assert_eq!(trigger_lane, read);
    }
}
