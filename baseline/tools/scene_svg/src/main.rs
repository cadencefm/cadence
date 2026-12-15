//! Draws the Score lens of the testkit's song of four bars as SVG: at each interface
//! scale given, in each theme, into a directory.
//!
//! ```text
//! cargo run --manifest-path baseline/tools/scene_svg/Cargo.toml --target-dir target/baseline -- <directory> [<width> <height>] [<scale>...]
//! ```
//!
//! Each layer of the display list is a group, in order. A clip is a clip path, a
//! quad a rounded rectangle with its border drawn inside its edge, a hatch a pattern,
//! a stroke a polyline and a text set on its baseline in the editor's own font, which
//! the file carries.

use cadence_playback::link;
use cadence_scene::display::{Color, Fill, Layer, Quad, Shape, Stroke, Text};
use cadence_scene::text::{font, Face, Family};
use cadence_scene::{compose, Scene, Viewport};
use cadence_session::Session;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_testkit::{arranged, Nowhere};
use cadence_view::frame::{Appearance, ThemeName, UiScale};
use cadence_view::hit::Rect;
use cadence_workspace::lens::LensKind;
use cadence_workspace::Workspace;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let directory = PathBuf::from(args.next().expect("a directory to write into"));
    let rest: Vec<f32> = args.map(|arg| arg.parse().expect("a number")).collect();
    let (viewport, scales) = match rest.as_slice() {
        [width, height, scales @ ..] => (
            Viewport {
                width: *width,
                height: *height,
            },
            scales.to_vec(),
        ),
        _ => (
            Viewport {
                width: 1440.0,
                height: 900.0,
            },
            Vec::new(),
        ),
    };
    let scales = if scales.is_empty() {
        vec![0.85, 1.0, 1.5]
    } else {
        scales
    };
    std::fs::create_dir_all(&directory).expect("a directory to write into");
    let themes = [
        (ThemeName::CadenceDark, "dark"),
        (ThemeName::MidnightNeon, "midnight"),
        (ThemeName::StudioLight, "light"),
    ];
    for figure in scales {
        let ui_scale = UiScale::new(figure).expect("a scale from 0.85 to 1.5");
        for (theme, called) in themes {
            let scene = drawn(viewport, Appearance { ui_scale, theme });
            let name = format!("score-{figure:.2}-{called}.svg");
            let path = directory.join(name);
            std::fs::write(&path, svg(&scene)).expect("the file written");
            println!("{}", path.display());
        }
    }
}

/// The testkit's song in a workspace of one Score tile.
fn drawn(viewport: Viewport, appearance: Appearance) -> Scene {
    let (near, _far) = link::open();
    let session = Session::new(arranged(), GrooveBank::empty(), near, Box::new(Nowhere));
    let mut workspace = Workspace::new(&session);
    workspace.lay_out(&[LensKind::Score]);
    workspace.appear(appearance);
    compose(&workspace.frame(&session), viewport)
}

/// A colour as SVG paints it, and how much of what is beneath it covers.
fn paint(color: Color) -> (String, f32) {
    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    let rgb = format!(
        "#{:02x}{:02x}{:02x}",
        byte(color.r),
        byte(color.g),
        byte(color.b)
    );
    (rgb, color.a)
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = chunk.iter().enumerate().fold(0u32, |word, (at, &byte)| {
            word | u32::from(byte) << (16 - 8 * at)
        });
        for at in 0..4 {
            if at <= chunk.len() {
                out.push(ALPHABET[(word >> (18 - 6 * at) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// What the defs of a drawing gather as its shapes are written.
#[derive(Default)]
struct Defs {
    text: String,
    clips: HashMap<[u32; 4], usize>,
    count: usize,
}

impl Defs {
    fn fresh(&mut self) -> usize {
        self.count += 1;
        self.count
    }

    fn clip(&mut self, rect: Rect) -> usize {
        let key = [rect.x, rect.y, rect.w, rect.h].map(f32::to_bits);
        if let Some(&id) = self.clips.get(&key) {
            return id;
        }
        let id = self.fresh();
        let _ = write!(
            self.text,
            r#"<clipPath id="c{id}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath>"#,
            rect.x, rect.y, rect.w, rect.h
        );
        self.clips.insert(key, id);
        id
    }

    /// A quad's fill: solid, a gradient down or across, or a hatch pattern.
    fn fill(&mut self, quad: &Quad) -> String {
        if let Some(hatch) = quad.hatch {
            let id = self.fresh();
            let base = match quad.fill {
                Fill::Solid(color) => color,
                Fill::Down { top, .. } => top,
                Fill::Across { left, .. } => left,
            };
            let (color, alpha) = paint(base);
            let _ = write!(
                self.text,
                r#"<pattern id="p{id}" patternUnits="userSpaceOnUse" width="{}" height="{}" patternTransform="rotate(45)"><line x1="0" y1="0" x2="0" y2="{}" stroke="{color}" stroke-opacity="{alpha}" stroke-width="{}"/></pattern>"#,
                hatch.spacing, hatch.spacing, hatch.spacing, hatch.width
            );
            return format!(r#"fill="url(#p{id})""#);
        }
        match quad.fill {
            Fill::Solid(color) => {
                let (color, alpha) = paint(color);
                format!(r#"fill="{color}" fill-opacity="{alpha}""#)
            }
            Fill::Down { top, bottom } => {
                let id = self.fresh();
                let (top, top_alpha) = paint(top);
                let (bottom, bottom_alpha) = paint(bottom);
                let _ = write!(
                    self.text,
                    r#"<linearGradient id="g{id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}" stop-opacity="{top_alpha}"/><stop offset="1" stop-color="{bottom}" stop-opacity="{bottom_alpha}"/></linearGradient>"#
                );
                format!(r#"fill="url(#g{id})""#)
            }
            Fill::Across { left, right } => {
                let id = self.fresh();
                let (left, left_alpha) = paint(left);
                let (right, right_alpha) = paint(right);
                let _ = write!(
                    self.text,
                    r#"<linearGradient id="g{id}" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="{left}" stop-opacity="{left_alpha}"/><stop offset="1" stop-color="{right}" stop-opacity="{right_alpha}"/></linearGradient>"#
                );
                format!(r#"fill="url(#g{id})""#)
            }
        }
    }
}

fn rounded_path(x: f32, y: f32, w: f32, h: f32, r: [f32; 4]) -> String {
    let [tl, tr, br, bl] = r;
    format!(
        "M{},{} H{} A{tr},{tr} 0 0 1 {},{} V{} A{br},{br} 0 0 1 {},{} H{} A{bl},{bl} 0 0 1 {},{} V{} A{tl},{tl} 0 0 1 {},{} Z",
        x + tl,
        y,
        x + w - tr,
        x + w,
        y + tr,
        y + h - br,
        x + w - br,
        y + h,
        x + bl,
        x,
        y + h - bl,
        y + tl,
        x + tl,
        y
    )
}

fn quad(quad: &Quad, defs: &mut Defs, out: &mut String) {
    let Rect { x, y, w, h } = quad.rect;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let cap = w.min(h) / 2.0;
    let corners = [
        quad.corners.top_left,
        quad.corners.top_right,
        quad.corners.bottom_right,
        quad.corners.bottom_left,
    ]
    .map(|r| r.clamp(0.0, cap));
    let uniform = corners.iter().all(|&r| r == corners[0]);
    let glow = if quad.glow > 0.0 {
        r#" filter="url(#glow)""#
    } else {
        ""
    };
    let fill = defs.fill(quad);
    if uniform {
        let radius = corners[0];
        let _ = write!(
            out,
            r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" {fill}{glow}/>"#
        );
    } else {
        let path = rounded_path(x, y, w, h, corners);
        let _ = write!(out, r#"<path d="{path}" {fill}{glow}/>"#);
    }
    if let Some(border) = quad.border {
        let half = border.width / 2.0;
        let (color, alpha) = paint(border.color);
        let bw = (w - border.width).max(0.0);
        let bh = (h - border.width).max(0.0);
        if uniform {
            let _ = write!(
                out,
                r#"<rect x="{}" y="{}" width="{bw}" height="{bh}" rx="{}" fill="none" stroke="{color}" stroke-opacity="{alpha}" stroke-width="{}"/>"#,
                x + half,
                y + half,
                (corners[0] - half).max(0.0),
                border.width
            );
        } else {
            let inner = corners.map(|r| (r - half).max(0.0));
            let path = rounded_path(x + half, y + half, bw, bh, inner);
            let _ = write!(
                out,
                r#"<path d="{path}" fill="none" stroke="{color}" stroke-opacity="{alpha}" stroke-width="{}"/>"#,
                border.width
            );
        }
    }
}

fn stroke(stroke: &Stroke, out: &mut String) {
    let points: Vec<String> = stroke
        .points
        .iter()
        .map(|point| format!("{},{}", point.x, point.y))
        .collect();
    let (color, alpha) = paint(stroke.color);
    let glow = if stroke.glow > 0.0 {
        r#" filter="url(#glow)""#
    } else {
        ""
    };
    let _ = write!(
        out,
        r#"<polyline points="{}" fill="none" stroke="{color}" stroke-opacity="{alpha}" stroke-width="{}" stroke-linecap="round" stroke-linejoin="round"{glow}/>"#,
        points.join(" "),
        stroke.width
    );
}

fn text(text: &Text, out: &mut String) {
    let (color, alpha) = paint(text.color);
    let weight = match text.face {
        Face::Regular => "normal",
        Face::Bold => "bold",
    };
    let _ = write!(
        out,
        r#"<text x="{}" y="{}" font-family="Cadence" font-weight="{weight}" font-size="{}" fill="{color}" fill-opacity="{alpha}" xml:space="preserve">{}</text>"#,
        text.at.x,
        text.at.y,
        text.size,
        escaped(&text.text)
    );
}

fn svg(scene: &Scene) -> String {
    let viewport = scene.display.viewport();
    let mut defs = Defs::default();
    let mut body = String::new();
    for layer in Layer::ALL {
        let _ = write!(body, r#"<g data-layer="{layer:?}">"#);
        for drawn in scene.display.layer(layer) {
            let clip = defs.clip(drawn.clip);
            let _ = write!(body, r#"<g clip-path="url(#c{clip})">"#);
            match &drawn.shape {
                Shape::Quad(shape) => quad(shape, &mut defs, &mut body),
                Shape::Stroke(shape) => stroke(shape, &mut body),
                Shape::Text(shape) => text(shape, &mut body),
            }
            body.push_str("</g>");
        }
        body.push_str("</g>");
    }
    let face = |face: Face, weight: &str| {
        let bytes = base64(font(Family::default(), face));
        format!(
            "@font-face {{ font-family: Cadence; font-weight: {weight}; src: url(data:font/ttf;base64,{bytes}) format('truetype'); }}"
        )
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs><style>{regular} {bold}</style><filter id="glow" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="2" result="blur"/><feMerge><feMergeNode in="blur"/><feMergeNode in="SourceGraphic"/></feMerge></filter>{defs}</defs>{body}</svg>"#,
        w = viewport.width,
        h = viewport.height,
        regular = face(Face::Regular, "normal"),
        bold = face(Face::Bold, "bold"),
        defs = defs.text,
    )
}
