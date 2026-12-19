//! The whole loop on recorded commands, in real time, doing nothing for real: what was done, when, and what was put right.
//!
//! cargo run --release --example clips -- <folder> [first n] [free] [late]
//! With "free" it judges for itself when a command ends; otherwise the talk key is held, from 0.15 s before the first word to 0.2 s after the last.
//! The folder holds clips.jsonl and wav/<id>.wav (16 kHz, one channel).

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use nosedive_lib::actions::Actions;
use nosedive_lib::engine::{Config, Engine};
use nosedive_lib::listener::{Listener, Report};
use nosedive_lib::mic::{Recording, Script};
use nosedive_lib::prompt::Scene;
use serde::Deserialize;
use serde_json::{json, Value};

const RATE: f64 = 16000.0;
const REST: f64 = 3.5;
const PRESS: f64 = 0.15;
const LET_GO: f64 = 0.2;

#[derive(Deserialize, Clone)]
struct Piece {
  t_end: f64,
}

#[derive(Deserialize, Clone)]
struct Clip {
  id: u32,
  text: String,
  want: Vec<String>,
  #[serde(default)]
  windows: String,
  #[serde(default)]
  recent: String,
  pieces: Vec<Piece>,
  #[serde(default)]
  from: f64,
  #[serde(default)]
  end: f64,
  #[serde(default)]
  to: f64,
}

struct Log {
  t0: Instant,
  events: Mutex<Vec<(f64, Value)>>,
}

impl Report for Log {
  fn log(&self, event: Value) {
    self
      .events
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .push((self.t0.elapsed().as_secs_f64(), event));
  }
}

fn split(list: &str, by: &str) -> Vec<String> {
  list
    .split(by)
    .filter(|s| !s.is_empty())
    .map(str::to_owned)
    .collect()
}

fn norm(action: &str) -> String {
  let (verb, arg) = action.split_once(' ').unwrap_or((action, ""));
  let mut a = arg
    .to_lowercase()
    .replace("google.com/maps", "maps.google.com")
    .replace("microsoft edge", "edge");
  if (verb == "close" || verb == "show") && a.contains(" - ") {
    let parts: Vec<&str> = a.split(" - ").collect();
    let page = a.contains("youtube") || a.contains("wikipedia");
    a = parts[if page { 0 } else { parts.len() - 1 }].to_owned();
  }
  let a: String = a
    .chars()
    .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == ' ')
    .collect();
  let small = ["the", "a", "an", "in", "for", "and", "to"];
  let words: String = a
    .trim_matches([' ', '.'])
    .split_whitespace()
    .filter(|w| !small.contains(w))
    .collect();
  format!("{verb} {words}")
}

fn percentile(mut v: Vec<f64>, p: f64) -> f64 {
  v.sort_by(f64::total_cmp);
  v.get(((v.len().max(1) - 1) as f64 * p).round() as usize)
    .copied()
    .unwrap_or(f64::NAN)
}

fn main() -> Result<(), String> {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let folder = args.first().ok_or("name the folder with the clips")?;
  let first: usize = args
    .get(1)
    .and_then(|n| n.parse().ok())
    .unwrap_or(usize::MAX);
  let lines =
    std::fs::read_to_string(format!("{folder}/clips.jsonl")).map_err(|e| e.to_string())?;
  let mut clips: Vec<Clip> = lines
    .lines()
    .take(first)
    .map(serde_json::from_str)
    .collect::<Result<_, _>>()
    .map_err(|e| e.to_string())?;

  let mut seed = 1u32;
  let mut hiss = move || {
    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0) as f32 * 0.0017
  };
  let mut x: Vec<f32> = (0..24000).map(|_| hiss()).collect();
  for c in &mut clips {
    let sound = Recording::load(&format!("{folder}/wav/{}.wav", c.id))?;
    c.from = x.len() as f64 / RATE;
    c.end = c.from
      + c
        .pieces
        .last()
        .map_or(sound.len() as f64 / RATE, |p| p.t_end);
    x.extend(sound.into_iter().map(|v| v + hiss()));
    x.extend((0..(REST * RATE) as usize).map(|_| hiss()));
    c.to = x.len() as f64 / RATE;
  }

  let t = Instant::now();
  let engine = Engine::start(&Config::find()?)?;
  println!("Basalt ready after {:.1} s", t.elapsed().as_secs_f64());
  let log = Arc::new(Log {
    t0: Instant::now(),
    events: Mutex::default(),
  });
  let actions = Actions::start(log.clone(), None)?;
  let now = Arc::new(Mutex::new(None::<Instant>));
  let scene = {
    let (clips, now) = (clips.clone(), now.clone());
    // each command comes with the windows and last actions its text was written for
    move || {
      let t = now
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .map_or(0.0, |t| t.elapsed().as_secs_f64());
      let Some(c) = clips.iter().find(|c| t < c.to - 1.2).or(clips.last()) else {
        return Scene::default();
      };
      let recent = if c.recent.is_empty() {
        vec!["none".into()]
      } else {
        split(&c.recent, "; ")
      };
      Scene {
        windows: split(&c.windows, " | "),
        names: Vec::new(),
        recent,
      }
    }
  };
  let free = args.iter().any(|a| a == "free");
  let mut l = Listener::new(
    &engine,
    &actions,
    log.clone(),
    Arc::new(AtomicBool::new(false)),
    Box::new(scene),
  );
  l.early = !args.iter().any(|a| a == "late");
  l.warm()?;
  let mut recording = Recording::new(x);
  *now.lock().unwrap_or_else(PoisonError::into_inner) = Some(recording.began);
  let shift = log.t0.elapsed().as_secs_f64();
  if free {
    l.run_free(&mut recording)?;
  } else {
    let holds = clips
      .iter()
      .map(|c| (c.from - PRESS, c.end + LET_GO))
      .collect();
    l.run_held(&Script { recording, holds })?;
  }

  let events: Vec<(f64, Value)> = log
    .events
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .iter()
    .map(|(t, e)| (t - shift, e.clone()))
    .collect();
  let (mut right, mut late, mut first_late, mut put_right) = (0, Vec::new(), Vec::new(), 0);
  for c in &clips {
    let mine: Vec<&(f64, Value)> = events
      .iter()
      .filter(|(t, _)| (c.from..c.to).contains(t))
      .collect();
    let acted: Vec<&&(f64, Value)> = mine.iter().filter(|(_, e)| e["event"] == "acted").collect();
    let want: Vec<String> = c
      .want
      .iter()
      .filter(|w| *w != "none")
      .map(|w| norm(w))
      .collect();
    let mut got: Vec<String> = Vec::new();
    if let Some((_, e)) = acted.last() {
      got = e["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().map(norm))
        .collect();
      if e["undo"] == true {
        got.push("undo ".into());
      }
    }
    let good = got == want;
    right += usize::from(good);
    let undone = acted
      .iter()
      .filter(|(_, e)| e["undone"].as_array().is_some_and(|u| !u.is_empty()))
      .count();
    put_right += usize::from(undone > 0);
    let end = acted.last().map(|(t, _)| (t - c.end) * 1000.0);
    late.extend(end);
    // the first action that stayed
    let kept = got.first().and_then(|g| {
      let has = |e: &Value| {
        ["steps", "did"]
          .iter()
          .any(|k| e[k][0].as_str().is_some_and(|s| norm(s) == *g))
      };
      mine
        .iter()
        .find(|(_, e)| has(e))
        .map(|(t, _)| (t - c.end) * 1000.0)
    });
    if good {
      first_late.extend(kept);
    }
    println!(
      "{} {:5.0} ms, first {:5.0} ms  {}{}",
      if good { "ok  " } else { "DIFF" },
      end.unwrap_or(-1.0),
      kept.unwrap_or(-1.0),
      c.text,
      if undone > 0 {
        format!("  (put right {undone}x)")
      } else {
        String::new()
      }
    );
    if !good || undone > 0 || mine.iter().any(|(_, e)| e["event"] == "early") {
      for (t, e) in mine
        .iter()
        .filter(|(_, e)| !matches!(e["event"].as_str(), Some("told" | "commit")))
      {
        let said = e["said"].as_str().unwrap_or_default();
        println!(
          "       {:+.2} s {} {} p {} {said:?} {} undid {}",
          t - c.end,
          e["event"].as_str().unwrap_or_default(),
          if e["checked"] == true { "words" } else { "" },
          e["p"],
          e.get("steps").or(e.get("did")).unwrap_or(&json!([])),
          e.get("undone").unwrap_or(&json!([])),
        );
      }
    }
  }
  let number = |event: &str, key: &str| -> Vec<f64> {
    events
      .iter()
      .filter(|(_, e)| e["event"] == event)
      .filter_map(|(_, e)| e[key].as_f64())
      .collect()
  };
  println!(
        "{folder}: {right}/{} ended right; end of speech to the final action: median {:.0} ms, 90% {:.0} ms; to the first one that stayed: median {:.0} ms; put right in {put_right}",
        clips.len(),
        percentile(late.clone(), 0.5),
        percentile(late, 0.9),
        percentile(first_late, 0.5),
    );
  println!(
        "asking: judged after {:.0} ms, written after {:.0} ms; told the scene {} times, median {:.0} ms; early steps: {}",
        percentile(number("acted", "read_ms"), 0.5),
        percentile(number("acted", "ask_ms"), 0.5),
        number("told", "ms").len(),
        percentile(number("told", "ms"), 0.5),
        events.iter().filter(|(_, e)| e["event"] == "early").count(),
    );
  Ok(())
}
