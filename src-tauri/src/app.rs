//! The windows: the orb with its label, and the sheet that drawings appear on.

use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
  AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow,
  WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;

use crate::actions::{Actions, Tools};
use crate::draw::{Canvas, Pencil, Shape};
use crate::engine::{end_with_us, home, Config, Engine, Settings};
use crate::eyes::Eyes;
use crate::keys::{drop_messages, Claim, Combo};
use crate::listener::{Listener, Report};
use crate::look::{Looker, Mark};
use crate::mic::{Mic, Recording, Script, Source, Talk};
use crate::prompt::Scene;
use crate::setup::{self, Plan, Progress, EAR, MODELS};
use crate::win::{self, Area};

const TOP: i32 = 10;

/// Starts and stops the listening, and remembers what the orb shows for a page that loads late.
struct Control {
  stop: Arc<AtomicBool>,
  keys: Arc<Keys>,
  start: Sender<()>,
  shown: Arc<Shown>,
  /// how wide the label is, so that clicks beside it reach what lies under the window
  pill: AtomicU32,
  engine: Arc<Mutex<Option<Arc<Engine>>>>,
  setup: Arc<Installing>,
}

/// The setup while it runs, for a page that loads late.
struct Installing {
  stop: AtomicBool,
  on: AtomicBool,
  last: Mutex<Value>,
}

impl Installing {
  fn set(&self, app: &AppHandle, v: Value) {
    *self.last.lock().unwrap_or_else(PoisonError::into_inner) = v.clone();
    let _ = app.emit_to("setup", "setup", v);
  }
}

/// The user's settings, as keys to look for.
struct Keys {
  config: Config,
  now: Mutex<Settings>,
  /// the user is choosing new keys in the settings window, so none of them do anything
  choosing: AtomicBool,
}

impl Keys {
  fn settings(&self) -> Settings {
    self
      .now
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
  }

  fn combo(text: &str, fallback: &str) -> Result<Combo, String> {
    Combo::parse(text)
      .or_else(|| Combo::parse(fallback))
      .ok_or_else(|| format!("{text} isn't a key"))
  }

  fn talk(&self) -> Result<Combo, String> {
    Self::combo(&self.settings().talk_key, &Settings::default().talk_key)
  }

  fn switch(&self) -> Result<Combo, String> {
    Self::combo(&self.settings().switch_key, &Settings::default().switch_key)
  }

  fn change(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
    let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
    let mut new = now.clone();
    change(&mut new);
    self.config.save(&new)?;
    now.clone_from(&new);
    Ok(new)
  }
}

/// The talk key and the real microphone.
struct Holding {
  keys: Arc<Keys>,
  combo: Combo,
  ready: RefCell<Option<Mic>>,
}

impl Talk for Holding {
  fn held(&self) -> bool {
    self.combo.held() && !self.keys.choosing.load(Ordering::Relaxed)
  }

  fn spoiled(&self) -> bool {
    self.combo.in_other_shortcut()
  }

  fn prepare(&self) {
    self.ready.replace(None);
    self.ready.replace(Mic::prepare().ok());
  }

  fn open(&self) -> Result<Box<dyn Source>, String> {
    let ready = self.ready.take().filter(|mic| mic.start().is_ok());
    Ok(Box::new(ready.map_or_else(Mic::open, Ok)?))
  }
}

struct Shown {
  keys: Arc<Keys>,
  app: AppHandle,
  last: Mutex<Value>,
  level_at: Mutex<Instant>,
}

impl Shown {
  fn is(&self, state: &str) -> bool {
    self.last.lock().unwrap_or_else(PoisonError::into_inner)["state"] == state
  }

  fn set(&self, state: &str, label: &str) {
    let v = json!({"state": state, "label": label});
    *self.last.lock().unwrap_or_else(PoisonError::into_inner) = v.clone();
    let _ = self.app.emit_to("orb", "orb", v);
  }

  /// The work is done: calm down, but leave the words.
  fn rest(&self) {
    let label = {
      let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
      (last["state"] == "working").then(|| last["label"].as_str().unwrap_or_default().to_owned())
    };
    if let Some(label) = label {
      self.set("ready", &label);
    }
  }
}

impl Report for Shown {
  fn state(&self, name: &str) {
    match name {
      "working" => {} // `log` has the name of the step
      "ready" => self.set(
        "ready",
        &format!("Hold {} and talk", self.keys.settings().talk_key),
      ),
      "unheard" => self.set("ready", "I heard nothing"),
      "nothing" if !self.keys.settings().hands_free => self.set("ready", "Nothing to do"),
      "done" => self.rest(),
      _ => self.set("listening", "Listening"),
    }
  }

  fn level(&self, level: f32) {
    let mut at = self.level_at.lock().unwrap_or_else(PoisonError::into_inner);
    if at.elapsed() >= Duration::from_millis(30) {
      *at = Instant::now();
      let _ = self.app.emit_to("orb", "level", level);
    }
  }

  fn log(&self, e: Value) {
    if cfg!(debug_assertions) || std::env::var_os("NOSEDIVE_SOUND").is_some() {
      eprintln!("{} {e}", now());
    }
    let last = |key: &str| {
      e[key]
        .as_array()
        .and_then(|s| s.last())
        .and_then(Value::as_str)
        .map(plain)
    };
    match e["event"].as_str() {
      Some("acted") if e["undo"] == true => self.set("working", "Undo"),
      Some("acted") => match last("steps") {
        // the answer itself shows up there
        Some(step) if step.starts_with("Say ") || self.is("answer") => {}
        Some(step) if step.starts_with("Look ") => self.set("working", "Looking"),
        Some(step) => self.set("working", &step),
        None => {}
      },
      Some("early") => self.set("working", &last("did").unwrap_or_default()),
      Some("failed") => self.set("failed", e["msg"].as_str().unwrap_or_default()),
      _ => {}
    }
  }
}

/// The time of day as seconds, to line the log of a demo up with its film.
fn now() -> String {
  let since = SystemTime::now().duration_since(UNIX_EPOCH);
  format!("{:.3}", since.unwrap_or_default().as_secs_f64())
}

/// A step as a person would say it: "web ebay.com" is "Open ebay.com".
fn plain(step: &str) -> String {
  match step.split_once(' ') {
    Some(("web", address)) => format!("Open {address}"),
    Some(("search", words)) => format!("Search for {words}"),
    Some(("type", text)) => format!("Type “{text}”"),
    _ => sentence(step),
  }
}

fn sentence(s: &str) -> String {
  let mut c = s.chars();
  c.next()
    .map_or_else(String::new, |first| first.to_uppercase().chain(c).collect())
}

struct Sheet(AppHandle, Arc<Shown>);

impl Sheet {
  /// Over that screen.
  fn show(&self, screen: Option<Area>) {
    let Some(w) = self.0.get_webview_window("sheet") else {
      return;
    };
    if let Some(a) = screen {
      let at = PhysicalPosition::new(a.left, a.top);
      if w.outer_position().is_ok_and(|now| now != at) {
        let _ = w.set_position(at);
        let _ = w.set_size(PhysicalSize::new(a.width(), a.height()));
      }
    }
    let _ = w.show();
  }
}

impl Canvas for Sheet {
  fn clear(&self) {
    let _ = self.0.emit_to("sheet", "clear", ());
    if let Some(w) = self.0.get_webview_window("sheet") {
      let _ = w.hide();
    }
  }

  fn add(&self, shape: &Shape) {
    self.show(None);
    let _ = self.0.emit_to("sheet", "shape", shape);
  }

  fn mark(&self, screen: Area, mark: &Mark) {
    self.show(Some(screen));
    let _ = self.0.emit_to("sheet", "mark", mark);
  }

  fn say(&self, answer: &str) {
    self.1.set("answer", &sentence(answer));
  }

  fn wipe(&self) {
    let _ = self.0.emit_to("sheet", "wipe", ());
  }
}

#[tauri::command]
fn shown(control: State<Control>) -> Value {
  control
    .shown
    .last
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .clone()
}

#[tauri::command]
fn toggle(control: State<Control>) {
  control.toggle();
}

#[tauri::command]
fn pill(width: u32, control: State<Control>) {
  control.pill.store(width, Ordering::Relaxed);
}

#[tauri::command]
fn settings(control: State<Control>) -> Settings {
  control.keys.settings()
}

/// Waits until the user has pressed the keys they want for this.
#[tauri::command(async)]
fn record_key(which: &str, control: State<Control>) -> Result<Settings, String> {
  let keys = &control.keys;
  if keys.choosing.swap(true, Ordering::Relaxed) {
    return Err("Already waiting for keys".into());
  }
  let combo = Combo::record(Duration::from_secs(10));
  keys.choosing.store(false, Ordering::Relaxed);
  let Some(combo) = combo else {
    return Ok(keys.settings());
  };
  if let Some(problem) = combo.problem() {
    return Err(problem.into());
  }
  let (other, what) = if which == "talk_key" {
    (keys.switch()?, "turning it on or off")
  } else {
    (keys.talk()?, "talking")
  };
  if combo.overlaps(&other) {
    return Err(format!(
      "{} would also set off {}, which is for {what}.",
      combo.name(),
      other.name()
    ));
  }
  let new = keys.change(|s| {
    if which == "talk_key" {
      s.talk_key = combo.name()
    } else {
      s.switch_key = combo.name()
    }
  })?;
  control.restart();
  Ok(new)
}

#[tauri::command(async)]
fn hands_free(on: bool, control: State<Control>) -> Result<Settings, String> {
  let new = control.keys.change(|s| s.hands_free = on)?;
  control.restart();
  Ok(new)
}

#[tauri::command]
fn look(on: bool, control: State<Control>) -> Result<Settings, String> {
  control.keys.change(|s| s.look = on)
}

#[tauri::command]
fn show_settings(app: AppHandle) {
  open(&app, "settings");
}

#[tauri::command]
fn show_setup(app: AppHandle) {
  open(&app, "setup");
}

fn open(app: &AppHandle, window: &str) {
  if let Some(w) = app.get_webview_window(window) {
    let _ = w.show();
    let _ = w.set_focus();
  }
}

/// The settings, or the setup as long as there is nothing to set.
fn open_main(app: &AppHandle) {
  let ready = app.state::<Control>().keys.config.ready();
  open(app, if ready { "settings" } else { "setup" });
}

#[tauri::command]
fn setup_info(control: State<Control>) -> Value {
  let config = &control.keys.config;
  let now = config.ready().then(|| config.model.clone());
  let plan = Plan::unfinished();
  // the folder of the model in use, so that a switch back finds what was downloaded before
  let folder = plan.as_ref().map(|p| p.folder.clone()).or_else(|| {
    let ours = |f: &&PathBuf| MODELS.iter().any(|m| f.ends_with(m.file.name));
    Some(now.as_ref().filter(ours)?.parent()?.to_owned())
  });
  json!({
    "models": MODELS.map(|m| json!({"id": m.id, "title": m.title, "about": m.about, "bytes": m.file.bytes})),
    "ear": EAR.bytes,
    "folder": with_room(&folder.unwrap_or_else(setup::best_folder)),
    "plan": plan,
    "now": now.as_deref().map(model_name),
    "state": *control.setup.last.lock().unwrap_or_else(PoisonError::into_inner),
  })
}

/// What is in that folder already, and how much room there is.
fn with_room(folder: &Path) -> Value {
  let models = MODELS.iter().map(|m| (m.id, &m.file));
  let there = models.chain([("ear", &EAR)]);
  let there: Vec<_> = there
    .filter(|(_, f)| setup::has(folder, f))
    .map(|(id, _)| id)
    .collect();
  json!({"path": folder, "free": setup::free(folder), "there": there})
}

fn model_name(file: &Path) -> String {
  let ours = MODELS.iter().find(|m| file.ends_with(m.file.name));
  let stem = file.file_stem().unwrap_or_default().to_string_lossy();
  ours.map_or_else(|| stem.into_owned(), |m| m.title.into())
}

/// The model in use.
#[tauri::command]
fn model(control: State<Control>) -> String {
  model_name(&control.keys.config.model)
}

/// Does that model file have an ear?
#[tauri::command(async)]
fn check_model(path: &str) -> Result<bool, String> {
  setup::check_model(&setup::clean(path))
}

#[tauri::command(async)]
fn browse_model(window: WebviewWindow) -> Option<PathBuf> {
  let ask = window.dialog().file().set_parent(&window);
  let ask = ask.add_filter("Basalt model", &["basalt"]);
  ask.blocking_pick_file()?.into_path().ok()
}

#[tauri::command(async)]
fn browse_folder(window: WebviewWindow) -> Option<Value> {
  let ask = window.dialog().file().set_parent(&window);
  let folder = ask.blocking_pick_folder()?.into_path().ok()?;
  Some(with_room(&folder))
}

/// Carry out the plan, then begin again with the new model.
#[tauri::command]
fn install(plan: Plan, app: AppHandle, control: State<Control>) {
  let work = control.setup.clone();
  if work.on.swap(true, Ordering::Relaxed) {
    return;
  }
  work.stop.store(false, Ordering::Relaxed);
  work.set(&app, json!({"on": true, "doing": "Starting"}));
  let (keys, engine) = (control.keys.clone(), control.engine.clone());
  std::thread::spawn(move || {
    let show = |p: &Progress| {
      let mut v = json!(p);
      v["on"] = json!(true);
      work.set(&app, v);
    };
    let done = setup::install(&plan, &keys.config, &work.stop, &show);
    work.on.store(false, Ordering::Relaxed);
    match done {
      Ok(()) => {
        let old = engine.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(old) = old {
          old.stop(); // or the new start would find the old model still running
        }
        app.restart();
      }
      Err(e) if e == setup::PAUSED => {
        let mut v = work
          .last
          .lock()
          .unwrap_or_else(PoisonError::into_inner)
          .clone();
        v["on"] = json!(false);
        v["paused"] = json!(true);
        v["speed"] = json!(0);
        work.set(&app, v);
      }
      Err(e) => work.set(&app, json!({"on": false, "problem": e})),
    }
  });
}

#[tauri::command]
fn pause_install(control: State<Control>) {
  control.setup.stop.store(true, Ordering::Relaxed);
}

impl Control {
  fn toggle(&self) {
    if self.stop.swap(true, Ordering::Relaxed) {
      let _ = self.start.send(());
    }
  }

  /// Begin again with the new settings, if it was on.
  fn restart(&self) {
    if !self.stop.swap(true, Ordering::Relaxed) {
      let _ = self.start.send(());
    }
  }

  fn stop(&self) {
    self.stop.store(true, Ordering::Relaxed);
  }
}

/// For demos: the WAV file that NOSEDIVE_SOUND names plays in place of the microphone, and NOSEDIVE_HOLDS says when the
/// talk key is held, in seconds ("1.5-4, 9-11"). Windows that were already open are then left alone.
fn script() -> Result<Option<Script>, String> {
  let Ok(file) = std::env::var("NOSEDIVE_SOUND") else {
    return Ok(None);
  };
  let holds = std::env::var("NOSEDIVE_HOLDS").unwrap_or_default();
  let holds = if holds.is_empty() {
    Vec::new()
  } else {
    Script::parse(&holds).ok_or("NOSEDIVE_HOLDS isn't readable")?
  };
  let recording = Recording::new(Recording::load(&file)?);
  eprintln!("{} the recording begins", now());
  Ok(Some(Script { recording, holds }))
}

/// Listens until it is stopped.
fn listen(l: &mut Listener, keys: &Arc<Keys>) -> Result<(), String> {
  l.warm()?;
  let script = script()?;
  if keys.settings().hands_free {
    match script {
      Some(mut s) => l.run_free(&mut s.recording),
      None => l.run_free(&mut Mic::open()?),
    }
  } else {
    match script {
      Some(s) => l.run_held(&s),
      None => l.run_held(&Holding {
        keys: keys.clone(),
        combo: keys.talk()?,
        ready: RefCell::default(),
      }),
    }
  }
}

/// Loads Qwen4 once, then listens whenever it is switched on.
fn work(
  shown: &Arc<Shown>,
  stop: &Arc<AtomicBool>,
  start: &Receiver<()>,
  running: &Mutex<Option<Arc<Engine>>>,
) -> Result<(), String> {
  if std::env::var_os("NOSEDIVE_SOUND").is_some() {
    win::only_new();
  }
  shown.set("loading", "Loading Qwen4");
  let engine = Arc::new(Engine::start(&shown.keys.config)?);
  *running.lock().unwrap_or_else(PoisonError::into_inner) = Some(engine.clone());
  let sheet = Arc::new(Sheet(shown.app.clone(), shown.clone()));
  let keys = shown.keys.clone();
  let looker = Looker::new(engine.clone(), sheet.clone(), move || keys.settings().look);
  let tools = Tools {
    pen: Box::new(Pencil::new(engine.clone(), sheet, shown.clone())),
    looker: looker.clone(),
    browser: shown.keys.config.browser.clone(),
  };
  let actions = Actions::start(shown.clone(), Some(tools))?;
  looker.warm(); // the very first picture takes a good ten seconds
  let eyes = Eyes::open();
  loop {
    while start.try_recv().is_ok() {}
    stop.store(false, Ordering::Relaxed);
    shown.set("loading", "Starting");
    let scene = || Scene {
      windows: win::open()
        .into_iter()
        .take(12)
        .map(|(_, name)| name)
        .collect(),
      names: eyes.names(),
      recent: Vec::new(),
    };
    let mut l = Listener::new(
      &engine,
      &actions,
      shown.clone(),
      stop.clone(),
      Box::new(scene),
    );
    let glancing = looker.clone();
    l.glance = Box::new(move || glancing.glance());
    let heard = listen(&mut l, &shown.keys);
    stop.store(true, Ordering::Relaxed);
    match heard {
      Ok(()) => shown.set("stopped", "Stopped"),
      Err(e) => shown.set("failed", &e),
    }
    if start.recv().is_err() {
      return Ok(());
    }
  }
}

/// Lets clicks through beside the orb, and watches for Esc pressed twice (stop) and the user's key for on and off.
/// Both hotkeys are claimed here, as long as they are what the settings say.
fn watch(app: &AppHandle, orb: &WebviewWindow) {
  let (mut through, mut escape, mut escaped, mut switched) = (false, false, None::<Instant>, false);
  let mut place: Option<(i32, i32)> = None;
  let mut claims: Option<(Combo, Combo, [Claim; 2])> = None;
  loop {
    std::thread::sleep(Duration::from_millis(25));
    let control = app.state::<Control>();
    drop_messages();
    if let (Ok(talk), Ok(switch)) = (control.keys.talk(), control.keys.switch()) {
      let choosing = control.keys.choosing.load(Ordering::Relaxed);
      if choosing {
        claims = None;
      } else if claims
        .as_ref()
        .is_none_or(|(t, s, _)| *t != talk || *s != switch)
      {
        drop(claims.take()); // let go of the old ones first
        let both = [Claim::new(1, &talk), Claim::new(2, &switch)];
        claims = Some((talk, switch.clone(), both));
      }
      let down = switch.held() && !choosing;
      if down && !switched {
        control.toggle();
      }
      switched = down;
    }
    let down = win::escape_down();
    if down && !escape {
      if escaped.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
        control.stop();
      }
      escaped = Some(Instant::now());
    }
    escape = down;
    let (Ok(p), Ok(at), Ok(size), Ok(scale)) = (
      app.cursor_position(),
      orb.outer_position(),
      orb.outer_size(),
      orb.scale_factor(),
    ) else {
      continue;
    };
    if *place.get_or_insert((at.x, at.y)) != (at.x, at.y) && !win::mouse_down() {
      place = Some((at.x, at.y)); // it was dragged there: that's where it lives now
      win::set_home(at.x, at.y);
      let _ = control.keys.change(|s| s.orb = place);
    }
    let x = (p.x - f64::from(at.x) - f64::from(size.width) / 2.0) / scale;
    let y = (p.y - f64::from(at.y)) / scale;
    let pill = f64::from(control.pill.load(Ordering::Relaxed)) / 2.0;
    let over = x.hypot(y - 42.0) < 37.0 || (x.abs() < pill && (76.0..126.0).contains(&y));
    if through == over {
      through = !over;
      let _ = orb.set_ignore_cursor_events(through);
    }
  }
}

fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
  let config = Config::find()?;
  let moved = config.settings.orb;
  let ready = config.ready();
  let running = Arc::new(Mutex::new(None));
  let (start, started) = channel();
  let stop = Arc::new(AtomicBool::new(false));
  let last = Mutex::new(json!({"state": "loading", "label": "Loading"}));
  let now = Mutex::new(config.settings.clone());
  let keys = Arc::new(Keys {
    config,
    now,
    choosing: AtomicBool::new(false),
  });
  let shown = Arc::new(Shown {
    keys: keys.clone(),
    app: app.clone(),
    last,
    level_at: Mutex::new(Instant::now()),
  });
  app.manage(Control {
    stop: stop.clone(),
    keys,
    start,
    shown: shown.clone(),
    pill: AtomicU32::new(0),
    engine: running.clone(),
    setup: Arc::new(Installing {
      stop: AtomicBool::new(false),
      on: AtomicBool::new(false),
      last: Mutex::new(json!({"on": false})),
    }),
  });

  // only now, since the pages ask for that state as soon as they load
  for w in &app.config().app.windows {
    WebviewWindowBuilder::from_config(app, w)?.build()?;
  }
  // after a crash the pages' own program would go on for a minute, and Nosedive couldn't start again until it ended
  if let Some((_, w)) = app.webview_windows().iter().next() {
    w.with_webview(|w| {
      let mut id = 0;
      let found = unsafe {
        w.controller()
          .CoreWebView2()
          .and_then(|v| v.BrowserProcessId(&mut id))
      };
      if found.is_ok() {
        let _ = end_with_us(id);
      }
    })?;
  }
  let window = |name: &str| {
    app
      .get_webview_window(name)
      .ok_or(format!("no {name} window"))
  };
  let (orb, sheet) = (window("orb")?, window("sheet")?);
  if let Some(screen) = orb.primary_monitor()? {
    let x = screen.position().x + (screen.size().width as i32 - orb.outer_size()?.width as i32) / 2;
    orb.set_position(PhysicalPosition::new(x, screen.position().y + TOP))?;
    sheet.set_position(*screen.position())?;
    sheet.set_size(*screen.size())?;
  }
  if let Some((x, y)) = moved {
    win::set_home(x, y);
    if let Some(a) = win::home().filter(|a| a.has(x, y)) {
      orb.set_position(PhysicalPosition::new(x, y))?;
      sheet.set_position(PhysicalPosition::new(a.left, a.top))?;
      sheet.set_size(PhysicalSize::new(a.width(), a.height()))?;
    }
  }
  sheet.set_ignore_cursor_events(true)?;
  if ready {
    orb.show()?;
  } else {
    open(app, "setup");
  }

  if ready {
    std::thread::spawn(move || {
      if let Err(e) = work(&shown, &stop, &started, &running) {
        shown.set("failed", &e);
      }
    });
  }

  let toggle = MenuItem::with_id(app, "toggle", "Turn on or off", true, None::<&str>)?;
  let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
  let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
  let mut tray = TrayIconBuilder::new()
    .tooltip("Nosedive")
    .menu(&Menu::with_items(app, &[&toggle, &settings, &quit])?);
  if let Some(icon) = app.default_window_icon() {
    tray = tray.icon(icon.clone());
  }
  tray
    .on_menu_event(|app, e| match e.id.as_ref() {
      "quit" => app.exit(0),
      "settings" => open_main(app),
      _ if !app.state::<Control>().keys.config.ready() => open(app, "setup"),
      _ => app.state::<Control>().toggle(),
    })
    .build(app)?;

  let app = app.clone();
  let here = app.clone();
  std::thread::spawn(move || win::when_called("NosediveShow", || open_main(&here)));
  std::thread::spawn(move || watch(&app, &orb));
  Ok(())
}

/// Two of them would both do every command, so only one runs: the one that has this file open. After a restart the old
/// one gets a moment to end. `None` when another one is running.
fn alone() -> Option<Option<File>> {
  const IN_USE: i32 = 32;
  let _ = std::fs::create_dir_all(home());
  let end = Instant::now() + Duration::from_secs(3);
  loop {
    let mut open = OpenOptions::new();
    let open = open.create(true).append(true).share_mode(0);
    match open.open(home().join("running")) {
      Ok(f) => return Some(Some(f)),
      Err(e) if e.raw_os_error() != Some(IN_USE) => return Some(None),
      Err(_) if Instant::now() > end => return None,
      Err(_) => std::thread::sleep(Duration::from_millis(50)),
    }
  }
}

/// The web view of the last run takes a while to end, and no new one starts until then.
fn wait_for_old_pages() {
  if let Some(local) = std::env::var_os("LOCALAPPDATA") {
    let held = Path::new(&local).join("com.stepupgaming.nosedive/EBWebView/lockfile");
    win::wait(Duration::from_secs(10), || !held.exists());
  }
}

pub fn run() {
  let Some(_only) = alone() else {
    win::call("NosediveShow");
    return;
  };
  wait_for_old_pages();
  tauri::Builder::default()
    .plugin(tauri_plugin_dialog::init())
    .invoke_handler(tauri::generate_handler![
      shown,
      toggle,
      pill,
      settings,
      record_key,
      hands_free,
      look,
      show_settings,
      show_setup,
      setup_info,
      model,
      check_model,
      browse_model,
      browse_folder,
      install,
      pause_install
    ])
    .on_window_event(|window, e| {
      if let WindowEvent::CloseRequested { api, .. } = e {
        let control = window.state::<Control>();
        let idle = !control.setup.on.load(Ordering::Relaxed);
        if window.label() == "setup" && idle && !control.keys.config.ready() {
          window.app_handle().exit(0); // nothing to show without a model
        }
        api.prevent_close(); // it can be opened again from the tray
        let _ = window.hide();
      }
    })
    .setup(|app| setup(app.handle()))
    .run(tauri::generate_context!())
    .expect("the window system works");
}
