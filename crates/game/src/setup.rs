//! The screen where a new battle is created.

use battle_core::rules::{ENDLESS, MOST_FIGHTERS, MOST_FRIGATES, MOST_MOTHERSHIPS, Rules, Skill};
use battle_core::sim::{SQUAD, Team};
use egui::{Color32, RichText, Slider, Ui, vec2};

use crate::settings::Settings;

pub enum Done {
    Start,
    Back,
}

const TITLE: Color32 = Color32::from_rgb(90, 175, 255);
const FOE: Color32 = Color32::from_rgb(255, 95, 70);
const SOFT: Color32 = Color32::from_rgb(190, 205, 220);
const AMBER: Color32 = Color32::from_rgb(255, 190, 80);

/// More ships than this ask a lot of the graphics card.
const MANY: u32 = 400;

const SIZES: [(f32, &str); 4] = [(0.6, "Petit"), (1.0, "Normal"), (1.6, "Grand"), (2.4, "Immense")];

fn presets() -> [(&'static str, &'static str, Rules); 4] {
    [
        ("Escarmouche", "Petits groupes, une frégate chacun, une flotte de renfort. 10 minutes.", Rules::skirmish()),
        ("Bataille", "300 vaisseaux et un vaisseau mère par camp. Le premier à 2000 points gagne, ou le meilleur après 20 minutes.", Rules::battle()),
        ("Guerre totale", "600 vaisseaux et deux vaisseaux mères parmi des épaves, trois flottes de renfort. 30 minutes.", Rules::total_war()),
        ("Sans fin", "300 vaisseaux et des renforts illimités : la bataille ne s'arrête jamais.", Rules::default()),
    ]
}

pub fn draw(ui: &mut Ui, s: &mut Settings, host: bool) -> Option<Done> {
    let mut done = None;
    ui.spacing_mut().slider_width = 150.0;
    ui.label(RichText::new(if host { "HÉBERGER UNE PARTIE" } else { "NOUVELLE PARTIE" }).size(26.0).strong().color(TITLE));
    let chosen = presets().iter().position(|p| p.2 == s.rules);
    ui.columns(5, |c| {
        for (i, (name, about, rules)) in presets().into_iter().enumerate() {
            c[i].vertical_centered_justified(|ui| {
                if ui.selectable_label(chosen == Some(i), RichText::new(name).size(17.0)).on_hover_text(about).clicked() {
                    s.rules = rules;
                }
            });
        }
        c[4].vertical_centered_justified(|ui| {
            // Not a choice: lights up as soon as anything is changed.
            ui.selectable_label(chosen.is_none(), RichText::new("Personnalisé").size(17.0))
        });
    });
    ui.label(RichText::new(chosen.map_or("Tes propres réglages. Ils seront gardés pour la prochaine fois.", |i| presets()[i].1)).color(SOFT));
    ui.separator();

    ui.allocate_ui_with_layout(vec2(600.0, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_height(32.0);
        ui.label(RichText::new("Ton camp").size(18.0).strong().color(TITLE));
        ui.add_space(12.0);
        for (team, name, color) in [(Team::Blue, "Bleus", TITLE), (Team::Red, "Rouges", FOE)] {
            let text = RichText::new(name).size(18.0).strong();
            let text = if s.side == team { text.color(Color32::WHITE) } else { text.color(color) };
            if ui.add_sized([130.0, 32.0], egui::Button::selectable(s.side == team, text)).clicked() {
                s.side = team;
            }
        }
    });
    let (r, side) = (&mut s.rules, s.side);
    ui.columns(2, |c| {
        c.iter_mut().for_each(compact);
        fleets(&mut c[0], r, side);
        field(&mut c[0], r);
        ending(&mut c[1], r);
        fight(&mut c[1], r);
    });
    ui.separator();
    if host {
        ui.columns(2, |c| {
            c.iter_mut().for_each(compact);
            line(&mut c[0], "Joueurs au maximum", |ui| ui.add(Slider::new(&mut s.players, 2..=40)));
            c[1].checkbox(&mut s.cooperative, "Tous les joueurs dans ton camp");
        });
    }
    let total: u32 = s.rules.fleets.iter().map(|f| f.fighters + f.frigates + f.motherships).sum();
    let (color, note) = if total > MANY {
        (AMBER, format!("{total} vaisseaux au départ : il faut une bonne carte graphique."))
    } else {
        (SOFT, format!("{total} vaisseaux au départ."))
    };
    ui.label(RichText::new(note).color(color));
    ui.columns(2, |c| {
        c[0].vertical_centered_justified(|ui| {
            if ui.button("Retour").clicked() {
                done = Some(Done::Back);
            }
        });
        c[1].vertical_centered_justified(|ui| {
            let what = if host { "Ouvrir la partie" } else { "Lancer la bataille" };
            if ui.add(egui::Button::new(RichText::new(what).strong().color(Color32::WHITE)).fill(Color32::from_rgb(30, 90, 150))).clicked() {
                done = Some(Done::Start);
            }
        });
    });
    done
}

/// Small boxes, so that names, sliders and values line up.
fn compact(ui: &mut Ui) {
    ui.spacing_mut().button_padding = vec2(8.0, 3.0);
    ui.spacing_mut().interact_size.y = 26.0;
}

fn title(ui: &mut Ui, what: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(what).size(18.0).strong().color(TITLE));
}

/// A setting with its name on the left.
fn line<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(178.0, 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(178.0);
            ui.label(name);
        });
        add(ui)
    })
    .inner
}

/// One value out of a few.
fn pick<T: PartialEq + Copy>(ui: &mut Ui, id: &str, value: &mut T, wide: f32, all: &[(T, &str)]) {
    let shown = all.iter().find(|o| o.0 == *value).map_or("Personnalisé", |o| o.1);
    egui::ComboBox::from_id_salt(id).width(wide).selected_text(shown).height(400.0).show_ui(ui, |ui| {
        for (v, name) in all {
            ui.selectable_value(value, *v, *name);
        }
    });
}

fn fleets(ui: &mut Ui, r: &mut Rules, side: Team) {
    title(ui, "Flottes");
    egui::Grid::new("fleets").num_columns(3).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
        ui.label("");
        ui.label(RichText::new(if side == Team::Blue { "Bleus (toi)" } else { "Bleus" }).color(TITLE));
        ui.label(RichText::new(if side == Team::Red { "Rouges (toi)" } else { "Rouges" }).color(FOE));
        ui.end_row();
        ui.spacing_mut().slider_width = 92.0;
        ui.label("Chasseurs");
        for f in &mut r.fleets {
            ui.add(Slider::new(&mut f.fighters, 0..=MOST_FIGHTERS));
        }
        ui.end_row();
        ui.label("Frégates");
        for f in &mut r.fleets {
            ui.add(Slider::new(&mut f.frigates, 0..=MOST_FRIGATES));
        }
        ui.end_row();
        ui.label("Vaisseaux mères");
        for f in &mut r.fleets {
            ui.add(Slider::new(&mut f.motherships, 0..=MOST_MOTHERSHIPS));
        }
        ui.end_row();
        ui.label("Pilotes");
        for (i, f) in r.fleets.iter_mut().enumerate() {
            pick(ui, ["blue", "red"][i], &mut f.skill, 110.0, &[(Skill::Rookie, "Débutants"), (Skill::Regular, "Confirmés"), (Skill::Ace, "As")]);
        }
        ui.end_row();
    });
    line(ui, "Ailiers par joueur", |ui| ui.add(Slider::new(&mut r.squad, 0..=SQUAD as u32)));
}

fn field(ui: &mut Ui, r: &mut Rules) {
    title(ui, "Champ de bataille");
    line(ui, "Taille", |ui| pick(ui, "size", &mut r.size, 150.0, &SIZES));
    line(ui, "Écart entre les flottes", |ui| ui.add(Slider::new(&mut r.gap, 2.0..=12.0).step_by(0.5).custom_formatter(|n, _| format!("{n:.1}").replace('.', ",")).suffix(" km")));
    line(ui, "Épaves déjà là", |ui| ui.add(Slider::new(&mut r.wrecks, 0..=10)));
}

fn ending(ui: &mut Ui, r: &mut Rules) {
    title(ui, "Victoire et renforts");
    line(ui, "Durée", |ui| {
        pick(ui, "minutes", &mut r.minutes, 190.0, &[(0, "Illimitée"), (5, "5 minutes"), (10, "10 minutes"), (15, "15 minutes"), (20, "20 minutes"), (30, "30 minutes"), (45, "45 minutes"), (60, "1 heure")]);
    });
    line(ui, "Score à atteindre", |ui| {
        pick(ui, "goal", &mut r.goal, 190.0, &[(0, "Aucun"), (50, "50 points"), (100, "100 points"), (250, "250 points"), (500, "500 points"), (1000, "1000 points"), (2000, "2000 points"), (5000, "5000 points")]);
    });
    line(ui, "Renforts", |ui| {
        pick(ui, "waves", &mut r.waves, 190.0, &[(ENDLESS, "Illimités"), (0, "Aucun"), (1, "1 flotte de plus"), (2, "2 flottes de plus"), (3, "3 flottes de plus"), (5, "5 flottes de plus")]);
    });
    line(ui, "Délai de retour", |ui| ui.add(Slider::new(&mut r.delay, 2..=60).suffix(" s")));
    let about = if r.waves < ENDLESS { "Un camp qui n'a plus de vaisseau perd aussitôt." } else { "Un chasseur vaut 1 point, une frégate 10, un vaisseau mère 100." };
    ui.label(RichText::new(about).size(14.0).color(SOFT));
}

fn fight(ui: &mut Ui, r: &mut Rules) {
    title(ui, "Combat");
    let share = |ui: &mut Ui, name: &str, v: &mut f32, low: f32| {
        let mut percent = (*v * 100.0).round();
        let changed = line(ui, name, |ui| ui.add(Slider::new(&mut percent, low..=400.0).step_by(5.0).suffix(" %")).changed());
        if changed {
            *v = percent / 100.0;
        }
    };
    share(ui, "Dégâts des tirs", &mut r.damage, 25.0);
    share(ui, "Solidité des boucliers", &mut r.shield, 0.0);
    share(ui, "Solidité des coques", &mut r.hull, 25.0);
    ui.checkbox(&mut r.jumps, "Déplacements par trou noir (G)");
    ui.checkbox(&mut r.friendly_fire, "Tir ami : tes tirs blessent aussi ton camp");
}
