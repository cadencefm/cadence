//! Times frames of 5,000 quads, 20,000 glyphs and 200 strokes at 1440 by 900 points,
//! two pixels to the point, against frames of nothing at the same size.
//!
//! `cargo run -p cadence-gpu --release --example frame_cost`

use cadence_gpu::{Renderer, Scale};
use cadence_scene::display::{
    Bloom, Border, Color, Corners, DisplayList, Fill, Hatch, Layer, Point, Quad, Rect, Stroke, Text,
};
use cadence_scene::metrics::{Length, Metrics, UiScale};
use cadence_scene::text::{Face, Family};
use cadence_scene::Viewport;
use std::error::Error;
use std::time::{Duration, Instant};

const VIEWPORT: Viewport = Viewport {
    width: 1440.0,
    height: 900.0,
};
const QUADS: usize = 5_000;
const GLYPHS: usize = 20_000;
const STROKES: usize = 200;
const POINTS: usize = 256;
const LINE: usize = 50;
const FRAMES: u32 = 30;

/// The bloom the scene's table gives at an interface scale of one.
fn bloom() -> Bloom {
    Bloom {
        reach: Metrics::new(UiScale::ONE, Family::IntelOne).length(Length::Bloom),
    }
}

fn busy() -> DisplayList {
    let mut display = DisplayList::new(VIEWPORT, Family::IntelOne, bloom());
    display.draw(Quad::solid(
        Rect {
            x: 0.0,
            y: 0.0,
            w: VIEWPORT.width,
            h: VIEWPORT.height,
        },
        Color::rgb(17, 19, 24),
    ));
    let columns = 100;
    for at in 0..QUADS - 1 {
        let (column, row) = ((at % columns) as f32, (at / columns) as f32);
        display.draw(Quad {
            rect: Rect {
                x: column * 14.4,
                y: row * 18.0,
                w: 12.0,
                h: 15.0,
            },
            fill: Fill::Down {
                top: Color::rgb(40, 44, 56),
                bottom: Color::rgb(30, 33, 41),
            },
            corners: Corners::all(3.0),
            border: (at % 3 == 0).then_some(Border {
                color: Color::rgb(96, 200, 255),
                width: 1.0,
            }),
            hatch: (at % 7 == 0).then_some(Hatch {
                spacing: 4.0,
                width: 1.0,
            }),
            glow: if at % 11 == 0 { 0.6 } else { 0.0 },
        });
    }
    let words = "Kick 909 Snare Hat -12.5 dB 128 BPM Clap Rim Tom ";
    let lines = GLYPHS / LINE;
    for line in 0..lines {
        let text: String = words.chars().cycle().skip(line % 13).take(LINE).collect();
        display.draw(Text {
            at: Point {
                x: 8.0 + (line % 4) as f32 * 360.0,
                y: 12.0 + (line / 4) as f32 * 9.0,
            },
            text,
            face: if line % 5 == 0 {
                Face::Bold
            } else {
                Face::Regular
            },
            size: 8.0,
            color: Color::rgb(226, 228, 234),
            turn: 0.0,
            glow: 0.0,
        });
    }
    display.on(Layer::Float, |display| {
        for stroke in 0..STROKES {
            let top = (stroke % 20) as f32 * 45.0 + 20.0;
            let left = (stroke / 20) as f32 * 144.0;
            display.draw(Stroke {
                points: (0..POINTS)
                    .map(|step| Point {
                        x: left + step as f32 * 0.5,
                        y: top + 12.0 * ((step + stroke) as f32 * 0.21).sin(),
                    })
                    .collect(),
                width: 1.5,
                color: Color::rgb(110, 222, 150),
                under: None,
                glow: if stroke % 4 == 0 { 0.8 } else { 0.0 },
            });
        }
    });
    display
}

fn time(renderer: &mut Renderer, display: &DisplayList) -> Result<Duration, Box<dyn Error>> {
    for _ in 0..5 {
        renderer.capture(display)?;
    }
    let start = Instant::now();
    for _ in 0..FRAMES {
        renderer.capture(display)?;
    }
    Ok(start.elapsed() / FRAMES)
}

fn main() -> Result<(), Box<dyn Error>> {
    let scale = Scale::new(2.0).ok_or("a scale")?;
    let mut renderer = Renderer::offscreen(scale)?;
    let display = busy();
    let empty = DisplayList::new(VIEWPORT, Family::IntelOne, bloom());
    let full = time(&mut renderer, &display)?;
    let cost = renderer.cost();
    let nothing = time(&mut renderer, &empty)?;
    println!("shapes: {} in the list", display.len());
    println!("a frame of them, captured: {full:?}");
    println!("a frame of nothing, captured: {nothing:?}");
    println!("drawing them: {:?}", full.saturating_sub(nothing));
    println!("{cost:?}");
    Ok(())
}
