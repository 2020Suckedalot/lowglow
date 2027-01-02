//! Settings and the listening log, as plain files next to the login.
use crate::dsp::EQ;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn dir() -> PathBuf {
    let var = |k| std::env::var_os(k).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("lowglow")
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub volume: f32,
    pub crossfade: bool,
    pub eq: [f32; EQ],
    pub width: f32,
    pub room: f32,
    pub lang: usize,
    pub discord: bool,
    pub discord_id: String,
    pub folders: Vec<PathBuf>,
    /// Play through Spotify's own Soloist.
    pub solo: bool,
    /// Which visualizer the player bar shows.
    pub visual: usize,
    /// The cover stands large below the playlists.
    pub big: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 0.7,
            crossfade: true,
            eq: [0.0; EQ],
            width: 1.0,
            room: 0.0,
            lang: crate::i18n::detect(),
            discord: false,
            discord_id: String::new(),
            folders: vec![],
            solo: false,
            visual: 0,
            big: false,
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Self {
        let d = Settings::default();
        let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        let num = |k: &str, or: f32, lo: f32, hi: f32| v[k].as_f64().map_or(or, |x| (x as f32).clamp(lo, hi));
        let mut eq = d.eq;
        if let Some(a) = v["eq"].as_array() {
            eq.iter_mut().zip(a).for_each(|(e, x)| *e = (x.as_f64().unwrap_or(0.0) as f32).clamp(-12.0, 12.0));
        }
        Settings {
            volume: num("volume", d.volume, 0.0, 1.0),
            crossfade: v["crossfade"].as_bool().unwrap_or(true),
            eq,
            width: num("width", 1.0, 0.0, 2.0),
            room: num("room", 0.0, 0.0, 1.0),
            lang: v["lang"].as_u64().map_or(d.lang, |l| (l as usize).min(crate::i18n::LANGS.len() - 1)),
            discord: v["discord"].as_bool().unwrap_or(false),
            discord_id: v["discord_id"].as_str().unwrap_or("").into(),
            folders: v["folders"].as_array().map_or(vec![], |a| a.iter().filter_map(|f| f.as_str().map(PathBuf::from)).collect()),
            solo: v["solo"].as_bool().unwrap_or(false),
            big: v["big"].as_bool().unwrap_or(false),
            visual: v["visual"].as_u64().map_or(0, |n| (n as usize).min(crate::ui::VISUALS.len() - 1)),
        }
    }
    pub fn text(&self) -> String {
        serde_json::json!({
            "volume": self.volume, "crossfade": self.crossfade, "eq": self.eq, "width": self.width,
            "room": self.room, "lang": self.lang, "discord": self.discord, "discord_id": self.discord_id,
            "solo": self.solo, "visual": self.visual, "big": self.big,
            "folders": self.folders.iter().filter_map(|f| f.to_str()).collect::<Vec<_>>(),
        })
        .to_string()
    }
    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(dir().join("settings.json")).unwrap_or_default())
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(dir());
        let _ = std::fs::write(dir().join("settings.json"), self.text());
    }
}

/// What has been heard of the current song so far.
#[derive(Default)]
pub struct Listen {
    pub uri: String,
    pub name: String,
    pub artist: String,
    pub dur: u32,
    pub ms: u32,
}

impl Listen {
    /// Log it if it was more than a skip.
    pub fn flush(&mut self) {
        let l = std::mem::take(self);
        if l.ms < 30_000 && (l.dur == 0 || l.ms < l.dur / 2) || l.name.is_empty() {
            return;
        }
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let row = format!("{}\t{}\t{}\t{}\t{}\t{}\n", now(), l.ms, l.dur, clean(&l.artist), clean(&l.name), clean(&l.uri));
        let _ = std::fs::create_dir_all(dir());
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir().join("history.tsv")) {
            let _ = f.write_all(row.as_bytes());
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn year_of(secs: u64) -> i64 {
    // Civil-from-days, shifted so years start in March.
    let z = (secs / 86_400) as i64 + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    yoe + z.div_euclid(146_097) * 400 + if doy >= 306 { 1 } else { 0 }
}

#[derive(Default, Debug)]
pub struct Year {
    pub year: i64,
    pub minutes: u64,
    pub songs: usize,
    pub artists: usize,
    /// (artist, minutes)
    pub top_artists: Vec<(String, u64)>,
    /// (song, artist, plays)
    pub top_songs: Vec<(String, String, u64)>,
}

pub fn year(rows: impl Iterator<Item = String>, year: i64) -> Year {
    let mut artists: HashMap<String, u64> = HashMap::new();
    let mut songs: HashMap<(String, String), u64> = HashMap::new();
    let mut total = 0;
    for r in rows {
        let f: Vec<&str> = r.split('\t').collect();
        // Rows from before 0.3 end with the name; newer ones add the address.
        let [t, ms, dur, artist, name, ..] = f[..] else { continue };
        let (Ok(t), Ok(ms), Ok(dur)) = (t.parse::<u64>(), ms.parse::<u64>(), dur.parse::<u64>()) else { continue };
        if year_of(t) != year {
            continue;
        }
        total += ms;
        artist.split(", ").filter(|a| !a.is_empty()).for_each(|a| *artists.entry(a.into()).or_default() += ms);
        *songs.entry((name.into(), artist.into())).or_default() += ((ms + dur / 2) / dur.max(1)).clamp(1, 500);
    }
    let (na, ns) = (artists.len(), songs.len());
    let mut a: Vec<_> = artists.into_iter().map(|(n, ms)| (n, ms / 60_000)).collect();
    a.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    a.truncate(5);
    let mut s: Vec<_> = songs.into_iter().map(|((n, a), c)| (n, a, c)).collect();
    s.sort_by(|x, y| y.2.cmp(&x.2).then_with(|| x.0.cmp(&y.0)));
    s.truncate(5);
    Year { year, minutes: total / 60_000, songs: ns, artists: na, top_artists: a, top_songs: s }
}

/// The latest different songs, newest first.
pub fn recent(n: usize) -> Vec<String> {
    let text = std::fs::read_to_string(dir().join("history.tsv")).unwrap_or_default();
    let mut out: Vec<String> = vec![];
    for u in text.lines().rev().take(1000).filter_map(|l| l.split('\t').nth(5)) {
        if out.len() < n && !out.iter().any(|o| o == u) {
            out.push(u.into());
        }
    }
    out
}

pub fn this_year() -> Year {
    let f = std::fs::File::open(dir().join("history.tsv"));
    let rows = f.into_iter().flat_map(|f| std::io::BufReader::new(f).lines().map_while(Result::ok));
    year(rows, year_of(now()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn years_from_seconds() {
        assert_eq!(year_of(0), 1970);
        assert_eq!((year_of(1_798_761_599), year_of(1_798_761_600)), (2026, 2027));
        assert_eq!((year_of(951_782_400), year_of(1_709_164_800)), (2000, 2024));
    }

    #[test]
    fn recap_ranks_and_ignores_junk() {
        let rows = ["1780000000\t200000\t200000\tA, B\tOne", "1780000100\t400000\t200000\tA\tTwo\tspotify:track:x", "junk", "1000\t90000\t90000\tOld\tOld"];
        let y = year(rows.iter().map(|s| s.to_string()), 2026);
        assert_eq!((y.minutes, y.songs, y.artists), (10, 2, 2));
        assert_eq!(y.top_artists[0], ("A".into(), 10));
        assert_eq!((y.top_songs[0].0.as_str(), y.top_songs[0].2), ("Two", 2));
    }

    #[test]
    fn settings_survive_a_round_trip_and_garbage() {
        let s = Settings { volume: 0.25, eq: [3.0; EQ], discord_id: "12".into(), folders: vec!["/a b".into()], lang: 2, big: true, ..Default::default() };
        assert_eq!(Settings::parse(&s.text()), s);
        assert_eq!(Settings::parse("{nope"), Settings::default());
    }
}
