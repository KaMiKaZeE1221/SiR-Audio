//! Reads sound files of any origin as 48 kHz stereo. What a file is gets decided
//! by what is in it, not by its name. Nothing in here may be trusted to be what
//! it says it is.
use crate::dsp::resample::Resampler;
use std::fs::File;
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
            Self::Unknown => "It isn't an MP3, OGG, WAV or FLAC file.",
            Self::Damaged => "The file is damaged.",
            Self::Silent => "There is no sound in it.",
            Self::Disk => "It couldn't be copied. Is the disk full?",
        }
    }
}

pub struct Reader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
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

/// Nearly any rate shares a large factor with 48000. A made-up one is rounded
/// to one that does, which nobody can hear.
fn sensible(rate: u32) -> u32 {
    (rate + 12) / 25 * 25
}

pub fn open(path: &Path) -> Result<Reader, Trouble> {
    let file = File::open(path).map_err(|_| Trouble::Missing)?;
    let meta = file.metadata().map_err(|_| Trouble::Missing)?;
    if !meta.is_file() {
        return Err(Trouble::Unknown);
    }
    if meta.len() > MOST_BYTES {
        return Err(Trouble::Large);
    }
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let format = symphonia::default::get_probe().probe(&Hint::new(), source, Default::default(), Default::default()).map_err(|_| Trouble::Unknown)?;
    let track = format.default_track(TrackType::Audio).ok_or(Trouble::Unknown)?;
    let id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or(Trouble::Unknown)?;
    let opus = params.codec == CODEC_ID_OPUS;
    let lead = if opus { track.delay.unwrap_or(0) as usize } else { 0 };
    let decoder = CODECS.make_audio_decoder(params, &Default::default()).map_err(|_| Trouble::Unknown)?;
    Ok(Reader { format, decoder, track: id, opus, lead, rate: 0, convert: None, skip: 0, raw: Vec::new(), pair: Vec::new(), good: 0, bad: 0, given: 0, done: false })
}

impl Reader {
    /// Adds the next bit of sound. False at the end.
    pub fn next(&mut self, out: &mut Vec<[f32; 2]>) -> Result<bool, Trouble> {
        if self.done {
            return Ok(false);
        }
        let before = out.len();
        let packet = match self.format.next_packet() {
            Ok(Some(p)) => p,
            // A file that was cut short plays as far as it goes.
            Ok(None) | Err(Error::IoError(_) | Error::ResetRequired) => return self.finish(out),
            Err(_) if self.good > self.bad => return self.finish(out),
            Err(_) => return Err(Trouble::Damaged),
        };
        if packet.track_id != self.track {
            return Ok(true);
        }
        match self.decoder.decode(&packet) {
            Ok(sound) => {
                self.good += 1;
                let spec = sound.spec();
                let (rate, sides) = (spec.rate(), mix(spec.channels()));
                if !(4_000..=384_000).contains(&rate) || sides.is_empty() {
                    return Err(Trouble::Damaged);
                }
                self.raw.clear();
                self.raw.resize(sound.samples_interleaved(), 0.0);
                sound.copy_to_slice_interleaved(&mut self.raw);
                if rate != self.rate {
                    self.rate = rate;
                    let from = sensible(rate);
                    self.convert = (from != RATE as u32).then(|| Resampler::new(from, RATE as u32));
                    self.skip = self.convert.as_ref().map_or(0, |c| (c.delay_ms(from) * RATE as f32 / 1000.0).round() as usize);
                }
                self.pair.clear();
                let n = self.raw.len() / sides.len();
                let (from, less) = if self.opus { ((packet.trim_start.get() as usize).max(self.lead.min(n)), packet.trim_end.get() as usize) } else { (0, 0) };
                self.lead = self.lead.saturating_sub(from);
                for f in self.raw.chunks_exact(sides.len()).take(n.saturating_sub(less)).skip(from) {
                    let mut p = [0.0f32; 2];
                    for (v, s) in f.iter().zip(&sides) {
                        p[0] += v * s[0];
                        p[1] += v * s[1];
                    }
                    self.pair.extend(p.map(|v| if v.is_finite() { v.clamp(-8.0, 8.0) } else { 0.0 }));
                }
                self.pass(out);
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
