//! Where a person is in a conversation, and which items are then in view.

use crate::theme::FRAME_GAP;

/// Where a person is in the conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Place {
    /// At the end, and staying there as it grows.
    #[default]
    End,
    /// This item has its top there, from the top of the view.
    At(usize, f32),
}

/// The item at the top of those in view. Whoever went to one has a little of what is before it over it.
pub(super) fn top(seen: &[(usize, f32)]) -> usize {
    let above = seen.iter().take_while(|(_, top)| *top < FRAME_GAP + 1.0).last();
    above.or(seen.first()).map_or(0, |(item, _)| *item)
}

/// Which items are in view, and where their tops are. `place` moves by `moved` and stays within what there is.
pub(super) fn arrange(
    place: &mut Place,
    moved: f32,
    count: usize,
    view: f32,
    mut height: impl FnMut(usize) -> f32,
) -> Vec<(usize, f32)> {
    let last = count - 1;
    let (mut item, mut top) = match *place {
        Place::End if moved <= 0.0 => (last, view - height(last)),
        Place::End => (last, view - height(last) + moved),
        Place::At(item, top) => (item.min(last), top + moved),
    };
    // A place past the end starts again from the end. Once, as sums of heights that are no whole pixels never quite
    // come back to where they began.
    let mut is_from_end = *place == Place::End && moved <= 0.0;
    loop {
        while top > 0.0 && item > 0 {
            item -= 1;
            top -= height(item);
        }
        if item == 0 && top > 0.0 {
            top = 0.0;
        }
        let (mut seen, mut next, mut bottom) = (Vec::new(), item, top);
        while next < count && bottom < view {
            let size = height(next);
            if bottom + size > 0.0 {
                seen.push((next, bottom));
            }
            bottom += size;
            next += 1;
        }
        // Less than what anybody sees is a sum that did not come out even.
        let short = if (view - bottom).abs() < 0.01 { 0.0 } else { view - bottom };
        if next == count && short >= 0.0 && !(item == 0 && top >= 0.0) {
            if short > 0.0 && !is_from_end {
                (item, top, is_from_end) = (last, view - height(last), true);
                continue;
            }
            *place = Place::End;
        } else if next == count && short >= 0.0 {
            // Everything fits: there is no other place than the end.
            *place = Place::End;
        } else if let Some((first, top)) = seen.first() {
            *place = Place::At(*first, *top);
        }
        return seen;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(place: &mut Place, moved: f32, heights: &[f32]) -> Vec<(usize, f32)> {
        arrange(place, moved, heights.len(), 100.0, |item| heights[item])
    }

    #[test]
    fn it_stays_at_the_end_as_the_last_message_grows() {
        let mut place = Place::End;
        assert_eq!(seen(&mut place, 0.0, &[80.0, 60.0]), [(0, -40.0), (1, 40.0)]);
        assert_eq!(seen(&mut place, 0.0, &[80.0, 90.0]), [(0, -70.0), (1, 10.0)]);
        assert_eq!(place, Place::End);
    }

    #[test]
    fn a_person_who_scrolled_up_is_not_moved_by_what_comes() {
        let mut place = Place::End;
        assert_eq!(seen(&mut place, 30.0, &[80.0, 90.0]), [(0, -40.0), (1, 40.0)]);
        assert_eq!(seen(&mut place, 0.0, &[80.0, 900.0]), [(0, -40.0), (1, 40.0)], "an answer grew");
        let Place::At(item, top) = place else { panic!("not at the end") };
        place = Place::At(item + 2, top);
        let older = seen(&mut place, 0.0, &[50.0, 50.0, 80.0, 900.0]);
        assert_eq!(older, [(2, -40.0), (3, 40.0)], "older messages came");
    }

    #[test]
    fn who_went_to_a_message_reads_that_one() {
        for item in 0..4 {
            let all = seen(&mut Place::At(item, FRAME_GAP), 0.0, &[60.0, 60.0, 60.0, 60.0, 900.0]);
            assert_eq!(top(&all), item, "{all:?}");
        }
        assert_eq!(top(&seen(&mut Place::At(1, 30.0), 0.0, &[60.0, 60.0, 900.0])), 0);
    }

    #[test]
    fn it_stops_at_both_ends_and_comes_back_to_the_last() {
        let mut place = Place::End;
        assert_eq!(seen(&mut place, 500.0, &[80.0, 90.0])[0], (0, 0.0));
        assert_eq!(seen(&mut place, -500.0, &[80.0, 90.0]), [(0, -70.0), (1, 10.0)]);
        assert_eq!(place, Place::End);
        assert_eq!(seen(&mut place, 5.0, &[20.0, 30.0]), [(0, 0.0), (1, 20.0)], "what fits starts at the top");
        assert_eq!(place, Place::End);
    }

    #[test]
    fn it_comes_to_an_end_whatever_the_heights() {
        let mut place = Place::End;
        for step in 1..2000_u16 {
            let heights = [80.3, 33.3, 9.1, 11.3].map(|height| height + f32::from(step) / 700.0);
            let mut measured = 0;
            for moved in [0.0, 3.3, -500.0] {
                let all = arrange(&mut place, moved, 4, 100.0, |item| {
                    measured += 1;
                    assert!(measured < 60, "it turns in circles at {heights:?}");
                    heights[item]
                });
                let (last, top) = *all.last().unwrap();
                let short = 100.0 - top - heights[last];
                assert!(moved > 0.0 || last == 3 && short.abs() < 0.001, "it is {short} from the end");
            }
        }
    }

    #[test]
    fn a_sum_that_is_a_hair_too_long_is_still_the_end() {
        let heights = [332.449, 24.203_186, 198.653_46, 95.411, 88.974_525, 47.387_833, 30.0];
        let mut place = Place::End;
        arrange(&mut place, 0.0, heights.len(), 520.0, |item| heights[item]);
        assert_eq!(place, Place::End);
    }

    #[test]
    fn only_what_is_in_view_is_measured() {
        let mut measured = 0;
        arrange(&mut Place::End, 0.0, 10_000, 100.0, |_| {
            measured += 1;
            50.0
        });
        assert!(measured < 10, "{measured}");
    }
}
