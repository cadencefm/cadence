//! The groove bank's file: the patterns a song's filters follow, each in its slot.

use crate::json;
use crate::place::{a, At, Placed};
use crate::text::Text;
use cadence_model::store::{Fault, Kind};
use cadence_sound::filter_grooves::{FilterGroove, GrooveBank, GrooveSlot, StepsPerBar};
use serde::{Deserialize, Serialize};

/// The format a groove bank's file is written in. A file in another is not read.
pub const FORMAT: u32 = 2;

/// The most bytes a groove bank's file holds.
pub const MAX_BYTES: u64 = 512 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    grooves: Vec<GrooveDto>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GrooveDto {
    slot: u8,
    name: Text<80>,
    category: Text<40>,
    steps_per_bar: u8,
    /// Whether a step's level is reached gradually.
    #[serde(default, skip_serializing_if = "json::is_false")]
    smooth: bool,
    /// Each 0 for a rest, or the level it triggers at.
    steps: Vec<u8>,
}

impl From<&FilterGroove> for GrooveDto {
    fn from(groove: &FilterGroove) -> Self {
        Self {
            slot: groove.slot().get(),
            name: groove.name().into(),
            category: groove.category().into(),
            steps_per_bar: groove.steps_per_bar().get(),
            smooth: groove.is_smooth(),
            steps: groove.steps().to_vec(),
        }
    }
}

impl GrooveDto {
    fn read(&self, at: &At<'_>) -> Result<FilterGroove, Fault> {
        let slot = a(
            Kind::GrooveSlot,
            GrooveSlot::new(self.slot),
            &at.key("slot"),
        )?;
        let per_bar = StepsPerBar::new(self.steps_per_bar);
        let per_bar = a(Kind::StepsPerBar, per_bar, &at.key("steps_per_bar"))?;
        let name = self.name.read(&at.key("name"))?;
        let category = self.category.read(&at.key("category"))?;
        let steps = self.steps.clone();
        FilterGroove::new(slot, name, category, per_bar, self.smooth, steps).at(&at.key("steps"))
    }
}

/// The groove bank the bytes of a groove bank's file hold.
pub fn decode(bytes: &[u8]) -> Result<GrooveBank, Fault> {
    let file: File = json::read(bytes, FORMAT)?;
    let listed = At::ROOT.key("grooves");
    let grooves = listed.each(&file.grooves, GrooveDto::read)?;
    GrooveBank::new(grooves).at(&listed)
}

/// A groove bank as the bytes of its file, its grooves in the order of their slots.
pub fn encode(bank: &GrooveBank) -> Vec<u8> {
    json::write(&File {
        format: FORMAT,
        grooves: bank.grooves().iter().map(GrooveDto::from).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_model::store::{Place, Why};
    use cadence_notation::name;
    use cadence_sound::filter_grooves::Refused;

    fn groove(slot: u8, per_bar: u8, smooth: bool, steps: &[u8]) -> FilterGroove {
        let slot = GrooveSlot::new(slot).unwrap();
        let per_bar = StepsPerBar::new(per_bar).unwrap();
        let (name, category) = (name!("Offbeat House"), name!("Pulses"));
        FilterGroove::new(slot, name, category, per_bar, smooth, steps.to_vec()).unwrap()
    }

    fn fault(json: &str) -> (String, Why) {
        let fault = decode(json.as_bytes()).unwrap_err();
        (crate::place::dotted(&fault.at), fault.why)
    }

    #[test]
    fn a_bank_reads_back_as_it_was_written() {
        let grooves = [
            groove(7, 32, true, &[127, 0, 64]),
            groove(0, 16, false, &[48, 0, 124, 0, 0, 0, 118, 0]),
            groove(127, 8, false, &[1]),
        ];
        let bank = GrooveBank::new(grooves).unwrap();
        let bytes = encode(&bank);
        assert_eq!(decode(&bytes), Ok(bank));
        assert_eq!(
            decode(&encode(&GrooveBank::empty())),
            Ok(GrooveBank::empty())
        );

        // In the order of their slots, a switch said only when it is on.
        let text = String::from_utf8(bytes).unwrap();
        let slots = ["\"slot\": 0,", "\"slot\": 7,", "\"slot\": 127,"];
        let found = slots.map(|slot| text.find(slot).unwrap());
        assert!(found.is_sorted(), "{text}");
        assert!(text.contains("\"steps\": [48, 0, 124, 0, 0, 0, 118, 0]"));
        assert_eq!(text.matches("\"smooth\": true").count(), 1);
        assert_eq!(text.matches("\"smooth\"").count(), 1);
    }

    #[test]
    fn whatever_is_wrong_with_a_value_of_a_bank_is_found_at_it() {
        let grooves = [
            groove(7, 32, true, &[127, 0, 64]),
            groove(0, 16, false, &[48, 0]),
        ];
        let bank = GrooveBank::new(grooves).unwrap();
        // A slot another groove has is refused by the bank, as a whole.
        let whole = |held: &Place, why: &Why| {
            let named = crate::sweep::named(held);
            matches!((named, why), (Some("grooves"), Why::Grooves(_)))
        };
        crate::sweep::sweep(&encode(&bank), decode, whole);
    }

    #[test]
    fn only_a_file_in_this_format_is_read() {
        let (at, why) = fault(r#"{"version": 1, "format": 1, "grooves": []}"#);
        assert_eq!((at.as_str(), why), ("format", Why::Version(1)));
        let (at, why) = fault(r#"{"format": 2, "groves": []}"#);
        assert_eq!((at.as_str(), why), ("groves", Why::Unknown));
    }

    #[test]
    fn what_is_wrong_with_a_groove_is_found_where_it_is_written() {
        let with = |groove: &str| format!(r#"{{"format": 2, "grooves": [{groove}]}}"#);
        let named = r#""name": "A", "category": "B""#;

        let slot = with(&format!(
            r#"{{"slot": 128, {named}, "steps_per_bar": 16, "steps": [1]}}"#
        ));
        assert_eq!(
            fault(&slot),
            ("grooves[0].slot".into(), Why::Not(Kind::GrooveSlot))
        );
        let per_bar = with(&format!(
            r#"{{"slot": 1, {named}, "steps_per_bar": 12, "steps": [1]}}"#
        ));
        assert_eq!(
            fault(&per_bar),
            (
                "grooves[0].steps_per_bar".into(),
                Why::Not(Kind::StepsPerBar)
            )
        );
        let loud = with(&format!(
            r#"{{"slot": 1, {named}, "steps_per_bar": 16, "steps": [1, 128]}}"#
        ));
        assert_eq!(
            fault(&loud),
            ("grooves[0].steps".into(), Why::Grooves(Refused::Level(1)))
        );
        let none = with(&format!(
            r#"{{"slot": 1, {named}, "steps_per_bar": 16, "steps": []}}"#
        ));
        assert_eq!(
            fault(&none),
            ("grooves[0].steps".into(), Why::Grooves(Refused::Steps(0)))
        );

        let one = format!(r#"{{"slot": 3, {named}, "steps_per_bar": 16, "steps": [1]}}"#);
        let twice = with(&format!("{one}, {one}"));
        let slot = GrooveSlot::new(3).unwrap();
        assert_eq!(
            fault(&twice),
            ("grooves".into(), Why::Grooves(Refused::SlotTwice(slot)))
        );
    }
}
