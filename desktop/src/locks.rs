//! Caps, Num and Scroll Lock follow the keyboard of whoever is watching.
use std::collections::BTreeSet;

/// Set 1 codes, in the order of the bits in the packet.
pub const SCANS: [u8; 3] = [0x3a, 0x45, 0x46];

/// Which of the keys to press so that the locks in `mask` end as in `wanted`. `on` is how they
/// are now. One that is being held is left alone: letting go of it here would cut the person's press.
pub fn taps(mask: u8, wanted: u8, on: u8, held: &BTreeSet<u8>) -> Vec<usize> {
    (0..SCANS.len())
        .filter(|&i| mask & (wanted ^ on) & (1 << i) != 0)
        // Windows calls Num Lock an extended key, so a viewer there sends it with E0.
        .filter(|&i| !held.contains(&SCANS[i]) && !(i == 1 && held.contains(&0xc5)))
        .collect()
}

#[test]
fn only_the_locks_that_differ_are_pressed() {
    let none = BTreeSet::new();
    for (mask, wanted, on, expected) in [
        (0, 7, 0, &[][..]),
        (7, 0, 0, &[]),
        (7, 7, 7, &[]),
        (7, 7, 0, &[0, 1, 2]),
        (7, 0, 7, &[0, 1, 2]),
        (1, 1, 0, &[0]),
        // What is outside the mask stays, whatever the packet says about it.
        (1, 6, 0, &[]),
        (1, 0, 7, &[0]),
        (2, 2, 5, &[1]),
        (0xf8, 0xff, 0, &[]),
    ] {
        assert_eq!(
            taps(mask, wanted, on, &none),
            expected,
            "{mask} {wanted} {on}"
        );
    }
}

#[test]
fn a_lock_key_being_held_is_left_alone() {
    let held = |code| BTreeSet::from([0x1e, code]);
    assert_eq!(taps(7, 7, 0, &held(0x3a)), [1, 2]);
    assert_eq!(taps(7, 7, 0, &held(0x45)), [0, 2]);
    assert_eq!(taps(7, 7, 0, &held(0xc5)), [0, 2]);
    assert_eq!(taps(7, 7, 0, &held(0x46)), [0, 1]);
    // Break shares the number of Scroll Lock.
    assert_eq!(taps(7, 7, 0, &held(0xc6)), [0, 1, 2]);
}
