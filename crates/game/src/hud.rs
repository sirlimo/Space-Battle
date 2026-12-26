//! Menus and flight instruments.

use battle_core::ai::lead;
use battle_core::math::Vec3;
use battle_core::guns::{SHELL_RANGE, SHELL_SPEED};
use battle_core::parts::{Kind, parts};
use battle_core::sim::{Class, SHOT_SPEED, SQUAD, Task, Team};
use battle_core::state;
use egui::{Align2, Color32, FontId, Painter, Pos2, RichText, Stroke, Vec2, pos2, vec2};
use session::link::Status;

use crate::battle::{Battle, Shown};
use crate::pilot::Pilot;
use crate::render::Camera;
use crate::settings::Settings;
use crate::squad::Leader;
use crate::walk::Near;

#[derive(Default)]
pub struct Menu {
    pub code: String,
    pub message: Option<String>,
    show_options: bool,
}

pub enum Choice {
    Alone,
    Host,
    Join(String),
    Quit,
}

const BLUE: Color32 = Color32::from_rgb(90, 175, 255);
const RED: Color32 = Color32::from_rgb(255, 95, 70);
const SOFT: Color32 = Color32::from_rgb(190, 205, 220);
const GREEN: Color32 = Color32::from_rgb(120, 230, 140);
const AMBER: Color32 = Color32::from_rgb(255, 190, 80);

fn color(team: Team) -> Color32 {
    if team == Team::Blue { BLUE } else { RED }
}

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
    panel(ctx, "menu", 460.0, |ui| {
        if menu.show_options {
            battle_options(ui, settings);
            ui.scope(|ui| options(ui, settings));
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
            choice = Some(Choice::Alone);
        }
        if ui.button("Héberger une partie").clicked() {
            choice = Some(Choice::Host);
        }
        ui.separator();
        ui.label("Rejoindre un ami : colle ici le code qu'il t'a envoyé (Ctrl+V)");
        ui.text_edit_singleline(&mut menu.code);
        if ui.add_enabled(!menu.code.trim().is_empty(), egui::Button::new("Rejoindre")).clicked() {
            choice = Some(Choice::Join(menu.code.clone()));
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

fn battle_options(ui: &mut egui::Ui, s: &mut Settings) {
    ui.add(egui::Slider::new(&mut s.ships, 40..=600).text("vaisseaux dans la bataille"));
    ui.checkbox(&mut s.cooperative, "Tous les joueurs dans la même équipe");
}

fn options(ui: &mut egui::Ui, s: &mut Settings) {
    ui.add(egui::Slider::new(&mut s.volume, 0.0..=1.0).text("volume"));
    ui.add(egui::Slider::new(&mut s.sensitivity, 0.2..=3.0).text("sensibilité de la souris"));
    ui.checkbox(&mut s.help, "Aide à la visée : les tirs vont vers la cible proche du viseur");
    ui.checkbox(&mut s.invert, "Inverser haut et bas");
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    for (key, what) in [
        ("Clic gauche", "tirer"),
        ("F / X", "verrouiller, maintenir : toute une zone / tout libérer"),
        ("Clic molette", "zoomer"),
        ("Clic droit", "freiner et pivoter ; en frégate : zoomer"),
        ("Z / S", "accélérer, ralentir"),
        ("Q / D", "rouler ; en frégate : virer"),
        ("R / Ctrl", "en frégate : monter, descendre"),
        ("E", "prendre la barre d'une frégate ; à bord : se lever, s'asseoir"),
        ("E maintenu", "quitter la frégate en chasseur"),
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
    Leave,
}

pub fn pause(ctx: &egui::Context, settings: &mut Settings, code: Option<&str>, players: Option<u32>, god: &mut bool) -> Option<Pause> {
    let mut out = None;
    panel(ctx, "pause", 460.0, |ui| {
        ui.label(RichText::new("PAUSE").size(28.0).strong());
        ui.label(RichText::new("La bataille continue pendant ce temps.").color(SOFT));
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
        if players.is_some() {
            ui.checkbox(god, "Mode dieu : invincible, et l'ordinateur t'ignore (F9)");
        }
        ui.scope(|ui| options(ui, settings));
        if ui.button("Quitter la partie").clicked() {
            out = Some(Pause::Leave);
        }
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
    /// On their feet on the bridge: what is within reach.
    pub walk: Option<Near>,
    /// How long E has been held to leave, 0 to 1.
    pub leaving: Option<f32>,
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
    let (me, score) = (f.battle.me(), f.battle.score());

    text(&paint, pos2(centre.x - 20.0, 18.0), Align2::RIGHT_TOP, 26.0, BLUE, &score[0].to_string());
    text(&paint, pos2(centre.x + 20.0, 18.0), Align2::LEFT_TOP, 26.0, RED, &score[1].to_string());
    text(&paint, pos2(centre.x, 50.0), Align2::CENTER_TOP, 13.0, SOFT, "vaisseaux détruits par chaque équipe");
    if let Status::Connected { ping_ms: Some(ms), relayed } = f.battle.status() {
        let how = if relayed { "par relais" } else { "direct" };
        text(&paint, pos2(area.right() - 16.0, 16.0), Align2::RIGHT_TOP, 13.0, SOFT, &format!("{ms} ms, {how}"));
    }
    if f.battle.silence > 2.0 {
        text(&paint, centre - vec2(0.0, 120.0), Align2::CENTER_CENTER, 20.0, AMBER, "L'hôte ne répond plus…");
    }
    let Some(me) = me else { return };
    if !me.state.alive() {
        text(&paint, centre, Align2::CENTER_CENTER, 34.0, AMBER, "Vaisseau détruit");
        let left = f.battle.respawn_in().ceil();
        text(&paint, centre + vec2(0.0, 36.0), Align2::CENTER_CENTER, 18.0, SOFT, &format!("Nouveau vaisseau dans {left:.0} s"));
        let (c, what) = if f.helm { (AMBER, "Tu repartiras à la barre d'une frégate (E : annuler)") } else { (SOFT, "E : repartir à la barre d'une frégate") };
        text(&paint, centre + vec2(0.0, 66.0), Align2::CENTER_CENTER, 16.0, c, what);
        return;
    }

    if f.god {
        text(&paint, pos2(centre.x, 72.0), Align2::CENTER_TOP, 14.0, AMBER, "MODE DIEU (F9)");
    }
    // Nothing is where it seems to be while space folds.
    let journey = f.battle.journey();
    let clear = !journey.under_way() || f.pilot.helm && f.camera_outside && !me.away && me.state.fold.is_some();
    let squad = f.battle.squad();
    for (id, s) in f.battle.living().filter(|_| clear) {
        if f.leader.locked(id as u16)
            && let Some(p) = at(s.pos).filter(|p| area.contains(*p))
        {
            diamond(&paint, p, 12.0, AMBER);
            let sent = f.leader.attackers(id as u16);
            if sent > 0 {
                text(&paint, p + vec2(16.0, 0.0), Align2::LEFT_CENTER, 13.0, GREEN, &format!("×{sent}"));
            }
        }
        if Some(id) == f.battle.my_id() || id as u16 == f.target {
            continue;
        }
        let dist = (s.pos - me.pos).length();
        let Some(p) = at(s.pos).filter(|p| area.contains(*p)) else { continue };
        let c = color(s.state.team);
        if let Some(n) = squad.iter().position(|w| w.is_some_and(|w| w.0 == id)) {
            text(&paint, p - vec2(0.0, 12.0), Align2::CENTER_BOTTOM, 13.0, GREEN, &(n + 1).to_string());
        } else if s.state.pilot == state::Pilot::Human {
            text(&paint, p - vec2(0.0, 16.0), Align2::CENTER_BOTTOM, 13.0, c, "Joueur");
            diamond(&paint, p, 7.0, c);
        } else if s.state.class == Class::Frigate {
            text(&paint, p - vec2(0.0, 14.0), Align2::CENTER_BOTTOM, 12.0, c.gamma_multiply(0.7), &format!("Frégate {}", metres(dist)));
        } else if dist < 2500.0 {
            paint.circle_filled(p + vec2(0.0, -9.0), 1.8, c.gamma_multiply(0.8));
        }
    }
    if clear {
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
        let c = if f.battle.since_i_hit < 0.12 || f.pilot.locked { AMBER } else { Color32::WHITE.gamma_multiply(0.85) };
        for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
            paint.line_segment([p + d * 6.0, p + d * 15.0], Stroke::new(2.0, c));
        }
        if f.pilot.helm {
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
        flak_warning(&paint, me, p);
        if f.battle.since_lost < 2.2
            && let Some((kind, mine)) = f.battle.last_lost
        {
            let (c, what) = if mine { (RED, loss(kind, f.pilot.helm).to_owned()) } else { (AMBER, format!("{} !", destroyed(kind))) };
            text(&paint, p - vec2(0.0, 104.0), Align2::CENTER_CENTER, 18.0, c, &what);
        }
        if f.battle.since_kill < 1.6 {
            text(&paint, p + vec2(0.0, 56.0), Align2::CENTER_CENTER, 20.0, AMBER, "Ennemi détruit !");
        }
    }

    // Out there the light is too bright to read it, and the squad has nothing to do.
    if journey.mouth > 0.3 {
        squad_panel(&paint, f, me);
    }
    if let Some(zone) = f.leader.zone()
        && let Some(p) = at(me.pos + f.pilot.sight(me.rot) * 900.0)
    {
        let radius = zone.tan() / (f.camera.fov * 0.5).tan() * area.height() * 0.5;
        paint.circle_stroke(p, radius, Stroke::new(1.5, AMBER));
    }
    if f.leader.since_news < 2.5 {
        text(&paint, centre - vec2(0.0, 175.0), Align2::CENTER_CENTER, 20.0, GREEN, &f.leader.news);
    }
    let offer = if let Some(share) = f.leaving.filter(|s| *s > 0.3) {
        let left = pos2(centre.x - 60.0, area.bottom() - 84.0);
        paint.line_segment([left, left + vec2(120.0, 0.0)], Stroke::new(5.0, Color32::from_black_alpha(150)));
        paint.line_segment([left, left + vec2(120.0 * share.min(1.0), 0.0)], Stroke::new(5.0, GREEN));
        Some("Tu repars en chasseur…".to_owned())
    } else if let Some(near) = f.walk {
        let what = match near {
            Near::Seat => "E : s'asseoir et commander la frégate",
            Near::Door => "E : repartir en chasseur",
            Near::Nothing => "",
        };
        text(&paint, centre + vec2(0.0, 60.0), Align2::CENTER_CENTER, 18.0, GREEN, what);
        None
    } else if f.pilot.helm {
        Some("E : se lever    E maintenu : repartir en chasseur".to_owned())
    } else {
        f.battle.frigate_near().map(|d| format!("E : prendre la barre de la frégate ({})", metres(d)))
    };
    if let Some(what) = offer {
        // At the helm, the ship is in the middle.
        let (at, align) = if f.pilot.helm { (pos2(area.right() - 24.0, area.bottom() - 146.0), Align2::RIGHT_CENTER) } else { (pos2(centre.x, area.bottom() - 56.0), Align2::CENTER_CENTER) };
        text(&paint, at, align, 15.0, GREEN, &what);
    }

    // Ship's state, bottom left.
    let rows = rows(me).count() + if me.state.class == Class::Frigate { 1 } else { 0 };
    ship_state(&paint, pos2(24.0, area.bottom() - 40.0 - rows as f32 * 22.0), me);
    let x = area.right() - 24.0;
    text(&paint, pos2(x, area.bottom() - 92.0), Align2::RIGHT_CENTER, 24.0, Color32::WHITE, &format!("{:.0} m/s", me.vel.length()));
    text(&paint, pos2(x, area.bottom() - 66.0), Align2::RIGHT_CENTER, 14.0, SOFT, &format!("Gaz {:.0} %", f.pilot.throttle * 100.0));
    text(&paint, pos2(x, area.bottom() - 40.0), Align2::RIGHT_CENTER, 14.0, SOFT, &format!("Ennemis détruits : {}", f.battle.kills()));
    if f.hint {
        let line = if f.walk.is_some() {
            "Z Q S D : marcher    Maj : courir    Souris : regarder    E : s'asseoir, ou sortir par la porte du fond    Échap : aide"
        } else if f.pilot.helm {
            "Clic gauche : artillerie    Q / D : virer    R / Ctrl : monter, descendre    G : plier l'espace    Clic droit : zoom    V : pont    E : se lever    Échap : aide"
        } else {
            "Clic gauche : tirer    F : verrouiller    1 à 4 : escouade    G : foncer au loin    Maj : pleine puissance    V : cockpit    Échap : aide"
        };
        text(&paint, pos2(centre.x, area.bottom() - 26.0), Align2::CENTER_CENTER, 14.0, SOFT, line);
    }
}

/// Where frigates are about to come out of folded space, where the player's
/// would go, and what a rush leads to.
fn folds(paint: &Painter, f: &Flight, me: &Shown, at: &impl Fn(Vec3) -> Option<Pos2>) {
    let area = paint.clip_rect();
    let shown = |p: Vec3| at(p).filter(|p| area.contains(*p));
    for s in f.battle.ships.iter().flatten() {
        let Some(fold) = s.state.fold else { continue };
        let c = color(s.state.team);
        if let Some(p) = shown(fold.place()) {
            let dist = (fold.place() - me.pos).length();
            let r = (180.0 / dist.max(1.0) * area.height()).clamp(9.0, 300.0);
            paint.circle_stroke(p, r, Stroke::new(1.0, c.gamma_multiply(0.5)));
            let what = format!("Arrivée {:.0} s  {}", f.battle.fold_left(&fold).ceil(), metres(dist));
            text(paint, p - vec2(0.0, r + 4.0), Align2::CENTER_BOTTOM, 12.0, c, &what);
        }
    }
    let sight = f.pilot.sight(me.rot);
    if let Some(reach) = f.reach
        && let Some(p) = shown(me.pos + sight * reach)
    {
        paint.circle_stroke(p, 22.0, Stroke::new(2.0, GREEN));
        text(paint, p + vec2(0.0, -28.0), Align2::CENTER_BOTTOM, 15.0, GREEN, &format!("Arrivée à {}  (relâche G)", metres(reach)));
    }
    let corner = |c, what: &str| text(paint, pos2(area.right() - 24.0, area.bottom() - 124.0), Align2::RIGHT_CENTER, 15.0, c, what);
    if !me.works(Kind::Drive) {
        corner(RED, "Trou noir détruit");
        return;
    }
    if f.pilot.helm {
        let rest = f.battle.fold_rest();
        let (c, what) = match me.state.fold {
            Some(fold) => match f.battle.drawn_in(&fold).1 {
                left if left > 0.0 => (AMBER, format!("Saut dans {:.0} s", left.ceil())),
                _ => (AMBER, format!("Arrivée dans {:.0} s", f.battle.fold_left(&fold).ceil())),
            },
            None if rest > 0.0 => (SOFT, format!("Trou noir prêt dans {:.0} s", rest.ceil())),
            None => (GREEN, "G maintenu : plier l'espace".to_owned()),
        };
        corner(c, &what);
        return;
    }
    let goal = match f.rush {
        Some(goal) => goal.and_then(|id| Some((id, (f.battle.alive_target(id as u16)?.pos - me.pos).length()))),
        None if f.battle.warp < 0.0 => {
            corner(SOFT, &format!("Trou noir prêt dans {:.0} s", f.battle.rush_rest().ceil()));
            return;
        }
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
        text(paint, at + vec2(0.0, 44.0), Align2::CENTER_CENTER, 13.0, SOFT, "les canons tournent ou n'ont pas l'angle");
    }
}

/// How well the anti-aircraft guns nearby have found their aim.
fn flak_warning(paint: &Painter, me: &Shown, sight: Pos2) {
    let e = me.exposure;
    if e < 0.1 {
        return;
    }
    let c = if e > 0.6 { RED } else { AMBER };
    let at = sight + vec2(0.0, 100.0);
    text(paint, at, Align2::CENTER_CENTER, 14.0, c, if e > 0.6 { "Éloigne-toi : la DCA t'a en ligne de mire" } else { "La DCA ajuste son tir" });
    let left = at + vec2(-60.0, 14.0);
    paint.line_segment([left, left + vec2(120.0, 0.0)], Stroke::new(4.0, Color32::from_black_alpha(150)));
    paint.line_segment([left, left + vec2(120.0 * e, 0.0)], Stroke::new(4.0, c));
}

/// Around the sight: an arrow towards each enemy that aims at the player,
/// bright if it can hit now, and how many there are.
fn hunters(paint: &Painter, f: &Flight, sight: Pos2) {
    let hunters = f.battle.hunters();
    if hunters.is_empty() {
        return;
    }
    let danger = hunters.iter().any(|h| h.1);
    for (pos, close) in &hunters {
        let v = f.camera.rot.conjugate().rotate(*pos - f.camera.pos);
        let dir = vec2(v.x, -v.y).normalized();
        let side = vec2(-dir.y, dir.x) * if *close { 7.0 } else { 5.0 };
        let p = sight + dir * 46.0;
        let c = if *close { RED } else { RED.gamma_multiply(0.75) };
        paint.add(egui::Shape::convex_polygon(vec![p + dir * if *close { 13.0 } else { 9.0 }, p + side, p - side], c, Stroke::NONE));
    }
    let c = if danger { RED } else { AMBER };
    let what = if hunters.len() == 1 { "1 ennemi te vise".into() } else { format!("{} ennemis te visent", hunters.len()) };
    text(paint, sight + vec2(0.0, 80.0), Align2::CENTER_CENTER, 14.0, c, &what);
}

/// Top left: the orders with their keys and how many follow each, then how
/// each wingman is doing.
fn squad_panel(paint: &Painter, f: &Flight, me: &Shown) {
    let corner = paint.clip_rect().left_top() + vec2(24.0, 22.0);
    let locks = f.leader.locks();
    text(paint, corner, Align2::LEFT_CENTER, 14.0, GREEN, "ESCOUADE");
    let c = if locks > 0 { AMBER } else { SOFT.gamma_multiply(0.6) };
    text(paint, corner + vec2(88.0, 0.0), Align2::LEFT_CENTER, 13.0, c, &format!("cibles verrouillées : {locks}"));
    let doing = f.leader.tasks.map(|t| match t {
        Task::Formation => 0,
        Task::Attack(_) => 1,
        Task::Cover => 2,
        Task::Engage => 3,
    });
    let formation = if f.leader.armed { "Formation d'attaque (Espace)" } else { "Formation d'esquive (Espace)" };
    for (i, name) in [formation, "Attaquer ma cible", "Me couvrir", "Engager l'ennemi"].into_iter().enumerate() {
        let count = doing.iter().filter(|d| **d == i).count();
        let c = if count > 0 { AMBER } else { SOFT.gamma_multiply(0.6) };
        let line = if count > 0 && count < SQUAD { format!("{}  {name} ({count})", i + 1) } else { format!("{}  {name}", i + 1) };
        text(paint, corner + vec2(0.0, 22.0 + i as f32 * 19.0), Align2::LEFT_CENTER, 14.0, c, &line);
    }
    for (i, wingman) in f.battle.squad().into_iter().enumerate() {
        let at = corner + vec2(0.0, 108.0 + i as f32 * 20.0);
        let Some((_, s)) = wingman else {
            text(paint, at, Align2::LEFT_CENTER, 13.0, SOFT.gamma_multiply(0.4), &format!("Ailier {}  aucun", i + 1));
            continue;
        };
        if !s.state.alive() {
            text(paint, at, Align2::LEFT_CENTER, 13.0, RED, &format!("Ailier {}  détruit, il revient", i + 1));
            continue;
        }
        text(paint, at, Align2::LEFT_CENTER, 13.0, SOFT, &format!("Ailier {}", i + 1));
        let share = s.state.hull as f32 / 15.0;
        let c = if share > 0.5 { GREEN } else if share > 0.25 { AMBER } else { RED };
        let left = at + vec2(58.0, 0.0);
        paint.line_segment([left, left + vec2(70.0, 0.0)], Stroke::new(5.0, Color32::from_black_alpha(150)));
        paint.line_segment([left, left + vec2(70.0 * share, 0.0)], Stroke::new(5.0, c));
        text(paint, left + vec2(80.0, 0.0), Align2::LEFT_CENTER, 13.0, SOFT, &metres((s.pos - me.pos).length()));
        let task = ["formation", "attaque", "te couvre", "engage"][doing[i]];
        text(paint, left + vec2(134.0, 0.0), Align2::LEFT_CENTER, 13.0, if doing[i] == 0 { SOFT.gamma_multiply(0.6) } else { GREEN }, task);
    }
}

fn target(paint: &Painter, f: &Flight, me: &Shown, t: &Shown, at: &impl Fn(Vec3) -> Option<Pos2>) {
    let area = paint.clip_rect();
    let c = color(t.state.team);
    let dist = (t.pos - me.pos).length();
    if t.state.class == Class::Frigate {
        // Its parts one by one, on the right.
        let corner = pos2(area.right() - 284.0, 60.0);
        text(paint, corner, Align2::LEFT_CENTER, 14.0, c, &format!("FRÉGATE ENNEMIE  {}", metres(dist)));
        ship_state(paint, corner + vec2(0.0, 24.0), t);
    }
    let speed = if f.pilot.helm { SHELL_SPEED } else { SHOT_SPEED };
    let aimed = f.battle.aimed_part(t, f.pilot.sight(me.rot), speed);
    if dist < PARTS_SEEN {
        for (i, place) in f.battle.open_parts(t) {
            let Some(p) = at(place).filter(|p| area.contains(*p)) else { continue };
            let part = &parts(t.state.class, t.state.team)[i];
            let left = t.state.parts[i] as f32 / state::PART_LEVELS as f32;
            let mine = aimed.is_some_and(|a| a.0 == i);
            // Only once they look big enough, or bars would cover the ship.
            let size = part.radius / dist.max(1.0) / f.camera.fov * area.height();
            if !mine && size < 7.0 {
                continue;
            }
            let wide = if mine { 22.0 } else { size.min(14.0) };
            pip(paint, p - vec2(wide, 0.0), 2.0 * wide, if mine { 4.0 } else { 3.0 }, left);
            if mine {
                text(paint, p - vec2(0.0, 8.0), Align2::CENTER_BOTTOM, 13.0, AMBER, single(part.kind));
            }
        }
    }
    if let Some(p) = at(t.pos).filter(|p| area.contains(*p)) {
        let sp = t.state.class.specs();
        let half = ((sp.radius + sp.half_length) / dist.max(1.0) * area.height()).clamp(14.0, 260.0);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let corner = p + vec2(x, y) * half;
            paint.line_segment([corner, corner - vec2(x * 9.0, 0.0)], Stroke::new(2.0, c));
            paint.line_segment([corner, corner - vec2(0.0, y * 9.0)], Stroke::new(2.0, c));
        }
        text(paint, p + vec2(0.0, half + 6.0), Align2::CENTER_TOP, 13.0, c, &metres(dist));
        let hull = t.state.hull as f32 / 15.0;
        let left = p + vec2(-24.0, half + 24.0);
        paint.line_segment([left, left + vec2(48.0, 0.0)], Stroke::new(3.0, Color32::from_black_alpha(140)));
        paint.line_segment([left, left + vec2(48.0 * hull, 0.0)], Stroke::new(3.0, c));
        if t.state.shield > 0 {
            let above = left - vec2(0.0, 5.0);
            paint.line_segment([above, above + vec2(48.0 * t.state.shield as f32 / 15.0, 0.0)], Stroke::new(3.0, BLUE));
        }
        // Aim here to hit a moving target.
        let range = if f.pilot.helm { SHELL_RANGE } else { Class::Fighter.specs().range };
        if dist < range {
            let aim = lead(me.pos, aimed.map_or(t.pos, |a| a.1), t.vel, speed);
            if let Some(a) = at(me.pos + aim * dist) {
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

fn metres(d: f32) -> String {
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

/// From this close, the parts of a frigate show their own bars.
const PARTS_SEEN: f32 = 3500.0;

/// What to call the parts of each kind.
const NAMES: [(Kind, &str); 6] =
    [(Kind::Engine, "Moteurs"), (Kind::Gun, "Canons"), (Kind::Heavy, "Artillerie"), (Kind::Flak, "DCA"), (Kind::Bridge, "Passerelle"), (Kind::Drive, "Trou noir")];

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

fn destroyed(kind: Kind) -> &'static str {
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
fn loss(kind: Kind, helm: bool) -> &'static str {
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

/// The kinds of parts that this ship has.
fn rows(s: &Shown) -> impl Iterator<Item = (Kind, &'static str)> + '_ {
    NAMES.into_iter().filter(|(k, _)| s.parts_of(*k).next().is_some())
}

/// The shield and the hull, then a row for each kind of part with one bar for
/// each part.
fn ship_state(paint: &Painter, at: Pos2, s: &Shown) {
    let mut y = at.y;
    if s.state.class == Class::Frigate {
        bar(paint, at, "Bouclier", s.state.shield as f32 / 15.0);
        y += 22.0;
    }
    bar(paint, pos2(at.x, y), "Coque", s.state.hull as f32 / 15.0);
    for (kind, name) in rows(s) {
        y += 22.0;
        let count = s.parts_of(kind).count() as f32;
        let gap = if count > 8.0 { 3.0 } else { 5.0 };
        let wide = (180.0 - gap * (count - 1.0)) / count;
        text(paint, pos2(at.x, y), Align2::LEFT_CENTER, 14.0, SOFT, name);
        for (i, left) in s.parts_of(kind).enumerate() {
            pip(paint, pos2(at.x + 76.0 + i as f32 * (wide + gap), y), wide, 7.0, left);
        }
    }
}

/// The bar of one part: only a red line once it is destroyed.
fn pip(paint: &Painter, left: Pos2, wide: f32, high: f32, share: f32) {
    let end = left + vec2(wide, 0.0);
    paint.line_segment([left, end], Stroke::new(high, Color32::from_black_alpha(170)));
    if share <= 0.0 {
        paint.line_segment([left, end], Stroke::new(1.5, RED));
        return;
    }
    let c = if share > 0.6 { GREEN } else if share > 0.3 { AMBER } else { RED };
    paint.line_segment([left, left + vec2(wide * share, 0.0)], Stroke::new(high, c));
}

fn bar(paint: &Painter, at: Pos2, name: &str, share: f32) {
    let c = if share > 0.5 { BLUE } else if share > 0.25 { AMBER } else { RED };
    text(paint, at, Align2::LEFT_CENTER, 14.0, SOFT, name);
    let left = at + vec2(76.0, 0.0);
    paint.line_segment([left, left + vec2(180.0, 0.0)], Stroke::new(8.0, Color32::from_black_alpha(150)));
    if share > 0.0 {
        paint.line_segment([left, left + vec2(180.0 * share, 0.0)], Stroke::new(8.0, c));
    } else {
        text(paint, left, Align2::LEFT_CENTER, 13.0, RED, "hors service");
    }
}
