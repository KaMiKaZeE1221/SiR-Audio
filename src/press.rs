//! Doing what a shortcut or a button asks for, and holding on to it.
use crate::config::{Action, State};
use crate::disguises::{DisguiseId, Worn};
use crate::sounds::Play;

/// Something that lasts for as long as it is held.
struct Held<K> {
    /// The keys, or the button on some phone, that hold it.
    by: K,
    action: Action,
    /// What SiR Mic wore before.
    before: Option<Worn>,
}

/// What is being held, by one keyboard or by all phones.
pub struct Holds<K>(Vec<Held<K>>);

impl<K> Default for Holds<K> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl State {
    /// One press of a shortcut or a button. The error is short enough for the
    /// display on the screen.
    pub fn press(&self, action: Action) -> Result<(), &'static str> {
        match action {
            Action::Play(id) => self.press_sound(id),
            Action::StopSounds => {
                self.stop_sounds();
                Ok(())
            }
            _ => {
                self.edit(|c| action.apply(&mut c.params));
                Ok(())
            }
        }
    }

    fn wears(&self) -> Worn {
        self.peek(|c| c.params.mic.worn)
    }
}

impl<K: PartialEq> Holds<K> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Like `State::press`, but remembers what has to end again.
    pub fn press(&mut self, by: K, action: Action, state: &State) -> Result<(), &'static str> {
        let before = match action {
            Action::WearHeld(_) => Some(state.wears()),
            Action::Play(id) if state.peek(|c| c.sounds.sound(id).is_some_and(|s| s.how == Play::Hold)) => None,
            _ => return state.press(action),
        };
        if self.0.iter().any(|h| h.by == by && h.action == action) {
            return Ok(());
        }
        state.press(action)?;
        self.0.push(Held { by, action, before });
        Ok(())
    }

    /// Ends whatever isn't held any more.
    pub fn check(&mut self, state: &State, still: impl Fn(&K) -> bool) {
        while let Some(i) = self.0.iter().position(|h| !still(&h.by)) {
            let h = self.0.remove(i);
            match h.action {
                Action::Play(id) => {
                    if !self.0.iter().any(|o| o.action == h.action) {
                        state.release_sound(id);
                    }
                }
                Action::WearHeld(id) => self.take_off(id, h.before.unwrap_or_default(), state),
                _ => {}
            }
        }
    }

    fn take_off(&mut self, id: DisguiseId, before: Worn, state: &State) {
        let this = Worn { on: true, id };
        // Those that came after it go back to what was before it.
        for h in self.0.iter_mut().filter(|h| h.before == Some(this)) {
            h.before = Some(before);
        }
        if self.0.iter().any(|h| h.action == Action::WearHeld(id)) {
            return;
        }
        // Unless something else was chosen meanwhile.
        state.edit(|c| {
            if c.params.mic.worn == this {
                c.params.mic.worn = before;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Target};

    #[test]
    fn a_held_voice_goes_back_to_what_was_there() {
        let state = State::new(Config::default(), None);
        let mut h = Holds::default();
        let on = |id| Worn { on: true, id };
        for before in [Worn::default(), on(3)] {
            state.edit(|c| c.params.mic.worn = before);
            h.press(1, Action::WearHeld(7), &state).unwrap();
            h.press(1, Action::WearHeld(7), &state).unwrap();
            assert_eq!(state.wears(), on(7));
            h.check(&state, |_| true);
            assert_eq!(state.wears(), on(7));
            h.check(&state, |_| false);
            assert_eq!(state.wears(), before);
            // Two at once, let go in either order.
            for first in [1, 2] {
                h.press(1, Action::WearHeld(7), &state).unwrap();
                h.press(2, Action::WearHeld(8), &state).unwrap();
                h.check(&state, |k| *k != first);
                assert_eq!(state.wears(), on(if first == 1 { 8 } else { 7 }));
                h.check(&state, |_| false);
                assert_eq!(state.wears(), before);
                assert!(h.is_empty());
            }
            // The same one from two places.
            h.press(1, Action::WearHeld(7), &state).unwrap();
            h.press(2, Action::WearHeld(7), &state).unwrap();
            h.check(&state, |k| *k == 1);
            assert_eq!(state.wears(), on(7));
            h.check(&state, |_| false);
            assert_eq!(state.wears(), before);
        }
        // Another voice chosen meanwhile stays.
        h.press(1, Action::WearHeld(7), &state).unwrap();
        state.press(Action::Wear(9)).unwrap();
        h.check(&state, |_| false);
        assert_eq!(state.wears(), on(9));
        state.press(Action::Wear(9)).unwrap();
        assert_eq!(state.wears(), Worn { on: false, id: 9 });
        state.press(Action::Disguise(Target::Mic)).unwrap();
        assert_eq!(state.wears(), on(9), "the last one comes back");
        state.press(Action::Wear(424_242)).unwrap();
        assert_eq!(state.wears(), on(9), "one that doesn't exist");
    }
}
