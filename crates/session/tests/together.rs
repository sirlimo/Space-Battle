use std::time::{Duration, Instant};

use battle_core::client::ClientView;
use battle_core::rules::{Fleet, Rules, Skill};
use battle_core::sim::{Input, Team};
use battle_core::state::Pilot;
use session::host::{Host, Settings};
use session::internet::{Code, InternetGuest, InternetHost};
use session::link::{GuestLink, Status, memory};

fn small() -> Settings {
    let fleet = Fleet { fighters: 20, frigates: 1, motherships: 0, skill: Skill::Regular };
    Settings { rules: Rules { fleets: [fleet; 2], ..Rules::default() }, max_players: 2, cooperative: true, side: Team::Blue, seed: 1 }
}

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
    let host = Host::start(small(), vec![Box::new(host_side), Box::new(internet)]);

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
fn another_battle_starts_with_the_same_players() {
    let (host_side, mut own) = memory();
    let host = Host::start(small(), vec![Box::new(host_side)]);
    let before = play(&mut own, Duration::from_secs(1));
    host.restart();
    let mut view = before;
    let end = Instant::now() + Duration::from_secs(2);
    let tick = view.tick;
    while Instant::now() < end {
        own.poll().iter().for_each(|p| view.receive(p).expect("readable packet"));
        view.input(Input { throttle: 255, ..Input::default() });
        own.send(view.build());
        std::thread::sleep(Duration::from_millis(16));
    }
    let me = view.own().unwrap();
    assert!(view.tick > tick + 60 && me.score == [0; 2]);
    let (_, state) = view.known(me.ship as usize).unwrap();
    assert!(state.alive() && state.pilot == Pilot::Human && state.team == Team::Blue);
}

#[test]
fn bad_codes_are_refused() {
    for text in ["", "hello", "@127.0.0.1:1", "abcd@nowhere"] {
        assert!(Code::parse(text).is_none(), "{text}");
    }
}

/// The team of each player after the host's asks for one, then the friend.
fn sides(settings: Settings, asked: [Option<Team>; 2]) -> [Team; 2] {
    let ((a, mut own), (b, mut friend)) = (memory(), memory());
    let _host = Host::start(settings, vec![Box::new(a), Box::new(b)]);
    let mut views = [ClientView::default(), ClientView::default()];
    for _ in 0..90 {
        for (view, (link, side)) in views.iter_mut().zip([(&mut own as &mut dyn GuestLink, asked[0]), (&mut friend, asked[1])]) {
            link.poll().iter().for_each(|p| view.receive(p).expect("readable packet"));
            view.input(Input { throttle: 255, side, ..Input::default() });
            link.send(view.build());
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    views.map(|v| {
        let (_, s) = v.known(v.own().unwrap().ship as usize).unwrap();
        assert!(s.pilot == Pilot::Human);
        s.team
    })
}

#[test]
fn players_choose_their_side() {
    use Team::{Blue, Red};
    let red = Settings { side: Red, ..small() };
    assert_eq!(sides(red, [None, None]), [Red, Red]);
    // Together, the friend follows the host.
    assert_eq!(sides(red, [Some(Blue), Some(Red)]), [Blue, Blue]);
    let apart = Settings { cooperative: false, ..red };
    assert_eq!(sides(apart, [None, None]), [Red, Blue]);
    assert_eq!(sides(apart, [None, Some(Red)]), [Red, Red]);
    assert_eq!(sides(apart, [Some(Blue), Some(Red)]), [Blue, Red]);
}
