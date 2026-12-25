//! Surprise me: two or three effects that go with each other and with what is worn.

use super::{EffectInfo, Group};
use crate::model::{Piece, Stack};
use open_camera_effect_core::pack2::Layer;
use open_camera_render::Library;

/// Words that name a colour or its warmth; effects that share one suit each other.
const COLOURS: [&str; 15] = [
    "red", "orange", "yellow", "gold", "green", "blue", "purple", "pink", "brown", "black",
    "white", "silver", "grey", "warm", "cool",
];

/// Only one of a slot is ever on: so never two hats, two rooms or two colour washes.
fn slot(group: Group) -> u8 {
    match group {
        Group::Head => 0,
        Group::Face => 1,
        Group::Room => 2,
        Group::Colour | Group::Style => 3,
        Group::Shape => 4,
    }
}

fn colours(e: &EffectInfo) -> impl Iterator<Item = &str> {
    e.tags
        .iter()
        .flat_map(|t| t.split(' '))
        .filter(|w| COLOURS.contains(w))
}

/// Green screens are for another program to key out, and a name tag or card says something:
/// neither comes by surprise.
fn suits(library: &Library, id: &str) -> bool {
    id != "green-room"
        && library.get(id).is_some_and(|e| {
            !e.layers
                .iter()
                .any(|l| l.on_screen() || matches!(l, Layer::BackgroundColor { .. }))
        })
}

/// Sparkles, bubbles and the like: any number of them go together.
fn particles(library: &Library, id: &str) -> bool {
    library.get(id).is_some_and(|e| {
        e.layers
            .iter()
            .all(|l| matches!(l, Layer::Particles { .. }))
    })
}

/// Two or three effects, and nothing worn is taken off.
pub fn pick(catalog: &[EffectInfo], library: &Library, worn: &Stack, seed: u64) -> Vec<Piece> {
    let mut state = seed | 1;
    let mut random = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n.max(1) as u64) as usize
    };
    let worn: Vec<&EffectInfo> = worn
        .0
        .iter()
        .filter_map(|p| catalog.iter().find(|e| e.id == p.effect))
        .collect();
    let mut taken: Vec<u8> = worn.iter().map(|e| slot(e.group)).collect();
    let mut liked: Vec<&str> = worn.iter().flat_map(|e| colours(e)).collect();
    let pool: Vec<&EffectInfo> = catalog.iter().filter(|e| suits(library, &e.id)).collect();
    let mut chosen = Vec::new();
    for _ in 0..2 + random(2) {
        let free: Vec<&&EffectInfo> = pool
            .iter()
            .filter(|e| !taken.contains(&slot(e.group)))
            .collect();
        let shared: Vec<&&EffectInfo> = free
            .iter()
            .copied()
            .filter(|e| colours(e).any(|c| liked.contains(&c)))
            .collect();
        // A pair by colour most of the time, anything that fits now and then.
        let from = if shared.is_empty() || random(4) == 0 {
            &free
        } else {
            &shared
        };
        let Some(e) = from.get(random(from.len())) else {
            break;
        };
        taken.push(slot(e.group));
        liked.extend(colours(e));
        chosen.push(Piece::new(&e.id));
    }
    // Most kinds are worn already: more of what does not clash, never a second hat or room.
    let fillers: [&dyn Fn(&EffectInfo) -> bool; 3] = [
        &|e| particles(library, &e.id),
        &|e| e.group == Group::Style,
        &|e| e.group == Group::Colour,
    ];
    for fits in fillers {
        while chosen.len() < 2 {
            let left: Vec<&&EffectInfo> = pool
                .iter()
                .filter(|e| fits(e))
                .filter(|e| !worn.iter().any(|w| w.id == e.id))
                .filter(|e| !chosen.iter().any(|c: &Piece| c.effect == e.id))
                .collect();
            let Some(e) = left.get(random(left.len())) else {
                break;
            };
            chosen.push(Piece::new(&e.id));
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surprise_fits_what_is_worn() {
        let library = Library::builtin();
        let catalog = crate::engine::local::catalog(&library);
        let group = |id: &str| catalog.iter().find(|e| e.id == id).unwrap().group;
        let mut worn = Stack::default();
        worn.add(Piece::new("top-hat"));
        for seed in 0..500 {
            let got = pick(&catalog, &library, &worn, seed * 7919);
            assert!((2..=3).contains(&got.len()), "{seed}: {}", got.len());
            let mut slots = vec![slot(group("top-hat"))];
            for p in &got {
                assert!(p.effect != "green-room" && p.effect != "solid-colour");
                assert_ne!(p.effect, "top-hat");
                slots.push(slot(group(&p.effect)));
            }
            let all = slots.len();
            slots.sort_unstable();
            slots.dedup();
            assert_eq!(slots.len(), all, "{seed}: two of one kind");
        }
        assert_eq!(
            pick(&catalog, &library, &worn, 5),
            pick(&catalog, &library, &worn, 5)
        );
    }

    #[test]
    fn it_is_always_two_or_three_however_much_is_worn() {
        let library = Library::builtin();
        let catalog = crate::engine::local::catalog(&library);
        // Nothing, one of every kind, then every n-th effect there is.
        let mut stacks = vec![Stack::default()];
        let mut full = Stack::default();
        for group in Group::ALL {
            let first = catalog.iter().find(|e| e.group == group).unwrap();
            full.add(Piece::new(&first.id));
        }
        stacks.push(full);
        for step in 2..9 {
            let mut some = Stack::default();
            for e in catalog.iter().step_by(step) {
                some.add(Piece::new(&e.id));
            }
            stacks.push(some);
        }
        for (n, worn) in stacks.iter().enumerate() {
            let kinds: Vec<Group> = catalog
                .iter()
                .filter(|e| worn.position(&e.id).is_some())
                .map(|e| e.group)
                .collect();
            for seed in 0..300 {
                let got = pick(&catalog, &library, worn, seed * 104_729);
                assert!((2..=3).contains(&got.len()), "stack {n}, {seed}: {got:?}");
                for p in &got {
                    let group = catalog.iter().find(|e| e.id == p.effect).unwrap().group;
                    assert!(worn.position(&p.effect).is_none(), "{}", p.effect);
                    for only in [Group::Head, Group::Room] {
                        assert!(group != only || !kinds.contains(&only), "{}", p.effect);
                    }
                }
                assert_ne!(got[0].effect, got[1].effect);
            }
        }
    }
}
