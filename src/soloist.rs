//! Spotify Soloist, Spotify's own headless player, driven over its local WebSocket API.
//!
//! Spotify refuses the built-in player on some accounts. Soloist is the official way to play from
//! another app: the user downloads it from Spotify, saves their own key in it and picks it once in
//! the Spotify app. Lowglow never bundles it, and never keeps the key itself.
use crate::engine::{Cmd, Shared};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;

pub const KEY_PAGE: &str = "https://developer.spotify.com/dashboard/soloist";
const CDN: &str = "https://soloist-builds.spotifycdn.com/";
const NAME: &str = "Lowglow";
const BIN: &str = if cfg!(windows) { "soloist.exe" } else { "soloist" };

/// How far setup has come.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Solo {
    /// Not in use.
    #[default]
    Off,
    /// Turned on but not downloaded.
    Missing,
    Downloading(u8),
    NeedKey,
    Starting,
    /// Waiting to be picked in the Spotify app.
    Pairing,
    Ready,
    Failed(String),
}

#[derive(Debug, PartialEq)]
pub enum Ev {
    Status(Solo),
    Track(String),
    Playing(bool),
    /// Whether Soloist is the device this account is playing on.
    Active(bool),
    /// Position in ms when the event was made, and how long ago that was.
    Pos { ms: u32, age: u32, moving: bool },
    /// Nothing left to play.
    Idle,
    Error(String),
}

pub struct Handle(pub UnboundedSender<Value>);

impl Handle {
    pub fn send(&self, name: &str, extra: Value) {
        let mut v = json!({ "type": "command", "command": name });
        if let (Some(v), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            v.extend(e.clone());
        }
        let _ = self.0.send(v);
    }
}

fn root() -> PathBuf {
    crate::store::dir().join("soloist")
}
fn data() -> PathBuf {
    root().join("data")
}

fn archive() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "soloist_release_windows_x86_64.zip",
        ("linux", "x86_64") => "soloist_release_x86_64.tar.gz",
        ("linux", "aarch64") => "soloist_release_arm64.tar.gz",
        ("macos", "aarch64") => "soloist_release_osx_arm64.tar.gz",
        _ => return None,
    })
}

fn has_key() -> bool {
    std::fs::metadata(data().join("credentials").join("api_key")).is_ok_and(|m| m.len() > 0)
}

fn quiet(c: &mut tokio::process::Command) {
    c.kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // no console window
}

/// Fetch the official build straight from Spotify.
pub async fn download(tx: &UnboundedSender<Cmd>) -> Result<(), String> {
    let name = archive().ok_or("Spotify has no Soloist build for this computer")?;
    let say = |p| {
        let _ = tx.send(Cmd::Solo(Ev::Status(Solo::Downloading(p))));
    };
    say(0);
    let dir = root();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(name);
    let client = reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30)).build();
    let get = async {
        let mut r = client?.get(format!("{CDN}{name}")).send().await?.error_for_status()?;
        let total = r.content_length().unwrap_or(12_000_000).max(1);
        let (mut buf, mut shown) = (Vec::with_capacity(total.min(64 << 20) as usize), 0);
        while let Some(c) = r.chunk().await? {
            buf.extend_from_slice(&c);
            let p = (buf.len() as u64 * 100 / total).min(99) as u8;
            if p > shown {
                shown = p;
                say(p);
            }
            if buf.len() > 256 << 20 {
                break;
            }
        }
        Ok::<_, reqwest::Error>(buf)
    };
    let buf = get.await.map_err(|e| format!("Download failed: {e}"))?;
    std::fs::write(&file, buf).map_err(|e| e.to_string())?;
    // Windows has shipped a tar that also reads zip files since Windows 10.
    let tar = match std::env::var_os("SystemRoot") {
        Some(r) if cfg!(windows) => PathBuf::from(r).join("System32").join("tar.exe"),
        _ => "tar".into(),
    };
    let mut c = tokio::process::Command::new(tar);
    c.arg("-xf").arg(&file).arg("-C").arg(&dir).stdin(Stdio::null());
    quiet(&mut c);
    let out = c.output().await.map_err(|e| format!("Could not unpack Soloist: {e}"))?;
    let _ = std::fs::remove_file(&file);
    if !out.status.success() || !dir.join(BIN).is_file() {
        return Err(format!("Could not unpack Soloist: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

/// Hand the key to Soloist, which stores it. It goes through a pipe, never the command line.
pub async fn save_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.len() < 8 || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("That does not look like a Soloist key".into());
    }
    let mut c = tokio::process::Command::new(root().join(BIN));
    c.arg("setup-api-key").arg("--data-dir").arg(data()).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    quiet(&mut c);
    std::fs::create_dir_all(data()).map_err(|e| e.to_string())?;
    let mut p = c.spawn().map_err(|e| format!("Could not start Soloist: {e}"))?;
    if let Some(mut i) = p.stdin.take() {
        let _ = i.write_all(format!("{key}\n").as_bytes()).await;
    }
    let out = tokio::time::timeout(Duration::from_secs(15), p.wait_with_output()).await;
    match out {
        Ok(Ok(o)) if o.status.success() => Ok(()),
        Ok(Ok(o)) => Err(String::from_utf8_lossy(&o.stderr).trim().replace(key, "***")),
        _ => Err("Soloist did not accept the key".into()),
    }
}

/// Start Soloist and keep it running until the handle is dropped.
pub fn start(s: Arc<Shared>, tx: UnboundedSender<Cmd>) -> Handle {
    let (cmd, mut rx) = unbounded_channel();
    tokio::spawn(async move {
        let say = |st: Solo| {
            let _ = tx.send(Cmd::Solo(Ev::Status(st)));
        };
        if !root().join(BIN).is_file() {
            return say(Solo::Missing);
        }
        if !has_key() {
            return say(Solo::NeedKey);
        }
        let mut falls = 0;
        loop {
            say(Solo::Starting);
            let t = Instant::now();
            match session(&s, &tx, &mut rx).await {
                End::Closed => return,
                End::Final(why) => return say(why),
                End::Lost(why) => {
                    log::warn!("soloist stopped: {why}");
                    falls = if t.elapsed().as_secs() > 120 { 1 } else { falls + 1 };
                    if falls > 3 {
                        return say(Solo::Failed(why));
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    });
    Handle(cmd)
}

enum End {
    Closed,
    Lost(String),
    Final(Solo),
}

async fn port(dir: &Path) -> Option<u16> {
    std::fs::read_to_string(dir.join("ws.port")).ok()?.trim().parse().ok()
}

async fn session(s: &Arc<Shared>, tx: &UnboundedSender<Cmd>, rx: &mut UnboundedReceiver<Value>) -> End {
    let dir = data();
    let open = |p: u16| async move {
        let u = format!("ws://127.0.0.1:{p}");
        tokio::time::timeout(Duration::from_secs(3), tokio_tungstenite::connect_async(u)).await.ok()?.ok()
    };
    // One may still be running if Lowglow was closed abruptly; the data folder allows only one.
    let mut found = match port(&dir).await {
        Some(p) => open(p).await,
        None => None,
    };
    let mut child = None;
    let mut last = String::new();
    if found.is_none() {
        let _ = std::fs::remove_file(dir.join("ws.port"));
        let vol = (s.state.lock().unwrap().set.volume * 100.0).round() as u32;
        let mut c = tokio::process::Command::new(root().join(BIN));
        c.args(["-n", NAME, "--integrator-name", "lowglow", "-w", "127.0.0.1:0", "-z", "500", "-i", &vol.to_string(), "-D"]);
        c.arg(&dir).arg("-C").arg(root().join("cache"));
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        quiet(&mut c);
        let mut p = match c.spawn() {
            Ok(p) => p,
            Err(e) => return End::Final(Solo::Failed(format!("Could not start Soloist: {e}"))),
        };
        let (Some(o), Some(e)) = (p.stdout.take(), p.stderr.take()) else { return End::Lost("no output".into()) };
        let (ltx, mut lines) = unbounded_channel::<String>();
        let other = ltx.clone();
        tokio::spawn(async move { read(o, ltx).await });
        tokio::spawn(async move { read(e, other).await });
        let t = Instant::now();
        while found.is_none() && t.elapsed().as_secs() < 20 {
            while let Ok(l) = lines.try_recv() {
                last = l;
            }
            if let Ok(Some(st)) = p.try_wait() {
                tokio::time::sleep(Duration::from_millis(100)).await;
                while let Ok(l) = lines.try_recv() {
                    last = l;
                }
                return ended(st.code(), last);
            }
            if let Some(n) = port(&dir).await {
                found = open(n).await;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        child = Some((p, lines));
    }
    let Some((mut ws, _)) = found else { return End::Lost("Soloist did not answer".into()) };
    let pid = match &child {
        Some((p, _)) => p.id(),
        None => std::fs::read_to_string(dir.join("soloist.pid")).ok().and_then(|p| p.trim().parse().ok()),
    };
    let _ear = pid.map(|p| crate::soloist::listen(s.clone(), p));
    loop {
        let line = async {
            match child.as_mut() {
                Some((_, l)) => l.recv().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            m = rx.recv() => match m {
                Some(v) => if ws.send(Message::text(v.to_string())).await.is_err() { return End::Lost(last) },
                None => return End::Closed, // dropping the child ends it
            },
            m = ws.next() => match m {
                Some(Ok(Message::Text(t))) => parse(&t, epoch()).into_iter().for_each(|e| { let _ = tx.send(Cmd::Solo(e)); }),
                Some(Ok(_)) => {}
                _ => {
                    let code = match child.as_mut() {
                        Some((p, _)) => tokio::time::timeout(Duration::from_secs(3), p.wait()).await.ok().and_then(|r| r.ok()).and_then(|s| s.code()),
                        None => None,
                    };
                    return ended(code, last);
                }
            },
            l = line => match l {
                Some(l) => {
                    if l.contains("login failed") {
                        return End::Final(Solo::Failed("Spotify did not accept the key. Paste it again, or make a new one.".into()));
                    }
                    last = l;
                }
                None => {
                    let code = match child.as_mut() { Some((p, _)) => p.wait().await.ok().and_then(|s| s.code()), None => None };
                    return ended(code, last);
                }
            },
        }
    }
}

fn ended(code: Option<i32>, last: String) -> End {
    if code == Some(10) {
        let _ = std::fs::remove_file(root().join(BIN));
        return End::Final(Solo::Missing); // builds expire after 90 days: get the new one
    }
    if last.contains("API key setup is incomplete") {
        return End::Final(Solo::NeedKey);
    }
    End::Lost(if last.is_empty() { "Soloist closed".into() } else { last })
}

async fn read(r: impl tokio::io::AsyncRead + Unpin, tx: UnboundedSender<String>) {
    let mut l = BufReader::new(r).lines();
    while let Ok(Some(t)) = l.next_line().await {
        let t = t.trim();
        // Lines that name the account stay out of the log.
        if !t.is_empty() && !t.contains("logged in as") {
            log::info!("soloist: {t}");
            let _ = tx.send(t.to_string());
        }
    }
}

fn epoch() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// One message from Soloist, as what Lowglow needs to know.
pub fn parse(text: &str, now: i64) -> Vec<Ev> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let track = |v: &Value| v["item"]["uri"].as_str().filter(|u| !u.is_empty()).map(|u| Ev::Track(u.into()));
    let pos = |v: &Value| {
        let p = &v["position"];
        Some(Ev::Pos {
            ms: p["position_ms"].as_f64()? as u32,
            age: (now - p["timestamp_ms"].as_f64()? as i64).clamp(0, 86_400_000) as u32,
            moving: p["speed"].as_f64().unwrap_or(1.0) > 0.0,
        })
    };
    let status = |v: &Value| match v["status"].as_str()? {
        "playing" | "buffering" => Some(Ev::Playing(true)),
        "paused" => Some(Ev::Playing(false)),
        "idle" => Some(Ev::Idle),
        _ => None,
    };
    match v["type"].as_str().unwrap_or("") {
        "auth_state" => vec![Ev::Active(v["is_active"] == true), Ev::Status(if v["logged_in"] == true { Solo::Ready } else { Solo::Pairing })],
        "device_changed" => vec![Ev::Active(v["is_active"] == true)],
        "playback_state" => track(&v).into_iter().chain(status(&v)).chain(pos(&v)).collect(),
        "track_changed" => track(&v).into_iter().collect(),
        "playback_changed" => status(&v).into_iter().collect(),
        "position_sync" => pos(&v).into_iter().collect(),
        "error" => vec![Ev::Error(v["message"].as_str().unwrap_or("Soloist error").into())],
        _ => vec![],
    }
}

/// Stops listening when dropped.
pub struct Ear(#[allow(dead_code)] Arc<std::sync::atomic::AtomicBool>);
impl Drop for Ear {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Follow what Soloist is playing so the visuals can move to it. Nothing is kept or changed.
/// Where the system cannot do this, the visuals run on a gentle rhythm of their own.
fn listen(s: Arc<Shared>, pid: u32) -> Ear {
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    #[cfg(windows)]
    {
        let stop = stop.clone();
        std::thread::spawn(move || {
            use std::sync::atomic::Ordering::Relaxed;
            #[allow(deprecated)]
            let _ = wasapi::initialize_mta().ok();
            // Soloist alone if Windows allows it, else whatever the speakers play.
            let mut only = Some(pid);
            let mut said = 0;
            while !stop.load(Relaxed) {
                if let Err(e) = hear(&s, only, &stop) {
                    if said < 4 {
                        log::info!("visuals: could not follow {}: {e}", if only.is_some() { "the player" } else { "the speakers" });
                        said += 1;
                    }
                    only = if only.is_some() { None } else { Some(pid) };
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        });
    }
    #[cfg(not(windows))]
    let _ = (s, pid);
    Ear(stop)
}

#[cfg(windows)]
fn hear(s: &Shared, only: Option<u32>, stop: &std::sync::atomic::AtomicBool) -> Result<(), Box<dyn std::error::Error>> {
    use wasapi::*;
    let fmt = WaveFormat::new(32, 32, SampleType::Float, crate::mixer::RATE, 2, None);
    let mut c = match only {
        Some(pid) => AudioClient::new_application_loopback_client(pid, true).join()?,
        // Wine, where the test runs, can only record from inputs.
        None => DeviceEnumerator::new()?.get_default_device(if cfg!(test) { Direction::Capture } else { Direction::Render })?.get_iaudioclient()?,
    };
    c.initialize_client(&fmt, Direction::Capture, StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 }, None)?;
    let ev = c.set_get_eventhandle()?;
    let cap = c.get_audiocaptureclient()?;
    c.start_stream()?;
    let mut q = std::collections::VecDeque::new();
    let now = std::time::Instant::now;
    let (mut packet, mut good) = (now(), now());
    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
        while cap.get_next_packet_size()?.unwrap_or(0) > 0 {
            cap.read_from_device_to_deque(&mut q)?;
        }
        let b: Vec<u8> = q.drain(..q.len() / 8 * 8).collect();
        let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if !b.is_empty() {
            packet = now();
            s.mixer.feed(b.chunks_exact(8).map(|c| (f(&c[..4]) + f(&c[4..])) * 0.5));
        } else if packet.elapsed().as_millis() > 60 {
            // Silence may come as nothing at all.
            s.mixer.feed(std::iter::repeat_n(0.0, 512));
        }
        if !s.mixer.deaf() {
            good = now();
        } else if good.elapsed().as_secs() >= 3 {
            return Err("only silence".into());
        }
        let _ = ev.wait_for_event(12); // never wait long: the visuals should be on the beat
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_become_events() {
        let t = r#"{"type":"playback_state","status":"playing","item":{"uri":"spotify:track:a"},"position":{"position_ms":45000,"timestamp_ms":1000,"speed":1.0}}"#;
        assert_eq!(
            parse(t, 1500),
            [Ev::Track("spotify:track:a".into()), Ev::Playing(true), Ev::Pos { ms: 45_000, age: 500, moving: true }]
        );
        assert_eq!(parse(r#"{"type":"auth_state","logged_in":false}"#, 0), [Ev::Active(false), Ev::Status(Solo::Pairing)]);
        assert_eq!(parse(r#"{"type":"playback_changed","status":"idle"}"#, 0), [Ev::Idle]);
        assert!(parse("junk", 0).is_empty() && parse(r#"{"type":"queue_changed"}"#, 0).is_empty());
    }

    #[test]
    fn commands_are_flat() {
        let (tx, mut rx) = unbounded_channel();
        Handle(tx).send("seek", json!({ "position_ms": 5 }));
        assert_eq!(rx.try_recv().unwrap(), json!({ "type": "command", "command": "seek", "position_ms": 5 }));
    }

    /// Needs a sound card with something playing: run by hand.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn hears_the_speakers() {
        crate::logfile::start();
        let s = crate::engine::silent_shared();
        s.mixer.external(0, 0, true);
        let ear = listen(s.clone(), std::process::id());
        let t = std::time::Instant::now();
        while s.mixer.deaf() && t.elapsed().as_secs() < 20 {
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("heard after {:?}", t.elapsed());
        let mut tap = [0.0; crate::mixer::TAP];
        s.mixer.tap(&mut tap);
        drop(ear);
        assert!(!s.mixer.deaf() && tap.iter().any(|v| v.abs() > 0.01));
    }
}
