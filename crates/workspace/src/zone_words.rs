//! Which zone typed text names: `z3`, `3`, a name, part of a name, or a place counted
//! from one.

pub fn clamp_zone_index(&self, index: usize) -> usize {
    if self.zones.is_empty() {
        0
    } else {
        index.min(self.zones.len() - 1)
    }
}

fn parse_z_prefixed_zone_id(&self, trimmed: &str) -> Option<ZoneId> {
    let rest = trimmed
        .strip_prefix('z')
        .or_else(|| trimmed.strip_prefix('Z'))?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = ZoneId::new(rest.parse().ok()?)?;
    self.zone(id).map(|_| id)
}

fn find_zone_index_by_name(&self, trimmed: &str) -> Option<usize> {
    let norm_query = trimmed.to_ascii_lowercase().replace([' ', '-'], "_");
    if let Some(idx) = self.zones.iter().position(|z| {
        z.name.eq_ignore_ascii_case(trimmed)
            || z.name.to_ascii_lowercase().replace([' ', '-'], "_") == norm_query
    }) {
        return Some(idx);
    }
    let lower = trimmed.to_ascii_lowercase();
    self.zones
        .iter()
        .position(|z| z.name.to_ascii_lowercase().contains(&lower))
}

/// Parse an explicit numeric zone identifier (`z<id>` or bare `<id>`) that exists on this Rack.
pub(crate) fn explicit_zone_id(&self, trimmed: &str) -> Option<ZoneId> {
    if let Some(id) = self.parse_z_prefixed_zone_id(trimmed) {
        return Some(id);
    }
    if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        let id = ZoneId::new(trimmed.parse().ok()?)?;
        return self.zone(id).map(|_| id);
    }
    None
}

/// Resolve a zone token (`z1`, `1`, or case-insensitive zone name) into its stable `zone_id`.
pub fn resolve_zone_id(&self, token: &str) -> Option<ZoneId> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(id) = self.explicit_zone_id(trimmed) {
        return Some(id);
    }
    self.find_zone_index_by_name(trimmed)
        .map(|idx| self.zones[idx].id)
}

/// Find a zone's slice index by `z<id>`, stable `<zone_id>` (falling back to 1-based
/// positional index if no zone bears that ID), or case-insensitive name.
pub fn find_zone(&self, query: &str) -> Option<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(id) = self.explicit_zone_id(trimmed) {
        return self.zone_index(id);
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(n) = trimmed.parse::<usize>() {
            if n >= 1 && n <= self.zones.len() {
                return Some(n - 1);
            }
        }
    }
    self.find_zone_index_by_name(trimmed)
}
