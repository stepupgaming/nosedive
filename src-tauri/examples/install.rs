//! The setup without its window: `cargo run --example install -- <original|abliterated|a model file> <folder>`.
//! Set `NOSEDIVE_HOME` to an empty folder to try it as on a new PC. `NOSEDIVE_PAUSE` pauses it after that many
//! megabytes of a download.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use nosedive_lib::engine::Config;
use nosedive_lib::setup::{install, Plan, Progress, MODELS};

fn main() -> Result<(), String> {
  let mut args = std::env::args().skip(1);
  let (Some(model), Some(folder)) = (args.next(), args.next()) else {
    return Err("say which model, and the folder for downloads".into());
  };
  let ours = MODELS.iter().any(|m| m.id == model);
  let plan = Plan {
    own: if ours { String::new() } else { model.clone() },
    model: if ours { model } else { "own".into() },
    folder: folder.into(),
  };
  let pause = std::env::var("NOSEDIVE_PAUSE").ok();
  let pause = pause.and_then(|p| p.parse::<u64>().ok());
  let began = Instant::now();
  let stop = AtomicBool::new(false);
  let last = RefCell::new(Progress::default());
  let show = |p: &Progress| {
    let mut last = last.borrow_mut();
    if p.doing != last.doing {
      println!(
        "{:6.1} s  {}  {}",
        began.elapsed().as_secs_f64(),
        p.doing,
        p.note
      );
    }
    *last = p.clone();
    if p.speed > 0.0 && pause.is_some_and(|mb| p.done > mb * 1_000_000) {
      stop.store(true, Ordering::Relaxed);
    }
  };
  let done = install(&plan, &Config::find()?, &stop, &show);
  let last = last.borrow();
  println!(
    "{:6.1} s  {done:?}, last seen {} of {} at {:.0} MB/s",
    began.elapsed().as_secs_f64(),
    last.done,
    last.total,
    last.speed / 1e6
  );
  Ok(())
}
