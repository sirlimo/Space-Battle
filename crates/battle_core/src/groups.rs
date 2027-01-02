//! Fighters flown by the computer fly in groups. Each group has a leader, and
//! an order for all of its ships that it reconsiders every second.
//!
//! `decide` is the decision tree, `Groups::fly` what each order means for one
//! ship.

use crate::ai::{Hazard, self, Claims};
use crate::math::{Vec3, vec3};
use crate::sim::{Class, Input, NO_TARGET, SQUAD, Ship, TICK_RATE, Team};

/// Ships in a full group, leader included.
const SIZE: usize = SQUAD + 1;
/// A lone ship joins a group this close, and leaves it beyond.
const JOIN: f32 = 2500.0;
/// Enemies this close to the leader concern the group.
const ZONE: f32 = 1300.0;
/// In a fight, ships chase enemies this close to their leader, and come back
/// into formation when there are none: each fight stays in its corner.
const LEASH: f32 = 750.0;
/// They close in together, and only break formation this close to the enemy.
const CONTACT: f32 = 650.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// Fly in formation towards the nearest enemies.
    Advance,
    /// Fight the fighters around, each its own as far as possible.
    Engage,
    /// Attack a frigate together.
    Strike(u16),
    /// Get out of reach of a frigate's guns, before they find their aim.
    BreakOff,
    /// Leave the fight and gather near a friendly frigate.
    Withdraw,
    /// Wait for the ships that are far from the leader.
    Regroup,
}

/// What a group knows when it decides.
#[derive(Clone, Copy, Debug)]
struct Situation {
    /// Seconds since the current order.
    age: f32,
    /// Sum of what is left of each hull: 5 for a full group in good shape.
    strength: f32,
    /// Fighters around the leader, the group included in `friends`.
    foes: usize,
    friends: usize,
    /// How well anti-aircraft gunners know the most exposed ship.
    exposure: f32,
    /// More than a third of the group is far from its leader.
    scattered: bool,
    /// Has not left a fight lately.
    may_withdraw: bool,
    /// An enemy frigate nearby that no other group attacks.
    frigate: Option<u16>,
    /// The enemy has no fighter left: only its frigates remain, for everyone.
    alone: bool,
}

/// The decision tree. The first answer that fits wins: stay alive, then
/// fight, then gather, then look for a fight.
fn decide(now: Order, s: &Situation) -> Order {
    let leaving = now == Order::BreakOff && s.exposure > 0.12 && s.age < 9.0;
    if s.exposure > 0.6 || leaving {
        return Order::BreakOff;
    }
    // Reinforced, or rested: back to the fight.
    if now == Order::Withdraw && s.age < 14.0 && s.strength < 3.5 {
        return Order::Withdraw;
    }
    // Few defenders: go past them, for the frigate.
    if let Some(id) = s.frigate.filter(|_| s.strength > 3.0 && 2 * s.foes < s.friends) {
        return Order::Strike(id);
    }
    if s.foes > 0 {
        let broken = s.strength < 1.7 && s.foes > s.friends;
        let outnumbered = s.foes > 2 * s.friends;
        return if s.may_withdraw && (broken || outnumbered) { Order::Withdraw } else { Order::Engage };
    }
    let waited = now == Order::Regroup && s.age > 8.0;
    let travelling = matches!(now, Order::Advance | Order::Strike(_));
    if s.scattered && !waited && !travelling {
        return Order::Regroup;
    }
    match s.frigate {
        Some(id) if s.strength > 2.0 || s.alone => Order::Strike(id),
        _ => Order::Advance,
    }
}

pub struct Group {
    team: Team,
    /// The first one leads.
    pub members: Vec<u16>,
    pub order: Order,
    since: u32,
    withdrew_at: Option<u32>,
    /// The enemy it flies towards.
    goal: u16,
}

#[derive(Default)]
pub struct Groups {
    pub list: Vec<Group>,
    /// For each ship, its group and its place there.
    places: Vec<Option<(usize, usize)>>,
}

/// A fighter that follows neither a player nor a player's orders.
fn free(s: &Ship) -> bool {
    s.class == Class::Fighter && !s.human && s.leader == NO_TARGET && s.hull > 0.0
}

impl Groups {
    pub(crate) fn update(&mut self, ships: &[Ship], tick: u32) {
        for g in &mut self.list {
            g.members.retain(|&i| free(&ships[i as usize]));
        }
        if tick % TICK_RATE == 1 {
            self.gather(ships, tick);
        }
        self.list.retain(|g| !g.members.is_empty());
        for n in 0..self.list.len() {
            if (tick + n as u32 * 13).is_multiple_of(TICK_RATE) {
                self.reconsider(n, ships, tick);
            }
        }
        self.places.clear();
        self.places.resize(ships.len(), None);
        for (n, g) in self.list.iter().enumerate() {
            for (place, &i) in g.members.iter().enumerate() {
                self.places[i as usize] = Some((n, place));
            }
        }
    }

    /// Finds a group for every free fighter, and merges the smallest ones.
    fn gather(&mut self, ships: &[Ship], tick: u32) {
        let at = |i: u16| ships[i as usize].body.pos;
        let mut alone: Vec<u16> = Vec::new();
        for g in &mut self.list {
            let Some(&first) = g.members.first() else { continue };
            g.members.retain(|&i| {
                let stays = (at(i) - at(first)).length() < JOIN * 1.4;
                if !stays {
                    alone.push(i);
                }
                stays
            });
            if g.members.len() == 1 {
                alone.append(&mut g.members);
            }
        }
        self.list.retain(|g| !g.members.is_empty());
        let grouped: Vec<u16> = self.list.iter().flat_map(|g| g.members.iter().copied()).chain(alone.iter().copied()).collect();
        alone.extend((0..ships.len() as u16).filter(|i| free(&ships[*i as usize]) && !grouped.contains(i)));
        while let Some(i) = alone.first().copied() {
            let team = ships[i as usize].team;
            // Ships that arrive together stay together.
            let mates: Vec<u16> =
                alone.iter().copied().filter(|&j| ships[j as usize].team == team && (at(j) - at(i)).length() < 200.0).take(SIZE).collect();
            if mates.len() > 2 {
                alone.retain(|j| !mates.contains(j));
                self.list.push(Group { team, members: mates, order: Order::Advance, since: tick, withdrew_at: None, goal: NO_TARGET });
                continue;
            }
            alone.remove(0);
            let near = self
                .list
                .iter_mut()
                .filter(|g| g.team == team && g.members.len() < SIZE)
                .map(|g| ((at(g.members[0]) - at(i)).length(), g))
                .filter(|(d, _)| *d < JOIN)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match near {
                Some((_, g)) => g.members.push(i),
                None => self.list.push(Group { team, members: vec![i], order: Order::Advance, since: tick, withdrew_at: None, goal: NO_TARGET }),
            }
        }
    }

    fn reconsider(&mut self, n: usize, ships: &[Ship], tick: u32) {
        let g = &self.list[n];
        let me = &ships[g.members[0] as usize];
        let far = |s: &Ship| (s.body.pos - me.body.pos).length();
        let members = || g.members.iter().map(|&i| &ships[i as usize]);
        let around = |own: bool| {
            ships.iter().filter(|s| s.class == Class::Fighter && if own { s.hull > 0.0 } else { s.prey() } && (s.team == g.team) == own && far(s) < ZONE).count()
        };
        let enemy_frigates = ships.iter().enumerate().filter(|(_, s)| s.class.big() && s.team != g.team && s.prey());
        // One group at a time: a frigate must last long enough to fight.
        let attacked = |id: u16| self.list.iter().enumerate().any(|(m, o)| m != n && o.order == Order::Strike(id));
        let alone = !ships.iter().any(|s| s.class == Class::Fighter && s.team != g.team && s.prey());
        let s = Situation {
            alone,
            age: (tick - g.since) as f32 / TICK_RATE as f32,
            strength: members().filter(|s| s.armed()).map(|s| s.hull / Class::Fighter.specs().hull).sum(),
            foes: around(false),
            friends: around(true),
            exposure: members().map(|s| s.exposure).fold(0.0, f32::max),
            scattered: members().filter(|s| far(s) > 350.0).count() * 3 > g.members.len(),
            may_withdraw: g.withdrew_at.is_none_or(|t| tick - t > 35 * TICK_RATE),
            frigate: enemy_frigates.map(|(i, s)| (far(s), i as u16)).filter(|f| f.0 < 2800.0 && (alone || !attacked(f.1))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1),
        };
        let order = decide(g.order, &s);

        // Each group picks an enemy group that no other flies to, if it can.
        let group_of = |i: u16| self.places.get(i as usize).copied().flatten().map_or(usize::MAX - i as usize, |p| p.0);
        let mine = group_of(g.goal);
        let others: Vec<usize> =
            self.list.iter().enumerate().filter(|(m, o)| *m != n && o.team == g.team && o.goal != NO_TARGET).map(|(_, o)| group_of(o.goal)).collect();
        let cost = |i: u16, s: &Ship| {
            let taken = others.iter().filter(|&&o| o == group_of(i)).count();
            // Leaders first: the others would only be found on the way.
            let place = self.places.get(i as usize).copied().flatten().map_or(0, |p| p.1);
            far(s) + taken as f32 * 2500.0 + place as f32 * 30.0 - if group_of(i) == mine { 1500.0 } else { 0.0 }
        };
        let goal = ships
            .iter()
            .enumerate()
            .filter(|(_, s)| s.team != g.team && s.prey() && (s.class == Class::Fighter || g.members.len() > 2 || alone))
            .map(|(i, s)| (cost(i as u16, s) + if s.class.big() { 1500.0 } else { 0.0 }, i as u16))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(NO_TARGET, |t| t.1);

        let g = &mut self.list[n];
        g.goal = goal;
        if order != g.order {
            if order == Order::Withdraw {
                g.withdrew_at = Some(tick);
            }
            (g.order, g.since) = (order, tick);
        }
    }

    /// Has none of the group reached the enemy yet?
    fn closing(&self, g: &Group, ships: &[Ship]) -> bool {
        g.members.iter().all(|&m| {
            let s = &ships[m as usize];
            ships.get(s.input.target as usize).is_none_or(|t| (t.body.pos - s.body.pos).length() > CONTACT)
        })
    }

    /// Flies one ship as its group's order wants. False if it has no group.
    pub(crate) fn fly(&self, ships: &mut [Ship], i: usize, tick: u32, hazards: &[Hazard], claims: &mut Claims) -> bool {
        let Some((n, place)) = self.places.get(i).copied().flatten() else { return false };
        let g = &self.list[n];
        let leader = ships[g.members[0] as usize].body;
        let me = ships[i].body;
        match g.order {
            Order::Engage => {
                // The leader takes them there; then each has its own fight.
                let closing = place > 0 && self.closing(g, ships);
                ai::seek(ships, i, tick, claims, ZONE, if place == 0 { ZONE } else { LEASH + CONTACT * closing as u8 as f32 }, leader.pos);
                if closing && ships[i].input.target != NO_TARGET {
                    ai::close_in(ships, i, &leader, place - 1, hazards);
                    return true;
                }
                if ai::attack(ships, i, tick, hazards) {
                    return true;
                }
            }
            Order::Strike(id) => {
                claims.change(&mut ships[i].input.target, id);
                if ai::attack(ships, i, tick, hazards) {
                    return true;
                }
            }
            Order::BreakOff => {
                claims.change(&mut ships[i].input.target, NO_TARGET);
                let (team, exposed) = (g.team, |s: &&Ship| s.class.big() && s.hull > 0.0);
                let from = ships.iter().filter(exposed).filter(|s| s.team != team).map(|s| me.pos - s.body.pos).min_by(|a, b| a.length().total_cmp(&b.length()));
                let away = from.map_or(me.forward(), |v| v.normalized_or(me.forward()));
                ships[i].input = ai::run(&me, away, i, tick, hazards);
                return true;
            }
            Order::Withdraw => {
                claims.change(&mut ships[i].input.target, NO_TARGET);
                let to = refuge(ships, g.team, leader.pos) - me.pos;
                if to.length() > 700.0 {
                    ships[i].input = ai::run(&me, to.normalized_or(me.forward()), i, tick, hazards);
                    return true;
                }
            }
            Order::Advance | Order::Regroup => {}
        }

        claims.change(&mut ships[i].input.target, NO_TARGET);
        if place > 0 {
            ships[i].input = ai::keep_place(&me, &leader, place - 1, hazards);
            return true;
        }
        let goal = ships.get(g.goal as usize).map(|s| s.body.pos - me.pos);
        let (dir, throttle) = match g.order {
            // Round and round, until the others are here.
            Order::Regroup => (me.rot.rotate(vec3(0.35, 0.0, 1.0)), 90),
            Order::Withdraw => (me.rot.rotate(vec3(0.35, 0.0, 1.0)), 150),
            _ => {
                let late = g.members.iter().any(|&m| (ships[m as usize].body.pos - me.pos).length() > 250.0);
                (goal.unwrap_or(-me.pos), if late { 110 } else { 190 })
            }
        };
        ships[i].input = ai::cruise(&me, dir.normalized_or(me.forward()), throttle, hazards);
        true
    }
}

/// Where a group gathers after leaving a fight: above the nearest friendly
/// frigate, whose guns cover it, or else on its own side of the battle.
fn refuge(ships: &[Ship], team: Team, from: Vec3) -> Vec3 {
    ships
        .iter()
        .filter(|s| s.class.big() && s.team == team && s.hull > 0.0)
        .map(|s| s.body.pos + vec3(0.0, if s.class == Class::Mothership { 620.0 } else { 350.0 }, 0.0))
        .min_by(|a, b| (*a - from).length().total_cmp(&(*b - from).length()))
        .unwrap_or(vec3(0.0, 0.0, if team == Team::Blue { -4000.0 } else { 4000.0 }))
}

/// No order in particular: used by ships outside any group.
pub(crate) fn wander() -> Input {
    Input { throttle: 128, ..Input::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::World;

    #[test]
    fn a_group_decides() {
        let calm = Situation { age: 5.0, strength: 5.0, foes: 0, friends: 5, exposure: 0.0, scattered: false, may_withdraw: true, alone: false, frigate: None };
        let from = |now, s| decide(now, &s);
        use Order::*;
        assert_eq!(from(Advance, calm), Advance);
        assert_eq!(from(Advance, Situation { foes: 5, ..calm }), Engage);
        assert_eq!(from(Engage, Situation { scattered: true, ..calm }), Regroup);
        assert_eq!(from(Regroup, Situation { scattered: true, age: 9.0, ..calm }), Advance);
        // Frigates: attack while it is safe, leave in time, come back later.
        let near = Situation { frigate: Some(7), ..calm };
        assert_eq!(from(Advance, near), Strike(7));
        assert_eq!(from(Strike(7), Situation { exposure: 0.7, ..near }), BreakOff);
        assert_eq!(from(BreakOff, Situation { exposure: 0.3, ..near }), BreakOff);
        assert_eq!(from(BreakOff, Situation { exposure: 0.05, ..near }), Strike(7));
        assert_eq!(from(Engage, Situation { foes: 2, ..near }), Strike(7));
        assert_eq!(from(Engage, Situation { foes: 4, ..near }), Engage);
        // Too few left, or too many enemies: leave, but not for ever.
        let broken = Situation { foes: 4, friends: 2, strength: 1.2, ..calm };
        assert_eq!(from(Engage, broken), Withdraw);
        assert_eq!(from(Withdraw, broken), Withdraw);
        assert_eq!(from(Withdraw, Situation { strength: 4.0, foes: 4, ..calm }), Engage);
        assert_eq!(from(Withdraw, Situation { age: 15.0, may_withdraw: false, ..broken }), Engage);
        assert_eq!(from(Engage, Situation { foes: 11, ..calm }), Withdraw);
    }

    #[test]
    fn groups_fly_together_then_share_out_their_targets() {
        let mut w = World::new(0, 0, 40, 3);
        // Ships of a group that cross to the enemy, before the first contact.
        (0..60 * 9).for_each(|_| w.step());
        assert!(w.groups.list.iter().all(|g| (2..=SIZE).contains(&g.members.len())));
        let mut far: Vec<f32> = Vec::new();
        for g in &w.groups.list {
            let at = |i: u16| w.ships[i as usize].body.pos;
            far.extend(g.members.iter().map(|&i| (at(i) - at(g.members[0])).length()));
        }
        far.sort_by(f32::total_cmp);
        println!("groups {}, from their leader: half within {:.0} m, 80 % within {:.0} m", w.groups.list.len(), far[far.len() / 2], far[far.len() * 4 / 5]);
        assert!(far[far.len() * 4 / 5] < 120.0);

        let (mut hunters, mut orders) = ([0usize; 6], std::collections::BTreeMap::new());
        for _ in 0..60 * 60 {
            w.step();
            let mut on = vec![0; w.ships.len()];
            for s in w.ships.iter().filter(|s| s.hull > 0.0) {
                if let Some(n) = on.get_mut(s.input.target as usize) {
                    *n += 1;
                }
            }
            on.iter().filter(|n| **n > 0).for_each(|&n| hunters[n.min(5)] += 1);
            w.groups.list.iter().for_each(|g| *orders.entry(format!("{:?}", g.order)).or_insert(0) += 1);
        }
        println!("targets with 1, 2, 3, 4, 5+ hunters: {:?}; orders: {orders:?}; score {:?}", &hunters[1..], w.score);
        assert_eq!(hunters[4..], [0, 0]);
        assert!(hunters[1] > hunters[2] + hunters[3]);
    }

    #[test]
    fn groups_use_their_orders_in_a_large_battle() {
        let mut w = World::new(0, 6, 160, 3);
        let mut orders = std::collections::BTreeMap::new();
        for _ in 0..60 * 90 {
            w.step();
            for g in &w.groups.list {
                let name = format!("{:?}", g.order);
                *orders.entry(name.split('(').next().unwrap().to_owned()).or_insert(0) += 1;
            }
        }
        println!("90 s, 6 frigates, 160 fighters: {orders:?}, score {:?}", w.score);
        assert!(orders.len() >= 5);
        assert!(w.score.iter().all(|&s| s > 40));
        let sizes: Vec<usize> = w.groups.list.iter().map(|g| g.members.len()).collect();
        println!("sizes {sizes:?}, frigates' hulls {:?}", w.ships[..6].iter().map(|s| s.hull).collect::<Vec<_>>());
    }
}
