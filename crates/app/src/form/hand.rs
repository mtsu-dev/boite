//! What a person has in hand on a page: what is open, chosen or sent. It goes with what the core said for the page.

use crate::store::Store;
use egui::{Context, Id};

/// As the last frame left it, or nothing when the page was left since.
pub fn hand<T: Clone + Default + Send + Sync + 'static>(ctx: &Context, store: &Store, id: Id) -> T {
    let kept = ctx.data(|data| data.get_temp::<(u64, T)>(id));
    kept.filter(|(age, _)| *age == store.facts.age).map(|(_, hand)| hand).unwrap_or_default()
}

pub fn keep<T: Clone + Send + Sync + 'static>(ctx: &Context, store: &Store, id: Id, hand: T) {
    ctx.data_mut(|data| data.insert_temp(id, (store.facts.age, hand)));
}
