//! Keys: from the window's events to the codes used in the settings, and global shortcuts under X11.

use crate::keys::{ALT, CTRL, Hotkey, SHIFT, WIN};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use winit::event::KeyEvent;
use winit::keyboard::{Key, KeyCode as K, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ConnectionExt, Grab, GrabMode, ModMask};
use x11rb::rust_connection::RustConnection;

/// Keys other than letters: code in the settings, position on the keyboard, X11 symbol.
const KEYS: [(u8, K, u32); 50] = [
    (0x08, K::Backspace, 0xFF08), (0x09, K::Tab, 0xFF09), (0x0D, K::Enter, 0xFF0D), (0x13, K::Pause, 0xFF13), (0x1B, K::Escape, 0xFF1B),
    (0x20, K::Space, 0x20), (0x21, K::PageUp, 0xFF55), (0x22, K::PageDown, 0xFF56), (0x23, K::End, 0xFF57), (0x24, K::Home, 0xFF50),
    (0x25, K::ArrowLeft, 0xFF51), (0x26, K::ArrowUp, 0xFF52), (0x27, K::ArrowRight, 0xFF53), (0x28, K::ArrowDown, 0xFF54),
    (0x2D, K::Insert, 0xFF63), (0x2E, K::Delete, 0xFFFF), (0x91, K::ScrollLock, 0xFF14),
    (0x6A, K::NumpadMultiply, 0xFFAA), (0x6B, K::NumpadAdd, 0xFFAB), (0x6D, K::NumpadSubtract, 0xFFAD), (0x6E, K::NumpadDecimal, 0xFFAE),
    (0x6F, K::NumpadDivide, 0xFFAF), (0xAD, K::AudioVolumeMute, 0x1008FF12), (0xAE, K::AudioVolumeDown, 0x1008FF11),
    (0xAF, K::AudioVolumeUp, 0x1008FF13), (0xB0, K::MediaTrackNext, 0x1008FF17), (0xB1, K::MediaTrackPrevious, 0x1008FF16),
    (0xB3, K::MediaPlayPause, 0x1008FF14),
    (0x60, K::Numpad0, 0xFFB0), (0x61, K::Numpad1, 0xFFB1), (0x62, K::Numpad2, 0xFFB2), (0x63, K::Numpad3, 0xFFB3), (0x64, K::Numpad4, 0xFFB4),
    (0x65, K::Numpad5, 0xFFB5), (0x66, K::Numpad6, 0xFFB6), (0x67, K::Numpad7, 0xFFB7), (0x68, K::Numpad8, 0xFFB8), (0x69, K::Numpad9, 0xFFB9),
    (0x70, K::F1, 0xFFBE), (0x71, K::F2, 0xFFBF), (0x72, K::F3, 0xFFC0), (0x73, K::F4, 0xFFC1), (0x74, K::F5, 0xFFC2), (0x75, K::F6, 0xFFC3),
    (0x76, K::F7, 0xFFC4), (0x77, K::F8, 0xFFC5), (0x78, K::F9, 0xFFC6), (0x79, K::F10, 0xFFC7), (0x7A, K::F11, 0xFFC8), (0x7B, K::F12, 0xFFC9),
];
/// Digits go by position, as their symbols differ between keyboard layouts.
const DIGITS: [K; 10] = [K::Digit0, K::Digit1, K::Digit2, K::Digit3, K::Digit4, K::Digit5, K::Digit6, K::Digit7, K::Digit8, K::Digit9];
const LETTERS: [K; 26] = [
    K::KeyA, K::KeyB, K::KeyC, K::KeyD, K::KeyE, K::KeyF, K::KeyG, K::KeyH, K::KeyI, K::KeyJ, K::KeyK, K::KeyL, K::KeyM,
    K::KeyN, K::KeyO, K::KeyP, K::KeyQ, K::KeyR, K::KeyS, K::KeyT, K::KeyU, K::KeyV, K::KeyW, K::KeyX, K::KeyY, K::KeyZ,
];

/// The key's code in the settings, or 0 if it has none.
pub fn code(e: &KeyEvent) -> u8 {
    if let Key::Character(s) = e.key_without_modifiers() && let [c] = s.as_bytes() && c.is_ascii_alphabetic() { return c.to_ascii_uppercase() }
    let PhysicalKey::Code(k) = e.physical_key else { return 0 };
    let at = |list: &[K], first: u8| list.iter().position(|x| *x == k).map(|i| first + i as u8);
    at(&DIGITS, b'0').or_else(|| KEYS.iter().find(|x| x.1 == k).map(|x| x.0))
        // On a keyboard for another script, letters go by position as well.
        .or_else(|| at(&LETTERS, b'A').filter(|_| matches!(e.key_without_modifiers(), Key::Character(s) if !s.is_ascii())))
        .or(match k {
            K::NumpadEnter => Some(0x0D),
            K::ShiftLeft | K::ShiftRight => Some(0x10),
            K::ControlLeft | K::ControlRight => Some(0x11),
            K::AltLeft | K::AltRight => Some(0x12),
            K::SuperLeft | K::SuperRight => Some(0x5B),
            _ => None,
        }).unwrap_or(0)
}

/// Shortcuts that work while other programs have the focus. X11 only; Wayland has no such thing.
pub struct Global {
    x: Arc<RustConnection>,
    root: u32,
    /// Which action a keycode and its modifiers stand for.
    map: Arc<Mutex<Vec<(u8, u16, String)>>>,
}

fn mask(h: Hotkey) -> u16 {
    [(SHIFT, 1), (CTRL, 4), (ALT, 8), (WIN, 64)].iter().filter(|m| h.mods & m.0 != 0).map(|m| m.1).sum()
}

impl Global {
    pub fn new(pressed: impl Fn(String) + Send + 'static) -> Option<Global> {
        let (x, screen) = x11rb::connect(None).ok()?;
        let root = x.setup().roots[screen].root;
        let g = Global { x: Arc::new(x), root, map: Arc::default() };
        let (x, map) = (g.x.clone(), g.map.clone());
        std::thread::spawn(move || {
            let mut released = (0, 0);
            while let Ok(e) = x.wait_for_event() {
                match e {
                    Event::KeyRelease(e) => released = (e.detail, e.time),
                    // While a key is held, X11 sends a release and a press with the same time.
                    Event::KeyPress(e) if released != (e.detail, e.time) => {
                        let state = u16::from(e.state) & (1 | 4 | 8 | 64);
                        let hit = map.lock().unwrap().iter().find(|m| (m.0, m.1) == (e.detail, state)).map(|m| m.2.clone());
                        if let Some(a) = hit { pressed(a) }
                    }
                    _ => {}
                }
            }
        });
        Some(g)
    }

    /// Replaces all shortcuts. Returns the actions whose keys another program has.
    pub fn set(&self, keys: &BTreeMap<String, Hotkey>) -> Vec<String> { self.try_set(keys).unwrap_or_default() }

    fn try_set(&self, keys: &BTreeMap<String, Hotkey>) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let x = &self.x;
        x.ungrab_key(Grab::ANY, self.root, ModMask::ANY)?;
        x.flush()?;
        self.map.lock().unwrap().clear();
        if keys.is_empty() { return Ok(vec![]) }
        let (low, high) = (x.setup().min_keycode, x.setup().max_keycode);
        let table = x.get_keyboard_mapping(low, high - low + 1)?.reply()?;
        let per = table.keysyms_per_keycode as usize;
        let mut refused = vec![];
        for (action, h) in keys {
            let sym = KEYS.iter().find(|k| k.0 == h.vk).map(|k| k.2);
            let key = match h.vk {
                b'0' => Some(19),
                d @ b'1'..=b'9' => Some(d - b'1' + 10),
                // Any column, so that number pad keys and second layouts are found too.
                vk => (vk.is_ascii_uppercase()).then(|| vk.to_ascii_lowercase() as u32).or(sym)
                    .and_then(|s| table.keysyms.chunks(per).position(|c| c.contains(&s))).map(|i| i as u8 + low),
            };
            let Some(key) = key else { refused.push(action.clone()); continue };
            // Once for every state of Caps Lock and Num Lock.
            let grabs: Result<Vec<_>, _> = [0, 2, 16, 18].iter()
                .map(|lock| x.grab_key(true, self.root, ModMask::from(mask(*h) | lock), key, GrabMode::ASYNC, GrabMode::ASYNC)).collect();
            let ok = grabs?.into_iter().map(|c| c.check().is_ok()).fold(true, |a, b| a && b);
            if ok { self.map.lock().unwrap().push((key, mask(*h), action.clone())) } else { refused.push(action.clone()) }
        }
        Ok(refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn covers_every_named_key() {
        // F13 to F24 exist in the settings but on hardly any keyboard.
        for vk in (1..=254).filter(|vk| !crate::keys::key_name(*vk).starts_with("Key") && !(0x7C..=0x87).contains(vk)) {
            assert!(vk.is_ascii_alphanumeric() || KEYS.iter().any(|k| k.0 == vk), "{}", crate::keys::key_name(vk));
        }
    }
}
