use battle_core::bits::{BitReader, BitWriter};
use battle_core::client::ClientView;
use battle_core::math::{Quat, Rng, Vec3};
use battle_core::protocol::ClientPacket;
use battle_core::server::Replicator;
use battle_core::sim::{Class, Input, Team, World};
use battle_core::state::NetState;

const TICKS_PER_SEND: u32 = 3;

fn random_state(r: &mut Rng) -> NetState {
    let q = Quat { x: r.range(-1.0, 1.0), y: r.range(-1.0, 1.0), z: r.range(-1.0, 1.0), w: r.range(-1.0, 1.0) };
    let hp = [r.next_u32() as u8 & 15, r.next_u32() as u8 & 15, r.next_u32() as u8 & 15];
    NetState::new(
        r.in_box(16_000.0), r.in_box(500.0), q.normalized(), hp,
        r.next_u32() as u8, r.next_u32() as u8, r.next_u32() as u16 & 1023,
        Class::Fighter, Team::Red,
    )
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
        let s = NetState::new(Vec3::ZERO, Vec3::ZERO, q, [15; 3], 0, 0, 0, Class::Fighter, Team::Blue);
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
        if i % 2 == 0 {
            // A plausible small change.
            s = base;
            s.pos[0] = (s.pos[0] + 7).min(500_000);
            s.vel[1] = (s.vel[1] - 100).max(-8000);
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

/// With a third of packets lost and others late, the client never fails to
/// decode, and whatever it shows for a given tick is exactly the host's state.
#[test]
fn heavy_loss_never_corrupts() {
    let mut r = Rng::new(4);
    let mut world = World::new(1, 2, 60, 5);
    let mut host = Replicator::new(0, 700, TICKS_PER_SEND);
    let mut client = ClientView::default();
    let mut late: Vec<Vec<u8>> = Vec::new();
    let mut truth = vec![Vec::new()];
    let mut checked = 0;
    for _ in 0..60 * 60 {
        world.step();
        let mut now = Vec::new();
        world.net_states(&mut now);
        if world.tick.is_multiple_of(TICKS_PER_SEND) {
            let packet = host.build(world.tick, &now);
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
                host.receive(&client.build(Input::default()));
            }
            for id in 0..client.ship_slots() {
                if let Some((t, s)) = client.known(id) {
                    assert_eq!(*s, truth[(t / TICKS_PER_SEND) as usize][id]);
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 50_000);
}

#[test]
fn garbage_is_refused_without_a_crash() {
    let mut r = Rng::new(6);
    let mut world = World::new(1, 1, 30, 5);
    let mut host = Replicator::new(0, 1200, 1);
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
        let mut p = host.build(world.tick, &states);
        let mut ack = client.build(Input::default());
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
