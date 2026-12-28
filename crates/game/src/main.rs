#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod battle;
#[cfg(feature = "film")]
mod film;
mod hud;
mod instruments;
mod mesh;
mod pilot;
mod render;
mod scene;
mod settings;
mod setup;
mod sound;
mod squad;
mod walk;

use std::sync::Arc;
use std::time::Instant;

use battle_core::ai::{Brain, lead};
use battle_core::math::Vec3;
use battle_core::parts::Kind;
use battle_core::sim::{Body, Class, FOLD_REACH, Input, NO_TARGET, SHOT_SPEED, TICK_RATE};
use battle_core::state::pack_place;
use session::host::{self, Host};
use session::internet::{Code, InternetGuest, InternetHost};
use session::link::{GuestLink, HostLink, Status, memory};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use battle::{Battle, Noise};
use pilot::{Keys, Pilot};
use hud::{Choice, Flight, Menu, Pause};
use render::{Renderer, Ui};
use scene::{Hands, Scene};
use settings::Settings;
use sound::Sounds;
use squad::{Key, Leader};
use walk::{Near, Walker};


/// Command-line options, for tests: `--solo`, `--host`, `--join CODE`, and
/// `--autopilot` to fly without anyone at the controls. `--model 40,20,420,0`
/// shows a frigate alone; the fourth number goes to 1 as it folds space and to 2 as
/// it comes out, the fifth is its team, and the sixth tells which parts are
/// destroyed, one bit each.
#[derive(Default)]
struct Arguments {
    start: Option<Start>,
    autopilot: bool,
    /// Shows only a frigate, see `Scene::show_frigate`.
    model: Option<[f32; 6]>,
}

enum Start {
    Alone,
    Host,
    Join(String),
}

fn arguments() -> Arguments {
    let mut out = Arguments::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--solo" => out.start = Some(Start::Alone),
            "--host" => out.start = Some(Start::Host),
            "--join" => out.start = args.next().map(Start::Join),
            "--model" => {
                let list = args.next().unwrap_or_default();
                let mut numbers = list.split(',').filter_map(|n| n.parse().ok());
                out.model = Some([40.0, 20.0, 420.0, 0.0, 0.0, 0.0].map(|usual| numbers.next().unwrap_or(usual)));
            }
            "--autopilot" => out.autopilot = true,
            _ => {}
        }
    }
    out
}

struct Game {
    battle: Battle,
    /// Present when this computer runs the battle.
    host: Option<Host>,
    code: Option<String>,
    paused: bool,
    age: f32,
    /// Nothing harms the player, see `Host::set_god`.
    god: bool,
}

struct Controls {
    keys: Keys,
    target: u16,
    /// The player wants the helm of a frigate, and for how long they have been
    /// in a fighter instead.
    helm: bool,
    waited: f32,
    pilot: Pilot,
    /// The ship flown, and which of its lives.
    ship: Option<(usize, u8)>,
    leader: Leader,
    /// At the helm: how long G has been held to choose how far to go, then the
    /// place asked for and how long to repeat it.
    reach: Option<f32>,
    fold: Option<([i16; 3], f32)>,
    rush: Option<Rush>,
    /// On their feet, on the bridge of their frigate.
    walk: Option<Walker>,
    /// How long E has been held on board.
    leaving: Option<f32>,
    /// The part of a frigate that the player aims at.
    part: Option<usize>,
    /// Used by the autopilot only.
    brain: Brain,
}

/// A fighter rushing ahead.
struct Rush {
    /// The ship to stop near.
    goal: Option<usize>,
    since: f32,
}

/// Seconds to hold E to leave a frigate from anywhere on board.
const HOLD_TO_LEAVE: f32 = 0.8;

/// A rush ends this far from its goal.
const RUSH_END: f32 = 1000.0;

/// How far a frigate goes once G has been held this long.
fn fold_reach(held: f32) -> f32 {
    (1500.0 + held * 2600.0).min(FOLD_REACH.1)
}

impl Controls {
    fn new() -> Controls {
        Controls {
            keys: Keys::default(),
            target: NO_TARGET,
            helm: false,
            waited: 0.0,
            pilot: Pilot::new(),
            ship: None,
            leader: Leader::new(),
            reach: None,
            fold: None,
            rush: None,
            walk: None,
            leaving: None,
            part: None,
            brain: Brain::default(),
        }
    }
}

struct App {
    arguments: Arguments,
    settings: Settings,
    saved: Settings,
    menu: Menu,
    controls: Controls,
    game: Option<Game>,
    scene: Scene,
    sounds: Option<Sounds>,
    screen: Option<Screen>,
    last: Instant,
}

struct Screen {
    window: Arc<Window>,
    renderer: Renderer,
    egui: egui::Context,
    input: egui_winit::State,
    captured: bool,
}

fn main() {
    let event_loop = EventLoop::new().expect("no display");
    let settings = Settings::load();
    let mut app = App {
        arguments: arguments(),
        saved: settings.clone(),
        settings,
        menu: Menu::default(),
        controls: Controls::new(),
        game: None,
        scene: Scene::new(),
        sounds: Sounds::new(),
        screen: None,
        last: Instant::now(),
    };
    event_loop.run_app(&mut app).expect("window system failed");
}

impl App {
    fn start(&mut self, start: Start) {
        self.menu.message = None;
        match self.open(start) {
            Ok(game) => {
                self.controls = Controls::new();
                self.scene = Scene::new();
                self.game = Some(game);
            }
            Err(why) => self.menu.message = Some(why),
        }
    }

    fn open(&self, start: Start) -> Result<Game, String> {
        let game = |link: Box<dyn GuestLink>, host, code| Game { battle: Battle::new(link), host, code, paused: false, age: 0.0, god: false };
        let (mut links, mut code): (Vec<Box<dyn HostLink>>, _) = (Vec::new(), None);
        match start {
            Start::Join(text) => {
                let code = Code::parse(&text).ok_or("Ce code n'est pas valable. Copie-le en entier.")?;
                return Ok(game(Box::new(InternetGuest::join(code)?), None, None));
            }
            Start::Host => {
                let internet = InternetHost::open()?;
                code = Some(internet.code());
                if self.arguments.autopilot {
                    println!("{}", internet.local_code().unwrap_or_default());
                }
                links.push(Box::new(internet));
            }
            Start::Alone => {}
        }
        let (host_side, own) = memory();
        links.insert(0, Box::new(host_side));
        let battle = host::Settings {
            rules: self.settings.rules.sound(),
            max_players: self.settings.players as usize,
            cooperative: self.settings.cooperative,
            seed: std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs()),
        };
        Ok(game(Box::new(own), Some(Host::start(battle, links)), code))
    }

    fn capture(&mut self, wanted: bool) {
        let Some(s) = &mut self.screen else { return };
        if s.captured == wanted {
            return;
        }
        if wanted {
            // Windows can only confine the pointer, other systems lock it.
            let done = s.window.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| s.window.set_cursor_grab(CursorGrabMode::Confined));
            s.captured = done.is_ok();
        } else {
            let _ = s.window.set_cursor_grab(CursorGrabMode::None);
            s.captured = false;
        }
        s.window.set_cursor_visible(!s.captured);
    }

    fn input(&mut self, dt: f32) -> Input {
        let Some(game) = &self.game else { return Input::default() };
        let c = &mut self.controls;
        let Some(me) = game.battle.me() else { return Input::default() };
        let aboard = me.state.class == Class::Frigate;
        let ship = game.battle.my_id().map(|id| (id, me.state.life));
        if ship != c.ship {
            c.ship = ship;
            c.pilot.restart(aboard);
            // The right button may now do something else.
            (c.keys.brake, c.keys.precise) = (false, false);
            (c.reach, c.fold, c.rush) = (None, None, None);
            (c.walk, c.leaving) = (None, None);
        }
        if aboard && !me.state.alive() && c.waited == 0.0 {
            // Once destroyed, they start again in a fighter unless they ask.
            (c.helm, c.waited) = (false, 1.0);
        } else if me.state.alive() {
            c.waited = if c.helm && !aboard { c.waited + dt } else { 0.0 };
            if c.waited > 2.0 {
                c.helm = false;
                c.leader.say("Aucune frégate disponible");
            }
        }
        if let Some(held) = &mut c.leaving {
            *held += dt;
            if *held > HOLD_TO_LEAVE {
                (c.leaving, c.helm) = (None, false);
            }
        }
        if !me.state.alive() {
            c.walk = None;
        }
        if let Some(w) = &mut c.walk {
            w.step(dt, &if game.paused { Keys::default() } else { c.keys });
            c.pilot.look = (me.rot * w.look()).normalized();
        }
        let sight = c.pilot.sight(me.rot);
        c.leader.update(dt, &game.battle.field(sight));
        c.target = game.battle.best_target(sight, &c.leader, c.target);
        let (target, squad) = (c.target, c.leader.orders());
        if let Some(held) = &mut c.reach {
            *held += dt;
        }
        c.fold = c.fold.map(|(to, left)| (to, left - dt)).filter(|f| f.1 > 0.0);
        if let Some(r) = &mut c.rush {
            r.since += dt;
            let goal = r.goal.and_then(|id| game.battle.alive_target(id as u16));
            let there = goal.is_some_and(|g| (g.pos - me.pos).dot(me.rot.rotate(Vec3::FORWARD)) < RUSH_END);
            // Refused by the ship, which was not ready.
            let refused = r.since > 0.6 && game.battle.warp <= 0.0;
            if there || refused || aboard || !me.state.alive() || game.battle.rush_blocked() {
                c.rush = None;
            }
        }
        let (warp, fold) = (c.rush.is_some(), c.fold.map(|f| f.0));
        if self.arguments.autopilot {
            let flown = autopilot(&game.battle, c, (game.age * TICK_RATE as f32) as u32);
            return Input { squad, helm: c.helm, warp, fold, ..flown };
        }
        if c.walk.is_some() {
            return Input { target, squad, helm: c.helm, stand: true, ..Input::default() };
        }
        let near = game.battle.alive_target(target).filter(|t| {
            self.settings.help && (t.pos - me.pos).length() < me.state.class.specs().range
        });
        // Of a frigate, the part that the player aims at.
        let part = near.and_then(|t| game.battle.aimed_part(t, sight, SHOT_SPEED));
        if part.map(|p| p.0) != c.part {
            c.part = part.map(|p| p.0);
            c.pilot.forget_target();
        }
        let near = near.filter(|t| t.state.class == Class::Fighter || part.is_some());
        let lead = near.map(|t| lead(me.pos, part.map_or(t.pos, |p| p.1), t.vel, SHOT_SPEED));
        let keys = if game.paused { Keys::default() } else { c.keys };
        let flown = if aboard { c.pilot.steer(dt, me.rot, &keys) } else { c.pilot.fly(dt, me.rot, &keys, lead) };
        Input { target, squad, helm: c.helm, warp, fold, ..flown }
    }

    fn mouse(&mut self, dx: f32, dy: f32) {
        let c = &mut self.controls;
        let k = self.settings.sensitivity;
        let (right, down) = (dx * k, if self.settings.invert { -dy * k } else { dy * k });
        match &mut c.walk {
            Some(w) => w.mouse(right, down),
            None => c.pilot.mouse(right, down, &c.keys),
        }
    }

    /// Orders to the squad, given in flight only.
    fn command(&mut self, code: KeyCode, down: bool) {
        let c = &mut self.controls;
        let held = match code {
            KeyCode::KeyF => Some(Key::Lock),
            KeyCode::Digit2 => Some(Key::Attack),
            KeyCode::Digit3 => Some(Key::Cover),
            _ => None,
        };
        if !down {
            if code == KeyCode::KeyE && c.leaving.take().is_some() {
                self.stand_or_sit();
                return;
            }
            held.into_iter().for_each(|k| c.leader.release(k));
            if code == KeyCode::KeyG && let Some(held) = c.reach.take() {
                let Some(me) = self.game.as_ref().and_then(|g| g.battle.me()).filter(|m| m.state.alive()) else { return };
                let to = me.pos + c.pilot.sight(me.rot) * fold_reach(held);
                c.fold = Some((pack_place(to), 0.3));
                c.leader.say("L'espace se plie…");
            }
            return;
        }
        let Some(game) = self.game.as_mut().filter(|g| !g.paused) else { return };
        if code == KeyCode::KeyE {
            let Some(alive) = game.battle.me().map(|m| m.state.alive()) else { return };
            if !c.helm && alive && game.battle.frigate_near().is_none() {
                c.leader.say("Aucune frégate alliée libre à moins de 1,5 km");
                return;
            }
            if c.pilot.helm && alive {
                // A short press gets up or sits down, see `stand_or_sit`.
                c.leaving = Some(0.0);
                return;
            }
            c.helm = !c.helm;
            game.battle.noises.push(Noise::Order);
            return;
        }
        let Some(me) = game.battle.me().filter(|m| m.state.alive()) else { return };
        if code == KeyCode::KeyG && c.walk.is_some() {
            c.leader.say("Assieds-toi sur le siège d'amiral pour plier l'espace");
            return;
        }
        if code == KeyCode::KeyG {
            if !me.works(Kind::Drive) {
                c.leader.say(if c.pilot.helm { "Le trou noir est détruit : plus de saut" } else { "Le trou noir est détruit : impossible de foncer" });
                return;
            }
            if !game.battle.brief().jumps {
                c.leader.say("Les trous noirs sont verrouillés dans cette partie");
                return;
            }
            if c.pilot.helm {
                let rest = game.battle.fold_rest();
                if me.state.fold.is_some() {
                    c.leader.say("L'espace se plie déjà");
                } else if rest > 0.0 {
                    c.leader.say(&format!("Le trou noir se recharge : {:.0} s", rest.ceil()));
                } else {
                    c.reach = Some(0.0);
                }
            } else if c.rush.take().is_none() {
                if game.battle.warp < 0.0 {
                    c.leader.say(&format!("Le trou noir se recharge : {:.0} s", game.battle.rush_rest().ceil()));
                } else {
                    c.rush = Some(Rush { goal: game.battle.rush_goal(c.pilot.sight(me.rot)).map(|g| g.0), since: 0.0 });
                }
            }
            return;
        }
        match (held, code) {
            (Some(key), _) => c.leader.press(key, &game.battle.field(c.pilot.sight(me.rot))),
            (_, KeyCode::Digit1) => c.leader.recall(),
            (_, KeyCode::Space) => c.leader.change_formation(),
            (_, KeyCode::Digit4) => c.leader.engage(),
            (_, KeyCode::KeyX) => c.leader.unlock_all(),
            _ => return,
        }
        game.battle.noises.push(Noise::Order);
    }

    /// E on board: gets up from the admiral's seat, sits down on it again, or
    /// leaves by the door.
    fn stand_or_sit(&mut self) {
        let c = &mut self.controls;
        let Some(game) = &mut self.game else { return };
        let Some(me) = game.battle.me().filter(|m| m.state.alive()) else { return };
        match c.walk.as_ref().map(Walker::near) {
            None => {
                c.walk = Some(Walker::new((me.rot.conjugate() * c.pilot.look).normalized()));
                (c.reach, c.keys.fire, c.keys.precise) = (None, false, false);
                self.settings.cockpit = true;
                c.leader.say("L'équipage prend les commandes");
            }
            Some(Near::Seat) => {
                c.walk = None;
                c.pilot.sit();
                c.leader.say("Tu commandes la frégate");
            }
            Some(Near::Door) => c.helm = false,
            Some(Near::Nothing) => c.leader.say("Approche-toi du siège d'amiral ou de la porte"),
        }
        game.battle.noises.push(Noise::Order);
    }

    fn key(&mut self, code: KeyCode, down: bool, event_loop: &ActiveEventLoop) {
        self.command(code, down);
        let k = &mut self.controls.keys;
        // Places on the keyboard, not letters: Z Q S D on a French one.
        match code {
            KeyCode::KeyW => k.z = down,
            KeyCode::KeyS => k.s = down,
            KeyCode::KeyA | KeyCode::ArrowLeft => k.q = down,
            KeyCode::KeyD | KeyCode::ArrowRight => k.d = down,
            KeyCode::ArrowDown | KeyCode::KeyR => k.nose_up = down,
            KeyCode::ArrowUp | KeyCode::ControlLeft => k.nose_down = down,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => k.boost = down,
            KeyCode::KeyV if down && self.controls.walk.is_none() => self.settings.cockpit = !self.settings.cockpit,
            KeyCode::F9 if down => {
                if let Some(g) = &mut self.game {
                    let own = g.host.is_some();
                    g.god = own && !g.god;
                    self.controls.leader.say(match (own, g.god) {
                        (false, _) => "Mode dieu : seulement pour l'hôte",
                        (true, true) => "Mode dieu activé",
                        (true, false) => "Mode dieu désactivé",
                    });
                }
            }
            KeyCode::F11 if down => {
                if let Some(s) = &self.screen {
                    let full = s.window.fullscreen().is_none().then_some(Fullscreen::Borderless(None));
                    s.window.set_fullscreen(full);
                }
            }
            KeyCode::Escape if down => match &mut self.game {
                Some(g) => {
                    g.paused = !g.paused;
                    self.controls.leader.release_all();
                    self.controls.reach = None;
                }
                None if self.menu.back() => {}
                None => event_loop.exit(),
            },
            _ => {}
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(feature = "film")]
        if film::wanted() {
            film::shoot(self);
            event_loop.exit();
            return;
        }
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.25);
        self.last = now;

        let input = self.input(dt);
        if let Some(g) = &mut self.game {
            g.age += dt;
            if let Some(host) = &g.host {
                host.set_god(g.god);
            }
            g.battle.update(dt, input);
            let lost = match g.battle.status() {
                Status::Lost(why) => Some(why),
                // The host's computer was switched off or cut off without a word.
                _ if g.battle.me().is_some() && g.battle.silence > 10.0 => Some("La connexion avec l'hôte est perdue.".into()),
                _ => None,
            };
            if let Some(why) = lost {
                self.menu.message = Some(why);
                self.game = None;
            }
        }
        let playing = self.game.as_ref().is_some_and(|g| !g.paused && g.battle.me().is_some());
        let focused = self.screen.as_ref().is_some_and(|s| s.window.has_focus());
        self.capture(playing && focused && !self.arguments.autopilot);

        let frame = match &self.game {
            Some(g) if g.battle.me().is_some() => {
                self.scene.cockpit = self.settings.cockpit;
                self.scene.helm = g.battle.at_helm();
                self.scene.look = self.controls.pilot.look;
                self.scene.walk = self.controls.walk.as_ref().map(Walker::eye);
                let (c, k) = (&self.controls, &self.controls.keys);
                self.scene.target = c.target;
                if let Some(size) = self.screen.as_ref().map(|s| s.window.inner_size()) {
                    self.scene.aspect = size.width as f32 / size.height.max(1) as f32;
                }
                self.scene.hands = Hands {
                    stick: c.pilot.stick,
                    roll: k.d as i32 as f32 - k.q as i32 as f32,
                    throttle: c.pilot.throttle,
                    boost: k.boost,
                    brake: k.brake,
                    fire: k.fire,
                };
                self.scene.zoomed = self.controls.keys.precise && !g.paused && self.controls.walk.is_none();
                self.scene.build(&g.battle, dt)
            },
            _ => match self.arguments.model {
                Some(view) => self.scene.show_frigate(view, dt),
                None => self.scene.drift(dt),
            },
        };
        if let Some(s) = &mut self.sounds {
            let mut noises = Vec::new();
            let mut throttle = None;
            if let Some(g) = &mut self.game {
                noises = std::mem::take(&mut g.battle.noises);
                let alive = g.battle.me().filter(|m| m.state.alive());
                throttle = alive.map(|m| m.vel.length() / m.state.class.specs().speed);
            }
            s.update(&noises, self.scene.camera.pos, self.scene.camera.rot, throttle, self.settings.volume);
        } else if let Some(g) = &mut self.game {
            g.battle.noises.clear();
        }

        let Some(screen) = &mut self.screen else { return };
        let raw = screen.input.take_egui_input(&screen.window);
        let (mut choice, mut leave, mut resume) = (None, false, false);
        let mut sheet = Vec::new();
        let (menu, settings, controls, scene) = (&mut self.menu, &mut self.settings, &self.controls, &self.scene);
        let game = &mut self.game;
        let out = screen.egui.run_ui(raw, |ui| {
            let ctx = ui.ctx();
            match game {
                None if self.arguments.model.is_some() => {}
                None => choice = hud::menu(ctx, menu, settings),
                Some(g) if g.battle.me().is_none() => leave = hud::waiting(ctx),
                Some(g) => {
                    if let Some(me) = g.battle.me() {
                        scene::see_as(me.state.team);
                    }
                    let flight = Flight {
                        battle: &g.battle,
                        camera: &scene.camera,
                        pilot: &controls.pilot,
                        target: controls.target,
                        leader: &controls.leader,
                        hint: g.age < 30.0,
                        helm: controls.helm,
                        reach: controls.reach.map(fold_reach),
                        rush: controls.rush.as_ref().map(|r| r.goal),
                        walk: controls.walk.as_ref().map(Walker::near),
                        leaving: controls.leaving.map(|held| held / HOLD_TO_LEAVE),
                        god: g.god,
                        camera_outside: !scene.cockpit,
                    };
                    hud::flight(ctx, &flight);
                    sheet = instruments::draw(ctx, &flight);
                    if g.paused {
                        match hud::pause(ctx, settings, g.code.as_deref(), g.host.as_ref().map(Host::players), &mut g.god) {
                            Some(Pause::Resume) => resume = true,
                            Some(Pause::Again) => {
                                if let Some(h) = &g.host {
                                    h.restart();
                                }
                                resume = true;
                            }
                            Some(Pause::Leave) => leave = true,
                            None => {}
                        }
                    }
                }
            }
        });
        screen.input.handle_platform_output(&screen.window, out.platform_output);
        let ui = Ui {
            shapes: screen.egui.tessellate(out.shapes, out.pixels_per_point),
            sheet: screen.egui.tessellate(sheet, out.pixels_per_point),
            textures: out.textures_delta,
            pixels_per_point: out.pixels_per_point,
        };
        screen.renderer.draw(&self.scene.camera, &frame, ui);

        if leave {
            self.game = None;
        }
        if resume && let Some(g) = &mut self.game {
            g.paused = false;
        }
        match choice {
            Some(Choice::Alone) => self.start(Start::Alone),
            Some(Choice::Host) => {
                self.start(Start::Host);
                // Opens on the pause panel, where the code is.
                if let Some(g) = &mut self.game {
                    g.paused = true;
                }
            }
            Some(Choice::Join(code)) => self.start(Start::Join(code)),
            Some(Choice::Quit) => event_loop.exit(),
            None => {}
        }
        if self.settings != self.saved && self.game.as_ref().is_none_or(|g| !g.paused) {
            self.settings.save();
            self.saved = self.settings.clone();
        }
    }
}

fn autopilot(battle: &Battle, c: &mut Controls, tick: u32) -> Input {
    let (Some(me), Some(t)) = (battle.me(), battle.alive_target(c.target)) else {
        return Input { throttle: 200, ..Input::default() };
    };
    let body = Body { pos: me.pos, vel: me.vel, rot: me.rot, ..Body::default() };
    c.pilot.look = me.rot;
    let input = c.brain.dogfight(&body, t.pos, t.vel, tick).input(&body, c.target);
    if me.state.class == Class::Frigate {
        return Input { throttle: 200, fire: true, gun: battle_core::state::pack_dir(lead(me.pos, t.pos, t.vel, battle_core::guns::SHELL_SPEED)), ..Input::default() };
    }
    c.pilot.stick = [-input.roll as f32 / 127.0, input.pitch as f32 / 127.0];
    input
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.screen.is_some() {
            return;
        }
        let size = if self.arguments.model.is_some() || cfg!(feature = "film") { (1920.0, 1080.0) } else { (1280.0, 720.0) };
        let attributes = Window::default_attributes()
            .with_title("Space Battle")
            .with_inner_size(winit::dpi::LogicalSize::new(size.0, size.1));
        let window = Arc::new(event_loop.create_window(attributes).expect("no window"));
        let renderer = match Renderer::new(window.clone()) {
            Ok(r) => r,
            Err(why) => fail(&format!("Le jeu ne peut pas utiliser la carte graphique : {why}")),
        };
        window.set_title(&format!("Space Battle - {}", renderer.card));
        let egui = egui::Context::default();
        hud::style(&egui);
        let input = egui_winit::State::new(
            egui.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(renderer.max_texture_side()),
        );
        self.screen = Some(Screen { window, renderer, egui, input, captured: false });
        self.last = Instant::now();
        if let Some(start) = self.arguments.start.take() {
            self.start(start);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(s) = &mut self.screen else { return };
        let captured = s.captured;
        if !captured && !matches!(event, WindowEvent::RedrawRequested) {
            let _ = s.input.on_window_event(&s.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => s.renderer.resize(size.width, size.height),
            WindowEvent::RedrawRequested => self.frame(event_loop),
            WindowEvent::Focused(false) => {
                self.controls.keys = Keys::default();
                self.controls.leader.release_all();
                (self.controls.reach, self.controls.leaving) = (None, None);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => self.controls.keys.fire = down && captured,
                    MouseButton::Right if !self.controls.pilot.helm => self.controls.keys.brake = down && captured,
                    MouseButton::Right | MouseButton::Middle => self.controls.keys.precise = down && captured,
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key(code, event.state == ElementState::Pressed, event_loop);
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.screen.as_ref().is_some_and(|s| s.captured)
        {
            self.mouse(delta.0 as f32, delta.1 as f32);
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(s) = &self.screen {
            s.window.request_redraw();
        }
    }
}

/// Leaves a message next to the game, since there is no window to show it in.
fn fail(why: &str) -> ! {
    eprintln!("{why}");
    let _ = std::fs::write("space-battle-erreur.txt", why);
    std::process::exit(1);
}
