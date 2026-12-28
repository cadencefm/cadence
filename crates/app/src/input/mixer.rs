//! A quick Mixer gesture may address a different tile without navigating to it.
use super::*;
use crate::commands::NormalVerb;
use crate::layout::TileId;
use crate::pointer::HoveredEntity;

/// An addressed surface with no switch consumes the key. Only the absence
/// of a Mixer point permits the focused lens to handle the gesture.
pub(super) struct MixerPoint {
    pub tile: Option<TileId>,
    switch: Option<EntityRef>,
}

impl MixerPoint {
    fn solo_rack(&self) -> Option<Id> {
        match self.switch? {
            EntityRef::Rack(rack) => rack.id(),
            _ => None,
        }
    }
}

impl App {
    pub(super) fn mixer_point(&self) -> Option<MixerPoint> {
        let hover = self.hovered_context()?;
        if hover.deck != Some(DeckKind::Mixer) {
            return None;
        }
        let tile = hover.tile.filter(|&id| {
            self.workspace()
                .lens_at(DeckKind::Mixer, Some(id))
                .is_some()
                && (!self.layout().zoomed() || self.layout().focus() == id)
        });
        let hit = match (tile, hover.entity) {
            (Some(id), Some(HoveredEntity::Lens(hit))) => hit.current_mixer(self, id),
            _ => None,
        };
        let switch = hit.and_then(|(rack, slot)| match slot {
            Some(slot) => workspace::mixer::control(self.project(), rack, slot)?.channel_switch(),
            None => Some(EntityRef::Rack(rack)),
        });
        Some(MixerPoint { tile, switch })
    }

    pub(super) fn mute_at_mixer(&mut self, point: MixerPoint) -> Result<Outcome> {
        match point.switch {
            Some(object) => self.toggle_entity_switch(object),
            None => {
                self.set_status("Point at a strip to mute or an insert to bypass");
                Ok(Outcome::default())
            }
        }
    }

    pub(super) fn solo_at_mixer(&mut self, point: MixerPoint) -> Result<Outcome> {
        let Some(id) = point.solo_rack() else {
            self.set_status("Point at a voice, bus or return strip to solo");
            return Ok(Outcome::default());
        };
        self.toggle_entity_solo(EntityRef::Rack(RackRef::Rack(id)))
    }

    pub(crate) fn mixer_shortcut_hint(&self, tile: TileId) -> Option<String> {
        let point = self.mixer_point()?;
        if point.tile != Some(tile) || self.session().is_staging() || self.is_compose_halo_active()
        {
            return None;
        }
        let keys = self.binding_hints();
        let (name, action) = match point.switch {
            Some(EntityRef::Rack(rack)) => (
                self.rack_name(rack),
                if self.flags().rack_muted(rack) {
                    "unmute"
                } else {
                    "mute"
                },
            ),
            Some(EntityRef::Effect(id)) => {
                let (_, effect) = self.effect(id)?;
                (
                    effect.name.as_str(),
                    if effect.bypassed { "enable" } else { "bypass" },
                )
            }
            _ => {
                return keys
                    .key(NormalVerb::FitFrameZoom)
                    .map(|key| format!("{key} fit Mixer"))
            }
        };
        let key = keys.key(NormalVerb::MuteOrBypass)?;
        let mut label = format!("{name} · {key} {action}");
        if let (Some(id), Some(key)) = (point.solo_rack(), keys.key(NormalVerb::SoloTarget)) {
            let verb = if self.flags().rack_solo(RackRef::Rack(id)) {
                "unsolo"
            } else {
                "solo"
            };
            label.push_str(&format!(" · {key} {verb}"));
        }
        Some(label)
    }
}
