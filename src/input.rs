//! Translating winit input events into Servo input events.

use std::str::FromStr;

use servo::{
    Code, Cursor, Key, KeyState, KeyboardEvent, Location, Modifiers, MouseButton,
    MouseButtonAction, NamedKey, WheelDelta, WheelMode,
};
use winit::event::{ElementState, MouseScrollDelta};
use winit::keyboard::{
    Key as WinitKey, KeyLocation, ModifiersState, NamedKey as WinitNamedKey, PhysicalKey,
};
use winit::window::CursorIcon;

/// Pixels per "line" when the platform reports line-based scrolling.
const LINE_HEIGHT: f64 = 38.0;

pub fn keyboard_event(event: &winit::event::KeyEvent, modifiers: ModifiersState) -> KeyboardEvent {
    let state = match event.state {
        ElementState::Pressed => KeyState::Down,
        ElementState::Released => KeyState::Up,
    };
    KeyboardEvent::new_without_event(
        state,
        key(&event.logical_key),
        code(event.physical_key),
        location(event.location),
        servo_modifiers(modifiers),
        event.repeat,
        false,
    )
}

fn key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Character(c) => Key::Character(c.to_string()),
        // winit's named keys follow the W3C UI Events names, which is also what
        // keyboard-types parses, so the Debug name maps across directly.
        WinitKey::Named(WinitNamedKey::Space) => Key::Character(" ".into()),
        WinitKey::Named(named) => {
            Key::Named(NamedKey::from_str(&format!("{named:?}")).unwrap_or(NamedKey::Unidentified))
        },
        WinitKey::Unidentified(_) | WinitKey::Dead(_) => Key::Named(NamedKey::Unidentified),
    }
}

fn code(physical: PhysicalKey) -> Code {
    match physical {
        PhysicalKey::Code(code) => Code::from_str(&format!("{code:?}")).unwrap_or(Code::Unidentified),
        PhysicalKey::Unidentified(_) => Code::Unidentified,
    }
}

fn location(location: KeyLocation) -> Location {
    match location {
        KeyLocation::Standard => Location::Standard,
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
    }
}

pub fn servo_modifiers(state: ModifiersState) -> Modifiers {
    let mut modifiers = Modifiers::empty();
    modifiers.set(Modifiers::SHIFT, state.shift_key());
    modifiers.set(Modifiers::CONTROL, state.control_key());
    modifiers.set(Modifiers::ALT, state.alt_key());
    modifiers.set(Modifiers::META, state.super_key());
    modifiers
}

pub fn mouse_button(button: winit::event::MouseButton) -> MouseButton {
    match button {
        winit::event::MouseButton::Left => MouseButton::Primary,
        winit::event::MouseButton::Middle => MouseButton::Auxiliary,
        winit::event::MouseButton::Right => MouseButton::Secondary,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        winit::event::MouseButton::Other(n) => MouseButton::Other(n),
    }
}

pub fn mouse_action(state: ElementState) -> MouseButtonAction {
    match state {
        ElementState::Pressed => MouseButtonAction::Down,
        ElementState::Released => MouseButtonAction::Up,
    }
}

pub fn wheel_delta(delta: MouseScrollDelta) -> WheelDelta {
    // Same sign convention as Servo's own winit example and servoshell.
    let (x, y, mode) = match delta {
        MouseScrollDelta::LineDelta(dx, dy) => {
            (dx as f64 * LINE_HEIGHT, dy as f64 * LINE_HEIGHT, WheelMode::DeltaPixel)
        },
        MouseScrollDelta::PixelDelta(d) => (d.x, d.y, WheelMode::DeltaPixel),
    };
    WheelDelta { x, y, z: 0.0, mode }
}

pub fn cursor_icon(cursor: Cursor) -> Option<CursorIcon> {
    Some(match cursor {
        Cursor::None => return None,
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::KeyCode;

    #[test]
    fn named_keys_map_by_name() {
        assert_eq!(key(&WinitKey::Named(WinitNamedKey::Enter)), Key::Named(NamedKey::Enter));
        assert_eq!(key(&WinitKey::Named(WinitNamedKey::ArrowLeft)), Key::Named(NamedKey::ArrowLeft));
        assert_eq!(key(&WinitKey::Named(WinitNamedKey::Backspace)), Key::Named(NamedKey::Backspace));
        assert_eq!(key(&WinitKey::Named(WinitNamedKey::Space)), Key::Character(" ".into()));
    }

    #[test]
    fn physical_codes_map_by_name() {
        assert_eq!(code(PhysicalKey::Code(KeyCode::KeyA)), Code::KeyA);
        assert_eq!(code(PhysicalKey::Code(KeyCode::Digit1)), Code::Digit1);
        assert_eq!(code(PhysicalKey::Code(KeyCode::Enter)), Code::Enter);
    }
}
