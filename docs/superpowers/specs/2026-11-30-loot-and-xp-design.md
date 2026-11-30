# Loot, drops and XP for kills (#39)

Fights and break-ins should pay. Downing a foe gives XP and leaves something on the
floor, your flat gets a stash, and every loot table (containers, foe drops, the stash) is
generated from the item catalog instead of written by hand.

Draft for Jeff, 2026-11-30. Every rule he didn't fix is marked **(call)**, my call.

## Today

- `combat::wound_foe` sets `down` and logs "guard down"; a guard with a post drops its
  zone card (`guards::drop_card`). Nothing else drops and no XP is given. ICE that breaks
  (`grid::hit_piece`) or is cracked (`grid::lift`) gives nothing either.
- The foes a player meets: **guards** and **turrets** in a site copy (`venues::guard_foes`,
  `turret_foes`), **ICE** on the open Net (white, grey, black; tracers and sentinels), and
  **goons**, today only from the console and tests. Dummies are targets.
- XP comes only from story steps (`Xp(n)` in `missions.ron`, 100 to 200 a step); level n
  needs 200 × n.
- `flavor/loot.ron` holds 15 hand-written tables keyed by container kind, site type and
  guarded, with a band scale on sums. The flat's lockers are furniture.

## Goals

1. **XP for every foe you down**, once, by kind and security.
2. **Drops by kind of foe**, on the tile it fell on, picked up like anything on the floor.
3. **A stash at home**: a locker in the flat that keeps what you put in it.
4. **Generated tables.** Containers, foe drops and the stash roll from tables built from
   the item catalog by a few recipes, not from hand-written rows. A new item in
   `content.ron` turns up in loot with no table edit.

## Non-goals

- Shops, fences and selling (#45); the sums stay as cheap as #96 set them.
- Looting a body by hand (a search panel on the corpse). A drop lands on the floor.
- People and civilians as foes (#40); the sift's stash in a stranger's flat stays as it is.
- New items. The tables hand out what the catalog has.

## XP

| Foe | XP (low / mid / high security) |
|---|---|
| guard | 20 / 30 / 45 |
| turret (wrecked) | 30 / 45 / 65 |
| goon | 15 |
| ICE: white / grey / black | 10 / 25 / 50 |
| dummy, a tracer you jacked out on | 0 |

- Given in `wound_foe` at the moment `down` turns true, so a foe pays once and a reload
  can't pay twice (`down` is saved). ICE pays when it breaks (Attack) or is cracked
  (Crack lifts it) **(call)**: both are beating it.
- Whatever downs it counts if you set it going: your shot, a strike, a grenade, an arc, a
  turret you took over **(call)**.
- The line reads `guard down · +30 xp`, and a level is the usual level line after it.
- Scale check: a mid site of six guards and two turrets is 270 XP, a bit more than a
  story step and about a level at level 1. Numbers live in the recipe file, not in code.

## Drops

- A downed **guard** or **goon** drops a roll of its kind's table on its tile, beside the
  zone card it already drops: mostly a little cash as a credchip, often a stim or a gun
  part, now and then the pistol it fired, rarely something better at high security **(call)**.
- A wrecked **turret** drops salvage (components: servos, coils, now and then a part of
  its gun) **(call)**. ICE drops nothing: there is nothing on the Net to pick up.
- Cash on the floor is an unlocked credchip with the sum on it (the ground holds items,
  not loose money) **(call)**.
- A drop is rolled from the foe's seed (its building's copy and its index), so the same
  foe drops the same thing, and it is put on the ground at the moment it falls, so the
  save keeps it as it keeps any floor item.

## The stash at home

- The flat's locker becomes a container: no lock, `▮` drawn like any locker, Look says
  "your stash".
- Its panel is the container panel with one more row, `p put`, that lists your pack and
  moves the chosen stack in (a copy with its sockets and fittings goes in whole) **(call)**.
  `t` and `T` take, as in any container.
- A new run's stash starts with a small roll from the stash table: a few consumables and
  a little cash **(call)**.
- Saved with the run as any container's state; what you put in is a stack, held whole.

## Generated tables

`flavor/loot.ron` keeps one **recipe** per source instead of rows of items:

```ron
Recipe(source: Container(Safe, guarded: true),
    empty: 5, count: (2, 3),
    cash: (weight: 5, sum: (300, 900)),
    chips: (weight: 5, sum: (400, 1200), locked: 60),
    black_chip: Some((weight: 1, sum: (2000, 6000), sites: ["office", "hotel"])),
    cards: 0,
    pools: [
        Pool(kinds: [Hardware, Program], value: (100, 1200), bands: [Mid, High], weight: 4),
        Pool(kinds: [Cyberware], value: (0, 2500), bands: [High], weight: 1),
    ],
),
Recipe(source: Foe(Guard), empty: 30, count: (1, 1),
    chips: (weight: 6, sum: (10, 40), locked: 20),
    pools: [Pool(kinds: [Consumable], value: (0, 200), weight: 3),
            Pool(kinds: [Component], value: (0, 150), weight: 1)]),
Recipe(source: Stash, ...)
```

- **A pool picks items, not the other way round.** At a city's start, each pool draws
  2 to 4 items from the catalog that match its kinds, its value window for the band and,
  for first aid, its use (`heals`) **(call)**. Cheaper items weigh more (weight falls with
  value). Quantities come from the value: a cheap item comes in a stack, a dear one alone.
- **Tables are generated per city**, from the city seed, for every source × site type ×
  band. Two cities find different things in their safes; one city always finds the same,
  and a reload can't reroll **(call)**.
- Site types lean: each venue type in `sites.ron` gets a seeded tilt toward one pool, so
  an office's safes run to programs and a hotel's to cash in one city and otherwise in the
  next **(call)**. Cards stay where #96 put them (office and hotel lockers and safes).
- Items worth 0 (story items, credchips, the turret's gun) and stickers never come from a
  pool **(call)**; credchips come from the `chips` and `black_chip` lines only.
- `check` keeps its job: every source has a recipe, every pool finds at least one item in
  every band it names, ranges run forward. A new test holds the economy: the mean of a
  plain hotel floor's containers stays under a mid job's pay, as #96 asked.
- The dev console gets `loot <source> [band]` to print a city's generated table.

## Saves

- No new `AppState` field. A drop is a ground stack; XP is the character's; the stash is
  a container state. `Loot` grows one variant at its end, `Stack(Stack)`, for a stack put
  in the stash whole; older saves never hold one.
- Containers opened in an older save keep what they rolled (`left`). Unopened ones roll
  from the generated tables, as they would after any loot change. Fixtures keep opening.

## Manual

The chapter on fights gets XP and drops; the one on containers gets the stash and that
loot differs from city to city.

## What would make it a failure

- A foe that pays XP twice, or pays when it wasn't you (a tracer dropping as you jack out).
- A reload that rerolls a drop, a container or the stash.
- A generated table that floods the economy, or hands out a story item.
- An item that a pool should find and never does in any band (the check catches it).
