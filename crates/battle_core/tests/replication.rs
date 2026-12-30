use battle_core::guns::Hand;
use battle_core::bits::{BitReader, BitWriter};
use battle_core::client::ClientView;
use battle_core::math::{Quat, Rng, Vec3};
use battle_core::parts::{PARTS, ZONES, parts};
use battle_core::protocol::{ClientPacket, InputQueue, Own};
use battle_core::server::Replicator;
use battle_core::sim::{Body, Class, Flight, Input, Squad, Task, Team, World};
use battle_core::state::{Fold, NetState, Pilot, pack_dir};

const TICKS_PER_SEND: u32 = 3;

fn some_parts(r: &mut Rng, class: Class) -> [u8; PARTS] {
    let count = parts(class, Team::Red).len();
    std::array::from_fn(|i| if i < count { r.next_u32() as u8 & 7 } else { 0 })
}

fn some_zones(r: &mut Rng) -> [u8; ZONES] {
    std::array::from_fn(|_| r.next_u32() as u8 & 7)
}

fn random_state(r: &mut Rng) -> NetState {
    let q = Quat { x: r.range(-1.0, 1.0), y: r.range(-1.0, 1.0), z: r.range(-1.0, 1.0), w: r.range(-1.0, 1.0) };
    let hull = r.next_u32() as u8 & 15;
    let class = if r.unit() < 0.5 { Class::Fighter } else { Class::Frigate };
    let (volleys, salvo, gun) = if class == Class::Frigate { (r.next_u32() as u8 & 7, r.next_u32() as u8 & 15, pack_dir(r.in_box(1.0))) } else { (0, 0, [0; 3]) };
    let state = NetState::new(
        &Body { pos: r.in_box(16_000.0), vel: r.in_box(500.0), rot: q.normalized(), ..Body::default() }, hull, some_parts(r, class),
        r.next_u32() as u8, r.next_u32() as u8, r.next_u32() as u16 & 1023,
        class, Team::Red, [Pilot::Computer, Pilot::Wingman, Pilot::Human][r.next_u32() as usize % 3],
    );
    let shield = if class == Class::Frigate { r.next_u32() as u8 & 15 } else { 0 };
    let fold = (class == Class::Frigate && r.unit() < 0.5).then(|| Fold::new(r.in_box(15_000.0), r.next_u32()));
    let zones = if class == Class::Frigate { some_zones(r) } else { state.zones };
    NetState { volleys, salvo, gun, shield, fold, zones, ..state }
}

#[test]
fn bits_round_trip() {
    let mut r = Rng::new(1);
    let vals: Vec<(u32, u32)> = (0..5000)
        .map(|_| {
            let bits = 1 + r.next_u32() % 32;
            (r.next_u32() >> (32 - bits), bits)
        })
        .collect();
    let mut w = BitWriter::default();
    vals.iter().for_each(|&(v, b)| w.write(v, b));
    let bytes = w.finish();
    let mut rd = BitReader::new(&bytes);
    for (v, b) in vals {
        assert_eq!(rd.read(b), Some(v));
    }
    assert_eq!(rd.read(32), None);
}

#[test]
fn rotation_survives_packing() {
    let mut r = Rng::new(2);
    for _ in 0..2000 {
        let q = Quat { x: r.range(-1.0, 1.0), y: r.range(-1.0, 1.0), z: r.range(-1.0, 1.0), w: r.range(-1.0, 1.0) }.normalized();
        let s = NetState::new(&Body { rot: q, ..Body::default() }, 15, [7; PARTS], 0, 0, 0, Class::Fighter, Team::Blue, Pilot::Computer);
        let gap = q.rotate(Vec3::FORWARD) - s.rotation().rotate(Vec3::FORWARD);
        assert!(gap.length() < 0.005, "{q:?} became {:?}", s.rotation());
    }
}

#[test]
fn states_round_trip_against_any_base() {
    let mut r = Rng::new(3);
    for i in 0..5000 {
        let base = random_state(&mut r).extrapolated(i % 100);
        let mut s = random_state(&mut r);
        (s.class, s.volleys, s.salvo, s.gun, s.hand, s.shield) = (base.class, base.volleys, base.salvo, base.gun, base.hand, base.shield); // a ship never changes class
        s.parts = some_parts(&mut r, base.class);
        s.zones = if base.class == Class::Frigate { some_zones(&mut r) } else { base.zones };
        s.fold = (base.class == Class::Frigate && r.unit() < 0.5).then(|| Fold::new(r.in_box(15_000.0), r.next_u32()));
        if i % 2 == 0 {
            // A plausible small change.
            s = base;
            s.pos[0] = (s.pos[0] + 7).min(500_000);
            s.vel[1] = (s.vel[1] - 100).max(-8000);
            s.parts[1] = (s.parts[1] + 1) & 7;
            s.rot[2] = (s.rot[2] + 3).min(1023);
        }
        for b in [None, Some(&base)] {
            let mut w = BitWriter::default();
            s.write(&mut w, b);
            let bytes = w.finish();
            assert_eq!(NetState::read(&mut BitReader::new(&bytes), b), Some(s));
        }
    }
}

#[test]
fn orders_reach_the_host() {
    let mut squad = Squad { armed: false, tasks: [Task::Attack(7), Task::Cover, Task::Engage, Task::Formation], ..Squad::default() };
    (squad.locks[0], squad.locks[2]) = (7, 1000);
    let now = Input { squad, target: 9, helm: true, warp: true, fold: Some([-4095, 12, 4095]), stand: true, hand: Some(Hand { gun: 9, dir: pack_dir(Vec3::FORWARD), fire: true }), flight: Flight::Agile, ..Input::default() };
    let before = Input { squad: Squad::default(), helm: false, stand: false, fold: None, hand: None, exit: Some(true), ..now };
    let p = ClientPacket { ack: 1, ack_bits: 1, newest_input: 4, inputs: [now, now, before, before] };
    assert_eq!(ClientPacket::decode(&p.encode()), Some(p));
}

/// With a third of packets lost and others late, the client never fails to
/// decode, and whatever it shows for a given tick is exactly the host's state.
#[test]
fn heavy_loss_never_corrupts() {
    let mut r = Rng::new(4);
    let mut world = World::new(1, 2, 60, 5);
    let mut host = Replicator::new(700, TICKS_PER_SEND);
    let mut client = ClientView::default();
    let mut late: Vec<Vec<u8>> = Vec::new();
    let mut truth = vec![Vec::new()];
    let (mut checked, mut wrecks) = (0, 0);
    for _ in 0..60 * 60 {
        world.step();
        let mut now = Vec::new();
        world.net_states(&mut now);
        if world.tick.is_multiple_of(TICKS_PER_SEND) {
            let packet = host.build(world.tick, &now, &world.wrecks, &Own::of(&world, 0, 0));
            assert!(packet.len() <= 700);
            truth.push(now);
            match r.next_u32() % 6 {
                0 | 1 => {}
                2 => late.push(packet),
                _ => {
                    client.receive(&packet).expect("decodable");
                    if r.next_u32() % 3 == 0 && !late.is_empty() {
                        client.receive(&late.remove(0)).expect("late packet decodable");
                    }
                }
            }
            if r.next_u32() % 3 != 0 {
                client.input(Input::default());
                host.receive(&client.build());
            }
            // Wrecks arrive a little late, but all of them do.
            for w in world.wrecks.iter().filter(|w| w.born + 180 < client.tick) {
                assert!(client.wrecks().contains(w), "{} from {} at {}", w.serial, w.born, world.tick);
                wrecks += 1;
            }
            for id in 0..client.ship_slots() {
                if let Some((t, s)) = client.known(id) {
                    assert_eq!(*s, truth[(t / TICKS_PER_SEND) as usize][id]);
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 50_000 && wrecks > 100);
}

#[test]
fn garbage_is_refused_without_a_crash() {
    let mut r = Rng::new(6);
    let mut world = World::new(1, 1, 30, 5);
    let mut host = Replicator::new(1200, 1);
    let mut client = ClientView::default();
    let mut states = Vec::new();
    for _ in 0..20_000 {
        let junk: Vec<u8> = (0..r.next_u32() % 100).map(|_| r.next_u32() as u8).collect();
        client.receive(&junk);
        host.receive(&junk);
        ClientPacket::decode(&junk);
    }
    // Damaged versions of real packets go further into the decoder.
    let mut client = ClientView::default();
    for _ in 0..2000 {
        world.step();
        world.net_states(&mut states);
        let mut p = host.build(world.tick, &states, &world.wrecks, &Own::of(&world, 0, 0));
        client.input(Input::default());
        let mut ack = client.build();
        host.receive(&ack);
        let (i, j) = (r.next_u32() as usize % p.len(), r.next_u32() as usize % ack.len());
        client.receive(&p);
        p[i] ^= r.next_u32() as u8;
        ack[j] ^= r.next_u32() as u8;
        ClientView::default().receive(&p);
        client.receive(&p);
        host.receive(&ack);
    }
}

/// The player's machine foresees exactly where the host will put their ship,
/// even with a delay and lost packets, as long as the inputs get there in time.
#[test]
fn own_ship_is_predicted_exactly() {
    let mut r = Rng::new(8);
    let mut world = World::new(1, 0, 0, 5);
    let mut host = Replicator::new(1000, 2);
    let mut client = ClientView::default();
    let mut queue = InputQueue::default();
    let (mut to_host, mut to_client) = (Vec::new(), Vec::new());
    let mut foreseen = std::collections::HashMap::new();
    let (mut states, mut checked) = (Vec::new(), 0);
    let mut last_loss = 0;
    const DELAY: u32 = 5;
    for n in 0..3000u32 {
        // Player.
        while to_client.first().is_some_and(|(due, _)| *due <= n) {
            let (_, p): (u32, Vec<u8>) = to_client.remove(0);
            client.receive(&p).unwrap();
        }
        let input = Input { pitch: (r.next_u32() % 200) as i8, yaw: 90, roll: (n % 90) as i8 - 45, throttle: 200, boost: n % 300 < 60, flight: if n / 200 % 2 == 0 { Flight::Agile } else { Flight::Plane }, brake: n % 150 < 50, ..Input::default() };
        client.input(input);
        if client.own().is_some_and(|o| o.input_done > 0) {
            let p = client.predict().unwrap();
            foreseen.insert(n + 1, p.body);
        }
        if n % 2 == 0 {
            // Never two lost packets in a row, which redundancy cannot cover.
            if r.next_u32() % 10 != 0 || n - last_loss < 6 {
                to_host.push((n + DELAY, client.build()));
            } else {
                last_loss = n;
            }
        }
        // Host.
        while to_host.first().is_some_and(|(due, _)| *due <= n) {
            let (_, p) = to_host.remove(0);
            host.receive(&p).unwrap().into_iter().for_each(|(k, i)| queue.push(k, i));
        }
        if n > 20 || queue.done > 0 {
            world.ships[0].input = queue.take();
        }
        world.step();
        if let Some(b) = foreseen.get(&queue.done) {
            assert!((b.pos - world.ships[0].body.pos).length() < 12.0, "input {}", queue.done);
            checked += ((b.pos - world.ships[0].body.pos).length() < 0.01) as u32;
        }
        world.net_states(&mut states);
        if world.tick.is_multiple_of(2) {
            to_client.push((n + DELAY, host.build(world.tick, &states, &world.wrecks, &Own::of(&world, 0, queue.done))));
        }
    }
    assert!(checked > 2500, "exact only {checked} times");
}
