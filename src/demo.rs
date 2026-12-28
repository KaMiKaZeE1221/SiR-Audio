//! `--demo`: the real engine fed with made-up sound, touching no devices.
use crate::config::*;
use crate::engine::{Block, Engine};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn fill_status(state: &State) {
    let dev = |n: &str| DeviceRef { id: n.into(), name: n.into() };
    let app = |exe: &str| AppInfo { exe: exe.into(), channel: None, playing: true, stuck: false };
    let mut s = state.status.lock().unwrap();
    s.outputs = vec![dev("Headphones"), dev("Monitor"), dev("CABLE Input"), dev("CABLE-A Input")];
    s.inputs = vec![dev("Microphone"), dev("Webcam mic")];
    s.apps = ["eldenring.exe", "Discord.exe", "Spotify.exe", "chrome.exe", "obs64.exe"].map(app).to_vec();
    s.live = true;
    let config = state.get();
    s.apps.iter_mut().for_each(|a| a.channel = config.channel_for(&a.exe));
}

pub struct Synth {
    seed: u32,
    n: u64,
    low: [f32; 5],
}

impl Default for Synth {
    fn default() -> Self {
        Self { seed: 1, n: 0, low: [0.0; 5] }
    }
}

impl Synth {
    pub fn fill(&mut self, b: &mut Block, frames: usize) {
        b.reset(frames);
        let level = [0.5, 0.35, 0.45, 0.2, 0.4];
        for i in 0..frames {
            let t = (self.n + i as u64) as f32 / 48_000.0;
            for (c, buf) in b.channels.iter_mut().chain([&mut b.mic]).enumerate() {
                self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let white = (self.seed >> 16) as f32 / 32768.0 - 1.0;
                self.low[c] += (white - self.low[c]) * 0.08;
                let pulse = (0.55 + 0.45 * (t * (1.3 + c as f32 * 0.9)).sin()).max(0.0);
                let v = (self.low[c] * 1.6 + white * 0.05) * pulse * level[c];
                buf[i * 2] = v;
                buf[i * 2 + 1] = v * 0.9;
            }
        }
        self.n += frames as u64;
    }
}

pub fn start(state: Arc<State>) {
    std::thread::spawn(move || {
        let mut engine = Engine::new(state.shared.clone());
        let (mut synth, mut block) = (Synth::default(), Block::default());
        let (start, mut done) = (Instant::now(), 0u64);
        loop {
            fill_status(&state);
            while (done as f32) < start.elapsed().as_secs_f32() * 48_000.0 {
                synth.fill(&mut block, 480);
                engine.process(&mut block);
                done += 480;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
}
