//! Menus and flight instruments.

use battle_core::ai::lead;
use battle_core::math::{Vec3, vec3};
use battle_core::sim::{Class, SHOT_SPEED, Team};
use egui::{Align2, Color32, FontId, Painter, Pos2, RichText, Stroke, Vec2, pos2, vec2};
use session::link::Status;

use crate::battle::{Battle, Shown};
use crate::pilot::{Pilot, Style};
use crate::render::Camera;
use crate::settings::Settings;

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
            options(ui, settings);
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
    ui.horizontal(|ui| {
        ui.label("Pilotage :");
        for style in Style::ALL {
            ui.selectable_value(&mut s.style, style, style.name());
        }
    });
    ui.label(RichText::new(s.style.how()).size(13.0).color(SOFT));
    ui.checkbox(&mut s.help, "Aide à la visée : les tirs vont vers la cible proche du viseur");
    if s.style == Style::Plane {
        ui.checkbox(&mut s.pull, "Tirer la souris vers soi lève le nez");
    } else {
        ui.checkbox(&mut s.invert, "Inverser haut et bas");
    }
    ui.add_space(4.0);
    for (key, what) in [
        ("Clic gauche", "tirer"),
        ("F ou molette", "choisir la cible ; garder enfoncé pour zoomer"),
        ("Clic droit", if s.style.brakes() { "freiner et pivoter, puis propulsion" } else { "comme F" }),
        ("Z / S", if s.style == Style::Weightless { "avancer, reculer" } else { "accélérer, ralentir" }),
        ("Maj", "pleine puissance"),
        ("V", "vue extérieure ou cockpit"),
        ("1 à 5", "changer de pilotage en vol"),
        ("Échap", "pause et code de la partie"),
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

pub fn pause(ctx: &egui::Context, settings: &mut Settings, code: Option<&str>, players: Option<u32>) -> Option<Pause> {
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
        options(ui, settings);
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
    pub hint: bool,
    pub style_changed: bool,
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
        return;
    }

    if f.pilot.style == Style::Plane {
        horizon(&paint, f.camera, me, &at);
    }

    for (id, s) in f.battle.living() {
        if Some(id) == f.battle.my_id() || id as u16 == f.target {
            continue;
        }
        let dist = (s.pos - me.pos).length();
        let Some(p) = at(s.pos).filter(|p| area.contains(*p)) else { continue };
        let c = color(s.state.team);
        if s.state.human {
            text(&paint, p - vec2(0.0, 16.0), Align2::CENTER_BOTTOM, 13.0, c, "Joueur");
            diamond(&paint, p, 7.0, c);
        } else if s.state.class == Class::Frigate {
            text(&paint, p - vec2(0.0, 14.0), Align2::CENTER_BOTTOM, 12.0, c.gamma_multiply(0.7), &format!("Frégate {}", metres(dist)));
        } else if dist < 2500.0 {
            paint.circle_filled(p + vec2(0.0, -9.0), 1.8, c.gamma_multiply(0.8));
        }
    }
    if let Some(t) = f.battle.alive_target(f.target) {
        target(&paint, f, me, t, &at);
    }

    // Where the shots go, and where the mouse is pulling the nose.
    if let Some(p) = at(me.pos + me.rot.rotate(Vec3::FORWARD) * 900.0) {
        let c = if f.battle.since_i_hit < 0.12 || f.pilot.locked { AMBER } else { Color32::WHITE.gamma_multiply(0.85) };
        for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
            paint.line_segment([p + d * 6.0, p + d * 15.0], Stroke::new(2.0, c));
        }
        if !f.pilot.style.points() {
            let pull = Vec2::from(f.pilot.stick) * 110.0;
            if pull.length() > 14.0 {
                paint.line_segment([p + pull.normalized() * 18.0, p + pull], Stroke::new(1.0, SOFT.gamma_multiply(0.35)));
            }
            paint.circle_stroke(p + pull, 5.0, Stroke::new(1.5, SOFT));
        }
        if f.battle.since_kill < 1.6 {
            text(&paint, p + vec2(0.0, 56.0), Align2::CENTER_CENTER, 20.0, AMBER, "Ennemi détruit !");
        }
    }

    // Thrust gathered by braking.
    if f.battle.charge > 0.0
        && let Some(p) = at(me.pos + f.pilot.sight(me.rot) * 900.0)
    {
        let n = (f.battle.charge * 40.0).ceil() as usize;
        let points = (0..=n).map(|i| p + 27.0 * Vec2::angled(i as f32 / 40.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2)).collect();
        let c = if f.battle.charge >= 1.0 { AMBER } else { BLUE };
        paint.add(egui::Shape::line(points, Stroke::new(3.0, c)));
    }
    // Where the player points, which the ship follows.
    if f.pilot.style.points()
        && let Some(p) = at(me.pos + f.pilot.look.rotate(Vec3::FORWARD) * 900.0)
    {
        let c = if f.pilot.locked { AMBER } else { Color32::WHITE };
        paint.circle_stroke(p, 17.0, Stroke::new(2.0, c));
        paint.circle_filled(p, 2.0, c);
    }
    let mut x = 24.0;
    for (i, s) in Style::ALL.into_iter().enumerate() {
        let on = s == f.pilot.style;
        let label = format!("{} {}", i + 1, s.name());
        let c = if on { AMBER } else { SOFT.gamma_multiply(0.55) };
        text(&paint, pos2(area.left() + x, 24.0), Align2::LEFT_CENTER, 13.0, c, &label);
        x += 14.0 + label.chars().count() as f32 * 7.0;
    }
    if f.style_changed {
        text(&paint, centre - vec2(0.0, 190.0), Align2::CENTER_CENTER, 24.0, AMBER, f.pilot.style.name());
        text(&paint, centre - vec2(0.0, 160.0), Align2::CENTER_CENTER, 15.0, Color32::WHITE, f.pilot.style.how());
    }

    // Ship's state, bottom left.
    for (i, (name, hp)) in ["Coque", "Moteurs", "Armes"].iter().zip(me.state.hp).enumerate() {
        let y = area.bottom() - 92.0 + i as f32 * 26.0;
        bar(&paint, pos2(24.0, y), name, hp as f32 / 15.0);
    }
    let x = area.right() - 24.0;
    text(&paint, pos2(x, area.bottom() - 92.0), Align2::RIGHT_CENTER, 24.0, Color32::WHITE, &format!("{:.0} m/s", me.vel.length()));
    text(&paint, pos2(x, area.bottom() - 66.0), Align2::RIGHT_CENTER, 14.0, SOFT, &format!("Gaz {:.0} %", f.pilot.throttle * 100.0));
    text(&paint, pos2(x, area.bottom() - 40.0), Align2::RIGHT_CENTER, 14.0, SOFT, &format!("Ennemis détruits : {}", f.battle.kills()));
    if f.hint {
        let line = "1 à 5 : pilotage    Clic gauche : tirer    F : cible et zoom    Maj : pleine puissance    V : cockpit    Échap : commandes";
        text(&paint, pos2(centre.x, area.bottom() - 26.0), Align2::CENTER_CENTER, 14.0, SOFT, line);
    }
}

/// Lines that stay level while the ship tilts, as in a fighter plane.
fn horizon(paint: &Painter, camera: &Camera, me: &Shown, at: &impl Fn(Vec3) -> Option<Pos2>) {
    let up = vec3(0.0, 1.0, 0.0);
    let ahead = camera.rot.rotate(Vec3::FORWARD);
    let flat = ahead - up * ahead.dot(up);
    // Looking straight up or down, there is no side to draw it on.
    let shown = ((flat.length() - 0.15) * 5.0).clamp(0.0, 1.0);
    let heading = flat.normalized_or(Vec3::FORWARD);
    let side = up.cross(heading);
    let point = |pitch: f32, x: f32| at(camera.pos + (heading * pitch.cos() + up * pitch.sin() + side * x) * 1000.0);
    for step in -5i32..=5 {
        let pitch = (step as f32 * 15.0).to_radians();
        let (from, to, light) = if step == 0 { (0.10, 0.42, 0.55) } else { (0.10, 0.18, 0.3) };
        let c = SOFT.gamma_multiply(light * shown);
        for s in [-1.0, 1.0] {
            let (Some(a), Some(b)) = (point(pitch, s * from), point(pitch, s * to)) else { continue };
            if step < 0 {
                paint.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.5, c), 6.0, 5.0));
            } else {
                paint.line_segment([a, b], Stroke::new(1.5, c));
            }
            if step != 0 {
                paint.text(b + (b - a).normalized() * 14.0, Align2::CENTER_CENTER, (step * 15).abs(), FontId::proportional(11.0), c);
            }
        }
    }
    // Where the ship is really going: it slides outwards in turns.
    if let Some(p) = at(me.pos + me.vel.normalized_or(Vec3::FORWARD) * 900.0) {
        let stroke = Stroke::new(1.5, BLUE.gamma_multiply(0.7));
        paint.circle_stroke(p, 4.0, stroke);
        for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0)] {
            paint.line_segment([p + d * 4.0, p + d * 10.0], stroke);
        }
    }
}

fn target(paint: &Painter, f: &Flight, me: &Shown, t: &Shown, at: &impl Fn(Vec3) -> Option<Pos2>) {
    let area = paint.clip_rect();
    let c = color(t.state.team);
    let dist = (t.pos - me.pos).length();
    if let Some(p) = at(t.pos).filter(|p| area.contains(*p)) {
        let sp = t.state.class.specs();
        let half = ((sp.radius + sp.half_length) / dist.max(1.0) * area.height()).clamp(14.0, 260.0);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let corner = p + vec2(x, y) * half;
            paint.line_segment([corner, corner - vec2(x * 9.0, 0.0)], Stroke::new(2.0, c));
            paint.line_segment([corner, corner - vec2(0.0, y * 9.0)], Stroke::new(2.0, c));
        }
        text(paint, p + vec2(0.0, half + 6.0), Align2::CENTER_TOP, 13.0, c, &metres(dist));
        let hull = t.state.hp[0] as f32 / 15.0;
        let left = p + vec2(-24.0, half + 24.0);
        paint.line_segment([left, left + vec2(48.0, 0.0)], Stroke::new(3.0, Color32::from_black_alpha(140)));
        paint.line_segment([left, left + vec2(48.0 * hull, 0.0)], Stroke::new(3.0, c));
        // Aim here to hit a moving target.
        if dist < Class::Fighter.specs().range {
            let aim = lead(me.pos, t.pos, t.vel, SHOT_SPEED);
            if let Some(a) = at(me.pos + aim * 900.0) {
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
