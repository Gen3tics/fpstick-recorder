//! What the person chose in the set-up window. Kept between runs in a small file of its own.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Seconds between pressing Record and the recording starting: time to get back into the game.
pub const COUNTDOWN_S: u64 = 5;
/// A recording ends by itself after this long, so a forgotten one does not run all night.
pub const CAP_S: u64 = 45 * 60;
/// How long the stop key is held when "hold to stop" is on.
pub const HOLD_MS: u64 = 1000;
/// How often the stop key is looked at while recording, in milliseconds. A key that must be held for a
/// second is found by a look every tenth of a second; a single press needs a look often enough not to miss it.
pub const LOOK_HOLD_MS: u32 = 100;
pub const LOOK_PRESS_MS: u32 = 25;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    InQueue,
    InMatch,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Length {
    Minutes(u64),
    WholeMatch,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Choices {
    pub place: Place,
    /// "Game network stats": the times and sizes of the game's packets.
    pub network: bool,
    pub length: Length,
    /// Windows virtual-key code of the stop key. 0x06 is the mouse's front side button.
    pub stop_key: u16,
    pub hold_to_stop: bool,
    pub map: String,
    pub mode: String,
    /// A custom game's import code. Kept from one recording to the next: the same code is played again and again.
    pub code: String,
    pub process: String,
    /// Where Send goes. Empty: the run-page program on this PC. Otherwise the address of a run-page server,
    /// such as http://192.168.1.20:8770.
    pub send_to: String,
}

impl Default for Choices {
    fn default() -> Self {
        Choices {
            place: Place::InQueue,
            network: true,
            length: Length::WholeMatch,
            stop_key: 0x06,
            hold_to_stop: true,
            map: String::new(),
            mode: String::new(),
            code: String::new(),
            process: "Overwatch.exe".into(),
            send_to: String::new(),
        }
    }
}

impl Choices {
    /// Choosing where you are presets the rest: from the queue a whole match, in a match a timed stretch.
    pub fn pick_place(&mut self, place: Place) {
        self.place = place;
        match place {
            Place::InQueue => self.length = Length::WholeMatch,
            Place::InMatch => {
                if self.length == Length::WholeMatch {
                    self.length = Length::Minutes(2)
                }
            }
        }
    }

    /// The fixed length in seconds, or None for "until the stop key".
    pub fn seconds(&self) -> Option<u64> {
        match self.length {
            Length::Minutes(m) => Some(m.clamp(1, CAP_S / 60) * 60),
            Length::WholeMatch => None,
        }
    }

    pub fn file() -> PathBuf {
        crate::platform::appdata_dir().join("choices.json")
    }

    pub fn load() -> Choices {
        let mut c: Choices = std::fs::read(Self::file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // the mode is chosen from the game's own list since 15 Nov 2026: text typed in before that is dropped
        if crate::modes::find(&c.mode).is_none() {
            c.mode.clear();
        }
        c
    }

    /// The map to say for this recording: none in a mode that has no map to name, whatever was typed earlier.
    pub fn map_said(&self) -> &str {
        if crate::modes::has_map(&self.mode) { self.map.trim() } else { "" }
    }

    /// What was played is asked afresh after every recording: when a new one starts, the mode and the map of the last
    /// are let go, so neither goes out with another match by oversight (Luka, 11 Dec 2026: a remembered mode hid the
    /// list of modes and left Send ready). A custom game's import code is kept; it is only offered once "Custom game"
    /// has been chosen again.
    pub fn forget_what_was_played(&mut self) {
        self.mode.clear();
        self.map.clear();
    }

    /// The import code to say for this recording: only for a custom game.
    pub fn code_said(&self) -> String {
        if crate::modes::has_code(&self.mode) { crate::modes::code_shown(&self.code) } else { String::new() }
    }

    pub fn save(&self) {
        let f = Self::file();
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(f, b);
        }
    }
}

/// What a stop key is called on screen.
pub fn key_name(vk: u16) -> String {
    match vk {
        0x04 => "Mouse 3 · middle button".into(),
        0x05 => "Mouse 4 · back side button".into(),
        0x06 => "Mouse 5 · front side button".into(),
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x13 => "Pause".into(),
        0x14 => "Caps Lock".into(),
        0x20 => "Space".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left arrow".into(),
        0x26 => "Up arrow".into(),
        0x27 => "Right arrow".into(),
        0x28 => "Down arrow".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x30..=0x39 | 0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x60..=0x69 => format!("Numpad {}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x90 => "Num Lock".into(),
        0x91 => "Scroll Lock".into(),
        _ => format!("Key {:#04x}", vk),
    }
}

/// The stop key named by a key press in the recorder's own window, by the name the window gives the key
/// ("P", "7", "F9", "Insert"). A new stop key is learnt this way, as any program hears a key pressed in its own
/// window. None: a key that cannot be the stop key (punctuation, whose place depends on the keyboard's country).
pub fn key_from_window(name: &str) -> Option<u16> {
    let vk = match name {
        "Backspace" => 0x08,
        "Tab" => 0x09,
        "Enter" => 0x0D,
        "Space" => 0x20,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "Left" => 0x25,
        "Up" => 0x26,
        "Right" => 0x27,
        "Down" => 0x28,
        "Insert" => 0x2D,
        "Delete" => 0x2E,
        _ => match name.as_bytes() {
            [c] if c.is_ascii_uppercase() || c.is_ascii_digit() => *c as u16,
            [b'F', number @ ..] => match std::str::from_utf8(number).ok().and_then(|n| n.parse::<u16>().ok()) {
                Some(n @ 1..=24) => 0x6F + n,
                _ => return None,
            },
            _ => return None,
        },
    };
    key_allowed(vk).then_some(vk)
}

/// The stop key named by a mouse button pressed in the recorder's own window: the third button (the wheel) and
/// the two side buttons. The two main buttons cannot be the stop key.
pub fn key_from_mouse_button(number: u8) -> Option<u16> {
    matches!(number, 3..=5).then_some(number as u16 + 1)
}

/// A second key that stops a recording as well: a digit's twin on the number pad. The window does not say which
/// of the two was pressed when the stop key was chosen, so either one stops.
pub fn stop_twin(vk: u16) -> Option<u16> {
    (0x30..=0x39).contains(&vk).then_some(vk + 0x30)
}

/// Keys that may be chosen as the stop key: not the two main mouse buttons, not the modifier keys.
pub fn key_allowed(vk: u16) -> bool {
    !matches!(vk, 0x00..=0x03 | 0x10..=0x12 | 0x1B | 0x5B | 0x5C | 0xA0..=0xA5 | 0xFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_you_are_presets_the_length() {
        let mut c = Choices::default();
        assert_eq!((c.length, c.seconds()), (Length::WholeMatch, None));
        c.pick_place(Place::InMatch);
        assert_eq!(c.seconds(), Some(120));
        c.length = Length::Minutes(5);
        c.pick_place(Place::InMatch);
        assert_eq!(c.seconds(), Some(300));
        c.pick_place(Place::InQueue);
        assert_eq!(c.length, Length::WholeMatch);
    }

    #[test]
    fn choices_survive_a_round_trip_and_an_old_file() {
        let c = Choices { map: "King's Row".into(), stop_key: 0x75, ..Choices::default() };
        let back: Choices = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        let old: Choices = serde_json::from_str("{\"map\":\"Ilios\"}").unwrap();
        assert_eq!((old.map.as_str(), old.stop_key, old.hold_to_stop), ("Ilios", 0x06, true));
        // a file saved by a version that still pinged the route names "pings": it is read all the same
        let older: Choices = serde_json::from_str("{\"map\":\"Ilios\",\"pings\":true}").unwrap();
        assert_eq!(older.map.as_str(), "Ilios");
    }

    #[test]
    fn a_stop_key_is_learnt_from_a_press_in_the_window() {
        assert_eq!((key_from_window("P"), key_from_window("7"), key_from_window("F9"), key_from_window("F24")), (Some(0x50), Some(0x37), Some(0x78), Some(0x87)));
        assert_eq!((key_from_window("Insert"), key_from_window("Space"), key_from_window("Left")), (Some(0x2D), Some(0x20), Some(0x25)));
        assert_eq!(key_from_window("F"), Some(0x46), "the letter F is a key of its own, not an F key without a number");
        for no in ["Escape", "Comma", "Minus", "F0", "F25", "p", "", "PP", "Copy"] {
            assert_eq!(key_from_window(no), None, "{}", no);
        }
        assert_eq!((key_from_mouse_button(1), key_from_mouse_button(2), key_from_mouse_button(3), key_from_mouse_button(4), key_from_mouse_button(5), key_from_mouse_button(6)), (None, None, Some(0x04), Some(0x05), Some(0x06), None));
        // every key that can be learnt has a proper name, and is one the recording will listen for
        for name in ["P", "7", "F9", "Insert", "Space", "Left", "Up", "Right", "Down", "Tab", "Enter", "Backspace", "Home", "End", "PageUp", "PageDown", "Delete"] {
            let vk = key_from_window(name).unwrap();
            assert!(key_allowed(vk) && !key_name(vk).starts_with("Key 0x"), "{}", name);
        }
        assert_eq!((stop_twin(0x37), stop_twin(0x50), stop_twin(0x06)), (Some(0x67), None, None));
    }

    #[test]
    fn a_new_recording_starts_with_nothing_chosen() {
        let mut c = Choices { mode: "Competitive 6v6".into(), map: "King's Row".into(), code: "VAXTA".into(), ..Choices::default() };
        c.forget_what_was_played();
        assert!(c.mode.is_empty() && c.map.is_empty(), "neither the mode nor the map of the last recording is carried over");
        assert!(crate::modes::find(&c.mode).is_none() && c.map_said().is_empty() && c.code_said().is_empty(), "so nothing is said until it is chosen again");
        c.mode = "Custom game".into();
        assert_eq!(c.code_said(), "VAXTA", "the import code comes back once Custom game is chosen");
    }

    #[test]
    fn keys_have_names() {
        assert_eq!(key_name(0x06), "Mouse 5 · front side button");
        assert_eq!(key_name(0x7A), "F11");
        assert_eq!(key_name(0x4B), "K");
        assert!(!key_allowed(0x01) && !key_allowed(0x1B) && key_allowed(0x06));
    }
}
