//! A binding and its name in the settings file: Bevy's `KeyCode` variant name
//! (`KeyW`, `Space`, `F5`), or `Mouse:` and the `MouseButton` variant name.

use bevy::input::keyboard::KeyCode;
use bevy::input::mouse::MouseButton;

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

    #[test]
    fn display_names_are_short() {
        let shown = |binding| display_name(binding);
        assert_eq!(shown(Binding::Key(KeyCode::KeyW)), "W");
        assert_eq!(shown(Binding::Key(KeyCode::Digit1)), "1");
        assert_eq!(shown(Binding::Key(KeyCode::Space)), "Space");
        assert_eq!(shown(Binding::Key(KeyCode::F5)), "F5");
        assert_eq!(shown(Binding::Mouse(MouseButton::Left)), "Mouse Left");
    }
}
