//! Fun and singing effects, added after the voice has been cleaned and shaped.
use crate::dsp::{Biquad, Pitch, RATE, smoothing};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Amounts from 0 to 1, except `key` (0..=12) and `pitch` (semitones).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fx {
    pub tune: f32,
    /// 0: every note. 1..=12: only the notes of C major, C# major...
    pub key: f32,
    pub pitch: f32,
    pub robot: f32,
    pub choir: f32,
    pub radio: f32,
    pub echo: f32,
    pub time: f32,
    pub reverb: f32,
    pub room: f32,
}

impl Default for Fx {
    fn default() -> Self {
        FX_PRESETS[0].1
    }
}

const fn fx([tune, key]: [f32; 2], pitch: f32, [robot, choir, radio]: [f32; 3], [echo, time]: [f32; 2], [reverb, room]: [f32; 2]) -> Fx {
    Fx { tune, key, pitch, robot, choir, radio, echo, time, reverb, room }
}

pub const FX_PRESETS: [(&str, Fx); 15] = [
    ("Aucun", fx([0.0, 0.0], 0.0, [0.0, 0.0, 0.0], [0.0, 0.4], [0.0, 0.5])),
    ("Autotune", fx([1.0, 1.0], 0.0, [0.0, 0.0, 0.0], [0.0, 0.4], [0.2, 0.4])),
    ("Chanteur", fx([0.5, 0.0], 0.0, [0.0, 0.2, 0.0], [0.15, 0.4], [0.35, 0.6])),
    ("Concert", fx([0.0, 0.0], 0.0, [0.0, 0.0, 0.0], [0.2, 0.45], [0.5, 0.8])),
    ("Cathédrale", fx([0.0, 0.0], 0.0, [0.0, 0.0, 0.0], [0.0, 0.4], [0.85, 1.0])),
    ("Salle de bain", fx([0.0, 0.0], 0.0, [0.0, 0.0, 0.0], [0.0, 0.4], [0.5, 0.0])),
    ("Écho", fx([0.0, 0.0], 0.0, [0.0, 0.0, 0.0], [0.7, 0.4], [0.0, 0.5])),
    ("Chorale", fx([0.0, 0.0], 0.0, [0.0, 1.0, 0.0], [0.0, 0.4], [0.4, 0.7])),
    ("Robot", fx([0.0, 0.0], 0.0, [1.0, 0.0, 0.0], [0.0, 0.4], [0.0, 0.5])),
    ("Alien", fx([0.0, 0.0], 4.0, [0.5, 0.7, 0.0], [0.2, 0.0], [0.0, 0.5])),
    ("Monstre", fx([0.0, 0.0], -7.0, [0.0, 0.3, 0.0], [0.0, 0.4], [0.2, 0.3])),
    ("Démon", fx([0.0, 0.0], -5.0, [0.3, 0.9, 0.0], [0.0, 0.4], [0.5, 0.9])),
    ("Hélium", fx([0.0, 0.0], 7.0, [0.0, 0.0, 0.0], [0.0, 0.4], [0.0, 0.5])),
    ("Téléphone", fx([0.0, 0.0], 0.0, [0.0, 0.0, 0.5], [0.0, 0.4], [0.0, 0.5])),
    ("Mégaphone", fx([0.0, 0.0], 0.0, [0.0, 0.0, 1.0], [0.2, 0.15], [0.0, 0.5])),
];

impl Fx {
    pub fn key_name(&self) -> String {
        const NOTES: [&str; 12] = ["Do", "Do#", "Ré", "Ré#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];
        match self.key as usize {
            0 => "toutes les notes".into(),
            k => format!("{} majeur", NOTES[(k - 1) % 12]),
        }
    }
    pub fn echo_ms(&self) -> f32 {
        80.0 + self.time * 620.0
    }
}

/// Finds which note is being sung, a hundred times a second.
struct Note {
    low: Biquad,
    /// 40 ms at 12 kHz: enough for the lowest voices.
    heard: [f32; Self::SIZE],
    fresh: usize,
    skip: usize,
}

impl Note {
    const SIZE: usize = 480;
    const STEP: usize = 120;
    const LAGS: std::ops::RangeInclusive<usize> = 24..=172;

    fn new() -> Self {
        Note { low: Biquad::low_pass(1000.0), heard: [0.0; Self::SIZE], fresh: 0, skip: 0 }
    }
    /// The note in semitones (69 is the A of a tuning fork), when a new one is known.
    fn run(&mut self, x: f32) -> Option<f32> {
        let x = self.low.run(x);
        self.skip = (self.skip + 1) % 4;
        if self.skip != 0 {
            return None;
        }
        self.heard[Self::SIZE - Self::STEP + self.fresh] = x;
        self.fresh += 1;
        if self.fresh < Self::STEP {
            return None;
        }
        let note = self.find();
        self.fresh = 0;
        self.heard.copy_within(Self::STEP.., 0);
        note
    }
    fn find(&self) -> Option<f32> {
        const W: usize = Note::SIZE - 173;
        let x = &self.heard;
        let energy = |from: usize| x[from..from + W].iter().map(|v| v * v).sum::<f32>();
        let start = energy(0);
        if start / (W as f32) < 1e-6 {
            return None;
        }
        let mut alike = [0.0f32; 174];
        for lag in Self::LAGS.start() - 1..=Self::LAGS.end() + 1 {
            let dot: f32 = x[..W].iter().zip(&x[lag..lag + W]).map(|(a, b)| a * b).sum();
            alike[lag] = dot / (start * energy(lag)).sqrt().max(1e-9);
        }
        let best = Self::LAGS.map(|l| alike[l]).fold(0.0, f32::max);
        // A hiss or an S has no note.
        if best < 0.7 {
            return None;
        }
        // The first strong repeat: later ones are the same note counted twice.
        let lag = Self::LAGS.clone().find(|&l| alike[l] > 0.9 * best && alike[l] >= alike[l - 1] && alike[l] >= alike[l + 1])?;
        let (a, b, c) = (alike[lag - 1], alike[lag], alike[lag + 1]);
        let between = 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-6);
        Some(69.0 + 12.0 * (12_000.0 / (lag as f32 + between) / 440.0).log2())
    }
}

fn in_key(note: i32, key: usize) -> bool {
    key == 0 || [0, 2, 4, 5, 7, 9, 11].contains(&(note - (key as i32 - 1)).rem_euclid(12))
}
/// The closest allowed note, holding on to the previous one so that it does not flutter between two.
fn nearest(note: f32, key: usize, previous: i32) -> i32 {
    let middle = note.round() as i32;
    let far = |n: i32| (note - n as f32).abs() - if n == previous { 0.2 } else { 0.0 };
    (middle - 2..=middle + 2).filter(|&n| in_key(n, key)).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(middle)
}

/// A delay line that can be read between two samples.
struct Line {
    buf: Vec<f32>,
    write: usize,
}

impl Line {
    fn new(size: usize) -> Self {
        Line { buf: vec![0.0; size.next_power_of_two()], write: 0 }
    }
    fn push(&mut self, x: f32) {
        self.write = (self.write + 1) & (self.buf.len() - 1);
        self.buf[self.write] = x;
    }
    fn at(&self, delay: f32) -> f32 {
        let (whole, mask) = (delay as usize, self.buf.len() - 1);
        let s = |d: usize| self.buf[(self.write + self.buf.len() - d) & mask];
        let t = delay - whole as f32;
        s(whole) * (1.0 - t) + s(whole + 1) * t
    }
}

/// Freeverb (Jezar at Dreampoint, public domain): eight echoes smeared by four all-pass filters.
struct Reverb {
    combs: [(Vec<f32>, usize, f32); 8],
    spread: [(Vec<f32>, usize); 4],
    /// Rumble in a reverb only makes the voice muddy.
    clean: Biquad,
}

impl Reverb {
    fn new() -> Self {
        let line = |n: usize| vec![0.0; n * 48_000 / 44_100];
        Reverb {
            combs: [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617].map(|n| (line(n), 0, 0.0)),
            spread: [556, 441, 341, 225].map(|n| (line(n), 0)),
            clean: Biquad::high_pass(180.0),
        }
    }
    fn run(&mut self, x: f32, room: f32) -> f32 {
        let (feedback, damp) = (0.7 + 0.27 * room, 0.25);
        let mut out = 0.0;
        let x = self.clean.run(x);
        for (buf, i, low) in &mut self.combs {
            let y = buf[*i];
            out += y;
            // The tiny offset keeps silence away from denormals, which are very slow to compute.
            *low = y * (1.0 - damp) + *low * damp + 1e-18;
            buf[*i] = x + *low * feedback;
            *i = (*i + 1) % buf.len();
        }
        for (buf, i) in &mut self.spread {
            let y = buf[*i];
            buf[*i] = out + y * 0.5;
            out = y - out;
            *i = (*i + 1) % buf.len();
        }
        // Bigger rooms pile up more sound; bring them back to a similar loudness.
        out * 0.09 * (1.0 - feedback).sqrt()
    }
}

pub struct FxChain {
    fx: Fx,
    note: Note,
    target: i32,
    /// Average note of the speaker, to choose the robot's.
    usual: f32,
    /// Semitones to add: where it is going, and where it is.
    wanted: f32,
    shift: f32,
    pitch: Pitch,
    clock: f32,
    metal: Line,
    choir: Line,
    band: [Biquad; 4],
    echo: Line,
    echo_low: f32,
    echo_delay: f32,
    reverb: Reverb,
    /// Robot, choir, radio, echo, reverb. They glide, so that nothing clicks.
    now: [f32; 5],
    used: bool,
}

impl FxChain {
    pub fn new(fx: Fx) -> Self {
        FxChain {
            fx,
            note: Note::new(),
            target: 0,
            usual: 50.0,
            wanted: 0.0,
            shift: 0.0,
            pitch: Pitch::new(),
            clock: 0.0,
            metal: Line::new(1024),
            choir: Line::new(4096),
            band: [Biquad::high_pass(450.0), Biquad::high_pass(450.0), Biquad::low_pass(3000.0), Biquad::low_pass(3000.0)],
            echo: Line::new(48_000),
            echo_low: 0.0,
            echo_delay: fx.echo_ms() * 48.0,
            reverb: Reverb::new(),
            now: [0.0; 5],
            used: false,
        }
    }
    pub fn set(&mut self, fx: Fx) {
        self.fx = fx;
    }
    fn follow(&mut self, note: f32) {
        let fx = self.fx;
        self.target = nearest(note, fx.key as usize, self.target);
        self.usual += (note - self.usual) * 0.02;
        let tuned = (self.target as f32 - note) * (fx.tune * 2.0).min(1.0);
        // A robot never leaves its note: A2 for low voices, A3 for high ones.
        let flat = if self.usual > 52.0 { 57.0 } else { 45.0 } - note;
        self.wanted = (tuned + (flat - tuned) * fx.robot).clamp(-14.0, 14.0);
    }
    pub fn run(&mut self, block: &mut [f32]) {
        let fx = self.fx;
        let amounts = [fx.robot, fx.choir, fx.radio, fx.echo, fx.reverb];
        let sings = fx.tune > 0.0 || fx.robot > 0.0;
        if !sings && fx.pitch == 0.0 && amounts.iter().chain(&self.now).all(|a| *a < 1e-4) {
            // Forget the sound still inside, or it would come back next time.
            if std::mem::take(&mut self.used) {
                *self = FxChain::new(fx);
            }
            return;
        }
        self.used = true;
        let glide = smoothing(20.0);
        // A slow correction sounds natural, an instant one gives the famous robotic sound.
        let turn = smoothing(if fx.robot > 0.0 { 3.0 } else { 2.0 + 110.0 * (1.0 - fx.tune) });
        let mut ratio = 2f32.powf((self.shift + fx.pitch) / 12.0);
        for (i, s) in block.iter_mut().enumerate() {
            let mut x = *s;
            for (now, amount) in self.now.iter_mut().zip(amounts) {
                *now += (amount - *now) * glide;
            }
            let [robot, choir, radio, echo, reverb] = self.now;
            if sings {
                if let Some(note) = self.note.run(x) {
                    self.follow(note);
                }
                self.shift += (self.wanted - self.shift) * turn;
                if i % 16 == 0 {
                    ratio = 2f32.powf((self.shift + fx.pitch) / 12.0);
                }
            } else {
                self.shift = 0.0;
            }
            if sings || fx.pitch != 0.0 {
                x = self.pitch.run(x, ratio);
            }
            self.clock = (self.clock + 1.0 / RATE) % 1000.0;
            let wave = |hz: f32, from: f32| (TAU * (self.clock * hz + from).fract()).sin();
            if robot > 1e-4 {
                // A metal tube tuned to the robot's note.
                let y = x + 0.6 * robot * self.metal.at(RATE / 220.0);
                self.metal.push(y);
                x = y * (1.0 - 0.45 * robot) * (1.0 - 0.35 * robot * (0.5 + 0.5 * wave(55.0, 0.0)));
            }
            if choir > 1e-4 {
                self.choir.push(x);
                let singers: f32 = [(16.0, 0.63, 0.0), (21.0, 0.81, 0.3), (27.0, 0.52, 0.55), (33.0, 0.93, 0.8)]
                    .iter()
                    .map(|&(ms, hz, from)| self.choir.at((ms + 2.6 * wave(hz, from)) * 48.0))
                    .sum();
                x = x * (1.0 - 0.35 * choir) + singers * 0.3 * choir;
            }
            if radio > 1e-4 {
                let narrow = self.band.iter_mut().fold(x, |x, f| f.run(x));
                let drive = 2.0 + 14.0 * radio * radio;
                let gritty = (narrow * drive).tanh() / drive.powf(0.55);
                x += (gritty - x) * (radio * 2.5).min(1.0);
            }
            if echo > 1e-4 {
                self.echo_delay += (fx.echo_ms() * 48.0 - self.echo_delay) * 0.0002;
                let y = self.echo.at(self.echo_delay);
                // Each repeat is a little darker, like on tape.
                self.echo_low += (y - self.echo_low) * 0.35 + 1e-18;
                self.echo.push(x + self.echo_low * (0.2 + 0.4 * echo));
                x += self.echo_low * 0.8 * echo;
            }
            if reverb > 1e-4 {
                x = x * (1.0 - 0.3 * reverb) + self.reverb.run(x, fx.room) * 2.8 * reverb;
            }
            *s = x;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{Chain, Limiter, PRESETS, db};

    /// A voice-like tone: a note and its harmonics.
    fn hum(freq: f32, amp: f32, seconds: f32) -> Vec<f32> {
        let part = |i: usize, h: f32| (TAU * (freq as f64 * h as f64 * i as f64 / 48_000.0).fract() as f32).sin() / h;
        (0..(seconds * RATE) as usize).map(|i| amp * [1.0, 2.0, 3.0, 4.0].map(|h| part(i, h)).iter().sum::<f32>()).collect()
    }
    fn through(fx: Fx, mut x: Vec<f32>) -> Vec<f32> {
        let mut chain = FxChain::new(fx);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        x
    }
    /// The note, heard by the same detector on the steady second half.
    fn note_of(x: &[f32]) -> f32 {
        let mut note = Note::new();
        let mut heard: Vec<f32> = x[x.len() / 2..].iter().filter_map(|x| note.run(*x)).collect();
        heard.sort_by(f32::total_cmp);
        heard[heard.len() / 2]
    }
    fn power(x: &[f32]) -> f32 {
        db((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt())
    }
    const NONE: Fx = FX_PRESETS[0].1;

    #[test]
    fn no_effect_changes_nothing() {
        let x = hum(130.0, 0.2, 0.5);
        assert_eq!(through(NONE, x.clone()), x);
    }
    #[test]
    fn detector_hears_the_right_note() {
        for freq in [82.0, 110.0, 146.8, 220.0, 330.0, 440.0] {
            let expected = 69.0 + 12.0 * (freq / 440.0f32).log2();
            assert!((note_of(&hum(freq, 0.1, 1.0)) - expected).abs() < 0.1, "{freq} Hz");
        }
        let mut seed = 1u32;
        let mut note = Note::new();
        let noise = (0..48_000).filter_map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); note.run((seed >> 16) as f32 / 65536.0 - 0.5) });
        assert!(noise.count() < 15, "noise is not a note");
    }
    #[test]
    fn autotune_lands_on_the_note() {
        for freq in [113.0f32, 151.0, 226.0, 320.0] {
            let sung = 69.0 + 12.0 * (freq / 440.0).log2();
            let got = note_of(&through(Fx { tune: 1.0, ..NONE }, hum(freq, 0.1, 2.0)));
            assert!((sung - sung.round()).abs() > 0.2 && (got - sung.round()).abs() < 0.12, "{freq} Hz: {sung} became {got}");
        }
        // B flat (58) is not in C major: it must move to A or B.
        let got = note_of(&through(Fx { tune: 1.0, key: 1.0, ..NONE }, hum(233.0, 0.1, 2.0)));
        assert!((got - 57.0).abs() < 0.12 || (got - 59.0).abs() < 0.12, "{got}");
    }
    #[test]
    fn robot_speaks_on_one_note() {
        let of = |f| note_of(&through(Fx { robot: 1.0, ..NONE }, hum(f, 0.1, 2.0)));
        let (a, b) = (of(105.0), of(125.0));
        assert!((a - b).abs() < 0.3, "{a} {b}");
    }
    #[test]
    fn echo_repeats_on_time_and_reverb_lasts_with_the_room() {
        let mut click = vec![0.0; 144_000];
        click[..48].fill(0.5);
        let fx = Fx { echo: 0.7, time: 0.5, ..NONE };
        let y = through(fx, click.clone());
        let at = (fx.echo_ms() * 48.0) as usize;
        assert!(power(&y[at..at + 480]) > power(&y[at - 960..at - 480]) + 30.0);

        let tail = |room| power(&through(Fx { reverb: 0.8, room, ..NONE }, click.clone())[38_400..48_000]);
        assert!(tail(1.0) > tail(0.0) + 20.0, "{} {}", tail(1.0), tail(0.0));
    }
    #[test]
    fn every_effect_stays_stable_and_dies_away() {
        let full = Fx { tune: 1.0, key: 1.0, pitch: -12.0, robot: 1.0, choir: 1.0, radio: 1.0, echo: 1.0, time: 1.0, reverb: 1.0, room: 1.0 };
        for (name, fx) in FX_PRESETS.into_iter().chain([("full", full)]) {
            let mut x = hum(140.0, 0.4, 2.0);
            x.extend(vec![0.0; 48_000 * 8]);
            let y = through(fx, x);
            assert!(y.iter().all(|v| v.is_finite() && v.abs() < 8.0), "{name} explodes");
            assert!(power(&y[y.len() - 4800..]) < -45.0, "{name} never stops: {}", power(&y[y.len() - 4800..]));
        }
    }
    #[test]
    fn switching_effects_does_not_click() {
        let mut chain = FxChain::new(NONE);
        let mut x = hum(150.0, 0.1, 3.0);
        for (i, b) in x.chunks_mut(480).enumerate() {
            chain.set(FX_PRESETS[if i / 50 % 2 == 0 { 0 } else { 3 }].1);
            chain.run(b);
        }
        let jump = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.06, "{jump}");
    }

    #[test]
    fn pitch_moves_the_note_and_keeps_the_level() {
        for pitch in [-7.0, 4.0, 7.0] {
            let x = hum(150.0, 0.1, 2.0);
            let y = through(Fx { pitch, ..NONE }, x.clone());
            assert!((note_of(&y) - note_of(&x) - pitch).abs() < 0.15 && (power(&y) - power(&x)).abs() < 1.0, "{pitch}");
        }
    }

    /// Prints cost and loudness, and writes the result next to the recording.
    #[test]
    #[ignore = "needs VELOURS_WAV, a mono 48 kHz f32 file"]
    fn recording_through_every_effect() {
        let path = std::env::var("VELOURS_WAV").unwrap();
        let mut x: Vec<f32> = std::fs::read(&path).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let mut chain = Chain::new(PRESETS[0].1);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        for (name, fx) in FX_PRESETS {
            let (mut y, mut chain, mut limiter) = (x.clone(), FxChain::new(fx), Limiter::new());
            let start = std::time::Instant::now();
            y.chunks_mut(480).for_each(|b| chain.run(b));
            let cost = start.elapsed().as_secs_f32() / (x.len() as f32 / RATE) * 100.0;
            let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
            let mut frames: Vec<_> = y.iter().map(|v| [*v; 2]).collect();
            frames.chunks_mut(480).for_each(|b| limiter.run(b));
            println!("FX {name:14} {cost:.2}% of a core, {:+.1} dB against no effect, peak {peak:.2}", power(&y) - power(&x));
            std::fs::write(format!("{path}.fx-{name}"), frames.iter().flat_map(|v| v[0].to_le_bytes()).collect::<Vec<_>>()).unwrap();
        }
    }
}
