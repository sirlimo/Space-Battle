#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod battle;
mod hud;
mod mesh;
mod render;
mod scene;
mod settings;
mod sound;

use std::sync::Arc;
use std::time::Instant;

use battle_core::ai::Brain;
use battle_core::math::Vec3;
use battle_core::sim::{Body, Input, NO_TARGET, TICK_RATE};
use session::host::{self, Host};
use session::internet::{Code, InternetGuest, InternetHost};
use session::link::{GuestLink, HostLink, Status, memory};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use battle::Battle;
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

#[derive(Default)]
struct Controls {
    stick: [f32; 2],
    throttle: f32,
    faster: bool,
    slower: bool,
    roll_left: bool,
    roll_right: bool,
    rudder_left: bool,
    rudder_right: bool,
    nose_up: bool,
    nose_down: bool,
    boost: bool,
    fire: bool,
    target: u16,
    /// Seconds since the way of flying was changed in flight.
    since_style: f32,
    /// Used by the autopilot only.
    pilot: Brain,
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
        controls: Controls::default(),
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
                self.controls = Controls { throttle: 0.8, target: NO_TARGET, since_style: 1e9, ..Controls::default() };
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
        if game.battle.alive_target(c.target).is_none() {
            c.target = game.battle.enemy_ahead();
        }
        if self.arguments.autopilot {
            return autopilot(&game.battle, c, (game.age * TICK_RATE as f32) as u32);
        }
        c.since_style += dt;
        let push = c.faster as i32 as f32 - c.slower as i32 as f32;
        c.throttle = (c.throttle + push * dt * 0.8).clamp(0.0, 1.0);
        if game.paused {
            return Input { throttle: (c.throttle * 255.0) as u8, target: c.target, ..Input::default() };
        }
        // Small movements around the centre are ignored, then finely graded.
        let grade = |v: f32| {
            let past = (v.abs() - 0.04).max(0.0) / 0.96;
            (v.signum() * past.powf(1.3) * 127.0) as i8
        };
        let keys = |more: bool, less: bool| (more as i32 - less as i32) * 127;
        let add = |a: i8, b: i32| (a as i32 + b).clamp(-127, 127) as i8;
        let [x, y] = c.stick.map(grade);
        let (yaw, roll) = if self.settings.plane {
            // The mouse is the stick of a plane: sideways, it rolls. It comes
            // back to the middle by itself, quickly for the roll.
            c.stick[0] *= (-3.5 * dt).exp();
            c.stick[1] *= (-0.7 * dt).exp();
            (0, -x)
        } else {
            (x, 0)
        };
        Input {
            pitch: add(y, keys(c.nose_down, c.nose_up)),
            yaw: add(yaw, keys(c.rudder_right, c.rudder_left)),
            roll: add(roll, keys(c.roll_left, c.roll_right)),
            throttle: (c.throttle * 255.0) as u8,
            fire: c.fire,
            boost: c.boost,
            flat: !self.settings.plane,
            target: c.target,
        }
    }

    fn mouse(&mut self, dx: f32, dy: f32) {
        let k = 0.0022 * self.settings.sensitivity;
        let reversed = if self.settings.plane { self.settings.pull } else { self.settings.invert };
        let up = if reversed { -1.0 } else { 1.0 };
        let s = &mut self.controls.stick;
        *s = [s[0] + dx * k, s[1] + dy * k * up];
        let length = s[0].hypot(s[1]);
        if length > 1.0 {
            *s = s.map(|v| v / length);
        }
    }

    fn key(&mut self, code: KeyCode, down: bool, event_loop: &ActiveEventLoop) {
        let c = &mut self.controls;
        // Places on the keyboard, not letters: Z Q S D on a French one.
        match code {
            KeyCode::KeyW => c.faster = down,
            KeyCode::KeyS => c.slower = down,
            KeyCode::KeyQ => c.rudder_left = down,
            KeyCode::KeyE => c.rudder_right = down,
            KeyCode::ArrowDown => c.nose_up = down,
            KeyCode::ArrowUp => c.nose_down = down,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => c.boost = down,
            KeyCode::KeyA | KeyCode::ArrowLeft => c.roll_left = down,
            KeyCode::KeyD | KeyCode::ArrowRight => c.roll_right = down,
            KeyCode::KeyV if down => self.settings.cockpit = !self.settings.cockpit,
            KeyCode::KeyC if down => {
                self.settings.plane = !self.settings.plane;
                c.stick = [0.0; 2];
                c.since_style = 0.0;
            }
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
                self.scene.plane = self.settings.plane;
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
                        stick: controls.stick,
                        throttle: controls.throttle,
                        target: controls.target,
                        hint: g.age < 30.0,
                        plane: settings.plane,
                        style_changed: controls.since_style < 3.0,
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
    let body = Body { pos: me.pos, vel: me.vel, rot: me.rot, spin: Vec3::ZERO };
    let input = c.pilot.dogfight(&body, t.pos, t.vel, tick).input(&body, c.target);
    c.stick = [-input.roll as f32 / 127.0, input.pitch as f32 / 127.0];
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
                let c = &mut self.controls;
                *c = Controls { stick: c.stick, throttle: c.throttle, target: c.target, since_style: c.since_style, ..Controls::default() };
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => self.controls.fire = down && captured,
                    MouseButton::Right if down && captured => {
                        if let Some(g) = &self.game {
                            self.controls.target = g.battle.enemy_ahead();
                        }
                    }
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
