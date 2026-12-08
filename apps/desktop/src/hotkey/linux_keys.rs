//! The pure part of the X11 hotkey backend: key and modifier tables, the grab variants for the
//! lock keys, event matching and auto-repeat filtering. No X11 connection is involved, so the
//! tests run on every host.
//!
//! An X11 key grab matches the modifier state exactly, and Caps Lock and Num Lock are modifiers
//! too. One combination therefore has to be grabbed once per lock state (4 variants); otherwise
//! the hotkey would stop working as soon as Num Lock is on.
// Under test on other hosts only the tests use parts of it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
use super::{Key, Modifiers};

/// Modifier bits of the core protocol (`ModMask`).
pub const SHIFT: u16 = 1;
pub const LOCK: u16 = 1 << 1;
pub const CONTROL: u16 = 1 << 2;
pub const MOD1: u16 = 1 << 3;
pub const MOD2: u16 = 1 << 4;
pub const MOD4: u16 = 1 << 6;

/// Keysyms looked up in the modifier mapping.
pub const KEYSYM_NUM_LOCK: u32 = 0xFF7F;
pub const KEYSYMS_ALT: [u32; 2] = [0xFFE9, 0xFFEA];
pub const KEYSYMS_SUPER: [u32; 2] = [0xFFEB, 0xFFEC];

/// Error numbers reported as `HotkeyError::Other` (X11 has no own error numbers for these).
pub const ERROR_NO_KEY: u32 = 1;
pub const ERROR_REQUEST: u32 = 2;

/// Keysym of `key`; `None` for keys without one. Letters are the lower case keysyms (the key
/// is grabbed by its keycode, so the case does not matter on the keyboard).
pub fn keysym(key: Key) -> Option<u32> {
    match key {
        Key::Space => Some(0x20),
        Key::Char(c @ '0'..='9') => Some(u32::from(c)),
        Key::Char(c @ 'A'..='Z') => Some(u32::from(c.to_ascii_lowercase())),
        Key::Char(_) => None,
        // `XK_F1` is 0xFFBE and the function keys follow without a gap.
        Key::Function(n @ 1..=24) => Some(0xFFBE + u32::from(n) - 1),
        Key::Function(_) => None,
    }
}

/// Keycode that produces `keysym`. `keysyms` is the reply of `GetKeyboardMapping`
/// (`per_keycode` entries per keycode, starting at `min_keycode`). The two columns of the first
/// layout group (plain and shifted) win; a key that only exists in another group is accepted
/// after that, so the hotkey also works while a second layout is active.
pub fn keycode_for(
    keysym: u32,
    min_keycode: u8,
    per_keycode: usize,
    keysyms: &[u32],
) -> Option<u8> {
    if per_keycode == 0 || keysym == 0 {
        return None;
    }
    let find = |columns: std::ops::Range<usize>| {
        keysyms
            .chunks(per_keycode)
            .position(|row| columns.clone().any(|c| row.get(c) == Some(&keysym)))
            .and_then(|index| u8::try_from(usize::from(min_keycode) + index).ok())
    };
    find(0..2.min(per_keycode)).or_else(|| find(0..per_keycode))
}

/// All keycodes that produce one of `wanted` (for the modifier lookup).
pub fn keycodes_for_any(
    wanted: &[u32],
    min_keycode: u8,
    per_keycode: usize,
    keysyms: &[u32],
) -> Vec<u8> {
    if per_keycode == 0 {
        return Vec::new();
    }
    keysyms
        .chunks(per_keycode)
        .enumerate()
        .filter(|(_, row)| row.iter().any(|sym| wanted.contains(sym)))
        .filter_map(|(index, _)| u8::try_from(usize::from(min_keycode) + index).ok())
        .collect()
}

/// Which `Mod1`..`Mod5` bit carries Alt, Super and Num Lock on this keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Masks {
    pub alt: u16,
    pub super_key: u16,
    pub num_lock: u16,
}

impl Default for Masks {
    /// What practically every keyboard layout uses (`Mod1` Alt, `Mod2` Num Lock, `Mod4` Super).
    fn default() -> Self {
        Self {
            alt: MOD1,
            super_key: MOD4,
            num_lock: MOD2,
        }
    }
}

/// The modifier bit (`Mod1`..`Mod5`) that has any of `keycodes` in `mapping` (the keycodes of
/// `GetModifierMapping`, `per_modifier` for each of the 8 modifiers).
fn modifier_bit(mapping: &[u8], per_modifier: usize, keycodes: &[u8]) -> Option<u16> {
    if per_modifier == 0 || keycodes.is_empty() {
        return None;
    }
    mapping
        .chunks(per_modifier)
        .enumerate()
        // Shift, Lock and Control are fixed; only Mod1..Mod5 are assigned by the layout.
        .skip(3)
        .find(|(_, row)| row.iter().any(|code| *code != 0 && keycodes.contains(code)))
        .map(|(index, _)| 1u16 << index)
}

impl Masks {
    /// Reads the three bits from the keyboard and modifier mapping; whatever is not found keeps
    /// its default.
    pub fn from_mappings(
        min_keycode: u8,
        per_keycode: usize,
        keysyms: &[u32],
        per_modifier: usize,
        modifier_mapping: &[u8],
    ) -> Self {
        let find = |wanted: &[u32]| {
            let keycodes = keycodes_for_any(wanted, min_keycode, per_keycode, keysyms);
            modifier_bit(modifier_mapping, per_modifier, &keycodes)
        };
        let default = Self::default();
        Self {
            alt: find(&KEYSYMS_ALT).unwrap_or(default.alt),
            super_key: find(&KEYSYMS_SUPER).unwrap_or(default.super_key),
            num_lock: find(&[KEYSYM_NUM_LOCK]).unwrap_or(default.num_lock),
        }
    }

    /// The modifier bits of `modifiers` on this keyboard.
    pub fn base(&self, modifiers: Modifiers) -> u16 {
        [
            (Modifiers::SHIFT, SHIFT),
            (Modifiers::CTRL, CONTROL),
            (Modifiers::ALT, self.alt),
            (Modifiers::SUPER, self.super_key),
        ]
        .into_iter()
        .filter(|(modifier, _)| modifiers.contains(*modifier))
        .fold(0, |mask, (_, bit)| mask | bit)
    }

    /// Every state the grab has to be registered for: `base` alone and with Caps Lock, Num
    /// Lock and both. No duplicates, whatever the layout assigned.
    pub fn grab_variants(&self, base: u16) -> Vec<u16> {
        let mut variants = Vec::with_capacity(4);
        for extra in [0, LOCK, self.num_lock, LOCK | self.num_lock] {
            let variant = base | extra;
            if !variants.contains(&variant) {
                variants.push(variant);
            }
        }
        variants
    }

    /// True if the modifier `state` of a key event is `base` plus at most the lock keys.
    /// The bits above the modifiers (mouse buttons, keyboard group) are not looked at.
    pub fn state_matches(&self, state: u16, base: u16) -> bool {
        (state & 0xFF) & !(LOCK | self.num_lock) == base
    }
}

/// One active grab: what to look for in incoming key events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grab {
    pub keycode: u8,
    pub base: u16,
    pub masks: Masks,
}

impl Grab {
    pub fn matches(&self, keycode: u8, state: u16) -> bool {
        keycode == self.keycode && self.masks.state_matches(state, self.base)
    }
}

/// Turns a held key into one trigger. With detectable auto-repeat the server sends repeated
/// presses without releases in between (`press` ignores them until the release); without it
/// every repeat is a release followed by a press with the same time stamp, which `press`
/// cannot tell from a new press, so presses closer than [`Self::MIN_GAP_MS`] are dropped too.
#[derive(Debug, Default)]
pub struct RepeatFilter {
    held: bool,
    last_press: Option<u32>,
}

impl RepeatFilter {
    /// Shorter than any deliberate double press, longer than the auto-repeat interval.
    pub const MIN_GAP_MS: u32 = 150;

    /// True if this press (server `time` in ms) is a trigger.
    pub fn press(&mut self, time: u32) -> bool {
        if self.held {
            return false;
        }
        self.held = true;
        let recent = self
            .last_press
            .is_some_and(|last| time.wrapping_sub(last) < Self::MIN_GAP_MS);
        self.last_press = Some(time);
        !recent
    }

    pub fn release(&mut self) {
        self.held = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keyboard with `per` keysyms per keycode starting at keycode 8.
    fn keymap() -> (u8, usize, Vec<u32>) {
        // keycode 8: a/A, 9: space, 10: 1/!, 11: F1, 12: Num_Lock, 13: Alt_L/Meta_L,
        // 14: Super_L, 15: Super_R, 16: (empty), 17: ru layout only: 'b' (0x62) in column 2/3.
        let rows: [[u32; 4]; 10] = [
            [0x61, 0x41, 0, 0],
            [0x20, 0, 0, 0],
            [0x31, 0x21, 0, 0],
            [0xFFBE, 0, 0, 0],
            [0xFF7F, 0, 0, 0],
            [0xFFE9, 0xFFE7, 0, 0],
            [0xFFEB, 0, 0, 0],
            [0xFFEC, 0, 0, 0],
            [0, 0, 0, 0],
            [0xFF0A, 0, 0x62, 0x42],
        ];
        (8, 4, rows.concat())
    }

    #[test]
    fn keysyms_of_the_supported_keys() {
        assert_eq!(keysym(Key::Space), Some(0x20));
        assert_eq!(keysym(Key::Char('A')), Some(0x61));
        assert_eq!(keysym(Key::Char('Z')), Some(0x7A));
        assert_eq!(keysym(Key::Char('0')), Some(0x30));
        assert_eq!(keysym(Key::Char('9')), Some(0x39));
        assert_eq!(keysym(Key::Char('a')), None, "lower case is not a Key");
        assert_eq!(keysym(Key::Char('-')), None);
        assert_eq!(keysym(Key::Function(1)), Some(0xFFBE));
        assert_eq!(keysym(Key::Function(12)), Some(0xFFC9));
        assert_eq!(keysym(Key::Function(24)), Some(0xFFD5));
        assert_eq!(keysym(Key::Function(0)), None);
        assert_eq!(keysym(Key::Function(25)), None);
    }

    #[test]
    fn finds_keycodes_in_the_first_group_before_the_others() {
        let (min, per, map) = keymap();
        assert_eq!(keycode_for(0x20, min, per, &map), Some(9));
        assert_eq!(keycode_for(0x61, min, per, &map), Some(8));
        assert_eq!(keycode_for(0x41, min, per, &map), Some(8), "shifted column");
        assert_eq!(keycode_for(0xFFBE, min, per, &map), Some(11));
        assert_eq!(keycode_for(0x62, min, per, &map), Some(17), "second group");
        assert_eq!(keycode_for(0x7A, min, per, &map), None);
        assert_eq!(keycode_for(0, min, per, &map), None);
        assert_eq!(keycode_for(0x20, min, 0, &map), None);
        assert_eq!(keycode_for(0x20, min, per, &[]), None);
    }

    #[test]
    fn first_group_beats_a_lower_keycode_in_a_later_group() {
        // keycode 8 has 'x' only in group 2, keycode 9 has it in group 1.
        let map = vec![0, 0, 0x78, 0, 0x78, 0, 0, 0];
        assert_eq!(keycode_for(0x78, 8, 4, &map), Some(9));
    }

    #[test]
    fn modifier_bits_come_from_the_mapping_with_defaults_as_fallback() {
        let (min, per, map) = keymap();
        // Modifier mapping: 2 keycodes per modifier. Shift, Lock, Control, Mod1..Mod5.
        let mapping: Vec<u8> = vec![
            0, 0, // shift
            0, 0, // lock
            0, 0, // control
            13, 0, // mod1: Alt_L
            12, 0, // mod2: Num_Lock
            0, 0, // mod3
            14, 15, // mod4: Super_L, Super_R
            0, 0, // mod5
        ];
        assert_eq!(
            Masks::from_mappings(min, per, &map, 2, &mapping),
            Masks {
                alt: MOD1,
                super_key: MOD4,
                num_lock: MOD2
            }
        );
        // A layout with Super on Mod3 and Num Lock on Mod5.
        let odd: Vec<u8> = vec![
            0, 0, 0, 0, 0, 0, 13, 0, // shift..mod1
            0, 0, 14, 0, 0, 0, 12, 0, // mod2 empty, mod3 Super, mod4 empty, mod5 Num_Lock
        ];
        let masks = Masks::from_mappings(min, per, &map, 2, &odd);
        assert_eq!(masks.super_key, 1 << 5);
        assert_eq!(masks.num_lock, 1 << 7);
        assert_eq!(masks.alt, MOD1);
        // Nothing found: defaults.
        assert_eq!(
            Masks::from_mappings(min, per, &map, 2, &[0; 16]),
            Masks::default()
        );
        assert_eq!(
            Masks::from_mappings(min, per, &[], 0, &[]),
            Masks::default()
        );
        // Control is never taken for Alt even if the mapping lists a matching key there.
        let on_control: Vec<u8> = vec![0, 0, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            Masks::from_mappings(min, per, &map, 2, &on_control).alt,
            MOD1
        );
    }

    #[test]
    fn base_mask_combines_the_requested_modifiers() {
        let masks = Masks::default();
        assert_eq!(masks.base(Modifiers::NONE), 0);
        assert_eq!(masks.base(Modifiers::ALT), MOD1);
        assert_eq!(masks.base(Modifiers::SUPER), MOD4);
        assert_eq!(masks.base(Modifiers::CTRL), CONTROL);
        assert_eq!(masks.base(Modifiers::SHIFT), SHIFT);
        assert_eq!(
            masks.base(Modifiers::CTRL | Modifiers::ALT | Modifiers::SUPER | Modifiers::SHIFT),
            SHIFT | CONTROL | MOD1 | MOD4
        );
        let odd = Masks {
            super_key: 1 << 5,
            ..Masks::default()
        };
        assert_eq!(odd.base(Modifiers::SUPER | Modifiers::ALT), (1 << 5) | MOD1);
    }

    #[test]
    fn grab_variants_cover_every_lock_state_once() {
        let masks = Masks::default();
        let base = masks.base(Modifiers::SUPER);
        assert_eq!(
            masks.grab_variants(base),
            [MOD4, MOD4 | LOCK, MOD4 | MOD2, MOD4 | LOCK | MOD2]
        );
        assert_eq!(masks.grab_variants(0), [0, LOCK, MOD2, LOCK | MOD2]);
        // A layout without a Num Lock modifier mapped to a real bit never duplicates.
        let degenerate = Masks {
            num_lock: 0,
            ..Masks::default()
        };
        assert_eq!(degenerate.grab_variants(MOD1), [MOD1, MOD1 | LOCK]);
        // Num Lock on the Caps Lock bit (broken layout): still two distinct variants.
        let same = Masks {
            num_lock: LOCK,
            ..Masks::default()
        };
        assert_eq!(same.grab_variants(MOD1), [MOD1, MOD1 | LOCK]);
    }

    #[test]
    fn events_match_with_any_lock_state_but_not_with_other_modifiers() {
        let masks = Masks::default();
        let grab = Grab {
            keycode: 9,
            base: MOD4,
            masks,
        };
        for state in [MOD4, MOD4 | LOCK, MOD4 | MOD2, MOD4 | LOCK | MOD2] {
            assert!(grab.matches(9, state), "{state:#x}");
        }
        // Mouse button bits and the keyboard group above bit 7 do not count.
        assert!(grab.matches(9, MOD4 | 0x100 | 0x2000));
        assert!(!grab.matches(10, MOD4), "other key");
        assert!(!grab.matches(9, 0), "no modifier");
        assert!(!grab.matches(9, MOD4 | SHIFT), "extra Shift");
        assert!(!grab.matches(9, MOD4 | MOD1), "extra Alt");
        assert!(!grab.matches(9, MOD1), "other modifier");
        let plain = Grab {
            keycode: 9,
            base: 0,
            masks,
        };
        assert!(plain.matches(9, MOD2));
        assert!(!plain.matches(9, CONTROL));
    }

    #[test]
    fn a_held_key_triggers_once() {
        let mut filter = RepeatFilter::default();
        assert!(filter.press(1000));
        assert!(!filter.press(1030), "auto-repeat without release");
        assert!(!filter.press(1060));
        filter.release();
        assert!(filter.press(2000), "a new press after a release");
    }

    #[test]
    fn repeat_as_release_press_pairs_is_dropped_by_time() {
        let mut filter = RepeatFilter::default();
        assert!(filter.press(1000));
        for t in [1040, 1080, 1120] {
            filter.release();
            assert!(!filter.press(t), "repeat at {t}");
        }
        filter.release();
        assert!(
            filter.press(1400),
            "a deliberate second press after the gap"
        );
    }

    #[test]
    fn the_clock_wrapping_around_does_not_swallow_a_press() {
        let mut filter = RepeatFilter::default();
        assert!(filter.press(u32::MAX - 10));
        filter.release();
        assert!(!filter.press(20), "about 30 ms later, across the wrap");
        filter.release();
        assert!(filter.press(1000));
    }
}
