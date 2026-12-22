//! Load test: one host, many simulated players, over real UDP sockets on this
//! machine with added delay and packet loss. Prints what the host spends and
//! how close each player's view is to the real battle.

mod bot;
mod stats;

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use battle_core::protocol::{InputQueue, Own};
use battle_core::server::Replicator;
use battle_core::sim::{TICK_RATE, World};
use battle_core::state::NetState;
use bot::{Bot, Network};
use stats::{Samples, ViewStats};

/// Bytes added to every packet by IPv4 and UDP.
const HEADERS: usize = 28;
/// The first seconds are not measured: everyone is still connecting.
const WARM_UP: u32 = 3;
/// Played before anyone connects, so that the fleets are already fighting.
const HEAD_START: u32 = 25;

pub struct Options {
    players: usize,
    frigates: usize,
    fighters: usize,
    max_bytes: usize,
    rate: u32,
    seconds: u32,
    network: Network,
}

fn options() -> Options {
    let mut o = Options {
        players: 40,
        frigates: 10,
        fighters: 290,
        max_bytes: 1080,
        rate: 30,
        seconds: 60,
        network: Network { loss: 0.02, delay_ms: 40.0, jitter_ms: 15.0 },
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    for pair in args.chunks(2) {
        let usage = "options: --players --frigates --fighters --bytes --rate (20, 30 or 60 packets/s) --seconds --loss (%) --delay (ms) --jitter (ms)";
        let [name, value] = pair else { panic!("{usage}") };
        let v: f32 = value.parse().expect(usage);
        match name.as_str() {
            "--players" => o.players = v as usize,
            "--frigates" => o.frigates = v as usize,
            "--fighters" => o.fighters = v as usize,
            "--bytes" => o.max_bytes = v as usize,
            "--rate" => o.rate = v as u32,
            "--seconds" => o.seconds = v as u32,
            "--loss" => o.network.loss = v / 100.0,
            "--delay" => o.network.delay_ms = v,
            "--jitter" => o.network.jitter_ms = v,
            _ => panic!("{usage}"),
        }
    }
    o
}

/// The host's real states for recent ticks, to compare with players' views.
pub struct Truth(Vec<Mutex<(u32, Arc<Vec<NetState>>)>>);

impl Truth {
    fn new() -> Truth {
        Truth((0..256).map(|_| Mutex::default()).collect())
    }
    fn set(&self, tick: u32, states: Vec<NetState>) {
        *self.0[tick as usize % 256].lock().unwrap() = (tick, Arc::new(states));
    }
    pub fn get(&self, tick: u32) -> Option<Arc<Vec<NetState>>> {
        let slot = self.0[tick as usize % 256].lock().unwrap();
        (slot.0 == tick).then(|| slot.1.clone())
    }
}

#[derive(Default)]
struct HostStats {
    simulate: Samples,
    receive: Samples,
    send: Samples,
    total: Samples,
    out_bytes: u64,
    in_bytes: u64,
    packet_sizes: Samples,
    second_peak: u64,
    late_ticks: u32,
    shots: Samples,
}

fn main() {
    let o = options();
    println!(
        "{} players + {} frigates + {} fighters, {} packets/s of {} bytes at most, {:.0} ms ± {:.0} each way, {:.0}% loss, {} s",
        o.players, o.frigates, o.fighters, o.rate, o.max_bytes, o.network.delay_ms, o.network.jitter_ms,
        o.network.loss * 100.0, o.seconds
    );
    let host_socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let host_addr = host_socket.local_addr().unwrap();
    host_socket.set_nonblocking(true).unwrap();
    let truth = Arc::new(Truth::new());
    let stop = Arc::new(AtomicBool::new(false));

    let mut bots: Vec<Bot> = (0..o.players).map(|i| Bot::new(i, host_addr, o.network)).collect();
    let addrs: Vec<SocketAddr> = bots.iter().map(Bot::address).collect();
    let second_half = bots.split_off(o.players / 2);
    let threads: Vec<_> = [bots, second_half]
        .into_iter()
        .map(|mut group| {
            let (truth, stop) = (truth.clone(), stop.clone());
            thread::spawn(move || {
                let mut view = ViewStats::default();
                while !stop.load(Ordering::Relaxed) {
                    for b in &mut group {
                        b.update(&truth, &mut view, (HEAD_START + WARM_UP) * TICK_RATE);
                    }
                    thread::sleep(Duration::from_millis(1));
                }
                view.packets = group.iter().map(|b| b.packets).sum();
                view.refused = group.iter().map(|b| b.refused).sum();
                view
            })
        })
        .collect();

    let (host, world) = run_host(&o, &host_socket, &addrs, &truth);
    stop.store(true, Ordering::Relaxed);
    let mut view = ViewStats::default();
    for t in threads {
        view.merge(t.join().unwrap());
    }
    report(&o, host, view, &world);
}

fn run_host(o: &Options, socket: &UdpSocket, addrs: &[SocketAddr], truth: &Truth) -> (HostStats, World) {
    let ticks_per_send = TICK_RATE / o.rate;
    let mut world = World::new(o.players, o.frigates, o.fighters, 42);
    for _ in 0..HEAD_START * TICK_RATE {
        world.step();
    }
    let mut links: Vec<Replicator> = (0..o.players).map(|_| Replicator::new(o.max_bytes, ticks_per_send)).collect();
    let mut inputs: Vec<InputQueue> = (0..o.players).map(|_| InputQueue::default()).collect();
    let mut st = HostStats::default();
    let mut buf = [0u8; 2048];
    let mut second_bytes = 0;
    let start = Instant::now();
    for n in 1..=(o.seconds + WARM_UP) * TICK_RATE {
        let due = start + Duration::from_secs_f64(n as f64 / TICK_RATE as f64);
        thread::sleep(due.saturating_duration_since(Instant::now()));
        let measured = n > WARM_UP * TICK_RATE;

        let t0 = Instant::now();
        // An error only means that nothing more is waiting.
        while let Ok((len, from)) = socket.recv_from(&mut buf) {
            // The simulated players' addresses are known in advance.
            let Some(i) = addrs.iter().position(|a| *a == from) else { continue };
            if measured {
                st.in_bytes += (len + HEADERS) as u64;
            }
            for (number, input) in links[i].receive(&buf[..len]).into_iter().flatten() {
                inputs[i].push(number, input);
            }
        }
        let t1 = Instant::now();
        for (ship, queue) in world.ships.iter_mut().zip(&mut inputs) {
            ship.input = queue.take();
        }
        world.step();
        let mut states = Vec::new();
        world.net_states(&mut states);
        let t2 = Instant::now();
        // Players are served in turn, so that the upload has no spikes.
        for (i, link) in links.iter_mut().enumerate() {
            if (n + i as u32).is_multiple_of(ticks_per_send) {
                let s = &world.ships[i];
                let own = Own {
                    ship: i as u16,
                    input_done: inputs[i].done,
                    body: s.body,
                    engine_share: s.engine_share(),
                    kills: s.kills,
                    score: world.score,
                };
                let packet = link.build(world.tick, &states, &own);
                socket.send_to(&packet, addrs[i]).unwrap();
                second_bytes += (packet.len() + HEADERS) as u64;
                if measured {
                    st.out_bytes += (packet.len() + HEADERS) as u64;
                    st.packet_sizes.add(packet.len() as f32);
                }
            }
        }
        let t3 = Instant::now();
        truth.set(world.tick, states);
        if n.is_multiple_of(TICK_RATE) {
            if measured {
                st.second_peak = st.second_peak.max(second_bytes);
            }
            second_bytes = 0;
        }
        if measured {
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f32() * 1000.0;
            st.receive.add(ms(t0, t1));
            st.simulate.add(ms(t1, t2));
            st.send.add(ms(t2, t3));
            st.total.add(ms(t0, t3));
            st.shots.add(world.shots_in_flight() as f32);
            st.late_ticks += (ms(t0, t3) > 1000.0 / TICK_RATE as f32) as u32;
        }
    }
    (st, world)
}

fn report(o: &Options, mut h: HostStats, mut v: ViewStats, world: &World) {
    let mbps = |bytes: u64| bytes as f64 * 8.0 / 1e6 / o.seconds as f64;
    let ships = o.players + o.frigates + o.fighters;
    // Position, rotation, velocity as 32-bit floats, and 8 bytes for the rest.
    let naive = (ships * 48 * o.rate as usize * o.players) as f64 * 8.0 / 1e6;
    println!("\nHOST NETWORK");
    println!("  upload    {:.2} Mbit/s average, {:.2} in the busiest second", mbps(h.out_bytes), h.second_peak as f64 * 8.0 / 1e6);
    println!("  download  {:.2} Mbit/s", mbps(h.in_bytes));
    println!("  per player {:.0} kbit/s down, {:.0} kbit/s up", mbps(h.out_bytes) * 1000.0 / o.players as f64, mbps(h.in_bytes) * 1000.0 / o.players as f64);
    println!("  packet size: median {:.0}, 95% {:.0}", h.packet_sizes.at(0.5), h.packet_sizes.at(0.95));
    println!("  sending everything uncompressed would take {naive:.0} Mbit/s");
    println!("HOST PROCESSOR (one core, {:.1} ms available per tick)", 1000.0 / TICK_RATE as f32);
    for (name, s) in [("receive", &mut h.receive), ("simulate", &mut h.simulate), ("send", &mut h.send), ("total", &mut h.total)] {
        println!("  {name:<9} median {:.2} ms, 99% {:.2} ms, worst {:.2} ms", s.at(0.5), s.at(0.99), s.at(1.0));
    }
    println!("  ticks over budget: {}, shots in flight: median {:.0}, most {:.0}", h.late_ticks, h.shots.at(0.5), h.shots.at(1.0));
    println!("BATTLE");
    let kills = |human: bool| world.ships.iter().filter(|s| s.human == human).map(|s| s.kills).sum::<u32>();
    println!("  ships destroyed by players: {}, by the computer: {}", kills(true), kills(false));
    v.print();
}
