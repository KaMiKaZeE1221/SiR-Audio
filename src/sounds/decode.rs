//! Reads sound files of any origin as 48 kHz stereo. What a file is gets decided
//! by what is in it, not by its name. Nothing in here may be trusted to be what
//! it says it is.
use crate::dsp::resample::Resampler;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::LazyLock;
use symphonia::core::audio::{Channels, Position};
use symphonia::core::codecs::audio::{well_known::CODEC_ID_OPUS, AudioDecoder};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error;
use symphonia::core::formats::{probe::Hint, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;

/// Largest file and longest sound.
pub const MOST_BYTES: u64 = 100 * 1024 * 1024;
pub const MOST_SECONDS: usize = 600;
pub const RATE: usize = 48_000;

static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut r = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut r);
    r.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Standard);
    r
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Missing,
    Large,
    Long,
    /// Not a kind of file that can be read.
    Unknown,
    /// An M4A, and this Windows comes without its decoder.
    NoDecoder,
    /// The right kind, but broken.
    Damaged,
    Silent,
    /// It couldn't be copied.
    Disk,
}

impl Trouble {
    pub fn words(self) -> &'static str {
        match self {
            Self::Missing => "The file can't be opened.",
            Self::Large => "It is larger than 100 MB.",
            Self::Long => "It is longer than 10 minutes.",
            Self::Unknown => "It isn't an MP3, M4A, OGG, WAV or FLAC file.",
            Self::NoDecoder => "This edition of Windows can't read M4A files. Install Microsoft's free Media Feature Pack in Windows' optional features.",
            Self::Damaged => "The file is damaged.",
            Self::Silent => "There is no sound in it.",
            Self::Disk => "It couldn't be copied. Is the disk full?",
        }
    }
}

enum Source {
    Own { format: Box<dyn FormatReader>, decoder: Box<dyn AudioDecoder>, track: u32 },
    /// By Windows.
    #[cfg(windows)]
    Media(crate::win::media::Media),
}

pub struct Reader {
    source: Source,
    /// Its decoder leaves the padding at both ends to us.
    opus: bool,
    /// Frames at the start of such a file that aren't part of the sound.
    lead: usize,
    rate: u32,
    convert: Option<Resampler>,
    /// Frames of the converter's delay that still have to go.
    skip: usize,
    raw: Vec<f32>,
    pair: Vec<f32>,
    good: usize,
    bad: usize,
    given: usize,
    done: bool,
    /// Seconds before the sound starts, and how many there are of it.
    part: Option<(f64, f64)>,
    /// Frames read so far.
    seen: usize,
}

/// How much of each channel goes to the left and the right.
fn mix(ch: &Channels) -> Vec<[f32; 2]> {
    let n = ch.count();
    let known: Option<Vec<Position>> = match ch {
        Channels::Positioned(p) => Some(p.iter().collect()),
        _ => None,
    };
    match (n, known) {
        (0, _) => Vec::new(),
        (1, _) => vec![[1.0; 2]],
        (2, _) => vec![[1.0, 0.0], [0.0, 1.0]],
        (_, Some(p)) => p.into_iter().map(|p| {
            let has = |set: Position| set.contains(p);
            if has(Position::FRONT_LEFT) { [0.7, 0.0] }
            else if has(Position::FRONT_RIGHT) { [0.0, 0.7] }
            else if has(Position::FRONT_CENTER) { [0.5, 0.5] }
            else if has(Position::SIDE_LEFT | Position::REAR_LEFT | Position::FRONT_LEFT_CENTER) { [0.5, 0.0] }
            else if has(Position::SIDE_RIGHT | Position::REAR_RIGHT | Position::FRONT_RIGHT_CENTER) { [0.0, 0.5] }
            else { [0.0; 2] }
        }).collect(),
        (n, None) => (0..n).map(|i| match i { 0 => [1.0, 0.0], 1 => [0.0, 1.0], _ => [0.0; 2] }).collect(),
    }
}

/// The same from Windows' numbers for speakers.
fn mix_by_mask(n: usize, mask: u32) -> Vec<[f32; 2]> {
    let places: Vec<u32> = (0..18).map(|b| 1 << b).filter(|b| mask & b != 0).collect();
    if n < 3 || places.len() != n {
        return mix(&Channels::Discrete(n as u16));
    }
    places.into_iter().map(|p| match p {
        0x1 => [0.7, 0.0],
        0x2 => [0.0, 0.7],
        0x4 => [0.5, 0.5],
        0x10 | 0x40 | 0x200 => [0.5, 0.0],
        0x20 | 0x80 | 0x400 => [0.0, 0.5],
        _ => [0.0; 2],
    }).collect()
}

/// What Windows calls the kinds that it has to read, by how they start.
fn for_windows(start: &[u8]) -> Option<&'static str> {
    match start {
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("audio/mp4"),
        // The marks of AAC without a container. MP3 has other bits here.
        [0xFF, b, ..] if b & 0xF6 == 0xF0 => Some("audio/vnd.dlna.adts"),
        _ => None,
    }
}

/// Which part of an MP4's sound is meant to be heard, in seconds: where it
/// starts and how long it is. An encoder needs a moment of nothing at the start,
/// which Windows' reader would play too.
fn heard_part(file: &mut File) -> Option<(f64, f64)> {
    fn boxes(b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
        let mut at = 0;
        std::iter::from_fn(move || {
            let head = b.get(at..at + 8)?;
            let size = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
            let end = if size == 0 { b.len() } else { at.checked_add(size)? };
            let inside = b.get(at + 8..end)?;
            at = end;
            Some((&head[4..], inside))
        })
    }
    fn get<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
        path.iter().try_fold(b, |b, name| boxes(b).find(|x| x.0 == *name).map(|x| x.1))
    }
    let long = |b: &[u8], at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as u64);
    let wide = |b: &[u8], at: usize| Some(long(b, at)? << 32 | long(b, at + 4)?);
    // Finds the index without reading all of the file.
    let (mut at, end) = (0u64, file.metadata().ok()?.len());
    let index = loop {
        let mut head = [0; 16];
        file.seek(std::io::SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut head[..8]).ok()?;
        let (size, skip) = match long(&head, 0)? {
            0 => (end - at, 8),
            1 => {
                file.read_exact(&mut head[8..]).ok()?;
                (wide(&head, 8)?, 16)
            }
            n => (n, 8),
        };
        let inside = size.checked_sub(skip)?;
        if &head[4..8] == b"moov" {
            if inside > 20_000_000 || inside > end {
                return None;
            }
            let mut b = vec![0; inside as usize];
            file.read_exact(&mut b).ok()?;
            break b;
        }
        at = at.checked_add(size)?;
        if at >= end {
            return None;
        }
    };
    let track = boxes(&index).filter(|b| b.0 == b"trak").map(|b| b.1).find(|t| get(t, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12)) == Some(b"soun"))?;
    let scale = |b: &[u8]| long(b, if *b.first()? == 1 { 20 } else { 12 }).filter(|s| *s > 0).map(|s| s as f64);
    let (all, own) = (scale(get(&index, &[b"mvhd"])?)?, scale(get(track, &[b"mdia", b"mdhd"])?)?);
    let list = get(track, &[b"edts", b"elst"])?;
    let new = *list.first()? == 1;
    // Only the simple case of one piece. An empty one before it is a pause.
    let step = if new { 20 } else { 12 };
    let mut pieces = (0..long(list, 4)?.min(3) as usize).filter_map(|i| {
        let at = 8 + i * step;
        let (length, start) = if new { (wide(list, at)?, wide(list, at + 8)? as i64) } else { (long(list, at)?, long(list, at + 4)? as i32 as i64) };
        (start >= 0).then_some((start as f64 / own, length as f64 / all))
    });
    let piece = pieces.next()?;
    pieces.next().is_none().then_some(piece)
}

/// Nearly any rate shares a large factor with 48000. A made-up one is rounded
/// to one that does, which nobody can hear.
fn sensible(rate: u32) -> u32 {
    (rate + 12) / 25 * 25
}

pub fn open(path: &Path) -> Result<Reader, Trouble> {
    let mut file = File::open(path).map_err(|_| Trouble::Missing)?;
    let meta = file.metadata().map_err(|_| Trouble::Missing)?;
    if !meta.is_file() {
        return Err(Trouble::Unknown);
    }
    if meta.len() > MOST_BYTES {
        return Err(Trouble::Large);
    }
    let mut start = [0; 12];
    let n = file.read(&mut start).unwrap_or(0);
    let new = |source, opus, lead| Reader { source, opus, lead, rate: 0, convert: None, skip: 0, raw: Vec::new(), pair: Vec::new(), good: 0, bad: 0, given: 0, done: false, part: None, seen: 0 };
    if let Some(kind) = for_windows(&start[..n]) {
        #[cfg(windows)]
        {
            let part = heard_part(&mut file).filter(|p| kind == "audio/mp4" && p.1 > 0.0);
            drop(file);
            use crate::win::media::{there, Media};
            if !there() {
                return Err(Trouble::NoDecoder);
            }
            return Media::open(path, kind).map(|m| Reader { part, ..new(Source::Media(m), false, 0) }).map_err(|_| Trouble::Unknown);
        }
        #[cfg(not(windows))]
        return Err(if kind.is_empty() { Trouble::Unknown } else { Trouble::NoDecoder });
    }
    file.rewind().map_err(|_| Trouble::Missing)?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let format = symphonia::default::get_probe().probe(&Hint::new(), source, Default::default(), Default::default()).map_err(|_| Trouble::Unknown)?;
    let track = format.default_track(TrackType::Audio).ok_or(Trouble::Unknown)?;
    let id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or(Trouble::Unknown)?;
    let opus = params.codec == CODEC_ID_OPUS;
    let lead = if opus { track.delay.unwrap_or(0) as usize } else { 0 };
    let decoder = CODECS.make_audio_decoder(params, &Default::default()).map_err(|_| Trouble::Unknown)?;
    Ok(new(Source::Own { format, decoder, track: id }, opus, lead))
}

impl Reader {
    /// Adds the next bit of sound. False at the end.
    pub fn next(&mut self, out: &mut Vec<[f32; 2]>) -> Result<bool, Trouble> {
        if self.done {
            return Ok(false);
        }
        let before = out.len();
        let (format, decoder, track) = match &mut self.source {
            Source::Own { format, decoder, track } => (format, decoder, *track),
            #[cfg(windows)]
            Source::Media(_) => return self.next_media(out),
        };
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            // A file that was cut short plays as far as it goes.
            Ok(None) | Err(Error::IoError(_) | Error::ResetRequired) => return self.finish(out),
            Err(_) if self.good > self.bad => return self.finish(out),
            Err(_) => return Err(Trouble::Damaged),
        };
        if packet.track_id != track {
            return Ok(true);
        }
        match decoder.decode(&packet) {
            Ok(sound) => {
                self.good += 1;
                let spec = sound.spec();
                let (rate, sides) = (spec.rate(), mix(spec.channels()));
                self.raw.clear();
                self.raw.resize(sound.samples_interleaved(), 0.0);
                sound.copy_to_slice_interleaved(&mut self.raw);
                let n = self.raw.len() / sides.len().max(1);
                let (from, less) = if self.opus { ((packet.trim_start.get() as usize).max(self.lead.min(n)), packet.trim_end.get() as usize) } else { (0, 0) };
                self.lead = self.lead.saturating_sub(from);
                self.take_in(rate, &sides, from, n.saturating_sub(less), out)?;
            }
            Err(Error::IoError(_) | Error::DecodeError(_)) => {
                self.bad += 1;
                // Some junk at the start is common, a file full of it isn't sound.
                if self.bad > 200 && self.bad > self.good {
                    return Err(Trouble::Damaged);
                }
            }
            Err(_) => return self.finish(out),
        }
        self.count(out.len() - before)?;
        Ok(true)
    }

    #[cfg(windows)]
    fn next_media(&mut self, out: &mut Vec<[f32; 2]>) -> Result<bool, Trouble> {
        let Source::Media(m) = &mut self.source else { return Ok(false) };
        let before = out.len();
        let more = match m.next(&mut self.raw) {
            Ok(more) => more,
            // As far as it goes, like the others.
            Err(_) if self.good > 0 => return self.finish(out),
            Err(_) => return Err(Trouble::Damaged),
        };
        if !self.raw.is_empty() {
            let (rate, sides) = (m.rate, mix_by_mask(m.channels as usize, m.mask));
            self.good += 1;
            let n = self.raw.len() / sides.len().max(1);
            let (from, to) = self.part.map_or((0, n), |(start, length)| {
                let at = |s: f64| ((s * rate as f64).round() as usize).saturating_sub(self.seen).min(n);
                (at(start), at(start + length))
            });
            self.seen += n;
            self.take_in(rate, &sides, from, to, out)?;
        } else if more {
            // Nothing over and over is no sound either.
            self.bad += 1;
            if self.bad > 10_000 {
                return Err(Trouble::Damaged);
            }
        }
        self.count(out.len() - before)?;
        if more { Ok(true) } else { self.finish(out) }
    }

    /// Turns the frames `from..to` of `raw` into stereo at our rate.
    fn take_in(&mut self, rate: u32, sides: &[[f32; 2]], from: usize, to: usize, out: &mut Vec<[f32; 2]>) -> Result<(), Trouble> {
        if !(4_000..=384_000).contains(&rate) || sides.is_empty() {
            return Err(Trouble::Damaged);
        }
        if rate != self.rate {
            self.rate = rate;
            let from = sensible(rate);
            self.convert = (from != RATE as u32).then(|| Resampler::new(from, RATE as u32));
            self.skip = self.convert.as_ref().map_or(0, |c| (c.delay_ms(from) * RATE as f32 / 1000.0).round() as usize);
        }
        self.pair.clear();
        for f in self.raw.chunks_exact(sides.len()).take(to).skip(from) {
            let mut p = [0.0f32; 2];
            for (v, s) in f.iter().zip(sides) {
                p[0] += v * s[0];
                p[1] += v * s[1];
            }
            self.pair.extend(p.map(|v| if v.is_finite() { v.clamp(-8.0, 8.0) } else { 0.0 }));
        }
        self.pass(out);
        Ok(())
    }

    fn count(&mut self, more: usize) -> Result<(), Trouble> {
        self.given += more;
        if self.given > MOST_SECONDS * RATE { Err(Trouble::Long) } else { Ok(()) }
    }

    fn pass(&mut self, out: &mut Vec<[f32; 2]>) {
        let Some(c) = &mut self.convert else {
            out.extend(self.pair.chunks_exact(2).map(|f| [f[0], f[1]]));
            return;
        };
        let skip = &mut self.skip;
        // Bit by bit, as the converter moves its history for every piece.
        for part in self.pair.chunks(9600) {
            c.push(part);
            c.drain(|f| if *skip > 0 { *skip -= 1 } else { out.push(f) });
        }
    }

    fn finish(&mut self, out: &mut Vec<[f32; 2]>) -> Result<bool, Trouble> {
        self.done = true;
        if self.good == 0 {
            return Err(Trouble::Damaged);
        }
        // What is still inside the converter.
        if let Some(c) = &self.convert {
            let from = sensible(self.rate);
            let frames = (c.delay_ms(from) * from as f32 / 1000.0) as usize;
            self.pair.clear();
            self.pair.resize(frames * 2, 0.0);
            let before = out.len();
            self.pass(out);
            self.count(out.len() - before)?;
        }
        Ok(true)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn read(name: &str, bytes: &[u8]) -> Result<Vec<[f32; 2]>, Trouble> {
        let p = std::env::temp_dir().join(format!("sir-decode-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        let mut all = Vec::new();
        let r = open(&p).and_then(|mut r| { while r.next(&mut all)? {} Ok(()) });
        // Nothing may still hold the file.
        std::fs::remove_file(&p).unwrap();
        r.map(|_| all)
    }

    /// How much of a tone there is on one side.
    fn tone(x: &[[f32; 2]], side: usize, hz: f64) -> f64 {
        let (mut a, mut b) = (0.0, 0.0);
        for (i, f) in x.iter().enumerate() {
            let w = i as f64 * hz / RATE as f64 * std::f64::consts::TAU;
            a += f[side] as f64 * w.cos();
            b += f[side] as f64 * w.sin();
        }
        2.0 * a.hypot(b) / x.len() as f64
    }

    const AAC: &[u8] = include_bytes!("test/tone-aac.m4a");
    const ALAC: &[u8] = include_bytes!("test/tone-alac.m4a");
    const BARE: &[u8] = include_bytes!("test/tone.aac");

    #[test]
    fn m4a_files_are_read() {
        if !crate::win::media::there() {
            return;
        }
        // The name doesn't matter, and the silence an encoder adds is cut.
        for (name, bytes, exact) in [("a.m4a", AAC, true), ("b.mp3", ALAC, true), ("c.aac", BARE, false)] {
            let x = read(name, bytes).unwrap();
            assert!(if exact { x.len().abs_diff(RATE / 2) < 4 } else { x.len() >= RATE / 2 && x.len() < RATE / 2 + 5000 }, "{name}: {}", x.len());
            let mid = &x[4800..19200];
            assert!((tone(mid, 0, 440.0) - 0.4).abs() < 0.03 && (tone(mid, 1, 880.0) - 0.4).abs() < 0.03, "{name}");
            assert!(tone(mid, 1, 440.0) < 0.01, "{name}");
        }
    }

    #[test]
    fn damaged_m4a_files_are_refused() {
        if !crate::win::media::there() {
            return;
        }
        assert!(read("d.m4a", &AAC[..40]).is_err());
        let mut b = AAC.to_vec();
        b[12..].fill(255);
        assert!(read("e.m4a", &b).is_err());
        // Boxes that claim to be endless or empty.
        for size in [[0u8; 4], [0, 0, 0, 1], [0, 0, 0, 7], [255; 4]] {
            for at in (0..AAC.len() - 8).filter(|i| [&b"moov"[..], b"trak", b"elst", b"mdat", b"stsz"].contains(&&AAC[i + 4..i + 8])) {
                let mut b = AAC.to_vec();
                b[at..at + 4].copy_from_slice(&size);
                let _ = read("f.m4a", &b);
            }
        }
    }
}
