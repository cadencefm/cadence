//! An output and its candidate input jacks belong to a single Patchbay.
//! Re-resolve both ends from the current geometry after scrolling or resizing.
use super::*;
use crate::hit::HitEntry;
use cadence_app::pointer::{LensOp, LensSource};

#[derive(Clone, Debug)]
pub(super) struct PatchCableDrag {
    source: LensSource,
    from_module: u16,
    cursor: [f32; 2],
}

#[derive(Clone, Copy)]
struct InputJack {
    module: u16,
    port: Option<u8>,
    anchor: [f32; 2],
}

impl PatchCableDrag {
    pub(super) fn new(source: LensSource, from_module: u16, cursor: [f32; 2]) -> Self {
        Self {
            source,
            from_module,
            cursor,
        }
    }

    pub(super) fn move_to(&mut self, cursor: [f32; 2]) {
        self.cursor = cursor;
    }

    fn output<'a>(&self, hits: &'a HitMap) -> Option<&'a HitEntry> {
        let tile = self.source.tile();
        if hits.lens_source(tile)? != &self.source {
            return None;
        }
        let output = HitTarget::Rack(RackHit::PatchbayPort {
            module_id: self.from_module,
            is_output: true,
            port_index: None,
        });
        tile_hits(hits, tile, DeckKind::Rack).find(|e| e.target == output)
    }

    pub(super) fn is_current(&self, frame: &FrameView, hits: &HitMap) -> bool {
        hits.lens_matches(frame, self.source.tile()) && self.output(hits).is_some()
    }

    fn inputs<'a>(&self, hits: &'a HitMap) -> impl Iterator<Item = InputJack> + 'a {
        let from = self.from_module;
        tile_hits(hits, self.source.tile(), DeckKind::Rack).filter_map(move |entry| {
            let HitTarget::Rack(RackHit::PatchbayPort {
                module_id,
                is_output: false,
                port_index,
            }) = entry.target
            else {
                return None;
            };
            (module_id != from).then(|| InputJack {
                module: module_id,
                port: port_index,
                anchor: entry.shape.anchor_point(),
            })
        })
    }

    fn nearest(
        hits: &HitMap,
        clip: Rect,
        inputs: impl Iterator<Item = InputJack>,
        [x, y]: [f32; 2],
        scale: f32,
    ) -> Option<InputJack> {
        // A magnet at the edge cannot reach through the clip into a sibling.
        if !HitShape::Rect(clip).contains(x, y)
            || hits
                .hit_test(x, y)
                .is_some_and(|hit| hit.layer == HitLayer::Overlay)
        {
            return None;
        }
        let radius = MAGNETIC_PORT_SNAP_RADIUS_PX * scale;
        inputs
            .filter_map(|jack| {
                let distance = (jack.anchor[0] - x).hypot(jack.anchor[1] - y);
                (distance <= radius).then_some((distance, jack))
            })
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, jack)| jack)
    }

    pub(super) fn finish(self, frame: &FrameView, hits: &HitMap, pos: [f32; 2]) -> Option<LensOp> {
        if !hits.lens_matches(frame, self.source.tile()) {
            return None;
        }
        let input = Self::nearest(
            hits,
            self.output(hits)?.clip,
            self.inputs(hits),
            pos,
            frame.chrome.ui_scale,
        )?;
        Some(self.source.sound(SoundOp::ConnectRackCable {
            from_module: self.from_module,
            to_module: input.module,
            to_port_index: input.port,
        }))
    }

    pub(super) fn draw(&self, dl: &mut DisplayList, theme: &Theme) {
        let hits = dl.hits();
        let Some(output) = self.output(hits) else {
            return;
        };
        let targets: Vec<_> = self.inputs(hits).collect();
        let snap = Self::nearest(
            hits,
            output.clip,
            targets.iter().copied(),
            self.cursor,
            theme.ui_scale(),
        );
        draw_patch_cord_overlay(
            dl,
            output.clip,
            output.shape.anchor_point(),
            self.cursor,
            snap.map(|jack| jack.anchor),
            targets.into_iter().map(|jack| jack.anchor),
            theme,
        );
    }
}
