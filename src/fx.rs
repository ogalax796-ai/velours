//! Fun and singing effects, added after the voice has been cleaned and shaped: who is speaking
//! (`Fx`, which really transforms the voice), then where (`Place`, echoes and telephones).
use crate::dsp::{Biquad, RATE, smoothing};
use crate::morph::Morph;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Amounts from 0 to 1, except `key` (0..=12), `pitch` and `size` (semitones).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fx {
    pub pitch: f32,
    /// Below zero, a bigger throat and mouth. Above, smaller ones.
    pub size: f32,
    /// A growl in the vocal cords.
    pub rough: f32,
    /// The same voice an octave lower.
    pub under: f32,
    pub breath: f32,
    pub wobble: f32,
    pub robot: f32,
    pub choir: f32,
    pub tune: f32,
    /// 0: every note. 1..=12: only the notes of C major, C# major...
    pub key: f32,
}

/// Amounts from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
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
impl Default for Place {
    fn default() -> Self {
        PLACES[0].1
    }
}

const fn fx([pitch, size]: [f32; 2], [rough, under, breath]: [f32; 3], [wobble, robot, choir]: [f32; 3], [tune, key]: [f32; 2]) -> Fx {
    Fx { pitch, size, rough, under, breath, wobble, robot, choir, tune, key }
}

pub const FX_PRESETS: [(&str, Fx); 15] = [
    ("Aucun", fx([0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0])),
    ("Autotune", fx([0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0])),
    ("Démon", fx([-6.0, -4.0], [0.75, 0.75, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0])),
    ("Alien", fx([2.0, 5.0], [0.0, 0.55, 0.0], [0.65, 0.35, 0.0], [0.0, 0.0])),
    ("Robot", fx([0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0])),
    ("Femme", fx([9.0, 3.0], [0.0, 0.0, 0.08], [0.0, 0.0, 0.0], [0.0, 0.0])),
    ("Homme grave", fx([-4.0, -2.5], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0])),
    ("Enfant", fx([12.0, 4.5], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0])),
    ("Vieillard", fx([1.0, -1.0], [0.4, 0.0, 0.25], [0.45, 0.0, 0.0], [0.0, 0.0])),
    ("Géant", fx([-6.0, -5.0], [0.2, 0.35, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0])),
    ("Monstre", fx([-9.0, -3.0], [1.0, 0.4, 0.15], [0.0, 0.0, 0.0], [0.0, 0.0])),
    ("Lutin", fx([11.0, 6.5], [0.0, 0.0, 0.0], [0.15, 0.0, 0.0], [0.0, 0.0])),
    ("Fantôme", fx([0.0, -1.5], [0.0, 0.0, 1.0], [0.35, 0.0, 0.0], [0.0, 0.0])),
    ("Voix cassée", fx([-1.0, 0.0], [0.7, 0.0, 0.35], [0.0, 0.0, 0.0], [0.0, 0.0])),
    ("Anonyme", fx([-3.5, -4.0], [0.0, 0.0, 0.0], [0.0, 0.45, 0.0], [0.0, 0.0])),
];

const fn place(radio: f32, [echo, time]: [f32; 2], [reverb, room]: [f32; 2]) -> Place {
    Place { radio, echo, time, reverb, room }
}

pub const PLACES: [(&str, Place); 10] = [
    ("Nulle part", place(0.0, [0.0, 0.4], [0.0, 0.5])),
    ("Salle de bain", place(0.0, [0.0, 0.4], [0.5, 0.0])),
    ("Concert", place(0.0, [0.2, 0.45], [0.5, 0.8])),
    ("Cathédrale", place(0.0, [0.0, 0.4], [0.85, 1.0])),
    ("Grotte", place(0.0, [0.45, 0.2], [0.6, 0.9])),
    ("Montagne", place(0.0, [0.7, 0.75], [0.1, 0.8])),
    ("Stade", place(0.35, [0.5, 0.5], [0.4, 1.0])),
    ("Téléphone", place(0.5, [0.0, 0.4], [0.0, 0.5])),
    ("Talkie-walkie", place(0.8, [0.0, 0.4], [0.0, 0.5])),
    ("Mégaphone", place(1.0, [0.2, 0.05], [0.0, 0.5])),
];

impl Fx {
    /// Pitch and size for this speaker, from the note they usually speak on. A voice that is
    /// already low needs less to become a demon, and a high one less to become a child: past that,
    /// the words are lost.
    pub fn fitted(&self, usual: f32) -> [f32; 2] {
        let high = ((usual - 45.0) / 10.0).clamp(0.0, 1.0);
        [self.pitch, self.size].map(|v| v * if v < 0.0 { 0.62 + 0.38 * high } else { 1.0 - 0.45 * high })
    }
    pub fn key_name(&self) -> String {
        const NOTES: [&str; 12] = ["Do", "Do#", "Ré", "Ré#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];
        match self.key as usize {
            0 => "toutes les notes".into(),
            k => format!("{} majeur", NOTES[(k - 1) % 12]),
        }
    }
}

impl Place {
    pub fn echo_ms(&self) -> f32 {
        80.0 + self.time * 620.0
    }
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
    place: Place,
    morph: Morph,
    clock: f32,
    metal: Line,
    choir: Line,
    band: [Biquad; 4],
    echo: Line,
    echo_low: f32,
    echo_delay: f32,
    reverb: Reverb,
    /// Transformed voice, robot, choir, radio, echo, reverb. They glide, so that nothing clicks.
    now: [f32; 6],
    used: bool,
    leaving: bool,
}

impl FxChain {
    pub fn new(fx: Fx, place: Place) -> Self {
        FxChain {
            fx,
            place,
            morph: Morph::new(),
            clock: 0.0,
            metal: Line::new(1024),
            choir: Line::new(4096),
            band: [Biquad::high_pass(450.0), Biquad::high_pass(450.0), Biquad::low_pass(3000.0), Biquad::low_pass(3000.0)],
            echo: Line::new(48_000),
            echo_low: 0.0,
            echo_delay: place.echo_ms() * 48.0,
            reverb: Reverb::new(),
            now: [0.0; 6],
            used: false,
            leaving: false,
        }
    }
    pub fn set(&mut self, fx: Fx, place: Place) {
        // Leaving a character: it speaks until it has faded out.
        if fx != FX_PRESETS[0].1 || self.now[0] < 1e-4 {
            self.fx = fx;
        }
        self.place = place;
        self.leaving = fx == FX_PRESETS[0].1;
    }
    pub fn run(&mut self, block: &mut [f32]) {
        let (fx, place) = (self.fx, self.place);
        let on = !self.leaving && fx != FX_PRESETS[0].1;
        let amounts = [on as u8 as f32, fx.robot, fx.choir, place.radio, place.echo, place.reverb];
        if !on && amounts[3..].iter().chain(&self.now).all(|a| *a < 1e-4) {
            // Forget the sound still inside, or it would come back next time.
            if std::mem::take(&mut self.used) {
                *self = FxChain::new(FX_PRESETS[0].1, place);
            }
            return;
        }
        self.used = true;
        let glide = smoothing(20.0);
        for s in block.iter_mut() {
            let mut x = *s;
            for (now, amount) in self.now.iter_mut().zip(amounts) {
                *now += (amount - *now) * glide;
            }
            let [morph, robot, choir, radio, echo, reverb] = self.now;
            self.clock = (self.clock + 1.0 / RATE) % 1000.0;
            let wave = |hz: f32, from: f32| (TAU * (self.clock * hz + from).fract()).sin();
            if morph > 1e-4 {
                let mut y = self.morph.run(x, &fx);
                if robot > 1e-4 {
                    // A metal tube tuned to the robot's note.
                    let ring = y + 0.5 * robot * self.metal.at(RATE / 220.0);
                    self.metal.push(ring);
                    y = ring * (1.0 - 0.4 * robot);
                }
                if choir > 1e-4 {
                    self.choir.push(y);
                    let singers: f32 = [(16.0, 0.63, 0.0), (21.0, 0.81, 0.3), (27.0, 0.52, 0.55), (33.0, 0.93, 0.8)]
                        .iter()
                        .map(|&(ms, hz, from)| self.choir.at((ms + 2.6 * wave(hz, from)) * 48.0))
                        .sum();
                    y = y * (1.0 - 0.35 * choir) + singers * 0.3 * choir;
                }
                x += (y - x) * morph;
            }
            if radio > 1e-4 {
                let narrow = self.band.iter_mut().fold(x, |x, f| f.run(x));
                let drive = 2.0 + 14.0 * radio * radio;
                let gritty = (narrow * drive).tanh() / drive.powf(0.55);
                x += (gritty - x) * (radio * 2.5).min(1.0);
            }
            if echo > 1e-4 {
                self.echo_delay += (place.echo_ms() * 48.0 - self.echo_delay) * 0.0002;
                let y = self.echo.at(self.echo_delay);
                // Each repeat is a little darker, like on tape.
                self.echo_low += (y - self.echo_low) * 0.35 + 1e-18;
                self.echo.push(x + self.echo_low * (0.2 + 0.4 * echo));
                x += self.echo_low * 0.8 * echo;
            }
            if reverb > 1e-4 {
                x = x * (1.0 - 0.3 * reverb) + self.reverb.run(x, place.room) * 2.8 * reverb;
            }
            *s = x;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{Chain, Limiter, PRESETS, db};
    use crate::morph::Note;

    /// A held vowel: vocal cords at `freq`, in a mouth that rings at `mouth`.
    fn vowel(freq: f32, mouth: f32, seconds: f32) -> Vec<f32> {
        let of = |h: usize| {
            let f = freq * h as f32;
            (f, 0.1 * (0.25 / h as f32 + (-((f / mouth).log2() * 3.0).powi(2)).exp() * 0.5))
        };
        let parts: Vec<_> = (1..=(8000.0 / freq) as usize).map(of).collect();
        let at = |i: usize| parts.iter().map(|&(f, a)| a * ((f as f64 * i as f64 / 48_000.0).fract() as f32 * TAU).sin()).sum();
        (0..(seconds * RATE) as usize).map(at).collect()
    }
    fn through(fx: Fx, place: Place, mut x: Vec<f32>) -> Vec<f32> {
        let mut chain = FxChain::new(fx, place);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        x
    }
    fn half(x: &[f32]) -> &[f32] {
        &x[x.len() / 2..]
    }
    /// The note, heard by the detector on the steady second half.
    fn note_of(x: &[f32]) -> f32 {
        let mut note = Note::new();
        let mut heard: Vec<f32> = half(x).iter().filter_map(|x| note.run(*x).flatten()).collect();
        heard.sort_by(f32::total_cmp);
        heard[heard.len() / 2]
    }
    fn power(x: &[f32]) -> f32 {
        db((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt())
    }
    /// How strong one frequency is.
    fn tone(x: &[f32], hz: f32) -> f32 {
        let n = x.len() as f32;
        let (re, im) = x.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, v)| {
            let (s, c) = ((hz as f64 * i as f64 / 48_000.0).fract() as f32 * TAU).sin_cos();
            let w = 0.5 - 0.5 * (TAU * i as f32 / n).cos();
            (re + v * c * w, im + v * s * w)
        });
        re.hypot(im) / n
    }
    /// Where the mouth rings, whatever the note.
    fn mouth_of(x: &[f32]) -> f32 {
        let x = &half(x)[..4800];
        let (mut sum, mut weight) = (0.0, 0.0);
        for k in 0..500 {
            // Close enough together not to miss a harmonic.
            let hz = 500.0 + 11.0 * k as f32;
            let w = tone(x, hz).powi(2);
            (sum, weight) = (sum + w * hz.log2(), weight + w);
        }
        2f32.powf(sum / weight)
    }
    const NONE: Fx = FX_PRESETS[0].1;
    const HERE: Place = PLACES[0].1;

    #[test]
    fn no_effect_changes_nothing() {
        let x = vowel(130.0, 1200.0, 0.5);
        assert_eq!(through(NONE, HERE, x.clone()), x);
    }
    #[test]
    fn detector_hears_the_right_note() {
        for freq in [82.0, 110.0, 146.8, 220.0, 330.0, 440.0] {
            let expected = 69.0 + 12.0 * (freq / 440.0f32).log2();
            assert!((note_of(&vowel(freq, 900.0, 1.0)) - expected).abs() < 0.1, "{freq} Hz");
        }
        let mut seed = 1u32;
        let mut note = Note::new();
        let noise = (0..48_000).filter_map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); note.run((seed >> 16) as f32 / 65536.0 - 0.5).flatten() });
        assert!(noise.count() < 15, "noise is not a note");
    }
    /// The heart of the matter: the note and the throat change separately.
    #[test]
    fn note_and_throat_move_independently() {
        for (freq, mouth) in [(105.0, 1500.0), (190.0, 1800.0)] {
            let x = vowel(freq, mouth, 3.0);
            let (note, ring) = (note_of(&x), mouth_of(&x));
            assert!(FX_PRESETS[2].1.fitted(60.0) == [-6.0, -4.0], "a high voice gets the whole demon");
            for (pitch, size) in [(0.0, 0.0), (-7.0, 0.0), (7.0, 0.0), (0.0, -5.0), (0.0, 6.0), (8.0, 3.0), (-6.0, -5.0)] {
                let fx = Fx { pitch, size, ..NONE };
                let [pitch, size] = fx.fitted(note);
                let y = through(fx, HERE, x.clone());
                let (got, moved) = (note_of(&y) - note, 12.0 * (mouth_of(&y) / ring).log2());
                println!("{freq} Hz, asked {pitch:+.2} and {size:+.2}: note {got:+.2}, throat {moved:+.2}, level {:+.1} dB", power(half(&y)) - power(half(&x)));
                assert!((got - pitch).abs() < 0.15, "note");
                assert!((moved - size).abs() < 1.3, "throat");
                assert!((power(half(&y)) - power(half(&x))).abs() < 1.0, "level");
            }
        }
    }
    #[test]
    fn autotune_holds_the_note_flat_and_jumps_to_the_next() {
        // A voice that slides up five semitones, with vibrato.
        let slide = |t: f32| 50.3 + 5.0 * t / 3.0 + 0.4 * (TAU * 5.5 * t).sin();
        let mut phase = 0.0f64;
        let mut x: Vec<f32> = (0..144_000).map(|i| {
            phase += 440.0 * 2f64.powf((slide(i as f32 / RATE) as f64 - 69.0) / 12.0) / 48_000.0;
            (1..12).map(|h| ((phase * h as f64).fract() as f32 * TAU).sin() / h as f32).sum::<f32>() * 0.1
        }).collect();
        let mut chain = FxChain::new(Fx { tune: 1.0, key: 1.0, ..NONE }, HERE);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        let mut ear = Note::new();
        let notes: Vec<f32> = x[9600..].iter().filter_map(|v| ear.run(*v).flatten()).collect();
        let right = notes.iter().filter(|n| (*n - n.round()).abs() < 0.15 && [0, 2, 4, 5, 7, 9, 11].contains(&(n.round() as i32 % 12))).count();
        println!("on a note of C major {right} times out of {}", notes.len());
        assert!(notes.len() > 200 && right as f32 > notes.len() as f32 * 0.85);
        // Untouched, the same voice is on a note only by chance.
        for freq in [113.0f32, 151.0, 226.0, 320.0] {
            let sung = 69.0 + 12.0 * (freq / 440.0).log2();
            let got = note_of(&through(Fx { tune: 1.0, ..NONE }, HERE, vowel(freq, 900.0, 1.5)));
            assert!((got - sung.round()).abs() < 0.1, "{freq} Hz: {sung} became {got}");
        }
    }
    #[test]
    fn robot_speaks_on_one_note() {
        let of = |f| note_of(&through(Fx { robot: 1.0, ..NONE }, HERE, vowel(f, 900.0, 1.5)));
        let (a, b) = (of(105.0), of(125.0));
        assert!((a - b).abs() < 0.1, "{a} {b}");
    }
    /// Each ingredient must be heard: energy between the harmonics, below the note, or no note at all.
    #[test]
    fn growl_double_and_whisper_are_real() {
        let x = vowel(120.0, 1200.0, 2.0);
        // Around the mouth's own ring, where the ear listens, between two harmonics of the voice.
        let share = |y: &[f32], hz: f32| db(tone(half(y), 1080.0 + hz) / tone(half(y), 1200.0));
        let growl = through(Fx { rough: 1.0, ..NONE }, HERE, x.clone());
        let under = through(Fx { under: 1.0, ..NONE }, HERE, x.clone());
        println!("half note: clean {:.0} dB, growl {:.0} dB, double {:.0} dB", share(&x, 60.0), share(&growl, 60.0), share(&under, 60.0));
        assert!(share(&growl, 60.0) > share(&x, 60.0) + 20.0);
        assert!(share(&under, 60.0) > -10.0);
        let whisper = through(Fx { breath: 1.0, ..NONE }, HERE, x);
        let mut ear = Note::new();
        let sung = half(&whisper).iter().filter_map(|v| ear.run(*v).flatten()).count();
        assert!(sung < 15, "a whisper has no note, heard {sung} times out of 100");
    }
    /// Two characters that sound alike would be one too many.
    #[test]
    fn every_character_changes_the_voice() {
        for (name, fx) in &FX_PRESETS[1..] {
            let far = |g: &Fx| {
                let d = |a: f32, b: f32, w: f32| ((a - b) / w).abs();
                d(fx.pitch, g.pitch, 4.0) + d(fx.size, g.size, 4.0)
                    + d(fx.rough, g.rough, 0.5) + d(fx.under, g.under, 0.5) + d(fx.breath, g.breath, 0.5)
                    + d(fx.wobble, g.wobble, 0.5) + d(fx.robot, g.robot, 0.5) + d(fx.tune, g.tune, 0.5)
            };
            for (other, g) in FX_PRESETS.iter().filter(|(o, _)| o != name) {
                assert!(far(g) > 0.9, "{name} is too close to {other}");
            }
        }
    }
    #[test]
    fn echo_repeats_on_time_and_reverb_lasts_with_the_room() {
        let mut click = vec![0.0; 144_000];
        click[..48].fill(0.5);
        let place = Place { echo: 0.7, time: 0.5, ..HERE };
        let y = through(NONE, place, click.clone());
        let at = (place.echo_ms() * 48.0) as usize;
        assert!(power(&y[at..at + 480]) > power(&y[at - 960..at - 480]) + 30.0);

        let tail = |room| power(&through(NONE, Place { reverb: 0.8, room, ..HERE }, click.clone())[38_400..48_000]);
        assert!(tail(1.0) > tail(0.0) + 20.0, "{} {}", tail(1.0), tail(0.0));
    }
    #[test]
    fn every_effect_stays_stable_and_dies_away() {
        let full = Fx { pitch: -12.0, size: -12.0, rough: 1.0, under: 1.0, breath: 0.5, wobble: 1.0, robot: 1.0, choir: 1.0, tune: 1.0, key: 1.0 };
        let high = Fx { pitch: 12.0, size: 12.0, ..full };
        let loud = Place { radio: 1.0, echo: 1.0, time: 1.0, reverb: 1.0, room: 1.0 };
        let all = FX_PRESETS.map(|(n, f)| (n, f, HERE)).into_iter().chain(PLACES.map(|(n, p)| (n, NONE, p))).chain([("low", full, loud), ("high", high, loud)]);
        for (name, fx, place) in all {
            let mut x = vowel(140.0, 1000.0, 1.0);
            x.iter_mut().for_each(|v| *v *= 3.0);
            x.extend(vec![0.0; 48_000 * 8]);
            let y = through(fx, place, x);
            assert!(y.iter().all(|v| v.is_finite() && v.abs() < 8.0), "{name} explodes");
            assert!(power(&y[y.len() - 4800..]) < -45.0, "{name} never stops: {}", power(&y[y.len() - 4800..]));
        }
    }
    #[test]
    fn switching_effects_does_not_click() {
        let x = vowel(150.0, 900.0, 3.0);
        let jump = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let mut chain = FxChain::new(NONE, HERE);
        let mut y = x.clone();
        for (i, b) in y.chunks_mut(480).enumerate() {
            let on = i / 50 % 2 == 1;
            chain.set(if on { Fx { pitch: -4.0, size: -3.0, ..NONE } } else { NONE }, if on { PLACES[2].1 } else { HERE });
            chain.run(b);
        }
        assert!(jump(&y) < jump(&x) * 1.8, "{} {}", jump(&y), jump(&x));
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
            let (mut y, mut chain, mut limiter) = (x.clone(), FxChain::new(fx, HERE), Limiter::new());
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
