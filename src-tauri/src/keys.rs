//! The user's own hotkeys: one key or mouse button, or several held together.

use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

/// Names for Windows' key codes. The first code with a name is the one a name stands for.
const NAMES: &[(&str, u16)] = &[
  ("Ctrl", 0x11),
  ("Shift", 0x10),
  ("Alt", 0x12),
  ("Left Ctrl", 0xA2),
  ("Right Ctrl", 0xA3),
  ("Left Shift", 0xA0),
  ("Right Shift", 0xA1),
  ("Left Alt", 0xA4),
  ("Right Alt", 0xA5),
  ("Left Win", 0x5B),
  ("Right Win", 0x5C),
  ("Middle mouse", 0x04),
  ("Mouse 4", 0x05),
  ("Mouse 5", 0x06),
  ("Space", 0x20),
  ("Enter", 0x0D),
  ("Tab", 0x09),
  ("Backspace", 0x08),
  ("Caps Lock", 0x14),
  ("Scroll Lock", 0x91),
  ("Num Lock", 0x90),
  ("Pause", 0x13),
  ("Print Screen", 0x2C),
  ("Insert", 0x2D),
  ("Delete", 0x2E),
  ("Home", 0x24),
  ("End", 0x23),
  ("Page Up", 0x21),
  ("Page Down", 0x22),
  ("Left", 0x25),
  ("Up", 0x26),
  ("Right", 0x27),
  ("Down", 0x28),
  ("Menu", 0x5D),
  ("Num Times", 0x6A),
  ("Num Plus", 0x6B),
  ("Num Minus", 0x6D),
  ("Num Dot", 0x6E),
  ("Num Slash", 0x6F),
  (";", 0xBA),
  ("=", 0xBB),
  (",", 0xBC),
  ("-", 0xBD),
  (".", 0xBE),
  ("/", 0xBF),
  ("`", 0xC0),
  ("[", 0xDB),
  ("\\", 0xDC),
  ("]", 0xDD),
  ("'", 0xDE),
];

const ESCAPE: u16 = 0x1B;

fn name(vk: u16) -> String {
  if let Some((name, _)) = NAMES.iter().find(|(_, k)| *k == vk) {
    return (*name).to_owned();
  }
  match vk {
    0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
    0x60..=0x69 => format!("Num {}", vk - 0x60),
    0x70..=0x87 => format!("F{}", vk - 0x6F),
    _ => format!("Key {vk}"),
  }
}

fn code(text: &str) -> Option<u16> {
  (1..=0xFE).find(|vk| name(*vk).eq_ignore_ascii_case(text))
}

fn down(vk: u16) -> bool {
  unsafe { GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000 != 0 }
}

fn is_modifier(vk: u16) -> bool {
  matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

fn is_mouse(vk: u16) -> bool {
  matches!(vk, 1 | 2 | 4..=6)
}

/// Either side of Ctrl, Shift and Alt will do.
fn either_side(vk: u16) -> u16 {
  match vk {
    0xA0 | 0xA1 => 0x10,
    0xA2 | 0xA3 => 0x11,
    0xA4 | 0xA5 => 0x12,
    _ => vk,
  }
}

/// Keys that count when they are all held down.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Combo(Vec<u16>);

impl Combo {
  /// "Right Ctrl", "Ctrl+Shift+Space", "Mouse 4"
  pub fn parse(text: &str) -> Option<Self> {
    let keys: Option<Vec<u16>> = text.split('+').map(|k| code(k.trim())).collect();
    keys.map(Self)
  }

  pub fn name(&self) -> String {
    self
      .0
      .iter()
      .map(|k| name(*k))
      .collect::<Vec<_>>()
      .join("+")
  }

  pub fn held(&self) -> bool {
    self.0.iter().all(|k| down(*k))
  }

  /// Is this a part of another shortcut, such as the Ctrl of Ctrl+C?
  pub fn in_other_shortcut(&self) -> bool {
    self.0.iter().all(|k| is_modifier(*k))
      && (7..=0xFE).any(|vk| down(vk) && !is_modifier(vk) && !matches!(vk, 0xE5 | 0xFC..=0xFE))
  }

  /// Would pressing one also press the other? Ctrl alone is fine beside Ctrl+Space: see `in_other_shortcut`.
  pub fn overlaps(&self, other: &Self) -> bool {
    let plain = |c: &Self| c.0.iter().all(|k| is_modifier(*k));
    let within = |a: &Self, b: &Self| {
      a.0.iter().all(|k| {
        b.0
          .iter()
          .any(|o| k == o || *k == either_side(*o) || either_side(*k) == *o)
      }) && (!plain(a) || plain(b))
    };
    within(self, other) || within(other, self)
  }

  /// Why these keys can't be used, if they can't.
  pub fn problem(&self) -> Option<&'static str> {
    let typing = |vk: &u16| matches!(vk, 0x08 | 0x09 | 0x0D | 0x20..=0x28 | 0x2E | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xDE);
    let strong = self
      .0
      .iter()
      .any(|k| is_modifier(*k) && either_side(*k) != 0x10);
    if self.0.len() > 4 {
      Some("That's a lot of keys. Use four at most.")
    } else if !strong && self.0.iter().any(typing) {
      Some("You need that key for typing. Add Ctrl or Alt, or pick another.")
    } else if self.0.len() == 1 && matches!(self.0[0], 0x5B | 0x5C) {
      Some("The Windows key alone opens the Start menu. Pick another.")
    } else {
      None
    }
  }

  /// Wait for the user to press the keys they want; they count once one is let go. Esc or `patience` gives up.
  pub fn record(patience: Duration) -> Option<Self> {
    let end = Instant::now() + patience;
    let pressed = || {
      (4..=0xFE)
        .filter(|vk| down(*vk) && !matches!(vk, 0x10..=0x12 | 0xE5 | 0xFC..=0xFE))
        .collect::<Vec<u16>>()
    };
    let mut most: Vec<u16> = Vec::new();
    while !pressed().is_empty() && Instant::now() < end {
      std::thread::sleep(Duration::from_millis(10)); // what they held before
    }
    while Instant::now() < end {
      std::thread::sleep(Duration::from_millis(10));
      let now = pressed();
      if now.contains(&ESCAPE) {
        return None;
      }
      if now.len() < most.len() {
        return Some(Self::tidy(most));
      }
      most = now;
    }
    None
  }

  /// Modifiers first; their side only matters when there is nothing but modifiers.
  fn tidy(keys: Vec<u16>) -> Self {
    let (mut mods, rest): (Vec<u16>, Vec<u16>) = keys.into_iter().partition(|k| is_modifier(*k));
    if !rest.is_empty() {
      mods = mods.into_iter().map(either_side).collect();
    }
    let place = |k: &u16| {
      [0x11, 0x12, 0x10]
        .iter()
        .position(|m| *m == either_side(*k))
        .unwrap_or(3)
    };
    mods.sort_by_key(place);
    mods.dedup();
    mods.extend(rest);
    Self(mods)
  }
}

/// Keeps the keys from also reaching the program in front, where Windows allows it. Belongs to the thread that made it.
pub struct Claim(Option<i32>);

impl Claim {
  pub fn new(id: i32, combo: &Combo) -> Self {
    let mut mods = MOD_NOREPEAT;
    let mut main = Vec::new();
    for k in &combo.0 {
      match either_side(*k) {
        0x10 => mods |= MOD_SHIFT,
        0x11 => mods |= MOD_CONTROL,
        0x12 => mods |= MOD_ALT,
        0x5B | 0x5C => mods |= MOD_WIN,
        _ => main.push(*k),
      }
    }
    let [key] = main[..] else { return Self(None) };
    if is_mouse(key) {
      return Self(None);
    }
    let ok = unsafe { RegisterHotKey(None, id, mods, u32::from(key)) }.is_ok();
    Self(ok.then_some(id))
  }
}

impl Drop for Claim {
  fn drop(&mut self) {
    if let Some(id) = self.0 {
      let _ = unsafe { UnregisterHotKey(None, id) };
    }
  }
}

/// Claimed keys also arrive as messages; nobody needs them.
pub fn drop_messages() {
  let mut m = MSG::default();
  while unsafe { PeekMessageW(&mut m, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool() } {}
}

#[cfg(test)]
mod tests {
  use super::*;

  fn combo(text: &str) -> Combo {
    Combo::parse(text).expect("known keys")
  }

  #[test]
  fn names_go_both_ways() {
    for text in [
      "Right Ctrl",
      "Ctrl+Shift+Space",
      "Mouse 4",
      "F13",
      "Ctrl+Alt+K",
      "Num 5",
      "Left Ctrl+Left Win",
      "Ctrl+Num Dot",
    ] {
      assert_eq!(combo(text).name(), text);
    }
    assert_eq!(combo("right ctrl"), combo("Right Ctrl"));
    assert_eq!(Combo::parse("Ctrl+Nothing"), None);
  }

  #[test]
  fn typing_keys_need_help() {
    for text in ["K", "Space", "Shift+K", "Enter", "Num 5", "Left Win"] {
      assert!(combo(text).problem().is_some(), "{text}");
    }
    for text in [
      "Ctrl+K",
      "F9",
      "Caps Lock",
      "Mouse 5",
      "Right Alt",
      "Ctrl+Shift+Space",
      "Left Win+Left Alt",
    ] {
      assert_eq!(combo(text).problem(), None, "{text}");
    }
  }

  #[test]
  fn overlapping_keys_are_noticed() {
    assert!(combo("F9").overlaps(&combo("Ctrl+F9")));
    assert!(combo("Right Ctrl").overlaps(&combo("Right Ctrl+Right Alt")));
    assert!(!combo("Right Ctrl").overlaps(&combo("Ctrl+Shift+Space")));
    assert!(combo("F9").overlaps(&combo("F9")));
    assert!(!combo("F9").overlaps(&combo("F10")));
    assert!(!combo("Right Alt").overlaps(&combo("Ctrl+Shift+Space")));
  }

  #[test]
  fn recorded_keys_are_tidied() {
    assert_eq!(
      Combo::tidy(vec![0x20, 0xA0, 0xA3]).name(),
      "Ctrl+Shift+Space"
    );
    assert_eq!(Combo::tidy(vec![0xA3]).name(), "Right Ctrl");
    assert_eq!(Combo::tidy(vec![0x5B, 0xA2]).name(), "Left Ctrl+Left Win");
  }
}
