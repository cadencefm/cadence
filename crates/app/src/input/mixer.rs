//! A quick Mixer gesture may address a different tile without navigating to it.
use super::*;
use crate::channel::ChannelRow;
use crate::commands::NormalVerb;
use crate::layout::TileId;
use crate::pointer::HoveredEntity;
use crate::verbs::ObjectVerb;

/// The Mixer tile under the pointer and the strip row there, if any. A header or empty
/// space still consumes the key. Only the absence of a point lets the focused lens answer.
pub(super) struct MixerPoint {
    pub tile: Option<TileId>,
    row: Option<ChannelRow>,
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
        let row = hit.and_then(|(rack, slot)| ChannelRow::in_mixer(self.project(), rack, slot));
        Some(MixerPoint { tile, row })
    }

    pub(super) fn run_verb_at_mixer(
        &mut self,
        point: &MixerPoint,
        verb: ObjectVerb,
    ) -> Result<Outcome> {
        match &point.row {
            Some(row) => self.run_verb_on_channel_row(row, verb),
            None => {
                self.set_status("Point at a strip to mute or solo it");
                Ok(Outcome::default())
            }
        }
    }

    pub(crate) fn mixer_shortcut_hint(&self, tile: TileId) -> Option<String> {
        let point = self.mixer_point()?;
        if point.tile != Some(tile) || self.session().is_staging() || self.is_compose_halo_active()
        {
            return None;
        }
        let keys = self.binding_hints();
        let Some(row) = &point.row else {
            return keys
                .key(NormalVerb::FitFrameZoom)
                .map(|key| format!("{key} fit Mixer"));
        };
        let strip = self.rack_name(row.rack());
        let (name, action) = match row.command(ObjectVerb::Switch).ok()?.object() {
            EntityRef::Effect(id) => {
                let (_, effect) = self.effect(id)?;
                let action = if effect.bypassed { "enable" } else { "bypass" };
                (effect.name.as_str(), action)
            }
            _ if self.flags().rack_muted(row.rack()) => (strip, "unmute"),
            _ => (strip, "mute"),
        };
        let key = keys.key(NormalVerb::MuteOrBypass)?;
        let mut label = format!("{name} · {key} {action}");
        if let (Ok(_), Some(key)) = (
            row.command(ObjectVerb::Solo),
            keys.key(NormalVerb::SoloTarget),
        ) {
            let verb = if self.flags().rack_solo(row.rack()) {
                "unsolo"
            } else {
                "solo"
            };
            label.push_str(&format!(" · {key} {verb}"));
            if name != strip {
                label.push_str(&format!(" {strip}"));
            }
        }
        Some(label)
    }
}
