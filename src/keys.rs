//! Global shortcuts: which actions exist, how key combinations are written, and the default set.

pub const ALT: u8 = 1; // the same bits as RegisterHotKey and the legacy HK_ settings
pub const CTRL: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;

const MODS: [(u8, &str); 4] = [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WIN, "Win")];

/// Everything bindable apart from the profiles, whose ids are `profile:<id>`.
pub const ACTIONS: [(&str, &str); 12] = [
    ("firmware", "Firmware control"),
    ("profile", "Profile control"),
    ("manual", "Manual control"),
    ("firmware-profile", "Toggle firmware / profile"),
    ("firmware-manual", "Toggle firmware / manual"),
    ("manual-profile", "Toggle manual / profile"),
    ("next", "Next profile"),
    ("previous", "Previous profile"),
    ("last", "Last used profile"),
    ("level-up", "Manual level up"),
    ("level-down", "Manual level down"),
    ("window", "Show or hide window"),
];

/// Virtual-key codes with a name. Letters, digits, F-keys and the number pad follow a pattern.
const NAMES: [(u8, &str); 28] = [
    (0x08, "Backspace"), (0x09, "Tab"), (0x0D, "Enter"), (0x13, "Pause"), (0x1B, "Esc"), (0x20, "Space"), (0x21, "PgUp"), (0x22, "PgDn"),
    (0x23, "End"), (0x24, "Home"), (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"), (0x2D, "Ins"), (0x2E, "Del"),
    (0x6A, "Num*"), (0x6B, "NumPlus"), (0x6D, "Num-"), (0x6E, "Num."), (0x6F, "Num/"), (0x91, "ScrollLock"),
    (0xAD, "Mute"), (0xAE, "VolumeDown"), (0xAF, "VolumeUp"), (0xB0, "NextTrack"), (0xB1, "PreviousTrack"), (0xB3, "PlayPause"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hotkey { pub mods: u8, pub vk: u8 }

impl Hotkey {
    pub fn parse(s: &str) -> Option<Hotkey> {
        let mut mods = 0;
        let mut parts = s.split('+').map(str::trim).peekable();
        while let Some(p) = parts.next() {
            if parts.peek().is_some() {
                mods |= MODS.iter().find(|m| m.1.eq_ignore_ascii_case(p))?.0;
            } else {
                return Some(Hotkey { mods, vk: key_code(p)? }).filter(Hotkey::usable);
            }
        }
        None
    }

    pub fn text(&self) -> String { format!("{}{}", mods_text(self.mods), key_name(self.vk)) }

    /// A shortcut takes its keys away from every other program, so it must not be one people type with.
    pub fn usable(&self) -> bool {
        let stands_alone = matches!(self.vk, 0x70..=0x87 | 0xA6..=0xB7 | 0x13 | 0x91);
        !is_modifier(self.vk) && self.vk != 0 && (stands_alone || self.mods & (CTRL | ALT | WIN) != 0)
    }
}

pub fn is_modifier(vk: u8) -> bool { matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0xA0..=0xA5) }

pub fn mods_text(mods: u8) -> String {
    MODS.iter().filter(|m| mods & m.0 != 0).map(|m| format!("{}+", m.1)).collect()
}

pub fn key_name(vk: u8) -> String {
    match vk {
        b'0'..=b'9' | b'A'..=b'Z' => (vk as char).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => NAMES.iter().find(|n| n.0 == vk).map_or_else(|| format!("Key{vk}"), |n| n.1.into()),
    }
}

fn key_code(s: &str) -> Option<u8> { (1..=254).find(|&vk| key_name(vk).eq_ignore_ascii_case(s)) }

/// The combination an action has until the user changes it.
pub fn default_for(action: &str) -> Option<Hotkey> {
    let vk = match action {
        "firmware" => b'B',
        "profile" => b'S',
        "manual" => b'M',
        _ => {
            let id = action.strip_prefix("profile:")?;
            b'1' + crate::config::BUILTINS.iter().position(|b| b.id == id)? as u8
        }
    };
    Some(Hotkey { mods: CTRL | SHIFT, vk })
}

/// Legacy "HK_...=6 B" values: modifier bits as one digit, a separator, then the key.
pub fn parse_legacy(v: &str) -> Option<Hotkey> {
    let mut c = v.chars();
    let mods = c.next()?.to_digit(10).filter(|m| *m > 0)? as u8 & 15;
    c.next()?;
    let vk = key_code(c.as_str().split_whitespace().next()?)?;
    Some(Hotkey { mods, vk }).filter(Hotkey::usable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_survives_a_round_trip() {
        for vk in 1..=254 {
            let h = Hotkey { mods: CTRL | WIN, vk };
            assert_eq!(Hotkey::parse(&h.text()), h.usable().then_some(h), "{}", h.text());
        }
        assert_eq!(Hotkey::parse(" shift + ctrl+pgup"), Some(Hotkey { mods: CTRL | SHIFT, vk: 0x21 }));
    }
    #[test]
    fn refuses_keys_needed_for_typing() {
        for s in ["A", "Shift+A", "Ctrl", "Ctrl+", "+", "", "none", "Hyper+A", "Shift+Space"] { assert_eq!(Hotkey::parse(s), None, "{s}") }
        for s in ["F9", "Shift+F24", "Pause", "Mute", "Alt+1"] { assert!(Hotkey::parse(s).is_some(), "{s}") }
    }
    #[test]
    fn legacy_values() {
        assert_eq!(parse_legacy("6 B"), Hotkey::parse("Ctrl+Shift+B"));
        assert_eq!(parse_legacy("3 F11"), Hotkey::parse("Ctrl+Alt+F11"));
        assert_eq!(parse_legacy("0 B"), None);
        assert_eq!(parse_legacy("6"), None);
    }
}
