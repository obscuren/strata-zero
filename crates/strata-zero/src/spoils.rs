//! What downing a foe pays (#39): XP by its kind and the security around it, and a chance
//! to drop one thing from its kind's loot table on the tile it fell on. Spec
//! `docs/superpowers/specs/2026-11-30-loot-and-xp-design.md`.

use crate::app::AppState;
use crate::containers::loot::{self, Band, FoeKind, Source, TableKey, Tables};
use crate::containers::state::Loot;
use citygen::rng::hash64;
use citygen::{IceGrade, Place};
use game::{ItemId, Stack};

/// Salt for a foe's drop roll.
const DROP_SALT: u64 = 0xD20_9ED;

/// The kind of foe `i` is, for its drop: None for ICE and a dummy, which drop nothing.
pub fn kind_of(f: &crate::foes::Foe) -> Option<FoeKind> {
    if f.inert || f.ice.is_some() {
        None
    } else if f.turret.is_some() {
        Some(FoeKind::Turret)
    } else if f.post.is_some() {
        Some(FoeKind::Guard)
    } else {
        Some(FoeKind::Goon)
    }
}

/// The building a foe stands in, on a floor.
fn building_of(f: &crate::foes::Foe) -> Option<citygen::BuildingId> {
    match f.place {
        Place::Floor { building, .. } => Some(building),
        _ => None,
    }
}

/// The security that governs foe `i`: its building's, 0 out on a stratum.
fn security_of(st: &AppState, i: usize) -> u8 {
    st.foes
        .get(i)
        .and_then(building_of)
        .map_or(0, |b| crate::sitenet::security(st, b))
}

/// The XP downing foe `i` pays.
pub fn xp_for(st: &AppState, i: usize) -> u32 {
    let Some(f) = st.foes.get(i) else {
        return 0;
    };
    let xp = Tables::shipped().xp;
    let by_band = |(lo, mid, hi): (u32, u32, u32)| match loot::band(security_of(st, i)) {
        Band::Low => lo,
        Band::Mid => mid,
        Band::High => hi,
    };
    if f.inert {
        return 0;
    }
    if let Some(ice) = f.ice.as_ref() {
        return match ice.grade {
            IceGrade::White => xp.ice.0,
            IceGrade::Grey => xp.ice.1,
            IceGrade::Black => xp.ice.2,
        };
    }
    match kind_of(f) {
        Some(FoeKind::Turret) => by_band(xp.turret),
        Some(FoeKind::Guard) => by_band(xp.guard),
        Some(FoeKind::Goon) => xp.goon,
        None => 0,
    }
}

/// The seed foe `i`'s drop rolls from: its copy's when it stands in one, else the city's,
/// and its index. The same foe drops the same way every time.
fn drop_seed(st: &AppState, i: usize) -> u64 {
    let copy = (st.foes.get(i).and_then(building_of))
        .and_then(|b| st.interiors.copy(b).filter(|c| c.live))
        .map(|c| c.inputs.seed);
    let base = copy.unwrap_or_else(|| crate::containers::city_seed(st));
    hash64(hash64(base, DROP_SALT), i as u64)
}

/// What foe `i` drops: rolled from its kind's table, nothing at all most times; pure.
pub fn drop_of(st: &AppState, i: usize) -> Vec<Loot> {
    let Some(f) = st.foes.get(i) else {
        return Vec::new();
    };
    let Some(kind) = kind_of(f) else {
        return Vec::new();
    };
    let site = building_of(f)
        .and_then(|b| st.interiors.plan_of(b))
        .and_then(|p| p.venue.as_deref())
        .map_or("plain", |v| v.type_id.as_str());
    let key = TableKey {
        source: Source::Foe(kind),
        site,
        deeper: None,
    };
    loot::roll(
        Tables::shipped(),
        &st.content,
        crate::containers::city_seed(st),
        &key,
        security_of(st, i),
        drop_seed(st, i),
    )
}

/// Puts a line of loot on the ground at `place`, `at`: money as a credchip with its sum,
/// a per-copy item a copy each.
pub fn lay(st: &mut AppState, place: Place, at: citygen::Pos, l: Loot) {
    let chip = |st: &mut AppState, item: &str, credits: u32| {
        let id = ItemId::new(item);
        let mut copy = st.character.new_copy(&st.content, &id);
        copy.credits = credits;
        Stack {
            item: id,
            qty: 1,
            copy: Some(copy),
        }
    };
    let stack = match l {
        Loot::Cash(n) => chip(st, "credchip", n),
        Loot::Chip { credits, locked } => chip(
            st,
            if locked {
                "credchip_locked"
            } else {
                "credchip"
            },
            credits,
        ),
        Loot::BlackChip(n) => chip(st, "credchip_black", n),
        Loot::Item { item, qty } => {
            let per_copy = st.content.item(&item).is_some_and(|x| x.per_copy());
            if per_copy {
                for _ in 0..qty {
                    let copy = st.character.new_copy(&st.content, &item);
                    st.ground.put(
                        place,
                        at,
                        Stack {
                            item: item.clone(),
                            qty: 1,
                            copy: Some(copy),
                        },
                    );
                }
                return;
            }
            Stack::new(item, qty)
        }
        Loot::Stack(s) => s,
        // A foe carries no card from a table; its own zone card drops apart.
        Loot::Card(_) => return,
    };
    st.ground.put(place, at, stack);
}

/// Foe `i` has just gone down by your hand: the XP it pays, given (the level lines follow
/// the caller's line), and what it drops, laid where it fell. Returns the XP.
pub fn downed(st: &mut AppState, i: usize) -> u32 {
    let xp = xp_for(st, i);
    for l in drop_of(st, i) {
        let (place, at) = (st.foes[i].place, st.foes[i].pos);
        lay(st, place, at, l);
    }
    xp
}

/// The line a down foe's log line ends with: ` · +30 xp`, or nothing.
pub fn xp_suffix(xp: u32) -> String {
    if xp == 0 {
        String::new()
    } else {
        format!(" · +{xp} xp")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foes::Foe;
    use crate::guards::testutil::{logged, ward};
    use citygen::{Pos, StratumKind};

    const STREET: Place = Place::Stratum(StratumKind::Street);

    #[test]
    fn kinds_by_what_the_foe_is() {
        let goon = Foe::goon(STREET, Pos::new(1, 1));
        assert_eq!(kind_of(&goon), Some(FoeKind::Goon));
        assert_eq!(kind_of(&Foe::dummy(STREET, Pos::new(1, 1))), None);
        let ice = crate::grid::piece(
            IceGrade::Grey,
            crate::grid::Role::Sentinel {
                beat: Vec::new(),
                step: 0,
                forward: true,
            },
            crate::owners::Owner::District(citygen::DistrictId(0)),
            Pos::new(1, 1),
        );
        assert_eq!(kind_of(&ice), None);
    }

    #[test]
    fn a_goon_down_pays_its_xp_once() {
        let mut st = crate::foes::testutil::lot(Pos::new(8, 8));
        let xp = Tables::shipped().xp.goon;
        crate::combat::wound_foe(&mut st, 0, 255);
        assert!(logged(&st, &format!("goon down · +{xp} xp")));
        assert_eq!(st.character.xp, xp);
        crate::combat::wound_foe(&mut st, 0, 255);
        assert_eq!(st.character.xp, xp, "a down foe pays once");
    }

    #[test]
    fn a_guard_pays_by_its_buildings_band() {
        let mut st = ward();
        crate::guards::testutil::guard(&mut st, 0, 0, &[Pos::new(10, 3)]);
        let i = st.foes.len() - 1;
        let want = match loot::band(security_of(&st, i)) {
            Band::Low => Tables::shipped().xp.guard.0,
            Band::Mid => Tables::shipped().xp.guard.1,
            Band::High => Tables::shipped().xp.guard.2,
        };
        assert_eq!(xp_for(&st, i), want);
        assert!(want > 0);
    }

    #[test]
    fn the_same_foe_drops_the_same_way_and_about_one_in_four_drop() {
        let mut dropped = 0;
        for n in 0..200 {
            let mut st = crate::foes::testutil::lot(Pos::new(8, 8));
            for _ in 0..n % 7 {
                st.foes.push(Foe::goon(STREET, Pos::new(20, 8)));
            }
            let i = st.foes.len() - 1;
            if let Some(c) = st.city.as_mut() {
                c.seed = n;
            }
            let d = drop_of(&st, i);
            assert_eq!(d, drop_of(&st, i));
            assert!(d.len() <= 1, "one thing at most: {d:?}");
            dropped += usize::from(!d.is_empty());
        }
        assert!((25..90).contains(&dropped), "about one in four: {dropped}");
    }

    #[test]
    fn a_drop_lands_where_the_foe_fell() {
        // Find a city seed whose goon drops, then down it.
        for seed in 0..200 {
            let mut st = crate::foes::testutil::lot(Pos::new(8, 8));
            if let Some(c) = st.city.as_mut() {
                c.seed = seed;
            }
            let d = drop_of(&st, 0);
            if d.is_empty() {
                continue;
            }
            let at = st.foes[0].pos;
            crate::combat::wound_foe(&mut st, 0, 255);
            assert!(!st.ground.at(STREET, at).is_empty(), "{d:?} on the floor");
            return;
        }
        panic!("no goon dropped in 200 cities");
    }

    #[test]
    fn money_lands_as_a_credchip_with_its_sum() {
        let mut st = crate::foes::testutil::lot(Pos::new(8, 8));
        let at = Pos::new(3, 3);
        lay(&mut st, STREET, at, Loot::Cash(40));
        let [s] = st.ground.at(STREET, at) else {
            panic!("one stack");
        };
        assert_eq!(s.item, ItemId::new("credchip"));
        assert_eq!(s.copy.as_ref().unwrap().credits, 40);
    }

    #[test]
    fn ice_pays_by_grade_and_a_dummy_nothing() {
        let mut st = crate::foes::testutil::lot(Pos::new(8, 8));
        st.foes.push(Foe::dummy(STREET, Pos::new(9, 9)));
        assert_eq!(xp_for(&st, 1), 0);
        st.foes.push(crate::grid::piece(
            IceGrade::Black,
            crate::grid::Role::Sentinel {
                beat: Vec::new(),
                step: 0,
                forward: true,
            },
            crate::owners::Owner::District(citygen::DistrictId(0)),
            Pos::new(1, 1),
        ));
        assert_eq!(xp_for(&st, 2), Tables::shipped().xp.ice.2);
        assert!(drop_of(&st, 2).is_empty());
    }
}
