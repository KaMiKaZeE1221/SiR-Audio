//! Lets a recording go through every voice: `voices <in.wav> <folder>`. Writes
//! what comes out, and measures it. Mono or stereo, any rate.
use sir_audio::disguises::READY;
use sir_audio::dsp::disguise::Wardrobe;
use std::time::Instant;

trait Half {
    fn to_le_bytes_i16(self) -> [u8; 2];
}

impl Half for f32 {
    fn to_le_bytes_i16(self) -> [u8; 2] {
        (self as i16).to_le_bytes()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut x = Vec::new();
    let mut r = sir_audio::sounds::decode::open(args[1].as_ref()).unwrap();
    while r.next(&mut x).unwrap() {}
    // Somewhere to fade in, and room for an echo.
    let quiet = vec![[0.0f32; 2]; 9600];
    let x: Vec<f32> = quiet.iter().chain(&x).chain(&vec![[0.0; 2]; 72_000]).flatten().copied().collect();
    std::fs::create_dir_all(&args[2]).unwrap();
    let mut own = 0.0;
    println!("{:<16} {:>8} {:>8} {:>8} {:>10}", "", "loud", "peak", "delay", "of a core");
    for d in [None].into_iter().chain(READY.iter().map(Some)) {
        let mut w = Wardrobe::new(4800);
        let want = d.map(|d| (d.id, &d.fx));
        // Put on before the recording starts.
        for _ in 0..12 {
            w.process(want, &mut [0.0; 960]);
        }
        let mut y = x.clone();
        let (t, mut delay) = (Instant::now(), 0.0f32);
        for b in y.chunks_mut(960) {
            w.process(want, b);
            delay = delay.max(w.delay_ms());
        }
        let load = t.elapsed().as_secs_f64() / (x.len() as f64 / 96_000.0) * 100.0;
        let name = d.map_or("Your voice", |d| &d.name);
        let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let mono: Vec<f32> = y.chunks_exact(2).map(|f| f[0]).collect();
        let mut bytes = sir_audio::sounds::starter::wav(&mono);
        // All at the same volume, so that they can be compared.
        for (to, v) in bytes[44..].chunks_exact_mut(2).zip(&mono) {
            to.copy_from_slice(&((v * 0.6).clamp(-1.0, 1.0) * 32767.0).round().to_le_bytes_i16());
        }
        let path = std::path::Path::new(&args[2]).join(format!("{:02} {name}.wav", d.map_or(0, |d| d.id)));
        std::fs::write(&path, bytes).unwrap();
        // As people hear it, not as a meter does.
        let loud = sir_audio::sounds::pcm::examine(&path).unwrap().loudness;

        own = if d.is_none() { loud } else { own };
        println!("{name:<16} {:>+5.1} dB {peak:>8.2} {delay:>5.1} ms {load:>9.2}%", loud - own);
    }
}
