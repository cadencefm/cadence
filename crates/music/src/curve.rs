//! How a curve is read between the points written on it.

cadence_notation::define_choice_enum! {
    /// How a curve is read between two of its points: held at the earlier one until the
    /// later arrives, or moving evenly from one to the other.
    #[derive(Default)]
    pub enum ValueMode {
        #[default]
        Hold => ("hold", "HOLD"),
        Ramp => ("ramp", "RAMP"),
    }
}

impl ValueMode {
    /// The other way of reading.
    pub fn toggle(self) -> Self {
        self.cycle(1)
    }
}

#[cfg(test)]
mod tests {
    use super::ValueMode;

    #[test]
    fn a_curve_is_held_or_ramped_and_toggles_between_the_two() {
        assert_eq!(ValueMode::default(), ValueMode::Hold);
        assert_eq!(ValueMode::Hold.toggle(), ValueMode::Ramp);
        assert_eq!(ValueMode::Ramp.toggle(), ValueMode::Hold);
        assert_eq!(ValueMode::parse("ramp"), Some(ValueMode::Ramp));
        assert_eq!(ValueMode::Hold.label(), "HOLD");
    }
}
