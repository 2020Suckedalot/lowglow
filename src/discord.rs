//! Discord "Listening to" status over Discord's local pipe. Nothing runs unless it is turned on.
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, PartialEq, Debug)]
pub struct Song {
    pub name: String,
    pub artist: String,
    pub album: String,
    pub cover: String,
    pub pos: u32,
    pub ms: u32,
}

trait Pipe: Read + Write {}
impl<T: Read + Write> Pipe for T {}

#[cfg(windows)]
fn dial() -> Option<Box<dyn Pipe>> {
    (0..10).find_map(|i| {
        let f = std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok()?;
        Some(Box::new(f) as Box<dyn Pipe>)
    })
}

#[cfg(unix)]
fn dial() -> Option<Box<dyn Pipe>> {
    let base = ["XDG_RUNTIME_DIR", "TMPDIR"].iter().find_map(std::env::var_os).unwrap_or_else(|| "/tmp".into());
    let base = std::path::PathBuf::from(base);
    ["", "app/com.discordapp.Discord", "snap.discord"].iter().find_map(|sub| {
        (0..10).find_map(|i| {
            let s = std::os::unix::net::UnixStream::connect(base.join(sub).join(format!("discord-ipc-{i}"))).ok()?;
            s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
            Some(Box::new(s) as Box<dyn Pipe>)
        })
    })
}

/// Send one frame and read the reply. Discord answers a bad id by closing (op 2).
fn call(p: &mut dyn Pipe, op: u32, body: &serde_json::Value) -> std::io::Result<()> {
    let b = body.to_string();
    let mut f = op.to_le_bytes().to_vec();
    f.extend((b.len() as u32).to_le_bytes());
    f.extend(b.as_bytes());
    p.write_all(&f)?;
    let mut h = [0; 8];
    p.read_exact(&mut h)?;
    let n = u32::from_le_bytes(h[4..].try_into().unwrap()).min(1 << 16);
    let mut b = vec![0; n as usize];
    p.read_exact(&mut b)?;
    if h[0] == 2 { Err(std::io::ErrorKind::ConnectionRefused.into()) } else { Ok(()) }
}

fn activity(s: &Song) -> serde_json::Value {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let start = now.saturating_sub(s.pos as u64);
    // Discord rejects texts shorter than 2 or longer than 128 characters.
    let text = |t: &str| format!("{:<2}", t.chars().take(128).collect::<String>());
    let mut a = serde_json::json!({
        "type": 2, "details": text(&s.name), "state": text(&s.artist),
        "timestamps": { "start": start, "end": start + s.ms as u64 },
    });
    if !s.cover.is_empty() {
        a["assets"] = serde_json::json!({ "large_image": format!("https://i.scdn.co/image/{}", s.cover), "large_text": text(&s.album) });
    }
    a
}

/// `None` clears the status; dropping the sender disconnects.
pub fn start(id: String) -> Sender<Option<Song>> {
    let (tx, rx) = channel();
    std::thread::Builder::new().stack_size(256 << 10).spawn(move || run(&id, &rx)).ok();
    tx
}

fn run(id: &str, rx: &Receiver<Option<Song>>) {
    let mut pipe: Option<Box<dyn Pipe>> = None;
    let mut n = 0;
    let mut want: Option<(Option<Song>, Instant)> = None;
    loop {
        match rx.recv_timeout(Duration::from_secs(if want.is_some() { 15 } else { 3600 })) {
            Ok(s) => want = Some((s, Instant::now())),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
        while let Ok(s) = rx.try_recv() {
            want = Some((s, Instant::now()));
        }
        let Some((song, since)) = &want else { continue };
        if pipe.is_none() {
            pipe = dial().and_then(|mut p| call(&mut *p, 0, &serde_json::json!({"v": 1, "client_id": id})).ok().map(|_| p));
        }
        let Some(p) = &mut pipe else { continue }; // Discord is not running: try again later
        n += 1;
        let song = song.clone().map(|mut s| {
            s.pos += since.elapsed().as_millis() as u32;
            s
        });
        let args = serde_json::json!({"pid": std::process::id(), "activity": song.as_ref().map(activity)});
        match call(&mut **p, 1, &serde_json::json!({"cmd": "SET_ACTIVITY", "nonce": n.to_string(), "args": args})) {
            Ok(()) => want = None,
            Err(_) => pipe = None,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn speaks_the_protocol() {
        let d = std::env::temp_dir().join(format!("lg-discord-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let l = std::os::unix::net::UnixListener::bind(d.join("discord-ipc-0")).unwrap();
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &d) };
        let tx = start("42".into());
        tx.send(Some(Song { name: "X".into(), artist: "Me".into(), album: "Al".into(), cover: "ab".into(), pos: 1000, ms: 9000 })).unwrap();
        let (mut c, _) = l.accept().unwrap();
        let mut read = || {
            let mut h = [0; 8];
            c.read_exact(&mut h).unwrap();
            let mut b = vec![0; u32::from_le_bytes(h[4..].try_into().unwrap()) as usize];
            c.read_exact(&mut b).unwrap();
            c.write_all(&[1, 0, 0, 0, 2, 0, 0, 0, b'{', b'}']).unwrap();
            (h[0], serde_json::from_slice::<serde_json::Value>(&b).unwrap())
        };
        let (op, hello) = read();
        assert_eq!((op, hello["client_id"].as_str()), (0, Some("42")));
        let (op, set) = read();
        let a = &set["args"]["activity"];
        assert_eq!((op, a["details"].as_str(), a["type"].as_i64()), (1, Some("X "), Some(2)));
        assert_eq!(a["timestamps"]["end"].as_u64().unwrap() - a["timestamps"]["start"].as_u64().unwrap(), 9000);
        tx.send(None).unwrap();
        assert!(read().1["args"]["activity"].is_null());
        std::fs::remove_dir_all(d).unwrap();
    }
}
