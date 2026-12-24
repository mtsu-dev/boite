//! Where a person is in a conversation, and which items are then in view.

/// Where a person is in the conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Place {
    /// At the end, and staying there as it grows.
    #[default]
    End,
    /// This item has its top there, from the top of the view.
    At(usize, f32),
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
    // Twice at most: a place past the end starts again from the end.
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
        let short = view - bottom;
        if next == count && short >= 0.0 && !(item == 0 && top >= 0.0) {
            if short > 0.0 {
                (item, top) = (last, view - height(last));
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
    fn it_stops_at_both_ends_and_comes_back_to_the_last() {
        let mut place = Place::End;
        assert_eq!(seen(&mut place, 500.0, &[80.0, 90.0])[0], (0, 0.0));
        assert_eq!(seen(&mut place, -500.0, &[80.0, 90.0]), [(0, -70.0), (1, 10.0)]);
        assert_eq!(place, Place::End);
        assert_eq!(seen(&mut place, 5.0, &[20.0, 30.0]), [(0, 0.0), (1, 20.0)], "what fits starts at the top");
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
