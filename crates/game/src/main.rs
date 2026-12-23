#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod battle;
mod hud;
mod mesh;
mod pilot;
mod render;
mod scene;
mod settings;
mod sound;

use std::sync::Arc;
use std::time::Instant;

use battle_core::ai::{Brain, lead};
use battle_core::math::Vec3;
use battle_core::sim::{Body, Input, NO_TARGET, Order, SHOT_SPEED, TICK_RATE};
use session::host::{self, Host};
use session::internet::{Code, InternetGuest, InternetHost};
use session::link::{GuestLink, HostLink, Status, memory};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use battle::{Battle, Noise};
use pilot::{Keys, Pilot, Style};
use hud::{Choice, Flight, Menu, Pause};
use render::{Renderer, Ui};
use scene::Scene;
use settings::Settings;
use sound::Sounds;

const MAX_PLAYERS: usize = 40;
const FRIGATE_SHARE: usize = 30;

/// Command-line options, for tests: `--solo`, `--host`, `--join CODE`, and
/// `--autopilot` to fly without anyone at the controls.
#[derive(Default)]
struct Arguments {
    start: Option<Start>,
    autopilot: bool,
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
}

struct Controls {
    keys: Keys,
    target: u16,
    /// Seconds since the way of flying was changed in flight.
    since_style: f32,
    pilot: Pilot,
    lives: u8,
    order: Order,
    /// What the squad returns to once its target is destroyed.
    order_before: Order,
    /// The squad's target, and which of its lives.
    mark: (u16, u8),
    news: News,
    since_news: f32,
    /// Used by the autopilot only.
    brain: Brain,
}

impl Controls {
    fn new(style: Style) -> Controls {
        Controls {
            keys: Keys::default(),
            target: NO_TARGET,
            since_style: 0.0,
            pilot: Pilot::new(style),
            lives: 0,
            order: Order::Formation,
            order_before: Order::Formation,
            mark: (NO_TARGET, 0),
            news: News::Order,
            since_news: 1e9,
            brain: Brain::default(),
        }
    }

    /// The ship the squad was told to destroy, or `NO_TARGET`.
    fn marked(&self) -> u16 {
        if self.order == Order::Attack { self.mark.0 } else { NO_TARGET }
    }
}

/// What the player was last told about their squad.
#[derive(Clone, Copy, PartialEq)]
pub enum News {
    Order,
    MarkDestroyed,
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
        controls: Controls::new(Style::Cursor),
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
                self.controls = Controls::new(if self.arguments.autopilot { Style::Plane } else { self.settings.style });
                self.scene = Scene::new();
                self.game = Some(game);
            }
            Err(why) => self.menu.message = Some(why),
        }
    }

    fn open(&self, start: Start) -> Result<Game, String> {
        let game = |link: Box<dyn GuestLink>, host, code| Game { battle: Battle::new(link), host, code, paused: false, age: 0.0 };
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
        let frigates = (self.settings.ships / FRIGATE_SHARE).max(2);
        let battle = host::Settings {
            frigates,
            fighters: self.settings.ships - frigates,
            max_players: MAX_PLAYERS,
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
        c.since_style += dt;
        c.since_news += dt;
        let Some(me) = game.battle.me() else { return Input::default() };
        if me.state.life != c.lives {
            c.lives = me.state.life;
            c.pilot.restart();
        }
        if !self.arguments.autopilot && c.pilot.style != self.settings.style {
            c.pilot.style = self.settings.style;
            c.pilot.restart();
            // The right button may now do something else.
            (c.keys.brake, c.keys.precise) = (false, false);
            c.since_style = 0.0;
        }
        if game.battle.alive_target(c.target).is_none() {
            c.target = game.battle.enemy_ahead(c.pilot.sight(me.rot));
        }
        if c.order == Order::Attack && game.battle.alive_target(c.mark.0).is_none_or(|t| t.state.life != c.mark.1) {
            c.order = c.order_before;
            (c.news, c.since_news) = (News::MarkDestroyed, 0.0);
        }
        let (target, order, mark) = (c.target, c.order, c.marked());
        if self.arguments.autopilot {
            let flown = autopilot(&game.battle, c, (game.age * TICK_RATE as f32) as u32);
            return Input { order, mark, ..flown };
        }
        let near = game.battle.alive_target(target).filter(|t| {
            self.settings.help && (t.pos - me.pos).length() < me.state.class.specs().range
        });
        let lead = near.map(|t| lead(me.pos, t.pos, t.vel, SHOT_SPEED));
        let keys = if game.paused { Keys::default() } else { c.keys };
        Input { target, order, mark, ..c.pilot.input(dt, me.rot, &keys, lead) }
    }

    fn mouse(&mut self, dx: f32, dy: f32) {
        let c = &mut self.controls;
        let reversed = if c.pilot.style == Style::Plane { self.settings.pull } else { self.settings.invert };
        let k = self.settings.sensitivity;
        c.pilot.mouse(dx * k, if reversed { -dy * k } else { dy * k }, &c.keys);
    }

    /// Zooms while held, and picks the enemy closest to the sight.
    fn focus(&mut self, down: bool) {
        let c = &mut self.controls;
        c.keys.precise = down;
        if let Some(me) = self.game.as_ref().filter(|_| down).and_then(|g| g.battle.me()) {
            let sight = c.pilot.sight(me.rot);
            c.target = self.game.as_ref().map_or(NO_TARGET, |g| g.battle.enemy_ahead(sight));
        }
    }

    fn give_order(&mut self, order: Order) {
        let Some(game) = self.game.as_mut().filter(|g| !g.paused) else { return };
        let c = &mut self.controls;
        if game.battle.me().is_none_or(|m| !m.state.alive()) {
            return;
        }
        if order == Order::Attack {
            let Some(target) = game.battle.alive_target(c.target) else { return };
            c.mark = (c.target, target.state.life);
        }
        if c.order != Order::Attack {
            c.order_before = c.order;
        }
        c.order = order;
        (c.news, c.since_news) = (News::Order, 0.0);
        game.battle.noises.push(Noise::Order);
    }

    fn key(&mut self, code: KeyCode, down: bool, event_loop: &ActiveEventLoop) {
        if code == KeyCode::KeyF {
            self.focus(down);
        }
        let k = &mut self.controls.keys;
        // Places on the keyboard, not letters: Z Q S D on a French one.
        match code {
            KeyCode::KeyW => k.z = down,
            KeyCode::KeyS => k.s = down,
            KeyCode::KeyA | KeyCode::ArrowLeft => k.q = down,
            KeyCode::KeyD | KeyCode::ArrowRight => k.d = down,
            KeyCode::KeyQ => k.a = down,
            KeyCode::KeyE => k.e = down,
            KeyCode::ArrowDown => k.nose_up = down,
            KeyCode::ArrowUp => k.nose_down = down,
            KeyCode::Space => k.rise = down,
            KeyCode::ControlLeft | KeyCode::ControlRight => k.sink = down,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => k.boost = down,
            KeyCode::KeyV if down => self.settings.cockpit = !self.settings.cockpit,
            KeyCode::KeyC if down => self.settings.style = self.settings.style.other(),
            KeyCode::Digit1 if down => self.give_order(Order::Formation),
            KeyCode::Digit2 if down => self.give_order(Order::Attack),
            KeyCode::Digit3 if down => self.give_order(Order::Cover),
            KeyCode::Digit4 if down => self.give_order(Order::Free),
            KeyCode::F11 if down => {
                if let Some(s) = &self.screen {
                    let full = s.window.fullscreen().is_none().then_some(Fullscreen::Borderless(None));
                    s.window.set_fullscreen(full);
                }
            }
            KeyCode::Escape if down => match &mut self.game {
                Some(g) => g.paused = !g.paused,
                None => event_loop.exit(),
            },
            _ => {}
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.25);
        self.last = now;

        let input = self.input(dt);
        if let Some(g) = &mut self.game {
            g.age += dt;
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
                self.scene.style = self.controls.pilot.style;
                self.scene.look = self.controls.pilot.look;
                self.scene.zoomed = self.controls.keys.precise && !g.paused;
                self.scene.build(&g.battle, dt)
            },
            _ => self.scene.drift(dt),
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
        let (menu, settings, controls, scene) = (&mut self.menu, &mut self.settings, &self.controls, &self.scene);
        let game = &self.game;
        let out = screen.egui.run_ui(raw, |ui| {
            let ctx = ui.ctx();
            match game {
                None => choice = hud::menu(ctx, menu, settings),
                Some(g) if g.battle.me().is_none() => leave = hud::waiting(ctx),
                Some(g) => {
                    hud::flight(ctx, &Flight {
                        battle: &g.battle,
                        camera: &scene.camera,
                        pilot: &controls.pilot,
                        target: controls.target,
                        order: controls.order,
                        mark: controls.marked(),
                        news: (controls.since_news < 2.5).then_some(controls.news),
                        hint: g.age < 30.0,
                        style_changed: controls.since_style < 7.0 && !g.paused,
                    });
                    if g.paused {
                        match hud::pause(ctx, settings, g.code.as_deref(), g.host.as_ref().map(Host::players)) {
                            Some(Pause::Resume) => resume = true,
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
    let body = Body { pos: me.pos, vel: me.vel, rot: me.rot, spin: Vec3::ZERO, charge: 0.0 };
    let input = c.brain.dogfight(&body, t.pos, t.vel, tick).input(&body, c.target);
    c.pilot.stick = [-input.roll as f32 / 127.0, input.pitch as f32 / 127.0];
    input
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.screen.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("Space Battle")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));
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
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => self.controls.keys.fire = down && captured,
                    MouseButton::Right if self.settings.style.brakes() => self.controls.keys.brake = down && captured,
                    MouseButton::Right | MouseButton::Middle => self.focus(down && captured),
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
