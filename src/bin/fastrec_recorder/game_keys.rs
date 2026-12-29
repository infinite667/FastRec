//! The hotkeys inside games. Some games, League of Legends for one, switch off
//! the registered hotkeys of other programs while they are in front. So
//! while a game is, our own hotkeys are looked at as well, and no other key.

use fastrec::log;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::hotkeys::Registered;

/// The timer of the tray window.
pub(super) const KEYS_TIMER: usize = 2;
/// Shorter than any press.
const LOOK_EVERY_MS: u32 = 30;

/// What Windows says about a key.
#[derive(Clone, Copy, Default)]
struct Key {
    down: bool,
    /// It went down since the last look, maybe up again too.
    was_pressed: bool,
}

#[derive(Default)]
pub(super) struct GameKeys {
    keys: Vec<Registered>,
    /// The keys that were down at the last look.
    held: Vec<u32>,
    /// A key that is down when the game comes to the front was not meant for us.
    looked_before: bool,
}

impl GameKeys {
    pub(super) const fn new() -> Self {
        Self { keys: Vec::new(), held: Vec::new(), looked_before: false }
    }

    /// Looks at these keys from now on, or at none.
    ///
    /// # Safety
    /// Must run on the thread of `hwnd`.
    pub(super) unsafe fn watch(&mut self, hwnd: HWND, keys: Vec<Registered>) {
        *self = Self { keys, ..Self::new() };
        // SAFETY: the timer belongs to the window, whose thread this is.
        unsafe {
            if self.keys.is_empty() {
                let _ = KillTimer(hwnd, KEYS_TIMER);
            } else if SetTimer(hwnd, KEYS_TIMER, LOOK_EVERY_MS, None) == 0 {
                log::warn("hotkeys", "they can't be looked at in games");
            }
        }
    }

    /// Windows told about this one itself.
    pub(super) fn told(&mut self, id: i32) {
        if let Some((_, _, vk)) = self.keys.iter().find(|(known, ..)| *known == id) {
            if !self.held.contains(vk) {
                self.held.push(*vk);
            }
        }
    }

    /// The hotkeys that were pressed since the last look.
    pub(super) fn look(&mut self) -> Vec<i32> {
        self.pressed(|vk| {
            // SAFETY: takes a number and only asks.
            let state = unsafe { GetAsyncKeyState(vk as i32) };
            Key { down: state < 0, was_pressed: state & 1 != 0 }
        })
    }

    fn pressed(&mut self, ask: impl Fn(u32) -> Key) -> Vec<i32> {
        let mut vks: Vec<u32> = self.keys.iter().map(|(_, _, vk)| *vk).collect();
        vks.sort_unstable();
        vks.dedup();
        let looked_before = std::mem::replace(&mut self.looked_before, true);
        let mut pressed = Vec::new();
        for vk in vks {
            let key = ask(vk);
            let was_held = self.held.contains(&vk);
            self.held.retain(|held| *held != vk);
            if key.down {
                self.held.push(vk);
            }
            if looked_before && !was_held && (key.down || key.was_pressed) {
                let with = modifiers(&ask);
                let meant = |(_, mods, k): &&Registered| *k == vk && Some(mods & !MOD_NOREPEAT.0) == with;
                pressed.extend(self.keys.iter().find(meant).map(|(id, ..)| *id));
            }
        }
        pressed
    }
}

/// Which of Ctrl, Alt and Shift are held. `None` with the Windows key, whose
/// combinations are not ours.
fn modifiers(ask: &impl Fn(u32) -> Key) -> Option<u32> {
    if [VK_LWIN, VK_RWIN].iter().any(|key| ask(u32::from(key.0)).down) {
        return None;
    }
    let all = [(MOD_SHIFT, VK_SHIFT), (MOD_CONTROL, VK_CONTROL), (MOD_ALT, VK_MENU)];
    Some(all.iter().filter(|(_, key)| ask(u32::from(key.0)).down).fold(0, |mods, (bit, _)| mods | bit.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUS: u32 = 0x6D;
    const F8: u32 = 0x77;
    const SHIFT: u32 = VK_SHIFT.0 as u32;
    const WIN: u32 = VK_LWIN.0 as u32;

    fn keys() -> GameKeys {
        let alone = MOD_NOREPEAT.0;
        GameKeys { keys: vec![(1, alone, MINUS), (2, alone, F8), (102, alone | MOD_SHIFT.0, F8)], ..GameKeys::new() }
    }

    fn look(keys: &mut GameKeys, down: &[u32]) -> Vec<i32> {
        keys.pressed(|vk| Key { down: down.contains(&vk), was_pressed: false })
    }

    #[test]
    fn a_press_counts_once_however_long_it_is_held() {
        let mut keys = keys();
        assert!(look(&mut keys, &[]).is_empty());
        assert_eq!(look(&mut keys, &[MINUS]), [1]);
        assert!(look(&mut keys, &[MINUS]).is_empty());
        assert!(look(&mut keys, &[]).is_empty());
        assert_eq!(look(&mut keys, &[MINUS]), [1]);
    }

    #[test]
    fn a_tap_between_two_looks_counts() {
        let mut keys = keys();
        let tap = |vk| Key { down: false, was_pressed: vk == MINUS };
        assert!(keys.pressed(tap).is_empty(), "before the game came to the front");
        assert_eq!(keys.pressed(tap), [1]);
        // The keyboard repeats a held key: letting go of it is no new press.
        assert_eq!(look(&mut keys, &[MINUS]), [1]);
        assert!(keys.pressed(tap).is_empty());
    }

    #[test]
    fn a_key_that_was_already_down_does_not_count() {
        let mut keys = keys();
        assert!(look(&mut keys, &[MINUS]).is_empty());
        assert!(look(&mut keys, &[MINUS]).is_empty());
    }

    #[test]
    fn what_windows_told_is_not_done_twice() {
        let mut keys = keys();
        look(&mut keys, &[]);
        keys.told(1);
        assert!(look(&mut keys, &[MINUS]).is_empty());
        look(&mut keys, &[]);
        assert_eq!(look(&mut keys, &[MINUS]), [1], "the next press, not told");
    }

    #[test]
    fn held_keys_decide_which_hotkey_it_is() {
        let mut keys = keys();
        for (held, expected) in [(vec![F8], vec![2]), (vec![F8, SHIFT], vec![102]), (vec![MINUS, SHIFT], vec![]), (vec![F8, WIN], vec![])] {
            look(&mut keys, &[]);
            assert_eq!(look(&mut keys, &held), expected, "{held:?}");
        }
    }

    #[test]
    fn only_our_own_keys_are_looked_at() {
        let mut keys = keys();
        let asked = std::cell::RefCell::new(Vec::new());
        for _ in 0..2 {
            keys.pressed(|vk| {
                asked.borrow_mut().push(vk);
                Key::default()
            });
        }
        assert_eq!(*asked.borrow(), [MINUS, F8, MINUS, F8]);
    }
}
