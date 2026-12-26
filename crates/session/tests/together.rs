use std::time::{Duration, Instant};

use battle_core::client::ClientView;
use battle_core::sim::{Input, Team};
use battle_core::state::Pilot;
use session::host::{Host, Settings};
use session::internet::{Code, InternetGuest, InternetHost};
use session::link::{GuestLink, Status, memory};

const SMALL: Settings = Settings { frigates: 2, fighters: 40, max_players: 2, cooperative: true, seed: 1 };

/// Flies straight at full speed until the time is up or the link is lost.
fn play(link: &mut dyn GuestLink, time: Duration) -> ClientView {
    let mut view = ClientView::default();
    let end = Instant::now() + time;
    let mut n = 0;
    while Instant::now() < end && !matches!(link.status(), Status::Lost(_)) {
        for p in link.poll() {
            view.receive(&p).expect("readable packet");
        }
        n += 1;
        view.input(Input { throttle: 255, ..Input::default() });
        if n % 2 == 0 {
            link.send(view.build());
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    view
}

#[test]
fn friends_join_over_the_network_and_leave() {
    let internet = InternetHost::open().unwrap();
    let code = internet.local_code().unwrap();
    let (host_side, mut own) = memory();
    let host = Host::start(SMALL, vec![Box::new(host_side), Box::new(internet)]);

    let mut friend = InternetGuest::join(Code::parse(&code).unwrap()).unwrap();
    let friend_view = std::thread::scope(|s| {
        let own_view = s.spawn(|| play(&mut own, Duration::from_secs(4)));
        let friend_view = play(&mut friend, Duration::from_secs(4));
        assert_eq!(host.players(), 2, "{:?}", friend.status());
        // The battle is full: a third player is told so.
        let mut third = InternetGuest::join(Code::parse(&code).unwrap()).unwrap();
        play(&mut third, Duration::from_secs(5));
        assert_eq!(third.status(), Status::Lost("La partie est complète.".into()));
        let own_view = own_view.join().unwrap();
        assert_ne!(own_view.own().unwrap().ship, friend_view.own().unwrap().ship);
        friend_view
    });

    assert!(matches!(friend.status(), Status::Connected { relayed: false, .. }), "{:?}", friend.status());
    let me = friend_view.own().unwrap();
    assert!(me.input_done > 100, "the host used {} inputs", me.input_done);
    assert_eq!(friend_view.ship_slots(), 42);
    let (_, state) = friend_view.known(me.ship as usize).unwrap();
    assert!(state.pilot == Pilot::Human && state.team == Team::Blue);

    drop(friend);
    let end = Instant::now() + Duration::from_secs(5);
    while host.players() > 1 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(host.players(), 1);

    // A player whose host closes the game is told.
    let mut other = InternetGuest::join(Code::parse(&code).unwrap()).unwrap();
    play(&mut other, Duration::from_secs(1));
    drop(host);
    play(&mut other, Duration::from_secs(5));
    assert_eq!(other.status(), Status::Lost("L'hôte a quitté la partie.".into()));
}

#[test]
fn bad_codes_are_refused() {
    for text in ["", "hello", "@127.0.0.1:1", "abcd@nowhere"] {
        assert!(Code::parse(text).is_none(), "{text}");
    }
}
