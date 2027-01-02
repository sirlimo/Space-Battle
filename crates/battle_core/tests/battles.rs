//! Whole battles, with the rules that a host can choose.

use battle_core::rules::{ENDLESS, End, Fleet, PAUSE, Rules, Skill};
use battle_core::sim::{Class, Input, TICK_RATE, Team, World};

fn fleet(fighters: u32, frigates: u32, skill: Skill) -> Fleet {
    Fleet { fighters, frigates, motherships: 0, skill }
}

/// Plays until the battle is over, or for this many minutes.
fn play(w: &mut World, minutes: u32) -> Option<f32> {
    let from = w.tick;
    while w.outcome.is_none() && w.tick - from < minutes * 60 * TICK_RATE {
        w.step();
    }
    w.outcome.map(|(_, at)| (at - from) as f32 / (60 * TICK_RATE) as f32)
}

#[test]
fn fleets_are_those_asked_for() {
    let rules = Rules { fleets: [fleet(7, 1, Skill::Regular), fleet(30, 4, Skill::Ace)], wrecks: 5, ..Rules::total_war() };
    let w = World::with_rules(rules, 1);
    let count = |team, class| w.ships.iter().filter(|s| s.team == team && s.class == class).count();
    assert_eq!([count(Team::Blue, Class::Fighter), count(Team::Blue, Class::Frigate)], [7, 1]);
    assert_eq!([count(Team::Red, Class::Fighter), count(Team::Red, Class::Frigate)], [30, 4]);
    assert_eq!(w.wrecks.len(), 5);
    // Nobody starts inside a wreck, whatever the size of the battlefield.
    for size in [0.4, 1.0, 2.5] {
        let w = World::with_rules(Rules { size, gap: 2.0 + size * 3.0, wrecks: 10, ..rules }, 2);
        for s in &w.ships {
            let near = w.wrecks.iter().map(|k| (k.whole(60.0).0 - s.body.pos).length()).fold(f32::MAX, f32::min);
            assert!(near > 150.0, "{near} m at size {size}");
        }
    }
}

#[test]
fn a_fleet_without_reserve_is_beaten_for_good() {
    for (waves, seed) in [(0, 3), (1, 4)] {
        let rules = Rules { fleets: [fleet(30, 1, Skill::Regular), fleet(15, 1, Skill::Regular)], waves, minutes: 0, goal: 0, ..Rules::skirmish() };
        let mut w = World::with_rules(rules, seed);
        w.fold_in();
        let total = w.brief().left.unwrap();
        assert_eq!(total, [31 * (waves as u16 + 1), 16 * (waves as u16 + 1)]);
        let took = play(&mut w, 40).expect("nobody won");
        let (o, _) = w.outcome.unwrap();
        println!("{waves} waves: {o:?} after {took:.1} min, left {:?}, score {:?}", w.brief().left, w.score);
        assert_eq!(o.why, End::Fleet);
        assert!(w.brief().left.unwrap().contains(&0));
        // No more points once it is over; then another battle starts.
        let score = w.score;
        while !w.finished() {
            w.step();
        }
        assert_eq!(w.score, score);
        let (tick, lives): (u32, Vec<u8>) = (w.tick, w.ships.iter().map(|s| s.life).collect());
        w.restart(9);
        assert!(w.outcome.is_none() && w.tick == tick && w.score == [0; 2] && w.brief().left.unwrap() == total);
        assert!(w.ships.iter().zip(lives).all(|(s, l)| s.life != l && s.hull > 0.0));
        w.step();
    }
}

#[test]
fn goal_and_time_end_a_battle() {
    let mut w = World::with_rules(Rules { goal: 20, minutes: 0, waves: ENDLESS, ..Rules::skirmish() }, 5);
    play(&mut w, 20).expect("nobody won");
    let (o, at) = w.outcome.unwrap();
    assert_eq!(o.why, End::Goal);
    assert!(w.score[o.winner.unwrap() as usize] >= 20);
    assert_eq!(w.brief().ends, Some(at + PAUSE * TICK_RATE));

    let mut w = World::with_rules(Rules { fleets: [fleet(5, 0, Skill::Regular), fleet(0, 0, Skill::Regular)], minutes: 1, ..Rules::battle() }, 5);
    let took = play(&mut w, 2).unwrap();
    assert!(w.outcome.unwrap().0.why == End::Time && w.outcome.unwrap().0.winner.is_none() && (0.99..1.01).contains(&took));
}

#[test]
fn players_always_get_a_ship() {
    // A duel: no ship but theirs.
    let empty = fleet(0, 0, Skill::Regular);
    let mut w = World::with_rules(Rules { fleets: [empty; 2], waves: 0, ..Rules::skirmish() }, 6);
    (0..200).for_each(|_| w.step());
    assert!(w.outcome.is_none());
    let (a, b) = (w.take_ship(Team::Blue).unwrap(), w.take_ship(Team::Red).unwrap());
    assert!(a != b && w.ships[a].hull > 0.0);
    w.step();
    w.ships[b].hull = 0.0;
    w.step();
    assert_eq!(w.outcome.unwrap().0.winner, Some(Team::Blue));
    w.restart(7);
    assert_eq!(w.ships.len(), 2);
    let again = [w.take_ship(Team::Blue), w.take_ship(Team::Red), w.take_ship(Team::Red)];
    assert_eq!(again, [Some(a), Some(b), Some(2)]);

    // Destroyed when no more can come, a player takes over one of the last.
    let few = fleet(3, 1, Skill::Regular);
    let mut w = World::with_rules(Rules { fleets: [few; 2], waves: 0, squad: 2, ..Rules::skirmish() }, 8);
    let mut me = w.take_ship(Team::Blue).unwrap();
    assert_eq!(w.squad(me).iter().filter(|&&id| id != battle_core::sim::NO_TARGET).count(), 2);
    let mut flown = vec![me];
    for _ in 0..4 {
        w.ships.iter_mut().filter(|s| s.team == Team::Red).for_each(|s| s.god = true);
        w.ships[me].hull = 0.0;
        for _ in 0..3 {
            w.order(me, Input::default());
            me = w.change_ship(me);
            w.step();
        }
        flown.push(me);
    }
    flown.dedup();
    assert_eq!(flown.len(), 4, "{flown:?}");
    assert_eq!(w.ships[me].class, Class::Frigate);
}

#[test]
fn better_pilots_win() {
    for (skills, seed) in [([Skill::Rookie, Skill::Regular], 1), ([Skill::Regular, Skill::Ace], 2)] {
        let rules = Rules { fleets: skills.map(|s| fleet(50, 2, s)), minutes: 5, goal: 0, waves: ENDLESS, ..Rules::battle() };
        let mut w = World::with_rules(rules, seed);
        play(&mut w, 6);
        println!("{skills:?}: {:?}", w.score);
        assert!(w.score[1] as f32 > 1.25 * w.score[0] as f32);
    }
}

#[test]
fn toughness_and_jumps_follow_the_rules() {
    let lasts = |damage, shield, hull| {
        let rules = Rules { fleets: [fleet(60, 3, Skill::Regular); 2], minutes: 4, waves: ENDLESS, goal: 0, damage, shield, hull, jumps: false, ..Rules::battle() };
        let mut w = World::with_rules(rules, 11);
        let mut jumped = false;
        while w.outcome.is_none() {
            w.step();
            jumped |= w.ships.iter().any(|s| s.hull > 0.0 && s.fold.is_some());
        }
        assert!(!jumped);
        if shield == 0.0 {
            assert!(w.ships.iter().all(|s| s.shield == 0.0));
        }
        w.score[0] + w.score[1]
    };
    let (usual, soft, hard) = (lasts(1.0, 1.0, 1.0), lasts(2.0, 0.0, 0.5), lasts(0.5, 2.0, 2.0));
    println!("points in 4 min: usual {usual}, fragile {soft}, tough {hard}");
    assert!(soft > usual && usual > hard);
}

#[test]
fn friendly_fire_is_for_players_only() {
    for on in [false, true] {
        let rules = Rules { fleets: [fleet(3, 0, Skill::Regular), fleet(1, 0, Skill::Regular)], squad: 0, friendly_fire: on, ..Rules::battle() };
        let mut w = World::with_rules(rules, 12);
        let me = w.take_ship(Team::Blue).unwrap();
        let friend = (0..w.ships.len()).find(|&i| i != me && w.ships[i].team == Team::Blue).unwrap();
        for _ in 0..240 {
            let mine = w.ships[me].body;
            let f = &mut w.ships[friend];
            f.body.pos = mine.pos + mine.forward() * 300.0;
            f.body.vel = mine.vel;
            w.order(me, Input { fire: true, throttle: 200, ..Input::default() });
            w.step();
        }
        assert_eq!(w.ships[friend].hull < 100.0, on);
        assert_eq!(w.score, [0; 2]);
    }
}

fn with_mothers(frigates: u32, fighters: u32) -> Rules {
    let fleet = Fleet { fighters, frigates, motherships: 1, skill: Skill::Regular };
    Rules { fleets: [fleet; 2], minutes: 20, ..Rules::default() }
}

#[test]
fn motherships_fight_for_a_while_and_do_not_come_back() {
    let mut w = World::with_rules(Rules { waves: 3, ..with_mothers(5, 145) }, 1);
    w.fold_in();
    let mothers: Vec<usize> = (0..w.ships.len()).filter(|&i| w.ships[i].class == Class::Mothership).collect();
    assert_eq!(mothers.len(), 2);
    let (mut lost, mut salvos, mut seconds) = (None, 0, 0);
    // Until a minute after one is destroyed.
    while seconds < 20 * 60 && lost.is_none_or(|(_, at)| seconds < at + 60) {
        for _ in 0..60 {
            let before = w.ships[mothers[0]].volleys;
            w.step();
            salvos += (w.ships[mothers[0]].volleys != before) as u32;
        }
        seconds += 1;
        if seconds > 15 && lost.is_none() {
            lost = mothers.iter().find(|&&m| w.ships[m].hull <= 0.0).map(|&m| (m, seconds));
        }
        assert!(lost.is_none_or(|(m, _)| w.ships[m].hull <= 0.0), "it came back");
    }
    println!("{lost:?}, {salvos} salvos, {:?}", w.score);
    assert!(lost.is_none_or(|(_, at)| at > 180) && salvos > 30);
}
