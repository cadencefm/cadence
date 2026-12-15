use super::*;

/// A desktop that keeps command on ⌘, as macOS does.
const MAC: Desktop = Desktop {
    command: Command::Super,
    line: 10.0,
    leave_cancels: false,
    turns_shifted_wheel: true,
};

/// A desktop that keeps command on Control and leaves a shifted wheel to the window.
const PC: Desktop = Desktop {
    command: Command::Control,
    line: LINE,
    leave_cancels: false,
    turns_shifted_wheel: false,
};

fn text(text: &str) -> Pressed {
    Pressed::Character(text.into())
}

fn named(named: NamedKey) -> Pressed {
    Pressed::Named(named)
}

fn char(c: char) -> Key {
    Key::Char(c)
}

const NONE: Modifiers = Modifiers {
    shift: false,
    alt: false,
    command: false,
};

fn press(key: Key, modifiers: Modifiers) -> Option<KeyPress> {
    Some(KeyPress {
        key,
        modifiers,
        repeat: false,
    })
}

#[test]
fn a_key_is_the_character_it_types_and_shift_is_said_only_with_command_or_alt() {
    let shift = ModifiersState::SHIFT;
    assert_eq!(
        MAC.key(&text("a"), &text("a"), false, ModifiersState::empty()),
        press(char('a'), NONE)
    );
    assert_eq!(
        MAC.key(&text("A"), &text("a"), false, shift),
        press(char('A'), NONE)
    );
    assert_eq!(
        MAC.key(&text("?"), &text("/"), false, shift),
        press(char('?'), NONE)
    );

    let command_shift = Modifiers {
        shift: true,
        command: true,
        ..NONE
    };
    let held = ModifiersState::SUPER | shift;
    assert_eq!(
        MAC.key(&text("Z"), &text("z"), false, held),
        press(char('z'), command_shift)
    );
    let held = ModifiersState::CONTROL | shift;
    assert_eq!(
        PC.key(&text("Z"), &text("z"), false, held),
        press(char('z'), command_shift)
    );

    let alt = Modifiers { alt: true, ..NONE };
    let pi = MAC.key(&text("π"), &text("p"), false, ModifiersState::ALT);
    assert_eq!(pi, press(char('p'), alt));
}

#[test]
fn command_is_the_command_key_on_macos_and_control_elsewhere_and_the_other_says_nothing() {
    let command = Modifiers {
        command: true,
        ..NONE
    };
    let save = |desktop: Desktop, held| desktop.key(&text("s"), &text("s"), false, held);
    assert_eq!(save(MAC, ModifiersState::SUPER), press(char('s'), command));
    assert_eq!(save(PC, ModifiersState::CONTROL), press(char('s'), command));
    assert_eq!(save(MAC, ModifiersState::CONTROL), None);
    assert_eq!(save(PC, ModifiersState::SUPER), None);
}

#[test]
fn named_keys_say_every_modifier_and_the_space_bar_is_a_space() {
    let shift = Modifiers {
        shift: true,
        ..NONE
    };
    let tab = MAC.key(
        &named(NamedKey::Tab),
        &named(NamedKey::Tab),
        false,
        ModifiersState::SHIFT,
    );
    assert_eq!(tab, press(Key::Tab, shift));
    let space = named(NamedKey::Space);
    assert_eq!(
        MAC.key(&space, &space, false, ModifiersState::SHIFT),
        press(char(' '), NONE)
    );
    let command_shift = Modifiers {
        shift: true,
        command: true,
        ..NONE
    };
    assert_eq!(
        MAC.key(
            &space,
            &space,
            false,
            ModifiersState::SUPER | ModifiersState::SHIFT
        ),
        press(char(' '), command_shift)
    );
    let left = named(NamedKey::ArrowLeft);
    let command = Modifiers {
        command: true,
        ..NONE
    };
    assert_eq!(
        MAC.key(&left, &left, false, ModifiersState::SUPER),
        press(Key::Left, command)
    );
    let f5 = named(NamedKey::F5);
    assert_eq!(
        PC.key(&f5, &f5, false, ModifiersState::empty()),
        press(Key::F(5), NONE)
    );

    let held = PC.key(
        &named(NamedKey::Enter),
        &named(NamedKey::Enter),
        true,
        ModifiersState::empty(),
    );
    assert_eq!(
        held.map(|press| (press.key, press.repeat)),
        Some((Key::Enter, true))
    );
}

#[test]
fn a_dead_key_a_modifier_alone_and_text_of_more_than_one_character_say_nothing() {
    let none = ModifiersState::empty();
    let dead = Pressed::Dead(Some('´'));
    assert_eq!(MAC.key(&dead, &dead, false, none), None);
    assert_eq!(
        MAC.key(&text("é"), &text("e"), false, none),
        press(char('é'), NONE)
    );
    let shift = named(NamedKey::Shift);
    assert_eq!(MAC.key(&shift, &shift, false, ModifiersState::SHIFT), None);
    assert_eq!(PC.key(&text("´e"), &text("e"), false, none), None);
    assert_eq!(PC.key(&text("\u{1}"), &text("a"), false, none), None);
}

fn reader(desktop: Desktop) -> Reader {
    Reader::new(desktop, 2.0)
}

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn pointer(phase: Phase, at: Point) -> Input {
    Input::Pointer(PointerEvent {
        phase,
        at,
        modifiers: NONE,
    })
}

fn pixels(x: f64, y: f64) -> PhysicalPosition<f64> {
    PhysicalPosition::new(x, y)
}

#[test]
fn the_pointer_is_in_points_and_a_press_and_its_release_are_said_where_it_last_moved() {
    let mut reader = reader(MAC);
    let nowhere: Vec<_> = reader
        .button(ElementState::Pressed, MouseButton::Left)
        .collect();
    assert_eq!(nowhere, [], "a press before the pointer is anywhere");
    assert_eq!(reader.moved(pixels(f64::NAN, 10.0)), None);
    assert_eq!(
        reader.moved(pixels(300.0, 101.0)),
        Some(pointer(Phase::Move, at(150.0, 50.5)))
    );
    let pressed: Vec<_> = reader
        .button(ElementState::Pressed, MouseButton::Left)
        .collect();
    assert_eq!(pressed, [pointer(Phase::Press, at(150.0, 50.5))]);
    reader.moved(pixels(-40.0, 20.0));
    let released: Vec<_> = reader
        .button(ElementState::Released, MouseButton::Left)
        .collect();
    assert_eq!(
        released,
        [pointer(Phase::Release, at(-20.0, 10.0))],
        "outside the window"
    );
    let again: Vec<_> = reader
        .button(ElementState::Released, MouseButton::Left)
        .collect();
    assert_eq!(again, []);

    reader.rescale(1.0);
    assert_eq!(
        reader.moved(pixels(300.0, 100.0)),
        Some(pointer(Phase::Move, at(300.0, 100.0)))
    );
}

#[test]
fn a_button_the_editor_has_no_word_for_and_a_control_click_on_macos_are_not_said() {
    let mut mac = reader(MAC);
    mac.moved(pixels(10.0, 10.0));
    for button in [MouseButton::Right, MouseButton::Middle, MouseButton::Back] {
        let said: Vec<_> = mac.button(ElementState::Pressed, button).collect();
        assert_eq!(said, [], "{button:?}");
    }
    mac.modifiers(ModifiersState::CONTROL);
    let secondary: Vec<_> = mac
        .button(ElementState::Pressed, MouseButton::Left)
        .collect();
    assert_eq!(secondary, []);
    let released: Vec<_> = mac
        .button(ElementState::Released, MouseButton::Left)
        .collect();
    assert_eq!(released, []);

    let mut pc = reader(PC);
    pc.moved(pixels(10.0, 10.0));
    pc.modifiers(ModifiersState::CONTROL);
    let command = Modifiers {
        command: true,
        ..NONE
    };
    let pressed: Vec<_> = pc
        .button(ElementState::Pressed, MouseButton::Left)
        .collect();
    let expected = PointerEvent {
        phase: Phase::Press,
        at: at(5.0, 5.0),
        modifiers: command,
    };
    assert_eq!(pressed, [Input::Pointer(expected)]);
}

#[test]
fn a_press_is_cancelled_when_focus_is_lost_or_another_press_comes_and_modifiers_clear_on_blur() {
    let mut keeps = reader(MAC);
    keeps.moved(pixels(20.0, 20.0));
    keeps.modifiers(ModifiersState::SUPER);
    keeps
        .button(ElementState::Pressed, MouseButton::Left)
        .for_each(drop);
    assert_eq!(keeps.left(), None, "dragged out of the window, still held");
    assert_eq!(
        keeps.unfocused(),
        Some(Input::Pointer(PointerEvent {
            phase: Phase::Cancel,
            at: at(10.0, 10.0),
            modifiers: Modifiers {
                command: true,
                ..NONE
            },
        }))
    );
    assert_eq!(keeps.unfocused(), None, "nothing left to cancel");
    assert_eq!(
        keeps.key(&text("a"), &text("a"), false),
        Some(Input::Key(KeyPress {
            key: char('a'),
            modifiers: NONE,
            repeat: false,
        })),
        "modifiers held before focus loss do not stick"
    );

    keeps
        .button(ElementState::Pressed, MouseButton::Left)
        .for_each(drop);
    let again: Vec<_> = keeps
        .button(ElementState::Pressed, MouseButton::Left)
        .collect();
    let expected = [
        pointer(Phase::Cancel, at(10.0, 10.0)),
        pointer(Phase::Press, at(10.0, 10.0)),
    ];
    assert_eq!(again, expected, "the release went elsewhere");

    let mut takes = reader(Desktop {
        leave_cancels: true,
        ..PC
    });
    takes.moved(pixels(20.0, 20.0));
    assert_eq!(takes.left(), None, "nothing was held");
    takes
        .button(ElementState::Pressed, MouseButton::Left)
        .for_each(drop);
    assert_eq!(takes.left(), Some(pointer(Phase::Cancel, at(10.0, 10.0))));
    let released: Vec<_> = takes
        .button(ElementState::Released, MouseButton::Left)
        .collect();
    assert_eq!(released, []);
}

fn scrolled(input: Option<Input>) -> Option<(Offset, Modifiers)> {
    match input? {
        Input::Scroll(scroll) => Some((scroll.by, scroll.modifiers)),
        _ => None,
    }
}

#[test]
fn a_touchpad_scrolls_as_far_as_it_moved_and_a_wheel_by_lines() {
    let mut mac = reader(MAC);
    assert_eq!(
        mac.wheel(MouseScrollDelta::LineDelta(0.0, 1.0)),
        None,
        "over nothing yet"
    );
    mac.moved(pixels(100.0, 100.0));
    assert_eq!(
        mac.wheel(MouseScrollDelta::PixelDelta(pixels(0.0, 0.0))),
        None,
        "zero-delta gesture bookends say nothing"
    );
    assert_eq!(
        mac.wheel(MouseScrollDelta::LineDelta(f32::NAN, 1.0)),
        None,
        "non-finite deltas say nothing"
    );
    let touchpad = mac.wheel(MouseScrollDelta::PixelDelta(pixels(20.0, -45.0)));
    assert_eq!(
        scrolled(touchpad),
        Some((Offset { x: 10.0, y: -22.5 }, NONE))
    );
    let notch = mac.wheel(MouseScrollDelta::LineDelta(0.0, -3.0));
    assert_eq!(scrolled(notch), Some((Offset { x: 0.0, y: -30.0 }, NONE)));
    let Some(Input::Scroll(scroll)) = mac.wheel(MouseScrollDelta::LineDelta(0.0, 1.0)) else {
        panic!("a scroll");
    };
    assert_eq!(scroll.at, at(50.0, 50.0));
}

#[test]
fn a_wheel_turned_with_shift_scrolls_across_where_the_system_does_not_turn_it() {
    let shift = Modifiers {
        shift: true,
        ..NONE
    };
    let mut pc = reader(PC);
    pc.moved(pixels(0.0, 0.0));
    pc.modifiers(ModifiersState::SHIFT);
    let notch = pc.wheel(MouseScrollDelta::LineDelta(0.0, 1.0));
    assert_eq!(scrolled(notch), Some((Offset { x: LINE, y: 0.0 }, shift)));
    let diagonal = pc.wheel(MouseScrollDelta::LineDelta(1.0, 1.0));
    assert_eq!(
        scrolled(diagonal),
        Some((Offset { x: LINE, y: LINE }, shift))
    );
    let touchpad = pc.wheel(MouseScrollDelta::PixelDelta(pixels(0.0, 8.0)));
    assert_eq!(scrolled(touchpad), Some((Offset { x: 0.0, y: 4.0 }, shift)));

    let mut mac = reader(MAC);
    mac.moved(pixels(0.0, 0.0));
    mac.modifiers(ModifiersState::SHIFT);
    let turned = mac.wheel(MouseScrollDelta::LineDelta(1.0, 0.0));
    assert_eq!(scrolled(turned), Some((Offset { x: 10.0, y: 0.0 }, shift)));
}

#[test]
fn a_pinch_is_the_ratio_the_fingers_spread_by_over_the_pointer() {
    let mut reader = reader(PC);
    assert_eq!(reader.pinch(0.25), None, "over nothing yet");
    reader.moved(pixels(40.0, 60.0));
    let pinch = |reader: &Reader, delta| match reader.pinch(delta) {
        Some(Input::Pinch(pinch)) => Some((pinch.at, pinch.by)),
        _ => None,
    };
    assert_eq!(pinch(&reader, 0.0), None, "zero-delta gesture bookend");
    assert_eq!(
        pinch(&reader, 1e-10),
        None,
        "sub-f32 delta rounding to identity"
    );
    assert_eq!(
        pinch(&reader, -1e-10),
        None,
        "negative sub-f32 delta rounding to identity"
    );
    assert_eq!(pinch(&reader, 0.25), Some((at(20.0, 30.0), 1.25)));
    assert_eq!(pinch(&reader, -0.5), Some((at(20.0, 30.0), 0.5)));
    assert_eq!(pinch(&reader, -1.0), None, "closed to nothing");
    assert_eq!(pinch(&reader, -1.5), None, "negative ratio");
    assert_eq!(pinch(&reader, f64::NAN), None);
    assert_eq!(pinch(&reader, f64::INFINITY), None);
    assert_eq!(pinch(&reader, f64::NEG_INFINITY), None);
    assert_eq!(pinch(&reader, f64::MAX), None);
}

#[test]
fn invalid_or_extreme_scales_in_reader_never_panic_and_fall_back_to_scale_one() {
    let invalid = [
        0.0,
        -0.0,
        -1.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MIN_POSITIVE / 2.0,
        f64::from(f32::MIN_POSITIVE / 2.0),
        1e300,
    ];
    for density in invalid {
        let mut reader = Reader::new(MAC, density);
        assert_eq!(
            reader.moved(pixels(120.0, 60.0)),
            Some(pointer(Phase::Move, at(120.0, 60.0))),
            "new({density:?})"
        );
        assert_eq!(
            scrolled(reader.wheel(MouseScrollDelta::PixelDelta(pixels(12.0, -8.0)))),
            Some((Offset { x: 12.0, y: -8.0 }, NONE)),
            "wheel at new({density:?})"
        );

        let mut rescaled = Reader::new(MAC, 2.0);
        rescaled.rescale(density);
        assert_eq!(
            rescaled.moved(pixels(120.0, 60.0)),
            Some(pointer(Phase::Move, at(120.0, 60.0))),
            "rescale({density:?})"
        );
        assert_eq!(
            scrolled(rescaled.wheel(MouseScrollDelta::PixelDelta(pixels(12.0, -8.0)))),
            Some((Offset { x: 12.0, y: -8.0 }, NONE)),
            "wheel at rescale({density:?})"
        );
    }
}
