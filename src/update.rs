//! Keeps Lowglow current: looks for a newer release on GitHub and swaps the program file when the
//! user asks. Also puts the program in one fixed place with shortcuts to it.
use std::path::{Path, PathBuf};
use std::time::Duration;

const RELEASES: &str = "https://github.com/2020Suckedalot/lowglow/releases";
const MAX: u64 = 200 << 20;

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Update {
    #[default]
    None,
    Ready(Release),
    Getting(u8),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub version: String,
    sha256: String,
    size: u64,
}

fn numbers(v: &str) -> Option<[u32; 3]> {
    let mut p = v.split('.').map(|n| if n.bytes().all(|b| b.is_ascii_digit()) { n.parse().ok() } else { None });
    let v = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(v)
}

/// `latest.txt` holds one line: version, SHA-256 and size of Lowglow.exe.
fn newer(text: &str, mine: &str) -> Option<Release> {
    let mut w = text.split_whitespace();
    let (version, sha256, size) = (w.next()?, w.next()?, w.next()?.parse().ok()?);
    let sound = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()) && (1..=MAX).contains(&size);
    (sound && numbers(version)? > numbers(mine)?).then(|| Release { version: version.into(), sha256: sha256.to_lowercase(), size })
}

fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder().https_only(true).connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30)).build()
}

/// Whether there is something newer than this build. Only the Windows build updates itself.
pub async fn check() -> Option<Release> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return None;
    }
    let get = async { client()?.get(format!("{RELEASES}/latest/download/latest.txt")).send().await?.error_for_status()?.text().await };
    match get.await {
        Ok(t) => newer(&t, env!("CARGO_PKG_VERSION")),
        Err(e) => {
            log::info!("could not look for updates: {e}");
            None
        }
    }
}

/// Download a release and put it in the place of the running program. Returns what to start.
pub async fn fetch(r: &Release, say: impl Fn(u8)) -> Result<PathBuf, String> {
    let get = async {
        let mut a = client()?.get(format!("{RELEASES}/download/v{}/Lowglow.exe", r.version)).send().await?.error_for_status()?;
        let (mut buf, mut shown) = (Vec::with_capacity(r.size as usize), 0);
        while let Some(c) = a.chunk().await? {
            buf.extend_from_slice(&c);
            let p = (buf.len() as u64 * 100 / r.size).min(100) as u8;
            if p > shown {
                shown = p;
                say(p);
            }
            if buf.len() as u64 > r.size {
                break;
            }
        }
        Ok::<_, reqwest::Error>(buf)
    };
    let buf = get.await.map_err(|e| format!("Update failed: {e}"))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let r = r.clone();
    tokio::task::spawn_blocking(move || {
        if !intact(&buf, &r) {
            return Err("Update failed: the download was damaged".to_string());
        }
        swap(&exe, &buf).map_err(|e| format!("Update failed: {e}"))?;
        Ok(exe)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn intact(buf: &[u8], r: &Release) -> bool {
    use sha2::Digest;
    let sum: String = sha2::Sha256::digest(buf).iter().map(|b| format!("{b:02x}")).collect();
    buf.len() as u64 == r.size && sum == r.sha256
}

/// Windows does not let a running program be overwritten, but it does let it be renamed.
fn swap(exe: &Path, new: &[u8]) -> std::io::Result<()> {
    let (fresh, old) = (exe.with_extension("new"), exe.with_extension("old"));
    std::fs::write(&fresh, new)?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    std::fs::rename(&fresh, exe).inspect_err(|_| {
        let _ = std::fs::rename(&old, exe);
    })
}

/// Remove the previous version, once it has finished closing.
pub fn tidy() {
    let Ok(old) = std::env::current_exe().map(|e| e.with_extension("old")) else { return };
    if cfg!(windows) && old.is_file() {
        std::thread::spawn(move || {
            for _ in 0..10 {
                std::thread::sleep(Duration::from_secs(1));
                if std::fs::remove_file(&old).is_ok() {
                    return;
                }
            }
        });
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)).map(|d| PathBuf::from(d).join("Programs").join("Lowglow").join("Lowglow.exe"))
}

/// Whether this copy could still be moved to its fixed place.
pub fn loose() -> bool {
    static L: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *L.get_or_init(|| {
        let me = std::env::current_exe().and_then(|e| e.canonicalize());
        home().is_some_and(|h| h.canonicalize().ok() != me.ok())
    })
}

/// Copy this program to its fixed place, with shortcuts on the desktop and in the Start menu.
#[cfg(windows)]
pub fn settle() -> Result<PathBuf, String> {
    let to = home().ok_or("No place for programs")?;
    let bytes = std::env::current_exe().and_then(std::fs::read).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| e.to_string())?;
    if to.is_file() {
        swap(&to, &bytes).map_err(|e| e.to_string())?;
    } else {
        std::fs::write(&to, bytes).map_err(|e| e.to_string())?;
    }
    shortcuts(&to).map_err(|e| e.to_string())?;
    Ok(to)
}

#[cfg(not(windows))]
pub fn settle() -> Result<PathBuf, String> {
    Err("Only on Windows".into())
}

#[cfg(windows)]
fn shortcuts(exe: &Path) -> windows::core::Result<()> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile};
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, KF_FLAG_CREATE, SHGetKnownFolderPath, ShellLink};
    use windows::core::{HSTRING, Interface, w};
    // Runs on a worker thread of its own; being initialised already is fine.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe)))?;
        link.SetDescription(w!("Lowglow"))?;
        let file: IPersistFile = link.cast()?;
        for id in [FOLDERID_Desktop, FOLDERID_Programs] {
            let p = SHGetKnownFolderPath(&id, KF_FLAG_CREATE, None)?;
            let dir = p.to_hstring().to_os_string();
            CoTaskMemFree(Some(p.0 as _));
            file.Save(&HSTRING::from(PathBuf::from(dir).join("Lowglow.lnk").as_path()), true)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_and_well_formed_releases_count() {
        let sha = "a".repeat(64);
        let v = |v: &str, mine: &str| newer(&format!("{v} {sha} 9\n"), mine).map(|r| r.version);
        assert_eq!(v("0.10.0", "0.9.9").as_deref(), Some("0.10.0"));
        for (a, b) in [("0.4.0", "0.4.0"), ("0.3.9", "0.4.0"), ("1.0", "0.4.0"), ("../../x", "0.4.0"), ("+1.0.0", "0.4.0"), ("1.0.0.0", "0.4.0")] {
            assert_eq!(v(a, b), None, "{a}");
        }
        for t in ["", "<html>not found</html>", "9.0.0 abc 9", &format!("9.0.0 {sha} 0"), &format!("9.0.0 {sha} 999999999999")] {
            assert_eq!(newer(t, "0.4.0"), None, "{t}");
        }
    }

    #[test]
    fn swaps_the_program_and_refuses_damage() {
        let dir = std::env::temp_dir().join(format!("lowglow-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Lowglow.exe");
        std::fs::write(&exe, "one").unwrap();
        // Twice: the leftover of the first must not get in the way.
        for (new, old) in [("two", "one"), ("three", "two")] {
            swap(&exe, new.as_bytes()).unwrap();
            assert_eq!(std::fs::read_to_string(&exe).unwrap(), new);
            assert_eq!(std::fs::read_to_string(dir.join("Lowglow.old")).unwrap(), old);
        }
        std::fs::remove_dir_all(&dir).unwrap();
        let r = Release { version: "1.0.0".into(), sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(), size: 3 };
        assert!(intact(b"abc", &r) && !intact(b"abd", &r) && !intact(b"abcd", &r));
    }
}
