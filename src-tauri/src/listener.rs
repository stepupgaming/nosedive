//! The listening loop: sound goes to Qwen4 as it arrives, and it acts as soon as the speaker is finished.
//!
//! Push-to-talk (`run_held`): letting go of the key ends the command. At every pause before that, Qwen4 already writes the
//! actions for what was said so far; if nothing more was said, they run the moment the key is let go.
//!
//! Hands-free (`run_free`, experimental): nothing says when the speaker is finished, so the model judges it.
//! - Speech starts: a new command. Its sound goes into the model piece by piece while the person talks.
//! - A pause (0.1 s): the model says how finished it sounds. At `ACT` or more, or after `FALLBACK` seconds of silence,
//!   the actions run at once, as a draft.
//! - They go on after that: at the next pause the actions for everything said are written again. What is the same stays,
//!   the rest is undone and replaced.
//! - Still quiet: the words are written down too, to catch corrections (see `words`).
//! - `COMMIT` seconds of silence: the command is settled, and the next speech is a new one.
//!
//! "undo" and "click" can't be taken back, so they wait for more silence.
//!
//! In both, the first steps of a long sentence are done while the rest is still being said.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::actions::{parse, Actions, Step, Wish};
use crate::engine::{Engine, Input, Result};
use crate::levels::Levels;
use crate::mic::{Source, Talk};
use crate::prompt::{system, Scene};
use crate::words;

const RATE: usize = 16000;
const ACT: f32 = 0.2;
const FALLBACK: f32 = 0.9;
const COMMIT: f32 = 2.0;
const CLICK: f32 = 0.5;
const CHECK: f32 = 0.15; // seconds of quiet after acting before the words are checked
const LAST_SOUND: f32 = 0.06; // the key may be let go during the last word: wait for this much quiet,
const LONGEST_TAIL: Duration = Duration::from_millis(250); // but no longer than this
const SHORT: i64 = 200; // frames; a shorter command has no room for a correction, so its click or undo needn't wait for the check
const SHOWN: Duration = Duration::from_secs(5); // how long the last action stays on the label
const ANEW: Duration = Duration::from_secs(60); // prepare the microphone again, in case another one was plugged in
const MAX_FRAMES: i64 = 6000;
const EARLY_FROM: i64 = 100; // frames of a command before its first step may be done early
const EARLY_EVERY: i64 = 50;

/// What the window and the tests hear about.
pub trait Report: Send + Sync {
  fn state(&self, _name: &str) {}
  fn level(&self, _level: f32) {}
  fn log(&self, _event: Value) {}
}

pub struct Listener<'a> {
  pub engine: &'a Engine,
  pub actions: &'a Actions,
  pub report: Arc<dyn Report>,
  pub stop: Arc<AtomicBool>,
  /// what is on screen now (without the last actions)
  pub scene: Box<dyn Fn() -> Scene + 'a>,
  /// do the first steps of a long sentence before it ends
  pub early: bool,
  system: String,
  write_down: String,
  told: Option<Scene>,
  told_at: Instant,
  history: Vec<Arc<Step>>,
}

/// A command being spoken.
struct Command {
  stream: String,
  start: i64,
  unsent: Vec<f32>,
  steps: Vec<Arc<Step>>,
  draft: Option<Draft>,
  glimpse: Vec<Wish>,
  glimpse_at: i64,
}

/// The speaker seemed finished, and this was done.
struct Draft {
  at: i64,
  done: Vec<Wish>,
  unchecked: bool,
  check_from: f32,
  undo: bool,
  clicks: Vec<Arc<Step>>,
}

impl Command {
  fn new(stream: String, start: i64, unsent: Vec<f32>) -> Self {
    let glimpse_at = start + EARLY_FROM - EARLY_EVERY;
    Self {
      stream,
      start,
      unsent,
      steps: Vec::new(),
      draft: None,
      glimpse: Vec::new(),
      glimpse_at,
    }
  }
}

impl Draft {
  fn new(at: i64, done: Vec<Wish>, steps: &[Arc<Step>], check_from: f32) -> Self {
    let undo = done.iter().any(|w| w.verb == "undo");
    Self {
      at,
      done,
      unchecked: true,
      check_from,
      undo,
      clicks: waiting(steps),
    }
  }
}

impl<'a> Listener<'a> {
  pub fn new(
    engine: &'a Engine,
    actions: &'a Actions,
    report: Arc<dyn Report>,
    stop: Arc<AtomicBool>,
    scene: Box<dyn Fn() -> Scene + 'a>,
  ) -> Self {
    Self {
      engine,
      actions,
      report,
      stop,
      scene,
      early: true,
      system: String::new(),
      write_down: words::system(&actions.app_names()),
      told: None,
      told_at: Instant::now(),
      history: Vec::new(),
    }
  }

  /// Read the instructions once, so the first command isn't slower than the rest.
  pub fn warm(&mut self) -> Result<()> {
    self.tell()?;
    self.read_ahead(&self.write_down)
  }

  fn read_ahead(&self, system: &str) -> Result<()> {
    let s = self.engine.begin()?;
    self.engine.feed(&s, &vec![0.0; RATE / 2])?;
    self
      .engine
      .ask(system, Input::Sound(&s), 1, |_| true, |_| true)?;
    self.engine.end(&s);
    Ok(())
  }

  /// The instructions, with what is on screen and what was done last. Read now, so the next command needn't wait.
  fn tell(&mut self) -> Result<()> {
    let mut scene = (self.scene)();
    if scene.recent.is_empty() {
      let did = self.history.iter().filter(|s| s.did());
      let mut recent: Vec<String> = did.rev().take(4).map(|s| s.wish.short()).collect();
      recent.reverse();
      scene.recent = recent;
    }
    self.told_at = Instant::now();
    if self.told.as_ref() == Some(&scene) {
      return Ok(());
    }
    self.system = system(&scene);
    self.read_ahead(&self.system)?;
    let ms = self.told_at.elapsed().as_secs_f64() * 1000.0;
    self.report.log(json!({"event": "told", "ms": ms, "windows": scene.windows.len(), "names": scene.names.len()}));
    self.told = Some(scene);
    Ok(())
  }

  /// Push-to-talk, until it is stopped.
  pub fn run_held(&mut self, talk: &dyn Talk) -> Result<()> {
    self.report.state("ready");
    talk.prepare();
    let mut prepared = Instant::now();
    let mut done_at: Option<Instant> = None;
    while !self.stop.load(Ordering::Relaxed) && !talk.over() {
      std::thread::sleep(Duration::from_millis(5));
      if done_at.is_some_and(|t| t.elapsed() > SHOWN) {
        done_at = None;
        self.report.state("ready");
      }
      if prepared.elapsed() > ANEW {
        prepared = Instant::now();
        talk.prepare();
      }
      if talk.held() {
        self.held_command(talk)?;
        done_at = Some(Instant::now());
        prepared = Instant::now();
        talk.prepare();
        while talk.held() && !self.stop.load(Ordering::Relaxed) {
          std::thread::sleep(Duration::from_millis(5));
        }
      }
    }
    Ok(())
  }

  /// One command, from pressing the key until it is done.
  fn held_command(&mut self, talk: &dyn Talk) -> Result<()> {
    let mut source = talk.open()?;
    self.report.state("hearing");
    let mut c = Command::new(self.engine.begin()?, 0, Vec::new());
    self.tell()?; // the microphone keeps what is said meanwhile
    let mut lv = Levels::new();
    let mut ready: Option<(i64, String)> = None;
    while talk.held() && lv.n < MAX_FRAMES && !self.stop.load(Ordering::Relaxed) {
      if talk.spoiled() {
        self.put(&mut c, &[]);
        self.engine.end(&c.stream);
        self.report.state("ready");
        return Ok(());
      }
      self.hear(&mut c, &mut lv, &mut *source, Duration::from_millis(20));
      self.report.level(lv.level());
      self.send(&mut c, lv.silence() >= 0.1)?;
      let news = lv.last > 0 && ready.as_ref().is_none_or(|(at, _)| lv.last > at + 5);
      if news && lv.silence() >= 0.1 {
        let last = lv.last;
        let reply = self.engine.ask(
          &self.system,
          Input::Sound(&c.stream),
          64,
          |_| true,
          |_| true,
        )?;
        ready = reply.text.map(|said| (last, said));
      } else if self.early && lv.n - c.glimpse_at >= EARLY_EVERY {
        self.glimpse(&mut c, &mut lv, &mut *source)?;
      }
    }
    let released = Instant::now();
    loop {
      self.hear(&mut c, &mut lv, &mut *source, Duration::from_millis(20));
      if lv.silence() >= LAST_SOUND || released.elapsed() >= LONGEST_TAIL {
        break;
      }
    }
    drop(source);
    self.send(&mut c, true)?;
    if lv.last < 0 {
      self.engine.end(&c.stream);
      self.report.state("unheard");
      return Ok(());
    }
    let in_time = ready.filter(|(at, _)| lv.last <= at + 5);
    let guessed = in_time.is_some();
    let said = match in_time {
      Some((_, said)) => said,
      None => {
        let reply = self.engine.ask(
          &self.system,
          Input::Sound(&c.stream),
          64,
          |_| true,
          |_| true,
        )?;
        reply.text.unwrap_or_default()
      }
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let done = parse(&said);
    let undone = self.put(&mut c, &done);
    c.draft = Some(Draft::new(lv.n, done.clone(), &c.steps, 0.0));
    self.say_acted(
      &c,
      &lv,
      lv.last,
      &said,
      undone,
      json!({"guessed": guessed, "released_ms": ms(released)}),
    );
    let for_good = done.iter().any(|w| matches!(w.verb, "undo" | "click"));
    if !(for_good && lv.last < SHORT) {
      let t = Instant::now();
      let (heard, want) = self.check(&c, &done, lv.last, &|| talk.held() && !talk.spoiled())?;
      if let Some(want) = want {
        let undone = self.put(&mut c, &want);
        c.draft = Some(Draft::new(lv.n, want, &c.steps, 0.0));
        self.say_acted(
          &c,
          &lv,
          lv.last,
          &heard,
          undone,
          json!({"checked": true, "ask_ms": ms(t)}),
        );
      } else {
        self
          .report
          .log(json!({"event": "heard", "said": heard, "ms": ms(t)}));
      }
    }
    self.finish_waiting(&mut c);
    self
      .report
      .log(json!({"event": "commit", "steps": shorts(&c.steps)}));
    self.settle(c);
    self.report.state("done");
    Ok(())
  }

  /// Hands-free, until it is stopped or the sound ends.
  pub fn run_free(&mut self, source: &mut dyn Source) -> Result<()> {
    let mut lv = Levels::new();
    let mut tail: Vec<f32> = Vec::new(); // the last 0.4 s, so a command's first sound isn't lost
    let mut command: Option<Command> = None;
    self.report.state("listening");
    while !self.stop.load(Ordering::Relaxed) && !source.closed() {
      let x = source.read(Duration::from_millis(20));
      lv.push(&x);
      self.report.level(lv.level());
      let Some(c) = &mut command else {
        tail.extend_from_slice(&x);
        if lv.loud_in(20) < 12 {
          tail.drain(..tail.len().saturating_sub(RATE * 2 / 5));
          if lv.loud_in(20) == 0 && self.told_at.elapsed() > Duration::from_secs(1) {
            self.tell()?;
          }
          continue;
        }
        command = Some(Command::new(
          self.engine.begin()?,
          lv.n,
          std::mem::take(&mut tail),
        ));
        self.report.state("hearing");
        continue;
      };
      c.unsent.extend_from_slice(&x);
      let silence = lv.silence();
      self.send(c, silence >= 0.1)?;
      if c.draft.as_ref().is_some_and(|d| lv.last > d.at + 5) {
        c.draft = None; // they went on talking
        self.report.state("hearing");
        self
          .report
          .log(json!({"event": "resumed", "had": shorts(&c.steps)}));
      }
      if c.draft.is_some() {
        if silence >= COMMIT || lv.n - c.start > MAX_FRAMES {
          if let Some(mut c) = command.take() {
            self.finish_waiting(&mut c);
            self
              .report
              .log(json!({"event": "commit", "steps": shorts(&c.steps)}));
            self.settle(c);
            self.report.state("listening");
          }
        } else {
          self.reconsider(c, &mut lv, source)?;
        }
      } else if silence >= 0.1 {
        self.at_pause(c, &mut lv, source)?;
      } else if self.early && lv.n - c.glimpse_at >= EARLY_EVERY {
        self.glimpse(c, &mut lv, source)?;
      }
    }
    if let Some(c) = command.take() {
      self.settle(c);
    }
    Ok(())
  }

  /// Take in what was recorded since the last time.
  fn hear(&self, c: &mut Command, lv: &mut Levels, source: &mut dyn Source, wait: Duration) {
    let x = source.read(wait);
    lv.push(&x);
    c.unsent.extend_from_slice(&x);
  }

  /// Pass it on to the model, in pieces of 80 ms or more unless there is reason to hurry.
  fn send(&self, c: &mut Command, now: bool) -> Result<()> {
    if c.unsent.len() >= 1280 || (now && !c.unsent.is_empty()) {
      self
        .engine
        .feed(&c.stream, &std::mem::take(&mut c.unsent))?;
    }
    Ok(())
  }

  /// A pause: finished?
  fn at_pause(&mut self, c: &mut Command, lv: &mut Levels, source: &mut dyn Source) -> Result<()> {
    let (silence, n0, last0) = (lv.silence(), lv.n, lv.last);
    let gate = |p: f32| p >= ACT || silence >= FALLBACK;
    let reply = self
      .engine
      .ask(&self.system, Input::Sound(&c.stream), 64, gate, |_| true)?;
    let Some(said) = reply.text else {
      return Ok(());
    };
    let want = parse(&said);
    self.hear(c, lv, source, Duration::ZERO);
    if lv.last > last0 + 5 && lv.loud_in(((lv.n - n0).clamp(1, 99)) as usize) >= 5 {
      self.report.log(json!({"event": "dropped", "said": said})); // they went on while Qwen4 was writing
      return Ok(());
    }
    let undone = self.put(c, &want);
    c.draft = Some(Draft::new(lv.n, want, &c.steps, silence + CHECK));
    self.say_acted(c, lv, last0, &said, undone, json!({"p": reply.pause, "silence": silence, "read_ms": reply.read_ms, "ask_ms": reply.total_ms}));
    Ok(())
  }

  /// Quiet after a draft: do what had to wait, and check the words for a correction.
  fn reconsider(
    &mut self,
    c: &mut Command,
    lv: &mut Levels,
    source: &mut dyn Source,
  ) -> Result<()> {
    let silence = lv.silence();
    let Some(d) = &mut c.draft else { return Ok(()) };
    if silence >= CLICK && !d.unchecked {
      self.actions.run(std::mem::take(&mut d.clicks));
    }
    if d.undo && silence >= FALLBACK {
      d.undo = false;
      self.undo_last();
    }
    if !d.unchecked || silence < d.check_from {
      return Ok(());
    }
    d.unchecked = false;
    let done = d.done.clone();
    let (t, last0) = (Instant::now(), lv.last);
    let (said, want) = self.check(c, &done, last0, &|| false)?;
    self.hear(c, lv, source, Duration::ZERO);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    match want {
      // talking again: the next pause decides
      Some(want) if lv.last <= last0 + 5 => {
        let undone = self.put(c, &want);
        if let Some(d) = &mut c.draft {
          d.undo = want.iter().any(|w| w.verb == "undo");
          d.clicks = waiting(&c.steps);
          d.done = want;
        }
        self.say_acted(
          c,
          lv,
          last0,
          &said,
          undone,
          json!({"checked": true, "silence": silence, "ask_ms": ms}),
        );
      }
      _ => self
        .report
        .log(json!({"event": "heard", "said": said, "ms": ms})),
    }
    Ok(())
  }

  /// Write down the words, and pick the actions again from those if they hold a correction. Returns both.
  fn check(
    &self,
    c: &Command,
    done: &[Wish],
    last: i64,
    busy: &dyn Fn() -> bool,
  ) -> Result<(String, Option<Vec<Wish>>)> {
    let heard = self.engine.ask(
      &self.write_down,
      Input::Sound(&c.stream),
      80,
      |_| !busy(),
      |_| !busy(),
    )?;
    let said = words::mend(&heard.text.unwrap_or_default());
    if busy() || !words::believable(&said, (last - c.start) as f32 * 0.01 + 1.0) {
      return Ok((said, None));
    }
    if words::dropped(&said) {
      return Ok((said, Some(Vec::new())));
    }
    let picked = self.engine.ask(
      &self.system,
      Input::Text(&said),
      64,
      |_| !busy(),
      |_| !busy(),
    )?;
    let want = if busy() {
      None
    } else {
      words::better(&said, parse(&picked.text.unwrap_or_default()), done)
    };
    Ok((said, want))
  }

  /// Still talking: do the steps they have clearly left behind.
  fn glimpse(&mut self, c: &mut Command, lv: &mut Levels, source: &mut dyn Source) -> Result<()> {
    c.glimpse_at = lv.n;
    let reply = self.engine.ask(
      &self.system,
      Input::Sound(&c.stream),
      48,
      |_| true,
      |_| true,
    )?;
    let now = parse(&reply.text.unwrap_or_default());
    self.hear(c, lv, source, Duration::ZERO);
    let ready = now.len().saturating_sub(1); // the last one may still be growing
    let sure = now
      .iter()
      .zip(&c.glimpse)
      .take(ready)
      .take_while(|(a, b)| a.same(b) && a.can_be_early())
      .count();
    if sure > c.steps.len() && c.steps.iter().zip(&now).all(|(s, w)| s.wish.same(w)) {
      let fresh: Vec<Arc<Step>> = now[c.steps.len()..sure].iter().map(Step::new).collect();
      self
        .report
        .log(json!({"event": "early", "did": shorts(&fresh), "ms": reply.total_ms}));
      self.actions.run(fresh.clone());
      c.steps.extend(fresh);
      self.report.state("working");
    }
    c.glimpse = now;
    Ok(())
  }

  /// Make what is done match what is wanted; returns what was undone.
  fn put(&mut self, c: &mut Command, want: &[Wish]) -> Vec<Arc<Step>> {
    let new: Vec<&Wish> = want.iter().filter(|w| w.verb != "undo").collect();
    let keep = c
      .steps
      .iter()
      .zip(&new)
      .take_while(|(s, w)| s.wish.same(w))
      .count();
    let old = c.steps.split_off(keep);
    let fresh: Vec<Arc<Step>> = new[keep..].iter().map(|w| Step::new(w)).collect();
    self.actions.undo(&old);
    self.actions.run(
      fresh
        .iter()
        .filter(|s| s.wish.verb != "click")
        .cloned()
        .collect(),
    );
    c.steps.extend(fresh);
    old
  }

  fn say_acted(
    &self,
    c: &Command,
    lv: &Levels,
    last: i64,
    said: &str,
    undone: Vec<Arc<Step>>,
    mut about: Value,
  ) {
    let undo = c.draft.as_ref().is_some_and(|d| d.undo);
    about["event"] = json!("acted");
    about["said"] = json!(said);
    about["undone"] = json!(shorts(&undone));
    about["steps"] = json!(shorts(&c.steps));
    about["undo"] = json!(undo);
    about["after_speech_ms"] = json!((lv.n - last) * 10);
    self.report.log(about);
    self.report.state(if c.steps.is_empty() && !undo {
      "nothing"
    } else {
      "working"
    });
  }

  /// The command is over while something still waited for silence.
  fn finish_waiting(&mut self, c: &mut Command) {
    if let Some(d) = &mut c.draft {
      self.actions.run(std::mem::take(&mut d.clicks));
      if std::mem::take(&mut d.undo) {
        self.undo_last();
      }
    }
  }

  fn settle(&mut self, c: Command) {
    self.engine.end(&c.stream);
    self.actions.settle(&c.steps);
    self.history.extend(c.steps);
    self.told_at = Instant::now() + Duration::from_secs(1); // windows need a moment to open or close
  }

  fn undo_last(&mut self) {
    while let Some(s) = self.history.pop() {
      if s.did() {
        self
          .report
          .log(json!({"event": "undo", "step": s.wish.short()}));
        return self.actions.undo(&[s]);
      }
    }
  }
}

fn waiting(steps: &[Arc<Step>]) -> Vec<Arc<Step>> {
  steps
    .iter()
    .filter(|s| s.wish.verb == "click" && !s.did())
    .cloned()
    .collect()
}

fn shorts(steps: &[Arc<Step>]) -> Vec<String> {
  steps.iter().map(|s| s.wish.short()).collect()
}
