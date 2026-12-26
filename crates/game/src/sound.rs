//! Sounds, made from code at start-up.

use std::sync::Arc;

use battle_core::math::{Quat, Rng, Vec3, vec3};
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings};
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Frame, Panning, PlaybackRate, Tween};

use crate::battle::Noise;

const RATE: u32 = 44_100;

pub struct Sounds {
    manager: AudioManager<DefaultBackend>,
    laser: StaticSoundData,
    volley: StaticSoundData,
    flak: StaticSoundData,
    blast: StaticSoundData,
    hit: StaticSoundData,
    tick: StaticSoundData,
    kill: StaticSoundData,
    launch: StaticSoundData,
    order: StaticSoundData,
    fold: StaticSoundData,
    emerge: StaticSoundData,
    rush: StaticSoundData,
    beyond: StaticSoundData,
    engine: Option<StaticSoundHandle>,
    engine_data: StaticSoundData,
    rng: Rng,
}

fn make(seconds: f32, mut wave: impl FnMut(f32) -> f32) -> StaticSoundData {
    let n = (seconds * RATE as f32) as usize;
    let frames: Arc<[Frame]> = (0..n)
        .map(|i| {
            // The last hundredth of a second fades out, to avoid a click.
            let fade = ((n - i) as f32 / (RATE as f32 * 0.01)).min(1.0);
            Frame::from_mono(wave(i as f32 / RATE as f32).clamp(-1.0, 1.0) * fade)
        })
        .collect();
    StaticSoundData { sample_rate: RATE, frames, settings: StaticSoundSettings::new(), slice: None }
}

/// Noise with its high frequencies cut, the more so as `smooth` nears 1.
fn rumble(rng: &mut Rng, state: &mut f32, smooth: f32) -> f32 {
    *state += (rng.range(-1.0, 1.0) - *state) * (1.0 - smooth);
    *state
}

impl Sounds {
    /// None if the computer has no sound output.
    pub fn new() -> Option<Sounds> {
        use std::f32::consts::TAU;
        let manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()).ok()?;
        let mut rng = Rng::new(5);
        let mut phase = 0.0;
        let laser = make(0.16, |t| {
            phase += (1500.0 * (-t * 14.0).exp() + 180.0) / RATE as f32;
            (phase * TAU).sin().signum() * 0.25 * (-t * 22.0).exp() + (phase * TAU).sin() * 0.4 * (-t * 16.0).exp()
        });
        let (mut p5, mut s5, mut r5) = (0.0, 0.0, Rng::new(14));
        let volley = make(1.4, |t| {
            p5 += (150.0 * (-t * 11.0).exp() + 34.0) / RATE as f32;
            ((p5 * TAU).sin() * 1.3 * (-t * 3.2).exp() + rumble(&mut r5, &mut s5, 0.95) * 6.0 * (-t * 5.0).exp()).tanh() * 0.9
        });
        let (mut p6, mut s6, mut r6) = (0.0, 0.0, Rng::new(16));
        let flak = make(0.2, |t| {
            p6 += (260.0 * (-t * 30.0).exp() + 80.0) / RATE as f32;
            ((p6 * TAU).sin() * 0.9 * (-t * 22.0).exp() + rumble(&mut r6, &mut s6, 0.7) * 1.3 * (-t * 32.0).exp()).tanh()
        });
        let mut s = 0.0;
        let blast = make(1.8, |t| {
            let smooth = 0.86 + 0.12 * (t / 0.8).min(1.0);
            (rumble(&mut rng, &mut s, smooth) * 5.0 * (-t * 2.6).exp()).tanh() * 0.9
        });
        let (mut s3, mut r3) = (0.0, Rng::new(8));
        let hit = make(0.25, |t| {
            (rumble(&mut r3, &mut s3, 0.7) * 2.0 + (t * 130.0 * TAU).sin()).tanh() * (-t * 18.0).exp()
        });
        let tick = make(0.05, |t| (t * 2100.0 * TAU).sin() * 0.35 * (-t * 70.0).exp());
        let kill = make(0.45, |t| {
            let f = if t < 0.1 { 660.0 } else { 990.0 };
            (t * f * TAU).sin() * 0.35 * (-(t % 0.1 + if t < 0.1 { 0.0 } else { t - 0.1 }) * 7.0).exp()
        });
        let (mut s4, mut r4) = (0.0, Rng::new(12));
        let launch = make(0.9, |t| {
            let push = (t * 14.0).min(1.0) * (-t * 3.6).exp();
            ((rumble(&mut r4, &mut s4, 0.93) * 7.0 + (t * 48.0 * TAU).sin() * 0.7) * push).tanh() * 0.9
        });
        // Two short beeps, like a radio.
        let order = make(0.14, |t| {
            let f = if t < 0.06 { 880.0 } else { 1175.0 };
            (t * f * TAU).sin().clamp(-0.6, 0.6) * 0.4 * if (0.05..0.06).contains(&t) { 0.0 } else { 1.0 }
        });
        // Space folds: a very low note that climbs until the ship comes out.
        let (mut p7, mut s7, mut r7) = (0.0, 0.0, Rng::new(18));
        let fold = make(4.0, |t| {
            let k = t / 4.0;
            p7 += (28.0 + 62.0 * k * k) / RATE as f32;
            let beat = 0.75 + 0.25 * (t * (3.0 + 9.0 * k) * TAU).sin();
            (((p7 * TAU).sin() + (p7 * 1.5 * TAU).sin() * 0.5 * k) * beat * k * 0.8 + rumble(&mut r7, &mut s7, 0.96) * 3.0 * k * k).tanh() * 0.8
        });
        let (mut p8, mut s8, mut r8) = (0.0, 0.0, Rng::new(20));
        let emerge = make(2.4, |t| {
            p8 += (95.0 * (-t * 5.0).exp() + 26.0) / RATE as f32;
            ((p8 * TAU).sin() * 1.6 * (-t * 1.7).exp() + rumble(&mut r8, &mut s8, 0.93) * 6.0 * (-t * 3.5).exp()).tanh() * 0.95
        });
        // The other place: a chord that rises without end, and wind.
        let (mut chord, mut s10, mut r10) = ([0.0f32; 4], 0.0, Rng::new(24));
        let beyond = make(3.4, |t| {
            let up = (t * 0.55).exp();
            let sum: f32 = chord.iter_mut().enumerate().map(|(i, p)| {
                *p += [55.0, 82.5, 110.0, 165.0][i] * up / RATE as f32;
                (*p * TAU).sin() * 0.22
            }).sum();
            let edge = (t * 2.5).min(1.0) * ((3.4 - t) * 3.0).min(1.0);
            ((sum * (0.8 + 0.2 * (t * 11.0 * TAU).sin()) + rumble(&mut r10, &mut s10, 0.88) * (0.8 + 0.7 * t)) * edge).tanh() * 0.7
        });
        // Gathers, until the ship goes.
        let (mut p9, mut s9, mut r9) = (0.0, 0.0, Rng::new(22));
        let rush = make(2.0, |t| {
            // Slower than it is played, so that the note climbs all along.
            let gather = (t / 1.8).min(1.0);
            p9 += (60.0 + 420.0 * gather * gather * gather) / RATE as f32;
            let whine = (p9 * TAU).sin() * 0.28 * gather * if t < 1.8 { 1.0 } else { (-(t - 1.8) * 9.0).exp() };
            (whine + rumble(&mut r9, &mut s9, 0.9) * (2.4 * gather * gather)).tanh() * 0.85
        });
        // One second that loops: every frequency in it is a whole number of hertz.
        let engine_data = make(1.0, |t| {
            let hum = |f: f32| (t * f * TAU).sin();
            (hum(52.0) * 0.5 + hum(104.0) * 0.3 + hum(157.0) * 0.15 + hum(211.0) * 0.1) * (0.85 + 0.15 * hum(7.0))
        });
        Some(Sounds { manager, laser, volley, flak, blast, hit, tick, kill, launch, order, fold, emerge, rush, beyond, engine: None, engine_data, rng: Rng::new(10) })
    }

    fn play(&mut self, sound: StaticSoundData, gain: f32, pan: f32, pitch: f32) {
        if gain > 0.004 {
            // Fails only when too many sounds play at once: one less is fine.
            let _ = self.manager.play(sound.volume(decibels(gain)).panning(Panning(pan)).playback_rate(PlaybackRate(pitch as f64)));
        }
    }

    pub fn update(&mut self, noises: &[Noise], ear: Vec3, facing: Quat, throttle: Option<f32>, volume: f32) {
        for n in noises {
            let around = |p: Vec3, reach: f32| {
                let to = p - ear;
                let dist = to.length();
                let side = facing.conjugate().rotate(to).dot(vec3(1.0, 0.0, 0.0)) / dist.max(1.0);
                (volume / (1.0 + (dist / reach).powi(2)), side * 0.8)
            };
            let pitch = self.rng.range(0.92, 1.08);
            let (sound, (gain, pan)) = match *n {
                Noise::MyShot => (self.laser.clone(), (volume * 0.35, 0.0)),
                Noise::Shot(p) => (self.laser.clone(), { let (g, s) = around(p, 120.0); (g * 0.3, s) }),
                Noise::Flak(p) => (self.flak.clone(), { let (g, s) = around(p, 260.0); (g * 0.4, s) }),
                Noise::Volley(_, true) => (self.volley.clone(), (volume * 0.9, 0.0)),
                Noise::Volley(p, false) => (self.volley.clone(), { let (g, s) = around(p, 700.0); (g * 0.6, s) }),
                Noise::Blast(p, size) => (self.blast.clone(), around(p, 120.0 + size * 5.0)),
                Noise::IHit => (self.tick.clone(), (volume * 0.7, 0.0)),
                Noise::ImHit => (self.hit.clone(), (volume * 0.8, 0.0)),
                Noise::Launch(charge) => (self.launch.clone(), (volume * 0.8 * charge, 0.0)),
                Noise::Fold(p) => (self.fold.clone(), { let (g, s) = around(p, 900.0); (g * 0.8, s) }),
                Noise::Emerge(p) => (self.emerge.clone(), around(p, 1100.0)),
                Noise::Rush => (self.rush.clone(), (volume * 0.8, 0.0)),
                Noise::Beyond => (self.beyond.clone(), (volume * 0.9, 0.0)),
                Noise::Back => (self.emerge.clone(), (volume * 0.5, 0.0)),
                Noise::Order => (self.order.clone(), (volume * 0.5, 0.0)),
                Noise::Kill => (self.kill.clone(), (volume * 0.8, 0.0)),
            };
            self.play(sound, gain, pan, pitch);
        }
        match (throttle, &mut self.engine) {
            (Some(t), Some(e)) => {
                let t = t.min(2.5);
                e.set_volume(decibels(volume * (0.05 + 0.1 * t)), Tween::default());
                e.set_playback_rate(PlaybackRate(0.7 + 0.7 * t as f64), Tween::default());
            }
            (Some(_), None) => self.engine = self.manager.play(self.engine_data.loop_region(..).volume(decibels(0.0))).ok(),
            (None, Some(e)) => {
                e.stop(Tween::default());
                self.engine = None;
            }
            (None, None) => {}
        }
    }
}

fn decibels(gain: f32) -> Decibels {
    Decibels(if gain < 0.001 { -60.0 } else { 20.0 * gain.log10() })
}
