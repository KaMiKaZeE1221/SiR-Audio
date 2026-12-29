//! The soundboard: what is on it, and the files behind it.
pub mod decode;
pub mod pcm;
pub mod player;
pub mod starter;
mod store;

use crate::kept::Kept;
use crate::params::*;
use player::Sends;
use serde::{Deserialize, Serialize};
pub(crate) use store::plain;
pub use store::{Store, News};

/// A whole file, for tests elsewhere.
#[cfg(test)]
pub fn starter_wav() -> Vec<u8> {
    starter::wav(&(starter::ALL[0].make)())
}

pub type SoundId = u32;
pub const MAX_BOARDS: usize = 24;
pub const MAX_SOUNDS: usize = 500;
/// How loud every sound is made if they are to match, in LUFS.
const MATCHED: f32 = -20.0;

/// What pressing a sound does, above all when it already plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Play {
    /// Plays to its end; pressing again changes nothing.
    Once,
    #[default]
    Restart,
    /// Pressing again stops it.
    Toggle,
    /// Only for as long as it is pressed.
    Hold,
    /// Pressing again adds another one on top.
    Overlap,
}

impl Play {
    pub const ALL: [Self; 5] = [Self::Once, Self::Restart, Self::Toggle, Self::Hold, Self::Overlap];

    pub fn label(self) -> &'static str {
        match self {
            Self::Once => "Play once",
            Self::Restart => "Restart",
            Self::Toggle => "Start and stop",
            Self::Hold => "While held",
            Self::Overlap => "Overlap",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Once => "Plays to the end. Pressing it again meanwhile does nothing.",
            Self::Restart => "Pressing it again starts it over.",
            Self::Toggle => "Pressing it again stops it.",
            Self::Hold => "Plays for as long as you hold the button or the keys.",
            Self::Overlap => "Pressing it again plays it once more on top.",
        }
    }
}

/// Who hears a sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Route {
    /// SiR Mic.
    pub mic: bool,
    /// Added mics.
    pub mics: Vec<ChannelId>,
    pub me: bool,
    /// The stream mix, while that is separate.
    pub stream: bool,
}

impl Default for Route {
    fn default() -> Self {
        Self { mic: true, mics: Vec::new(), me: true, stream: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    pub id: SoundId,
    pub name: String,
    pub icon: String,
    pub color: [u8; 3],
    /// Its name in our own folder, without any path.
    pub file: String,
    /// Length of the whole file, in milliseconds.
    pub ms: u32,
    /// In LUFS.
    pub loudness: f32,
    pub gain_db: f32,
    /// What part of it plays, in milliseconds. No end means all the rest.
    pub start: u32,
    pub end: Option<u32>,
    pub fade_in: u32,
    pub fade_out: u32,
    pub repeat: bool,
    pub how: Play,
    /// `None`: as its board says.
    pub to: Option<Route>,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            id: 0, name: String::new(), icon: "music".into(), color: COLORS[0], file: String::new(), ms: 0, loudness: MATCHED, gain_db: 0.0,
            start: 0, end: None, fade_in: 0, fade_out: 0, repeat: false, how: Play::default(), to: None,
        }
    }
}

pub const GAIN: std::ops::RangeInclusive<f32> = -30.0..=12.0;
pub const FADE: u32 = 5000;
/// How much the voice is lowered at least and at most, if at all.
pub const DUCK: std::ops::RangeInclusive<f32> = 3.0..=40.0;
/// Shortest part that can be cut out, in milliseconds.
pub const SHORTEST: u32 = 50;

impl Sound {
    /// Where it starts and ends, whatever the numbers say.
    pub fn part(&self) -> (u32, u32) {
        let end = self.end.unwrap_or(self.ms).min(self.ms);
        (self.start.min(end.saturating_sub(SHORTEST)), end)
    }

    pub fn seconds(&self) -> f32 {
        let (a, b) = self.part();
        (b - a) as f32 / 1000.0
    }

    fn tidy(&mut self) {
        let sane = |v: &mut f32, range: std::ops::RangeInclusive<f32>, or: f32| *v = if v.is_finite() { v.clamp(*range.start(), *range.end()) } else { or };
        sane(&mut self.gain_db, GAIN, 0.0);
        sane(&mut self.loudness, -100.0..=20.0, MATCHED);
        self.ms = self.ms.min(decode::MOST_SECONDS as u32 * 1000);
        (self.fade_in, self.fade_out) = (self.fade_in.min(FADE), self.fade_out.min(FADE));
        (self.start, self.end) = { let (a, b) = self.part(); (a, self.end.map(|_| b)) };
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub id: u32,
    pub name: String,
    pub to: Route,
    pub sounds: Vec<Sound>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Soundboard {
    pub boards: Vec<Board>,
    pub next_id: u32,
    /// How loud sounds are for others, and for yourself. 0 to 1.
    pub others: f32,
    pub me: f32,
    /// Make all of them equally loud.
    pub even: bool,
    /// Turn the voice down while a sound plays, by this many decibels.
    pub duck: bool,
    pub duck_db: f32,
    /// Play into a mic even while it is muted.
    pub through_mute: bool,
    /// Files of sounds that were removed. They go when the app next starts, so
    /// that removing can be undone until then.
    pub gone: Vec<String>,
}

impl Default for Soundboard {
    fn default() -> Self {
        let first = Board { id: 1, name: "Sounds".into(), ..Default::default() };
        Self { boards: vec![first], next_id: 2, others: 0.8, me: 0.6, even: true, duck: false, duck_db: 12.0, through_mute: false, gone: Vec::new() }
    }
}

pub type Shelf = Kept<Soundboard>;

impl Soundboard {
    pub fn sounds(&self) -> impl Iterator<Item = &Sound> {
        self.boards.iter().flat_map(|b| &b.sounds)
    }

    pub fn sound(&self, id: SoundId) -> Option<&Sound> {
        self.sounds().find(|s| s.id == id)
    }

    pub fn sound_mut(&mut self, id: SoundId) -> Option<&mut Sound> {
        self.boards.iter_mut().flat_map(|b| &mut b.sounds).find(|s| s.id == id)
    }

    pub fn board_of(&self, id: SoundId) -> Option<&Board> {
        self.boards.iter().find(|b| b.sounds.iter().any(|s| s.id == id))
    }

    pub fn board(&self, id: u32) -> Option<&Board> {
        self.boards.iter().find(|b| b.id == id)
    }

    pub fn board_mut(&mut self, id: u32) -> Option<&mut Board> {
        self.boards.iter_mut().find(|b| b.id == id)
    }

    fn take_id(&mut self) -> u32 {
        let most = self.boards.iter().map(|b| b.id).chain(self.sounds().map(|s| s.id)).max().unwrap_or(0);
        let id = self.next_id.max(most.saturating_add(1));
        self.next_id = id.saturating_add(1);
        id
    }

    pub fn add_board(&mut self, name: &str) -> Option<u32> {
        if self.boards.len() >= MAX_BOARDS {
            return None;
        }
        let id = self.take_id();
        let taken = |n: &str| self.boards.iter().any(|b| b.name.eq_ignore_ascii_case(n));
        let name = if taken(name) { (2..).map(|n| format!("{name} {n}")).find(|n| !taken(n)).unwrap_or_default() } else { name.into() };
        self.boards.push(Board { id, name, ..Default::default() });
        Some(id)
    }

    /// At the end of a board, or of the first one if that is gone.
    pub fn add(&mut self, board: u32, mut s: Sound) -> Option<SoundId> {
        if self.sounds().count() >= MAX_SOUNDS {
            return None;
        }
        s.id = self.take_id();
        if self.boards.is_empty() {
            *self = Self { boards: Self::default().boards, ..self.clone() };
        }
        let at = self.boards.iter().position(|b| b.id == board).unwrap_or(0);
        let id = s.id;
        self.boards[at].sounds.push(s);
        Some(id)
    }

    pub fn duplicate(&mut self, id: SoundId) -> Option<SoundId> {
        let board = self.board_of(id)?.id;
        let mut s = self.sound(id)?.clone();
        s.name = format!("{} copy", s.name).chars().take(40).collect();
        let new = self.add(board, s)?;
        let at = self.board(board)?.sounds.iter().position(|s| s.id == id)?;
        self.move_to(new, board, at + 1);
        Some(new)
    }

    /// Moves a sound to a place on a board, counted without the sound itself.
    pub fn move_to(&mut self, id: SoundId, board: u32, at: usize) {
        if self.board(board).is_none() {
            return;
        }
        for b in &mut self.boards {
            if let Some(i) = b.sounds.iter().position(|s| s.id == id) {
                let s = b.sounds.remove(i);
                if let Some(b) = self.board_mut(board) {
                    b.sounds.insert(at.min(b.sounds.len()), s);
                }
                return;
            }
        }
    }

    pub fn remove(&mut self, id: SoundId) {
        let Some(file) = self.sound(id).map(|s| s.file.clone()) else { return };
        self.boards.iter_mut().for_each(|b| b.sounds.retain(|s| s.id != id));
        // Copies share a file.
        if self.sounds().all(|s| s.file != file) {
            self.gone.push(file);
        }
    }

    pub fn move_board(&mut self, id: u32, to: usize) {
        if let Some(from) = self.boards.iter().position(|b| b.id == id) {
            let b = self.boards.remove(from);
            self.boards.insert(to.min(self.boards.len()), b);
        }
    }

    pub fn remove_board(&mut self, id: u32) {
        let ids: Vec<_> = self.board(id).into_iter().flat_map(|b| &b.sounds).map(|s| s.id).collect();
        ids.into_iter().for_each(|id| self.remove(id));
        if self.boards.len() > 1 {
            self.boards.retain(|b| b.id != id);
        }
    }

    /// What a sound counts as loud, for everyone.
    pub fn gain(&self, s: &Sound) -> f32 {
        // A nearly silent file isn't blown up into noise.
        let even = if self.even { (MATCHED - s.loudness).clamp(-24.0, 15.0) } else { 0.0 };
        crate::dsp::from_db(s.gain_db + even)
    }

    /// Where a sound goes right now, by its board, the mics and the volumes.
    pub fn sends(&self, id: SoundId, p: &Params) -> Sends {
        let (Some(s), Some(b)) = (self.sound(id), self.board_of(id)) else { return Sends::NONE };
        let to = s.to.as_ref().unwrap_or(&b.to);
        let gain = self.gain(s);
        let (others, me) = (gain * self.others * self.others, gain * self.me * self.me);
        let heard = |on: bool, mute: bool| if on && (!mute || self.through_mute) { others } else { 0.0 };
        let mut out = Sends { mic: heard(to.mic, p.mic.out.mute), me: if to.me { me } else { 0.0 }, ..Sends::NONE };
        // Without a mix of its own, a stream hears what you hear.
        out.stream = if p.streamer_mode { if to.stream { others } else { 0.0 } } else { out.me };
        for (slot, v) in out.mics.iter_mut().zip(p.voices.iter().filter(|v| to.mics.contains(&v.id))) {
            *slot = (v.id, heard(true, v.mic.out.mute));
        }
        out
    }

    /// What a voice is turned down to.
    pub fn duck_gain(&self) -> f32 {
        if self.duck { crate::dsp::from_db(-self.duck_db.clamp(0.0, 40.0)) } else { 1.0 }
    }

    /// Takes out what a settings file must not contain, whoever wrote it.
    pub fn tidy(&mut self) {
        let sane = |v: f32, or: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { or };
        (self.others, self.me) = (sane(self.others, 0.8), sane(self.me, 0.6));
        self.duck_db = if self.duck_db.is_finite() { self.duck_db.clamp(*DUCK.start(), *DUCK.end()) } else { 12.0 };
        self.boards.truncate(MAX_BOARDS);
        if self.boards.is_empty() {
            self.boards = Self::default().boards;
        }
        let (mut used, mut left) = (Vec::new(), MAX_SOUNDS);
        let mut fresh = |id: u32| {
            let ok = !used.contains(&id) && id < u32::MAX - 1;
            used.push(id);
            ok
        };
        self.boards.retain(|b| fresh(b.id));
        for b in &mut self.boards {
            b.sounds.retain(|s| store::plain(&s.file) && fresh(s.id));
            b.sounds.truncate(left);
            left -= b.sounds.len();
            b.sounds.iter_mut().for_each(Sound::tidy);
        }
        self.gone.retain(|f| store::plain(f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Soundboard {
        let mut b = Soundboard::default();
        for n in ["a", "b", "c"] {
            b.add(1, Sound { name: n.into(), file: format!("{n}.ogg"), ms: 2000, ..Default::default() }).unwrap();
        }
        b
    }

    fn names(b: &Soundboard, board: u32) -> String {
        b.board(board).unwrap().sounds.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn sounds_move_within_and_between_boards() {
        let mut b = full();
        let ids: Vec<_> = b.sounds().map(|s| s.id).collect();
        b.move_to(ids[0], 1, 2);
        assert_eq!(names(&b, 1), "bca");
        let other = b.add_board("Sounds").unwrap();
        assert_eq!(b.board(other).unwrap().name, "Sounds 2");
        b.move_to(ids[2], other, 9);
        assert_eq!((names(&b, 1), names(&b, other)), ("ba".into(), "c".into()));
        b.move_to(ids[2], 999, 0);
        assert_eq!(names(&b, other), "c", "a board that is gone takes nothing");
    }

    #[test]
    fn a_file_goes_only_with_its_last_sound() {
        let mut b = full();
        let id = b.sounds().next().unwrap().id;
        let copy = b.duplicate(id).unwrap();
        assert_eq!(names(&b, 1), "aa copybc");
        b.remove(id);
        assert!(b.gone.is_empty());
        b.remove(copy);
        assert_eq!(b.gone, ["a.ogg"]);
        b.remove_board(1);
        assert_eq!((b.boards.len(), b.sounds().count(), b.gone.len()), (1, 0, 3));
    }

    #[test]
    fn a_muted_mic_stays_silent_unless_told_otherwise() {
        let (mut b, mut p) = (full(), Params::default());
        let id = b.sounds().next().unwrap().id;
        let extra = p.add_voice("Voice", Source::Own).unwrap();
        b.boards[0].to.mics = vec![extra, 12345];
        let s = b.sends(id, &p);
        assert!(s.mic > 0.0 && s.me > 0.0 && s.mics[0] == (extra, s.mic) && s.mics[1].0 == MIC);
        p.mic.out.mute = true;
        let s = b.sends(id, &p);
        assert!(s.mic == 0.0 && s.mics[0].1 > 0.0 && s.me > 0.0);
        b.through_mute = true;
        assert!(b.sends(id, &p).mic > 0.0);
        b.sound_mut(id).unwrap().to = Some(Route { mic: false, me: true, mics: Vec::new(), stream: false });
        assert_eq!(b.sends(id, &p).mic, 0.0);
    }

    #[test]
    fn damaged_settings_are_made_sound() {
        let mut b = full();
        let first = b.boards[0].sounds[0].id;
        let s = &mut b.boards[0].sounds;
        s[0].file = r"..\..\secret.wav".into();
        s[1].start = 9_999_999;
        s[1].end = Some(5);
        s[2].gain_db = 900.0;
        s.push(s[1].clone());
        b.duck_db = f32::NAN;
        b.tidy();
        assert!(b.sound(first).is_none(), "a file outside our folder");
        assert_eq!(names(&b, 1), "bc");
        let (a, z) = b.boards[0].sounds[0].part();
        assert!(a <= z && z <= 2000);
        assert_eq!((b.boards[0].sounds[1].gain_db, b.duck_db), (12.0, 12.0));
        let mut none = Soundboard { boards: Vec::new(), ..Default::default() };
        none.tidy();
        assert_eq!(none.boards.len(), 1);
    }
}
