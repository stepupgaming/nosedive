//! The default microphone, 16 kHz mono. Windows does the resampling.

use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MMSYSERR_NOERROR;

/// Where the listener's sound comes from: the microphone, or recordings in a test.
pub trait Source {
  /// everything recorded since the last call; waits up to `wait` for something
  fn read(&mut self, wait: Duration) -> Vec<f32>;
  fn closed(&self) -> bool {
    false
  }
}

impl Source for Box<dyn Source> {
  fn read(&mut self, wait: Duration) -> Vec<f32> {
    (**self).read(wait)
  }

  fn closed(&self) -> bool {
    (**self).closed()
  }
}

/// Push-to-talk: the key, and the microphone that is only open while the key is held.
pub trait Talk {
  fn held(&self) -> bool;
  /// the key turned out to be part of another shortcut
  fn spoiled(&self) -> bool {
    false
  }
  fn over(&self) -> bool {
    false
  }
  /// Get the microphone ready, so that it starts at once. Nothing is recorded yet.
  fn prepare(&self) {}
  fn open(&self) -> Result<Box<dyn Source>, String>;
}

/// Sound that plays in real time as if it came from the microphone, for tests and demos.
#[derive(Clone)]
pub struct Recording {
  sound: Arc<[f32]>,
  next: usize,
  pub began: Instant,
}

/// A recording together with when the talk key is held, in seconds.
pub struct Script {
  pub recording: Recording,
  pub holds: Vec<(f64, f64)>,
}

impl Script {
  /// "1.5-4, 9-11.2"
  pub fn parse(holds: &str) -> Option<Vec<(f64, f64)>> {
    let hold = |h: &str| {
      h.split_once('-')
        .and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)))
    };
    holds.split(',').map(hold).collect()
  }
}

impl Talk for Script {
  fn held(&self) -> bool {
    let t = self.recording.began.elapsed().as_secs_f64();
    self.holds.iter().any(|(a, b)| (*a..*b).contains(&t))
  }

  fn over(&self) -> bool {
    self.recording.at() >= self.recording.sound.len()
  }

  fn open(&self) -> Result<Box<dyn Source>, String> {
    std::thread::sleep(OPENING);
    let mut r = self.recording.clone();
    r.next = r.at();
    Ok(Box::new(r))
  }
}

/// how long a real microphone takes to start
const OPENING: Duration = Duration::from_millis(10);

impl Recording {
  pub fn new(sound: Vec<f32>) -> Self {
    Self {
      sound: sound.into(),
      next: 0,
      began: Instant::now(),
    }
  }

  fn at(&self) -> usize {
    ((self.began.elapsed().as_secs_f64() * 16000.0) as usize / PIECE * PIECE).min(self.sound.len())
  }

  /// The sound of a WAV file with 16 kHz and one channel.
  pub fn load(file: &str) -> Result<Vec<f32>, String> {
    let mut wav = hound::WavReader::open(file).map_err(|e| format!("{file}: {e}"))?;
    Ok(match wav.spec().sample_format {
      hound::SampleFormat::Float => wav.samples::<f32>().flatten().collect(),
      hound::SampleFormat::Int => wav
        .samples::<i16>()
        .flatten()
        .map(|v| f32::from(v) / 32768.0)
        .collect(),
    })
  }
}

impl Source for Recording {
  fn read(&mut self, wait: Duration) -> Vec<f32> {
    let end = Instant::now() + wait;
    loop {
      let now = self.at();
      if now > self.next || Instant::now() >= end {
        let new = self.sound[self.next..now].to_vec();
        self.next = now;
        return new;
      }
      std::thread::sleep(Duration::from_millis(3));
    }
  }

  fn closed(&self) -> bool {
    self.next >= self.sound.len()
  }
}

const PIECE: usize = 320; // 20 ms
const PIECES: usize = 200; // 4 s of room, so nothing is lost while the model is busy
const DONE: u32 = 1; // WHDR_DONE

pub struct Mic {
  handle: HWAVEIN,
  _sound: Vec<Box<[i16; PIECE]>>,
  headers: Vec<Box<WAVEHDR>>,
  next: usize,
}

impl Mic {
  /// Open the microphone and start recording.
  pub fn open() -> Result<Self, String> {
    let mic = Self::prepare()?;
    mic.start()?;
    Ok(mic)
  }

  /// Opening takes some 40 ms and starting only 8, so this can be done ahead.
  pub fn prepare() -> Result<Self, String> {
    let format = WAVEFORMATEX {
      wFormatTag: WAVE_FORMAT_PCM as u16,
      nChannels: 1,
      nSamplesPerSec: 16000,
      nAvgBytesPerSec: 32000,
      nBlockAlign: 2,
      wBitsPerSample: 16,
      cbSize: 0,
    };
    let mut handle = HWAVEIN::default();
    // SAFETY: the headers and their sound are boxed, so they stay where Windows was told until `drop` resets the device.
    unsafe {
      let code = waveInOpen(
        Some(&mut handle),
        WAVE_MAPPER,
        &format,
        None,
        None,
        CALLBACK_NULL,
      );
      if code != MMSYSERR_NOERROR {
        return Err(format!(
                    "Windows wouldn't open the microphone (code {code}). Check Settings > Privacy & security > Microphone."
                ));
      }
      let mut sound: Vec<Box<[i16; PIECE]>> = (0..PIECES).map(|_| Box::new([0; PIECE])).collect();
      let mut headers: Vec<Box<WAVEHDR>> = sound
        .iter_mut()
        .map(|s| {
          Box::new(WAVEHDR {
            lpData: windows::core::PSTR(s.as_mut_ptr().cast()),
            dwBufferLength: (PIECE * 2) as u32,
            ..Default::default()
          })
        })
        .collect();
      for h in &mut headers {
        waveInPrepareHeader(handle, &mut **h, size_of::<WAVEHDR>() as u32);
        waveInAddBuffer(handle, &mut **h, size_of::<WAVEHDR>() as u32);
      }
      Ok(Self {
        handle,
        _sound: sound,
        headers,
        next: 0,
      })
    }
  }

  pub fn start(&self) -> Result<(), String> {
    match unsafe { waveInStart(self.handle) } {
      MMSYSERR_NOERROR => Ok(()),
      code => Err(format!("The microphone wouldn't start (code {code})")),
    }
  }
}

impl Source for Mic {
  fn read(&mut self, wait: Duration) -> Vec<f32> {
    let end = Instant::now() + wait;
    let mut out = Vec::new();
    loop {
      loop {
        let h: *mut WAVEHDR = &mut *self.headers[self.next];
        // SAFETY: Windows sets the flag once it is done with the piece, and gets it back only below.
        unsafe {
          if (&raw const (*h).dwFlags).read_volatile() & DONE == 0 {
            break;
          }
          let n = (*h).dwBytesRecorded as usize / 2;
          let x = std::slice::from_raw_parts((*h).lpData.0.cast::<i16>(), n.min(PIECE));
          out.extend(x.iter().map(|&v| f32::from(v) / 32768.0));
          (*h).dwFlags &= !DONE;
          waveInAddBuffer(self.handle, h, size_of::<WAVEHDR>() as u32);
        }
        self.next = (self.next + 1) % PIECES;
      }
      if !out.is_empty() || Instant::now() >= end {
        return out;
      }
      std::thread::sleep(Duration::from_millis(3));
    }
  }
}

impl Drop for Mic {
  fn drop(&mut self) {
    // SAFETY: after the reset Windows no longer touches the pieces.
    unsafe {
      waveInReset(self.handle);
      waveInClose(self.handle);
    }
  }
}
