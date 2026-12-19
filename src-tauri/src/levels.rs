//! Which 10 ms frames are loud, against the room's own noise.

const FRAME: usize = 160;
const KEEP: usize = 800;

#[derive(Default)]
pub struct Levels {
  rest: Vec<f32>,
  db: Vec<f32>,
  threshold: f32,
  /// the last second of frames
  loud: Vec<bool>,
  /// frames so far, and the last one with speech in it
  pub n: i64,
  pub last: i64,
}

impl Levels {
  pub fn new() -> Self {
    Self {
      last: -1_000_000_000,
      ..Self::default()
    }
  }

  pub fn push(&mut self, x: &[f32]) {
    self.rest.extend_from_slice(x);
    let whole = self.rest.len() / FRAME * FRAME;
    let frames: Vec<f32> = self.rest.drain(..whole).collect();
    for f in frames.chunks_exact(FRAME) {
      let power = f.iter().map(|v| v * v).sum::<f32>() / FRAME as f32;
      self.db.push(10.0 * (power + 1e-10).log10());
      if self.db.len() > KEEP + 200 {
        self.db.drain(..self.db.len() - KEEP);
      }
      if self.n % 10 == 0 || self.n < 30 {
        self.threshold = threshold(&self.db[self.db.len().saturating_sub(KEEP)..]);
      }
      self.loud.push(self.db[self.db.len() - 1] > self.threshold);
      if self.loud.len() > 100 {
        self.loud.remove(0);
      }
      self.n += 1;
      if self.loud[self.loud.len() - 1] && self.loud_in(5) >= 3 {
        self.last = self.n;
      }
    }
  }

  /// how many of the last `n` frames were loud
  pub fn loud_in(&self, n: usize) -> usize {
    self.loud[self.loud.len().saturating_sub(n)..]
      .iter()
      .filter(|l| **l)
      .count()
  }

  /// seconds since the last speech
  pub fn silence(&self) -> f32 {
    (self.n - self.last) as f32 * 0.01
  }

  /// how loud it is now, 0 to 1, for the orb
  pub fn level(&self) -> f32 {
    let recent = &self.db[self.db.len().saturating_sub(4)..];
    let db = recent.iter().copied().fold(-100.0, f32::max);
    ((db - self.threshold) / 30.0).clamp(0.0, 1.0)
  }
}

fn threshold(db: &[f32]) -> f32 {
  let mut s = db.to_vec();
  s.sort_by(f32::total_cmp);
  let quiet = s[(s.len() - 1) * 5 / 100];
  let max = s[s.len() - 1];
  (quiet.min(-30.0) + 12.0).max(max - 40.0).max(-55.0)
}
