//! Draws every kind of shape on every layer, clipped and glowing, in each family at
//! one and two pixels to the point, and writes each picture as a PNG.
//!
//! `cargo run -p cadence-gpu --example gallery -- <directory>`

use cadence_gpu::{Renderer, Scale};
use cadence_scene::display::{
    Bloom, Border, Color, Corners, DisplayList, Fill, Hatch, Layer, Point, Quad, Rect, Stroke,
    Text, Under,
};
use cadence_scene::metrics::{Length, Metrics, UiScale};
use cadence_scene::text::{Face, Family};
use cadence_scene::{Image, Viewport};
use std::error::Error;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

const INK: Color = Color::rgb(226, 228, 234);
const DIM: Color = Color::rgb(140, 146, 160);
const PANEL: Color = Color::rgb(30, 33, 41);
const GROUND: Color = Color::rgb(17, 19, 24);
const ACCENT: Color = Color::rgb(96, 200, 255);
const WARM: Color = Color::rgb(255, 168, 64);
const GREEN: Color = Color::rgb(110, 222, 150);
const RED: Color = Color::rgb(240, 84, 84);

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn text(
    display: &mut DisplayList,
    words: &str,
    x: f32,
    y: f32,
    size: f32,
    face: Face,
    color: Color,
) {
    display.draw(Text {
        at: point(x, y),
        text: words.into(),
        face,
        size,
        color,
        turn: 0.0,
        glow: 0.0,
    });
}

fn label(display: &mut DisplayList, words: &str, x: f32, y: f32) {
    text(display, words, x, y, 9.0, Face::Regular, DIM);
}

/// The bloom the scene's table gives at an interface scale of one.
fn bloom(family: Family) -> Bloom {
    Bloom {
        reach: Metrics::new(UiScale::ONE, family).length(Length::Bloom),
    }
}

fn gallery(family: Family) -> DisplayList {
    let mut display = DisplayList::new(
        Viewport {
            width: 480.0,
            height: 300.0,
        },
        family,
        bloom(family),
    );
    display.draw(Quad::solid(rect(0.0, 0.0, 480.0, 300.0), GROUND));

    // Quads: solid, rounded, a pill, a circle, bordered, shaded, hatched, thin.
    label(&mut display, "quads", 10.0, 16.0);
    display.draw(Quad::solid(rect(10.0, 22.0, 30.0, 24.0), ACCENT));
    display.draw(Quad {
        corners: Corners::all(6.0),
        ..Quad::solid(rect(46.0, 22.0, 30.0, 24.0), WARM)
    });
    display.draw(Quad {
        corners: Corners::all(12.0),
        ..Quad::solid(rect(82.0, 22.0, 44.0, 24.0), GREEN)
    });
    display.draw(Quad {
        corners: Corners::all(12.0),
        ..Quad::solid(rect(132.0, 22.0, 24.0, 24.0), RED)
    });
    display.draw(Quad {
        rect: rect(162.0, 22.0, 34.0, 24.0),
        fill: Fill::Solid(PANEL),
        corners: Corners::all(4.0),
        border: Some(Border {
            color: ACCENT,
            width: 1.0,
        }),
        hatch: None,
        glow: 0.0,
    });
    display.draw(Quad {
        rect: rect(202.0, 22.0, 34.0, 24.0),
        fill: Fill::Down {
            top: Color::rgb(120, 90, 230),
            bottom: Color::rgb(30, 20, 60),
        },
        corners: Corners::all(4.0),
        border: Some(Border {
            color: Color::rgb(255, 255, 255).faded(0.25),
            width: 0.5,
        }),
        hatch: None,
        glow: 0.0,
    });
    display.draw(Quad {
        rect: rect(242.0, 22.0, 40.0, 24.0),
        fill: Fill::Solid(WARM.faded(0.8)),
        corners: Corners::all(3.0),
        border: Some(Border {
            color: WARM,
            width: 1.0,
        }),
        hatch: Some(Hatch {
            spacing: 4.0,
            width: 1.0,
        }),
        glow: 0.0,
    });
    for (at, width) in [0.25f32, 0.5, 1.0, 1.5].into_iter().enumerate() {
        display.draw(Quad::solid(
            rect(290.0 + at as f32 * 6.0, 22.0, width, 24.0),
            INK,
        ));
    }

    // Strokes: a curve with the room beneath it filled, sharp turns, a dot, a
    // hairline, a translucent line crossing itself.
    label(&mut display, "strokes", 10.0, 66.0);
    display.draw(Stroke {
        points: (0..=120)
            .map(|step| {
                let x = step as f32;
                point(
                    10.0 + x,
                    96.0 - 18.0 * (x * 0.08).sin() * (-x * 0.012).exp(),
                )
            })
            .collect(),
        width: 1.5,
        color: ACCENT,
        under: Some(Under {
            floor: 116.0,
            color: ACCENT.faded(0.2),
        }),
        glow: 0.0,
    });
    display.draw(Stroke {
        points: vec![
            point(140.0, 112.0),
            point(152.0, 74.0),
            point(164.0, 112.0),
            point(176.0, 74.0),
            point(178.0, 112.0),
            point(196.0, 92.0),
        ],
        width: 3.0,
        color: WARM,
        under: None,
        glow: 0.0,
    });
    display.draw(Stroke {
        points: vec![point(208.0, 92.0)],
        width: 6.0,
        color: GREEN,
        under: None,
        glow: 0.0,
    });
    display.draw(Stroke {
        points: vec![point(218.0, 112.0), point(258.0, 74.0)],
        width: 0.5,
        color: INK,
        under: None,
        glow: 0.0,
    });
    display.draw(Stroke {
        points: (0..=64)
            .map(|step| {
                let turn = step as f32 / 64.0 * std::f32::consts::TAU;
                point(290.0 + 22.0 * (2.0 * turn).sin(), 94.0 + 16.0 * turn.sin())
            })
            .collect(),
        width: 5.0,
        color: RED.faded(0.5),
        under: None,
        glow: 0.0,
    });

    // Text in both faces at several sizes, turned, and characters past ASCII.
    label(&mut display, "text", 10.0, 136.0);
    text(
        &mut display,
        "Kick 909  -12.5 dB  128 BPM",
        10.0,
        152.0,
        11.0,
        Face::Regular,
        INK,
    );
    text(
        &mut display,
        "Bold face: Snare, Hat, Clap",
        10.0,
        168.0,
        11.0,
        Face::Bold,
        INK,
    );
    text(
        &mut display,
        "Small 9pt: 0123456789 ABCDEF",
        10.0,
        182.0,
        9.0,
        Face::Regular,
        DIM,
    );
    text(&mut display, "Cadence", 10.0, 214.0, 28.0, Face::Bold, INK);
    text(
        &mut display,
        "→ ♪ é ü ± ∞ ✓",
        150.0,
        212.0,
        14.0,
        Face::Regular,
        WARM,
    );
    display.draw(Text {
        at: point(330.0, 214.0),
        text: "turned".into(),
        face: Face::Regular,
        size: 12.0,
        color: GREEN,
        turn: -std::f32::consts::FRAC_PI_2,
        glow: 0.0,
    });
    display.draw(Text {
        at: point(232.0, 140.0),
        text: "thirty degrees".into(),
        face: Face::Regular,
        size: 11.0,
        color: ACCENT,
        turn: std::f32::consts::FRAC_PI_6,
        glow: 0.0,
    });

    // A clip that cuts a stroke, a quad and a line of text.
    label(&mut display, "clip", 10.0, 236.0);
    display.draw(Quad {
        rect: rect(9.5, 241.5, 121.0, 41.0),
        fill: Fill::Solid(Color::CLEAR),
        corners: Corners::all(0.0),
        border: Some(Border {
            color: DIM.faded(0.5),
            width: 0.5,
        }),
        hatch: None,
        glow: 0.0,
    });
    display.clipped(rect(10.0, 242.0, 120.0, 40.0), |display| {
        display.draw(Quad {
            corners: Corners::all(8.0),
            ..Quad::solid(rect(90.0, 230.0, 60.0, 30.0), Color::rgb(70, 76, 98))
        });
        display.draw(Stroke {
            points: vec![point(0.0, 290.0), point(60.0, 236.0), point(140.0, 280.0)],
            width: 4.0,
            color: GREEN,
            under: None,
            glow: 0.0,
        });
        text(
            display,
            "a line that runs past its clip",
            16.0,
            266.0,
            13.0,
            Face::Regular,
            INK,
        );
    });

    // Glow on the base: bars of a gradient, a line, a word.
    label(&mut display, "glow", 380.0, 16.0);
    for (at, level) in [0.9f32, 0.6, 0.35].into_iter().enumerate() {
        let x = 380.0 + at as f32 * 14.0;
        display.draw(Quad {
            corners: Corners::all(2.0),
            ..Quad::solid(rect(x, 22.0, 8.0, 80.0), PANEL)
        });
        display.draw(Quad {
            rect: rect(x, 22.0 + 80.0 * (1.0 - level), 8.0, 80.0 * level),
            fill: Fill::Down {
                top: RED,
                bottom: GREEN,
            },
            corners: Corners::all(2.0),
            border: None,
            hatch: None,
            glow: 0.8,
        });
    }
    display.draw(Stroke {
        points: (0..=40)
            .map(|step| {
                point(
                    380.0 + step as f32 * 2.2,
                    130.0 + 10.0 * (step as f32 * 0.5).sin(),
                )
            })
            .collect(),
        width: 1.5,
        color: ACCENT,
        under: None,
        glow: 1.0,
    });
    display.draw(Text {
        at: point(380.0, 168.0),
        text: "LIVE".into(),
        face: Face::Bold,
        size: 18.0,
        color: RED,
        turn: 0.0,
        glow: 1.0,
    });

    // The float: a pill that glows, over a panel of the base it overlaps.
    display.on(Layer::Float, |display| {
        display.draw(Quad {
            corners: Corners::all(9.0),
            glow: 0.6,
            ..Quad::solid(rect(400.0, 92.0, 60.0, 18.0), WARM)
        });
        text(display, "float", 414.0, 105.0, 10.0, Face::Bold, GROUND);
    });

    // The overlay: a dimmed sheet with a glowing quad that does not bloom.
    display.on(Layer::Overlay, |display| {
        display.draw(Quad {
            rect: rect(250.0, 236.0, 220.0, 56.0),
            fill: Fill::Solid(PANEL.faded(0.92)),
            corners: Corners::all(8.0),
            border: Some(Border {
                color: ACCENT.faded(0.6),
                width: 1.0,
            }),
            hatch: None,
            glow: 0.0,
        });
        display.draw(Quad {
            corners: Corners::all(4.0),
            glow: 1.0,
            ..Quad::solid(rect(262.0, 250.0, 28.0, 28.0), ACCENT)
        });
        text(
            display,
            "overlay: never blooms",
            300.0,
            268.0,
            11.0,
            Face::Regular,
            INK,
        );
    });
    display
}

fn write(image: &Image, path: &Path) -> Result<(), Box<dyn Error>> {
    let mut encoder = png::Encoder::new(
        BufWriter::new(File::create(path)?),
        image.width,
        image.height,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&image.rgba)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("name a directory to write to")?,
    );
    std::fs::create_dir_all(&directory)?;
    for pixels_per_point in [1.0, 2.0] {
        let scale = Scale::new(pixels_per_point).ok_or("a scale")?;
        let mut renderer = Renderer::offscreen(scale)?;
        for (family, name) in [
            (Family::IntelOne, "intel-one"),
            (Family::JetBrains, "jetbrains"),
        ] {
            let image = renderer.capture(&gallery(family))?;
            let path = directory.join(format!("gallery-{name}-{pixels_per_point}x.png"));
            write(&image, &path)?;
            println!("{}", path.display());
        }
    }
    Ok(())
}
