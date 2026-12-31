//! Ten-band equalizer, stereo width and a small room reverb, applied at the sound card side so
//! changes are heard at once. Costs nothing while everything is neutral.
use crate::mixer::{Frame, RATE};

pub const EQ: usize = 10;
pub const HZ: [f32; EQ] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
pub const PRESETS: [(&str, [f32; EQ]); 6] = [
    ("Flat", [0.0; EQ]),
    ("Bass", [6.0, 6.0, 4.5, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Vocals", [-3.0, -3.0, -2.0, 0.0, 2.0, 4.0, 4.5, 3.0, 0.5, 0.0]),
    ("Treble", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 4.0, 5.5, 6.0]),
    ("Loudness", [5.0, 4.0, 1.5, 0.0, -1.5, -1.0, 0.0, 2.0, 4.0, 4.5]),
    ("Night", [-6.0, -5.0, -3.0, 0.0, 1.0, 1.5, 1.0, 0.0, -2.0, -4.0]),
];

struct Line {
    buf: Vec<f32>,
    at: usize,
    low: f32,
}

impl Line {
    fn new(n: usize) -> Self {
        Line { buf: vec![0.0; n], at: 0, low: 0.0 }
    }
    fn comb(&mut self, x: f32) -> f32 {
        let y = self.buf[self.at];
        self.low += (y - self.low) * 0.6;
        self.buf[self.at] = x + self.low * 0.80 + 1e-20;
        self.at = (self.at + 1) % self.buf.len();
        y
    }
    fn pass(&mut self, x: f32) -> f32 {
        let y = self.buf[self.at];
        self.buf[self.at] = x + y * 0.5;
        self.at = (self.at + 1) % self.buf.len();
        y - x * 0.5
    }
}

pub struct Dsp {
    gains: [f32; EQ],
    coef: [[f32; 5]; EQ],
    z: [[[f32; 2]; 2]; EQ],
    pre: f32,
    width: f32,
    room: f32,
    lines: Vec<Line>,
}

impl Dsp {
    pub fn new() -> Self {
        Dsp { gains: [0.0; EQ], coef: [[0.0; 5]; EQ], z: Default::default(), pre: 1.0, width: 1.0, room: 0.0, lines: vec![] }
    }

    pub fn set_eq(&mut self, gains: [f32; EQ]) {
        self.gains = gains.map(|g| g.clamp(-12.0, 12.0));
        for (c, (g, hz)) in self.coef.iter_mut().zip(self.gains.iter().zip(HZ)) {
            let a = 10f32.powf(g / 40.0);
            let (s, cos) = (std::f32::consts::TAU * hz / RATE as f32).sin_cos();
            let al = s / 2.2;
            let a0 = 1.0 + al / a;
            *c = [(1.0 + al * a) / a0, -2.0 * cos / a0, (1.0 - al * a) / a0, -2.0 * cos / a0, (1.0 - al / a) / a0];
        }
        // Make most of the headroom a boost needs; the soft clip takes care of the rest.
        let top = self.gains.iter().fold(0.0f32, |m, g| m.max(*g));
        self.pre = 10f32.powf(-top * 0.6 / 20.0);
    }

    /// `width` 0..2 (1 is untouched), `room` 0..1.
    pub fn set_fx(&mut self, width: f32, room: f32) {
        self.width = width.clamp(0.0, 2.0);
        self.room = room.clamp(0.0, 1.0);
        if self.room == 0.0 {
            self.lines = vec![];
        } else if self.lines.is_empty() {
            self.lines = [1116, 1188, 1277, 1356, 556, 225, 1139, 1211, 1300, 1379, 579, 248].map(Line::new).into();
        }
    }

    pub fn run(&mut self, mut f: Frame) -> Frame {
        let eq = self.gains != [0.0; EQ];
        if !eq && self.width == 1.0 && self.lines.is_empty() {
            return f;
        }
        if eq {
            for (b, c) in self.coef.iter().enumerate() {
                if self.gains[b] == 0.0 {
                    continue;
                }
                for (v, z) in f.iter_mut().zip(&mut self.z[b]) {
                    let y = c[0] * *v + z[0];
                    z[0] = c[1] * *v - c[3] * y + z[1];
                    z[1] = c[2] * *v - c[4] * y + 1e-20;
                    *v = y;
                }
            }
            f = f.map(|v| v * self.pre);
        }
        let (m, s) = ((f[0] + f[1]) * 0.5, (f[0] - f[1]) * 0.5 * self.width);
        f = [m + s, m - s];
        if !self.lines.is_empty() {
            for (side, l) in self.lines.chunks_exact_mut(6).enumerate() {
                let (comb, pass) = l.split_at_mut(4);
                let wet = comb.iter_mut().map(|c| c.comb(m * 0.25)).sum::<f32>();
                f[side] += pass.iter_mut().fold(wet, |x, p| p.pass(x)) * self.room * 0.7;
            }
        }
        f.map(|v| if v.abs() > 0.85 { v.signum() * (0.85 + 0.15 * ((v.abs() - 0.85) / 0.15).tanh()) } else { v })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(d: &mut Dsp, hz: f32) -> f32 {
        let x = |i: usize| 0.1 * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin();
        (0..RATE).map(|i| d.run([x(i); 2])[0]).skip(RATE / 2).fold(0.0, |m: f32, v| m.max(v.abs())) / 0.1
    }

    #[test]
    fn eq_boosts_only_its_band() {
        let mut d = Dsp::new();
        assert_eq!(d.run([0.3, -0.2]), [0.3, -0.2]);
        let mut g = [0.0; EQ];
        g[5] = 12.0;
        d.set_eq(g);
        let (at, off) = (level(&mut d, 1000.0) / d.pre, level(&mut d, 60.0) / d.pre);
        assert!((at - 3.98).abs() < 0.15 && (off - 1.0).abs() < 0.05, "{at} {off}");
    }

    #[test]
    fn effects_stay_bounded_and_decay() {
        let mut d = Dsp::new();
        d.set_eq([12.0; EQ]);
        d.set_fx(2.0, 1.0);
        let mut n = 7u32;
        for _ in 0..RATE * 3 {
            n = n.wrapping_mul(1664525).wrapping_add(1013904223);
            let v = n as f32 / u32::MAX as f32 * 2.0 - 1.0;
            assert!(d.run([v, -v * 0.5]).iter().all(|v| v.abs() <= 1.0));
        }
        let tail = (0..RATE * 4).map(|_| d.run([0.0; 2])[0].abs()).last().unwrap();
        assert!(tail < 1e-3, "{tail}");
    }
}
