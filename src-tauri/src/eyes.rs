//! What can be clicked in the front window, kept up to date on a thread of its own: reading a big page takes a while.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::screen::Screen;
use crate::win;

/// When to look again after the window in front changed (a page fills in after its title), and then every so often.
const AGAIN: Duration = Duration::from_millis(1200);
const EVERY: Duration = Duration::from_secs(8);

#[derive(Clone, Default)]
pub struct Eyes(Arc<Mutex<Vec<String>>>);

impl Eyes {
  pub fn open() -> Self {
    let eyes = Self::default();
    let mine = eyes.clone();
    std::thread::spawn(move || {
      let Ok(screen) = Screen::new() else { return };
      let mut seen = (0, String::new());
      let mut next = Instant::now();
      loop {
        let w = win::front();
        let now = (w, win::title(w));
        let changed = now != seen;
        if changed || Instant::now() >= next {
          let ours = win::open().iter().all(|(id, _)| *id != w);
          let things = if ours {
            Vec::new()
          } else {
            screen.clickable(w).unwrap_or_default()
          };
          *mine.0.lock().unwrap_or_else(PoisonError::into_inner) =
            things.into_iter().map(|(n, _)| n).collect();
          seen = now;
          next = Instant::now() + if changed { AGAIN } else { EVERY };
        }
        std::thread::sleep(Duration::from_millis(200));
      }
    });
    eyes
  }

  pub fn names(&self) -> Vec<String> {
    self
      .0
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
  }
}
