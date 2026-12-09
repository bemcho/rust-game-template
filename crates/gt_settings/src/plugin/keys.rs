//! A binding and its name in the settings file: Bevy's `KeyCode` variant name
//! (`KeyW`, `Space`, `F5`), or `Mouse:` and the `MouseButton` variant name.
//! Also the capture with which a settings screen takes a new binding, and the
//! keys every menu reads.

use bevy::input::ButtonInput;
use bevy::input::keyboard::KeyCode;
use bevy::input::mouse::MouseButton;

use crate::dialog::MenuKey;

/// What an action is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Binding {
    Key(KeyCode),
    Mouse(MouseButton),
}

/// The keys a binding may use. Only these have a name in the file.
#[rustfmt::skip] // One line per kind of key.
pub(crate) const KEYS: &[KeyCode] = {
    use KeyCode::*;
    &[
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM,
        KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
        F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24,
        ArrowUp, ArrowDown, ArrowLeft, ArrowRight,
        Space, Enter, Escape, Tab, Backspace, Delete, Insert, Home, End, PageUp, PageDown,
        ShiftLeft, ShiftRight, ControlLeft, ControlRight, AltLeft, AltRight,
        Numpad0, Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9,
        Minus, Equal, BracketLeft, BracketRight, Backslash, Semicolon, Quote, Comma, Period,
        Slash, Backquote,
    ]
};

/// The mouse buttons a binding may use.
pub(crate) const BUTTONS: &[MouseButton] = &[
    MouseButton::Left,
    MouseButton::Right,
    MouseButton::Middle,
    MouseButton::Back,
    MouseButton::Forward,
];

/// The binding's name in the file; `None` for a key or button outside `KEYS`
/// and `BUTTONS`.
pub(crate) fn binding_name(binding: Binding) -> Option<String> {
    match binding {
        Binding::Key(key) if KEYS.contains(&key) => Some(format!("{key:?}")),
        Binding::Mouse(button) if BUTTONS.contains(&button) => Some(format!("Mouse:{button:?}")),
        _ => None,
    }
}

/// The binding a name in the file stands for.
pub(crate) fn parse_binding(text: &str) -> Option<Binding> {
    let keys = KEYS.iter().map(|&key| Binding::Key(key));
    let buttons = BUTTONS.iter().map(|&button| Binding::Mouse(button));
    keys.chain(buttons)
        .find(|&binding| binding_name(binding).as_deref() == Some(text))
}

/// A short name for the screen: `W` for `KeyW`, `1` for `Digit1`, `Mouse Left`.
pub fn display_name(binding: Binding) -> String {
    match binding {
        Binding::Key(key) => {
            let name = format!("{key:?}");
            let short = name.strip_prefix("Key").or(name.strip_prefix("Digit"));
            short.unwrap_or(&name).to_owned()
        }
        Binding::Mouse(button) => format!("Mouse {button:?}"),
    }
}

/// What a capture, the "press a key" mode of a settings screen, has seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture {
    /// Nothing that can be bound was pressed.
    Waiting,
    /// Esc: the player gave up.
    Cancelled,
    /// F12, which can never be bound.
    Refused,
    Got(Binding),
}

/// What this frame's new presses say to a capture.
pub fn capture_binding(keys: &ButtonInput<KeyCode>, mouse: &ButtonInput<MouseButton>) -> Capture {
    if keys.just_pressed(KeyCode::Escape) {
        return Capture::Cancelled;
    }
    if keys.just_pressed(KeyCode::F12) {
        return Capture::Refused;
    }
    let key = KEYS.iter().find(|&&key| keys.just_pressed(key));
    let button = || BUTTONS.iter().find(|&&button| mouse.just_pressed(button));
    key.map(|&key| Binding::Key(key))
        .or_else(|| button().map(|&button| Binding::Mouse(button)))
        .map_or(Capture::Waiting, Capture::Got)
}

/// A capture from the frame it begins, kept in the screen's state or a
/// `Local<Option<CaptureStart>>`. Its first [`Self::read`] only waits, so the
/// Enter or click that started it is not taken as the binding: call `read` in
/// the frame of `begin`, and each frame after.
#[derive(Debug)]
pub struct CaptureStart {
    first: bool,
}

impl CaptureStart {
    pub fn begin() -> Self {
        Self { first: true }
    }

    pub fn read(
        &mut self,
        keys: &ButtonInput<KeyCode>,
        mouse: &ButtonInput<MouseButton>,
    ) -> Capture {
        if std::mem::take(&mut self.first) {
            return Capture::Waiting;
        }
        capture_binding(keys, mouse)
    }
}

/// The keys every menu reads: the settings screen's. A game's own list (one
/// run by `DialogState`, say) may read them too.
///
/// This frame's new presses, in this order: the arrows, Tab (`Previous` while
/// either Shift is held, else `Next`), Enter or `NumpadEnter`, Escape, Delete.
pub fn menu_keys(keys: &ButtonInput<KeyCode>) -> Vec<MenuKey> {
    let tab = if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
        MenuKey::Previous
    } else {
        MenuKey::Next
    };
    [
        (KeyCode::ArrowUp, MenuKey::Up),
        (KeyCode::ArrowDown, MenuKey::Down),
        (KeyCode::ArrowLeft, MenuKey::Left),
        (KeyCode::ArrowRight, MenuKey::Right),
        (KeyCode::Tab, tab),
        (KeyCode::Enter, MenuKey::Confirm),
        (KeyCode::NumpadEnter, MenuKey::Confirm),
        (KeyCode::Escape, MenuKey::Back),
        (KeyCode::Delete, MenuKey::Delete),
    ]
    .into_iter()
    .filter(|&(key, _)| keys.just_pressed(key))
    .map(|(_, meaning)| meaning)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name the crate writes. A Bevy upgrade that renames a variant
    /// fails here instead of silently dropping a player's bindings.
    #[rustfmt::skip] // One line per kind of key.
    const NAMES: &[&str] = &[
        "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK",
        "KeyL", "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV",
        "KeyW", "KeyX", "KeyY", "KeyZ",
        "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
        "Digit9",
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
        "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
        "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight",
        "Space", "Enter", "Escape", "Tab", "Backspace", "Delete", "Insert", "Home", "End",
        "PageUp", "PageDown",
        "ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "AltLeft", "AltRight",
        "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7",
        "Numpad8", "Numpad9",
        "Minus", "Equal", "BracketLeft", "BracketRight", "Backslash", "Semicolon", "Quote",
        "Comma", "Period", "Slash", "Backquote",
        "Mouse:Left", "Mouse:Right", "Mouse:Middle", "Mouse:Back", "Mouse:Forward",
    ];

    fn every_binding() -> impl Iterator<Item = Binding> {
        let keys = KEYS.iter().map(|&key| Binding::Key(key));
        keys.chain(BUTTONS.iter().map(|&button| Binding::Mouse(button)))
    }

    #[test]
    fn every_key_name_is_pinned() {
        let names: Vec<String> = every_binding()
            .map(|binding| binding_name(binding).expect("named"))
            .collect();
        assert_eq!(names, NAMES);
    }

    #[test]
    fn every_name_parses_back() {
        for binding in every_binding() {
            let name = binding_name(binding).expect("named");
            assert_eq!(parse_binding(&name), Some(binding), "{name}");
        }
        assert_eq!(parse_binding("Banana"), None);
        assert_eq!(parse_binding("Mouse:Other(4)"), None);
        assert_eq!(binding_name(Binding::Key(KeyCode::NumpadAdd)), None);
        assert_eq!(binding_name(Binding::Mouse(MouseButton::Other(4))), None);
    }

    /// This frame's input: `keys` and `buttons` just pressed.
    fn pressed(
        keys: &[KeyCode],
        buttons: &[MouseButton],
    ) -> (ButtonInput<KeyCode>, ButtonInput<MouseButton>) {
        let mut key_input = ButtonInput::default();
        let mut mouse_input = ButtonInput::default();
        keys.iter().for_each(|&key| key_input.press(key));
        buttons.iter().for_each(|&button| mouse_input.press(button));
        (key_input, mouse_input)
    }

    fn captured(keys: &[KeyCode], buttons: &[MouseButton]) -> Capture {
        let (keys, mouse) = pressed(keys, buttons);
        capture_binding(&keys, &mouse)
    }

    #[test]
    fn capture_cancels_on_escape_and_refuses_f12() {
        assert_eq!(captured(&[KeyCode::Escape], &[]), Capture::Cancelled);
        assert_eq!(captured(&[KeyCode::F12], &[]), Capture::Refused);
    }

    #[test]
    fn capture_takes_a_new_press_of_a_bindable_key_or_button() {
        let k = Capture::Got(Binding::Key(KeyCode::KeyK));
        assert_eq!(captured(&[KeyCode::KeyK], &[]), k);
        assert_eq!(
            captured(&[], &[MouseButton::Right]),
            Capture::Got(Binding::Mouse(MouseButton::Right))
        );
        assert_eq!(captured(&[], &[]), Capture::Waiting);
        assert_eq!(captured(&[KeyCode::NumpadAdd], &[]), Capture::Waiting);

        // A key that is only held was pressed before.
        let (mut keys, mouse) = pressed(&[KeyCode::KeyK], &[]);
        keys.clear();
        assert_eq!(capture_binding(&keys, &mouse), Capture::Waiting);
    }

    #[test]
    fn capture_ignores_the_press_that_started_it() {
        let (mut keys, mut mouse) = pressed(&[KeyCode::Enter], &[MouseButton::Left]);
        let mut capture = CaptureStart::begin();
        assert_eq!(capture.read(&keys, &mouse), Capture::Waiting);

        keys.clear();
        mouse.clear();
        assert_eq!(capture.read(&keys, &mouse), Capture::Waiting);
        keys.press(KeyCode::KeyK);
        assert_eq!(
            capture.read(&keys, &mouse),
            Capture::Got(Binding::Key(KeyCode::KeyK))
        );
    }

    #[test]
    fn display_names_are_short() {
        let shown = |binding| display_name(binding);
        assert_eq!(shown(Binding::Key(KeyCode::KeyW)), "W");
        assert_eq!(shown(Binding::Key(KeyCode::Digit1)), "1");
        assert_eq!(shown(Binding::Key(KeyCode::Space)), "Space");
        assert_eq!(shown(Binding::Key(KeyCode::F5)), "F5");
        assert_eq!(shown(Binding::Mouse(MouseButton::Left)), "Mouse Left");
    }

    /// This frame's keys, just pressed.
    fn key_input(codes: &[KeyCode]) -> ButtonInput<KeyCode> {
        pressed(codes, &[]).0
    }

    #[test]
    fn each_menu_key_maps_as_the_screen_reads_it() {
        for (code, meaning) in [
            (KeyCode::ArrowUp, MenuKey::Up),
            (KeyCode::ArrowDown, MenuKey::Down),
            (KeyCode::ArrowLeft, MenuKey::Left),
            (KeyCode::ArrowRight, MenuKey::Right),
            (KeyCode::Tab, MenuKey::Next),
            (KeyCode::Enter, MenuKey::Confirm),
            (KeyCode::NumpadEnter, MenuKey::Confirm),
            (KeyCode::Escape, MenuKey::Back),
            (KeyCode::Delete, MenuKey::Delete),
        ] {
            assert_eq!(menu_keys(&key_input(&[code])), [meaning], "{code:?}");
        }
        assert!(menu_keys(&key_input(&[KeyCode::Space])).is_empty());
    }

    #[test]
    fn shift_tab_is_previous() {
        for shift in [KeyCode::ShiftLeft, KeyCode::ShiftRight] {
            let keys = key_input(&[shift, KeyCode::Tab]);
            assert_eq!(menu_keys(&keys), [MenuKey::Previous], "{shift:?}");
        }
    }

    #[test]
    fn a_held_key_is_not_pressed_again() {
        let mut keys = key_input(&[KeyCode::ArrowDown]);
        keys.clear();
        assert!(keys.pressed(KeyCode::ArrowDown));
        assert!(menu_keys(&keys).is_empty());
    }

    #[test]
    fn escape_is_read_before_delete() {
        let keys = key_input(&[KeyCode::Delete, KeyCode::Escape]);
        assert_eq!(menu_keys(&keys), [MenuKey::Back, MenuKey::Delete]);
    }
}
