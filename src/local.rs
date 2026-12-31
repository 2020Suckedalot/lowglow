//! Music files on this computer. Tags are read per visible row, audio is streamed from disk.
use crate::engine::{Cmd, Cover, Line, Meta, Shared, parse_lrc, time_words};
use crate::mixer::RATE;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::{Accessor, ItemKey};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use symphonia::core::{audio::SampleBuffer, errors::Error, formats::{SeekMode, SeekTo}, io::MediaSourceStream, probe::Hint};
use tokio::sync::mpsc::UnboundedSender;

const EXT: [&str; 8] = ["mp3", "flac", "ogg", "wav", "m4a", "aac", "mp4", "oga"];

pub fn music_dir() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join("Music")).filter(|p| p.is_dir())
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn scan(roots: &[PathBuf]) -> Vec<String> {
    let mut out = vec![];
    let mut todo: Vec<(PathBuf, u8)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    while let Some((p, depth)) = todo.pop() {
        if out.len() >= 20_000 {
            break;
        }
        if p.is_dir() {
            if depth < 8 && let Ok(d) = std::fs::read_dir(&p) {
                // file_type() does not follow links, so a looping link cannot trap the scan.
                todo.extend(d.flatten().filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink())).map(|e| (e.path(), depth + 1)));
            }
        } else if EXT.contains(&ext(&p).as_str()) && let Some(s) = p.to_str() {
            out.push(format!("file:{s}"));
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn meta(path: &str) -> Meta {
    let p = Path::new(path);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut m = Meta { name: stem, thumb: format!("file:{path}"), ..Default::default() };
    if let Ok(f) = lofty::read_from_path(p) {
        m.ms = f.properties().duration().as_millis() as u32;
        if let Some(t) = f.primary_tag().or(f.first_tag()) {
            if let Some(n) = t.title().filter(|n| !n.trim().is_empty()) {
                m.name = n.into_owned();
            }
            m.artist = t.artist().unwrap_or_default().into_owned();
            m.album = t.album().unwrap_or_default().into_owned();
        }
    }
    m
}

fn picture(p: &Path, tag: Option<&lofty::tag::Tag>) -> Option<image::DynamicImage> {
    let pic = tag.and_then(|t| t.pictures().first()).map(|p| p.data().to_vec()).or_else(|| {
        ["cover.jpg", "folder.jpg", "cover.png", "folder.png"].iter().find_map(|n| std::fs::read(p.with_file_name(n)).ok())
    });
    image::load_from_memory(&pic?).ok()
}

pub fn thumb(path: &str) -> Option<Vec<u8>> {
    let file = lofty::read_from_path(path).ok();
    picture(Path::new(path), file.as_ref().and_then(|f| f.primary_tag().or(f.first_tag()))).map(crate::covers::tile)
}

pub fn extras(path: &str, ms: u32) -> (Option<(Cover, [[f32; 3]; 3])>, Vec<Line>) {
    let p = Path::new(path);
    let file = lofty::read_from_path(p).ok();
    let tag = file.as_ref().and_then(|f| f.primary_tag().or(f.first_tag()));
    let cover = picture(p, tag).map(|i| {
        let i = if i.width().max(i.height()) > 640 { i.thumbnail(640, 640) } else { i }.to_rgba8();
        let pal = crate::engine::palette(&i);
        (Cover { w: i.width(), h: i.height(), rgba: i.into_raw() }, pal)
    });
    let lrc = std::fs::read_to_string(p.with_extension("lrc")).ok();
    let lrc = lrc.or_else(|| tag.and_then(|t| t.get_string(&ItemKey::Lyrics)).map(String::from));
    (cover, time_words(parse_lrc(&lrc.unwrap_or_default()), ms))
}

pub fn decode(s: Arc<Shared>, tx: UnboundedSender<Cmd>, path: String, ms: u32, src: u64) {
    std::thread::spawn(move || {
        let ok = stream(&s, &path, ms, src).is_ok();
        let _ = tx.send(if ok { Cmd::Ended(src) } else { Cmd::Failed(src) });
    });
}

fn stream(s: &Shared, path: &str, ms: u32, src: u64) -> Result<(), Error> {
    let file = std::fs::File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(&ext(Path::new(path)));
    let mut fmt = symphonia::default::get_probe().format(&hint, mss, &Default::default(), &Default::default())?.format;
    let track = fmt.default_track().ok_or(Error::Unsupported("no audio track"))?;
    let id = track.id;
    let mut dec = symphonia::default::get_codecs().make(&track.codec_params, &Default::default())?;
    if ms > 0 {
        let to = SeekTo::Time { time: (ms as f64 / 1000.0).into(), track_id: Some(id) };
        let _ = fmt.seek(SeekMode::Accurate, to);
        dec.reset();
    }
    let mut rs: Option<(u32, Resample)> = None;
    let mut heard = false;
    loop {
        let pkt = match fmt.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return if heard { Ok(()) } else { Err(e) },
        };
        if pkt.track_id() != id {
            continue;
        }
        let buf = match dec.decode(&pkt) {
            Ok(b) => b,
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(e),
        };
        let (spec, n) = (*buf.spec(), buf.capacity() as u64);
        let mut sb = SampleBuffer::<f32>::new(n, spec);
        sb.copy_interleaved_ref(buf);
        let ch = spec.channels.count().max(1);
        let frames = sb.samples().chunks_exact(ch).map(|c| [c[0], c[if ch > 1 { 1 } else { 0 }]]);
        let mut out = Vec::with_capacity(n as usize * 2);
        let r = match &mut rs {
            Some((rate, r)) if *rate == spec.rate => r,
            r => &mut r.insert((spec.rate, Resample::new(spec.rate as f64 / RATE as f64))).1,
        };
        frames.for_each(|f| r.push(f, &mut out));
        heard = true;
        // Small pieces: a hi-res packet must not overfill the ring.
        for c in out.chunks(4096) {
            if !s.mixer.write(src, c.iter().copied()) {
                return Ok(());
            }
        }
    }
    if heard { Ok(()) } else { Err(Error::Unsupported("empty file")) }
}

/// Four-point cubic resampler.
struct Resample {
    step: f64,
    at: f64,
    h: [[f32; 2]; 4],
}

impl Resample {
    fn new(step: f64) -> Self {
        Resample { step, at: 0.0, h: [[0.0; 2]; 4] }
    }
    fn push(&mut self, f: [f32; 2], out: &mut Vec<[f32; 2]>) {
        if self.step == 1.0 {
            return out.push(f);
        }
        self.h = [self.h[1], self.h[2], self.h[3], f];
        while self.at < 1.0 {
            let t = self.at as f32;
            out.push([0, 1].map(|c| {
                let [a, b, d, e] = self.h.map(|v| v[c]);
                b + 0.5 * t * (d - a + t * (2.0 * a - 5.0 * b + 4.0 * d - e + t * (3.0 * (b - d) + e - a)))
            }));
            self.at += self.step;
        }
        self.at -= 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_keeps_length_and_pitch() {
        let mut r = Resample::new(48_000.0 / RATE as f64);
        let mut out = vec![];
        (0..48_000).for_each(|i| r.push([(i as f32 * std::f32::consts::TAU * 440.0 / 48_000.0).sin(); 2], &mut out));
        assert!((out.len() as i64 - RATE as i64).abs() < 3);
        let ups = out.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
        assert!((439..=441).contains(&ups), "{ups}");
    }
}
