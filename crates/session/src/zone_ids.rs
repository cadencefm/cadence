//! A cursor over a rack's zone identities that never gives one twice, even after the
//! zone that had it is gone.

/// Rack-local allocation cursor. A transaction can reserve several IDs before
/// publishing a patch. Observing a smaller patch never makes old IDs available.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZoneIds {
    highest: Option<ZoneId>,
}

impl ZoneIds {
    pub fn observe(&mut self, patch: &RackPatch) {
        let seen = patch.zones.iter().map(|zone| zone.id).max();
        self.highest = self.highest.max(seen);
    }

    pub fn allocate(&mut self) -> Result<ZoneId> {
        let next = ZoneId::after(self.highest).context("Zone identity space exhausted")?;
        self.highest = Some(next);
        Ok(next)
    }
}
