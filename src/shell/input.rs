//! What the window's events say, in the editor's words.
//!
//! Each event is read as [`cadence_view::input`] can say it, and what it cannot say is
//! left unsaid rather than said as something else:
//!
//! - **Keys.** A key is said when it goes down, and again each time the system repeats
//!   it while it is held. A key that types a character is named by the character it
//!   types, shift included, unless command or alt is held, when it is named by the
//!   character the key types alone and shift is said with it. A dead key says nothing:
//!   the character it makes with the next key is that key's, as the system composed it;
//!   an uncombined multi-character sequence says nothing, and IME composition is left
//!   off so preedit text never produces key presses. A key held with a modifier the
//!   editor has no word for (Control on macOS, the system's key elsewhere) says
//!   nothing, since it means something else to whoever pressed it. Nor does a key's
//!   release, a modifier alone or a key that names neither a character nor one of
//!   [`Key`]'s keys.
//! - **The pointer.** Positions are in points. The primary button's press and release
//!   are said; a press with a modifier the editor has no word for (Control on macOS is
//!   the secondary click) and every other button are not. A press is cancelled when the
//!   window loses the keyboard's focus while it is held (which also clears remembered
//!   modifiers so keys released while unfocused cannot stick), when the system takes
//!   the pointer from the window (it leaves it while held, on a desktop that holds the
//!   pointer to the window for the length of a press), and when another press arrives
//!   while it is held, its release having gone elsewhere.
//! - **Scrolling.** A touchpad's movement is said as far as it went. A wheel's lines are
//!   said as the system's line, or [`LINE`] where the system does not say; with shift
//!   held, a wheel that turns only up and down scrolls across, where the system does not
//!   turn it itself. Zero or non-finite deltas are ignored. Unsayable modifiers
//!   (Control on macOS, the system's key elsewhere) are stripped rather than dropping
//!   the gesture so continuous viewport scrolling stays responsive, whereas discrete
//!   keys and primary clicks drop them so macOS Control+Click or Control shortcuts are
//!   never misread.
//! - **Pinching** is said as the ratio the fingers spread by; zero-delta or identity
//!   ratios (including sub-`f32` deltas that round to `1.0`) and non-positive or
//!   non-finite ratios are ignored, and unsayable modifiers are stripped like scrolling.

use cadence_gpu::Scale;
use cadence_view::input::{
    Key, KeyPress, Modifiers, Offset, Phase, Pinch, Point, PointerEvent, Scroll,
};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::keyboard::{Key as Pressed, ModifiersState, NamedKey};

use crate::driver::Input;

/// How far one line of a wheel scrolls, in points, where the system does not say: a
/// notch, which every system but macOS reports as one line, moves what is under the
/// pointer as far as three lines of text do in most desktops' own lists.
pub(super) const LINE: f32 = 48.0;

/// Which key stands for command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    /// ⌘, on macOS. Control is then a key the editor has no word for.
    Super,
    /// Control, everywhere else. The system's key is then the one with no word.
    Control,
}

/// What the desktop does that its events do not say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Desktop {
    pub(super) command: Command,
    /// How far a wheel's line scrolls, in points.
    pub(super) line: f32,
    /// Whether the pointer leaving the window means the system took it from a press in
    /// progress, whose release the window will not be sent.
    pub(super) leave_cancels: bool,
    /// Whether the system itself turns a wheel's scroll across while shift is held.
    pub(super) turns_shifted_wheel: bool,
}

impl Desktop {
    /// The modifiers held, as far as the editor has words for them.
    fn said(self, held: ModifiersState) -> Modifiers {
        let command = match self.command {
            Command::Super => held.super_key(),
            Command::Control => held.control_key(),
        };
        Modifiers {
            shift: held.shift_key(),
            alt: held.alt_key(),
            command,
        }
    }

    /// Whether a modifier the editor has no word for is held.
    fn unsayable(self, held: ModifiersState) -> bool {
        match self.command {
            Command::Super => held.control_key(),
            Command::Control => held.super_key(),
        }
    }

    /// The key press that a key going down says, if it says one: `typed` is the key as
    /// typed with every modifier, `alone` the key as it types with none.
    pub(super) fn key(
        self,
        typed: &Pressed,
        alone: &Pressed,
        repeat: bool,
        held: ModifiersState,
    ) -> Option<KeyPress> {
        if self.unsayable(held) {
            return None;
        }
        let modifiers = self.said(held);
        let chorded = modifiers.command || modifiers.alt;
        let pressed = if chorded { alone } else { typed };
        let key = match pressed {
            Pressed::Named(NamedKey::Space) => Key::Char(' '),
            Pressed::Named(named) => {
                let key = named_key(*named)?;
                return Some(KeyPress {
                    key,
                    modifiers,
                    repeat,
                });
            }
            Pressed::Character(text) => Key::Char(character(text)?),
            Pressed::Dead(_) | Pressed::Unidentified(_) => return None,
        };
        let modifiers = if chorded {
            modifiers
        } else {
            Modifiers::default()
        };
        Some(KeyPress {
            key,
            modifiers,
            repeat,
        })
    }
}

/// The one character of a key's text, if it is one and prints.
fn character(text: &str) -> Option<char> {
    let mut characters = text.chars();
    let first = characters.next()?;
    (characters.next().is_none() && !first.is_control()).then_some(first)
}

/// The key a named key is, where the editor has a word for it.
fn named_key(named: NamedKey) -> Option<Key> {
    use NamedKey as N;
    let key = match named {
        N::Enter => Key::Enter,
        N::Escape => Key::Escape,
        N::Tab => Key::Tab,
        N::Backspace => Key::Backspace,
        N::Delete => Key::Delete,
        N::ArrowLeft => Key::Left,
        N::ArrowRight => Key::Right,
        N::ArrowUp => Key::Up,
        N::ArrowDown => Key::Down,
        N::Home => Key::Home,
        N::End => Key::End,
        N::PageUp => Key::PageUp,
        N::PageDown => Key::PageDown,
        N::F1 => Key::F(1),
        N::F2 => Key::F(2),
        N::F3 => Key::F(3),
        N::F4 => Key::F(4),
        N::F5 => Key::F(5),
        N::F6 => Key::F(6),
        N::F7 => Key::F(7),
        N::F8 => Key::F(8),
        N::F9 => Key::F(9),
        N::F10 => Key::F(10),
        N::F11 => Key::F(11),
        N::F12 => Key::F(12),
        N::F13 => Key::F(13),
        N::F14 => Key::F(14),
        N::F15 => Key::F(15),
        N::F16 => Key::F(16),
        N::F17 => Key::F(17),
        N::F18 => Key::F(18),
        N::F19 => Key::F(19),
        N::F20 => Key::F(20),
        N::F21 => Key::F(21),
        N::F22 => Key::F(22),
        N::F23 => Key::F(23),
        N::F24 => Key::F(24),
        N::F25 => Key::F(25),
        N::F26 => Key::F(26),
        N::F27 => Key::F(27),
        N::F28 => Key::F(28),
        N::F29 => Key::F(29),
        N::F30 => Key::F(30),
        N::F31 => Key::F(31),
        N::F32 => Key::F(32),
        N::F33 => Key::F(33),
        N::F34 => Key::F(34),
        N::F35 => Key::F(35),
        _ => return None,
    };
    Some(key)
}

/// What the window has said of the keyboard and the pointer that its events do not
/// carry each time: the modifiers held, the density, where the pointer is and whether
/// a press is in progress.
pub(super) struct Reader {
    desktop: Desktop,
    held: ModifiersState,
    /// Pixels to the point, normalized via [`super::scale`].
    scale: Scale,
    /// Where the pointer is, in points, once the window has said.
    at: Option<Point>,
    /// Whether a press of the primary button is in progress.
    pressed: bool,
}

impl Reader {
    pub(super) fn new(desktop: Desktop, scale: f64) -> Self {
        Self {
            desktop,
            held: ModifiersState::empty(),
            scale: super::scale(scale),
            at: None,
            pressed: false,
        }
    }

    /// The modifiers held are now these.
    pub(super) fn modifiers(&mut self, held: ModifiersState) {
        self.held = held;
    }

    /// The window is drawn at another density.
    pub(super) fn rescale(&mut self, scale: f64) {
        self.scale = super::scale(scale);
    }

    fn density(&self) -> f64 {
        super::density_f64(self.scale)
    }

    /// The key press a key going down says, if it says one.
    pub(super) fn key(&self, typed: &Pressed, alone: &Pressed, repeat: bool) -> Option<Input> {
        let press = self.desktop.key(typed, alone, repeat, self.held)?;
        Some(Input::Key(press))
    }

    /// The pointer moved to a position in pixels.
    pub(super) fn moved(&mut self, position: PhysicalPosition<f64>) -> Option<Input> {
        let logical = position.to_logical::<f64>(self.density());
        let at = Point {
            x: logical.x as f32,
            y: logical.y as f32,
        };
        if !at.x.is_finite() || !at.y.is_finite() {
            return None;
        }
        self.at = Some(at);
        Some(self.pointer(Phase::Move, at))
    }

    /// A button went down or came up: what is said of it, in order.
    pub(super) fn button(
        &mut self,
        state: ElementState,
        button: MouseButton,
    ) -> impl Iterator<Item = Input> {
        let mut said = [None, None];
        if let (MouseButton::Left, Some(at)) = (button, self.at) {
            match state {
                ElementState::Pressed if !self.desktop.unsayable(self.held) => {
                    if self.pressed {
                        said[0] = Some(self.pointer(Phase::Cancel, at));
                    }
                    self.pressed = true;
                    said[1] = Some(self.pointer(Phase::Press, at));
                }
                ElementState::Pressed => {}
                ElementState::Released => {
                    if self.pressed {
                        self.pressed = false;
                        said[0] = Some(self.pointer(Phase::Release, at));
                    }
                }
            }
        }
        said.into_iter().flatten()
    }

    /// The pointer left the window.
    pub(super) fn left(&mut self) -> Option<Input> {
        if self.desktop.leave_cancels {
            self.cancel()
        } else {
            None
        }
    }

    /// The window lost the keyboard's focus.
    pub(super) fn unfocused(&mut self) -> Option<Input> {
        let cancelled = self.cancel();
        self.held = ModifiersState::empty();
        cancelled
    }

    /// A wheel turned, or fingers moved across a touchpad, over the pointer.
    pub(super) fn wheel(&self, delta: MouseScrollDelta) -> Option<Input> {
        let at = self.at?;
        let modifiers = self.desktop.said(self.held);
        let by = match delta {
            MouseScrollDelta::PixelDelta(moved) => {
                let moved = moved.to_logical::<f64>(self.density());
                Offset {
                    x: moved.x as f32,
                    y: moved.y as f32,
                }
            }
            MouseScrollDelta::LineDelta(x, y) => {
                let across = modifiers.shift && !self.desktop.turns_shifted_wheel && x == 0.0;
                let (x, y) = if across { (y, 0.0) } else { (x, y) };
                let line = self.desktop.line;
                Offset {
                    x: x * line,
                    y: y * line,
                }
            }
        };
        if !by.x.is_finite() || !by.y.is_finite() || (by.x == 0.0 && by.y == 0.0) {
            return None;
        }
        Some(Input::Scroll(Scroll { at, by, modifiers }))
    }

    /// Two fingers spread or closed over the pointer, by `delta` of what they span.
    pub(super) fn pinch(&self, delta: f64) -> Option<Input> {
        let at = self.at?;
        let by = (1.0 + delta) as f32;
        (by.is_finite() && by > 0.0 && by != 1.0).then(|| {
            let modifiers = self.desktop.said(self.held);
            Input::Pinch(Pinch { at, by, modifiers })
        })
    }

    fn cancel(&mut self) -> Option<Input> {
        if !self.pressed {
            return None;
        }
        self.pressed = false;
        Some(self.pointer(Phase::Cancel, self.at?))
    }

    fn pointer(&self, phase: Phase, at: Point) -> Input {
        let modifiers = self.desktop.said(self.held);
        Input::Pointer(PointerEvent {
            phase,
            at,
            modifiers,
        })
    }
}

#[cfg(test)]
mod tests;
