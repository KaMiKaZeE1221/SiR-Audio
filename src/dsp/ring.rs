//! Hands audio from one device's clock to another's. Two sound devices never
//! run at exactly the same speed, so the reader resamples by a hair to keep
//! the buffer at a steady level instead of clicking every few minutes.
use rtrb::{Consumer, Producer, RingBuffer};

pub struct Writer(Producer<[f32; 2]>);
pub struct Reader {
    ring: Consumer<[f32; 2]>,
    target: usize,
    hist: [[f32; 2]; 4],
    frac: f64,
    ratio: f64,
    level: f64,
    running: bool,
    fade: f32,
}

/// `target` is how many frames to keep buffered.
pub fn pair(target: usize) -> (Writer, Reader) {
    let (p, ring) = RingBuffer::new((target * 8).max(9600));
    let r = Reader {
        ring,
        target,
        hist: [[0.0; 2]; 4],
        frac: 0.0,
        ratio: 1.0,
        level: target as f64,
        running: false,
        fade: 0.0,
    };
    (Writer(p), r)
}

impl Writer {
    /// Interleaved stereo. Drops audio if the reader has stalled.
    pub fn push(&mut self, buf: &[f32]) {
        for f in buf.chunks_exact(2) {
            if self.0.push([f[0], f[1]]).is_err() {
                break;
            }
        }
    }
    /// True once the reader is gone.
    pub fn closed(&self) -> bool {
        self.0.is_abandoned()
    }
}

impl Reader {
    /// Everything there is, just as it was written.
    pub fn take_all(&mut self, out: &mut Vec<f32>) {
        while let Ok(f) = self.ring.pop() {
            out.extend(f);
        }
    }

    /// Mix the next frames into `out` (interleaved stereo).
    pub fn add_to(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        let ready = self.ring.slots();
        if !self.running {
            if ready < self.target + frames {
                return;
            }
            self.running = true;
            self.fade = 0.0;
            self.level = self.target as f64;
        }
        // After a stall, skip ahead rather than staying late.
        if ready > self.target * 3 + frames * 2 {
            for _ in 0..ready - self.target - frames {
                let _ = self.ring.pop();
            }
            self.level = self.target as f64;
            self.fade = 0.0;
        }
        let now = self.ring.slots() as f64 - frames as f64 / 2.0;
        self.level += (now - self.level) * 0.02;
        let error = (self.level - self.target as f64) / self.target as f64;
        self.ratio = 1.0 + (error * 0.004).clamp(-0.005, 0.005);
        for f in out.chunks_exact_mut(2) {
            self.frac += self.ratio;
            while self.frac >= 1.0 {
                self.frac -= 1.0;
                let Ok(next) = self.ring.pop() else {
                    self.running = false;
                    self.hist = [[0.0; 2]; 4];
                    return;
                };
                self.hist.rotate_left(1);
                self.hist[3] = next;
            }
            self.fade = (self.fade + 1.0 / 240.0).min(1.0);
            let t = self.frac as f32;
            for c in 0..2 {
                let [a, b, d, e] = [self.hist[0][c], self.hist[1][c], self.hist[2][c], self.hist[3][c]];
                let c1 = 0.5 * (d - a);
                let c2 = a - 2.5 * b + 2.0 * d - 0.5 * e;
                let c3 = 0.5 * (e - a) + 1.5 * (b - d);
                f[c] += (((c3 * t + c2) * t + c1) * t + b) * self.fade;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writer runs `skew` times faster than the reader for a simulated minute.
    fn drift(skew: f64) -> (f32, usize) {
        let (mut w, mut r) = pair(960);
        let (mut sent, mut n, mut worst, mut last) = (0.0, 0u64, 0.0f32, 0.0f32);
        for block in 0..6000 {
            sent += 480.0 * skew;
            let mut b = Vec::new();
            while (n as f64) < sent {
                let s = (n as f32 * 0.02 % std::f32::consts::TAU).sin();
                b.extend([s, s]);
                n += 1;
            }
            w.push(&b);
            let mut out = vec![0.0; 960];
            r.add_to(&mut out);
            for f in out.chunks_exact(2) {
                if block > 20 {
                    worst = worst.max((f[0] - last).abs());
                }
                last = f[0];
            }
        }
        (worst, r.ring.slots())
    }

    #[test]
    fn mismatched_clocks_stay_smooth() {
        for skew in [0.9995, 1.0, 1.0005] {
            let (jump, left) = drift(skew);
            // A 0.02 rad/sample sine never moves more than about 0.02 per sample.
            assert!(jump < 0.03, "skew {skew}: jump of {jump}");
            assert!((300..3000).contains(&left), "skew {skew}: {left} buffered");
        }
    }

    #[test]
    fn silence_when_empty() {
        let (_w, mut r) = pair(960);
        let mut out = vec![0.0; 960];
        r.add_to(&mut out);
        assert!(out.iter().all(|s| *s == 0.0));
    }
}
