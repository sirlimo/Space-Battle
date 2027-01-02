//! What the displays of a ship show: the screens of a cockpit and the holograms of
//! a bridge. All is drawn on one sheet, see `mesh::displays`, which the scene then
//! shows on panes of its own.

use battle_core::math::Vec3;
use battle_core::parts::{Kind, SLICES, parts};
use battle_core::sim::{Class, SQUAD, Task};
use battle_core::state::{PART_LEVELS, Pilot};
use egui::epaint::{ClippedShape, CornerRadiusF32, RectShape};
use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, vec2};
use session::link::Status;

use crate::battle::Shown;
use crate::hud::{Flight, loss, destroyed, metres};
use crate::mesh::displays::Display;

const ICE: Color32 = Color32::from_rgb(130, 225, 255);
/// Of each team, blue then red.
const SIDES: [Color32; 2] = [ICE, RED];
const DIM: Color32 = Color32::from_rgb(92, 165, 196);
const FAINT: Color32 = Color32::from_rgb(20, 52, 70);
const GREEN: Color32 = Color32::from_rgb(120, 240, 170);
const AMBER: Color32 = Color32::from_rgb(255, 185, 70);
const RED: Color32 = Color32::from_rgb(255, 80, 60);

/// One display on the sheet. Places are in pixels from its corner.
struct Page<'a> {
    ctx: &'a egui::Context,
    corner: Vec2,
    size: Vec2,
    /// Points in a pixel.
    k: f32,
    out: &'a mut Vec<ClippedShape>,
}

impl Page<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        ((self.corner + vec2(x, y)) * self.k).to_pos2()
    }
    fn put(&mut self, shape: Shape) {
        let clip_rect = Rect::from_min_size((self.corner * self.k).to_pos2(), self.size * self.k);
        self.out.push(ClippedShape { clip_rect, shape, transform_after_tessellation: Default::default() });
    }
    fn text(&mut self, x: f32, y: f32, align: Align2, size: f32, c: Color32, what: impl Into<String>) {
        let galley = self.ctx.fonts_mut(|f| f.layout_no_wrap(what.into(), FontId::proportional(size * self.k), c));
        let place = align.anchor_size(self.at(x, y), galley.size());
        self.put(Shape::galley(place.min, galley, c));
    }
    fn left(&mut self, x: f32, y: f32, size: f32, c: Color32, what: impl Into<String>) {
        self.text(x, y, Align2::LEFT_CENTER, size, c, what);
    }
    fn right(&mut self, x: f32, y: f32, size: f32, c: Color32, what: impl Into<String>) {
        self.text(x, y, Align2::RIGHT_CENTER, size, c, what);
    }
    fn middle(&mut self, x: f32, y: f32, size: f32, c: Color32, what: impl Into<String>) {
        self.text(x, y, Align2::CENTER_CENTER, size, c, what);
    }
    fn line(&mut self, points: &[(f32, f32)], wide: f32, c: Color32) {
        let points = points.iter().map(|p| self.at(p.0, p.1)).collect();
        self.put(Shape::line(points, Stroke::new(wide * self.k, c)));
    }
    fn outline(&mut self, points: &[(f32, f32)], wide: f32, c: Color32, fill: Color32) {
        let points: Vec<Pos2> = points.iter().map(|p| self.at(p.0, p.1)).collect();
        self.put(Shape::convex_polygon(points, fill, Stroke::new(wide * self.k, c)));
    }
    fn circle(&mut self, x: f32, y: f32, r: f32, wide: f32, c: Color32) {
        self.put(Shape::circle_stroke(self.at(x, y), r * self.k, Stroke::new(wide * self.k, c)));
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, c: Color32) {
        self.put(Shape::circle_filled(self.at(x, y), r * self.k, c));
    }
    fn cell(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color32, fill: Color32) {
        let rect = Rect::from_min_size(self.at(x, y), vec2(w, h) * self.k);
        self.put(Shape::Rect(RectShape::new(rect, CornerRadiusF32::same(4.0 * self.k), fill, Stroke::new(2.0 * self.k, c), StrokeKind::Inside)));
    }
    /// The background and the title.
    fn frame(&mut self, title: &str) {
        let (w, h) = (self.size.x, self.size.y);
        self.cell(3.0, 3.0, w - 6.0, h - 6.0, FAINT, Color32::from_rgb(7, 24, 36));
        for (x, y) in [(6.0, 6.0), (w - 6.0, 6.0), (6.0, h - 6.0), (w - 6.0, h - 6.0)] {
            let (dx, dy) = (if x < w / 2.0 { 26.0 } else { -26.0 }, if y < h / 2.0 { 26.0 } else { -26.0 });
            self.line(&[(x + dx, y), (x, y), (x, y + dy)], 3.0, DIM);
        }
        if !title.is_empty() {
            self.left(24.0, 34.0, 28.0, ICE, title);
            self.line(&[(24.0, 56.0), (w - 24.0, 56.0)], 2.0, FAINT);
        }
    }
}

/// How a system does, from how much of it is left.
fn health(share: f32) -> (Color32, &'static str) {
    match share {
        s if s <= 0.0 => (RED, "HORS SERVICE"),
        s if s < 0.34 => (RED, "CRITIQUE"),
        s if s < 0.67 => (AMBER, "DÉGRADÉ"),
        _ => (GREEN, "NOMINAL"),
    }
}

fn percent(share: f32) -> String {
    format!("{:.0} %", share * 100.0)
}

/// Draws the displays that this player can see.
pub fn draw(ctx: &egui::Context, f: &Flight) -> Vec<ClippedShape> {
    let mut out = Vec::new();
    let k = 1.0 / ctx.pixels_per_point();
    let Some(me) = f.battle.me() else { return out };
    let mut on = |what: Display, draw: &dyn Fn(&mut Page)| {
        let [x, y, w, h] = what.spot();
        draw(&mut Page { ctx, corner: vec2(x, y), size: vec2(w, h), k, out: &mut out });
    };
    on(Display::Squad, &|p| squad(p, f, me));
    on(Display::Radar, &|p| radar(p, f, me));
    if me.state.class.big() {
        on(Display::Systems, &|p| systems(p, f, me));
    } else {
        on(Display::Own, &|p| fighter(p, me));
    }
    if let Some(t) = f.battle.alive_target(f.target) {
        on(Display::Target, &|p| target(p, me, t));
    }
    on(Display::Strip, &|p| strip(p, f, me));
    if let Some(lines) = news(f, me) {
        on(Display::Banner, &|p| {
            let one = lines.len() == 1;
            for (i, (c, what)) in lines.iter().take(2).enumerate() {
                p.middle(512.0, if one { 80.0 } else { 46.0 + 64.0 * i as f32 }, 46.0, *c, what);
            }
        });
    }
    out
}

/// The orders with their keys and how many follow each, then how each wingman is
/// doing.
fn squad(p: &mut Page, f: &Flight, me: &Shown) {
    p.frame("ESCOUADE");
    let locks = f.leader.locks();
    if locks > 0 {
        p.right(488.0, 34.0, 24.0, AMBER, format!("{locks} cible{}", if locks > 1 { "s" } else { "" }));
    }
    let doing = f.leader.tasks.map(|t| match t {
        Task::Formation => 0,
        Task::Attack(_) => 1,
        Task::Cover => 2,
        Task::Engage => 3,
    });
    let formation = if f.leader.armed { "Formation d'attaque" } else { "Formation d'esquive" };
    for (i, name) in [formation, "Attaquer ma cible", "Me couvrir", "Engager l'ennemi"].into_iter().enumerate() {
        let count = doing.iter().filter(|d| **d == i).count();
        let y = 88.0 + i as f32 * 42.0;
        let c = if count > 0 { ICE } else { DIM };
        p.cell(24.0, y - 17.0, 34.0, 34.0, c, if count > 0 { FAINT } else { Color32::TRANSPARENT });
        p.middle(41.0, y, 25.0, c, (i + 1).to_string());
        p.left(74.0, y, 28.0, c, name);
        if count > 0 && count < SQUAD {
            p.right(488.0, y, 28.0, ICE, format!("×{count}"));
        }
    }
    p.line(&[(24.0, 252.0), (488.0, 252.0)], 2.0, FAINT);
    for (i, wingman) in f.battle.squad().into_iter().enumerate() {
        let y = 290.0 + i as f32 * 52.0;
        p.left(24.0, y, 28.0, DIM, format!("Ailier {}", i + 1));
        let Some((_, s)) = wingman else {
            p.left(150.0, y, 26.0, DIM, "aucun");
            continue;
        };
        if !s.state.alive() {
            p.left(150.0, y, 26.0, RED, if f.battle.brief().left.is_some() { "détruit" } else { "détruit, il revient" });
            continue;
        }
        let share = s.state.hull as f32 / 15.0;
        p.right(236.0, y, 30.0, health(share).0, percent(share));
        p.right(352.0, y, 26.0, ICE, metres((s.pos - me.pos).length()));
        let task = ["formation", "attaque", "couvre", "engage"][doing[i]];
        p.right(488.0, y, 25.0, if doing[i] == 0 { DIM } else { GREEN }, task);
    }
}

/// Everyone around, seen from above the ship, which points up.
fn radar(p: &mut Page, f: &Flight, me: &Shown) {
    p.frame("");
    const REACH: f32 = 6000.0;
    const EDGE: f32 = 206.0;
    let (cx, cy) = (256.0, 246.0);
    // Near things take more room than far ones.
    let away = |d: f32| (d / REACH).min(1.0).sqrt() * EDGE;
    for (d, c) in [(500.0, FAINT), (2000.0, FAINT), (REACH, DIM)] {
        p.circle(cx, cy, away(d), 2.0, c);
    }
    p.line(&[(cx - EDGE, cy), (cx + EDGE, cy)], 1.5, FAINT);
    p.line(&[(cx, cy - EDGE), (cx, cy + EDGE)], 1.5, FAINT);
    // What the camera sees.
    let wide = 0.75f32;
    for s in [-1.0, 1.0] {
        p.line(&[(cx, cy), (cx + s * wide.sin() * EDGE, cy - wide.cos() * EDGE)], 1.5, FAINT);
    }
    let sweep = (f.battle.ticks() / 60.0 * 1.6) % std::f32::consts::TAU;
    p.line(&[(cx, cy), (cx + sweep.sin() * EDGE, cy - sweep.cos() * EDGE)], 2.0, FAINT);
    let place = |at: Vec3| {
        let v = me.rot.conjugate().rotate(at - me.pos);
        let flat = v.x.hypot(v.z).max(0.01);
        let r = away(flat);
        (cx + v.x / flat * r, cy - v.z / flat * r, (v.y / 60.0).clamp(-26.0, 26.0))
    };
    let squad = f.battle.squad().map(|w| w.map(|w| w.0));
    for (id, s) in f.battle.living() {
        if Some(id) == f.battle.my_id() || (s.pos - me.pos).length() > REACH {
            continue;
        }
        let (x, y, high) = place(s.pos);
        let c = if squad.contains(&Some(id)) { GREEN } else { SIDES[s.state.team as usize] };
        if s.state.class.big() {
            // A stem tells how far above or below it is.
            p.line(&[(x, y), (x, y - high)], 2.0, c.gamma_multiply(0.6));
            let nose = me.rot.conjugate().rotate(s.rot.rotate(Vec3::FORWARD));
            let (sin, cos) = nose.x.atan2(nose.z).sin_cos();
            let k = if s.state.class == Class::Mothership { 2.2 } else { 1.0 };
            let turn = |a: f32, b: f32| (x + a * cos + b * sin, y - high - b * cos + a * sin);
            p.outline(&[turn(0.0, 15.0 * k), turn(6.0 * k, -11.0 * k), turn(-6.0 * k, -11.0 * k)], 2.0, c, c.gamma_multiply(0.35));
        } else {
            p.dot(x, y, 3.2, c);
        }
        if s.state.pilot == Pilot::Human {
            p.circle(x, y, 8.0, 2.0, c);
        }
        if id as u16 == f.target {
            p.circle(x, y, 13.0, 3.0, AMBER);
        } else if f.leader.locked(id as u16) {
            p.circle(x, y, 10.0, 2.0, AMBER);
        }
    }
    p.outline(&[(cx, cy - 11.0), (cx + 7.0, cy + 8.0), (cx - 7.0, cy + 8.0)], 2.0, Color32::WHITE, ICE);
    let score = f.battle.score();
    let ours = me.state.team as usize;
    let brief = f.battle.brief();
    p.left(22.0, 32.0, 30.0, SIDES[ours], format!("Nous {}", score[ours]));
    p.right(490.0, 32.0, 30.0, SIDES[1 - ours], format!("Eux {}", score[1 - ours]));
    if let Some(left) = f.battle.seconds_left().filter(|_| brief.outcome.is_none()) {
        p.middle(256.0, 32.0, 30.0, if left < 60 { AMBER } else { ICE }, clock(left));
    }
    if let Some(left) = brief.left {
        // Ships that each side has or can still get.
        p.left(22.0, 64.0, 24.0, DIM, format!("reste {}", left[ours]));
        p.right(490.0, 64.0, 24.0, DIM, format!("reste {}", left[1 - ours]));
    }
    if brief.goal > 0 {
        p.middle(256.0, 482.0, 26.0, DIM, format!("but {}", brief.goal));
    }
    p.left(26.0, 480.0, 30.0, DIM, format!("Toi : {}", f.battle.kills()));
    let corner = match f.battle.status() {
        _ if f.god => Some((AMBER, "MODE DIEU".to_owned())),
        Status::Connected { ping_ms: Some(ms), relayed } => Some((DIM, format!("{ms} ms{}", if relayed { " relais" } else { "" }))),
        _ => None,
    };
    if let Some((c, what)) = corner {
        p.right(486.0, 480.0, 28.0, c, what);
    }
}

pub fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The player's fighter seen from above, each system beside its place.
fn fighter(p: &mut Page, me: &Shown) {
    p.frame("INTÉGRITÉ");
    let hull = me.state.hull as f32 / 15.0;
    let (c, word) = health(hull);
    p.right(488.0, 34.0, 28.0, c, word);
    let on = |x: f32, z: f32| (256.0 + x * 21.0, 262.0 - z * 21.0);
    let fill = c.gamma_multiply(0.10);
    for s in [-1.0, 1.0] {
        p.outline(&[on(s, 2.4), on(s * 3.2, 0.4), on(s * 6.6, -2.7), on(s * 6.6, -4.9), on(s, -4.8)], 2.5, c.gamma_multiply(0.7), fill);
    }
    p.outline(&[on(0.0, 8.6), on(0.8, 6.0), on(1.25, 2.0), on(1.5, -2.9), on(1.1, -5.5), on(-1.1, -5.5), on(-1.5, -2.9), on(-1.25, 2.0), on(-0.8, 6.0)], 2.5, c, fill);
    p.middle(256.0, 226.0, 30.0, c, percent(hull));
    let mut seen = [0; 2];
    for (part, left) in parts(me.state.class, me.state.team).iter().zip(me.state.parts) {
        let left = left as f32 / battle_core::state::PART_LEVELS as f32;
        let (c, _) = health(left);
        let what = if left > 0.0 { percent(left) } else { "HS".into() };
        let (x, y) = on(part.pos.x, part.pos.z);
        let s = part.pos.x.signum();
        match part.kind {
            Kind::Gun => {
                seen[0] += 1;
                p.line(&[on(part.pos.x, 4.4), on(part.pos.x, -2.6)], 6.0, c);
                p.middle(x + s * 44.0, 116.0, 29.0, DIM, if s < 0.0 { "Canon G" } else { "Canon D" });
                p.middle(x + s * 44.0, 148.0, 30.0, c, what);
            }
            Kind::Engine => {
                seen[1] += 1;
                p.circle(x, y, 15.0, 5.0, c);
                p.middle(x + s * 104.0, 422.0, 29.0, DIM, if s < 0.0 { "Moteur G" } else { "Moteur D" });
                p.middle(x + s * 104.0, 456.0, 30.0, c, what);
            }
            _ => {
                p.circle(x, y, 13.0, 4.0, c);
                p.dot(x, y, 5.0, c);
                p.middle(256.0, 422.0, 29.0, DIM, "Trou noir");
                p.middle(256.0, 456.0, 30.0, c, what);
            }
        }
    }
}

/// All the systems of the player's frigate, one by one.
fn systems(p: &mut Page, f: &Flight, me: &Shown) {
    p.frame("INTÉGRITÉ DES SYSTÈMES");
    for (x, name, share, up) in [(24.0, "Bouclier", me.state.shield as f32 / 15.0, "ACTIF"), (396.0, "Coque", me.state.hull as f32 / 15.0, "")] {
        let (c, word) = health(share);
        p.left(x, 96.0, 28.0, DIM, name);
        p.right(x + 230.0, 96.0, 36.0, c, percent(share));
        let open = if name == "Coque" { me.breaches() } else { 0 };
        let (c, word) = match open {
            0 => (c, word.to_owned()),
            1 => (RED, "1 BRÈCHE".to_owned()),
            n => (RED, format!("{n} BRÈCHES")),
        };
        p.left(x + 240.0, 98.0, 20.0, c, if up.is_empty() { word } else if share <= 0.0 { "TOMBÉ".to_owned() } else { up.to_owned() });
    }
    // The hull from stern to bow, port above starboard.
    for (i, left) in me.state.zones.iter().enumerate() {
        let (slice, side) = ((i % SLICES) as f32, (i / SLICES) as f32);
        let (c, _) = health(*left as f32 / PART_LEVELS as f32);
        p.cell(396.0 + slice * 43.0, 118.0 + side * 11.0, 40.0, 9.0, c, c.gamma_multiply(0.35));
    }
    let row = |p: &mut Page, y: f32, name: &str, all: Vec<f32>| {
        p.left(24.0, y, 28.0, DIM, name);
        let wide = if all.len() > 6 { 43.0 } else { 82.0 };
        for (i, left) in all.into_iter().enumerate() {
            let (c, _) = health(left);
            let x = 212.0 + i as f32 * (wide + 1.5);
            p.cell(x, y - 21.0, wide - 3.0, 42.0, c, c.gamma_multiply(if left > 0.0 { 0.12 } else { 0.35 }));
            let what = if left <= 0.0 { "HS".into() } else if wide > 50.0 { percent(left) } else { format!("{:.0}", left * 100.0) };
            p.middle(x + wide * 0.5 - 1.5, y, if wide > 50.0 { 25.0 } else { 20.0 }, c, what);
        }
    };
    let all = |kind| me.parts_of(kind).collect::<Vec<_>>();
    row(p, 162.0, "Propulsion", all(Kind::Engine));
    row(p, 218.0, "Artillerie", all(Kind::Heavy));
    row(p, 274.0, "DCA", all(Kind::Flak));
    p.line(&[(24.0, 308.0), (744.0, 308.0)], 2.0, FAINT);
    let mut long = |y: f32, name: &str, kind: Kind, note: String, plain: bool| {
        let left = me.parts_of(kind).next().unwrap_or(0.0);
        let (c, word) = health(left);
        p.left(24.0, y, 28.0, DIM, name);
        p.left(212.0, y, 32.0, c, percent(left));
        let what = if left > 0.0 && !note.is_empty() { note } else { word.to_owned() };
        p.left(330.0, y, 26.0, if left > 0.0 && plain { ICE } else { c }, what);
    };
    long(346.0, "Passerelle", Kind::Bridge, String::new(), false);
    long(396.0, "Trou noir", Kind::Drive, drive(f, me).1, true);
    // The heavy guns that can shoot now.
    if let Some(turrets) = f.battle.my_turrets() {
        let ready = turrets.iter().filter(|t| t.0 && t.1 >= 1.0).count();
        p.left(24.0, 446.0, 28.0, DIM, "Tir");
        let (c, what) = match (ready, turrets.iter().any(|t| t.0)) {
            (0, false) => (DIM, "aucune tourelle n'a l'angle".to_owned()),
            (0, true) => (AMBER, "rechargement".to_owned()),
            (n, _) => (GREEN, format!("{n} tourelle{} prête{0}", if n > 1 { "s" } else { "" })),
        };
        p.left(212.0, 446.0, 28.0, c, what);
    }
}

/// The player's target, system by system.
fn target(p: &mut Page, me: &Shown, t: &Shown) {
    p.frame("CIBLE");
    p.right(488.0, 34.0, 28.0, AMBER, metres((t.pos - me.pos).length()));
    let frigate = t.state.class.big();
    p.left(24.0, 90.0, 30.0, ICE, match t.state.class {
        Class::Fighter => "Chasseur ennemi",
        Class::Frigate => "Frégate ennemie",
        Class::Mothership => "Vaisseau mère ennemi",
    });
    let mut y = 142.0;
    let mut row = |name: &str, share: f32, note: String| {
        let (c, _) = health(share);
        p.left(24.0, y, 28.0, DIM, name);
        p.right(330.0, y, 30.0, c, if share > 0.0 { percent(share) } else { "HS".into() });
        p.right(488.0, y, 26.0, DIM, note);
        y += 44.0;
    };
    if frigate {
        row("Bouclier", t.state.shield as f32 / 15.0, String::new());
    }
    let open = t.breaches();
    row("Coque", t.state.hull as f32 / 15.0, if open > 0 { format!("{open} brèche{}", if open > 1 { "s" } else { "" }) } else { String::new() });
    for (kind, name) in [(Kind::Engine, "Moteurs"), (Kind::Gun, "Canons"), (Kind::Heavy, "Artillerie"), (Kind::Flak, "DCA"), (Kind::Bridge, "Passerelle"), (Kind::Drive, "Trou noir")] {
        let all: Vec<f32> = t.parts_of(kind).collect();
        if all.is_empty() {
            continue;
        }
        let note = if all.len() > 1 { format!("{} sur {}", all.iter().filter(|l| **l > 0.0).count(), all.len()) } else { String::new() };
        row(name, all.iter().sum::<f32>() / all.len() as f32, note);
    }
}

/// What the black hole can do now.
fn drive(f: &Flight, me: &Shown) -> (Color32, String) {
    if !me.works(Kind::Drive) {
        return (RED, "détruit".into());
    }
    if !f.battle.brief().jumps {
        return (DIM, "verrouillé".into());
    }
    if let Some(fold) = me.state.fold {
        let left = f.battle.drawn_in(&fold).1;
        return (AMBER, if left > 0.0 { format!("saut dans {:.0} s", left.ceil()) } else { format!("arrivée dans {:.0} s", f.battle.fold_left(&fold).ceil()) });
    }
    let rest = if me.state.class.big() { f.battle.fold_rest() } else { f.battle.rush_rest() };
    if rest > 0.0 {
        return (DIM, format!("recharge {:.0} s", rest.ceil()));
    }
    if f.rush.is_some() { (AMBER, "en course".into()) } else { (GREEN, "prêt (G)".into()) }
}

fn strip(p: &mut Page, f: &Flight, me: &Shown) {
    let (c, hole) = drive(f, me);
    let cells = [(80.0, "Vitesse", ICE, format!("{:.0} m/s", me.vel.length())), (390.0, "Gaz", ICE, percent(f.pilot.throttle)), (630.0, "Trou noir", c, hole)];
    // A faint pane, for bright things behind.
    p.cell(3.0, 3.0, 1018.0, 122.0, Color32::TRANSPARENT, Color32::from_rgba_unmultiplied(4, 14, 22, 130));
    for (x, name, c, what) in cells {
        p.left(x, 28.0, 34.0, DIM, name);
        p.left(x, 84.0, 54.0, c, what);
    }
}

/// What the player must know now, most pressing first.
fn news(f: &Flight, me: &Shown) -> Option<Vec<(Color32, String)>> {
    if !me.state.alive() {
        return None;
    }
    let mut out = Vec::new();
    if f.battle.since_lost < 2.6
        && let Some((kind, mine)) = f.battle.last_lost
    {
        out.push(if mine { (RED, loss(kind, f.pilot.helm).to_owned()) } else { (AMBER, format!("{} !", destroyed(kind))) });
    }
    if f.battle.since_kill < 1.6 {
        out.push((GREEN, "Ennemi détruit".into()));
    }
    if f.leader.since_news < 2.5 {
        out.push((ICE, f.leader.news.clone()));
    }
    if me.exposure > 0.1 {
        out.push(if me.exposure > 0.6 { (RED, "La DCA t'a en ligne de mire : éloigne-toi".into()) } else { (AMBER, format!("La DCA règle son tir : {}", percent(me.exposure))) });
    }
    let hunters = f.battle.hunters();
    if !hunters.is_empty() {
        let c = if hunters.iter().any(|h| h.1) { RED } else { AMBER };
        out.push((c, if hunters.len() == 1 { "1 ennemi te vise".into() } else { format!("{} ennemis te visent", hunters.len()) }));
    }
    if !f.pilot.helm
        && let Some(h) = f.battle.hangar_near()
    {
        out.push((GREEN, format!("Hangar à {} : entre dedans", metres(h.far))));
    }
    (!out.is_empty()).then_some(out)
}
