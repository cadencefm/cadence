//! A common route from a musical occurrence to the rack that plays it.
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{ChromeHit, HitTarget};
use crate::theme::Theme;
use cadence_app::layout::TileId;
use cadence_app::view::SoundDestination;

/// Return the left edge occupied by the right-aligned link.
pub(super) fn draw(
    dl: &mut DisplayList,
    available: Rect,
    tile: TileId,
    destination: Option<&SoundDestination>,
    theme: &Theme,
) -> Option<f32> {
    let destination = destination?;
    let font = theme.font.caption;
    let width = theme.char_width(font);
    let pad = theme.space.md;
    let capacity = ((available.w - pad) / width) as usize;
    let short = "Sound Rack ↗";
    let prefix = "Sound Rack · ";
    let arrow = " ↗";
    let fixed = prefix.chars().count() + arrow.chars().count();
    let label = if capacity >= fixed + 5 {
        let name = trim_label(&destination.name, (capacity - fixed).min(22));
        format!("{prefix}{name}{arrow}")
    } else if capacity >= short.chars().count() {
        short.to_owned()
    } else {
        return None;
    };
    let w = label.chars().count() as f32 * width + pad;
    let bounds = Rect::new(available.right() - w, available.y, w, available.h);
    let (bg, edge, fg) = theme.pill_colors(theme.accent.focus, true);
    dl.panel(
        bounds,
        bg,
        edge,
        theme.radii.badge,
        theme.stroke.hairline,
        theme.glow.subtle,
    );
    dl.text(bounds, label, font, true, fg, TextAlign::Center);
    dl.push_hit_rect(
        bounds,
        HitTarget::Chrome(ChromeHit::SoundRack {
            tile,
            lane: destination.lane,
            rack: destination.rack,
        }),
    );
    Some(bounds.x)
}
