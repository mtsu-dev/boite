//! Puts records in order.
//!
//! The sort of the standard library is some 8 KB of the program for each type it moves. Here it moves places in the
//! list, which are all of one type, and the records follow once.

use std::cmp::Ordering;

pub fn by_key<T, K: Ord>(records: &mut [T], key: impl Fn(&T) -> K) {
    by(records, |one, other| key(one).cmp(&key(other)));
}

/// Two that are equal stay as they were.
pub fn by<T>(records: &mut [T], order: impl Fn(&T, &T) -> Ordering) {
    let mut places = places(records.len(), &|one, other| order(&records[one], &records[other]));
    for first in 0..places.len() {
        // Each record leaves its place to the one that belongs there, around to the first.
        let mut at = first;
        while places[at] != first {
            let from = std::mem::replace(&mut places[at], at);
            records.swap(at, from);
            at = from;
        }
        places[at] = at;
    }
}

fn places(count: usize, order: &dyn Fn(usize, usize) -> Ordering) -> Vec<usize> {
    let mut places = (0..count).collect::<Vec<_>>();
    places.sort_by(|one, other| order(*one, *other));
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_in_order_and_equals_stay_as_they_were() {
        let words = "nine of them came to the door and none had a key for it".split(' ').collect::<Vec<_>>();
        for count in 0..words.len() {
            let (mut ours, mut theirs) = (words[..count].to_vec(), words[..count].to_vec());
            by_key(&mut ours, |word| word.len());
            theirs.sort_by_key(|word| word.len());
            assert_eq!(ours, theirs);
        }
    }
}
