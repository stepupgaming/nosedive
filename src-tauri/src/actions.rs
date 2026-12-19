//! The few things this app may do on the PC, each with its undo.
//!
//! - `open <app>`: a Start menu app, by name. Undo closes the window it opened.
//! - `web <site>`, `search <words>`: a page in a new browser window. Undo closes that window.
//! - `type <text>`: into the text box in use, and nowhere else. Undo takes it out again, and only if the same box still has
//!   the keyboard and the text before the caret is still exactly what was typed.
//! - `draw <what>`: over the screen. Undo clears it.
//! - `show <window>`: to the front. Undo goes back to the one that was there.
//! - `left`, `right`, `maximize`, `minimize` `<window>`: undo puts it back where it was.
//! - `close <window>`: out of sight at once, and really closed when the command is settled. Undo brings it back, or opens
//!   the app again.
//! - `click <name>`: something in the front window. Never anything that sends, deletes or buys. No undo, so the listener
//!   waits a little longer before it does this.
//! - `look <task>`: shows Qwen4 the screen, which then points, answers or clicks (see `look`). The same rules hold for such
//!   a click, and something without a name isn't clicked at all.
//! - `say <answer>`: on the orb's label.
//! - `scroll <way>`, `back`, `volume <way>`, `media <key>`: undo goes the other way.
//!
//! Nothing here presses Enter. A window is asked to close, never killed, so an app with unsaved work can still ask about
//! it. Terminals are left alone: a job may be running there.

use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{json, Value};
use uiautomation::UIElement;
use windows::Win32::UI::Input::KeyboardAndMouse::{
  VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
  VK_SHIFT, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};

use crate::listener::Report;
use crate::look::Looker;
use crate::screen::{self, Screen, TextBox};
use crate::win::{self, squash, Id, Place, BROWSERS};
use crate::words::{self, ratio, same};

const VERBS: [&str; 20] = [
  "open", "web", "search", "type", "draw", "close", "show", "left", "right", "maximize",
  "minimize", "click", "scroll", "back", "volume", "media", "look", "say", "undo", "none",
];
const TERMINALS: [&str; 8] = [
  "windowsterminal.exe",
  "conhost.exe",
  "cmd.exe",
  "powershell.exe",
  "pwsh.exe",
  "openconsole.exe",
  "wsl.exe",
  "mintty.exe",
];
const AT_ONCE: usize = 40; // letters sent in one go
const SLOW_GAP: Duration = Duration::from_millis(35);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

macro_rules! re {
  ($name:ident, $text:expr) => {
    static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).expect("a valid pattern"));
  };
}
re!(
  SITE,
  r"(?i)^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}(?:/[a-z0-9._~/%@+-]*)?(?:\?[a-z0-9._~/%@+=&,:-]*)?$"
);
re!(
  NOT_APPS,
  r"(?i)uninstall|\binstall|\bsetup\b|manual|documentation|readme|read me|license|\bhelp\b|\bfaq"
);
re!(APP_EXTRA, r"^(the|my)\s+|\s+(app|application|program)$");
re!(CONTROL, r"[\x00-\x1f\x7f]+");
re!(
  FINAL,
  r"(?i)\b(send|submit|post|publish|share|reply|delete|remove|erase|discard|empty|uninstall|format|reset|buy|pay|purchase|order|checkout|check out|subscribe|donate|bid|book now|confirm|transfer|sign out|log out|shut down|restart|accept all|place)\b"
);

/// One action the speaker asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
  pub verb: &'static str,
  pub arg: String,
}

impl Wish {
  pub fn new(verb: &str, arg: &str) -> Option<Self> {
    let verb = VERBS.into_iter().find(|v| v.eq_ignore_ascii_case(verb))?;
    Some(Self {
      verb,
      arg: arg.to_owned(),
    })
  }

  pub fn same(&self, other: &Self) -> bool {
    same(self, other)
  }

  /// May it be done while the speaker is still busy with the next step?
  pub fn can_be_early(&self) -> bool {
    matches!(self.verb, "open" | "web" | "search" | "draw" | "show")
  }

  /// Can't be taken back, or may lead to something that can't.
  pub fn is_final(&self) -> bool {
    matches!(self.verb, "click" | "look")
  }

  pub fn short(&self) -> String {
    format!("{} {}", self.verb, self.arg).trim_end().to_owned()
  }
}

/// Qwen4's answer as actions. Anything that isn't an allowed one is left out.
pub fn parse(answer: &str) -> Vec<Wish> {
  let mut out = Vec::new();
  for line in answer.lines() {
    let (verb, arg) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    let Some(mut w) = Wish::new(verb.trim_matches(['.', ':']), arg.trim()) else {
      continue;
    };
    let alone = matches!(w.verb, "undo" | "back");
    if alone {
      w.arg.clear();
    }
    if w.verb != "none" && (alone || !w.arg.is_empty()) {
      out.push(w);
    }
  }
  out.truncate(4);
  out
}

/// One action, done or not, and what it takes to undo it.
pub struct Step {
  pub wish: Wish,
  cancelled: AtomicBool,
  did: AtomicBool,
  after: Mutex<After>,
}

#[derive(Default)]
struct After {
  undo: Undo,
  finish: Option<Closing>,
}

#[derive(Default)]
enum Undo {
  #[default]
  Nothing,
  Say(String),
  /// close what it opened; no window yet if it was taken back before one came up
  Opened {
    made: Made,
    before: HashSet<Id>,
    window: Option<Id>,
    /// the window in front before that
    was: Id,
  },
  Front(Id),
  Moved(Id, Place),
  Closing(Closing),
  Closed(Closing),
  ClosedPage(Id),
  Typed {
    window: Id,
    text_box: Vec<i32>,
    text: String,
  },
  Drawn,
  Looked,
  Keys(VIRTUAL_KEY, usize),
  Scrolled {
    window: Id,
    notches: i32,
  },
  WentBack(Id),
}

#[derive(Clone)]
struct Closing {
  window: Id,
  name: String,
  asked: String,
  maximised: bool,
  page_only: bool,
}

/// How a window was made, so it can be made again.
#[derive(Clone)]
struct Made {
  start: Start,
  what: String,
  owner: Owner,
}

#[derive(Clone)]
enum Start {
  /// something in the Start menu, by its id
  App(String),
  Program(Vec<String>),
}

/// How to tell that a new window is the one.
#[derive(Clone)]
enum Owner {
  App(String),
  Browser(String),
}

impl Owner {
  fn has(&self, w: Id) -> bool {
    match self {
      Self::Browser(exe) => win::exe(w) == *exe,
      Self::App(q) => {
        let exe = win::exe(w);
        let x = squash(exe.trim_end_matches(".exe"));
        squash(&win::title(w)).contains(q.as_str())
          || (x.len() > 3 && (q.contains(&x) || x.contains(q.as_str())))
          || (q == "fileexplorer" && x == "explorer")
      }
    }
  }
}

impl Step {
  pub fn new(wish: &Wish) -> Arc<Self> {
    Arc::new(Self {
      wish: wish.clone(),
      cancelled: false.into(),
      did: false.into(),
      after: Mutex::default(),
    })
  }

  pub fn did(&self) -> bool {
    self.did.load(Ordering::Relaxed)
  }

  fn cancelled(&self) -> bool {
    self.cancelled.load(Ordering::Relaxed)
  }

  fn after(&self) -> MutexGuard<'_, After> {
    self.after.lock().unwrap_or_else(PoisonError::into_inner)
  }

  fn done(&self, undo: Undo) {
    self.after().undo = undo;
    self.did.store(true, Ordering::Relaxed);
  }
}

/// Draws over the screen.
pub trait Pen: Send {
  fn draw(&self, what: &str);
  fn clear(&self);
  fn say(&self, answer: &str);
  /// take an answer, and the rings that came with it, away
  fn wipe(&self);
}

/// What the actions work with.
pub struct Tools {
  pub pen: Box<dyn Pen>,
  pub looker: Arc<Looker>,
  /// the browser to use instead of the default one: the program, then anything it needs to be told
  pub browser: Vec<String>,
}

struct App {
  name: String,
  id: String,
}

enum Job {
  Do(Arc<Step>),
  Undo(Arc<Step>),
  Finish(Arc<Step>),
}

/// Runs steps one at a time on a thread of its own, so a slow app never holds up the listening.
pub struct Actions {
  jobs: Sender<Job>,
}

impl Actions {
  /// Without tools nothing is done for real: every step only counts as done.
  pub fn start(report: Arc<dyn Report>, tools: Option<Tools>) -> Result<Self, String> {
    let apps = start_menu()?;
    let (jobs, todo) = channel();
    std::thread::spawn(move || {
      let Some(tools) = tools else {
        for job in todo {
          if let Job::Do(s) = job {
            s.done(Undo::Nothing);
          }
        }
        return;
      };
      match Screen::new() {
        Ok(screen) => Worker {
          screen,
          pen: tools.pen,
          looker: tools.looker,
          apps,
          browser: if tools.browser.is_empty() {
            default_browser().into_iter().collect()
          } else {
            tools.browser
          },
          fresh: HashSet::new(),
          made: HashMap::new(),
          later: HashMap::new(),
        }
        .work(&todo, &*report),
        Err(e) => report.log(
          json!({"event": "failed", "msg": format!("Windows accessibility didn't start: {e}")}),
        ),
      }
    });
    Ok(Self { jobs })
  }

  pub fn run(&self, steps: Vec<Arc<Step>>) {
    self.add(steps.into_iter().map(Job::Do));
  }

  pub fn undo(&self, steps: &[Arc<Step>]) {
    for s in steps {
      s.cancelled.store(true, Ordering::Relaxed); // one that is still waiting to start never does
    }
    self.add(steps.iter().rev().cloned().map(Job::Undo));
  }

  /// The command is over: do for good what was only prepared.
  pub fn settle(&self, steps: &[Arc<Step>]) {
    self.add(steps.iter().cloned().map(Job::Finish));
  }

  fn add(&self, jobs: impl Iterator<Item = Job>) {
    for job in jobs {
      let _ = self.jobs.send(job);
    }
  }
}

/// What the Start menu lists, by squashed name.
fn start_menu() -> Result<HashMap<String, App>, String> {
  let out = Command::new("powershell")
    .args(["-NoProfile", "-Command"])
    .arg(
      "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | ConvertTo-Json -Compress",
    )
    .creation_flags(CREATE_NO_WINDOW)
    .output()
    .map_err(|e| format!("Couldn't read the Start menu: {e}"))?;
  let list: Vec<Value> = serde_json::from_slice(&out.stdout)
    .map_err(|e| format!("Couldn't read the Start menu: {e}"))?;
  let mut apps = HashMap::new();
  for a in &list {
    let (Some(name), Some(id)) = (a["Name"].as_str(), a["AppID"].as_str()) else {
      continue;
    };
    if !NOT_APPS.is_match(name) && !id.to_lowercase().starts_with("http") {
      apps.entry(squash(name)).or_insert_with(|| App {
        name: name.to_owned(),
        id: id.to_owned(),
      });
    }
  }
  Ok(apps)
}

/// The default browser's program, if it is one whose windows we know how to open.
fn default_browser() -> Option<String> {
  use winreg::enums::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER};
  use winreg::RegKey;
  re!(PROGRAM, r#"(?i)"([^"]+\.exe)"|^(\S+\.exe)"#);
  let choice = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice";
  let id: String = RegKey::predef(HKEY_CURRENT_USER)
    .open_subkey(choice)
    .ok()?
    .get_value("ProgId")
    .ok()?;
  let key = RegKey::predef(HKEY_CLASSES_ROOT)
    .open_subkey(format!(r"{id}\shell\open\command"))
    .ok()?;
  let command: String = key.get_value("").ok()?;
  let m = PROGRAM.captures(&command)?;
  let path = m.get(1).or_else(|| m.get(2))?.as_str().to_owned();
  BROWSERS
    .contains_key(file_name(&path).as_str())
    .then_some(path)
}

fn file_name(path: &str) -> String {
  path
    .rsplit(['\\', '/'])
    .next()
    .unwrap_or_default()
    .to_lowercase()
}

/// `Ok` when it was done, `Err` when it wasn't; either way, what to tell the person.
type Told = Result<String, String>;

struct Worker {
  screen: Screen,
  pen: Box<dyn Pen>,
  looker: Arc<Looker>,
  apps: HashMap<String, App>,
  browser: Vec<String>,
  /// windows this program opened and hasn't typed in yet
  fresh: HashSet<Id>,
  made: HashMap<Id, Made>,
  /// a window that was closed and opened again, and the new one
  later: HashMap<Id, Id>,
}

impl Worker {
  fn work(&mut self, todo: &Receiver<Job>, report: &dyn Report) {
    let tell = |s: &Step, told: Told| {
      let (event, msg) = told.map_or_else(|m| ("failed", m), |m| ("did", m));
      report.log(json!({"event": event, "step": s.wish.short(), "msg": msg}));
    };
    for job in todo {
      match job {
        Job::Do(s) if !s.cancelled() => tell(&s, self.act(&s)),
        Job::Finish(s) if s.did() => {
          let closing = s.after().finish.take();
          if let Some(c) = closing {
            tell(&s, self.finish_closing(&s, c));
          }
        }
        Job::Undo(s) if s.did.swap(false, Ordering::Relaxed) => {
          let after = std::mem::take(&mut *s.after());
          let msg = self.take_back(after.undo);
          report.log(json!({"event": "undid", "step": s.wish.short(), "msg": msg}));
        }
        _ => {}
      }
    }
  }

  fn act(&mut self, s: &Step) -> Told {
    let arg = s.wish.arg.as_str();
    match s.wish.verb {
      "open" => {
        let app = self
          .find_app(arg)
          .ok_or_else(|| format!("There's no app called “{arg}” in the Start menu"))?;
        let made = app_window(app);
        self.launch(s, made)
      }
      "web" => {
        let site = arg
          .trim_matches([' ', '.', '/'])
          .trim_start_matches("https://")
          .trim_start_matches("http://")
          .replace(' ', "+");
        if !SITE.is_match(&site) {
          return Err(format!("“{arg}” isn't a web address"));
        }
        let name = site.split(['/', '?']).next().unwrap_or_default();
        self.page(s, &format!("https://{site}"), name.to_owned())
      }
      "search" => {
        let words: String = arg.chars().take(200).collect();
        let url = format!("https://www.google.com/search?q={}", escape(&words));
        self.page(s, &url, format!("a search for “{words}”"))
      }
      "type" => self.type_text(s, arg),
      "draw" => {
        s.done(Undo::Drawn);
        self.pen.draw(arg);
        Ok(format!("Drawing {arg}"))
      }
      "show" => {
        let open = win::open();
        let (w, name) =
          win::find(arg, &open, 1).ok_or_else(|| format!("No open window looks like “{arg}”"))?;
        let was = win::front();
        if !win::bring(*w) {
          return Err(format!("Windows wouldn't let me bring up {name}"));
        }
        s.done(Undo::Front(was));
        Ok(format!("Switched to {name}"))
      }
      "left" | "right" | "maximize" | "minimize" => self.move_window(s, arg),
      "volume" | "media" => {
        let way = arg.to_lowercase();
        let (key, back, times) = match way.as_str() {
          "up" => (VK_VOLUME_UP, VK_VOLUME_DOWN, 8),
          "down" => (VK_VOLUME_DOWN, VK_VOLUME_UP, 8),
          "mute" | "unmute" => (VK_VOLUME_MUTE, VK_VOLUME_MUTE, 1),
          "next" => (VK_MEDIA_NEXT_TRACK, VK_MEDIA_PREV_TRACK, 1),
          "previous" => (VK_MEDIA_PREV_TRACK, VK_MEDIA_NEXT_TRACK, 1),
          "pause" | "play" => (VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PLAY_PAUSE, 1),
          _ => return Err(format!("I can't do that with the {}", s.wish.verb)),
        };
        win::press_times(key, times);
        s.done(Undo::Keys(back, times));
        Ok(s.wish.short())
      }
      "look" => self.look(s, arg),
      "say" => {
        self.pen.say(arg);
        s.done(Undo::Looked);
        Ok(arg.to_owned())
      }
      "close" => self.close(s, arg),
      "click" => self.click(s, arg),
      "scroll" => {
        let way = arg.to_lowercase();
        let notches = match way.as_str() {
          w if w.contains("bottom") || w.contains("end") => -100,
          w if w.contains("top") || w.contains("start") => 100,
          w if w.contains("up") => 6,
          _ => -6,
        };
        let window = win::front();
        win::wheel(window, notches);
        s.done(if notches.abs() < 100 {
          Undo::Scrolled { window, notches }
        } else {
          Undo::Say("I don't know where the page was before".into())
        });
        Ok(format!("Scrolled {way}"))
      }
      "back" => {
        let w = win::front();
        if !win::is_browser(w) && win::exe(w) != "explorer.exe" {
          return Err("There's no page to go back from in front".into());
        }
        win::go(w, true);
        s.done(Undo::WentBack(w));
        Ok("Went back".into())
      }
      other => Err(format!("I can't {other}")),
    }
  }

  fn take_back(&mut self, undo: Undo) -> String {
    match undo {
      Undo::Nothing => "Nothing to take back".into(),
      Undo::Say(msg) => msg,
      Undo::Opened {
        made,
        before,
        window,
        was,
      } => {
        // taken back before its window came up: wait for it, then close it
        let Some(mut w) = window.or_else(|| new_window(&made, &before, || false)) else {
          return format!(
            "{} opened no window of its own, so there was nothing to close",
            made.what
          );
        };
        while let Some(l) = self.later.get(&w) {
          w = *l;
        }
        if !win::exists(w) {
          return format!("{} was closed already", made.what);
        }
        let in_front = win::front() == w;
        win::ask_to_close(w);
        if in_front && win::exists(was) {
          win::bring(was); // or Windows picks one, maybe on another screen
        }
        format!("Closed {}", made.what)
      }
      Undo::Front(w) if win::exists(w) && win::bring(w) => "Went back to the window before".into(),
      Undo::Front(_) => "The window before that is gone".into(),
      Undo::Moved(w, place) if win::exists(w) && win::put_back(w, &place) => {
        win::bring(w);
        "Put it back".into()
      }
      Undo::Moved(..) => "That window is gone".into(),
      Undo::Looked => {
        self.pen.wipe();
        "Took the answer away".into()
      }
      Undo::Keys(key, times) => {
        win::press_times(key, times);
        "Changed it back".into()
      }
      Undo::Closing(c) => {
        if !win::exists(c.window) {
          return format!("{} is gone already", c.name);
        }
        if !c.page_only {
          win::restore(c.window, c.maximised);
          win::bring(c.window);
        }
        format!("Kept {}", c.name)
      }
      Undo::Closed(c) => {
        let made = self.made.remove(&c.window).or_else(|| {
          let last = win::parts(&c.name).pop().unwrap_or_default().to_owned();
          self
            .find_app(&c.asked)
            .or_else(|| self.find_app(&last))
            .map(app_window)
        });
        let Some(made) = made else {
          return format!("I can't bring {} back", c.name);
        };
        let told = format!("Opened {} again", made.what);
        match self.start_window(made, || false) {
          Ok((_, Some(w))) => {
            self.later.insert(c.window, w);
            told
          }
          Ok(_) => told,
          Err(e) => e,
        }
      }
      Undo::ClosedPage(w) => {
        if !win::bring(w) {
          return "I can't bring that page back".into();
        }
        win::chord(&[VK_CONTROL, VK_SHIFT], 'T');
        "Brought the page back".into()
      }
      Undo::Typed {
        window,
        text_box,
        text,
      } => self.untype(window, &text_box, &text),
      Undo::Drawn => {
        self.pen.clear();
        "Cleared the drawing".into()
      }
      Undo::Scrolled { window, notches } => {
        win::wheel(window, -notches);
        "Scrolled back".into()
      }
      Undo::WentBack(w) => {
        win::go(w, false);
        "Went forward again".into()
      }
    }
  }

  // --- things that make a window

  fn find_app(&self, name: &str) -> Option<&App> {
    let lower = name.to_lowercase();
    let n = APP_EXTRA.replace_all(lower.trim_matches([' ', '.']), "");
    let exe = file_name(self.browser.first().map_or("", String::as_str));
    let q = match &*n {
      "browser" | "web browser" => squash(BROWSERS.get(exe.as_str())?),
      "chrome" => "googlechrome".into(),
      "edge" => "microsoftedge".into(),
      "explorer" | "files" => "fileexplorer".into(),
      n => squash(n),
    };
    self.apps.get(&q).or_else(|| {
      let near = self
        .apps
        .iter()
        .map(|(k, a)| (ratio(&q, k), a))
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
      (near.0 >= 0.85).then_some(near.1).or_else(|| {
        let mut apps: Vec<&App> = self.apps.values().collect();
        apps.sort_by(|a, b| a.name.cmp(&b.name));
        words::near(&n, apps.iter().map(|a| a.name.as_str()), 0.88).map(|i| apps[i])
        // misheard
      })
    })
  }

  fn page(&mut self, s: &Step, url: &str, what: String) -> Told {
    let Some(program) = self.browser.first() else {
      return Err("I don't know how to open a new window in your default browser".into());
    };
    let exe = file_name(program);
    let flag = if exe == "firefox.exe" {
      "-new-window"
    } else {
      "--new-window"
    };
    let mut command = self.browser.clone();
    command.extend([flag.into(), url.into()]);
    self.launch(
      s,
      Made {
        start: Start::Program(command),
        what,
        owner: Owner::Browser(exe),
      },
    )
  }

  fn launch(&mut self, s: &Step, made: Made) -> Told {
    let was = win::front();
    let (before, window) = self.start_window(made.clone(), || s.cancelled())?;
    if let Some(w) = window.filter(|w| before.contains(w)) {
      // it was open already and only came to the front
      s.done(Undo::Front(was));
      return Ok(format!("Switched to {}", win::label(w)));
    }
    let told = format!("Opened {}", made.what);
    s.done(Undo::Opened {
      made,
      before,
      window,
      was,
    });
    Ok(told)
  }

  /// The windows there were before, and the one that came up.
  fn start_window(
    &mut self,
    made: Made,
    stop: impl Fn() -> bool,
  ) -> Result<(HashSet<Id>, Option<Id>), String> {
    let before = win::visible();
    let started = match &made.start {
      Start::App(id) => win::open_app(id),
      Start::Program(command) => Command::new(&command[0])
        .args(&command[1..])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok(),
    };
    if !started {
      return Err(format!("{} didn't start", made.what));
    }
    let window = new_window(&made, &before, stop);
    if let Some(w) = window.filter(|w| !before.contains(w)) {
      win::bring_home(w);
      // only over a window that Nosedive opened itself
      let exe = win::exe(w);
      let mut mine = self.made.keys().copied().filter(|&m| before.contains(&m));
      if let Some(under) = mine.find(|&m| win::exe(m) == exe) {
        win::line_up(w, under);
      }
      win::bring(w);
      self.fresh.insert(w);
      self.made.insert(w, made);
    }
    Ok((before, window))
  }

  // --- windows that are open

  fn move_window(&self, s: &Step, arg: &str) -> Told {
    let open = win::open();
    let (w, name) = open_window(arg, &open, 1)?;
    let was = win::place(w);
    let verb = s.wish.verb;
    let moved = match verb {
      "left" | "right" => win::bring(w) && win::half(w, verb == "left"),
      "maximize" => {
        win::restore(w, true);
        win::bring(w)
      }
      _ => {
        win::minimise(w);
        true
      }
    };
    if !moved {
      return Err(format!("Windows wouldn't let me move {name}"));
    }
    s.done(Undo::Moved(w, was));
    Ok(match verb {
      "left" | "right" => format!("Put {name} on the {verb}"),
      "maximize" => format!("Made {name} fill the screen"),
      _ => format!("Put {name} away"),
    })
  }

  fn close(&self, s: &Step, arg: &str) -> Told {
    let open = win::open();
    let (w, name) = open_window(arg, &open, 2)?;
    let exe = win::exe(w);
    if TERMINALS.contains(&exe.as_str()) && !self.made.contains_key(&w) {
      return Err(format!("{name} is a terminal and something may be running in it, so please close that one yourself"));
    }
    let asked = squash(arg);
    let asked = asked.trim_start_matches("the").trim_end_matches("window");
    let browser = BROWSERS.get(exe.as_str());
    let whole = browser.is_none_or(|b| asked == "browser" || squash(b).contains(asked));
    let page_only = !whole && self.screen.tabs(w) != Some(1);
    let c = Closing {
      window: w,
      name: name.clone(),
      asked: arg.to_owned(),
      maximised: win::maximised(w),
      page_only,
    };
    if !page_only {
      win::minimise(w); // gone from the screen at once, and nothing is lost yet
    }
    s.after().finish = Some(c.clone());
    s.done(Undo::Closing(c));
    Ok(format!("Closing {name}"))
  }

  fn finish_closing(&self, s: &Step, c: Closing) -> Told {
    let (w, name) = (c.window, c.name.clone());
    if !win::exists(w) {
      return Ok(format!("Closed {name}"));
    }
    if c.page_only {
      // other pages are open in that window: close this page only
      if !win::bring(w) || win::label(w) != name {
        return Err(format!(
          "{name} isn't the page in front any more, so I left it open"
        ));
      }
      win::chord(&[VK_CONTROL], 'W');
      s.after().undo = Undo::ClosedPage(w);
      return Ok(format!("Closed the page {name}"));
    }
    win::ask_to_close(w);
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
      if !win::exists(w) || !win::shown(w) {
        s.after().undo = Undo::Closed(c);
        return Ok(format!("Closed {name}"));
      }
      std::thread::sleep(Duration::from_millis(50));
    }
    win::restore(w, c.maximised);
    win::bring(w);
    s.after().undo = Undo::Say(format!("{name} is still open"));
    Err(format!(
      "{name} didn't close by itself. It may be asking about unsaved work"
    ))
  }

  fn click(&self, s: &Step, arg: &str) -> Told {
    let found = match self.screen.named(win::front(), arg) {
      Some(thing) => Some((arg.to_owned(), thing)),
      None => {
        let things = self
          .screen
          .clickable(win::front())
          .map_err(|e| format!("I can't see what's in this window: {e}"))?;
        screen::find(arg, things)
      }
    };
    let Some((name, thing)) = found else {
      return self.look(s, &format!("click {arg}")); // nothing is called that: look for it
    };
    Self::click_on(s, &name, &thing)
  }

  fn look(&self, s: &Step, task: &str) -> Told {
    let found = self.looker.look(task, || s.cancelled())?;
    if let Some((x, y)) = found.click {
      let (name, thing) = self
        .screen
        .at(x, y)
        .ok_or("I can't tell what that is, so please click it yourself")?;
      return Self::click_on(s, &name, &thing);
    }
    if found.said.is_none() && found.marks == 0 {
      return Err("I don't see that on the screen".into());
    }
    s.done(Undo::Looked);
    Ok(found.said.unwrap_or_else(|| "Here".into()))
  }

  fn click_on(s: &Step, name: &str, thing: &UIElement) -> Told {
    if FINAL.is_match(name) {
      return Err(format!(
        "“{name}” can't be taken back, so please click that one yourself"
      ));
    }
    screen::click(thing).map_err(|e| format!("“{name}” didn't react to the click: {e}"))?;
    s.done(Undo::Say("A click can't be taken back".into()));
    Ok(format!("Clicked {name}"))
  }

  // --- typing

  fn type_text(&mut self, s: &Step, arg: &str) -> Told {
    let mut text: String = CONTROL.replace_all(arg, " ").chars().take(1000).collect();
    // an app that was just opened needs a moment to put the caret in its text box
    let end = Instant::now() + Duration::from_millis(1500);
    let mut text_box = loop {
      if s.cancelled() {
        return Err("Stopped before typing".into());
      }
      if let Some(b) = self.screen.text_box() {
        break b;
      }
      if Instant::now() > end {
        return Err("No text box is selected, so I typed nothing".into());
      }
      std::thread::sleep(Duration::from_millis(15));
    };
    let window = win::front();
    if self.fresh.remove(&window)
      && win::exe(window) == "notepad.exe"
      && text_box.is_empty() != Some(true)
    {
      // Notepad brought back an old note: write in a new tab, not in that
      win::chord(&[VK_CONTROL], 'N');
      text_box = self
        .empty_box()
        .ok_or("Notepad opened with an old note in it, so I typed nothing")?;
    }
    let glued = |c: char| !c.is_whitespace() && !"([{\"'“‘/".contains(c);
    let last = text_box.before_caret(1).and_then(|t| t.chars().last());
    if last.is_some_and(glued) && text.starts_with(char::is_alphanumeric) {
      text.insert(0, ' '); // the next sentence, not glued to the last one
    }
    // what stands before the caret now, to find lost letters by afterwards
    let before = if text_box.is_empty() == Some(true) {
      Some(String::new())
    } else {
      text_box.before_caret(20)
    };
    let mut typed = String::new();
    let mut blocked = false;
    if let Some(edit) = win::edit_box() {
      win::insert(edit, 0, &text);
      typed = text;
    } else {
      let letters: Vec<char> = text.chars().collect();
      for some in letters.chunks(AT_ONCE) {
        if win::front() != window || s.cancelled() {
          break;
        }
        let some: String = some.iter().collect();
        if !win::type_text(&some) {
          blocked = true;
          break;
        }
        typed.push_str(&some);
      }
    }
    let told = format!("Typed “{}”", typed.trim());
    s.done(Undo::Typed {
      window,
      text_box: text_box.id.clone(),
      text: typed.clone(),
    });
    if let Some(before) = before.filter(|_| !blocked) {
      self.mend_typing(s, window, &text_box, &before, &typed);
    }
    if blocked {
      return Err("Windows blocked the typing. That window may run as administrator".into());
    }
    Ok(told)
  }

  /// Some programs lose a letter now and then. Take the text back to the first gap and type the rest again, slowly.
  fn mend_typing(&self, s: &Step, window: Id, b: &TextBox, before: &str, typed: &str) {
    let mine = || {
      win::front() == window
        && !s.cancelled()
        && self.screen.text_box().is_some_and(|now| now.id == b.id)
    };
    let reach = before.chars().count() + typed.chars().count();
    for _ in 0..2 {
      let mut there = String::new();
      for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(10)); // the last keys may still be landing
        let Some(now) = b.before_caret(reach) else {
          return;
        };
        if now.ends_with(typed) {
          return;
        }
        there = now;
      }
      let Some((extra, rest)) = lost(&there, before, typed) else {
        return;
      };
      for _ in 0..extra {
        if !mine() || !win::press(VK_BACK) {
          return;
        }
        std::thread::sleep(SLOW_GAP);
      }
      for c in rest.chars() {
        if !mine() || !win::type_char(c) {
          return;
        }
        std::thread::sleep(SLOW_GAP);
      }
    }
  }

  fn empty_box(&self) -> Option<TextBox> {
    for _ in 0..40 {
      std::thread::sleep(Duration::from_millis(50));
      if let Some(b) = self
        .screen
        .text_box()
        .filter(|b| b.is_empty() == Some(true))
      {
        return Some(b);
      }
    }
    None
  }

  fn untype(&self, window: Id, id: &[i32], text: &str) -> String {
    let Some(b) = self
      .screen
      .text_box()
      .filter(|b| win::front() == window && b.id == id)
    else {
      return "Another window or box is selected now, so I left the text alone".into();
    };
    let n = text.chars().count();
    let end = Instant::now() + Duration::from_secs(1); // the last keys may still be landing
    while b.before_caret(n).as_deref() != Some(text) {
      if Instant::now() > end {
        return "The text has been changed since, so I left it alone".into();
      }
      std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(edit) = win::edit_box() {
      win::insert(edit, n, "");
    } else {
      win::press_times(VK_BACK, n);
    }
    "Took the text back".into()
  }
}

/// How many letters to take back, and what to type then, when `typed` went in after `before` and only part of it is
/// there. Nothing if the text differs in any other way: then somebody else changed it.
fn lost<'a>(there: &str, before: &str, typed: &'a str) -> Option<(usize, &'a str)> {
  let got = &there[there.find(before)? + before.len()..];
  let mut want = typed.chars();
  if got.is_empty() || !got.chars().all(|c| want.any(|w| w == c)) {
    return None;
  }
  let same: usize = got
    .chars()
    .zip(typed.chars())
    .take_while(|(a, b)| a == b)
    .map(|(a, _)| a.len_utf8())
    .sum();
  Some((got[same..].chars().count(), &typed[same..]))
}

/// The open window meant by a name; "this" is the one in front.
fn open_window(name: &str, open: &[(Id, String)], least: u8) -> Result<(Id, String), String> {
  let found = if matches!(name.to_lowercase().as_str(), "this" | "this window" | "it") {
    open.first()
  } else {
    win::find(name, open, least)
  };
  found
    .cloned()
    .ok_or_else(|| format!("No open window looks like “{name}”"))
}

fn app_window(a: &App) -> Made {
  Made {
    start: Start::App(a.id.clone()),
    what: a.name.clone(),
    owner: Owner::App(squash(&a.name)),
  }
}

/// The window that came up for it, within 8 seconds. An app that was running already may only show the one it has.
fn new_window(made: &Made, before: &HashSet<Id>, stop: impl Fn() -> bool) -> Option<Id> {
  let began = Instant::now();
  let app = matches!(made.owner, Owner::App(_));
  while began.elapsed() < Duration::from_secs(8) && !stop() {
    let now = win::visible();
    if let Some(w) = now
      .into_iter()
      .find(|w| !before.contains(w) && made.owner.has(*w))
    {
      return Some(w);
    }
    let front = win::front();
    if app && began.elapsed() > Duration::from_millis(900) && made.owner.has(front) {
      return Some(front);
    }
    std::thread::sleep(Duration::from_millis(10));
  }
  None
}

fn escape(words: &str) -> String {
  let mut out = String::new();
  for b in words.bytes() {
    match b {
      b' ' => out.push('+'),
      b if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) => out.push(b as char),
      b => out.push_str(&format!("%{b:02X}")),
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn reads_only_allowed_actions() {
    let w = parse("open excel\nSearch: pizza near me\nrun format c:\npress enter\nundo that\nnone");
    assert_eq!(
      w.iter().map(Wish::short).collect::<Vec<_>>(),
      ["open excel", "search pizza near me", "undo"]
    );
    assert!(parse("open").is_empty());
  }

  #[test]
  fn knows_web_addresses() {
    for site in [
      "ebay.com",
      "youtube.com/results?search_query=lo-fi+beats",
      "en.wikipedia.org/wiki/Eiffel_Tower",
    ] {
      assert!(SITE.is_match(site), "{site}");
    }
    for other in [
      "file:///c:/",
      "a b.com",
      "youtube",
      "x.com/\"--flag",
      "--flag=x.com",
    ] {
      assert!(!SITE.is_match(other), "{other}");
    }
  }

  #[test]
  fn finds_lost_letters() {
    assert_eq!(
      lost("hello rom you", "", "hello from you"),
      Some((7, "from you"))
    );
    assert_eq!(lost("xHi. hello fro", "Hi.", " hello from"), Some((0, "m")));
    assert_eq!(lost("hello from them", "", "hello from you"), None);
    assert_eq!(lost("something else", "Hi.", "hello"), None);
  }

  #[test]
  fn never_clicks_what_cannot_be_taken_back() {
    for name in [
      "Send",
      "Delete forever",
      "Buy now",
      "Place your order",
      "Post reply",
      "Pay $20",
    ] {
      assert!(FINAL.is_match(name), "{name}");
    }
    for name in ["Inbox", "Compose", "Next page", "Postcards", "Search"] {
      assert!(!FINAL.is_match(name), "{name}");
    }
  }

  #[test]
  fn writes_a_search_as_an_address() {
    assert_eq!(escape("café & bar"), "caf%C3%A9+%26+bar");
  }
}
