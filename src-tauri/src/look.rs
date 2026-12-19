//! Looking at the screen: a picture of it goes to Qwen4 together with what was asked, and back come circles to draw over
//! it, an answer, or the place to click.
//!
//! Reading a picture takes about half a second, so it is taken and read when a command begins. By the time the
//! command turns out to need it, Qwen4 has usually seen it already. Pictures are never saved and never leave the PC.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use serde::Serialize;

use crate::draw::Canvas;
use crate::engine::{Engine, Input, Result};
use crate::prompt::LOOK;
use crate::win::{self, Area};

const WIDTH: u32 = 1280;
const MOST: u32 = 240; // tokens

/// Something to draw around, in thousandths of the screen.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Mark {
  pub left: f32,
  pub top: f32,
  pub right: f32,
  pub bottom: f32,
  pub label: String,
}

#[derive(Debug, PartialEq)]
enum Line {
  /// the names of what was compared
  Read(Vec<String>),
  Circle(Mark),
  Click(f32, f32),
  Say(String),
}

/// What came of it. The marks and the answer are on the screen already.
#[derive(Default, Debug)]
pub struct Found {
  pub marks: usize,
  pub said: Option<String>,
  /// a place on the desktop, in pixels
  pub click: Option<(i32, i32)>,
}

struct Picture {
  /// as a data address
  url: String,
  small: Vec<u8>,
  area: Area,
}

pub struct Looker {
  engine: Arc<Engine>,
  canvas: Arc<dyn Canvas>,
  allowed: Box<dyn Fn() -> bool + Send + Sync>,
  last: Mutex<Option<Arc<Picture>>>,
}

impl Looker {
  pub fn new(
    engine: Arc<Engine>,
    canvas: Arc<dyn Canvas>,
    allowed: impl Fn() -> bool + Send + Sync + 'static,
  ) -> Arc<Self> {
    let sees = engine.sees();
    Arc::new(Self {
      engine,
      canvas,
      allowed: Box::new(move || sees && allowed()),
      last: Mutex::default(),
    })
  }

  /// The first picture ever takes Qwen4 a good ten seconds, so show it one now.
  pub fn warm(&self) {
    if !(self.allowed)() {
      return;
    }
    if let Ok((p, _)) = self.picture() {
      let _ = self
        .engine
        .ask(LOOK, Input::Picture(&p.url, "Wait."), 1, |_| true, |_| true);
    }
  }

  /// A command begins: clear the last answer away, and have the screen read.
  pub fn glance(self: &Arc<Self>) {
    self.canvas.wipe();
    if !(self.allowed)() {
      return;
    }
    let me = self.clone();
    std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(40)); // until the old answer is gone
      if let Ok((p, true)) = me.picture() {
        let _ = me
          .engine
          .ask(LOOK, Input::Picture(&p.url, "Wait."), 1, |_| true, |_| true);
      }
    });
  }

  fn last(&self) -> MutexGuard<'_, Option<Arc<Picture>>> {
    self.last.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// The screen as it is now, and whether it is a new picture. One that looks the same as the last isn't sent again.
  fn picture(&self) -> Result<(Arc<Picture>, bool)> {
    let area = win::screen_of(win::front());
    let (w, h) = (
      WIDTH,
      WIDTH * area.height() as u32 / area.width().max(1) as u32,
    );
    let rgb = win::picture(area, w, h).ok_or("Windows gave me no picture of the screen")?;
    let small = thumbnail(&rgb, w as usize, h as usize);
    let mut last = self.last();
    if let Some(p) = last
      .as_ref()
      .filter(|p| p.area == area && alike(&p.small, &small))
    {
      return Ok((p.clone(), false));
    }
    let png = png(&rgb, w, h)?;
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    let p = Arc::new(Picture {
      url: format!("data:image/png;base64,{data}"),
      small,
      area,
    });
    *last = Some(p.clone());
    Ok((p, true))
  }

  /// Do what was asked about the screen. Marks and answers appear as they are written.
  pub fn look(&self, task: &str, stop: impl Fn() -> bool) -> Result<Found> {
    if !(self.allowed)() {
      return Err("Looking at the screen is switched off".into());
    }
    let (p, _) = self.picture()?;
    let mut found = Found::default();
    let mut read = 0;
    let mut items: Vec<String> = Vec::new();
    let mut take = |text: &str, whole: bool| {
      let text = text.replace("say\n", "say "); // now and then the answer comes a line late
      let lines: Vec<&str> = text.lines().collect();
      let ready = lines.len() - usize::from(!whole && !text.ends_with('\n') && !lines.is_empty());
      for line in lines.iter().take(ready).skip(read) {
        match parse(line) {
          Some(Line::Read(names)) => items = names,
          Some(Line::Circle(m)) if stray(&m.label, &items, found.said.as_deref()) => {}
          Some(Line::Circle(m)) => {
            self.canvas.mark(p.area, &m);
            found.marks += 1;
          }
          Some(Line::Say(t)) if found.said.is_none() => {
            self.canvas.say(&t);
            found.said = Some(t);
          }
          Some(Line::Click(x, y)) if found.click.is_none() => {
            let at = |v: f32, from: i32, size: i32| from + (v / 1000.0 * size as f32) as i32;
            found.click = Some((
              at(x, p.area.left, p.area.width()),
              at(y, p.area.top, p.area.height()),
            ));
          }
          _ => {}
        }
      }
      read = read.max(ready);
    };
    let reply = self.engine.ask(
      LOOK,
      Input::Picture(&p.url, task),
      MOST,
      |_| true,
      |text| {
        take(text, false);
        !stop()
      },
    )?;
    if stop() {
      self.canvas.wipe();
      return Err("Stopped looking".into());
    }
    take(&reply.text.unwrap_or_default(), true);
    Ok(found)
  }
}

fn parse(line: &str) -> Option<Line> {
  let (verb, rest) = line.trim().split_once(' ')?;
  let numbers: Vec<f32> = rest
    .split(|c: char| c == ',' || c.is_whitespace())
    .filter(|w| !w.is_empty())
    .map_while(|w| w.parse::<f32>().ok())
    .map(|v| v.clamp(0.0, 1000.0))
    .collect();
  match verb.to_lowercase().trim_matches(':') {
    "circle" if numbers.len() >= 4 => {
      let [left, top, right, bottom] = [numbers[0], numbers[1], numbers[2], numbers[3]];
      let label = rest.split_whitespace().skip(4);
      (right > left && bottom > top).then(|| {
        Line::Circle(Mark {
          left,
          top,
          right,
          bottom,
          label: label.take(4).collect::<Vec<_>>().join(" "),
        })
      })
    }
    "click" if numbers.len() >= 2 => Some(Line::Click(numbers[0], numbers[1])),
    "read" => Some(Line::Read(rest.split(',').filter_map(item).collect())),
    "say" => Some(Line::Say(rest.trim().to_owned())),
    _ => None,
  }
}

/// The name in "Sat 57°/41°": the words before the first one with a digit in it.
fn item(pair: &str) -> Option<String> {
  let name: Vec<&str> = pair
    .split_whitespace()
    .take_while(|w| !w.contains(|c: char| c.is_ascii_digit()))
    .collect();
  (!name.is_empty()).then(|| name.join(" ").to_lowercase())
}

/// Is this circle around one of the things compared, though the answer names others? Qwen4 now and then adds one.
fn stray(label: &str, items: &[String], said: Option<&str>) -> bool {
  let (label, Some(said)) = (label.to_lowercase(), said.map(str::to_lowercase)) else {
    return false;
  };
  let in_answer = |i: &&String| said.contains(i.as_str());
  items.iter().any(|i| in_answer(&i))
    && items
      .iter()
      .find(|i| label.starts_with(i.as_str()))
      .is_some_and(|i| !in_answer(&i))
}

const ACROSS: usize = 64;
const DOWN: usize = 36;

/// A tiny grey copy, to tell whether the screen has changed.
fn thumbnail(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
  let mut out = Vec::with_capacity(ACROSS * DOWN);
  for y in 0..DOWN {
    for x in 0..ACROSS {
      let (x0, x1) = (x * w / ACROSS, (x + 1) * w / ACROSS);
      let (y0, y1) = (y * h / DOWN, (y + 1) * h / DOWN);
      let mut sum = 0usize;
      for row in y0..y1 {
        sum += rgb[(row * w + x0) * 3..(row * w + x1) * 3]
          .iter()
          .map(|v| usize::from(*v))
          .sum::<usize>();
      }
      out.push((sum / ((x1 - x0) * (y1 - y0) * 3).max(1)) as u8);
    }
  }
  out
}

/// The same but for a few small places, such as the orb, which is always moving.
fn alike(a: &[u8], b: &[u8]) -> bool {
  let changed = a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 6);
  a.len() == b.len() && changed.count() <= 30
}

fn png(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
  let mut out = Vec::new();
  let mut e = png::Encoder::new(&mut out, w, h);
  e.set_color(png::ColorType::Rgb);
  e.set_depth(png::BitDepth::Eight);
  e.set_compression(png::Compression::Fast);
  let text = |e: png::EncodingError| e.to_string();
  let mut w = e.write_header().map_err(text)?;
  w.write_image_data(rgb).map_err(text)?;
  w.finish().map_err(text)?;
  Ok(out)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn drops_a_circle_the_answer_does_not_name() {
    let Some(Line::Read(items)) = parse("read Sun 49°/34°, Thu 54, Sat 57, Dell XPS $978") else {
      panic!("not read");
    };
    assert_eq!(items, ["sun", "thu", "sat", "dell xps"]);
    let said = Some("Saturday is the warmest day.");
    assert!(stray("Thursday", &items, said));
    assert!(!stray("Saturday", &items, said));
    assert!(!stray("warmest day", &items, said));
    assert!(!stray("Thursday", &items, Some("It is 57 degrees.")));
    assert!(!stray("Thursday", &items, None));
  }

  #[test]
  fn reads_marks_answers_and_places() {
    let circle = parse("circle 512 203 719 707 The cheapest");
    assert!(
      matches!(circle, Some(Line::Circle(m)) if m.right == 719.0 && m.label == "The cheapest")
    );
    assert_eq!(parse("click 869, 876"), Some(Line::Click(869.0, 876.0)));
    assert_eq!(
      parse("say It's $310."),
      Some(Line::Say("It's $310.".into()))
    );
    assert_eq!(parse("circle 700 200 500 300"), None);
    assert_eq!(parse("type hello"), None);
  }

  #[test]
  fn knows_a_changed_screen() {
    let grey = vec![90u8; 960 * 540 * 3];
    let mut orb = grey.clone();
    orb[..960 * 3 * 15].fill(200);
    let a = thumbnail(&grey, 960, 540);
    assert!(alike(&a, &thumbnail(&grey, 960, 540)));
    assert!(!alike(&a, &thumbnail(&orb, 960, 540)));
  }
}
