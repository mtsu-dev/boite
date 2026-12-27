//! What moves by itself in the core and has no event: it is asked again every two seconds, but only while the page that
//! shows it is drawn and its window is in front.

use crate::{
    app::Order,
    ask::Ask,
    facts::Mark,
    form::{Form, hand, keep},
    link::Look,
};
use api::Method;
use egui::{Id, Rect, pos2};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

const EVERY: Duration = Duration::from_secs(2);

/// Says that a person looks at the answer of a method. `last` is asked once nobody does.
pub fn look<M: Method<Params: Clone + Send + Sync + 'static>>(
    form: &mut Form,
    params: M::Params,
    last: Option<M::Params>,
) {
    again::<M>(form, None, (params, last));
}

/// The same of what was asked under a mark.
pub fn look_to<M: Method<Params: Clone + Send + Sync + 'static>>(form: &mut Form, mark: Mark, params: M::Params) {
    again::<M>(form, Some(mark), (params, None));
}

fn again<M: Method<Params: Clone + Send + Sync + 'static>>(
    form: &mut Form,
    mark: Option<Mark>,
    (params, last): (M::Params, Option<M::Params>),
) {
    let facts = &form.view.store.facts;
    // One that the core refused is refused again.
    let is_refused = matches!(mark.map_or_else(|| facts.of::<M>(), |mark| facts.to::<M>(mark)), Some(Err(_)));
    let is_there = form.view.store.connected && !is_refused;
    if !is_there || !form.ui.input(|input| input.focused) {
        return;
    }
    let look = form.ui.data_mut(|data| {
        data.get_temp_mut_or_default::<Arc<Look>>(Id::unique((M::NAME, form.view.seat, mark))).clone()
    });
    look.seen.store(true, Relaxed);
    if !look.runs.load(Relaxed) {
        let ask =
            move |link: &crate::link::Link| link.live::<M>(EVERY, (params.clone(), last.clone()), (look.clone(), mark));
        form.orders.push(Order::Ask(Ask::by(M::NAME, ask)));
    }
}

/// The order that rows were drawn in, and where.
#[derive(Clone)]
struct Rows<K> {
    order: Arc<Vec<K>>,
    place: Rect,
}

/// Draws rows that a new answer sorts again. None moves under a pointer, which may be about to press it.
pub fn rows<T, K: Clone + PartialEq + Send + Sync + 'static>(
    form: &mut Form,
    id: Id,
    all: &mut [T],
    key: impl Fn(&T) -> K,
    mut draw: impl FnMut(&mut Form, &T),
) {
    let before: Option<Rows<K>> = hand(form.ui.ctx(), form.view.store, id);
    if let Some(before) = before.filter(|before| form.ui.rect_contains_pointer(before.place)) {
        stay(all, &before.order, &key);
    }
    let top = form.ui.next_widget_position();
    for one in &*all {
        draw(form, one);
    }
    let end = pos2(form.ui.max_rect().right(), form.ui.next_widget_position().y);
    let order = Arc::new(all.iter().map(key).collect());
    keep(form.ui.ctx(), form.view.store, id, Some(Rows { order, place: Rect::from_min_max(top, end) }));
}

/// Those that were there in the order they had, then the others.
fn stay<T, K: PartialEq>(all: &mut [T], order: &[K], key: impl Fn(&T) -> K) {
    all.sort_by_key(|one| {
        let key = key(one);
        order.iter().position(|had| *had == key).unwrap_or(usize::MAX)
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_was_there_stays_where_it_was() {
        let mut all = ["new", "b", "a"];
        super::stay(&mut all, &["a", "gone", "b"], |one| *one);
        assert_eq!(all, ["a", "b", "new"]);
    }
}
