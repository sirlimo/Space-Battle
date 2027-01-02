//! Menus, and what is projected in front of the pilot.

use std::collections::HashMap;

use battle_core::ai::lead;
use battle_core::math::{Vec3, vec3};
use battle_core::guns::{FLAK_RANGE, HEAVY, SHELL_RANGE, SHELL_SPEED};
use battle_core::parts::{Kind, parts};
use battle_core::rules::End;
use battle_core::sim::{Class, SHOT_SPEED, Team};
use battle_core::state;
use egui::{Align2, Color32, FontId, Painter, Pos2, RichText, Stroke, Vec2, pos2, vec2};

use crate::battle::{Battle, Hangar, Shown};
use crate::mesh::bridge::seen_from;
use crate::mesh::frigates::floor;
use crate::pilot::Pilot;
use crate::render::Camera;
use crate::settings::Settings;
use crate::setup;
use crate::squad::Leader;
use crate::walk::{Near, STOPS, Walker};

#[derive(Default)]
pub struct Menu {
    pub code: String,
    /// The team to join a friend's battle in; the host's computer balances them if None.
    side: Option<Team>,
    pub message: Option<String>,
    show_options: bool,
    /// The battle being created.
    new: Option<New>,
}

impl Menu {
    /// Returns to the first page. False if it is there already.
    pub fn back(&mut self) -> bool {
        self.new.take().is_some() || std::mem::take(&mut self.show_options)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum New {
    Alone,
    Host,
}

pub enum Choice {
    Alone,
    Host,
    /// With a code, in this team unless the host decides.
    Join(String, Option<Team>),
    Quit,
}

const BLUE: Color32 = Color32::from_rgb(90, 175, 255);
const RED: Color32 = Color32::from_rgb(255, 95, 70);
/// Light projected on the glass.
const LIGHT: Color32 = Color32::from_rgb(150, 240, 255);
const SOFT: Color32 = Color32::from_rgb(190, 205, 220);
const GREEN: Color32 = Color32::from_rgb(120, 230, 140);
const AMBER: Color32 = Color32::from_rgb(255, 190, 80);

pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.spacing.button_padding = vec2(18.0, 8.0);
        s.spacing.item_spacing = vec2(10.0, 7.0);
        s.interaction.selectable_labels = false;
        s.visuals.window_fill = Color32::from_rgba_unmultiplied(8, 14, 24, 225);
        for font in s.text_styles.values_mut() {
            font.size = font.size.max(16.0);
        }
    });
}

fn panel(ctx: &egui::Context, name: &str, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Window::new(name)
        .title_bar(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .fixed_size(vec2(width, 0.0))
        .show(ctx, |ui| {
            ui.add_space(8.0);
            ui.vertical_centered_justified(add);
            ui.add_space(8.0);
        });
}

pub fn menu(ctx: &egui::Context, menu: &mut Menu, settings: &mut Settings) -> Option<Choice> {
    let mut choice = None;
    if let Some(new) = menu.new {
        panel(ctx, "new", 900.0, |ui| match setup::draw(ui, settings, new == New::Host) {
            Some(setup::Done::Start) => {
                menu.new = None;
                choice = Some(if new == New::Host { Choice::Host } else { Choice::Alone });
            }
            Some(setup::Done::Back) => menu.new = None,
            None => {}
        });
        return choice;
    }
    panel(ctx, "menu", 460.0, |ui| {
        if menu.show_options {
            ui.scope(|ui| options(ui, settings));
            ui.add_space(4.0);
            ui.scope(commands);
            if ui.button("Retour").clicked() {
                menu.show_options = false;
            }
            return;
        }
        ui.label(RichText::new("SPACE BATTLE").size(44.0).strong().color(BLUE));
        ui.add_space(6.0);
        if let Some(m) = &menu.message {
            ui.label(RichText::new(m).color(AMBER));
        }
        if ui.button("Jouer seul").clicked() {
            menu.new = Some(New::Alone);
        }
        if ui.button("Héberger une partie").clicked() {
            menu.new = Some(New::Host);
        }
        ui.separator();
        ui.label("Rejoindre un ami : colle ici le code qu'il t'a envoyé (Ctrl+V)");
        ui.text_edit_singleline(&mut menu.code);
        ui.horizontal(|ui| {
            ui.label("Ton camp :");
            for (side, name) in [(None, "Équilibré"), (Some(Team::Blue), "Bleus"), (Some(Team::Red), "Rouges")] {
                ui.selectable_value(&mut menu.side, side, name);
            }
        });
        if ui.add_enabled(!menu.code.trim().is_empty(), egui::Button::new("Rejoindre")).clicked() {
            choice = Some(Choice::Join(menu.code.clone(), menu.side));
        }
        ui.separator();
        if ui.button("Options et commandes").clicked() {
            menu.show_options = true;
        }
        if ui.button("Quitter").clicked() {
            choice = Some(Choice::Quit);
        }
    });
    choice
}

fn options(ui: &mut egui::Ui, s: &mut Settings) {
    ui.add(egui::Slider::new(&mut s.volume, 0.0..=1.0).text("volume"));
    ui.add(egui::Slider::new(&mut s.sensitivity, 0.2..=3.0).text("sensibilité de la souris"));
    ui.checkbox(&mut s.help, "Aide à la visée : les tirs vont vers la cible proche du viseur");
    ui.checkbox(&mut s.shadows, "Ombres à bord des grands vaisseaux (à décocher si le jeu rame)");
    ui.checkbox(&mut s.invert, "Inverser haut et bas");
}

fn commands(ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing.y = 0.0;
    for (key, what) in [
        ("Clic gauche", "tirer ; sur la passerelle : désigner la cible"),
        ("F / X", "verrouiller, maintenir : toute une zone / tout libérer"),
        ("Clic molette", "zoomer"),
        ("Clic droit", "freiner et pivoter ; en frégate : zoomer"),
        ("Z / S", "accélérer, ralentir"),
        ("Q / D", "rouler ; en frégate : virer"),
        ("R / Ctrl", "en frégate : monter, descendre"),
        ("E", "à bord d'une frégate : utiliser ce qui est devant toi"),
        ("Hangar", "y entrer en volant pour monter à bord d'une frégate"),
        ("G", "foncer vers le combat visé, ou s'arrêter"),
        ("G (frégate)", "maintenir puis relâcher : plier l'espace jusque-là"),
        ("Maj", "pleine puissance"),
        ("V", "vue extérieure, ou cockpit et passerelle"),
        ("F9", "mode dieu, pour l'hôte"),
        ("1", "rappeler l'escouade en formation"),
        ("Espace", "formation d'attaque ou d'esquive"),
        ("2 / 3", "un ailier attaque / te couvre ; maintenir : tous"),
        ("4", "l'escouade engage l'ennemi"),
    ] {
        ui.horizontal(|ui| {
            ui.add_sized([130.0, 18.0], egui::Label::new(RichText::new(key).color(AMBER)));
            ui.label(what);
        });
    }
}

pub fn waiting(ctx: &egui::Context) -> bool {
    let mut cancel = false;
    panel(ctx, "waiting", 380.0, |ui| {
        ui.label("Connexion à la partie…");
        ui.spinner();
        cancel = ui.button("Annuler").clicked();
    });
    cancel
}

pub enum Pause {
    Resume,
    /// Another battle with the same rules.
    Again,
    /// To the other team.
    Switch,
    Leave,
}

pub fn pause(ctx: &egui::Context, settings: &mut Settings, code: Option<&str>, players: Option<u32>, team: Team, god: &mut bool) -> Option<Pause> {
    let mut out = None;
    panel(ctx, "pause", 960.0, |ui| {
        ui.label(RichText::new("PAUSE").size(28.0).strong());
        ui.label(RichText::new("La bataille continue pendant ce temps.").color(SOFT));
        // Side by side, for small screens.
        ui.columns(2, |c| {
            c[0].vertical_centered_justified(|ui| {
                if let Some(code) = code {
                    ui.label("Code à envoyer à tes amis :");
                    ui.label(RichText::new(code).monospace().size(11.0).color(BLUE));
                    if ui.button("Copier le code").clicked() {
                        ctx.copy_text(code.to_owned());
                    }
                    ui.label(format!("Joueurs dans la partie : {}", players.unwrap_or(1)));
                }
                if ui.button("Reprendre").clicked() {
                    out = Some(Pause::Resume);
                }
                if ui.button(if team == Team::Blue { "Passer chez les rouges" } else { "Passer chez les bleus" }).clicked() {
                    out = Some(Pause::Switch);
                }
                if players.is_some() {
                    ui.checkbox(god, "Mode dieu : invincible, et l'ordinateur t'ignore (F9)");
                }
                if players.is_some() && ui.button("Recommencer la bataille").clicked() {
                    out = Some(Pause::Again);
                }
                if ui.button("Quitter la partie").clicked() {
                    out = Some(Pause::Leave);
                }
            });
            options(&mut c[1], settings);
            c[1].add_space(4.0);
            commands(&mut c[1]);
        });
    });
    out
}

pub struct Flight<'a> {
    pub battle: &'a Battle,
    pub camera: &'a Camera,
    pub pilot: &'a Pilot,
    pub target: u16,
    pub leader: &'a Leader,
    pub hint: bool,
    /// The player asked for the helm of a frigate.
    pub helm: bool,
    /// At the helm, how far the fold being prepared goes.
    pub reach: Option<f32>,
    /// In a rush, the ship it leads to.
    pub rush: Option<Option<usize>>,
    /// On their feet aboard.
    pub walk: Option<&'a Walker>,
    /// The gun that they work.
    pub gun: Option<usize>,
    pub god: bool,
    /// The camera is behind the ship rather than in it.
    pub camera_outside: bool,
}

pub fn flight(ctx: &egui::Context, f: &Flight) {
    let area = ctx.content_rect();
    let paint = ctx.layer_painter(egui::LayerId::background());
    let size = [area.width(), area.height()];
    let at = |p: Vec3| f.camera.on_screen(p, size).map(|s| pos2(s[0], s[1]));
    let centre = area.center();
    let me = f.battle.me();

    if f.battle.silence > 2.0 {
        text(&paint, centre - vec2(0.0, 120.0), Align2::CENTER_CENTER, 20.0, AMBER, "L'hôte ne répond plus…");
    }
    let Some(me) = me else { return };
    ending(&paint, f, me, centre - vec2(0.0, area.height() * 0.30));
    if !me.state.alive() {
        let low = centre + vec2(0.0, area.height() * 0.30);
        // Below the ship that burns.
        text(&paint, low, Align2::CENTER_CENTER, 34.0, AMBER, "Vaisseau détruit");
        let left = f.battle.respawn_in().ceil();
        let next = if left > 0.0 { format!("Nouveau vaisseau dans {left:.0} s") } else { "Plus de renforts : en attente d'un vaisseau libre".into() };
        text(&paint, low + vec2(0.0, 36.0), Align2::CENTER_CENTER, 18.0, SOFT, &next);
        let (c, what) = if f.helm { (AMBER, "Tu repartiras à la barre d'une frégate (E : annuler)") } else { (SOFT, "E : repartir à la barre d'une frégate") };
        text(&paint, low + vec2(0.0, 66.0), Align2::CENTER_CENTER, 16.0, c, what);
        return;
    }

    // Nothing is where it seems to be while space folds.
    let journey = f.battle.journey();
    let clear = !journey.under_way() || f.pilot.helm && f.camera_outside && !me.away && me.state.fold.is_some();
    // Projected on the glass: only what helps to aim. Who is around, and how the
    // ship does, is on its own displays, see `instruments`.
    for (id, s) in f.battle.living().filter(|_| clear) {
        if f.leader.locked(id as u16)
            && let Some(p) = at(s.pos).filter(|p| area.contains(*p))
        {
            diamond(&paint, p, 12.0, AMBER);
            let sent = f.leader.attackers(id as u16);
            if sent > 0 {
                text(&paint, p + vec2(16.0, 0.0), Align2::LEFT_CENTER, 13.0, LIGHT, &format!("×{sent}"));
            }
        }
    }
    // On the bridge, only what one sees through the windows.
    let inside = f.walk.is_some() || f.pilot.helm && !f.camera_outside;
    let eye = me.rot.conjugate().rotate(f.camera.pos - me.pos) - floor(me.state.model());
    let at = |p: Vec3| at(p).filter(|_| !inside || seen_from(eye, me.rot.conjugate().rotate(p - f.camera.pos).normalized_or(Vec3::FORWARD)));
    // In the rooms of the hull, there is nothing to see through the walls.
    let clear = clear && !f.walk.is_some_and(|w| w.inside().below(me.state.model()));
    if clear {
        markers(ctx, &paint, f, me, &at);
        folds(&paint, f, me, &at);
    }
    if let Some(t) = f.battle.alive_target(f.target).filter(|_| clear) {
        target(&paint, f, me, t, &at);
    }

    // Where the shots go, and where the mouse is pulling the nose.
    if f.walk.is_some() {
        paint.circle_filled(centre, 2.0, SOFT);
    } else if clear
        && let Some(p) = at(me.pos + f.pilot.sight(me.rot) * if f.pilot.helm { SHELL_RANGE * 0.6 } else { 900.0 })
    {
        let c = if f.battle.since_i_hit < 0.12 || f.pilot.locked { AMBER } else { LIGHT };
        for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
            paint.line_segment([p + d * 6.0, p + d * 15.0], Stroke::new(2.0, c));
        }
        if let Some(gun) = f.gun {
            by_hand(&paint, f, gun, p, &at);
        } else if f.pilot.helm {
            turrets(&paint, f, p);
        } else {
            let pull = Vec2::from(f.pilot.stick) * 110.0;
            if pull.length() > 14.0 {
                paint.line_segment([p + pull.normalized() * 18.0, p + pull], Stroke::new(1.0, SOFT.gamma_multiply(0.35)));
            }
            paint.circle_stroke(p + pull, 5.0, Stroke::new(1.5, SOFT));
            // Thrust gathered by braking.
            if f.battle.charge > 0.0 {
                gauge(&paint, p, f.battle.charge, if f.battle.charge >= 1.0 { AMBER } else { BLUE });
            }
        }
        hunters(&paint, f, p);
    }

    if let Some(zone) = f.leader.zone()
        && let Some(p) = at(me.pos + f.pilot.sight(me.rot) * 900.0)
    {
        let radius = zone.tan() / (f.camera.fov * 0.5).tan() * area.height() * 0.5;
        paint.circle_stroke(p, radius, Stroke::new(1.5, AMBER));
    }
    if let Some(w) = f.walk {
        let lost = |gun| f.battle.gun_lost(gun);
        let what = match w.near() {
            Near::Seat => format!("E : s'asseoir et commander {}", if me.state.class == Class::Mothership { "le vaisseau mère" } else { "la frégate" }),
            Near::Fighter(_) => "E : monter dans ce chasseur et décoller".to_owned(),
            Near::Gun(gun) if lost(gun) => "Tourelle détruite".to_owned(),
            Near::Gun(gun) if gun < HEAVY => "E : prendre cette tourelle d'artillerie".to_owned(),
            Near::Gun(_) => "E : prendre ce canon DCA".to_owned(),
            Near::Lift(stop) => {
                let floors: Vec<String> = STOPS.iter().enumerate().map(|(i, s)| format!("{} : {s}", i + 1)).collect();
                text(&paint, centre + vec2(0.0, 86.0), Align2::CENTER_CENTER, 15.0, SOFT, &floors.join("     "));
                format!("Ascenseur : {}     E : étage suivant", STOPS[stop])
            }
            Near::Shuttle(stop) => {
                let all: Vec<String> = w.stations().enumerate().map(|(i, s)| format!("{} : {s}", i + 1)).collect();
                text(&paint, centre + vec2(0.0, 86.0), Align2::CENTER_CENTER, 15.0, SOFT, &all.join("     "));
                format!("Navette : {}     E : station suivante", w.stations().nth(stop).unwrap_or_default())
            }
            Near::Nothing => String::new(),
        };
        text(&paint, centre + vec2(0.0, 60.0), Align2::CENTER_CENTER, 18.0, GREEN, &what);
        text(&paint, pos2(centre.x, area.bottom() - 34.0), Align2::CENTER_CENTER, 17.0, LIGHT, w.room());
    }
    if let Some(h) = f.battle.hangar_near().filter(|_| clear) {
        hangar(&paint, &h, &at);
    }

    if f.hint {
        let line = if f.walk.is_some() {
            "Z Q S D : marcher    Maj : courir    Souris : regarder    E : utiliser ce qui est devant toi    Échap : aide"
        } else if f.gun.is_some() {
            "Souris : viser    Clic gauche : tirer    Clic droit : zoom    E : quitter la tourelle    Échap : aide"
        } else if f.pilot.helm {
            "Clic gauche : désigner la cible    Q / D : virer    R / Ctrl : monter, descendre    G : plier l'espace    Clic droit : zoom    V : pont    E : se lever    Échap : aide"
        } else {
            "Clic gauche : tirer    F : verrouiller    1 à 4 : escouade    G : foncer au loin    Maj : pleine puissance    V : cockpit    Échap : aide"
        };
        text(&paint, pos2(centre.x, 18.0), Align2::CENTER_CENTER, 14.0, SOFT, line);
    }
}

/// Who won, once the battle is over.
fn ending(paint: &Painter, f: &Flight, me: &Shown, at: Pos2) {
    let Some(end) = f.battle.brief().outcome else { return };
    let (c, title) = match end.winner {
        Some(team) if team == me.state.team => (GREEN, "VICTOIRE"),
        Some(_) => (RED, "DÉFAITE"),
        None => (AMBER, "ÉGALITÉ"),
    };
    let why = match (end.why, end.winner == Some(me.state.team)) {
        (End::Goal, _) => "Le score à atteindre est atteint",
        (End::Time, _) => "Le temps est écoulé",
        (End::Fleet, true) => "La flotte ennemie est anéantie",
        (End::Fleet, false) => "Ta flotte est anéantie",
    };
    let (score, ours) = (f.battle.score(), me.state.team as usize);
    let next = f.battle.seconds_left().unwrap_or(0);
    paint.rect_filled(egui::Rect::from_center_size(at + vec2(0.0, 28.0), vec2(520.0, 150.0)), 6.0, Color32::from_black_alpha(130));
    text(paint, at - vec2(0.0, 10.0), Align2::CENTER_CENTER, 48.0, c, title);
    text(paint, at + vec2(0.0, 32.0), Align2::CENTER_CENTER, 20.0, SOFT, &format!("{why}.   {} points contre {}", score[ours], score[1 - ours]));
    text(paint, at + vec2(0.0, 66.0), Align2::CENTER_CENTER, 16.0, SOFT, &format!("Nouvelle bataille dans {next} s"));
}

/// Where the player's frigate would come out of folded space, and what a rush leads
/// to.
fn folds(paint: &Painter, f: &Flight, me: &Shown, at: &impl Fn(Vec3) -> Option<Pos2>) {
    let area = paint.clip_rect();
    let shown = |p: Vec3| at(p).filter(|p| area.contains(*p));
    let sight = f.pilot.sight(me.rot);
    if let Some(reach) = f.reach
        && let Some(p) = shown(me.pos + sight * reach)
    {
        paint.circle_stroke(p, 22.0, Stroke::new(2.0, GREEN));
        text(paint, p + vec2(0.0, -28.0), Align2::CENTER_BOTTOM, 15.0, GREEN, &format!("Arrivée à {}  (relâche G)", metres(reach)));
    }
    if f.pilot.helm || !me.works(Kind::Drive) {
        return;
    }
    let goal = match f.rush {
        Some(goal) => goal.and_then(|id| Some((id, (f.battle.alive_target(id as u16)?.pos - me.pos).length()))),
        None if f.battle.warp < 0.0 => return,
        None => f.battle.rush_goal(sight),
    };
    if let Some((id, dist)) = goal
        && let Some(p) = f.battle.alive_target(id as u16).and_then(|s| shown(s.pos))
    {
        let what = if f.rush.is_some() { metres(dist) } else { format!("G : y foncer ({})", metres(dist)) };
        paint.circle_stroke(p, 15.0, Stroke::new(1.5, GREEN.gamma_multiply(0.8)));
        text(paint, p + vec2(20.0, 0.0), Align2::LEFT_CENTER, 13.0, GREEN, &what);
    }
}

/// The force field of a hangar where the player could land.
fn hangar(paint: &Painter, h: &Hangar, at: &impl Fn(Vec3) -> Option<Pos2>) {
    if h.far < 60.0 {
        return;
    }
    let area = paint.clip_rect();
    if let Some(p) = at(h.at).filter(|p| area.contains(*p)) {
        let half = (22.0 / h.far * area.height()).clamp(9.0, 90.0);
        for s in [-1.0, 1.0] {
            let tip = p + vec2(s * (half + 5.0), 0.0);
            paint.add(egui::Shape::line(vec![tip + vec2(s * 8.0, -8.0), tip, tip + vec2(s * 8.0, 8.0)], Stroke::new(2.0, GREEN)));
        }
        text(paint, p - vec2(0.0, half * 0.4 + 8.0), Align2::CENTER_BOTTOM, 13.0, GREEN, &format!("HANGAR  {}", metres(h.far)));
    }
}

/// The gun that the player works: where its barrels are, and how ready it is.
fn by_hand(paint: &Painter, f: &Flight, gun: usize, sight: Pos2, at: &impl Fn(Vec3) -> Option<Pos2>) {
    let Some((dir, ready, _)) = f.battle.my_gun(gun) else { return };
    let heavy = gun < HEAVY;
    let c = if heavy && ready < 1.0 || ready <= 0.0 { SOFT } else { AMBER };
    if let Some(p) = at(f.camera.pos + dir * 3000.0) {
        paint.circle_stroke(p, 7.0, Stroke::new(2.0, c));
        if p.distance(sight) > 16.0 {
            paint.line_segment([p + (sight - p).normalized() * 7.0, sight + (p - sight).normalized() * 6.0], Stroke::new(1.0, SOFT.gamma_multiply(0.4)));
        }
    }
    gauge(paint, sight, ready, c);
    if ready <= 0.0 && !heavy {
        text(paint, sight + vec2(0.0, 44.0), Align2::CENTER_CENTER, 13.0, SOFT, "changement de chargeur");
    }
}

/// Around the sight: an arc for each heavy turret. It fills up while the
/// turret loads, and lights up when it points at the sight.
fn turrets(paint: &Painter, f: &Flight, at: Pos2) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let Some(turrets) = f.battle.my_turrets() else { return };
    let step = TAU / turrets.len() as f32;
    for (i, (aligned, loaded)) in turrets.into_iter().enumerate() {
        let from = i as f32 * step - FRAC_PI_2 + 0.07;
        let arc = |share: f32| (0..=8).map(|k| at + 28.0 * Vec2::angled(from + (step - 0.14) * share * k as f32 / 8.0)).collect();
        paint.add(egui::Shape::line(arc(1.0), Stroke::new(3.0, Color32::from_black_alpha(130))));
        let c = if !aligned { SOFT.gamma_multiply(0.35) } else if loaded >= 1.0 { AMBER } else { SOFT };
        paint.add(egui::Shape::line(arc(loaded), Stroke::new(3.0, c)));
    }
    if turrets.iter().all(|t| !t.0) {
        text(paint, at + vec2(0.0, 44.0), Align2::CENTER_CENTER, 13.0, SOFT, "l'artillerie tourne ou n'a pas l'angle");
    }
}

/// Around the sight: an arrow towards each enemy that aims at the player,
/// bright if it can hit now.
fn hunters(paint: &Painter, f: &Flight, sight: Pos2) {
    let hunters = f.battle.hunters();
    if hunters.is_empty() {
        return;
    }
    for (pos, close) in &hunters {
        let v = f.camera.rot.conjugate().rotate(*pos - f.camera.pos);
        let dir = vec2(v.x, -v.y).normalized();
        let side = vec2(-dir.y, dir.x) * if *close { 7.0 } else { 5.0 };
        let p = sight + dir * 46.0;
        let c = if *close { RED } else { RED.gamma_multiply(0.75) };
        paint.add(egui::Shape::convex_polygon(vec![p + dir * if *close { 13.0 } else { 9.0 }, p + side, p - side], c, Stroke::NONE));
    }
}

/// How far each kind of ship is marked. Fighters farther than `ALONE` are marked
/// by groups, so that a battle does not hide behind its own markers.
const MARKED: f32 = 3200.0;
const MARKED_FRIGATE: f32 = 6500.0;
const ALONE: f32 = 900.0;
/// Fighters this close to the first one of a group belong to it; they leave it a
/// little farther away, or they would keep changing. Groups are larger far away.
const GROUP: f32 = 240.0;

/// 1 within `far`, then less and less.
fn near(dist: f32, far: f32) -> f32 {
    (1.0 - (dist - far) / (far * 0.15)).clamp(0.0, 1.0)
}

/// Four corners around something.
fn corners(paint: &Painter, p: Pos2, half: f32, long: f32, stroke: Stroke) {
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let corner = p + vec2(x, y) * half;
        paint.line_segment([corner, corner - vec2(x * long, 0.0)], stroke);
        paint.line_segment([corner, corner - vec2(0.0, y * long)], stroke);
    }
}

/// The markers of a team have its colour, like its ships.
fn side(team: Team) -> Color32 {
    if team == Team::Blue { BLUE } else { RED }
}

/// Sorts fighters into groups. `ships` are their number, team and place, and
/// `before` tells in which group each was, by the number of its first ship.
fn grouped(ships: &[(u32, Team, Vec3)], from: Vec3, before: &HashMap<u32, u32>) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    // Those who already led a group first, so that it stays the same.
    let mut order: Vec<usize> = (0..ships.len()).collect();
    order.sort_by_key(|&i| (before.get(&ships[i].0) != Some(&ships[i].0), ships[i].0));
    for i in order {
        let (id, team, pos) = ships[i];
        let fits = |g: &Vec<usize>| {
            let (first, its, at) = ships[g[0]];
            let far = (at - pos).length();
            let reach = GROUP.max((at - from).length() * 0.15) * if before.get(&id) == Some(&first) { 1.4 } else { 1.0 };
            (its == team && far < reach).then_some(far)
        };
        let best = out.iter().enumerate().filter_map(|(n, g)| Some((fits(g)?, n))).min_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((_, n)) => out[n].push(i),
            None => out.push(vec![i]),
        }
    }
    out
}

/// Frames only show this close to the sight, as a share of the screen's height.
const FOCUS: f32 = 0.22;

/// Where the player looks: at the sight, or straight ahead when they walk.
fn focus(paint: &Painter, f: &Flight, me: &Shown, at: &impl Fn(Vec3) -> Option<Pos2>) -> Pos2 {
    let area = paint.clip_rect();
    let ahead = f.pilot.sight(me.rot) * if f.pilot.helm { SHELL_RANGE * 0.6 } else { 900.0 };
    if f.walk.is_some() { area.center() } else { at(me.pos + ahead).unwrap_or(area.center()) }
}

/// The closest one, if any. The one shown so far stays unless another is clearly
/// closer. Each is a number and a distance.
fn closest(all: impl Iterator<Item = (u32, f32)>, current: Option<u32>) -> Option<u32> {
    let cost = |(id, dist): (u32, f32)| if Some(id) == current { dist * 0.85 - 20.0 } else { dist };
    all.min_by(|a, b| cost(*a).total_cmp(&cost(*b))).map(|a| a.0)
}

/// What is framed near the sight, so that the rest of the screen stays clear: the
/// closest fighters, as a group from afar and one by one nearby, and apart from
/// them the closest frigate. What is behind them has no frame.
fn markers(ctx: &egui::Context, paint: &Painter, f: &Flight, me: &Shown, at: &impl Fn(Vec3) -> Option<Pos2>) {
    let area = paint.clip_rect();
    let scale = area.height() * 0.5 / (f.camera.fov * 0.5).tan();
    let middle_of_view = focus(paint, f, me, at);
    let memory = egui::Id::unique("groups");
    let shown: [Option<u32>; 2] = ctx.data(|d| d.get_temp(memory.with("shown"))).unwrap_or_default();
    // What is shown stays so a little farther from the sight.
    let looked_at = |p: Vec3, half: f32, id: u32| {
        let reach = FOCUS * area.height() * if shown.contains(&Some(id)) { 1.2 } else { 1.0 };
        at(p).is_some_and(|p| area.contains(p) && p.distance(middle_of_view) - half < reach)
    };
    let half_of = |s: &Shown, dist: f32| {
        let sp = s.state.class.specs();
        ((sp.radius + sp.half_length) / dist.max(1.0) * scale).clamp(9.0, 200.0)
    };
    let fade = |id: u32, on: bool| ctx.animate_bool_with_time(memory.with((id, "on")), on, 0.15);

    let mut far = Vec::new();
    let mut frigates = Vec::new();
    for (id, s) in f.battle.living() {
        if Some(id) == f.battle.my_id() || s.away {
            continue;
        }
        let dist = (s.pos - me.pos).length();
        if s.state.class.big() {
            frigates.push((id as u32, dist, s));
        } else if dist < MARKED * 1.2 && !(dist < 150.0 && f.battle.squad().iter().flatten().any(|w| w.0 == id)) {
            // Wingmen in formation need no frame.
            far.push((id as u32, s.state.team, s.pos));
        }
    }

    let seen = frigates.iter().filter(|(id, dist, s)| near(*dist, MARKED_FRIGATE * s.state.model().scale().sqrt()) > 0.0 && looked_at(s.pos, half_of(s, *dist), *id));
    let frigate = closest(seen.map(|(id, dist, _)| (*id, *dist)), shown[1]);
    for (id, dist, s) in &frigates {
        let light = near(*dist, MARKED_FRIGATE * s.state.model().scale().sqrt()) * fade(*id, frigate == Some(*id));
        // The target has its own, larger frame.
        if light > 0.0
            && *id as u16 != f.target
            && let Some(p) = at(s.pos).filter(|p| area.contains(*p))
        {
            corners(paint, p, half_of(s, *dist), 9.0, Stroke::new(1.5, side(s.state.team).gamma_multiply(light * 0.9)));
        }
    }

    let before: HashMap<u32, u32> = ctx.data(|d| d.get_temp(memory)).unwrap_or_default();
    let groups = grouped(&far, me.pos, &before);
    // Where each group is, and how large.
    let spans: Vec<(Vec3, f32, f32)> = groups
        .iter()
        .map(|g| {
            let (first, _, lead) = far[g[0]];
            let middle = g.iter().fold(Vec3::ZERO, |sum, &i| sum + (far[i].2 - lead)) * (1.0 / g.len() as f32);
            let wide = g.iter().map(|&i| (far[i].2 - lead - middle).length()).fold(0.0, f32::max);
            // Glides when someone joins or leaves.
            let glide = |k: u8, v: f32| ctx.animate_value_with_time(memory.with((first, k)), v, 0.35);
            let middle = lead + vec3(glide(0, middle.x), glide(1, middle.y), glide(2, middle.z));
            (middle, glide(3, wide) + 8.0, (middle - me.pos).length())
        })
        .collect();
    let half = |wide: f32, dist: f32| (wide / dist.max(1.0) * scale).clamp(9.0, 90.0);
    let seen = groups.iter().zip(&spans).filter(|(g, (middle, wide, dist))| {
        let first = far[g[0]].0;
        let one = |&i: &usize| looked_at(far[i].2, 9.0, first);
        near(*dist, MARKED) > 0.0 && if *dist < ALONE { g.iter().any(one) } else { looked_at(*middle, half(*wide, *dist), first) }
    });
    let group = closest(seen.map(|(g, span)| (far[g[0]].0, span.2)), shown[0]);
    for (g, &(middle, wide, dist)) in groups.iter().zip(&spans) {
        let (first, team, _) = far[g[0]];
        let light = near(dist, MARKED) * fade(first, group == Some(first)) * 0.9;
        if light <= 0.0 {
            continue;
        }
        let c = side(team);
        let together = light * (1.0 - near(dist, ALONE));
        if together > 0.0
            && (g.len() > 1 || first as u16 != f.target)
            && let Some(p) = at(middle).filter(|p| area.contains(*p))
        {
            let half = half(wide, dist);
            let c = c.gamma_multiply(together);
            corners(paint, p, half, if g.len() > 1 { 8.0 } else { 5.0 }, Stroke::new(1.5, c));
            if g.len() > 1 {
                text(paint, p + vec2(half + 5.0, -half), Align2::LEFT_CENTER, 13.0, c, &format!("×{}", g.len()));
            }
        }
        let apart = light * near(dist, ALONE);
        for &i in g.iter().filter(|&&i| apart > 0.0 && far[i].0 as u16 != f.target) {
            if let Some(p) = at(far[i].2).filter(|p| area.contains(*p)) {
                let half = (Class::Fighter.specs().radius / (far[i].2 - me.pos).length().max(1.0) * scale).clamp(9.0, 60.0);
                corners(paint, p, half, 5.0, Stroke::new(1.5, c.gamma_multiply(apart)));
            }
        }
    }
    let now: HashMap<u32, u32> = groups.iter().flat_map(|g| g.iter().map(|&i| (far[i].0, far[g[0]].0))).collect();
    ctx.data_mut(|d| {
        d.insert_temp(memory, now);
        d.insert_temp(memory.with("shown"), [group, frigate]);
    });
}

fn target(paint: &Painter, f: &Flight, me: &Shown, t: &Shown, at: &impl Fn(Vec3) -> Option<Pos2>) {
    let area = paint.clip_rect();
    let c = side(t.state.team);
    let dist = (t.pos - me.pos).length();
    let small = f.gun.is_some_and(|g| g >= HEAVY);
    let speed = if f.pilot.helm && !small { SHELL_SPEED } else { SHOT_SPEED };
    // At the helm, the crew works out where to shoot.
    let shoots = !f.pilot.helm || f.gun.is_some();
    let aimed = f.battle.aimed_part(t, f.pilot.sight(me.rot), speed);
    if let Some((i, place)) = aimed
        && let Some(p) = at(place).filter(|p| area.contains(*p))
    {
        // The system in the sight, and how much of it is left.
        let share = t.state.parts[i] as f32 / state::PART_LEVELS as f32;
        paint.circle_stroke(p, 12.0, Stroke::new(1.5, AMBER));
        text(paint, p - vec2(0.0, 16.0), Align2::CENTER_BOTTOM, 14.0, AMBER, &format!("{}  {:.0} %", single(parts(t.state.class, t.state.team)[i].kind), share * 100.0));
    }
    if let Some(p) = at(t.pos).filter(|p| area.contains(*p)) {
        let sp = t.state.class.specs();
        let half = ((sp.radius + sp.half_length) / dist.max(1.0) * area.height()).clamp(14.0, 260.0);
        // Away from the sight, only what the player locked keeps its frame.
        let away = p.distance(focus(paint, f, me, at)) - half > FOCUS * 1.2 * area.height();
        if away && !f.leader.locked(f.target) {
            return;
        }
        corners(paint, p, half, (half * 0.4).clamp(9.0, 22.0), Stroke::new(2.5, c));
        let shield = t.state.shield as f32 / 15.0;
        let what = if shield > 0.0 { format!("{}   bouclier {:.0} %", metres(dist), shield * 100.0) } else { format!("{}   coque {:.0} %", metres(dist), t.state.hull as f32 / 0.15) };
        text(paint, p + vec2(0.0, half + 6.0), Align2::CENTER_TOP, 14.0, c, &what);
        // Aim here to hit a moving target.
        let range = if small { FLAK_RANGE } else if f.pilot.helm { SHELL_RANGE } else { Class::Fighter.specs().range };
        if dist < range && shoots {
            let from = if f.gun.is_some() { f.camera.pos } else { me.pos };
            let aim = lead(from, aimed.map_or(t.pos, |a| a.1), t.vel, speed);
            if let Some(a) = at(from + aim * dist) {
                paint.circle_stroke(a, 9.0, Stroke::new(2.0, AMBER));
                paint.circle_filled(a, 2.0, AMBER);
            }
        }
        return;
    }
    // Off screen: an arrow shows which way to turn.
    let v = f.camera.rot.conjugate().rotate(t.pos - f.camera.pos);
    let dir = vec2(v.x, -v.y).normalized();
    let p = area.center() + dir * (area.height() * 0.36);
    let side = vec2(-dir.y, dir.x) * 8.0;
    paint.add(egui::Shape::convex_polygon(vec![p + dir * 16.0, p + side, p - side], c, Stroke::NONE));
    text(paint, p - dir * 18.0, Align2::CENTER_CENTER, 13.0, c, &metres(dist));
}

/// A ring around the sight that fills up.
fn gauge(paint: &Painter, at: Pos2, share: f32, c: Color32) {
    let n = (share * 40.0).ceil() as usize;
    let points = (0..=n).map(|i| at + 27.0 * Vec2::angled(i as f32 / 40.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2)).collect();
    paint.add(egui::Shape::line(points, Stroke::new(3.0, c)));
}

pub fn metres(d: f32) -> String {
    if d < 1000.0 { format!("{d:.0} m") } else { format!("{:.1} km", d / 1000.0).replace('.', ",") }
}

fn diamond(paint: &Painter, p: Pos2, r: f32, c: Color32) {
    let points = vec![p + vec2(0.0, -r), p + vec2(r, 0.0), p + vec2(0.0, r), p + vec2(-r, 0.0)];
    paint.add(egui::Shape::closed_line(points, Stroke::new(1.5, c)));
}

fn text(paint: &Painter, at: Pos2, align: Align2, size: f32, c: Color32, what: &str) {
    let font = FontId::proportional(size);
    paint.text(at + vec2(1.0, 1.0), align, what, font.clone(), Color32::from_black_alpha(170));
    paint.text(at, align, what, font, c);
}

fn single(kind: Kind) -> &'static str {
    match kind {
        Kind::Engine => "Moteur",
        Kind::Gun => "Canon",
        Kind::Heavy => "Tourelle d'artillerie",
        Kind::Flak => "Canon DCA",
        Kind::Bridge => "Passerelle",
        Kind::Drive => "Trou noir",
    }
}

pub fn destroyed(kind: Kind) -> &'static str {
    match kind {
        Kind::Engine => "Moteur détruit",
        Kind::Gun => "Canon détruit",
        Kind::Heavy => "Tourelle d'artillerie détruite",
        Kind::Flak => "Canon DCA détruit",
        Kind::Bridge => "Passerelle détruite",
        Kind::Drive => "Trou noir détruit",
    }
}

/// What the player reads when they lose one.
pub fn loss(kind: Kind, helm: bool) -> &'static str {
    match kind {
        Kind::Engine => "Tu as perdu un moteur",
        Kind::Gun => "Tu as perdu un canon",
        Kind::Heavy => "Tu as perdu une tourelle d'artillerie",
        Kind::Flak => "Tu as perdu un canon DCA",
        Kind::Bridge => "Passerelle détruite : la frégate ne tourne plus",
        Kind::Drive if helm => "Trou noir détruit : plus de saut",
        Kind::Drive => "Trou noir détruit : tu ne peux plus foncer",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_closest_one_is_framed() {
        let all = [(5, 900.0), (2, 400.0), (8, 380.0)];
        assert_eq!(closest(all.into_iter(), None), Some(8));
        // It does not go back and forth between two at the same distance.
        assert_eq!(closest(all.into_iter(), Some(2)), Some(2));
        assert_eq!(closest(all.into_iter(), Some(5)), Some(8));
        assert_eq!(closest([].into_iter(), Some(5)), None);
    }

    #[test]
    fn far_fighters_are_marked_by_groups() {
        let at = |x: f32| vec3(x, 0.0, 0.0);
        let mut ships = vec![(7, Team::Blue, at(0.0)), (3, Team::Blue, at(40.0)), (9, Team::Red, at(50.0)), (4, Team::Blue, at(900.0))];
        let sizes = |g: &[Vec<usize>]| {
            let mut n: Vec<usize> = g.iter().map(Vec::len).collect();
            n.sort();
            n
        };
        let g = grouped(&ships, Vec3::ZERO, &HashMap::new());
        assert_eq!(sizes(&g), [1, 1, 2]);
        // One that drifts a little too far still belongs to its group.
        let before = g.iter().flat_map(|g| g.iter().map(|&i| (ships[i].0, ships[g[0]].0))).collect();
        ships[0].2 = at(40.0 - GROUP * 1.2);
        assert_eq!(sizes(&grouped(&ships, Vec3::ZERO, &before)), [1, 1, 2]);
        assert_eq!(sizes(&grouped(&ships, Vec3::ZERO, &HashMap::new())), [1, 1, 1, 1]);
    }
}
