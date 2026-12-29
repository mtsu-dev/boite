//! What a person has in hand on a page: what is open, chosen or sent. It goes with what the core said for the page.

use crate::store::Store;
use egui::{Context, Id};

/// As the last frame left it, or nothing when the page was left since, or shows another machine.
pub fn hand<T: Clone + Default + Send + Sync + 'static>(ctx: &Context, store: &Store, id: Id) -> T {
    let kept = ctx.data(|data| data.get_temp::<(String, u64, T)>(id));
    // What was in hand before the machine said its name is of the one that says it.
    let is_same = |core: &str| core.is_empty() || core == store.core;
    let kept = kept.filter(|(core, age, _)| is_same(core) && *age == store.facts.age);
    kept.map(|(.., hand)| hand).unwrap_or_default()
}

pub fn keep<T: Clone + Send + Sync + 'static>(ctx: &Context, store: &Store, id: Id, hand: T) {
    ctx.data_mut(|data| data.insert_temp(id, (store.core.clone(), store.facts.age, hand)));
}

#[cfg(test)]
mod tests {
    use super::{hand, keep};
    use crate::store::Store;
    use egui::{Context, Id};

    #[test]
    fn what_is_in_hand_stays_with_its_machine() {
        let (ctx, id) = (Context::default(), Id::unique("a page"));
        let [here, there] = ["here", "there"].map(|core| Store { core: core.into(), ..Store::default() });
        assert_eq!(here.facts.age, there.facts.age);
        keep(&ctx, &here, id, 7);
        assert_eq!((hand::<i32>(&ctx, &here, id), hand::<i32>(&ctx, &there, id)), (7, 0));
    }

    #[test]
    fn what_is_in_hand_before_the_machine_says_its_name_stays() {
        let (ctx, id) = (Context::default(), Id::unique("a page"));
        keep(&ctx, &Store::default(), id, 7);
        assert_eq!(hand::<i32>(&ctx, &Store { core: "here".into(), ..Store::default() }, id), 7);
    }
}
