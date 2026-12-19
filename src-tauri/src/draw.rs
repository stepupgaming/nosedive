//! Drawings: Qwen4 writes simple shapes, and each one appears as soon as it is finished.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde::Serialize;
use serde_json::json;

use crate::actions::Pen;
use crate::engine::{Engine, Input};
use crate::listener::Report;
use crate::look::Mark;
use crate::prompt::DRAW;
use crate::win::Area;

const MOST: usize = 60;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Shape {
  pub tag: String,
  pub attrs: Vec<(String, String)>,
}

/// Where the shapes go.
pub trait Canvas: Send + Sync {
  fn clear(&self);
  fn add(&self, shape: &Shape);
  /// a ring around something on that screen
  fn mark(&self, screen: Area, mark: &Mark);
  fn say(&self, answer: &str);
  /// take the rings and the answer away
  fn wipe(&self);
}

pub struct Pencil {
  jobs: Sender<(u64, String)>,
  canvas: Arc<dyn Canvas>,
  /// counts drawings, so an undone or replaced one knows to stop
  now: Arc<AtomicU64>,
}

impl Pencil {
  pub fn new(engine: Arc<Engine>, canvas: Arc<dyn Canvas>, report: Arc<dyn Report>) -> Self {
    let (jobs, todo) = channel::<(u64, String)>();
    let now = Arc::new(AtomicU64::new(0));
    let (mine, sheet) = (now.clone(), canvas.clone());
    std::thread::spawn(move || {
      for (id, what) in todo {
        let wanted = || mine.load(Ordering::Relaxed) == id;
        let mut done = 0;
        let drawn = engine.ask(
          DRAW,
          Input::Text(&format!("Draw {what}")),
          1600,
          |_| true,
          |text| {
            let all = shapes(text);
            for s in &all[done..] {
              if wanted() {
                sheet.add(s);
              }
            }
            done = all.len();
            wanted() && done < MOST
          },
        );
        if let Err(e) = drawn {
          report.log(json!({"event": "failed", "step": format!("draw {what}"), "msg": e}));
        }
      }
    });
    Self { jobs, canvas, now }
  }

  fn next(&self) -> u64 {
    self.canvas.clear();
    self.now.fetch_add(1, Ordering::Relaxed) + 1
  }
}

impl Pen for Pencil {
  fn draw(&self, what: &str) {
    let _ = self.jobs.send((self.next(), what.to_owned()));
  }

  fn clear(&self) {
    self.next();
  }

  fn say(&self, answer: &str) {
    self.canvas.say(answer);
  }

  fn wipe(&self) {
    self.canvas.wipe();
  }
}

/// The finished shapes in what was written so far. Only plain shapes with plain values get through.
fn shapes(text: &str) -> Vec<Shape> {
  static SHAPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<(rect|circle|ellipse|line|polygon)\s([^<>]*)>").expect("a valid pattern")
  });
  static ATTR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([a-z][a-z0-9-]*)\s*=\s*"([#a-zA-Z0-9.,%\s-]+)""#).expect("a valid pattern")
  });
  const KNOWN: [&str; 19] = [
    "x",
    "y",
    "width",
    "height",
    "rx",
    "ry",
    "cx",
    "cy",
    "r",
    "x1",
    "y1",
    "x2",
    "y2",
    "points",
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "opacity",
  ];
  let attrs = |s: &str| {
    let all = ATTR
      .captures_iter(s)
      .map(|m| (m[1].to_owned(), m[2].to_owned()));
    all.filter(|(k, _)| KNOWN.contains(&k.as_str())).collect()
  };
  SHAPE
    .captures_iter(text)
    .map(|m| Shape {
      tag: m[1].to_owned(),
      attrs: attrs(&m[2]),
    })
    .collect()
}

#[cfg(test)]
mod tests {
  use super::shapes;

  #[test]
  fn takes_finished_plain_shapes_only() {
    let s = shapes(
            "<circle cx=\"10\" cy=\"20\" r=\"5\" fill=\"#ff0000\" onclick=\"x\"/>\n<script src=\"a\"></script>\n\
             <rect x=\"1\" fill=\"url(http://a)\"/>\n<line x1=\"3",
        );
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].attrs.len(), 4);
    assert_eq!(s[1].attrs, [("x".to_owned(), "1".to_owned())]);
  }
}
