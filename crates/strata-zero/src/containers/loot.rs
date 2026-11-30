//! The loot recipes (`flavor/loot.ron`), the tables a city generates from them and the
//! item catalog, and the pure roll from a seed (#39).
//!
//! A recipe names a source (a container kind, guarded or plain; a kind of foe; the
//! stash at home), how often it holds anything, how many things, its money lines and its
//! pools. A pool picks a few items from the catalog by kind and value; which ones, and
//! which pool a site type leans to, are drawn from the city's seed. So a new item in
//! `content.ron` turns up in loot with no table edit, one city stocks its safes otherwise
//! than the next, and one city always rolls the same.

use std::sync::OnceLock;

use citygen::rng::hash64;
use citygen::tile::ContainerKind;
use game::{ItemId, ItemKind, Use};
use serde::Deserialize;

use super::state::Loot;

/// Salt for a city's table draws.
const TABLE_SALT: u64 = 0x7AB1_E5ED;
/// Salt for the pool a site type leans to.
const TILT_SALT: u64 = 0x711_7ED;
/// What a leaning pool's weight is multiplied by.
const TILT: u32 = 2;
/// What every recipe weight is multiplied by, so a pool's share splits into whole lines.
const SPREAD: u32 = 60;

/// A security band: low below 86, mid below 170, high from 170.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Band {
    Low,
    Mid,
    High,
}

impl Band {
    pub const ALL: [Band; 3] = [Band::Low, Band::Mid, Band::High];
}

pub fn band(security: u8) -> Band {
    if security < 86 {
        Band::Low
    } else if security < 170 {
        Band::Mid
    } else {
        Band::High
    }
}

/// A kind of foe that can drop something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum FoeKind {
    Guard,
    Goon,
    Turret,
}

impl FoeKind {
    pub const ALL: [FoeKind; 3] = [FoeKind::Guard, FoeKind::Goon, FoeKind::Turret];
}

/// What rolls from a recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Source {
    Container { kind: ContainerKind, guarded: bool },
    Foe(FoeKind),
    Stash,
}

/// A money line: its weight and the sum's range, before the band's scale.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Sum {
    pub weight: u32,
    pub sum: (u32, u32),
}

/// A credchip line: a money line and the percent of chips that are locked.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Chips {
    pub weight: u32,
    pub sum: (u32, u32),
    pub locked: u8,
}

/// Items drawn from the catalog: of these kinds, worth this much, in these bands.
#[derive(Clone, Debug, Deserialize)]
pub struct Pool {
    pub kinds: Vec<ItemKind>,
    /// Only what heals when used (first aid).
    #[serde(default)]
    pub heals: bool,
    /// The catalog value an item is picked within, both ends counted.
    pub value: (u32, u32),
    /// Empty: every band.
    #[serde(default)]
    pub bands: Vec<Band>,
    pub weight: u32,
    /// How many items it draws for a table.
    #[serde(default = "picks")]
    pub picks: (u32, u32),
}

fn picks() -> (u32, u32) {
    (2, 4)
}

fn hundred() -> u32 {
    100
}

fn one() -> (u32, u32) {
    (1, 1)
}

#[derive(Clone, Debug, Deserialize)]
pub struct Recipe {
    pub source: Source,
    /// A venue's `type_id`; None for any.
    #[serde(default)]
    pub site: Option<String>,
    /// Percent that holds anything at all: a foe's chance to drop.
    #[serde(default = "hundred")]
    pub chance: u32,
    /// Percent of these containers that hold nothing.
    #[serde(default)]
    pub empty: u32,
    #[serde(default = "one")]
    pub count: (u32, u32),
    #[serde(default)]
    pub cash: Option<Sum>,
    #[serde(default)]
    pub chips: Option<Chips>,
    #[serde(default)]
    pub black_chip: Option<Sum>,
    /// The weight of a card to the next zone in.
    #[serde(default)]
    pub cards: u32,
    #[serde(default)]
    pub pools: Vec<Pool>,
}

/// The XP for downing a foe, by kind and band.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct FoeXp {
    pub guard: (u32, u32, u32),
    pub turret: (u32, u32, u32),
    pub goon: u32,
    /// White, grey and black ICE.
    pub ice: (u32, u32, u32),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename = "Loot")]
pub struct Tables {
    /// Percent a cash or chip sum is scaled by in each band.
    pub scale: (u32, u32, u32),
    /// Items no pool ever picks: what a job hands in.
    #[serde(default)]
    pub never: Vec<String>,
    pub xp: FoeXp,
    pub recipes: Vec<Recipe>,
}

/// What a line of a generated table hands out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Cash((u32, u32)),
    /// A sum range and the percent of chips that are locked.
    Chip((u32, u32), u8),
    /// A black credchip with a sum in this range, for a rig to crack.
    BlackChip((u32, u32)),
    Item(ItemId, (u32, u32)),
    Card,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub weight: u32,
    pub what: What,
}

/// A city's table for one source, site type and band.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub chance: u32,
    pub empty: u32,
    pub count: (u32, u32),
    pub lines: Vec<Line>,
}

#[derive(Debug, thiserror::Error)]
pub enum LootError {
    #[error("loot parse error: {0}")]
    Parse(String),
}

/// Which table to roll.
pub struct TableKey<'a> {
    pub source: Source,
    /// A venue's `type_id`, or `"plain"`.
    pub site: &'a str,
    /// The zone a card line hands out; None: card lines roll nothing.
    pub deeper: Option<u8>,
}

/// A stable hash of a name, for seeding.
fn name_hash(s: &str) -> u64 {
    s.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01B3)
    })
}

impl Tables {
    pub fn parse(src: &str) -> Result<Tables, LootError> {
        ron::from_str(src).map_err(|e| LootError::Parse(e.to_string()))
    }

    pub fn shipped() -> &'static Tables {
        static T: OnceLock<Tables> = OnceLock::new();
        T.get_or_init(|| {
            Tables::parse(include_str!("../../../../flavor/loot.ron"))
                .expect("embedded loot recipes are valid")
        })
    }

    fn find(&self, source: Source, site: Option<&str>) -> Option<(usize, &Recipe)> {
        (self.recipes.iter().enumerate())
            .find(|(_, r)| r.source == source && r.site.as_deref() == site)
    }

    /// The recipe for a key: its site's, else the source's own; a guarded container
    /// with none falls back to the plain one's.
    fn recipe_for(&self, source: Source, site: &str) -> Option<(usize, &Recipe)> {
        let plain = match source {
            Source::Container { kind, .. } => Some(Source::Container {
                kind,
                guarded: false,
            }),
            _ => None,
        };
        self.find(source, Some(site))
            .or_else(|| self.find(source, None))
            .or_else(|| plain.and_then(|p| self.find(p, Some(site))))
            .or_else(|| plain.and_then(|p| self.find(p, None)))
    }

    /// The percent a band scales sums by.
    pub fn scale_of(&self, b: Band) -> u32 {
        match b {
            Band::Low => self.scale.0,
            Band::Mid => self.scale.1,
            Band::High => self.scale.2,
        }
    }

    /// The items a pool can pick from, in catalog order.
    fn eligible<'c>(&self, pool: &Pool, content: &'c game::Content) -> Vec<&'c game::Item> {
        (content.items.iter())
            .filter(|i| pool.kinds.contains(&i.kind))
            .filter(|i| i.value > 0 && (pool.value.0..=pool.value.1).contains(&i.value))
            .filter(|i| !pool.heals || matches!(i.on_use, Some(Use::Heal(_))))
            .filter(|i| !self.never.iter().any(|n| *n == i.id.0))
            .collect()
    }

    /// The table a city with seed `city` rolls for `source` at a site type in band `b`:
    /// None when no recipe covers the source. Pure.
    pub fn table(
        &self,
        content: &game::Content,
        city: u64,
        source: Source,
        site: &str,
        b: Band,
    ) -> Option<Table> {
        let (index, r) = self.recipe_for(source, site)?;
        let mut lines = Vec::new();
        if let Some(c) = r.cash {
            lines.push(Line {
                weight: c.weight * SPREAD,
                what: What::Cash(c.sum),
            });
        }
        if let Some(c) = r.chips {
            lines.push(Line {
                weight: c.weight * SPREAD,
                what: What::Chip(c.sum, c.locked),
            });
        }
        if let Some(c) = r.black_chip {
            lines.push(Line {
                weight: c.weight * SPREAD,
                what: What::BlackChip(c.sum),
            });
        }
        if r.cards > 0 {
            lines.push(Line {
                weight: r.cards * SPREAD,
                what: What::Card,
            });
        }
        let seed = hash64(
            hash64(city, TABLE_SALT),
            hash64(index as u64, name_hash(site)) ^ b as u64,
        );
        let pools: Vec<(usize, &Pool)> = (r.pools.iter().enumerate())
            .filter(|(_, p)| p.bands.is_empty() || p.bands.contains(&b))
            .collect();
        // A site type leans to one pool, by the city's seed.
        let tilt = (site != "plain" && !r.pools.is_empty()).then(|| {
            (hash64(hash64(city, TILT_SALT), name_hash(site)) % r.pools.len() as u64) as usize
        });
        for (pi, pool) in pools {
            let mut items = self.eligible(pool, content);
            if items.is_empty() {
                continue;
            }
            let mut n = 0u64;
            let mut next = || {
                n += 1;
                hash64(hash64(seed, pi as u64), n)
            };
            let (lo, hi) = pool.picks;
            let want = (lo + (next() % (hi - lo + 1) as u64) as u32) as usize;
            let mut picked: Vec<(&game::Item, u32)> = Vec::new();
            while picked.len() < want && !items.is_empty() {
                let total: u64 = items.iter().map(|i| cheapness(i.value) as u64).sum();
                let mut pick = next() % total;
                let at = items
                    .iter()
                    .position(|i| {
                        let w = cheapness(i.value) as u64;
                        if pick < w {
                            true
                        } else {
                            pick -= w;
                            false
                        }
                    })
                    .unwrap_or(0);
                let item = items.remove(at);
                picked.push((item, cheapness(item.value)));
            }
            let share = pool.weight * SPREAD * if tilt == Some(pi) { TILT } else { 1 };
            let sum: u32 = picked.iter().map(|(_, w)| w).sum();
            for (item, w) in picked {
                lines.push(Line {
                    weight: (share * w / sum).max(1),
                    what: What::Item(item.id.clone(), stack_of(item.value)),
                });
            }
        }
        let count = match source {
            Source::Foe(_) => (1, 1),
            _ => r.count,
        };
        Some(Table {
            chance: r.chance,
            empty: r.empty,
            count,
            lines,
        })
    }

    /// The recipes against the content: known items, sane ranges, a recipe per source,
    /// a pool that finds something in every band it names.
    // Only the tests read it; the shipped recipes are checked there.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn check(&self, content: &game::Content) -> Result<(), String> {
        if self.scale.0 == 0 || self.scale.1 == 0 || self.scale.2 == 0 {
            return Err("a band scales sums to nothing".into());
        }
        for kind in ContainerKind::ALL {
            for guarded in [false, true] {
                if self
                    .find(Source::Container { kind, guarded }, None)
                    .is_none()
                {
                    return Err(format!("no recipe for {kind:?} (guarded: {guarded})"));
                }
            }
        }
        for f in FoeKind::ALL {
            if self.find(Source::Foe(f), None).is_none() {
                return Err(format!("no recipe for a {f:?}"));
            }
        }
        if self.find(Source::Stash, None).is_none() {
            return Err("no recipe for the stash".into());
        }
        for n in &self.never {
            if content.item(&ItemId::new(n)).is_none() {
                return Err(format!("never names no such item {n}"));
            }
        }
        for r in &self.recipes {
            let who = format!("{:?} {:?}", r.source, r.site);
            if r.empty > 100 || r.chance > 100 {
                return Err(format!("{who}: empty and chance are percents"));
            }
            if r.count.0 > r.count.1 {
                return Err(format!("{who}: count range runs backwards"));
            }
            if matches!(r.source, Source::Foe(_)) && r.count != (1, 1) {
                return Err(format!("{who}: a foe drops one thing"));
            }
            let money = [
                r.cash.map(|c| c.sum),
                r.chips.map(|c| c.sum),
                r.black_chip.map(|c| c.sum),
            ];
            for (lo, hi) in money.into_iter().flatten() {
                if lo > hi {
                    return Err(format!("{who}: range ({lo}, {hi}) runs backwards"));
                }
            }
            if r.chips.is_some_and(|c| c.locked > 100) {
                return Err(format!("{who}: locked is a percent"));
            }
            let weights = [
                r.cash.map(|c| c.weight),
                r.chips.map(|c| c.weight),
                r.black_chip.map(|c| c.weight),
            ];
            if weights.into_iter().flatten().any(|w| w == 0) {
                return Err(format!("{who}: a money line has no weight"));
            }
            for p in &r.pools {
                if p.weight == 0 || p.kinds.is_empty() {
                    return Err(format!("{who}: a pool has no weight or no kinds"));
                }
                if p.value.0 > p.value.1 || p.picks.0 > p.picks.1 || p.picks.0 == 0 {
                    return Err(format!("{who}: a pool's range runs backwards"));
                }
                if self.eligible(p, content).is_empty() {
                    return Err(format!("{who}: a pool of {:?} finds no item", p.kinds));
                }
            }
            for b in Band::ALL {
                let t = self
                    .table(
                        content,
                        0,
                        r.source,
                        r.site.as_deref().unwrap_or("plain"),
                        b,
                    )
                    .expect("its own recipe");
                if t.count.1 > 0 && t.lines.is_empty() {
                    return Err(format!("{who}: counts things but has no lines in {b:?}"));
                }
            }
        }
        Ok(())
    }
}

/// How much a pool favours an item of this value: cheap things turn up more.
fn cheapness(value: u32) -> u32 {
    1000 / (value + 50) + 1
}

/// How many of an item of this value come at once.
fn stack_of(value: u32) -> (u32, u32) {
    match value {
        0..=50 => (1, 3),
        51..=200 => (1, 2),
        _ => (1, 1),
    }
}

/// What a source holds, rolled from `seed` in a city with seed `city`; pure.
pub fn roll(
    tables: &Tables,
    content: &game::Content,
    city: u64,
    key: &TableKey,
    security: u8,
    seed: u64,
) -> Vec<Loot> {
    let b = band(security);
    let Some(table) = tables.table(content, city, key.source, key.site, b) else {
        return Vec::new();
    };
    roll_table(&table, tables.scale_of(b), key.deeper, seed)
}

/// What a generated table hands out, rolled from `seed`; pure.
pub fn roll_table(table: &Table, scale: u32, deeper: Option<u8>, seed: u64) -> Vec<Loot> {
    let mut n = 0u64;
    let mut next = || {
        n += 1;
        hash64(seed, n)
    };
    // A sure source draws nothing for its chance, so a container's first draw is still
    // whether it is empty.
    if table.chance < 100 && next() % 100 >= table.chance as u64 {
        return Vec::new();
    }
    if next() % 100 < table.empty as u64 {
        return Vec::new();
    }
    let (clo, chi) = table.count;
    let count = clo + (next() % (chi - clo + 1) as u64) as u32;
    let total: u64 = table.lines.iter().map(|l| l.weight as u64).sum();
    let mut out = Vec::new();
    if total == 0 {
        return out;
    }
    let scaled = |base: u64| (base * scale as u64 / 100) as u32;
    for _ in 0..count {
        let mut pick = next() % total;
        let Some(line) = table.lines.iter().find(|l| {
            if pick < l.weight as u64 {
                true
            } else {
                pick -= l.weight as u64;
                false
            }
        }) else {
            continue;
        };
        match &line.what {
            What::Cash((lo, hi)) => {
                let base = *lo as u64 + next() % (*hi - *lo + 1) as u64;
                out.push(Loot::Cash(scaled(base)));
            }
            What::Chip((lo, hi), pct) => {
                let base = *lo as u64 + next() % (*hi - *lo + 1) as u64;
                let locked = next() % 100 < *pct as u64;
                out.push(Loot::Chip {
                    credits: scaled(base),
                    locked,
                });
            }
            What::BlackChip((lo, hi)) => {
                let base = *lo as u64 + next() % (*hi - *lo + 1) as u64;
                out.push(Loot::BlackChip(scaled(base)));
            }
            What::Item(id, (lo, hi)) => {
                let qty = lo + (next() % (*hi - *lo + 1) as u64) as u32;
                out.push(Loot::Item {
                    item: id.clone(),
                    qty,
                });
            }
            What::Card => {
                if let Some(z) = deeper {
                    out.push(Loot::Card(z));
                }
            }
        }
    }
    out
}

/// A table as lines for the console: `weight  what`.
pub fn describe(t: &Table, scale: u32, content: &game::Content) -> Vec<String> {
    let s = |n: u32| n * scale / 100;
    let mut out = vec![format!(
        "chance {}% · empty {}% · {}-{} things",
        t.chance, t.empty, t.count.0, t.count.1
    )];
    for l in &t.lines {
        let what = match &l.what {
            What::Cash((lo, hi)) => format!("cash {}-{}", s(*lo), s(*hi)),
            What::Chip((lo, hi), p) => format!("credchip {}-{} ({p}% locked)", s(*lo), s(*hi)),
            What::BlackChip((lo, hi)) => format!("black credchip {}-{}", s(*lo), s(*hi)),
            What::Item(id, (lo, hi)) => format!(
                "{} ×{lo}-{hi}",
                content.item(id).map_or(id.0.as_str(), |i| i.name.as_str())
            ),
            What::Card => "a card".to_string(),
        };
        out.push(format!("{:>4}  {what}", l.weight));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const XP: &str = "xp: (guard: (1, 2, 3), turret: (1, 2, 3), goon: 1, ice: (1, 2, 3))";

    fn with(recipes: &str) -> Tables {
        Tables::parse(&format!(
            "Loot(scale: (100, 150, 220), {XP}, recipes: [{recipes}])"
        ))
        .unwrap()
    }

    /// A recipe for every source, each paying a little cash, leaving out the Crate when
    /// asked.
    fn every(with_crate: bool) -> String {
        let mut s = String::new();
        for k in ["Locker", "Safe", "Cabinet", "Drawer", "Crate"] {
            if k == "Crate" && !with_crate {
                continue;
            }
            for g in ["false", "true"] {
                s += &format!(
                    "Recipe(source: Container(kind: {k}, guarded: {g}), cash: Some((weight: 1, sum: (1, 2)))),"
                );
            }
        }
        for f in ["Guard", "Goon", "Turret"] {
            s += &format!("Recipe(source: Foe({f}), cash: Some((weight: 1, sum: (1, 2)))),");
        }
        s + "Recipe(source: Stash, cash: Some((weight: 1, sum: (1, 2)))),"
    }

    fn locker(deeper: Option<u8>) -> TableKey<'static> {
        TableKey {
            source: Source::Container {
                kind: ContainerKind::Locker,
                guarded: false,
            },
            site: "plain",
            deeper,
        }
    }

    fn content() -> game::Content {
        game::Content::load().unwrap()
    }

    #[test]
    fn the_shipped_recipes_hold_up() {
        Tables::shipped().check(&content()).unwrap();
    }

    #[test]
    fn check_finds_an_unknown_item_a_bad_range_and_a_missing_recipe() {
        let c = content();
        with(&every(true)).check(&c).unwrap();
        let err = with(&every(false)).check(&c).unwrap_err();
        assert!(err.contains("Crate"), "{err}");
        let extra = |r: &str| with(&format!("{}{r}", every(true)));
        let err = extra(
            "Recipe(source: Stash, site: Some(\"x\"), cash: Some((weight: 1, sum: (9, 3)))),",
        )
        .check(&c)
        .unwrap_err();
        assert!(err.contains("(9, 3)"), "{err}");
        let err = extra("Recipe(source: Stash, site: Some(\"x\"), pools: [Pool(kinds: [Weapon], value: (1, 2), weight: 1)]),")
            .check(&c)
            .unwrap_err();
        assert!(err.contains("finds no item"), "{err}");
        let err = extra("Recipe(source: Foe(Guard), site: Some(\"x\"), count: (1, 2)),")
            .check(&c)
            .unwrap_err();
        assert!(err.contains("one thing"), "{err}");
        let mut t = with(&every(true));
        t.never.push("no_such_item".into());
        assert!(t.check(&c).unwrap_err().contains("no_such_item"));
    }

    #[test]
    fn a_roll_is_the_same_twice_and_another_seed_rolls_otherwise() {
        let key = TableKey {
            source: Source::Container {
                kind: ContainerKind::Safe,
                guarded: true,
            },
            site: "office",
            deeper: Some(3),
        };
        let (t, c) = (Tables::shipped(), content());
        assert_eq!(roll(t, &c, 1, &key, 200, 7), roll(t, &c, 1, &key, 200, 7));
        assert!((0..20).any(|s| roll(t, &c, 1, &key, 200, s) != roll(t, &c, 1, &key, 200, 7)));
    }

    #[test]
    fn one_city_builds_the_same_tables_and_another_city_others() {
        let (t, c) = (Tables::shipped(), content());
        let safe = Source::Container {
            kind: ContainerKind::Safe,
            guarded: true,
        };
        let a = t.table(&c, 11, safe, "office", Band::High).unwrap();
        assert_eq!(a, t.table(&c, 11, safe, "office", Band::High).unwrap());
        assert!(
            (12..40).any(|city| t.table(&c, city, safe, "office", Band::High).unwrap() != a),
            "the catalog is drawn per city"
        );
    }

    #[test]
    fn a_pool_picks_only_its_kinds_within_its_window_and_never_a_job_item() {
        let c = content();
        let mut t = with(&format!(
            "{}Recipe(source: Stash, site: Some(\"x\"), pools: [Pool(kinds: [Component], value: (1, 1500), weight: 1, picks: (40, 40))]),",
            every(true)
        ));
        t.never = vec!["paydata".into()];
        let table = t.table(&c, 3, Source::Stash, "x", Band::Mid).unwrap();
        assert!(!table.lines.is_empty());
        for l in &table.lines {
            let What::Item(id, _) = &l.what else {
                panic!("only items: {l:?}");
            };
            let item = c.item(id).unwrap();
            assert_eq!(item.kind, ItemKind::Component, "{id:?}");
            assert!((1..=1500).contains(&item.value), "{id:?}");
            assert_ne!(id.0, "paydata");
        }
    }

    #[test]
    fn first_aid_pools_heal() {
        let c = content();
        let t = with(&format!(
            "{}Recipe(source: Stash, site: Some(\"x\"), pools: [Pool(kinds: [Consumable], heals: true, value: (1, 999), weight: 1)]),",
            every(true)
        ));
        for city in 0..10 {
            for l in t
                .table(&c, city, Source::Stash, "x", Band::Low)
                .unwrap()
                .lines
            {
                let What::Item(id, _) = &l.what else { panic!() };
                assert!(
                    matches!(c.item(&id).unwrap().on_use, Some(Use::Heal(_))),
                    "{id:?}"
                );
            }
        }
    }

    #[test]
    fn bands_scale_sums_and_pick_pools() {
        let c = content();
        let t = with(&format!(
            "{}Recipe(source: Container(kind: Locker, guarded: false), site: Some(\"plain\"), cash: Some((weight: 1, sum: (100, 100)))),",
            every(true)
        ));
        assert_eq!(roll(&t, &c, 0, &locker(None), 10, 1), vec![Loot::Cash(100)]);
        assert_eq!(
            roll(&t, &c, 0, &locker(None), 100, 1),
            vec![Loot::Cash(150)]
        );
        assert_eq!(
            roll(&t, &c, 0, &locker(None), 200, 1),
            vec![Loot::Cash(220)]
        );

        let t = with(&format!(
            "{}Recipe(source: Container(kind: Locker, guarded: false), site: Some(\"plain\"), pools: [Pool(kinds: [Consumable], value: (1, 999), bands: [High], weight: 1)]),",
            every(true)
        ));
        for s in 0..30 {
            assert!(roll(&t, &c, 0, &locker(None), 10, s).is_empty());
        }
        assert!(!roll(&t, &c, 0, &locker(None), 200, 1).is_empty());
    }

    #[test]
    fn a_foe_drops_by_its_chance_and_one_thing_at_most() {
        let c = content();
        let t = with(&format!(
            "{}Recipe(source: Foe(Guard), site: Some(\"plain\"), chance: 25, cash: Some((weight: 1, sum: (5, 5)))),",
            every(true)
        ));
        let key = TableKey {
            source: Source::Foe(FoeKind::Guard),
            site: "plain",
            deeper: None,
        };
        let drops = (0..400)
            .map(|s| roll(&t, &c, 0, &key, 10, s))
            .inspect(|d| assert!(d.len() <= 1, "{d:?}"))
            .filter(|d| !d.is_empty())
            .count();
        assert!((60..140).contains(&drops), "about one in four: {drops}");
    }

    #[test]
    fn black_chips_roll_from_their_line() {
        let c = content();
        let t = with(&format!(
            "{}Recipe(source: Container(kind: Locker, guarded: false), site: Some(\"plain\"), black_chip: Some((weight: 1, sum: (2000, 6000)))),",
            every(true)
        ));
        t.check(&c).unwrap();
        for (security, pct) in [(10, 100), (100, 150), (200, 220)] {
            for s in 0..20 {
                let got = roll(&t, &c, 0, &locker(None), security, s);
                let [Loot::BlackChip(n)] = got[..] else {
                    panic!("one black chip, got {got:?}");
                };
                assert!((2000 * pct / 100..=6000 * pct / 100).contains(&n), "{n}");
            }
        }
    }

    #[test]
    fn a_card_line_needs_a_deeper_zone() {
        let c = content();
        let t = with(&format!(
            "{}Recipe(source: Container(kind: Locker, guarded: false), site: Some(\"plain\"), cards: 1),",
            every(true)
        ));
        assert_eq!(
            roll(&t, &c, 0, &locker(Some(2)), 10, 1),
            vec![Loot::Card(2)]
        );
        assert!(roll(&t, &c, 0, &locker(None), 10, 1).is_empty());
    }

    #[test]
    fn band_edges() {
        assert_eq!(band(85), Band::Low);
        assert_eq!(band(86), Band::Mid);
        assert_eq!(band(169), Band::Mid);
        assert_eq!(band(170), Band::High);
    }
}
