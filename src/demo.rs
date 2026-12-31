//! An offline demo: three short synthesised tracks through the real mixer and visuals.
use crate::artists::{Artist, Release};
use crate::engine::{Cmd, Cover, Meta, Shared, State, Status, time_words};
use crate::mixer::RATE;
use crate::people::{Person, Profile};
use crate::store::Year;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

pub const PALETTE: [[f32; 3]; 3] = [[0.85, 0.28, 0.45], [0.35, 0.30, 0.85], [0.95, 0.60, 0.30]];
const LEN: u32 = 48_000;
const SONGS: [(&str, &str, &str, f32, f32, [[f32; 3]; 3]); 10] = [
    ("Paper Lanterns", "Lowglow Demo", "First Light", 112.0, 110.0, PALETTE),
    ("Harbour Signal", "Lowglow Demo", "Tidework", 116.0, 98.0, [[0.10, 0.65, 0.70], [0.12, 0.30, 0.75], [0.75, 0.90, 0.55]]),
    ("Slow Copper", "Lowglow Demo", "Foundry", 108.0, 82.4, [[0.85, 0.45, 0.18], [0.55, 0.15, 0.20], [0.95, 0.80, 0.45]]),
    ("Glass Tide", "Night Ferry", "Low Water", 104.0, 92.5, [[0.20, 0.45, 0.85], [0.08, 0.12, 0.40], [0.60, 0.90, 0.95]]),
    ("First Train", "The Quiet Hours", "Platform 9", 120.0, 103.8, [[0.90, 0.75, 0.30], [0.35, 0.25, 0.15], [0.95, 0.95, 0.85]]),
    ("Violet Hour", "Mira Sol", "Afterimage", 96.0, 87.3, [[0.60, 0.30, 0.90], [0.20, 0.08, 0.35], [0.95, 0.50, 0.80]]),
    ("Moss & Neon", "Paper Boats", "Greenhouse", 118.0, 116.5, [[0.25, 0.80, 0.45], [0.05, 0.25, 0.18], [0.90, 0.95, 0.40]]),
    ("Two Suns", "Mira Sol", "Afterimage", 110.0, 98.0, [[0.98, 0.42, 0.30], [0.60, 0.10, 0.35], [1.00, 0.78, 0.35]]),
    ("Snow on Vinyl", "Night Ferry", "Low Water", 100.0, 77.8, [[0.72, 0.80, 0.90], [0.30, 0.38, 0.50], [0.95, 0.97, 1.00]]),
    ("Late Checkout", "Paper Boats", "Greenhouse", 114.0, 110.0, [[0.90, 0.30, 0.55], [0.15, 0.10, 0.30], [0.40, 0.75, 0.95]]),
];
const WORDS: &str = "[00:02.00]Paper lanterns over the water\n[00:06.30]Every window holding a flame\n[00:10.60]I was counting all of the colours\n[00:14.90]You were spelling out my name\n[00:19.20]So let it glow\n[00:23.50]Let the whole night know\n[00:27.80]We were never waiting for the morning\n[00:32.10]Only learning how to go slow\n[00:36.40]Let it glow\n[00:40.70]Paper lanterns over the water";


fn index(uri: &str) -> usize {
    uri.rsplit(':').next().and_then(|s| s.parse().ok()).unwrap_or(0)
}

pub fn fill(s: &mut State) {
    s.status = Status::Ready;
    s.user = "demo0".into();
    s.me = Some(friend(0));
    s.owner = Some(friend(0));
    s.title = "Demo".into();
    let lists = ["Demo", "👀😋🔥", "Your Top Songs 2026", "late night ✨", "gym 💪🏽", "Road trip 🇧🇷", "Rainy Sunday", "Focus"];
    s.playlists = lists.iter().enumerate().map(|(i, n)| (format!("demo:list:{i}"), n.to_string())).collect();
    s.art = s.playlists.iter().map(|p| (p.0.clone(), p.0.clone())).collect();
    s.uri = "demo:list:0".into();
    s.likes = Some([0, 2, 5, 7].map(|i| crate::likes::key(&format!("demo:{i}"))).into());
    s.home.recent = [3, 5, 1, 7, 9, 2, 0].map(|i| format!("demo:{i}")).to_vec();
    s.home.picks = Arc::new([6, 8, 4, 0, 5, 2, 9, 3].map(|i| format!("demo:{i}")).to_vec());
    s.home.mixes = [7, 3, 6, 4, 1, 8].map(|i| format!("demo:{i}")).to_vec();
    s.list = Arc::new((0..SONGS.len()).map(|i| format!("demo:{i}")).collect());
    for (i, t) in SONGS.iter().enumerate() {
        let m = Meta { name: t.0.into(), artist: t.1.into(), artists: vec![(t.1.into(), format!("demo:artist:{}", t.1))], album: t.2.into(), ms: LEN, cover: String::new(), thumb: format!("demo:{i}") };
        s.meta.insert(format!("demo:{i}"), Arc::new(m));
    }
}

const FRIENDS: [&str; 6] = ["Sam Rivera", "Maya", "Jonas K.", "priya ✨", "Leo", "Night Owl"];

fn friend(i: usize) -> Person {
    Person { user: format!("demo{i}"), name: FRIENDS[i].into(), art: if i % 3 == 2 { String::new() } else { format!("demo:{}", i + 1) } }
}

pub fn open(s: &mut State, uri: String, title: String) {
    s.owner = uri.contains(":list:").then(|| friend(index(&uri) % FRIENDS.len()));
    (s.uri, s.title) = (uri, title);
}

pub fn profile(user: &str) -> Profile {
    let i = user.strip_prefix("demo").and_then(|n| n.parse().ok()).unwrap_or(0);
    let names = ["summer 26 ☀️", "study", "drive home", "Late nights", "throwbacks", "party 🎉", "chill", "new finds"];
    Profile {
        who: friend(i),
        followers: Some(48 + i as u64),
        following: Some(5),
        mine: i % 2 == 1,
        lists: names.iter().enumerate().take(8 - i % 3).map(|(k, n)| (format!("demo:list:{k}"), n.to_string(), format!("demo:list:{k}"))).collect(),
        follows: (0..FRIENDS.len()).filter(|k| *k != i).map(friend).collect(),
        fans: (0..FRIENDS.len()).rev().filter(|k| *k != i).take(3).map(friend).collect(),
        ..Default::default()
    }
}

pub fn artist(uri: &str) -> Artist {
    let name = uri.rsplit(':').next().unwrap_or("");
    let own: Vec<usize> = (0..SONGS.len()).filter(|i| SONGS[*i].1 == name).collect();
    let song = |i: &usize| format!("demo:{i}");
    let disc = |k: usize, n: &str| Release { uri: format!("demo:list:{k}"), name: n.into(), year: (2026 - k).to_string(), art: format!("demo:list:{k}") };
    let mut similar: Vec<&str> = SONGS.iter().map(|s| s.1).filter(|n| *n != name).collect();
    similar.dedup();
    Artist {
        who: Person { user: uri.into(), name: name.into(), art: own.first().map_or(String::new(), song) },
        top: own.iter().map(song).chain((0..SONGS.len()).filter(|i| !own.contains(i)).map(|i| song(&i))).take(10).collect(),
        mine: own.first().is_some_and(|i| i % 2 == 1),
        liked: own.iter().take(2).map(song).collect(),
        albums: ["First Light", "Tidework", "Foundry"].iter().enumerate().map(|(k, n)| disc(k + 1, n)).collect(),
        singles: ["Slow Copper", "Two Suns (Live)"].iter().enumerate().map(|(k, n)| disc(k + 4, n)).collect(),
        similar: similar.iter().take(4).map(|n| Person { user: format!("demo:artist:{n}"), name: n.to_string(), art: String::new() }).collect(),
        ..Default::default()
    }
}

pub fn now(s: &mut State, uri: &str) {
    let i = index(uri);
    s.now = s.meta.get(uri).map(|m| (uri.to_string(), m.clone()));
    s.lyrics = Arc::new(time_words(crate::engine::parse_lrc(WORDS), LEN));
    s.palette = SONGS[i].5;
    s.cover = Some(art(SONGS[i].5, i as f32));
}

/// A drawn stand-in for a cover, by picture name.
pub fn thumb(id: &str) -> Option<Vec<u8>> {
    let list = id.starts_with("demo:list");
    let i = if list { index(id) * 3 + 2 } else { index(id) } % SONGS.len();
    let c = art(SONGS[i].5, i as f32 + if list { 0.6 } else { 0.0 });
    Some(crate::covers::tile(image::RgbaImage::from_raw(c.w, c.h, c.rgba)?.into()))
}

/// Drawn cover art: soft discs over a gradient.
fn art(p: [[f32; 3]; 3], seed: f32) -> Cover {
    let n = 512;
    let mut rgba = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let (u, v) = (x as f32 / n as f32, y as f32 / n as f32);
            let mut c = [0, 1, 2].map(|i| p[1][i] * (1.0 - v) * 0.7 + p[0][i] * v * 0.8);
            for k in 0..5 {
                let a = seed * 1.7 + k as f32 * 1.31;
                let (cx, cy, r) = (0.5 + 0.3 * a.sin(), 0.5 + 0.3 * (a * 1.4).cos(), 0.10 + 0.05 * k as f32);
                let d = ((u - cx).powi(2) + (v - cy).powi(2)).sqrt();
                let m = ((r - d) * 90.0).clamp(0.0, 1.0) * (0.35 + 0.65 * (1.0 - d / r).max(0.0));
                let q = p[if k % 2 == 0 { 2 } else { 0 }];
                (0..3).for_each(|i| c[i] += (q[i] - c[i]) * m);
            }
            rgba.extend(c.map(|v| (v * 255.0) as u8));
            rgba.push(255);
        }
    }
    Cover { w: n as u32, h: n as u32, rgba }
}

pub fn decode(s: Arc<Shared>, tx: UnboundedSender<Cmd>, uri: &str, ms: u32, src: u64) {
    let (_, _, _, bpm, root, _) = SONGS[index(uri)];
    std::thread::spawn(move || {
        let (mut i, end) = ((ms as usize * RATE) / 1000, LEN as usize * RATE / 1000);
        let mut noise = 1u32;
        while i < end {
            let block: Vec<[f32; 2]> = (i..(i + 1024).min(end)).map(|n| synth(n, bpm, root, &mut noise)).collect();
            i += block.len();
            if !s.mixer.write(src, block.into_iter()) {
                return;
            }
        }
        let _ = tx.send(Cmd::Ended(src));
    });
}

/// Made-up numbers so the recap can be seen without an account.
pub fn year() -> Year {
    let a = ["Lowglow Demo", "Paper Boats", "Mira Sol", "Night Ferry", "The Quiet Hours"];
    let t = ["Paper Lanterns", "Harbour Signal", "Slow Copper", "Glass Tide", "First Train"];
    Year {
        year: 2026,
        minutes: 18_432,
        songs: 1_207,
        artists: 318,
        top_artists: a.iter().zip([2140, 1630, 1212, 904, 777]).map(|(n, m)| (n.to_string(), m)).collect(),
        top_songs: t.iter().zip(a).zip([96, 81, 74, 60, 52]).map(|((t, a), c)| (t.to_string(), a.into(), c)).collect(),
    }
}

fn synth(n: usize, bpm: f32, root: f32, noise: &mut u32) -> [f32; 2] {
    let tau = std::f32::consts::TAU;
    let t = n as f32 / RATE as f32;
    let beat = t * bpm / 60.0;
    let f = beat.fract() * 60.0 / bpm;
    let kick = (-f * 14.0).exp() * (tau * (48.0 * f + 5.0 * (1.0 - (-f * 40.0).exp()) / 2.5)).sin();
    *noise ^= *noise << 13;
    *noise ^= *noise >> 17;
    *noise ^= *noise << 5;
    let hiss = *noise as f32 / u32::MAX as f32 - 0.5;
    let h = (beat + 0.5).fract() * 60.0 / bpm;
    let hat = hiss * (-h * 60.0).exp();
    let bar = (beat / 4.0) as usize;
    let chord = [[0, 3, 7], [-4, 0, 3], [-9, -5, 0], [-2, 2, 5]][bar % 4];
    let duck = 1.0 - 0.6 * (-f * 8.0).exp();
    let (mut l, mut r) = (0.0, 0.0);
    for (k, st) in chord.iter().enumerate() {
        let hz = root * 2.0 * 2f32.powf(*st as f32 / 12.0);
        l += (tau * (hz * t).fract()).sin() + 0.3 * (tau * (hz * 2.003 * t).fract()).sin();
        r += (tau * (hz * 1.004 * t).fract()).sin() + 0.3 * (tau * (hz * 1.997 * t).fract()).sin();
        if (beat * 2.0) as usize % 3 == k {
            let e = (-(beat * 2.0).fract() * 4.0).exp();
            let p = (tau * (hz * 4.0 * t).fract()).sin() * e;
            l += p * 0.6;
            r += p * 0.4;
        }
    }
    let bass = (tau * (root * 0.5 * 2f32.powf(chord[0] as f32 / 12.0) * t).fract()).sin() * duck;
    [l, r].map(|v| (kick * 0.55 + hat * 0.12 + bass * 0.22 + v * 0.055 * duck).clamp(-1.0, 1.0))
}
