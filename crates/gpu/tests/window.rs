//! Tests the window presentation path on a hidden window on the main thread.
//!
//! macOS requires window creation on the main thread, so this integration test runs
//! without the threaded test harness. Every window it makes is hidden and never
//! shown on screen.

use cadence_gpu::{Cost, Fault, Renderer, Scale, Size};
use cadence_scene::display::{Bloom, Color, DisplayList, Point, Quad, Rect, Text};
use cadence_scene::text::{Face, Family};
use cadence_scene::Viewport;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

fn sample_list() -> DisplayList {
    let mut display = DisplayList::new(
        Viewport {
            width: 200.0,
            height: 100.0,
        },
        Family::IntelOne,
        Bloom { reach: 2.3 },
    );
    display.draw(Quad::solid(
        Rect {
            x: 0.0,
            y: 0.0,
            w: 200.0,
            h: 100.0,
        },
        Color::rgb(20, 22, 28),
    ));
    display.draw(Text {
        at: Point { x: 10.0, y: 30.0 },
        text: "present".into(),
        face: Face::Regular,
        size: 12.0,
        color: Color::rgb(230, 230, 230),
        turn: 0.0,
        glow: 0.0,
    });
    display
}

struct WindowSuite {
    ran: bool,
    outcome: Result<(), String>,
}

impl WindowSuite {
    fn run(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let initial = Size {
            width: 400,
            height: 200,
        };
        let attrs = Window::default_attributes()
            .with_visible(false)
            .with_inner_size(PhysicalSize::new(initial.width, initial.height));
        let window = event_loop
            .create_window(attrs)
            .map_err(|why| format!("a hidden window is created: {why}"))?;
        let scale = Scale::new(2.0).ok_or_else(|| String::from("2.0 is a scale"))?;
        let mut renderer = Renderer::on_window(window, initial, scale)
            .map_err(|why| format!("the window renderer is made: {why}"))?;
        let display = sample_list();

        // Present on the initial hidden window.
        renderer
            .present(&display)
            .map_err(|why| format!("initial present: {why}"))?;

        // Present after resizing to another valid size.
        renderer.resize(Size {
            width: 320,
            height: 180,
        });
        renderer
            .present(&display)
            .map_err(|why| format!("present after resize: {why}"))?;

        // Present on a zero-size window: succeeds without drawing.
        renderer.resize(Size {
            width: 0,
            height: 0,
        });
        renderer
            .present(&display)
            .map_err(|why| format!("present at zero size: {why}"))?;

        // Present back at a non-zero size.
        renderer.resize(initial);
        renderer
            .present(&display)
            .map_err(|why| format!("present after returning from zero size: {why}"))?;

        // Present larger than the device's texture limit: returns TooLarge without
        // panicking when the error-scope watch drops early.
        let oversized = Size {
            width: 1_000_000,
            height: 200,
        };
        renderer.resize(oversized);
        let result = renderer.present(&display);
        if result != Err(Fault::TooLarge(oversized)) {
            return Err(format!("expected TooLarge({oversized:?}), got {result:?}"));
        }

        // The device's error-scope stack stays balanced for subsequent frames.
        renderer.resize(initial);
        renderer
            .present(&display)
            .map_err(|why| format!("present after TooLarge: {why}"))?;
        let image = renderer
            .capture(&display)
            .map_err(|why| format!("capture on window renderer after TooLarge: {why}"))?;
        if (image.width, image.height) != (400, 200) {
            return Err(format!(
                "expected 400x200 capture, got {}x{}",
                image.width, image.height
            ));
        }
        if renderer.cost().sent == 0 {
            return Err(format!(
                "capture of non-empty list should report sent bytes, got {:?}",
                renderer.cost()
            ));
        }

        // Presenting on a zero-size window clears the previous frame's cost.
        renderer.resize(Size {
            width: 0,
            height: 0,
        });
        renderer
            .present(&display)
            .map_err(|why| format!("present at zero size for cost check: {why}"))?;
        if renderer.cost() != Cost::default() {
            return Err(format!(
                "zero-size present kept stale cost: {:?}",
                renderer.cost()
            ));
        }

        // Presenting an empty list on a hidden window also clears a prior capture's cost
        // (whether occluded with Cost::default() or acquired with zero sent bytes).
        renderer
            .capture(&display)
            .map_err(|why| format!("second capture for cost check: {why}"))?;
        if renderer.cost().sent == 0 {
            return Err(String::from("second capture should report sent bytes"));
        }
        renderer.resize(initial);
        let empty = DisplayList::new(
            Viewport {
                width: 200.0,
                height: 100.0,
            },
            Family::IntelOne,
            Bloom { reach: 2.3 },
        );
        renderer
            .present(&empty)
            .map_err(|why| format!("present empty list on hidden window: {why}"))?;
        if renderer.cost().sent != 0 {
            return Err(format!(
                "hidden-window present kept prior capture's cost: {:?}",
                renderer.cost()
            ));
        }

        Ok(())
    }
}

impl ApplicationHandler for WindowSuite {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.ran {
            return;
        }
        self.ran = true;
        // Catch any panic before returning across the platform event-loop callback.
        self.outcome =
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run(event_loop))) {
                Ok(outcome) => outcome,
                Err(payload) => {
                    let message = payload
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                        .unwrap_or_else(|| String::from("non-string panic"));
                    Err(format!("panicked inside window suite: {message}"))
                }
            };
        event_loop.exit();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

fn main() {
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(why) => panic!("an event loop is created: {why}"),
    };
    let mut suite = WindowSuite {
        ran: false,
        outcome: Ok(()),
    };
    if let Err(why) = event_loop.run_app(&mut suite) {
        panic!("the hidden-window test runs: {why}");
    }
    assert!(suite.ran, "the window suite ran on resume");
    if let Err(message) = suite.outcome {
        panic!("{message}");
    }
}
