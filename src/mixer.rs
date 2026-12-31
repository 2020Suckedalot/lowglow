//! A single small PCM ring between the decoder and the sound card.
//!
//! The decoder always runs a few seconds ahead of playback, so when a track ends the ring still
//! holds its tail. The next track's head is overlaid on that tail, beat-aligned when both have a
//! clear pulse. The reader side also knows exactly which frame is audible, which gives
//! sample-accurate lyric timing and visuals.
use crate::dsp::{Dsp, EQ};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

pub const RATE: usize = 44_100;
const CAP: usize = RATE * 8;
const OVERLAP: usize = RATE * 6;
const GLIDE: usize = RATE * 3;
const HOP: usize = 512;
pub const TAP: usize = 2048;

pub type Frame = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub at: u64,
    pub ms: u32,
    pub item: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Join {
    None,
    Fade,
}

struct Inner {
    ring: VecDeque<Frame>,
    head: Vec<Frame>,
    join: Join,
    next_item: usize,
    read: u64,
    segs: VecDeque<Segment>,
    paused: bool,
    volume: f32,
    gain: f32,
    // Rate glide after a tempo-matched join.
    rate: f64,
    glide_from: f64,
    glide_pos: usize,
    frac: f64,
    last: Frame,
    in_frames: u64,
    epoch: u64,
    /// Which decoder may write; anything else is left over from an earlier song.
    src: u64,
    dsp: Dsp,
    fade: f32,
    tap: Vec<f32>,
    tap_at: usize,
    /// Set while another program makes the sound and this only keeps time.
    ext: Option<(usize, u32, Instant, bool)>,
    fed: Option<Instant>,
    /// How often the sound card has asked for sound: it does so even in silence.
    calls: u64,
}

pub struct Mixer {
    inner: Mutex<Inner>,
    space: Condvar,
}

impl Mixer {
    pub fn new() -> Self {
        Mixer {
            inner: Mutex::new(Inner {
                ring: VecDeque::with_capacity(CAP + RATE / 2),
                head: Vec::new(),
                join: Join::None,
                next_item: 0,
                read: 0,
                segs: VecDeque::new(),
                paused: false,
                volume: 0.7,
                gain: 0.0,
                rate: 1.0,
                glide_from: 1.0,
                glide_pos: GLIDE,
                frac: 0.0,
                last: [0.0; 2],
                in_frames: 0,
                epoch: 0,
                src: 0,
                dsp: Dsp::new(),
                fade: 1.0,
                tap: vec![0.0; TAP],
                tap_at: 0,
                ext: None,
                fed: None,
                calls: 0,
            }),
            space: Condvar::new(),
        }
    }

    /// Drop everything buffered: used for skips and seeks, which must be instant.
    pub fn cut(&self, item: usize, ms: u32, src: u64) {
        let mut g = self.inner.lock().unwrap();
        g.ring.clear();
        g.head = Vec::new();
        g.join = Join::None;
        g.ext = None;
        g.reset_rate();
        g.epoch += 1;
        g.src = src;
        let at = g.read;
        g.segs.clear();
        g.segs.push_back(Segment { at, ms, item });
        self.space.notify_all();
    }

    /// The decoder finished a track; what it writes next belongs to `item`.
    pub fn boundary(&self, item: usize, crossfade: bool, src: u64) {
        let mut g = self.inner.lock().unwrap();
        g.src = src;
        g.settle();
        g.reset_rate();
        if crossfade {
            g.join = Join::Fade;
            g.next_item = item;
        } else {
            let at = g.written();
            g.segs.push_back(Segment { at, ms: 0, item });
        }
    }

    pub fn pause(&self, p: bool) {
        self.inner.lock().unwrap().paused = p;
    }

    pub fn set_volume(&self, v: f32) {
        self.inner.lock().unwrap().volume = v.clamp(0.0, 1.0);
    }

    pub fn set_eq(&self, gains: [f32; EQ]) {
        self.inner.lock().unwrap().dsp.set_eq(gains);
    }

    pub fn set_fx(&self, width: f32, room: f32) {
        self.inner.lock().unwrap().dsp.set_fx(width, room);
    }

    /// Sleep-timer fade, 0..1.
    pub fn set_fade(&self, f: f32) {
        self.inner.lock().unwrap().fade = f.clamp(0.0, 1.0);
    }

    /// (queue item, position in ms) of the frame being heard now.
    pub fn position(&self) -> Option<(usize, u32)> {
        let g = self.inner.lock().unwrap();
        if let Some((item, ms, at, moving)) = g.ext {
            return Some((item, ms + if moving { at.elapsed().as_millis() as u32 } else { 0 }));
        }
        let s = g.segs.iter().rev().find(|s| s.at <= g.read)?;
        Some((s.item, s.ms + ((g.read - s.at) * 1000 / RATE as u64) as u32))
    }

    /// Rename the current item after the play order changed around it.
    pub fn relabel(&self, item: usize) {
        let mut g = self.inner.lock().unwrap();
        g.segs.iter_mut().for_each(|s| s.item = item);
        if let Some(e) = &mut g.ext {
            e.0 = item;
        }
    }

    /// Keep time for a song that another program is playing.
    pub fn external(&self, item: usize, ms: u32, moving: bool) {
        self.inner.lock().unwrap().ext = Some((item, ms, Instant::now(), moving));
    }

    /// Sound heard from that program, for the visuals only.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn feed(&self, mono: impl Iterator<Item = f32>) {
        let mut g = self.inner.lock().unwrap();
        if g.ext.is_none() {
            return;
        }
        let mut loud = false;
        for v in mono {
            loud |= v.abs() > 1e-4;
            let at = g.tap_at;
            g.tap[at] = v;
            g.tap_at = (at + 1) % TAP;
        }
        if loud {
            g.fed = Some(Instant::now());
        }
    }

    /// True when a song is moving but its sound cannot be followed.
    pub fn deaf(&self) -> bool {
        let g = self.inner.lock().unwrap();
        g.ext.is_some_and(|e| e.3) && g.fed.is_none_or(|t| t.elapsed().as_millis() > 1500)
    }

    pub fn drained(&self) -> bool {
        let g = self.inner.lock().unwrap();
        g.ring.is_empty() && g.head.is_empty()
    }

    pub fn calls(&self) -> u64 {
        self.inner.lock().unwrap().calls
    }

    /// Nothing left to hear. A song still waiting to be blended in is let through first.
    pub fn dry(&self) -> bool {
        let mut g = self.inner.lock().unwrap();
        if g.ring.is_empty() && !g.head.is_empty() {
            g.settle();
        }
        g.ring.is_empty()
    }

    /// How far into `item` the decoder has got, in ms.
    pub fn decoded(&self, item: usize) -> Option<u32> {
        let g = self.inner.lock().unwrap();
        let s = g.segs.back().filter(|s| s.item == item && g.join == Join::None)?;
        Some(s.ms + ((g.written().saturating_sub(s.at)) * 1000 / RATE as u64) as u32)
    }

    /// Flush a head that is shorter than the overlap window (very short track or end of queue).
    pub fn finish(&self) {
        self.inner.lock().unwrap().settle();
    }

    /// Copy the most recently audible mono samples, oldest first.
    pub fn tap(&self, out: &mut [f32; TAP]) {
        let g = self.inner.lock().unwrap();
        let k = TAP - g.tap_at;
        out[..k].copy_from_slice(&g.tap[g.tap_at..]);
        out[k..].copy_from_slice(&g.tap[..g.tap_at]);
    }

    /// Called by the decoder. Blocks while the ring is full, which is what paces decoding.
    /// False means this source has been replaced and should stop.
    pub fn write(&self, src: u64, frames: impl Iterator<Item = Frame>) -> bool {
        let mut g = self.inner.lock().unwrap();
        if g.src != src {
            return false;
        }
        let epoch = g.epoch;
        while g.ring.len() >= CAP {
            g = self.space.wait(g).unwrap();
            if g.epoch != epoch {
                return g.src == src; // audio decoded before a skip or seek
            }
        }
        if g.join == Join::Fade {
            g.head.extend(frames);
            // Join when enough is known, or before the tail would run out.
            if g.head.len() >= OVERLAP || g.ring.len() < RATE {
                g.settle();
            }
        } else {
            for f in frames {
                g.push(f);
            }
        }
        true
    }

    /// Called by the sound card.
    pub fn read(&self, out: &mut [Frame]) {
        let mut g = self.inner.lock().unwrap();
        let g = &mut *g;
        g.calls += 1;
        if g.ext.is_some() {
            out.fill([0.0; 2]);
            return;
        }
        for o in out.iter_mut() {
            // ~10 ms gain smoothing so pause and volume never click.
            let target = if g.paused { 0.0 } else { g.volume * g.volume * g.fade };
            g.gain += (target - g.gain) * 0.003;
            let silent = g.paused && g.gain < 1e-4;
            let f = if silent { None } else { g.ring.pop_front() };
            match f {
                Some(f) => {
                    g.read += 1;
                    let f = g.dsp.run(f);
                    *o = [f[0] * g.gain, f[1] * g.gain];
                    g.tap[g.tap_at] = (f[0] + f[1]) * 0.5;
                }
                None => {
                    *o = [0.0; 2];
                    g.tap[g.tap_at] = 0.0;
                }
            }
            g.tap_at = (g.tap_at + 1) % TAP;
        }
        while g.segs.len() > 1 && g.segs[1].at <= g.read {
            g.segs.pop_front();
        }
        self.space.notify_all();
    }
}

impl Inner {
    fn written(&self) -> u64 {
        self.read + self.ring.len() as u64
    }

    fn reset_rate(&mut self) {
        self.rate = 1.0;
        self.glide_from = 1.0;
        self.glide_pos = GLIDE;
        self.frac = 0.0;
        self.in_frames = 0;
    }

    /// Append a frame, gliding playback rate back to normal after a tempo-matched join.
    fn push(&mut self, f: Frame) {
        if self.glide_pos >= GLIDE {
            self.ring.push_back(f);
            return;
        }
        self.in_frames += 1;
        while self.frac < 1.0 {
            let t = self.frac as f32;
            let l = self.last;
            self.ring.push_back([l[0] + (f[0] - l[0]) * t, l[1] + (f[1] - l[1]) * t]);
            self.frac += self.rate;
            self.glide_pos += 1;
            let k = (self.glide_pos as f64 / GLIDE as f64).min(1.0);
            self.rate = self.glide_from + (1.0 - self.glide_from) * k;
        }
        self.frac -= 1.0;
        self.last = f;
        if self.glide_pos >= GLIDE {
            // Re-anchor so lyrics stay exact after the glide.
            let ms = (self.in_frames * 1000 / RATE as u64) as u32;
            let (at, item) = (self.written(), self.next_item);
            self.segs.push_back(Segment { at, ms, item });
        }
    }

    /// Overlay the collected head on the remaining tail.
    fn settle(&mut self) {
        if self.join == Join::None {
            return;
        }
        self.join = Join::None;
        let head = std::mem::take(&mut self.head);
        while self.ring.len() > RATE / 2 && self.ring.back().is_some_and(|f| f[0].abs().max(f[1].abs()) < 0.004) {
            self.ring.pop_back();
        }
        let tail: Vec<Frame> = self.ring.iter().copied().collect();
        let (mut rate, mut start) = (1.0, tail.len().saturating_sub(OVERLAP.min(head.len())));
        if let (Some(a), Some(b)) = (pulse(&tail), pulse(&head)) {
            let mut r = b.period / a.period;
            if r > 1.5 { r /= 2.0 } else if r < 0.67 { r *= 2.0 }
            if (r - 1.0).abs() <= 0.06 {
                rate = r;
                // First tail beat at or after `start` that lines the head's first beat up.
                let lead = b.phase / rate;
                let k = ((start as f64 + lead - a.phase) / a.period).ceil();
                start = (a.phase + k * a.period - lead).round() as usize;
            }
        }
        start = start.min(tail.len());
        let n = tail.len() - start;
        let at = self.read + start as u64;
        self.segs.push_back(Segment { at, ms: 0, item: self.next_item });

        self.rate = rate;
        self.glide_from = rate;
        let mut src = 0.0f64;
        for i in 0..n {
            let j = src as usize;
            if j + 1 >= head.len() {
                self.ring.truncate(start + i);
                break;
            }
            let t = (src - j as f64) as f32;
            let k = i as f32 / n as f32 * std::f32::consts::FRAC_PI_2;
            let (out, inn) = (k.cos(), k.sin());
            for c in 0..2 {
                let h = head[j][c] + (head[j + 1][c] - head[j][c]) * t;
                self.ring[start + i][c] = tail[start + i][c] * out + h * inn;
            }
            src += rate;
        }
        let done = (src as usize).min(head.len());
        self.in_frames = done as u64;
        if rate != 1.0 {
            self.glide_pos = 0;
            self.frac = src.fract();
            self.last = head.get(done).copied().unwrap_or_default();
            self.in_frames += 1;
            for f in head.into_iter().skip(done + 1) {
                self.push(f);
            }
        } else {
            self.glide_pos = GLIDE;
            self.ring.extend(head.into_iter().skip(done));
        }
    }
}

#[derive(Debug)]
struct Pulse {
    period: f64,
    phase: f64,
}

/// Tempo and beat phase in frames, or None when there is no steady pulse.
fn pulse(x: &[Frame]) -> Option<Pulse> {
    if x.len() < RATE * 3 {
        return None;
    }
    let mut prev = 0.0;
    let mut env: Vec<f32> = x
        .chunks_exact(HOP)
        .map(|c| {
            let e = (c.iter().map(|f| (f[0] + f[1]).powi(2)).sum::<f32>() / HOP as f32 + 1e-6).ln();
            let d = if prev == 0.0 { 0.0 } else { (e - prev).max(0.0) };
            prev = e;
            d
        })
        .collect();
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    env.iter_mut().for_each(|e| *e -= mean);
    let ac = |lag: usize| -> f32 {
        env[lag..].iter().zip(&env).map(|(a, b)| a * b).sum::<f32>() / (env.len() - lag) as f32
    };
    let zero = ac(0);
    if zero < 1e-5 {
        return None;
    }
    let hz = RATE as f64 / HOP as f64;
    let (lo, hi) = ((hz * 60.0 / 180.0) as usize, (hz * 60.0 / 70.0) as usize);
    let mut best = (lo..=hi).max_by(|&a, &b| ac(a).total_cmp(&ac(b)))?;
    // A steady beat also correlates at twice its period; keep the faster reading when it is as clear.
    if let Some(h) = (best / 2..=best.div_ceil(2)).filter(|h| *h >= lo).max_by(|&a, &b| ac(a).total_cmp(&ac(b)))
        && ac(h) > ac(best) * 0.6
    {
        best = h;
    }
    if ac(best) < zero * 0.3 {
        return None;
    }
    // Refine on whole multiples of the lag: error shrinks with the multiple.
    let mut period = best as f64;
    for m in 2..=6 {
        let c = (period * m as f64).round() as usize;
        if c + 3 >= env.len() * 2 / 3 {
            break;
        }
        let p = (c - 2..=c + 2).max_by(|&a, &b| ac(a).total_cmp(&ac(b)))?;
        let (l, y, r) = (ac(p - 1), ac(p), ac(p + 1));
        let den = l - 2.0 * y + r;
        let off = if den.abs() > 1e-9 { (0.5 * (l - r) / den).clamp(-0.5, 0.5) } else { 0.0 };
        period = (p as f64 + off as f64) / m as f64;
    }
    let steps = (period * 4.0) as usize;
    let score = |s: usize| -> f32 {
        let (mut t, mut sum) = (s as f64 / 4.0, 0.0);
        while (t as usize) + 1 < env.len() {
            let i = t as usize;
            sum += env[i] + (env[i + 1] - env[i]) * (t - i as f64) as f32;
            t += period;
        }
        sum
    };
    let s = (0..steps).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    Some(Pulse { period: period * HOP as f64, phase: s as f64 / 4.0 * HOP as f64 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clicks(bpm: f64, offset: f64, secs: f64) -> Vec<Frame> {
        let p = 60.0 / bpm;
        (0..(secs * RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / RATE as f64 - offset;
                let u = t.rem_euclid(p);
                let v = (0.8 * (-u * 40.0).exp() * (u * 2.0 * 3.14159 * 90.0).cos()) as f32;
                [v, v]
            })
            .collect()
    }

    fn drain(m: &Mixer, n: usize) -> Vec<Frame> {
        let mut v = vec![[0.0; 2]; n];
        m.read(&mut v);
        v
    }

    #[test]
    fn finds_tempo() {
        for bpm in [82.0, 100.0, 124.0, 128.0, 150.0] {
            let p = pulse(&clicks(bpm, 0.2, 6.0)).unwrap();
            let got = 60.0 * RATE as f64 / p.period;
            assert!((got - bpm).abs() < 1.0, "{bpm} -> {got}");
        }
    }

    #[test]
    fn noise_and_silence_have_no_tempo() {
        assert!(pulse(&vec![[0.0; 2]; RATE * 6]).is_none());
        let mut s = 1u32;
        let n: Vec<Frame> = (0..RATE * 6)
            .map(|_| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; let v = s as f32 / u32::MAX as f32 - 0.5; [v, v] })
            .collect();
        assert!(pulse(&n).is_none());
    }

    #[test]
    fn crossfade_aligns_beats_and_position() {
        let m = Mixer::new();
        m.cut(0, 0, 0);
        m.write(0, clicks(124.0, 0.1, 7.9).into_iter());
        m.boundary(1, true, 0);
        for c in clicks(128.0, 0.31, 14.0).chunks(1024) {
            while m.inner.lock().unwrap().ring.len() >= CAP { drain(&m, 4096); }
            m.write(0, c.iter().copied());
        }
        let g = m.inner.lock().unwrap();
        let first = g.segs.iter().find(|s| s.item == 1 && s.ms == 0).copied().unwrap();
        let last = *g.segs.back().unwrap();
        // Head beat (0.31 s, resampled) must fall on the 124 BPM tail grid.
        let r = 128.0 / 124.0;
        let beat = first.at as f64 / RATE as f64 + 0.31 * r;
        let p = 60.0 / 124.0;
        let err = (beat - 0.1 + p / 2.0).rem_euclid(p) - p / 2.0;
        assert!(err.abs() < 0.025, "beats {:.1} ms apart", err * 1000.0);
        assert!(last.item == 1 && last.ms > 7000, "{last:?}");
    }

    #[test]
    fn gapless_is_sample_exact() {
        let m = Mixer::new();
        m.cut(0, 0, 0);
        m.set_volume(1.0);
        m.write(0, (0..1000).map(|_| [0.5; 2]));
        m.boundary(1, false, 0);
        m.write(0, (0..1000).map(|_| [0.25; 2]));
        assert_eq!(m.inner.lock().unwrap().ring.len(), 2000);
        drain(&m, 1000);
        assert_eq!(m.position(), Some((1, 0)));
    }

    #[test]
    fn cut_unblocks_writer_and_drops_stale_audio() {
        let m = std::sync::Arc::new(Mixer::new());
        m.cut(0, 0, 0);
        m.write(0, (0..CAP).map(|_| [0.1; 2]));
        let w = m.clone();
        let t = std::thread::spawn(move || w.write(0, (0..500).map(|_| [0.9; 2])));
        std::thread::sleep(Duration::from_millis(50));
        m.cut(3, 42_000, 0);
        t.join().unwrap();
        assert!(m.drained());
        assert_eq!(m.position(), Some((3, 42_000)));
    }

    #[test]
    fn stale_source_is_refused() {
        let m = Mixer::new();
        m.cut(0, 0, 7);
        assert!(!m.write(6, (0..100).map(|_| [0.5; 2])));
        assert!(m.drained() && m.write(7, (0..100).map(|_| [0.5; 2])) && !m.drained());
    }

    #[test]
    fn pause_holds_position() {
        let m = Mixer::new();
        m.cut(0, 0, 0);
        m.write(0, (0..RATE * 4).map(|_| [0.1; 2]));
        drain(&m, RATE);
        m.pause(true);
        drain(&m, RATE);
        let a = m.position();
        drain(&m, RATE);
        assert_eq!(a, m.position());
    }

    #[test]
    fn keeps_time_for_another_player() {
        let m = Mixer::new();
        m.external(3, 1000, true);
        std::thread::sleep(Duration::from_millis(30));
        let (item, ms) = m.position().unwrap();
        assert!(item == 3 && (1025..1500).contains(&ms));
        assert!(m.deaf());
        m.feed([0.5f32; 64].into_iter());
        assert!(!m.deaf());
        m.external(3, 2000, false);
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(m.position(), Some((3, 2000)));
        m.cut(0, 0, 0);
        assert_eq!(m.position(), Some((0, 0)));
    }
}
