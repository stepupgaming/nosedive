//! The first start: fetches the engine and a model, or takes a model file the user already has, and writes
//! `nosedive.json`. Every download is checked against its hash, and goes on where it stopped.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
use windows::Win32::System::Power::{
  SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED, EXECUTION_STATE,
};

use crate::engine::{home, quiet, Config, Result};

/// A file on the internet that never changes.
pub struct Remote {
  pub name: &'static str,
  url: &'static str,
  pub bytes: u64,
  sha256: &'static str,
}

/// A model to choose from.
pub struct Model {
  pub id: &'static str,
  pub title: &'static str,
  pub about: &'static str,
  pub file: Remote,
}

pub const MODELS: [Model; 2] = [
  Model {
    id: "original",
    title: "Qwen4-35B",
    about: "The model as Qwen made it.",
    file: Remote {
      name: "Qwen4-35B-A3B-Hears-NVFP4.basalt",
      url: "https://huggingface.co/babybirdprd/Qwen4-35B-A3B-Hears-NVFP4-Basalt/resolve/32d5e618bb308d2dc27f53fe5634c355d14baf58/Qwen4-35B-A3B-Hears-NVFP4.basalt",
      bytes: 39_151_739_068,
      sha256: "89ea897b1b6af2fc2beb75983fa5db5cd0a954e5a2fc0d8875d786de14e02976",
    },
  },
  Model {
    id: "abliterated",
    title: "Qwen4-35B abliterated",
    about: "The same model, changed so that it rarely refuses.",
    file: Remote {
      name: "Qwen4-35B-A3B-Abliterated-Hears-NVFP4.basalt",
      url: "https://huggingface.co/babybirdprd/Qwen4-35B-A3B-Abliterated-Hears-NVFP4-Basalt/resolve/65b73e016df0b86f5c617af38f7340fe700c82f4/Qwen4-35B-A3B-Abliterated-Hears-NVFP4.basalt",
      bytes: 39_151_739_068,
      sha256: "64c0191d0ef2ea6420fa17ceeae349ef1d8d48a152f1b7a0b235054998cc5423",
    },
  },
];

/// What a model file without an ear needs beside it.
pub const EAR: Remote = Remote {
  name: "Qwen4-35B-A3B-Ear.basalt",
  url: "https://huggingface.co/babybirdprd/Qwen4-35B-A3B-Streaming-Ear/resolve/c51ff269ea7678299ae40868fb60fe7a1840a41f/Qwen4-35B-A3B-Ear.basalt",
  bytes: 4_758_446_268,
  sha256: "551a20a2f568312bd7db568afa6f3fe7be73048bcfcd0894078c0270b6eae37a",
};

const ENGINE: Remote = Remote {
  name: "basalt-v0.9.0-audio-windows-x64.zip",
  url: "https://github.com/stepupgaming/basalt/releases/download/v0.9.0-audio/basalt-v0.9.0-audio-windows-x64.zip",
  bytes: 97_424_855,
  sha256: "90f6450fa8421c248312fc029b61d91e95b7e9578c265559a012de4116aae192",
};

/// One whole version: every package has a ready-made file for it, so nothing has to be built on the user's PC.
const PYTHON: &str = "3.13.12";

/// Makes the Python environment that Basalt's server runs in, with a Python of its own.
const UV: Remote = Remote {
  name: "uv-x86_64-pc-windows-msvc.zip",
  url: "https://github.com/astral-sh/uv/releases/download/0.14.0/uv-x86_64-pc-windows-msvc.zip",
  bytes: 15_809_813,
  sha256: "4599e5fcab7f4eb1c1524c2ead0a95f825971b5d32015cdc22477193b4b7e27f",
};

/// NVIDIA's cuBLAS, for a PC without the CUDA toolkit.
const MATHS: Remote = Remote {
  name: "nvidia_cublas-13.11.0.59-py3-none-win_amd64.whl",
  url: "https://files.pythonhosted.org/packages/a9/c8/1cffcc871945b15f841dc38b0667cc9c47581e355765f6a334e5718bdf5f/nvidia_cublas-13.11.0.59-py3-none-win_amd64.whl",
  bytes: 382_714_188,
  sha256: "d588500dea1bbb55139862456cfb9d869c984ffd408a28f04351a47f19eec3b0",
};

/// Microsoft's C++ runtime, for a PC where no other program has brought it.
const RUNTIME: Remote = Remote {
  name: "msvc_runtime-14.51.36231-cp312-cp312-win_amd64.whl",
  url: "https://files.pythonhosted.org/packages/98/33/be9ef68901200813fc174a06758b4ae48ca4eb58fa783280dd879d5fd048/msvc_runtime-14.51.36231-cp312-cp312-win_amd64.whl",
  bytes: 2_052_033,
  sha256: "89f70d1a37bb64164cdb09d02dd82d6b1400e1310be2995b4ed5a9f23efe2222",
};

/// Room to leave on a drive.
const SPARE: u64 = 2 << 30;
/// What the engine takes once it is unpacked, with its Python and cuBLAS.
const ENGINE_ROOM: u64 = 2 << 30;
/// One request asks for this much, so that a connection that hangs is noticed.
const PIECE: u64 = 512 << 20;
pub const PAUSED: &str = "paused";

/// What the user chose. Kept in a file until the setup is done, so it can go on after a restart.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Plan {
  /// the id of one of `MODELS`, or "own"
  pub model: String,
  /// the user's own model file
  #[serde(default)]
  pub own: String,
  /// where downloads go
  pub folder: PathBuf,
}

impl Plan {
  fn file() -> PathBuf {
    home().join("setup.json")
  }

  pub fn unfinished() -> Option<Self> {
    serde_json::from_str(&fs::read_to_string(Self::file()).ok()?).ok()
  }

  fn keep(&self) -> Result<()> {
    fs::create_dir_all(home()).map_err(text)?;
    fs::write(Self::file(), json!(self).to_string()).map_err(text)
  }
}

/// How far it is.
#[derive(Serialize, Clone, Debug, Default)]
pub struct Progress {
  pub doing: String,
  pub done: u64,
  /// 0 when nobody can say
  pub total: u64,
  /// bytes a second
  pub speed: f64,
  /// something about this PC the user should know
  pub note: String,
}

struct Work<'a> {
  http: ureq::Agent,
  stop: &'a AtomicBool,
  report: &'a dyn Fn(&Progress),
  now: Progress,
}

/// Do everything in the plan. What is there already stays.
pub fn install(
  plan: &Plan,
  config: &Config,
  stop: &AtomicBool,
  report: &dyn Fn(&Progress),
) -> Result<()> {
  let _awake = Awake::new();
  let mut work = Work {
    http: ureq::Agent::config_builder()
      .tls_config(
        ureq::tls::TlsConfig::builder()
          .provider(ureq::tls::TlsProvider::NativeTls)
          .root_certs(ureq::tls::RootCerts::PlatformVerifier)
          .build(),
      )
      .https_only(true)
      .http_status_as_error(false)
      .timeout_connect(Some(Duration::from_secs(20)))
      .timeout_recv_response(Some(Duration::from_secs(60)))
      .timeout_recv_body(Some(Duration::from_secs(120)))
      .build()
      .new_agent(),
    stop,
    report,
    now: Progress::default(),
  };
  // find out what is wrong with the choice before anything is fetched
  let (file, model, ear) = if plan.model == "own" {
    let own = clean(&plan.own);
    let hears = check_model(&own)?;
    (None, own, !hears)
  } else {
    let chosen = MODELS.iter().find(|m| m.id == plan.model);
    let file = &chosen.ok_or("Choose a model first.")?.file;
    (Some(file), plan.folder.join(file.name), false)
  };
  let fetch: Vec<&Remote> = file.into_iter().chain(ear.then_some(&EAR)).collect();
  room(plan, &fetch)?;
  plan.keep()?;

  let basalt = if config.has_own_engine() {
    config.basalt.clone()
  } else {
    work.engine()?
  };
  if !fetch.is_empty() {
    fs::create_dir_all(&plan.folder).map_err(|e| format!("{}: {e}", plan.folder.display()))?;
  }
  if let Some(file) = file {
    work.fetch("Downloading Qwen4", file, &model)?;
  }
  let audio = plan.folder.join(EAR.name);
  if ear {
    work.fetch("Downloading the ear", &EAR, &audio)?;
  }
  config.set(&json!({
    "basalt": basalt,
    "model": model,
    "audio": ear.then_some(audio),
  }))?;
  let _ = fs::remove_file(Plan::file());
  Ok(())
}

fn room(plan: &Plan, fetch: &[&Remote]) -> Result<()> {
  let missing: u64 = fetch
    .iter()
    .map(|f| {
      let to = plan.folder.join(f.name);
      let have = size(&to).max(size(&part(&to)));
      f.bytes.saturating_sub(have)
    })
    .sum();
  let engine = if same_drive(&plan.folder, &home()) || missing == 0 {
    ENGINE_ROOM
  } else {
    0
  };
  let need = missing + SPARE + engine;
  match free(&plan.folder) {
    None if missing > 0 => Err(format!("{} isn't there.", plan.folder.display())),
    Some(free) if missing > 0 && free < need => Err(format!(
      "{} needs {} free and has {}. Choose another folder.",
      plan.folder.display(),
      gb(need),
      gb(free)
    )),
    _ => Ok(()),
  }
}

impl Work<'_> {
  fn say(&mut self, doing: &str) -> Result<()> {
    self.now = Progress {
      doing: doing.into(),
      note: std::mem::take(&mut self.now.note),
      ..Progress::default()
    };
    (self.report)(&self.now);
    self.go_on()
  }

  fn go_on(&self) -> Result<()> {
    if self.stop.load(Ordering::Relaxed) {
      Err(PAUSED.into())
    } else {
      Ok(())
    }
  }

  /// Basalt, and whatever this PC lacks to run it.
  fn engine(&mut self) -> Result<PathBuf> {
    let root = home().join("engine");
    let dir = root.join(ENGINE.name.trim_end_matches(".zip"));
    let exe = dir.join("bin/basalt.exe");
    fs::create_dir_all(&root).map_err(text)?;
    if !exe.exists() {
      let zip = root.join(ENGINE.name);
      self.fetch("Downloading the engine", &ENGINE, &zip)?;
      let new = root.join("new");
      unpack(&zip, &new)?;
      fs::rename(new.join(dir.file_name().unwrap_or_default()), &dir).map_err(text)?;
      let _ = fs::remove_dir(&new);
      let _ = fs::remove_file(&zip);
    }
    if !system().join("msvcp140_atomic_wait.dll").exists() && !dir.join("bin/msvcp140.dll").exists()
    {
      self.dlls("Downloading the engine's tools", &RUNTIME, &root, &dir)?;
    }
    self.say("Checking your PC")?;
    let found = Doctor::ask(&exe)?;
    for (id, what) in [
      ("gpu", "Nosedive needs an NVIDIA RTX 50 card."),
      (
        "driver",
        "Your NVIDIA driver is too old. Update it and try again.",
      ),
    ] {
      if let Some(why) = found.problem(id) {
        return Err(format!("{what} ({why})"));
      }
    }
    self.now.note = found.note();
    if found.problem("python").is_some() {
      self.python(&root, &dir)?;
    }
    if found.problem("cublas").is_some() {
      self.dlls("Downloading NVIDIA's maths library", &MATHS, &root, &dir)?;
    }
    self.say("Checking the engine")?;
    match Doctor::ask(&exe)?.any_problem() {
      Some(why) => Err(format!("The engine can't run here: {why}")),
      None => Ok(exe),
    }
  }

  /// Put the libraries of a Python package beside the engine.
  fn dlls(&mut self, doing: &str, file: &Remote, root: &Path, dir: &Path) -> Result<()> {
    let wheel = root.join(file.name);
    self.fetch(doing, file, &wheel)?;
    self.say("Unpacking")?;
    let new = root.join("new");
    unpack(&wheel, &new)?;
    let mut dlls = Vec::new();
    find_dlls(&new, &mut dlls);
    for dll in dlls {
      let to = dir.join("bin").join(dll.file_name().unwrap_or_default());
      fs::rename(&dll, to).map_err(text)?;
    }
    let _ = fs::remove_dir_all(&new);
    Ok(())
  }

  /// The packages Basalt's server needs, and a Python for them that nothing else on the PC uses.
  fn python(&mut self, root: &Path, dir: &Path) -> Result<()> {
    let uv = root.join("uv/uv.exe");
    if !uv.exists() {
      let zip = root.join(UV.name);
      self.fetch("Downloading the engine's tools", &UV, &zip)?;
      unpack(&zip, &root.join("uv"))?;
      let _ = fs::remove_file(&zip);
    }
    self.say("Getting Python ready")?;
    let cache = root.join("cache");
    let log = root.join("python.log");
    let out = File::create(&log).map_err(text)?;
    let mut child = quiet(&uv)
      .args([
        "sync",
        "--frozen",
        "--no-dev",
        "--managed-python",
        "--python",
        PYTHON,
        "--no-build",
        "--no-config",
      ])
      .current_dir(dir)
      .env("UV_PYTHON_INSTALL_DIR", root.join("python"))
      .env("UV_CACHE_DIR", &cache)
      .env_remove("VIRTUAL_ENV")
      .env_remove("UV_PROJECT_ENVIRONMENT")
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(out)
      .spawn()
      .map_err(text)?;
    let done = loop {
      if let Some(code) = child.try_wait().map_err(text)? {
        break code;
      }
      if self.go_on().is_err() {
        let _ = child.kill();
        let _ = child.wait();
      }
      std::thread::sleep(Duration::from_millis(100));
    };
    self.go_on()?;
    let _ = fs::remove_dir_all(cache);
    if done.success() {
      return Ok(());
    }
    let said = fs::read_to_string(&log).unwrap_or_default();
    let last = said.lines().rfind(|l| !l.trim().is_empty());
    Err(format!(
      "Python could not be set up: {}",
      last.unwrap_or("no reason given").trim()
    ))
  }

  /// Download a file, going on where an earlier try stopped. It takes its name once its hash is right.
  fn fetch(&mut self, doing: &str, file: &Remote, to: &Path) -> Result<()> {
    if size(to) == file.bytes {
      return Ok(());
    }
    let part = part(to);
    let at = |e: std::io::Error| format!("{}: {e}", part.display());
    let mut out = OpenOptions::new()
      .read(true)
      .write(true)
      .create(true)
      .truncate(false)
      .open(&part)
      .map_err(at)?;
    if size(&part) > file.bytes {
      out.set_len(0).map_err(at)?;
    }
    let mut hash = Sha256::new();
    let mut have = 0;
    let mut buf = vec![0; 1 << 20];
    if size(&part) > 0 {
      self.say("Checking what is there already")?;
      self.now.total = size(&part);
      let mut meter = Meter::new(0);
      loop {
        let n = out.read(&mut buf).map_err(at)?;
        if n == 0 {
          break;
        }
        hash.update(&buf[..n]);
        have += n as u64;
        self.tick(&mut meter, have)?;
      }
    }
    self.say(doing)?;
    self.now.total = file.bytes;
    let mut meter = Meter::new(have);
    let mut failures = 0;
    while have < file.bytes {
      let before = have;
      let tried = self.piece(
        file,
        have,
        |bytes| {
          hash.update(bytes);
          have += bytes.len() as u64;
          out.write_all(bytes)
        },
        &mut meter,
        &mut buf,
      );
      match tried {
        Ok(()) => failures = 0,
        Err(Trouble::Here(e)) => return Err(e),
        Err(Trouble::Net(e)) => {
          failures = if have > before { 0 } else { failures + 1 };
          if failures == 6 {
            return Err(format!("{} could not be downloaded: {e}", file.name));
          }
          for _ in 0..failures * 20 {
            self.go_on()?;
            std::thread::sleep(Duration::from_millis(100));
          }
        }
      }
    }
    if hash.finalize()[..] != unhex(file.sha256)[..] {
      drop(out);
      let _ = fs::remove_file(&part);
      return Err(format!("{} arrived damaged. Try again.", file.name));
    }
    out.seek(SeekFrom::End(0)).map_err(at)?;
    out.sync_all().map_err(at)?;
    drop(out);
    fs::rename(&part, to).map_err(at)
  }

  /// The next stretch of the file.
  fn piece(
    &mut self,
    file: &Remote,
    from: u64,
    mut take: impl FnMut(&[u8]) -> std::io::Result<()>,
    meter: &mut Meter,
    buf: &mut [u8],
  ) -> std::result::Result<(), Trouble> {
    self.go_on().map_err(Trouble::Here)?;
    let end = (from + PIECE).min(file.bytes) - 1;
    let mut r = self
      .http
      .get(file.url)
      .header("Range", format!("bytes={from}-{end}"))
      .call()
      .map_err(|e| Trouble::Net(text(e)))?;
    if r.status() != 206 {
      return Err(Trouble::Net(format!("the server said {}", r.status())));
    }
    let mut body = r.body_mut().as_reader().take(end + 1 - from);
    let mut at = from;
    while at <= end {
      let n = body.read(buf).map_err(|e| Trouble::Net(text(e)))?;
      if n == 0 {
        return Err(Trouble::Net("the connection ended early".into()));
      }
      take(&buf[..n]).map_err(|e| Trouble::Here(format!("The file can't be written: {e}")))?;
      at += n as u64;
      self.tick(meter, at).map_err(Trouble::Here)?;
    }
    Ok(())
  }

  fn tick(&mut self, meter: &mut Meter, done: u64) -> Result<()> {
    if let Some(speed) = meter.at(done) {
      self.now.done = done;
      self.now.speed = speed;
      (self.report)(&self.now);
    }
    self.go_on()
  }
}

enum Trouble {
  /// worth another try
  Net(String),
  /// the disk, or the user stopped it
  Here(String),
}

/// The speed of the last few seconds.
struct Meter {
  seen: std::collections::VecDeque<(Instant, u64)>,
}

impl Meter {
  fn new(done: u64) -> Self {
    Self {
      seen: [(Instant::now(), done)].into(),
    }
  }

  /// Bytes a second, when it's time to show something new.
  fn at(&mut self, done: u64) -> Option<f64> {
    let now = Instant::now();
    let (last, _) = *self.seen.back()?;
    if now - last < Duration::from_millis(200) {
      return None;
    }
    self.seen.push_back((now, done));
    if self.seen.len() > 40 {
      self.seen.pop_front();
    }
    let (first, then) = *self.seen.front()?;
    Some((done - then) as f64 / (now - first).as_secs_f64())
  }
}

/// What `basalt doctor` says about this PC.
struct Doctor(Value);

impl Doctor {
  fn ask(exe: &Path) -> Result<Self> {
    let out = quiet(exe)
      .args(["doctor", "--json"])
      .current_dir(
        exe
          .parent()
          .and_then(Path::parent)
          .unwrap_or(Path::new(".")),
      )
      .stdin(Stdio::null())
      .output()
      .map_err(|e| format!("The engine didn't start: {e}"))?;
    serde_json::from_slice(&out.stdout).map(Self).map_err(|_| {
      let said = String::from_utf8_lossy(&out.stderr);
      format!("The engine didn't start ({}). {}", out.status, said.trim())
    })
  }

  fn failed(&self) -> impl Iterator<Item = &Value> {
    let checks = self.0["checks"].as_array();
    let all = checks.map(Vec::as_slice).unwrap_or_default();
    all.iter().filter(|c| c["status"] == "fail")
  }

  fn problem(&self, id: &str) -> Option<&str> {
    self.failed().find(|c| c["id"] == id)?["message"].as_str()
  }

  /// What stops the engine itself. The model isn't there yet, and the port is checked when it starts.
  fn any_problem(&self) -> Option<&str> {
    ["driver", "gpu", "cublas", "python"]
      .iter()
      .find_map(|id| self.problem(id))
  }

  /// It may run, but it wasn't made for a PC this small.
  fn note(&self) -> String {
    let card = self.0["gpus"].as_array().and_then(|g| {
      let most = g.iter().filter_map(|g| g["vram_mib"].as_u64()).max();
      most.filter(|m| *m < 15_000)
    });
    let ram = self.0["ram"]["total_mib"].as_u64().filter(|m| *m < 30_000);
    match (card, ram) {
      (Some(m), _) => format!(
        "Your graphics card has {} GB. Nosedive is made for 16 GB, so it may not run.",
        (m + 512) / 1024
      ),
      (_, Some(m)) => format!(
        "This PC has {} GB of memory. Nosedive is made for 32 GB, so it may not run.",
        (m + 512) / 1024
      ),
      _ => String::new(),
    }
  }
}

/// Does this model file have an ear? An error says why it can't be used at all.
pub fn check_model(path: &Path) -> Result<bool> {
  let (names, meta) = read_header(path).ok_or_else(|| {
    if path.is_file() {
      "That isn't a .basalt model file.".to_owned()
    } else {
      "There is no file there.".to_owned()
    }
  })?;
  let kv = &meta["gguf_kv"];
  let qwen4_35b = kv["general.architecture"] == "qwen4exp"
    && kv["qwen4exp.block_count"] == 40
    && kv["qwen4exp.embedding_length"] == 2048;
  if names.iter().any(|n| n == "dense") && qwen4_35b {
    Ok(names.iter().any(|n| n == "audio/ear"))
  } else if names.iter().any(|n| n == "audio/ear") {
    Err("That is only the ear. Choose the file of the model itself.".into())
  } else {
    Err("That is another model. The ear only fits Qwen4-35B-A3B.".into())
  }
}

/// The names of the sections, and the description. The layout is in Basalt's tools/model_file.py.
fn read_header(path: &Path) -> Option<(Vec<String>, Value)> {
  let mut f = File::open(path).ok()?;
  let mut head = vec![0; 64 << 10];
  f.read_exact(&mut head).ok()?;
  if &head[..8] != b"BASALTMF" {
    return None;
  }
  let sections = u32::from_le_bytes(head[12..16].try_into().ok()?) as usize;
  let mut names = Vec::new();
  let mut meta = None;
  for entry in head[64..].chunks_exact(128).take(sections) {
    let name = String::from_utf8_lossy(&entry[..64]);
    let name = name.trim_end_matches('\0').to_owned();
    if name == "meta" {
      let number = |at: usize| Some(u64::from_le_bytes(entry[at..at + 8].try_into().ok()?));
      meta = Some((number(64)?, number(72)?));
    }
    names.push(name);
  }
  let (at, bytes) = meta.filter(|(_, bytes)| *bytes < 256 << 20)?;
  f.seek(SeekFrom::Start(at)).ok()?;
  let mut read = vec![0; bytes as usize];
  f.read_exact(&mut read).ok()?;
  Some((names, serde_json::from_slice(&read).ok()?))
}

/// A path as Explorer's "Copy as path" gives it, without the quotes.
pub fn clean(path: &str) -> PathBuf {
  path.trim().trim_matches('"').into()
}

/// Where the model goes unless the user says otherwise: beside the app's own files, or on the emptiest drive.
pub fn best_folder() -> PathBuf {
  let here = home().join("models");
  let enough = MODELS[0].file.bytes + SPARE + ENGINE_ROOM;
  if free(&here).is_some_and(|f| f > enough) {
    return here;
  }
  ('A'..='Z')
    .map(|c| format!("{c}:\\"))
    // SAFETY: the text lives through the call.
    .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root)) } == 3) // a disk in the PC
    .filter_map(|root| Some((free(Path::new(&root))?, root)))
    .filter(|(free, _)| *free > enough)
    .max()
    .map_or(here, |(_, root)| Path::new(&root).join("Nosedive"))
}

/// The free bytes of the drive a folder is on, or would be.
pub fn free(folder: &Path) -> Option<u64> {
  let there = folder.ancestors().find(|p| p.is_dir())?;
  let mut bytes = 0;
  // SAFETY: the text and the number live through the call.
  unsafe { GetDiskFreeSpaceExW(&HSTRING::from(there), Some(&raw mut bytes), None, None) }.ok()?;
  Some(bytes)
}

fn same_drive(a: &Path, b: &Path) -> bool {
  let drive = |p: &Path| {
    p.components()
      .next()
      .map(|c| c.as_os_str().to_ascii_lowercase())
  };
  drive(a) == drive(b)
}

/// Is this download there, whole?
pub fn has(folder: &Path, file: &Remote) -> bool {
  size(&folder.join(file.name)) == file.bytes
}

fn system() -> PathBuf {
  let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
  Path::new(&windows).join("System32")
}

/// With Windows' own tar, which reads zips. It gets names from inside the folder only, since it stumbles over letters
/// like "é" in a path.
fn unpack(zip: &Path, to: &Path) -> Result<()> {
  let _ = fs::remove_dir_all(to);
  fs::create_dir_all(to).map_err(text)?;
  let name = zip.file_name().unwrap_or_default();
  let beside = to.join(name);
  fs::rename(zip, &beside).map_err(text)?;
  let out = quiet(system().join("tar.exe"))
    .arg("-xf")
    .arg(name)
    .current_dir(to)
    .stdin(Stdio::null())
    .output()
    .map_err(text)?;
  let _ = fs::remove_file(&beside);
  if out.status.success() {
    Ok(())
  } else {
    let said = String::from_utf8_lossy(&out.stderr);
    Err(format!(
      "{} can't be unpacked: {}",
      zip.display(),
      said.trim()
    ))
  }
}

fn find_dlls(dir: &Path, found: &mut Vec<PathBuf>) {
  for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
    let path = entry.path();
    if path.is_dir() {
      find_dlls(&path, found);
    } else if path
      .extension()
      .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
    {
      found.push(path);
    }
  }
}

fn part(to: &Path) -> PathBuf {
  let mut name = to.as_os_str().to_owned();
  name.push(".part");
  name.into()
}

fn size(path: &Path) -> u64 {
  fs::metadata(path).map_or(0, |m| m.len())
}

fn gb(bytes: u64) -> String {
  format!("{:.0} GB", bytes as f64 / 1e9)
}

fn unhex(s: &str) -> Vec<u8> {
  (0..s.len())
    .step_by(2)
    .filter_map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
    .collect()
}

fn text(e: impl std::fmt::Display) -> String {
  e.to_string()
}

/// Keeps the PC from going to sleep while this thread works.
struct Awake;

impl Awake {
  fn new() -> Self {
    Self::set(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
    Self
  }

  fn set(state: EXECUTION_STATE) {
    // SAFETY: a plain call.
    unsafe { SetThreadExecutionState(state) };
  }
}

impl Drop for Awake {
  fn drop(&mut self) {
    Self::set(ES_CONTINUOUS);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// A file with the header of a model: the sections' names, and what "meta" says.
  fn model(name: &str, sections: &[&str], meta: &Value) -> PathBuf {
    let meta = meta.to_string();
    let mut out = b"BASALTMF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend((sections.len() as u32).to_le_bytes());
    out.resize(64, 0);
    for s in sections {
      let mut entry = s.as_bytes().to_vec();
      entry.resize(64, 0);
      entry.extend((64u64 << 10).to_le_bytes());
      entry.extend((meta.len() as u64).to_le_bytes());
      entry.resize(128, 0);
      out.extend(entry);
    }
    out.resize(64 << 10, 0);
    out.extend(meta.as_bytes());
    let file = std::env::temp_dir().join(format!("nosedive-test-{}-{name}", std::process::id()));
    fs::write(&file, out).unwrap();
    file
  }

  #[test]
  fn knows_which_models_fit() {
    let qwen4 = json!({"gguf_kv": {"general.architecture": "qwen4exp", "qwen4exp.block_count": 40,
                                   "qwen4exp.embedding_length": 2048}});
    let hears = model("a", &["dense", "meta", "audio/ear"], &qwen4);
    let deaf = model("b", &["dense", "meta"], &qwen4);
    let other = json!({"gguf_kv": {"general.architecture": "gemma4"}});
    let other = model("c", &["dense", "meta"], &other);
    let ear = model("d", &["meta", "audio/ear"], &json!({}));
    assert_eq!(check_model(&hears), Ok(true));
    assert_eq!(check_model(&deaf), Ok(false));
    assert!(check_model(&other).unwrap_err().contains("another model"));
    assert!(check_model(&ear).unwrap_err().contains("only the ear"));
    assert!(check_model(Path::new("C:/nothing"))
      .unwrap_err()
      .contains("no file"));
    for f in [hears, deaf, other, ear] {
      fs::write(&f, "text").unwrap();
      assert!(check_model(&f).unwrap_err().contains("isn't a .basalt"));
      fs::remove_file(f).unwrap();
    }
  }

  #[test]
  fn takes_a_copied_path() {
    assert_eq!(
      clean(" \"C:\\My models\\a.basalt\" "),
      Path::new("C:\\My models\\a.basalt")
    );
  }

  #[test]
  fn hashes_are_whole() {
    for f in [
      &MODELS[0].file,
      &MODELS[1].file,
      &EAR,
      &ENGINE,
      &UV,
      &MATHS,
      &RUNTIME,
    ] {
      assert_eq!(unhex(f.sha256).len(), 32, "{}", f.name);
    }
  }
}
