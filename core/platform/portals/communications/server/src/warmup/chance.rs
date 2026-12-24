//! Chance for the warm-up: which mailbox gets a mail, which language it is written in, whether a mail is answered,
//! and the random tag and code a mail is found by. Nothing here is secret, so the standard library's per-use random
//! hasher is enough.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNT: AtomicU64 = AtomicU64::new(0);
/// Letters and digits without look-alikes.
const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// How long the tag and the code of a mail are.
pub const TAG_LENGTH: usize = 6;

/// A number from 0 to `n - 1`.
pub fn roll(n: u64) -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(COUNT.fetch_add(1, Ordering::Relaxed));
    hasher.finish() % n.max(1)
}

/// One of the items; None for an empty list.
pub fn pick<T>(items: &[T]) -> Option<&T> {
    let at = usize::try_from(roll(items.len() as u64)).ok()?;
    items.get(at)
}

/// Whether something with this chance in a hundred happens.
pub fn percent(chance: i64) -> bool {
    i64::try_from(roll(100)).is_ok_and(|r| r < chance)
}

/// Random letters and digits: what the pool searches its mailboxes for.
pub fn tag() -> String {
    (0..TAG_LENGTH)
        .map(|_| char::from(ALPHABET[usize::try_from(roll(ALPHABET.len() as u64)).unwrap_or(0)]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_six_letters_and_digits_and_differ() {
        let (a, b) = (tag(), tag());
        assert_eq!(a.len(), TAG_LENGTH);
        assert!(a.bytes().all(|c| ALPHABET.contains(&c)));
        assert_ne!(a, b);
    }

    #[test]
    fn chances_hold_at_their_ends() {
        assert!((0..50).all(|_| !percent(0)));
        assert!((0..50).all(|_| percent(100)));
        assert_eq!(pick::<u8>(&[]), None);
        assert_eq!(pick(&[7]), Some(&7));
        let seen: std::collections::HashSet<u64> = (0..300).map(|_| roll(3)).collect();
        assert_eq!(seen.len(), 3);
        assert_eq!(roll(0), 0, "nothing to choose from is the first");
    }
}
