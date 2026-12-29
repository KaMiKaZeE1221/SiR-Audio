//! What typing does to a voice in the noise cancellation:
//! `noise <speech.wav>… [--out <folder>] [--keys <keys.wav>]`. Mixes key presses
//! into speech at several levels and compares what comes out with what comes out
//! without them. The key presses are worked out here unless a recording is given.
use sir_audio::dsp::noise::MicCleaner;
use sir_audio::params::Denoise;
use std::f32::consts::TAU;

const RATE: f32 = 48_000.0;

struct Dice(u32);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

/// A keyboard of its own kind: clicky, thocky or flat. A key hits twice on its
/// way down and once more when it comes back up. Also says when.
fn typing(n: usize, kind: usize, seed: u32) -> (Vec<f32>, Vec<usize>) {
    let (mut x, mut at, mut d) = (vec![0.0f32; n], Vec::new(), Dice(seed));
    let (low, high, len) = [(1800.0, 7500.0, 0.0022), (180.0, 1600.0, 0.006), (500.0, 4000.0, 0.0035)][kind % 3];
    let hit = |x: &mut Vec<f32>, d: &mut Dice, from: usize, loud: f32| {
        let tones: Vec<_> = (0..7).map(|_| (d.between(low, high), d.between(0.4, 1.0), d.between(0.5, 1.8) * len, d.next() * TAU)).collect();
        for i in 0..(0.06 * RATE) as usize {
            let t = i as f32 / RATE;
            let body: f32 = tones.iter().map(|(f, a, l, p)| a * (TAU * f * t + p).sin() * (-t / l).exp()).sum::<f32>() / 3.0;
            let hiss = (d.next() * 2.0 - 1.0) * ((-t / (len * 0.6)).exp() * 0.7 + (-t / 0.02).exp() * 0.03);
            if let Some(v) = x.get_mut(from + i) {
                *v += (body + hiss) * loud * (t * 12_000.0).min(1.0);
            }
        }
    };
    let mut t = 0.3;
    while ((t + 0.3) * RATE) < n as f32 {
        let (i, loud) = ((t * RATE) as usize, d.between(0.45, 1.0));
        at.push(i);
        hit(&mut x, &mut d, i, loud * 0.45);
        let down = d.between(0.004, 0.014);
        hit(&mut x, &mut d, i + (down * RATE) as usize, loud);
        let up = d.between(0.06, 0.12);
        hit(&mut x, &mut d, i + (up * RATE) as usize, loud * 0.4);
        // Quick bursts, and a pause now and then.
        t += if d.next() < 0.1 { d.between(0.3, 0.6) } else { d.between(0.07, 0.19) };
    }
    let top = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    x.iter_mut().for_each(|v| *v /= top);
    (x, at)
}

fn read(path: &str) -> Vec<f32> {
    let mut x = Vec::new();
    let mut r = sir_audio::sounds::decode::open(path.as_ref()).unwrap();
    while r.next(&mut x).unwrap() {}
    x.iter().map(|f| f[0]).collect()
}

fn write(path: std::path::PathBuf, x: &[f32]) {
    let n = (x.len() * 2) as u32;
    let mut b = [&b"RIFF"[..], &(36 + n).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 1, 0], &48_000u32.to_le_bytes(), &96_000u32.to_le_bytes(), &[2, 0, 16, 0], b"data", &n.to_le_bytes()].concat();
    b.extend(x.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    std::fs::write(path, b).unwrap();
}

/// Also how much of one core it takes.
fn clean(p: Denoise, x: &[f32]) -> (Vec<f32>, f32) {
    let mut c = MicCleaner::default();
    c.process(p, &mut [0.0; 2]);
    let mut b: Vec<f32> = x.iter().flat_map(|v| [*v; 2]).collect();
    let t = std::time::Instant::now();
    b.chunks_mut(960).for_each(|b| c.process(p, b));
    (b.iter().step_by(2).copied().collect(), t.elapsed().as_secs_f32() * 100.0 / (x.len() as f32 / RATE))
}

const HOP: usize = 240;
const BANDS: usize = 14;

/// Loudness in dB of each band from 150 Hz to 6 kHz, every 5 ms.
fn bands(x: &[f32]) -> Vec<[f32; BANDS]> {
    const N: usize = 768;
    let fft = realfft::RealFftPlanner::<f32>::new().plan_fft_forward(N);
    let (mut out, mut spec) = (Vec::new(), fft.make_output_vec());
    for w in x.windows(N).step_by(HOP) {
        let mut t: Vec<f32> = w.iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (TAU * i as f32 / N as f32).cos())).collect();
        fft.process(&mut t, &mut spec).unwrap();
        out.push(std::array::from_fn(|b| {
            let edge = |b: usize| (150.0 * 40f32.powf(b as f32 / BANDS as f32) / 62.5).round() as usize;
            let e: f32 = spec[edge(b)..edge(b + 1).max(edge(b) + 1)].iter().map(|c| c.norm_sqr()).sum();
            10.0 * (e / 1e4 + 1e-9).log10()
        }));
    }
    out
}

#[derive(Default, Clone, Copy)]
struct Score {
    dips: f32,
    holes: f32,
    loss: f32,
    extra: f32,
    rest: f32,
}

/// `out` against `want`, the same without key presses.
fn score(out: &[f32], want: &[f32], keys: &[f32]) -> Score {
    let (o, w, k) = (bands(out), bands(want), bands(keys));
    let top = w.iter().flatten().fold(-99.0f32, |a, v| a.max(*v));
    let sum = |f: &[f32; BANDS]| f.iter().map(|v| 10f32.powf(v / 10.0)).sum::<f32>();
    let loud = 10f32.powf((top - 32.0) / 10.0);
    let (mut s, mut n, mut quiet, mut heard, mut there) = (Score::default(), 0.0, 0.0, 0.0f32, 1e-9f32);
    for i in 0..o.len().min(w.len()) {
        let voice: Vec<usize> = (0..BANDS).filter(|b| w[i][*b] > top - 38.0).collect();
        if sum(&w[i]) > loud && voice.len() > 2 {
            let d: Vec<f32> = voice.iter().map(|b| (o[i][*b] - w[i][*b]).clamp(-30.0, 30.0)).collect();
            let mean = d.iter().sum::<f32>() / d.len() as f32;
            n += 1.0;
            s.dips += (mean < -3.0) as u8 as f32;
            s.holes += (mean < -9.0) as u8 as f32;
            s.loss += d.iter().map(|v| (-v).max(0.0)).sum::<f32>() / d.len() as f32;
            s.extra += d.iter().map(|v| v.max(0.0)).sum::<f32>() / d.len() as f32;
        } else if sum(&w[i]) < loud * 0.01 {
            quiet += 1.0;
            heard += sum(&o[i]);
            there += sum(&k[i]);
        }
    }
    let _ = quiet;
    Score { dips: s.dips / n * 100.0, holes: s.holes / n * 100.0, loss: s.loss / n, extra: s.extra / n, rest: 10.0 * (heard / there + 1e-9).log10() }
}

fn delay(out: &[f32], x: &[f32]) -> usize {
    let part = 96_000.min(x.len() / 2)..(96_000 + 48_000).min(x.len() - 5000);
    (0..4800).step_by(1).max_by(|a, b| {
        let c = |d: usize| part.clone().step_by(5).map(|i| out[i + d] * x[i]).sum::<f32>();
        c(*a).total_cmp(&c(*b))
    }).unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
    let (folder, taps) = (value("--out"), value("--keys").map(|k| read(&k)));
    let files: Vec<&String> = args.iter().take_while(|a| !a.starts_with("--")).collect();
    let speech: Vec<Vec<f32>> = files.iter().map(|f| {
        let x = read(f);
        let mut v = vec![0.0; 24_000];
        v.extend(&x[..x.len().min(48_000 * 12)]);
        v.extend(vec![0.0; 24_000]);
        // As loud as people set a mic.
        let top = v.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        // With the hiss of a real one.
        let mut d = Dice(4711);
        v.iter_mut().for_each(|v| *v = *v * 0.35 / top + (d.next() - 0.5) * 0.0012);
        v
    }).collect();
    println!("{:<12} {:>5} {:>7} {:>7} {:>6} {:>6} {:>7} | plain voice: loss, extra, delay, cpu", "", "keys", "dips%", "holes%", "loss", "extra", "rest");
    let only = value("--only");
    for (name, p) in Denoise::PRESETS.into_iter().filter(|p| only.as_ref().is_none_or(|o| p.0 == o)) {
        let plain: Vec<_> = speech.iter().map(|x| clean(p, x)).collect();
        let cpu = plain.iter().map(|p| p.1).sum::<f32>() / plain.len() as f32;
        let late = delay(&plain[0].0, &speech[0]);
        let own: Vec<Score> = plain.iter().zip(&speech).map(|(p, x)| score(&p.0[late..], x, x)).collect();
        let mean = |s: &[Score], f: fn(&Score) -> f32| s.iter().map(f).sum::<f32>() / s.len() as f32;
        for level in [-18.0, -9.0, 0.0, 6.0] {
            let mut all = Vec::new();
            for (i, x) in speech.iter().enumerate() {
                for kind in 0..if taps.is_some() { 1 } else { 3 } {
                    let k = match &taps {
                        Some(t) => { let top = t.iter().fold(0.0f32, |a, v| a.max(v.abs())); (0..x.len()).map(|i| t[i % t.len()] / top).collect() }
                        None => typing(x.len(), kind, 77 + (i * 3 + kind) as u32 * 991).0,
                    };
                    let gain = 0.35 * 10f32.powf(level / 20.0);
                    let k: Vec<f32> = k.iter().map(|v| v * gain).collect();
                    let mixed: Vec<f32> = x.iter().zip(&k).map(|(a, b)| a + b).collect();
                    let (y, _) = clean(p, &mixed);
                    let mut lagged = vec![0.0; late];
                    lagged.extend(&k);
                    all.push(score(&y, &plain[i].0, &lagged));
                    if let (Some(f), 0) = (&folder, i) {
                        std::fs::create_dir_all(f).unwrap();
                        let kind = ["clicky", "deep", "flat"][kind];
                        write(std::path::Path::new(f).join(format!("{kind} {level:+} dB {name}.wav")), &y);
                        write(std::path::Path::new(f).join(format!("{kind} {level:+} dB as recorded.wav")), &mixed);
                    }
                }
            }
            println!("{name:<12} {level:>5} {:>7.1} {:>7.1} {:>6.2} {:>6.2} {:>7.1} | {:.2} {:.2} {:.1} ms {cpu:.1}%", mean(&all, |s| s.dips), mean(&all, |s| s.holes), mean(&all, |s| s.loss), mean(&all, |s| s.extra), mean(&all, |s| s.rest), mean(&own, |s| s.loss), mean(&own, |s| s.extra), late as f32 / 48.0);
        }
    }
}
