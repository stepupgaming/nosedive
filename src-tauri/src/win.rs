//! Windows on the screen, and the keyboard.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
  GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
  PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::words::ratio;

pub static BROWSERS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
  HashMap::from([
    ("msedge.exe", "Microsoft Edge"),
    ("chrome.exe", "Google Chrome"),
    ("brave.exe", "Brave"),
    ("firefox.exe", "Mozilla Firefox"),
    ("vivaldi.exe", "Vivaldi"),
  ])
});
static DASH: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"\s+[-—]\s+").expect("a valid pattern"));

/// A window's number; plain, so it can be kept and sent between threads.
pub type Id = isize;

fn hwnd(w: Id) -> HWND {
  HWND(w as *mut c_void)
}

pub fn squash(s: &str) -> String {
  s.to_lowercase()
    .chars()
    .filter(|c| c.is_ascii_alphanumeric())
    .collect()
}

/// A title's parts: "notes.txt - Notepad" is "notes.txt" and "Notepad".
pub fn parts(title: &str) -> Vec<&str> {
  DASH.split(title).collect()
}

pub fn title(w: Id) -> String {
  let mut b = [0u16; 300];
  // SAFETY: any number is fine here, a wrong one gives an empty title. The same goes for the calls below.
  let n = unsafe { GetWindowTextW(hwnd(w), &mut b) };
  String::from_utf16_lossy(&b[..n as usize])
}

/// The program a window belongs to, like "notepad.exe".
pub fn exe(w: Id) -> String {
  let mut path = [0u16; 600];
  let mut n = path.len() as u32;
  let ok = unsafe {
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd(w), Some(&mut pid));
    let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
      return String::new();
    };
    let ok =
      QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut n).is_ok();
    let _ = CloseHandle(p);
    ok
  };
  let path = if ok {
    String::from_utf16_lossy(&path[..n as usize])
  } else {
    String::new()
  };
  path.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

pub fn is_browser(w: Id) -> bool {
  BROWSERS.contains_key(exe(w).as_str())
}

/// Every visible window with a title, front first.
fn all() -> Vec<Id> {
  unsafe extern "system" fn add(w: HWND, out: LPARAM) -> BOOL {
    // SAFETY: `out` is the list below, alive for the whole enumeration.
    let out = unsafe { &mut *(out.0 as *mut Vec<Id>) };
    if unsafe { IsWindowVisible(w).as_bool() && GetWindowTextLengthW(w) > 0 } {
      out.push(w.0 as Id);
    }
    true.into()
  }
  let mut out: Vec<Id> = Vec::new();
  let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut out as isize)) };
  out
}

pub fn visible() -> HashSet<Id> {
  all().into_iter().collect()
}

/// The windows a person would say are open, with their names, front first; not this program's own.
pub fn open() -> Vec<(Id, String)> {
  let me = unsafe { GetCurrentProcessId() };
  let counts = |w: &Id| unsafe {
    let (mut pid, mut hidden) = (0, 0u32);
    GetWindowThreadProcessId(hwnd(*w), Some(&mut pid));
    // store apps keep invisible windows around
    let _ = DwmGetWindowAttribute(hwnd(*w), DWMWA_CLOAKED, (&raw mut hidden).cast(), 4);
    let tool = GetWindowLongW(hwnd(*w), GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
    pid != me && hidden == 0 && !tool && title(*w) != "Program Manager"
  };
  all()
    .into_iter()
    .filter(counts)
    .map(|w| (w, label(w)))
    .collect()
}

/// A window's title as a person would read it: one line, not too long, with the app's name at the end.
pub fn label(w: Id) -> String {
  static JUNK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\x{200b}-\x{200f}\x{202a}-\x{202e}\x00-\x1f|]+").expect("a valid pattern")
  });
  static MORE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" and \d+ more pages?\b").expect("a valid pattern"));
  let whole = title(w);
  let t = JUNK.replace_all(&whole, "");
  let t = MORE.replace_all(t.trim(), "").into_owned();
  let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>().trim().to_owned();
  let mut p = parts(&t);
  if let Some(browser) = BROWSERS.get(exe(w).as_str()) {
    if p.last() == Some(browser) && p.len() > 1 {
      p.pop();
      if p.len() > 1
        && p
          .last()
          .is_some_and(|x| *x == "Personal" || *x == "Work" || x.starts_with("Profile "))
      {
        p.pop();
      }
    }
    return format!("{} - {browser}", cut(&p.join(" - "), 50));
  }
  if t.chars().count() <= 60 {
    return t;
  }
  match p.pop() {
    Some(last) if !p.is_empty() => format!("{} - {}", cut(&p.join(" - "), 40), cut(last, 30)),
    _ => cut(&t, 60),
  }
}

/// The open window meant by a spoken name: the front one of the best matches. `least` 2: no guessing at near misses.
pub fn find<'a>(name: &str, open: &'a [(Id, String)], least: u8) -> Option<&'a (Id, String)> {
  static EXTRA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(the|my|this)\s+|(\s+(app|application|program|window|tab|page|website|site))+$")
      .expect("a valid pattern")
  });
  let lower = name.to_lowercase();
  let n = EXTRA.replace_all(lower.trim_matches([' ', '.']), "");
  if n == "browser" || n == "web browser" {
    return open.iter().find(|w| is_browser(w.0));
  }
  let q = squash(&n);
  if q.is_empty() {
    return None;
  }
  let score = |w: &(Id, String)| {
    let mut p: Vec<String> = parts(&w.1).into_iter().map(squash).collect();
    p.push(squash(exe(w.0).trim_end_matches(".exe")));
    let whole = squash(&w.1);
    if q == whole || p.contains(&q) {
      4
    } else if p
      .iter()
      .any(|x| x.len() > 3 && (x.starts_with(&q) || q.starts_with(x.as_str())))
    {
      3
    } else if q.len() > 2 && whole.contains(&q) {
      2
    } else {
      u8::from(p.iter().any(|x| ratio(&q, x) >= 0.8))
    }
  };
  // of equals the first: the front one
  let best = open
    .iter()
    .map(|w| (score(w), w))
    .rev()
    .max_by_key(|s| s.0)?;
  (best.0 >= least).then_some(best.1)
}

pub fn front() -> Id {
  unsafe { GetForegroundWindow().0 as Id }
}

pub fn exists(w: Id) -> bool {
  unsafe { IsWindow(Some(hwnd(w))).as_bool() }
}

pub fn shown(w: Id) -> bool {
  unsafe { IsWindowVisible(hwnd(w)).as_bool() }
}

pub fn maximised(w: Id) -> bool {
  unsafe { IsZoomed(hwnd(w)).as_bool() }
}

pub fn minimise(w: Id) {
  let _ = unsafe { ShowWindow(hwnd(w), SW_MINIMIZE) };
}

pub fn restore(w: Id, maximised: bool) {
  let _ = unsafe {
    ShowWindow(
      hwnd(w),
      if maximised {
        SW_SHOWMAXIMIZED
      } else {
        SW_RESTORE
      },
    )
  };
}

/// Bring a window to the front. Windows only lets the program with the newest input do that, hence the key nobody uses.
pub fn bring(w: Id) -> bool {
  if unsafe { IsIconic(hwnd(w)).as_bool() } {
    restore(w, false);
  }
  for _ in 0..10 {
    if front() == w {
      return true;
    }
    press(VIRTUAL_KEY(0xE8));
    let _ = unsafe { SetForegroundWindow(hwnd(w)) };
    std::thread::sleep(Duration::from_millis(50));
  }
  front() == w
}

/// Ask a window to close. An app with unsaved work can still say no.
pub fn ask_to_close(w: Id) {
  let _ = unsafe { PostMessageW(Some(hwnd(w)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// The browser's or File Explorer's own "back" and "forward".
pub fn go(w: Id, back: bool) {
  const WM_APPCOMMAND: u32 = 0x319;
  let command = if back { 1 } else { 2 };
  let _ = unsafe {
    PostMessageW(
      Some(hwnd(w)),
      WM_APPCOMMAND,
      WPARAM(w as usize),
      LPARAM(command << 16),
    )
  };
}

/// Turn the mouse wheel over the middle of a window; down is negative.
pub fn wheel(w: Id, notches: i32) {
  use windows::Win32::Foundation::{POINT, RECT};
  let mut r = RECT::default();
  unsafe {
    if GetWindowRect(hwnd(w), &mut r).is_err() {
      return;
    }
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let at = WindowFromPoint(POINT { x, y });
    let to = if GetAncestor(at, GA_ROOT) == hwnd(w) {
      at
    } else {
      hwnd(w)
    };
    let place = LPARAM((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize);
    for _ in 0..notches.abs() {
      let turn = (120 * notches.signum()) as i16 as u16 as usize;
      let _ = PostMessageW(Some(to), WM_MOUSEWHEEL, WPARAM(turn << 16), place);
      std::thread::sleep(Duration::from_millis(12));
    }
  }
}

// --- the keyboard

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
  INPUT {
    r#type: INPUT_KEYBOARD,
    Anonymous: INPUT_0 {
      ki: KEYBDINPUT {
        wVk: vk,
        wScan: scan,
        dwFlags: flags,
        time: 0,
        dwExtraInfo: 0,
      },
    },
  }
}

fn send(keys: &[INPUT]) -> bool {
  unsafe { SendInput(keys, size_of::<INPUT>() as i32) == keys.len() as u32 }
}

const DOWN: KEYBD_EVENT_FLAGS = KEYBD_EVENT_FLAGS(0);

pub fn press(vk: VIRTUAL_KEY) -> bool {
  send(&[key(vk, 0, DOWN), key(vk, 0, KEYEVENTF_KEYUP)])
}

/// A shortcut: `chord(&[VK_CONTROL], 'W')`.
pub fn chord(held: &[VIRTUAL_KEY], letter: char) -> bool {
  let vk = VIRTUAL_KEY(letter as u16);
  let mut keys: Vec<INPUT> = held.iter().map(|k| key(*k, 0, DOWN)).collect();
  keys.extend([key(vk, 0, DOWN), key(vk, 0, KEYEVENTF_KEYUP)]);
  keys.extend(held.iter().rev().map(|k| key(*k, 0, KEYEVENTF_KEYUP)));
  send(&keys)
}

/// One character as a key press of the keyboard layout in use. One it has no key for goes as itself, slowly, because
/// Windows 11's Notepad garbles those when they come fast.
pub fn type_char(c: char) -> bool {
  let mut units = [0u16; 2];
  let units = c.encode_utf16(&mut units);
  let found = if units.len() == 1 {
    unsafe { VkKeyScanW(units[0]) as u16 }
  } else {
    0xFFFF
  };
  if found == 0xFFFF || found >> 8 > 1 {
    std::thread::sleep(Duration::from_millis(30));
    let ok = units.iter().all(|u| {
      let up = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
      send(&[
        key(VIRTUAL_KEY(0), *u, KEYEVENTF_UNICODE),
        key(VIRTUAL_KEY(0), *u, up),
      ])
    });
    std::thread::sleep(Duration::from_millis(30));
    return ok;
  }
  let vk = VIRTUAL_KEY(found & 0xFF);
  let caps = unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 == 1 && c.is_alphabetic();
  let shift = (found >> 8 == 1) != caps;
  let scan = |vk: VIRTUAL_KEY| unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) as u16 };
  let mut keys = vec![key(vk, scan(vk), DOWN), key(vk, scan(vk), KEYEVENTF_KEYUP)];
  if shift {
    keys.insert(0, key(VK_SHIFT, scan(VK_SHIFT), DOWN));
    keys.push(key(VK_SHIFT, scan(VK_SHIFT), KEYEVENTF_KEYUP));
  }
  send(&keys)
}

/// Is Esc down right now?
pub fn escape_down() -> bool {
  unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) as u16 & 0x8000 != 0 }
}

/// The selection in a classic Windows text box, as two positions.
pub fn selection(edit: Id) -> (usize, usize) {
  const EM_GETSEL: u32 = 0xB0;
  let at = unsafe { SendMessageW(hwnd(edit), EM_GETSEL, None, None).0 } as usize;
  (at & 0xFFFF, at >> 16 & 0xFFFF)
}
