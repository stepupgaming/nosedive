//! How long the actions take on the real desktop, without the model deciding anything.
//!
//! cargo run --example hands -- "open notepad" "type hello there" ...
//! Every action is timed from asking for it to when it is done, and then they are all undone, newest first.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use nosedive_lib::actions::{parse, Actions, Pen, Step, Tools};
use nosedive_lib::draw::{Canvas, Shape};
use nosedive_lib::engine::{Config, Engine};
use nosedive_lib::listener::Report;
use nosedive_lib::look::{Looker, Mark};
use nosedive_lib::win::Area;
use serde_json::Value;

struct Told(Mutex<Sender<Value>>);

impl Report for Told {
  fn log(&self, e: Value) {
    let _ = self
      .0
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .send(e);
  }
}

struct Printed;

impl Canvas for Printed {
  fn clear(&self) {}
  fn add(&self, _: &Shape) {}
  fn mark(&self, screen: Area, mark: &Mark) {
    println!("  ring {mark:?} on {screen:?}");
  }
  fn say(&self, answer: &str) {
    println!("  says {answer}");
  }
  fn wipe(&self) {}
}

impl Pen for Printed {
  fn draw(&self, _: &str) {}
  fn clear(&self) {}
  fn say(&self, answer: &str) {
    println!("  says {answer}");
  }
  fn wipe(&self) {}
}

fn main() -> Result<(), String> {
  let config = Config::find()?;
  if let Some((x, y)) = config.settings.orb {
    nosedive_lib::win::set_home(x, y);
  }
  let engine = Arc::new(Engine::start(&config)?);
  let (tell, told) = channel();
  let tools = Tools {
    pen: Box::new(Printed),
    looker: Looker::new(engine, Arc::new(Printed), || true),
    browser: config.browser.clone(),
  };
  let actions = Actions::start(Arc::new(Told(Mutex::new(tell))), Some(tools))?;
  let mut done = Vec::new();
  let wait = |t: Instant| {
    let e = told.recv_timeout(Duration::from_secs(12)).ok();
    let e = e.unwrap_or_default();
    println!(
      "{:6.0} ms  {} {}",
      t.elapsed().as_secs_f64() * 1000.0,
      e["step"],
      e["msg"]
    );
  };
  for wish in std::env::args().skip(1).flat_map(|a| parse(&a)) {
    let step = Step::new(&wish);
    let t = Instant::now();
    actions.run(vec![step.clone()]);
    wait(t);
    done.push(step);
    std::thread::sleep(Duration::from_millis(700));
  }
  println!("undo:");
  for step in done.iter().rev().filter(|s| s.did()) {
    let t = Instant::now();
    actions.undo(std::slice::from_ref(step));
    wait(t);
    std::thread::sleep(Duration::from_millis(400));
  }
  Ok(())
}
