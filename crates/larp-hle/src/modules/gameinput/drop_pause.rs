//! Pause when the pad in use drops out. The title is handed the keyboard's
//! stand-in pad the moment the host's last pad goes, so it never sees a
//! controller go missing and play goes on. Instead larp presses the
//! title's own Menu button once, which opens its pause menu, and presses it
//! once more on the next key or mouse button press (which is kept from the
//! title, so it does nothing else) or when a pad connects again: the pause
//! menu closes and the device used carries on (Auto mode hands mapped input
//! to whichever device pressed last).
//!
//! Only when the pad was the device in use (it pressed something after the
//! keyboard and mouse last did), F10 and the pipeline hold are not holding
//! input, and the pad's last new presses were not an odd run of Menu on
//! its own (the pause menu is likely open already, and Menu would close it).

/// From the drop (or the reconnect) to the press: the title first sees
/// the new device at rest.
const DELAY: u64 = 100_000;
/// How long Menu is held: a few frames even at a low frame rate.
const HOLD: u64 = 150_000;
/// Between the pausing press and a resuming one.
const GAP: u64 = 100_000;

/// What happened on the host since the last poll.
#[derive(Clone, Copy, Default)]
pub(super) struct Seen {
    /// A host pad is connected.
    pub any_pad: bool,
    /// Buttons down over all host pads.
    pub pad_buttons: u32,
    /// A host pad has something pressed or off its rest.
    pub pad_pressed: bool,
    /// A key or mouse button went down.
    pub key_pressed: bool,
    /// A key or mouse button is held.
    pub key_held: bool,
    /// F10 or the pipeline hold owns input.
    pub blocked: bool,
}

/// What the poll does with it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Act {
    /// Hold Menu on every connected pad.
    pub menu: bool,
    /// Keep keys and mouse buttons from the title.
    pub swallow: bool,
}

#[derive(Default)]
pub(super) struct DropPause {
    had_pad: bool,
    buttons: u32,
    /// The last time a host pad pressed, and a key or mouse button.
    pad_last: Option<u64>,
    key_last: Option<u64>,
    /// The pad's last new presses were an odd number of Menu alone.
    menu_last: bool,
    paused: bool,
    /// The resuming key is held.
    swallow: bool,
    /// When Menu is held: from, until (the pausing press, then a resuming
    /// one).
    presses: Vec<(u64, u64)>,
}

impl DropPause {
    pub(super) fn poll(&mut self, seen: Seen, now: u64) -> Act {
        let rising = seen.pad_buttons & !std::mem::replace(&mut self.buttons, seen.pad_buttons);
        // Menu toggles the pause menu: open after an odd run of Menu presses.
        if rising == super::MENU {
            self.menu_last = !self.menu_last;
        } else if rising != 0 {
            self.menu_last = false;
        }
        if seen.pad_pressed {
            self.pad_last = Some(now);
        }
        if seen.key_pressed {
            self.key_last = Some(now);
        }
        let lost = self.had_pad && !seen.any_pad;
        let found = !self.had_pad && seen.any_pad;
        self.had_pad = seen.any_pad;
        if self.paused {
            if found {
                self.resume(now + DELAY, "a pad connected");
            } else if seen.key_pressed && !seen.blocked {
                self.swallow = true;
                self.resume(now, "a key or mouse button");
            }
        } else if lost
            && !seen.blocked
            && !self.menu_last
            && self.pad_last.is_some_and(|pad| self.key_last.is_none_or(|key| pad > key))
        {
            tracing::info!("input: the pad in use is gone, pausing the title (its Menu button)");
            self.paused = true;
            self.presses.push((now + DELAY, now + DELAY + HOLD));
        }
        if self.swallow && !seen.key_held && !seen.key_pressed {
            self.swallow = false;
        }
        let menu = self.presses.iter().any(|&(from, until)| (from..until).contains(&now));
        self.presses.retain(|&(_, until)| now < until);
        Act { menu: menu && !seen.blocked, swallow: self.swallow }
    }

    fn resume(&mut self, at: u64, by: &str) {
        tracing::info!("input: resuming the title after the pad dropped out: {by}");
        self.paused = false;
        let from = self.presses.last().map_or(at, |&(_, until)| at.max(until + GAP));
        self.presses.push((from, from + HOLD));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::gameinput::{A, MENU};

    const PAD: Seen = Seen {
        any_pad: true,
        pad_buttons: 0,
        pad_pressed: false,
        key_pressed: false,
        key_held: false,
        blocked: false,
    };
    const NONE: Seen = Seen { any_pad: false, ..PAD };

    /// Polls every 8 ms from `from` to `to`; the times Menu was held.
    fn run(p: &mut DropPause, seen: Seen, from: u64, to: u64) -> Vec<u64> {
        (from..to).step_by(8_000).filter(|&t| p.poll(seen, t).menu).collect()
    }

    fn used(p: &mut DropPause, at: u64) {
        p.poll(Seen { pad_buttons: A, pad_pressed: true, ..PAD }, at);
        p.poll(PAD, at + 8_000);
    }

    #[test]
    fn a_dropped_pad_pauses_once_and_a_key_resumes_without_reaching_the_title() {
        let mut p = DropPause::default();
        used(&mut p, 0);
        let held = run(&mut p, NONE, 16_000, 1_000_000);
        assert_eq!((held.first(), held.last()), (Some(&120_000), Some(&264_000)));
        // The resuming key is kept from the title while held, then let go.
        let key = Seen { key_pressed: true, key_held: true, ..NONE };
        let act = p.poll(key, 1_000_000);
        assert_eq!(act, Act { menu: true, swallow: true });
        assert!(p.poll(Seen { key_held: true, ..NONE }, 1_008_000).swallow);
        let held = run(&mut p, NONE, 1_016_000, 2_000_000);
        assert_eq!(held.last(), Some(&1_144_000));
        assert!(!p.poll(NONE, 2_000_000).swallow);
        // Resumed: the next key is the title's.
        assert_eq!(p.poll(key, 2_008_000), Act::default());
    }

    #[test]
    fn a_reconnected_pad_resumes_and_another_drop_pauses_again() {
        let mut p = DropPause::default();
        used(&mut p, 0);
        assert!(!run(&mut p, NONE, 16_000, 500_000).is_empty());
        let held = run(&mut p, PAD, 500_000, 1_000_000);
        assert_eq!(held.first(), Some(&604_000));
        used(&mut p, 1_000_000);
        assert!(!run(&mut p, NONE, 1_016_000, 1_500_000).is_empty());
    }

    #[test]
    fn no_pause_when_the_keyboard_was_in_use_the_pause_menu_is_open_or_f10_holds_input() {
        // Keyboard used after the pad.
        let mut p = DropPause::default();
        used(&mut p, 0);
        p.poll(Seen { key_pressed: true, key_held: true, ..PAD }, 20_000);
        assert!(run(&mut p, NONE, 30_000, 1_000_000).is_empty());
        // The pad's last press was Menu: the pause menu is up.
        let mut p = DropPause::default();
        used(&mut p, 0);
        p.poll(Seen { pad_buttons: MENU, pad_pressed: true, ..PAD }, 20_000);
        p.poll(PAD, 28_000);
        assert!(run(&mut p, NONE, 36_000, 1_000_000).is_empty());
        // Menu twice: opened and closed again, so the drop pauses.
        let mut p = DropPause::default();
        used(&mut p, 0);
        for at in [20_000, 40_000] {
            p.poll(Seen { pad_buttons: MENU, pad_pressed: true, ..PAD }, at);
            p.poll(PAD, at + 8_000);
        }
        assert!(!run(&mut p, NONE, 56_000, 1_000_000).is_empty());
        // F10 open as the pad goes.
        let mut p = DropPause::default();
        used(&mut p, 0);
        assert!(run(&mut p, Seen { blocked: true, ..NONE }, 16_000, 1_000_000).is_empty());
        // A pad never used.
        let mut p = DropPause::default();
        p.poll(PAD, 0);
        assert!(run(&mut p, NONE, 8_000, 1_000_000).is_empty());
    }

    #[test]
    fn a_key_right_after_the_drop_resumes_after_the_pausing_press() {
        let mut p = DropPause::default();
        used(&mut p, 0);
        p.poll(NONE, 16_000);
        p.poll(Seen { key_pressed: true, key_held: true, ..NONE }, 24_000);
        let held = run(&mut p, NONE, 32_000, 1_000_000);
        // Pause held 116..266 ms, then a gap, then the resume.
        assert!(held.contains(&256_000) && !held.contains(&320_000) && held.contains(&368_000));
    }
}
