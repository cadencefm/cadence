//! A quick Mixer gesture may address a different tile without navigating to it.
use super::*;
use crate::commands::NormalVerb;
use crate::layout::TileId;
use crate::pointer::HoveredEntity;

/// An addressed surface with no switch consumes the key. Only the absence
/// of a Mixer point permits the focused lens to handle the gesture.
pub(super) struct MixerPoint {
    pub tile: Option<TileId>,
    target: Target,
}

enum Target {
    Strip(RackRef),
    Insert(Id),
    Surface,
}

impl MixerPoint {
    fn solo_rack(&self) -> Option<Id> {
        match self.target {
            Target::Strip(rack) => rack.id(),
            Target::Insert(_) | Target::Surface => None,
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
            self.workspace.lens_at(DeckKind::Mixer, Some(id)).is_some()
                && (!self.layout().zoomed() || self.layout().focus() == id)
        });
        let hit = match (tile, hover.entity) {
            (Some(id), Some(HoveredEntity::Lens(hit))) => hit.current_mixer(self, id),
            _ => None,
        };
        let target = match hit {
            Some((rack, None | Some(MixerSlot::Fader | MixerSlot::Pan))) => Target::Strip(rack),
            Some((rack, Some(MixerSlot::Insert(i)))) => self
                .rack_effect_id(rack, i)
                .map_or(Target::Surface, Target::Insert),
            Some((_, Some(MixerSlot::Send(_) | MixerSlot::Output | MixerSlot::Duck(_)))) | None => {
                Target::Surface
            }
        };
        Some(MixerPoint { tile, target })
    }

    pub(super) fn mute_at_mixer(&mut self, point: MixerPoint) -> Result<Outcome> {
        match point.target {
            Target::Strip(rack) => self.set_rack_muted(rack, !self.flags().rack_muted(rack)),
            Target::Insert(device) => self.toggle_effect_bypass(device),
            Target::Surface => {
                self.feedback
                    .show("Point at a strip to mute or an insert to bypass".into());
                Ok(Outcome::default())
            }
        }
    }

    pub(super) fn solo_at_mixer(&mut self, point: MixerPoint) -> Result<Outcome> {
        let Some(id) = point.solo_rack() else {
            self.feedback
                .show("Point at a voice, bus or return strip to solo".into());
            return Ok(Outcome::default());
        };
        let rack = RackRef::Rack(id);
        self.set_rack_solo(rack, !self.flags().rack_solo(rack))
    }

    pub(crate) fn mixer_shortcut_hint(&self, tile: TileId) -> Option<String> {
        let point = self.mixer_point()?;
        if point.tile != Some(tile) || self.session.is_staging() || self.is_compose_halo_active() {
            return None;
        }
        let keys = self.binding_hints();
        let (name, action) = match point.target {
            Target::Strip(rack) => (
                self.rack_name(rack),
                if self.flags().rack_muted(rack) {
                    "unmute"
                } else {
                    "mute"
                },
            ),
            Target::Insert(id) => {
                let (_, effect) = self.effect(id)?;
                (
                    effect.name.as_str(),
                    if effect.bypassed { "enable" } else { "bypass" },
                )
            }
            Target::Surface => {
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
