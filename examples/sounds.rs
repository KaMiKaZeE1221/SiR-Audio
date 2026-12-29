//! What the soundboard makes of files: `sounds <file>…`. Next to them, in `ref`,
//! can be what another program made of the same files, as raw 48 kHz stereo.
//! `sounds break <rounds> <file>…` damages them in every way and tries again.
use sir_audio::sounds::decode;
use std::path::Path;

fn alike(a: &[[f32; 2]], b: &[[f32; 2]], shift: isize, range: std::ops::Range<usize>, step: usize) -> f64 {
    let (mut e, mut s) = (0f64, 1e-12f64);
    for i in range.step_by(step) {
        let Some(x) = i.checked_add_signed(shift).and_then(|i| a.get(i)) else { continue };
        e += ((x[0] - b[i][0]) as f64).powi(2);
        s += (b[i][0] as f64).powi(2);
    }
    10.0 * (s / e.max(1e-12)).log10()
}

/// Damaged on purpose: nothing may crash, hang or fill the memory.
fn break_them(rounds: u32, files: &[String]) {
    let temp = std::env::temp_dir().join(format!("sir-broken-{}", std::process::id()));
    let (mut seed, mut read, mut refused, mut panics) = (0x9E37_79B9u32, 0, 0, 0);
    let mut worst = (0.0f32, String::new());
    let mut dice = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % n.max(1)
    };
    std::panic::set_hook(Box::new(|p| println!("  panicked: {p}")));
    for path in files {
        let good = std::fs::read(path).unwrap();
        for round in 0..rounds {
            let mut b = good.clone();
            // The start of a file says what everything after it means.
            let head = if round % 2 == 0 { 400.min(b.len()) } else { b.len() };
            match round % 6 {
                0..=2 => (0..1 + dice(12)).for_each(|_| { let i = dice(head); b[i] = dice(256) as u8 }),
                3 => b.truncate(dice(good.len())),
                4 => { let i = dice(head); let n = (4 + dice(60)).min(b.len() - i); b[i..i + n].fill(if dice(2) == 0 { 255 } else { 0 }) }
                _ => { let (i, n) = (dice(b.len()), dice(3000)); let part: Vec<u8> = b[i..(i + n).min(b.len())].to_vec(); let at = dice(b.len()); b.splice(at..at, part); }
            }
            std::fs::write(&temp, &b).unwrap();
            let t = std::time::Instant::now();
            let r = std::panic::catch_unwind(|| {
                let mut all = Vec::new();
                decode::open(&temp).and_then(|mut r| { while r.next(&mut all)? {} Ok(all.len()) })
            });
            match r {
                Ok(Ok(n)) => { assert!(n <= decode::MOST_SECONDS * decode::RATE + decode::RATE); read += 1 }
                Ok(Err(_)) => refused += 1,
                Err(_) => panics += 1,
            }
            let s = t.elapsed().as_secs_f32();
            if s > worst.0 { worst = (s, format!("{path} round {round}")) }
        }
    }
    let _ = std::fs::remove_file(&temp);
    println!("{read} read anyway, {refused} refused, {panics} caught panics; the longest took {:.2} s ({})", worst.0, worst.1);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "break") {
        return break_them(args[1].parse().expect("a number"), &args[2..]);
    }
    for path in std::env::args().skip(1) {
        let t = std::time::Instant::now();
        let mut all = Vec::new();
        let r = decode::open(path.as_ref()).and_then(|mut r| {
            while r.next(&mut all)? {}
            Ok(())
        });
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        let p = Path::new(&path);
        let name = p.file_name().unwrap().to_string_lossy();
        let mut words = String::new();
        if let Ok(b) = std::fs::read(p.with_file_name("ref").join(format!("{name}.raw"))) {
            let b: Vec<[f32; 2]> = b.chunks_exact(8).map(|c| [f32::from_le_bytes(c[..4].try_into().unwrap()), f32::from_le_bytes(c[4..].try_into().unwrap())]).collect();
            let some = 20_000.min(b.len())..60_000.min(b.len());
            let shift = (-2500..=2500).max_by(|x, y| alike(&all, &b, *x, some.clone(), 7).total_cmp(&alike(&all, &b, *y, some.clone(), 7))).unwrap();
            words = format!("reference {} frames, shifted by {shift}, {:.1} dB alike", b.len(), alike(&all, &b, shift, 0..b.len(), 1));
        }
        println!("{name:<24} {r:?} {} frames, {ms:.0} ms. {words}", all.len());
    }
}
