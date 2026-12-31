//! `lowglow.log`, next to the settings: what went wrong, in case something does.
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

struct File(Mutex<Option<std::fs::File>>);
/// The last reason Spotify gave for refusing a playback key, plus one; 0 if none.
static KEY: AtomicU32 = AtomicU32::new(0);

pub fn start() {
    let p = crate::store::dir().join("lowglow.log");
    let _ = std::fs::create_dir_all(crate::store::dir());
    let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > 512 * 1024);
    let f = std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(p).ok();
    if log::set_logger(Box::leak(Box::new(File(Mutex::new(f))))).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    log::info!("Lowglow {} on {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS);
}

/// Takes the reason for the last refused key: 1 is lasting, 2 passes.
pub fn refusal() -> Option<u32> {
    KEY.swap(0, Ordering::Relaxed).checked_sub(1)
}

/// Whether the last key was refused for good.
pub fn barred() -> bool {
    KEY.load(Ordering::Relaxed) == 2
}

fn code(msg: &str) -> Option<u32> {
    let mut p = msg.strip_prefix("error audio key ")?.split(' ');
    let (a, b) = (u32::from_str_radix(p.next()?, 16).ok()?, u32::from_str_radix(p.next()?, 16).ok()?);
    Some(a << 8 | b)
}

impl log::Log for File {
    fn enabled(&self, m: &log::Metadata) -> bool {
        // The library's own info lines name the account.
        let own = m.target().starts_with("lowglow");
        own && m.level() <= log::Level::Info || m.target().starts_with("librespot") && m.level() <= log::Level::Warn
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let msg = r.args().to_string();
        if let Some(c) = code(&msg) {
            KEY.store(c + 1, Ordering::Relaxed);
        }
        if let Some(f) = self.0.lock().unwrap().as_mut() {
            let t = chrono::Local::now().format("%m-%d %H:%M:%S");
            let _ = writeln!(f, "{t} {} {msg}", r.level());
        }
    }
    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    #[test]
    fn refusals_are_read_from_the_library_log() {
        assert_eq!(super::code("error audio key 0 1"), Some(1));
        assert_eq!(super::code("error audio key 0 2"), Some(2));
        assert_eq!(super::code("Audio key response timeout"), None);
    }
}
