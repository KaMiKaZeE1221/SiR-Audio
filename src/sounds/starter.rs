//! Sounds to begin with, worked out here from nothing, so that nobody else has
//! any rights in them.
use super::decode::RATE;
use std::f32::consts::TAU;

pub struct Made {
    pub name: &'static str,
    pub icon: &'static str,
    pub make: fn() -> Vec<f32>,
}

pub const ALL: [Made; 8] = [
    Made { name: "Ding", icon: "bell", make: ding },
    Made { name: "Correct", icon: "star", make: correct },
    Made { name: "Buzzer", icon: "siren", make: buzzer },
    Made { name: "Air horn", icon: "megaphone", make: horn },
    Made { name: "Rimshot", icon: "metronome", make: rimshot },
    Made { name: "Laser", icon: "lightning", make: laser },
    Made { name: "Sad notes", icon: "sad", make: sad },
    Made { name: "Suspense", icon: "ghost", make: suspense },
];

/// One side is enough for these.
pub fn wav(x: &[f32]) -> Vec<u8> {
    let peak = x.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let n = (x.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + x.len() * 2);
    b.extend(b"RIFF");
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend((RATE as u32).to_le_bytes());
    b.extend((RATE as u32 * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    b.extend(x.iter().flat_map(|v| ((v / peak * 0.8 * 32767.0) as i16).to_le_bytes()));
    b
}

fn make(secs: f32, mut f: impl FnMut(f32) -> f32) -> Vec<f32> {
    let n = (secs * RATE as f32) as usize;
    (0..n).map(|i| {
        let t = i as f32 / RATE as f32;
        // Never ends with a click.
        f(t) * ((secs - t) * 60.0).min(1.0) * (t * 700.0).min(1.0)
    }).collect()
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

fn bell(t: f32, hz: f32) -> f32 {
    if t < 0.0 {
        return 0.0;
    }
    [(1.0, 1.0, 3.0), (2.76, 0.5, 5.0), (5.4, 0.25, 9.0), (8.93, 0.12, 14.0)].iter().map(|(m, a, d)| (TAU * hz * m * t).sin() * a * (-t * d).exp()).sum()
}

/// A saw without the harshest edges.
fn saw(phase: f32) -> f32 {
    (1..14).map(|n| (TAU * phase * n as f32).sin() / n as f32).sum()
}

fn ding() -> Vec<f32> {
    make(1.6, |t| bell(t, 1318.5))
}

fn correct() -> Vec<f32> {
    make(1.0, |t| bell(t, 783.99) * 0.8 + bell(t - 0.12, 1174.66))
}

fn buzzer() -> Vec<f32> {
    make(0.9, |t| (saw(t * 110.0) + saw(t * 116.5) + saw(t * 55.0) * 0.7).tanh())
}

fn horn() -> Vec<f32> {
    // Three short ones and a long one, a little out of tune with itself.
    let parts = [(0.0, 0.13), (0.17, 0.13), (0.34, 0.13), (0.51, 0.95)];
    let mut phase = [0.0f32; 3];
    make(1.5, |t| {
        let on = parts.iter().map(|(a, d)| ((t - a) * 90.0).clamp(0.0, 1.0) * ((a + d - t) * 40.0).clamp(0.0, 1.0)).sum::<f32>();
        let bend = 1.0 - 0.06 * (-(parts.iter().map(|p| t - p.0).filter(|d| *d >= 0.0).fold(9.0, f32::min)) * 25.0).exp();
        for (p, hz) in phase.iter_mut().zip([466.2, 554.4, 698.5]) {
            *p = (*p + hz * bend / RATE as f32).fract();
        }
        (phase.iter().map(|p| saw(*p)).sum::<f32>() * 1.6).tanh() * on
    })
}

fn rimshot() -> Vec<f32> {
    let mut n = Noise(77);
    let mut high = 0.0;
    make(1.5, |t| {
        let w = n.next();
        high += (w - high) * 0.35;
        let hiss = w - high;
        let tom = |at: f32, hz: f32| {
            let t = t - at;
            if t < 0.0 { 0.0 } else { (TAU * (hz * t + hz * 0.05 * (1.0 - (-t * 30.0).exp()))).sin() * (-t * 16.0).exp() + w * (-t * 60.0).exp() * 0.5 }
        };
        let crash = if t > 0.42 { hiss * (-(t - 0.42) * 4.5).exp() * 0.9 } else { 0.0 };
        tom(0.0, 190.0) + tom(0.16, 140.0) + tom(0.42, 95.0) * 0.8 + crash
    })
}

fn laser() -> Vec<f32> {
    let mut phase = 0.0f32;
    make(0.45, |t| {
        phase = (phase + (180.0 + 2600.0 * (-t * 11.0).exp()) / RATE as f32).fract();
        (saw(phase) * 1.3).tanh() * (-t * 5.0).exp()
    })
}

fn sad() -> Vec<f32> {
    let notes = [(0.0, 0.32, 311.1), (0.36, 0.32, 293.7), (0.72, 0.32, 277.2), (1.08, 1.3, 261.6)];
    let mut phase = 0.0f32;
    let mut low = 0.0;
    make(2.45, |t| {
        let Some((a, d, hz)) = notes.iter().rev().find(|n| t >= n.0) else { return 0.0 };
        let on = ((t - a) * 45.0).min(1.0) * ((a + d - t) * 18.0).clamp(0.0, 1.0);
        let shake = if *d > 1.0 { 1.0 + 0.022 * (TAU * 5.2 * t).sin() * ((t - a) * 2.0).min(1.0) - 0.05 * (t - a) } else { 1.0 };
        phase = (phase + hz * shake / RATE as f32).fract();
        low += (saw(phase) - low) * (0.10 + 0.12 * on);
        low * on
    })
}

fn suspense() -> Vec<f32> {
    let hits = [(0.0, [98.0, 116.5, 138.6]), (0.55, [92.5, 110.0, 130.8])];
    make(3.2, |t| {
        hits.iter().map(|(a, chord)| {
            let t = t - a;
            if t < 0.0 {
                return 0.0;
            }
            let end = if *a > 0.0 { 1.2 } else { 9.0 };
            let shake = 1.0 + 0.004 * (TAU * 6.0 * t).sin();
            chord.iter().map(|hz| saw(hz * t * shake) + saw(hz * 2.003 * t)).sum::<f32>() * 0.3 * (-t * end).exp() + (TAU * 49.0 * t).sin() * (-t * 5.0).exp()
        }).sum()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_sounds_and_have_icons() {
        for m in &ALL {
            let x = (m.make)();
            let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!(x.iter().all(|v| v.is_finite()) && peak > 0.3, "{}", m.name);
            assert!(x[x.len() - 1].abs() < peak * 0.01 && x[0].abs() < peak * 0.05, "{} clicks", m.name);
            assert!(crate::ui::icons::CHOICES.iter().any(|c| c.0 == m.icon), "{}", m.icon);
        }
    }
}
