#[derive(Default)]
pub struct Samples(Vec<f32>);

impl Samples {
    pub fn add(&mut self, v: f32) {
        self.0.push(v);
    }
    /// Value below which a given share (0..1) of the samples falls.
    pub fn at(&mut self, share: f32) -> f32 {
        if self.0.is_empty() {
            return f32::NAN;
        }
        self.0.sort_unstable_by(f32::total_cmp);
        self.0[((self.0.len() - 1) as f32 * share) as usize]
    }
    fn merge(&mut self, o: Samples) {
        self.0.extend(o.0);
    }
}

#[derive(Default)]
struct Band {
    metres: Samples,
    pixels: Samples,
    age_ms: Samples,
}

const BANDS: [(f32, &str); 4] =
    [(500.0, "under 500 m"), (1500.0, "500-1500 m"), (3000.0, "1.5-3 km"), (f32::MAX, "over 3 km")];

/// How far players' views are from the real battle.
#[derive(Default)]
pub struct ViewStats {
    bands: [Band; 4],
    /// Comparisons where the player had the wrong idea of who is alive.
    wrong_status: u64,
    unknown: u64,
    compared: u64,
    pub packets: u64,
    pub refused: u64,
}

impl ViewStats {
    pub fn unknown(&mut self) {
        self.unknown += 1;
    }
    pub fn wrong_status(&mut self) {
        self.wrong_status += 1;
        self.compared += 1;
    }
    pub fn compare(&mut self, distance: f32, error: f32, age_ms: f32) {
        self.compared += 1;
        let band = BANDS.iter().position(|b| distance < b.0).unwrap_or(3);
        let b = &mut self.bands[band];
        b.metres.add(error);
        // Width of the error on a 1920-pixel screen with a 90° field of view.
        b.pixels.add(error / distance.max(20.0) * 960.0);
        b.age_ms.add(age_ms);
    }
    pub fn merge(&mut self, o: ViewStats) {
        for (a, b) in self.bands.iter_mut().zip(o.bands) {
            a.metres.merge(b.metres);
            a.pixels.merge(b.pixels);
            a.age_ms.merge(b.age_ms);
        }
        self.wrong_status += o.wrong_status;
        self.unknown += o.unknown;
        self.compared += o.compared;
        self.packets += o.packets;
        self.refused += o.refused;
    }
    pub fn print(&mut self) {
        println!("PLAYERS' VIEW, compared with the host at the same tick");
        println!("  {:<12} {:>9} {:>17} {:>17} {:>17}", "distance", "samples", "error m 50/95%", "pixels 50/95%", "age ms 50/95%");
        for (b, (_, name)) in self.bands.iter_mut().zip(BANDS) {
            println!(
                "  {name:<12} {:>9} {:>8.2} /{:>7.2} {:>8.2} /{:>7.2} {:>8.0} /{:>7.0}",
                b.metres.0.len(), b.metres.at(0.5), b.metres.at(0.95), b.pixels.at(0.5), b.pixels.at(0.95),
                b.age_ms.at(0.5), b.age_ms.at(0.95)
            );
        }
        let share = |n: u64| n as f64 * 100.0 / self.compared.max(1) as f64;
        println!("  wrong about who is alive: {:.2}% of the time, unknown ships: {:.2}%", share(self.wrong_status), share(self.unknown));
        println!("  packets received: {}, impossible to decode: {}", self.packets, self.refused);
    }
}
