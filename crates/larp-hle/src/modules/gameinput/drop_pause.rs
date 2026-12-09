//! Pause when the pad in use drops out. The title is handed the keyboard's
//! stand-in pad the moment the host's last pad goes, so it never sees a
//! controller go missing and play goes on. Instead larp keeps the pad that
//! went connected, at rest, for a moment and presses the title's own Menu
//! button on it (the device the title reads; a Menu press on the stand-in
//! pad as it connects did not reach the title in play), which opens its
//! pause menu; then the pad is let go. larp presses Menu
//! once more on the next key or mouse button press (which is kept from the
//! title, so it does nothing else) or when a pad connects again: the pause
//! menu closes and the device used carries on (Auto mode hands mapped input
//! to whichever device pressed last).
//!
//! Only in play: the pad was the device in use (it pressed something after
//! the keyboard and mouse last did), F10 and the pipeline hold are not
//! holding input, and the title shows no menu (a Menu press would close or
//! change it; [`crate::mousehook::title_menus`], so never on a build whose
//! menus larp cannot read). The resuming press only comes while the
//! title's pause menu is still up: when it is gone (closed some other way,
//! or never opened, in a cutscene), the next key is the title's as usual.

use crate::mousehook::TitleMenus;

/// From the drop (or the reconnect) to the press: the title first sees
/// the new device at rest.
const DELAY: u64 = 100_000;
/// How long Menu is held: a few frames even at a low frame rate.
const HOLD: u64 = 150_000;
/// Between the pausing press and a resuming one.
const GAP: u64 = 100_000;
/// After the pausing press, the pad that went stays at rest this long, so
/// the title reads Menu let go on it.
const RELEASE: u64 = 100_000;
/// After the pausing press, for the title to show its pause menu: until
/// then a resume does not ask whether it is up.
const SETTLE: u64 = 1_000_000;

/// What happened on the host since the last poll.
#[derive(Clone, Copy, Default)]
pub(super) struct Seen {
    /// A host pad is connected.
    pub any_pad: bool,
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
    /// Keep the pads that went connected, at rest.
    pub keep: bool,
}

#[derive(Default)]
pub(super) struct DropPause {
    had_pad: bool,
    /// The last time a host pad pressed, and a key or mouse button.
    pad_last: Option<u64>,
    key_last: Option<u64>,
    paused: bool,
    /// Until when a resume trusts the pausing press without asking the title.
    settle: u64,
    /// Until when the pad that went is kept connected.
    keep: u64,
    /// The resuming key is held.
    swallow: bool,
    /// When Menu is held: from, until (the pausing press, then a resuming
    /// one).
    presses: Vec<(u64, u64)>,
}

impl DropPause {
    /// One poll; `title` reads what the title shows (asked only on a drop
    /// or a resume).
    pub(super) fn poll(&mut self, seen: Seen, now: u64, title: impl FnOnce() -> Option<TitleMenus>) -> Act {
        if seen.pad_pressed {
            self.pad_last = Some(now);
        }
        if seen.key_pressed {
            self.key_last = Some(now);
        }
        let lost = self.had_pad && !seen.any_pad;
        let found = !self.had_pad && seen.any_pad;
        self.had_pad = seen.any_pad;
        let by_key = seen.key_pressed && !seen.blocked;
        if self.paused && (found || by_key) {
            self.paused = false;
            if now < self.settle || title().is_some_and(|t| t.paused) {
                let by = if found { "a pad connected" } else { "a key or mouse button" };
                tracing::info!("input: resuming the title after the pad dropped out: {by}");
                self.swallow |= !found;
                let at = if found { now + DELAY } else { now };
                let from = self.presses.last().map_or(at, |&(_, until)| at.max(until + GAP));
                self.presses.push((from, from + HOLD));
            } else {
                tracing::info!("input: the title's pause menu is gone already, no resuming press");
            }
        } else if !self.paused && lost {
            let age = |t: Option<u64>| t.map(|t| (now - t) / 1000);
            if seen.blocked {
                tracing::info!("input: the pad in use is gone while F10 or the pipeline hold owns input, no pause");
                return self.act(now, seen);
            }
            if !self.pad_last.is_some_and(|pad| self.key_last.is_none_or(|key| pad > key)) {
                tracing::info!(
                    pad_ms_ago = ?age(self.pad_last),
                    keys_ms_ago = ?age(self.key_last),
                    "input: a pad is gone, but keyboard or mouse pressed last (or the pad never did): no pause"
                );
                return self.act(now, seen);
            }
            match title() {
                Some(TitleMenus { menu: false, .. }) => {
                    tracing::info!("input: the pad in use is gone, pausing the title (its Menu button)");
                    self.paused = true;
                    self.settle = now + DELAY + HOLD + SETTLE;
                    self.keep = now + DELAY + HOLD + RELEASE;
                    self.presses.push((now + DELAY, now + DELAY + HOLD));
                }
                Some(_) => tracing::info!("input: the pad in use is gone on a title menu, which is left as it is"),
                None => tracing::info!("input: the pad in use is gone; the title's menus are unknown, no pause"),
            }
        }
        self.act(now, seen)
    }

    fn act(&mut self, now: u64, seen: Seen) -> Act {
        if self.swallow && !seen.key_held && !seen.key_pressed {
            self.swallow = false;
        }
        let menu = self.presses.iter().any(|&(from, until)| (from..until).contains(&now));
        self.presses.retain(|&(_, until)| now < until);
        Act { menu: menu && !seen.blocked, swallow: self.swallow, keep: now < self.keep }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAD: Seen = Seen { any_pad: true, pad_pressed: false, key_pressed: false, key_held: false, blocked: false };
    const NONE: Seen = Seen { any_pad: false, ..PAD };
    const KEY: Seen = Seen { key_pressed: true, key_held: true, ..NONE };
    const PLAY: Option<TitleMenus> = Some(TitleMenus { menu: false, paused: false });
    const PAUSED: Option<TitleMenus> = Some(TitleMenus { menu: true, paused: true });

    /// Polls every 8 ms from `from` to `to` with the title showing `title`;
    /// the times Menu was held.
    fn run(p: &mut DropPause, seen: Seen, from: u64, to: u64, title: Option<TitleMenus>) -> Vec<u64> {
        (from..to).step_by(8_000).filter(|&t| p.poll(seen, t, || title).menu).collect()
    }

    fn used(p: &mut DropPause, at: u64) {
        p.poll(Seen { pad_pressed: true, ..PAD }, at, || PLAY);
        p.poll(PAD, at + 8_000, || PLAY);
    }

    #[test]
    fn a_dropped_pad_pauses_once_and_a_key_resumes_without_reaching_the_title() {
        let mut p = DropPause::default();
        used(&mut p, 0);
        let held = run(&mut p, NONE, 16_000, 1_000_000, PLAY);
        assert_eq!((held.first(), held.last()), (Some(&120_000), Some(&264_000)));
        // The resuming key is kept from the title while held, then let go.
        assert_eq!(p.poll(KEY, 1_000_000, || PAUSED), Act { menu: true, swallow: true, keep: false });
        assert!(p.poll(Seen { key_held: true, ..NONE }, 1_008_000, || PAUSED).swallow);
        let held = run(&mut p, NONE, 1_016_000, 2_000_000, PLAY);
        assert_eq!(held.last(), Some(&1_144_000));
        assert!(!p.poll(NONE, 2_000_000, || PLAY).swallow);
        // Resumed: the next key is the title's.
        assert_eq!(p.poll(KEY, 2_008_000, || PLAY), Act::default());
    }

    #[test]
    fn the_pad_that_went_is_kept_at_rest_through_the_pausing_press() {
        let mut p = DropPause::default();
        used(&mut p, 0);
        let kept: Vec<u64> = (16_000..1_000_000).step_by(8_000).filter(|&t| p.poll(NONE, t, || PLAY).keep).collect();
        // From the drop through Menu (116..266 ms) and its release.
        assert_eq!((kept.first(), kept.last()), (Some(&16_000), Some(&360_000)));
        // No pause, nothing kept.
        let mut p = DropPause::default();
        used(&mut p, 0);
        assert!(!p.poll(NONE, 16_000, || Some(TitleMenus { menu: true, paused: false })).keep);
    }

    #[test]
    fn a_reconnected_pad_resumes_and_another_drop_pauses_again() {
        let mut p = DropPause::default();
        used(&mut p, 0);
        assert!(!run(&mut p, NONE, 16_000, 1_000_000, PLAY).is_empty());
        let held = run(&mut p, PAD, 1_000_000, 1_500_000, PAUSED);
        assert_eq!(held.first(), Some(&1_104_000));
        used(&mut p, 2_000_000);
        assert!(!run(&mut p, NONE, 2_016_000, 2_500_000, PLAY).is_empty());
    }

    #[test]
    fn a_title_menu_is_never_closed() {
        // A menu up as the pad goes: no press at all, keys stay the title's.
        let mut p = DropPause::default();
        used(&mut p, 0);
        let menu = Some(TitleMenus { menu: true, paused: false });
        assert!(run(&mut p, NONE, 16_000, 1_000_000, menu).is_empty());
        assert_eq!(p.poll(KEY, 1_000_000, || menu), Act::default());
        // The pause menu itself up as the pad goes.
        let mut p = DropPause::default();
        used(&mut p, 0);
        assert!(run(&mut p, NONE, 16_000, 1_000_000, PAUSED).is_empty());
        assert_eq!(p.poll(KEY, 1_000_000, || PAUSED), Act::default());
        // A build whose menus are unknown: no pause either.
        let mut p = DropPause::default();
        used(&mut p, 0);
        assert!(run(&mut p, NONE, 16_000, 1_000_000, None).is_empty());
        // Paused, but the pause menu was closed (or never opened): the key
        // is the title's and no Menu press follows.
        let mut p = DropPause::default();
        used(&mut p, 0);
        assert!(!run(&mut p, NONE, 16_000, 2_000_000, PLAY).is_empty());
        assert_eq!(p.poll(KEY, 2_000_000, || PLAY), Act::default());
        assert!(run(&mut p, NONE, 2_008_000, 3_000_000, PLAY).is_empty());
    }

    #[test]
    fn no_pause_when_the_keyboard_was_in_use_or_f10_holds_input() {
        let mut p = DropPause::default();
        used(&mut p, 0);
        p.poll(Seen { key_pressed: true, key_held: true, ..PAD }, 20_000, || PLAY);
        assert!(run(&mut p, NONE, 30_000, 1_000_000, PLAY).is_empty());
        let mut p = DropPause::default();
        used(&mut p, 0);
        assert!(run(&mut p, Seen { blocked: true, ..NONE }, 16_000, 1_000_000, PLAY).is_empty());
        // A pad never used.
        let mut p = DropPause::default();
        p.poll(PAD, 0, || PLAY);
        assert!(run(&mut p, NONE, 8_000, 1_000_000, PLAY).is_empty());
    }

    #[test]
    fn a_key_right_after_the_drop_resumes_after_the_pausing_press() {
        let mut p = DropPause::default();
        used(&mut p, 0);
        p.poll(NONE, 16_000, || PLAY);
        // The pause menu is not up yet: the press is trusted.
        p.poll(KEY, 24_000, || PLAY);
        let held = run(&mut p, NONE, 32_000, 1_000_000, PLAY);
        // Pause held 116..266 ms, then a gap, then the resume.
        assert!(held.contains(&256_000) && !held.contains(&320_000) && held.contains(&368_000));
    }
}
