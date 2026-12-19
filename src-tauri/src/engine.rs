//! Qwen4 with its ear, through Basalt's web API: sound goes in as it arrives, and text or actions come out.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub type Result<T> = std::result::Result<T, String>;

/// `nosedive.json`
#[derive(Deserialize, Clone, Debug)]
pub struct Config {
  #[serde(default)]
  pub basalt: PathBuf,
  #[serde(default)]
  pub model: PathBuf,
  /// the ear's own file, for a model file without one
  #[serde(default)]
  pub audio: Option<PathBuf>,
  #[serde(default = "default_port")]
  pub port: u16,
  /// opens web pages instead of the default browser: the program, then anything it needs to be told
  #[serde(default)]
  pub browser: Vec<String>,
  #[serde(default, flatten)]
  pub settings: Settings,
  #[serde(skip)]
  file: PathBuf,
}

/// What the settings window changes.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
  /// held while talking
  pub talk_key: String,
  /// turns everything on or off
  pub switch_key: String,
  /// listen all the time, without a key
  pub hands_free: bool,
  /// may look at the screen
  pub look: bool,
  /// where the user put the orb
  pub orb: Option<(i32, i32)>,
}

impl Default for Settings {
  fn default() -> Self {
    Self {
      talk_key: "Right Ctrl".into(),
      switch_key: "Ctrl+Shift+Space".into(),
      hands_free: false,
      look: true,
      orb: None,
    }
  }
}

fn default_port() -> u16 {
  8137
}

impl Config {
  /// `nosedive.json` from the folder the program is in or started from, or one above it, or else from the app's own
  /// folder. Without any, the setup makes one there.
  pub fn find() -> Result<Self> {
    let starts = if std::env::var_os(HOME).is_some() {
      [None, None]
    } else {
      [
        std::env::current_exe().ok(),
        std::env::current_dir().ok().map(|d| d.join("x")),
      ]
    };
    let near = starts
      .iter()
      .flatten()
      .flat_map(|start| start.ancestors().skip(1))
      .map(|dir| dir.join("nosedive.json"))
      .find(|file| file.is_file());
    let file = near.unwrap_or_else(|| home().join("nosedive.json"));
    let text = std::fs::read_to_string(&file).unwrap_or_else(|_| "{}".into());
    serde_json::from_str::<Self>(&text)
      .map(|c| Self {
        file: file.clone(),
        ..c
      })
      .map_err(|e| format!("{}: {e}", file.display()))
  }

  /// Is everything there to start the model?
  pub fn ready(&self) -> bool {
    let ear = self.audio.as_ref().is_none_or(|f| f.is_file());
    self.basalt.is_file() && self.model.is_file() && ear
  }

  /// Basalt is one that the user put there, not one from the setup.
  pub fn has_own_engine(&self) -> bool {
    self.basalt.is_file() && !self.basalt.starts_with(home())
  }

  /// Write the settings back, leaving the rest of the file as it is.
  pub fn save(&self, settings: &Settings) -> Result<()> {
    self.set(&serde_json::to_value(settings).map_err(text)?)
  }

  /// Change these lines of the file. `null` takes one out.
  pub fn set(&self, new: &Value) -> Result<()> {
    let read = std::fs::read_to_string(&self.file).unwrap_or_else(|_| "{}".into());
    let mut all: Value = serde_json::from_str(&read).map_err(text)?;
    if let (Value::Object(all), Value::Object(new)) = (&mut all, new) {
      all.extend(new.clone());
      all.retain(|_, v| !v.is_null());
    }
    let out = serde_json::to_string_pretty(&all).map_err(text)?;
    if let Some(dir) = self.file.parent() {
      std::fs::create_dir_all(dir).map_err(text)?;
    }
    std::fs::write(&self.file, out + "\n").map_err(|e| format!("{}: {e}", self.file.display()))
  }
}

/// Names another folder for what the setup fetches and writes.
const HOME: &str = "NOSEDIVE_HOME";

/// Where the app keeps its files.
pub fn home() -> PathBuf {
  std::env::var_os(HOME).map_or_else(
    || {
      let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
      local
        .unwrap_or_else(std::env::temp_dir)
        .join("com.stepupgaming.nosedive")
    },
    PathBuf::from,
  )
}

/// A program that runs without a window of its own.
pub fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
  use std::os::windows::process::CommandExt;
  const CREATE_NO_WINDOW: u32 = 0x0800_0000;
  let mut c = Command::new(program);
  c.creation_flags(CREATE_NO_WINDOW);
  c
}

/// What the model is asked about.
#[derive(Clone, Copy)]
pub enum Input<'a> {
  /// everything said so far in a live stream
  Sound(&'a str),
  Text(&'a str),
  /// a picture as a data address, and a question about it
  Picture(&'a str, &'a str),
}

#[derive(Default, Debug, Clone)]
pub struct Reply {
  /// 0 to 1: how much the sound ends like a finished request
  pub pause: f32,
  /// the answer, or `None` when the gate refused it
  pub text: Option<String>,
  /// until the pause was judged (or the first word came), and until the end, in ms
  pub read_ms: f64,
  pub total_ms: f64,
}

pub struct Engine {
  http: ureq::Agent,
  base: String,
  started: Mutex<Option<(Child, Job)>>,
}

impl Engine {
  /// Use the Basalt that is running on the port, or start one and wait until it can hear.
  pub fn start(config: &Config) -> Result<Self> {
    let http = ureq::Agent::config_builder()
      .http_status_as_error(false)
      .build()
      .new_agent();
    let engine = Self {
      http,
      base: format!("http://127.0.0.1:{}", config.port),
      started: Mutex::default(),
    };
    if engine.hears() {
      return Ok(engine);
    }
    for file in [
      Some(&config.basalt),
      Some(&config.model),
      config.audio.as_ref(),
    ] {
      if let Some(file) = file.filter(|f| !f.is_file()) {
        return Err(format!("{} isn't there any more.", file.display()));
      }
    }
    *engine.started() = Some(launch(config)?);
    let end = Instant::now() + Duration::from_secs(300);
    while Instant::now() < end {
      if engine.hears() {
        return Ok(engine);
      }
      if let Some((child, _)) = &mut *engine.started() {
        if let Ok(Some(code)) = child.try_wait() {
          return Err(format!(
            "Basalt stopped while loading ({code}). See {}",
            log_file().display()
          ));
        }
      }
      std::thread::sleep(Duration::from_millis(300));
    }
    Err(format!(
      "Basalt took more than 5 minutes to load. See {}",
      log_file().display()
    ))
  }

  fn started(&self) -> MutexGuard<'_, Option<(Child, Job)>> {
    self.started.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// End Basalt, if this program started it.
  pub fn stop(&self) {
    if let Some((mut child, job)) = self.started().take() {
      drop(job); // ends Basalt and everything it started
      let _ = child.wait();
    }
  }

  fn status(&self) -> Option<Value> {
    let status = self.http.get(format!("{}/v1/status", self.base)).call();
    status.ok()?.body_mut().read_json().ok()
  }

  fn hears(&self) -> bool {
    self.status().is_some_and(|v| v["audio"]["loaded"] == true)
  }

  /// Can it be shown pictures?
  pub fn sees(&self) -> bool {
    self
      .status()
      .is_some_and(|v| v["vision"]["available"] == true)
  }

  /// Begin a new spoken command; returns the stream's name.
  pub fn begin(&self) -> Result<String> {
    let mut r = self
      .http
      .post(format!("{}/v1/audio/streams", self.base))
      .send_json(json!({}))
      .map_err(text)?;
    let v: Value = r.body_mut().read_json().map_err(text)?;
    v["id"]
      .as_str()
      .map(str::to_owned)
      .ok_or_else(|| format!("Basalt opened no stream: {v}"))
  }

  /// The stream's next samples, 16 kHz.
  pub fn feed(&self, stream: &str, x: &[f32]) -> Result<()> {
    let pcm: Vec<u8> = x
      .iter()
      .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
      .collect();
    let mut r = self
      .http
      .post(format!("{}/v1/audio/streams/{stream}", self.base))
      .content_type("application/octet-stream")
      .send(&pcm[..])
      .map_err(text)?;
    if r.status().is_success() {
      r.body_mut().read_to_vec().map_err(text)?; // so the connection can be used again
      Ok(())
    } else {
      Err(r.body_mut().read_to_string().map_err(text)?)
    }
  }

  pub fn end(&self, stream: &str) {
    let _ = self
      .http
      .post(format!("{}/v1/audio/streams/{stream}/end", self.base))
      .send_empty();
  }

  /// Ask, and hand over the answer as it is written. `gate` sees how finished the sound is, and can refuse before
  /// anything is written; `on_text` gets the answer so far and can stop it. Leaving early stops the engine as well.
  pub fn ask(
    &self,
    system: &str,
    input: Input,
    max_tokens: u32,
    gate: impl Fn(f32) -> bool,
    mut on_text: impl FnMut(&str) -> bool,
  ) -> Result<Reply> {
    let t0 = Instant::now();
    let ms = || t0.elapsed().as_secs_f64() * 1000.0;
    let (content, sound) = match input {
      Input::Sound(id) => (
        json!([{"type": "audio_stream", "audio_stream": {"id": id}}]),
        true,
      ),
      Input::Text(t) => (json!(t), false),
      Input::Picture(url, t) => (
        json!([{"type": "image_url", "image_url": {"url": url}}, {"type": "text", "text": t}]),
        false,
      ),
    };
    let mut body = json!({
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": content}],
        "max_tokens": max_tokens, "temperature": 0, "stream": true, "enable_thinking": false,
    });
    if sound {
      body["audio_pause"] = json!(true);
    }
    let mut r = self
      .http
      .post(format!("{}/v1/chat/completions", self.base))
      .send_json(body)
      .map_err(text)?;
    if !r.status().is_success() {
      return Err(r.body_mut().read_to_string().map_err(text)?);
    }
    let mut out = Reply::default();
    let mut said = String::new();
    for line in BufReader::new(r.body_mut().as_reader()).lines() {
      let line = line.map_err(text)?;
      let Some(data) = line.strip_prefix("data: ") else {
        continue;
      };
      if data == "[DONE]" {
        break;
      }
      let v: Value = serde_json::from_str(data).map_err(text)?;
      if let Some(e) = v.get("error") {
        return Err(e.to_string());
      }
      if let Some(p) = v["audio_pause"].as_f64() {
        out.pause = p as f32;
        out.read_ms = ms();
        if !gate(out.pause) {
          out.total_ms = ms();
          return Ok(out);
        }
      }
      if let Some(t) = v["choices"][0]["delta"]["content"]
        .as_str()
        .filter(|t| !t.is_empty())
      {
        if out.read_ms == 0.0 {
          out.read_ms = ms();
        }
        said.push_str(t);
        if !on_text(&said) {
          break;
        }
      }
    }
    out.total_ms = ms();
    out.text = Some(said.trim().to_owned());
    Ok(out)
  }
}

impl Drop for Engine {
  fn drop(&mut self) {
    self.stop();
  }
}

fn text(e: impl std::fmt::Display) -> String {
  e.to_string()
}

pub fn log_file() -> PathBuf {
  std::env::temp_dir().join("nosedive-basalt.log")
}

fn launch(config: &Config) -> Result<(Child, Job)> {
  let log = std::fs::File::create(log_file()).map_err(text)?;
  let job = Job::new()?;
  let ear = config
    .audio
    .iter()
    .flat_map(|f| [OsStr::new("--audio"), f.as_os_str()]);
  let child = quiet(&config.basalt)
    .args(["serve", "--model"])
    .arg(&config.model)
    .args(ear)
    .args([
      "--port",
      &config.port.to_string(),
      "--kv",
      "int8",
      "--max-context",
      "8192",
    ])
    // one for listening, one for drawing at the same time
    .args(["--max-running", "2"])
    // so it can be shown the screen
    .args(["--vision", "dynamic", "--media-cache"])
    .current_dir(
      config
        .basalt
        .parent()
        .and_then(Path::parent)
        .unwrap_or(Path::new(".")),
    )
    .stdin(Stdio::null())
    .stdout(log.try_clone().map_err(text)?)
    .stderr(log)
    .spawn()
    .map_err(|e| format!("Basalt didn't start: {e}"))?;
  job.add(&child)?;
  Ok((child, job))
}

/// A Windows job: when it closes, even because this program crashed, Basalt and its helpers end with it.
struct Job(windows::Win32::Foundation::HANDLE);

// SAFETY: a job handle may be used and closed from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
  fn new() -> Result<Self> {
    use windows::Win32::System::JobObjects::*;
    // SAFETY: plain calls with a structure that lives through them.
    unsafe {
      let job = CreateJobObjectW(None, None).map_err(text)?;
      let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
      info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
      let size = size_of_val(&info) as u32;
      SetInformationJobObject(
        job,
        JobObjectExtendedLimitInformation,
        (&raw const info).cast(),
        size,
      )
      .map_err(text)?;
      Ok(Self(job))
    }
  }

  fn add(&self, child: &Child) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{Foundation::HANDLE, System::JobObjects::AssignProcessToJobObject};
    // SAFETY: the child's handle is open for as long as `child` is.
    unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle())).map_err(text) }
  }
}

/// Makes another program end when this one does, however it ends.
pub fn end_with_us(process: u32) -> Result<()> {
  use windows::Win32::Foundation::CloseHandle;
  use windows::Win32::System::JobObjects::AssignProcessToJobObject;
  use windows::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};
  let job = Job::new()?;
  unsafe {
    let process =
      OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, process).map_err(text)?;
    let added = AssignProcessToJobObject(job.0, process).map_err(text);
    let _ = CloseHandle(process);
    added?;
  }
  std::mem::forget(job); // Windows closes it when this program ends
  Ok(())
}

impl Drop for Job {
  fn drop(&mut self) {
    // SAFETY: the handle is ours and closed once.
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
  }
}
