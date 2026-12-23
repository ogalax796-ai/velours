//! Who is speaking (`Fx`, which rebuilds the voice as somebody else's), then a rack of twelve
//! effects (`Rack`), as musicians use them. Added after the voice has been cleaned and shaped.
use crate::actor::{Actor, MEN, WOMEN};
use crate::dsp::{Biquad, Even, Line, RATE, calm, smoothing};
use crate::morph::{Morph, Note, Plan, period_of};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// What a character is made of. From 0 to 1, but for the first three.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fx {
    /// Which character it started from.
    pub who: u8,
    /// The person who says the words, see `actor`: from 1 the women, then the men. 0: one's own voice, transformed.
    pub real: u8,
    /// How far from one's own voice.
    pub amount: f32,
    /// In semitones, from -12 to 12.
    pub pitch: f32,
    /// Below zero, a bigger throat and mouth. Above, smaller ones.
    pub size: f32,
    /// From -1, a flat voice, to 1, one that sings every sentence.
    pub melody: f32,
    /// A growl in the vocal cords.
    pub rough: f32,
    /// The same voice an octave lower.
    pub under: f32,
    pub breath: f32,
    pub wobble: f32,
    /// A machine that holds one note.
    pub robot: f32,
    /// A synthesiser that speaks.
    pub synth: f32,
    pub metal: f32,
    /// Three other people who say the same thing.
    pub crowd: f32,
    /// Behind a helmet.
    pub mask: f32,
}

impl Default for Fx {
    fn default() -> Self {
        CHARACTERS[0].1
    }
}

const fn who(who: u8, [pitch, size, melody]: [f32; 3], [rough, under, breath, wobble]: [f32; 4], [robot, synth, metal, crowd, mask]: [f32; 5]) -> Fx {
    Fx { who, real: 0, amount: 1.0, pitch, size, melody, rough, under, breath, wobble, robot, synth, metal, crowd, mask }
}
/// Said by a real voice. The note and the throat are then around those of that person.
const fn by(real: u8, fx: Fx) -> Fx {
    Fx { real, ..fx }
}
const MAN: u8 = WOMEN + 1;

pub const CHARACTERS: [(&str, Fx); 25] = [
    ("Ma voix", who(0, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0; 5])),
    ("Femme", by(1, who(1, [0.0; 3], [0.0; 4], [0.0; 5]))),
    ("Homme grave", by(MAN, who(2, [-2.0, -0.5, 0.0], [0.0; 4], [0.0; 5]))),
    ("Enfant", by(2, who(3, [5.0, 3.0, 0.2], [0.0; 4], [0.0; 5]))),
    ("Bébé", by(2, who(4, [7.0, 4.0, 0.35], [0.0, 0.0, 0.0, 0.15], [0.0; 5]))),
    ("Vieillard", by(MAN + 1, who(5, [2.0, 0.0, -0.1], [0.3, 0.0, 0.2, 0.45], [0.0; 5]))),
    ("Mamie", by(3, who(6, [-1.0, -0.5, 0.2], [0.25, 0.0, 0.2, 0.5], [0.0; 5]))),
    ("Bande-annonce", by(MAN + 2, who(7, [-3.5, -1.5, -0.35], [0.1, 0.4, 0.1, 0.0], [0.0; 5]))),
    ("Voix cassée", who(8, [-1.0, 0.0, 0.0], [0.75, 0.0, 0.4, 0.0], [0.0; 5])),
    ("Dessin animé", who(9, [6.0, 4.5, 1.0], [0.0, 0.0, 0.0, 0.0], [0.0; 5])),
    ("Lutin", who(10, [11.0, 6.5, 0.2], [0.35, 0.0, 0.0, 0.1], [0.0; 5])),
    ("Hélium", who(11, [2.0, 7.5, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0; 5])),
    ("Géant", who(12, [-6.0, -4.6, 0.0], [0.2, 0.35, 0.0, 0.0], [0.0; 5])),
    ("Foule", who(13, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0, 0.0])),
    ("Robot", who(14, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0, 0.0])),
    ("Cyborg", who(15, [-3.0, -2.0, -0.6], [0.0, 0.3, 0.0, 0.0], [0.5, 0.0, 0.45, 0.0, 0.5])),
    ("Synthé", who(16, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0, 0.0])),
    ("Alien", who(17, [3.0, 5.0, 0.0], [0.0, 0.5, 0.0, 0.5], [0.0, 0.0, 0.3, 0.0, 0.0])),
    ("Anonyme", who(18, [-4.0, -4.0, -0.8], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0, 0.35])),
    ("Démon", who(19, [-6.0, -3.6, 0.0], [0.75, 0.75, 0.0, 0.0], [0.0; 5])),
    ("Monstre", who(20, [-9.0, -3.0, 0.3], [1.0, 0.4, 0.2, 0.15], [0.0; 5])),
    ("Zombie", who(21, [-3.0, -2.0, -0.9], [0.9, 0.0, 0.6, 0.25], [0.0; 5])),
    ("Fantôme", who(22, [0.0, -1.5, 0.0], [0.0, 0.0, 1.0, 0.35], [0.0; 5])),
    ("Sorcière", who(23, [7.0, 1.0, 0.9], [0.8, 0.0, 0.1, 0.35], [0.0; 5])),
    ("Seigneur noir", who(24, [-5.0, -4.0, -0.4], [0.1, 0.25, 0.1, 0.0], [0.0, 0.0, 0.0, 0.0, 1.0])),
];

/// The twelve ingredients: their names, what they are called at each end, and where they start from.
pub const PARTS: [(&str, &str, &str, f32); 12] = [
    ("Hauteur", "grave", "aiguë", -12.0),
    ("Gorge", "grande", "petite", -12.0),
    ("Mélodie", "plate", "chantante", -1.0),
    ("Grogne", "", "", 0.0),
    ("Double grave", "", "", 0.0),
    ("Souffle", "", "", 0.0),
    ("Tremble", "", "", 0.0),
    ("Robot", "", "", 0.0),
    ("Synthé", "", "", 0.0),
    ("Métal", "", "", 0.0),
    ("Foule", "", "", 0.0),
    ("Masque", "", "", 0.0),
];

impl Fx {
    pub fn parts(&mut self) -> [&mut f32; 12] {
        [
            &mut self.pitch, &mut self.size, &mut self.melody, &mut self.rough, &mut self.under, &mut self.breath,
            &mut self.wobble, &mut self.robot, &mut self.synth, &mut self.metal, &mut self.crowd, &mut self.mask,
        ]
    }
    /// With only as much of each as `amount` says.
    fn scaled(mut self) -> Fx {
        let amount = self.amount;
        self.parts().into_iter().for_each(|v| *v *= amount);
        // A person is there or not: `amount` then only brings their note closer.
        let real = if amount > 0.0 { self.real.min(WOMEN + MEN) } else { 0 };
        Fx { amount: if real > 0 { amount } else { 1.0 }, who: 0, real, ..self }
    }
    /// The same with one's own voice transformed, as long as the real ones are not there.
    fn stand_in(self) -> Fx {
        let [pitch, size] = match self.real {
            0 => [0.0; 2],
            1..=WOMEN => [9.0, 3.0],
            _ => [-4.5, -2.8],
        }
        .map(|v| v * self.amount);
        Fx { real: 0, amount: 1.0, pitch: (self.pitch + pitch).clamp(-12.0, 12.0), size: self.size + size, ..self }
    }
    pub fn idle(&self) -> bool {
        self.scaled() == CHARACTERS[0].1
    }
    /// Pitch and size for this speaker, from the note they usually speak on. A voice that is
    /// already low needs less to become a demon, and a high one less to become a child: past that,
    /// the words are lost.
    pub fn fitted(&self, usual: f32) -> [f32; 2] {
        let high = ((usual - 45.0) / 10.0).clamp(0.0, 1.0);
        [self.pitch, self.size].map(|v| v * if v < 0.0 { 0.62 + 0.38 * high } else { 1.0 - 0.45 * high })
    }
}

/// How the screen writes the position of a knob.
pub enum Show {
    Percent,
    Names(&'static [&'static str]),
    Ms(f32, f32),
    Hz(f32, f32),
    /// From, and how many times more at the end: a scale by ratios, as the ear hears.
    Ratio(f32, f32, &'static str),
}

impl Show {
    pub fn text(&self, k: f32) -> String {
        match self {
            Show::Percent => format!("{:.0} %", k * 100.0),
            Show::Names(names) => names[step(k, names.len())].into(),
            Show::Ms(a, b) => format!("{:.0} ms", a + (b - a) * k),
            Show::Hz(a, b) => format!("{:.1} Hz", a + (b - a) * k).replace('.', ","),
            Show::Ratio(a, times, "Hz") => {
                let hz = a * times.powf(k);
                match hz {
                    0.0..10.0 => format!("{hz:.1} Hz"),
                    10.0..1000.0 => format!("{hz:.0} Hz"),
                    _ => format!("{:.1} kHz", hz / 1000.0),
                }
                .replace('.', ",")
            }
            Show::Ratio(a, times, unit) => format!("{:.1} {unit}", a * times.powf(k)).replace('.', ","),
        }
    }
    pub fn steps(&self) -> Option<usize> {
        if let Show::Names(names) = self { Some(names.len()) } else { None }
    }
}
/// The position of a knob that clicks from one name to the next.
fn step(k: f32, names: usize) -> usize {
    (k * (names - 1) as f32).round() as usize
}

pub struct Unit {
    pub name: &'static str,
    pub what: &'static str,
    pub knobs: [(&'static str, Show); 3],
    /// Where the knobs are the first time.
    pub start: [f32; 3],
}

const KEYS: [&str; 13] = ["Toutes", "Do", "Do#", "Ré", "Ré#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];
/// The notes the vocoder can hold, after the one that follows the voice, in semitones.
const HELD: [f32; 8] = [0.0, 45.0, 47.0, 48.0, 50.0, 52.0, 53.0, 55.0];
const CHORDS: [[f32; 3]; 5] = [[0.0, 0.08, -0.08], [0.0, 7.0, 0.08], [0.0, 4.0, 7.0], [0.0, 3.0, 7.0], [0.0, -12.0, 12.0]];

pub const TUNE: usize = 0;
pub const HARMONY: usize = 1;
pub const VOCODER: usize = 2;
pub const DRIVE: usize = 3;
pub const BITS: usize = 4;
pub const RADIO: usize = 5;
pub const FILTER: usize = 6;
pub const SWIRL: usize = 7;
pub const CHORUS: usize = 8;
pub const CHOP: usize = 9;
pub const ECHO: usize = 10;
pub const REVERB: usize = 11;

pub const UNITS: [Unit; 12] = [
    Unit { name: "Autotune", what: "Tu chantes toujours juste", start: [1.0, 1.0 / 12.0, 0.0],
        knobs: [("Force", Show::Percent), ("Gamme", Show::Names(&KEYS)), ("Vibrato", Show::Percent)] },
    Unit { name: "Harmonies", what: "D'autres toi chantent avec toi", start: [1.0, 0.7, 0.4],
        knobs: [("Accord", Show::Names(&["Octave grave", "Quinte grave", "Tierce", "Quinte", "Octave", "Chœur"])), ("Volume", Show::Percent), ("Décalage", Show::Ms(0.0, 30.0))] },
    Unit { name: "Vocodeur", what: "Un synthé qui parle", start: [0.0, 0.5, 1.0],
        knobs: [("Note", Show::Names(&["Ta voix", "La", "Si", "Do", "Ré", "Mi", "Fa", "Sol"])), ("Accord", Show::Names(&["Seule", "Quinte", "Majeur", "Mineur", "Octaves"])), ("Mélange", Show::Percent)] },
    Unit { name: "Saturation", what: "Un ampli de guitare à fond", start: [0.5, 0.4, 0.8],
        knobs: [("Force", Show::Percent), ("Grain", Show::Percent), ("Mélange", Show::Percent)] },
    Unit { name: "Console 8-bit", what: "Le son des vieux jeux", start: [0.6, 0.5, 1.0],
        knobs: [("Bits", Show::Names(&["8 bits", "7 bits", "6 bits", "5 bits", "4 bits", "3 bits", "2 bits"])), ("Fréquence", Show::Ratio(16_000.0, 0.15, "Hz")), ("Mélange", Show::Percent)] },
    Unit { name: "Radio", what: "Téléphone, talkie, mégaphone", start: [0.0, 0.4, 0.3],
        knobs: [("Type", Show::Names(&["Téléphone", "Talkie-walkie", "Mégaphone", "Vieille radio"])), ("Usure", Show::Percent), ("Souffle", Show::Percent)] },
    Unit { name: "Filtre", what: "Étouffe ou amincit la voix", start: [0.0, 0.4, 0.0],
        knobs: [("Type", Show::Names(&["Sourd", "Nasillard", "Fin"])), ("Position", Show::Ratio(150.0, 40.0, "Hz")), ("Mouvement", Show::Percent)] },
    Unit { name: "Tourbillon", what: "Un souffle qui tourne", start: [0.3, 0.8, 0.5],
        knobs: [("Vitesse", Show::Ratio(0.08, 50.0, "Hz")), ("Profondeur", Show::Percent), ("Résonance", Show::Percent)] },
    Unit { name: "Chœur", what: "Une voix large et épaisse", start: [0.6, 0.4, 0.6],
        knobs: [("Épaisseur", Show::Percent), ("Mouvement", Show::Percent), ("Mélange", Show::Percent)] },
    Unit { name: "Hachoir", what: "Coupe la voix en rythme", start: [0.25, 0.9, 0.6],
        knobs: [("Vitesse", Show::Hz(1.0, 25.0)), ("Profondeur", Show::Percent), ("Netteté", Show::Percent)] },
    Unit { name: "Écho", what: "Répète tes derniers mots", start: [0.35, 0.4, 0.5],
        knobs: [("Temps", Show::Ms(60.0, 900.0)), ("Répétitions", Show::Percent), ("Volume", Show::Percent)] },
    Unit { name: "Réverbe", what: "Te place dans une salle", start: [0.5, 0.6, 0.4],
        knobs: [("Taille", Show::Ratio(0.25, 32.0, "s")), ("Brillance", Show::Percent), ("Volume", Show::Percent)] },
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Module {
    pub on: bool,
    pub k: [f32; 3],
}

/// The twelve effects, in the order the voice goes through them.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(from = "Vec<Module>", into = "Vec<Module>")]
pub struct Rack(pub [Module; 12]);

/// The same when they sound the same: the knobs of an effect that is off do not count.
impl PartialEq for Rack {
    fn eq(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).all(|(a, b)| a.on == b.on && (!a.on || a.k == b.k))
    }
}

impl Default for Rack {
    fn default() -> Self {
        rack(&[])
    }
}
/// A file from another version may know fewer effects, or more.
impl From<Vec<Module>> for Rack {
    fn from(list: Vec<Module>) -> Self {
        let mut rack = Rack::default();
        rack.0.iter_mut().zip(list).for_each(|(m, from)| *m = Module { on: from.on, k: from.k.map(|k| k.clamp(0.0, 1.0)) });
        rack
    }
}
impl From<Rack> for Vec<Module> {
    fn from(rack: Rack) -> Self {
        rack.0.to_vec()
    }
}

const fn rack(list: &[(usize, [f32; 3])]) -> Rack {
    let mut all = [Module { on: false, k: [0.0; 3] }; 12];
    let mut i = 0;
    while i < 12 {
        all[i].k = UNITS[i].start;
        i += 1;
    }
    let mut i = 0;
    while i < list.len() {
        all[list[i].0] = Module { on: true, k: list[i].1 };
        i += 1;
    }
    Rack(all)
}

pub const RACKS: [(&str, Rack); 20] = [
    ("Aucun", rack(&[])),
    ("Autotune", rack(&[(TUNE, [1.0, 1.0 / 12.0, 0.0]), (REVERB, [0.45, 0.7, 0.2])])),
    ("Chorale", rack(&[(HARMONY, [1.0, 0.85, 0.6]), (CHORUS, [0.7, 0.4, 0.4]), (REVERB, [0.58, 0.55, 0.35])])),
    ("Robot musical", rack(&[(VOCODER, [0.0, 0.5, 1.0]), (CHORUS, [0.5, 0.3, 0.35])])),
    ("Concert", rack(&[(ECHO, [0.38, 0.3, 0.2]), (REVERB, [0.52, 0.6, 0.38])])),
    ("Stade", rack(&[(RADIO, [0.67, 0.15, 0.0]), (ECHO, [0.5, 0.45, 0.35]), (REVERB, [0.72, 0.45, 0.25])])),
    ("Cathédrale", rack(&[(REVERB, [0.86, 0.45, 0.65])])),
    ("Salle de bain", rack(&[(REVERB, [0.24, 0.95, 0.6])])),
    ("Grotte", rack(&[(ECHO, [0.2, 0.5, 0.4]), (REVERB, [0.7, 0.12, 0.6])])),
    ("Montagne", rack(&[(ECHO, [0.72, 0.62, 0.7]), (REVERB, [0.4, 0.4, 0.12])])),
    ("Téléphone", rack(&[(RADIO, [0.0, 0.35, 0.1])])),
    ("Talkie-walkie", rack(&[(RADIO, [0.33, 0.6, 0.55])])),
    ("Mégaphone", rack(&[(RADIO, [0.67, 0.65, 0.1]), (ECHO, [0.03, 0.1, 0.2])])),
    ("Vieille radio", rack(&[(RADIO, [1.0, 0.5, 0.6])])),
    ("Sous l'eau", rack(&[(FILTER, [0.0, 0.42, 0.5]), (CHORUS, [0.9, 1.0, 0.7]), (REVERB, [0.35, 0.05, 0.2])])),
    ("Derrière un mur", rack(&[(FILTER, [0.0, 0.38, 0.0]), (REVERB, [0.25, 0.05, 0.25])])),
    ("Console rétro", rack(&[(BITS, [0.67, 0.6, 1.0])])),
    ("Hélicoptère", rack(&[(CHOP, [0.5, 0.92, 0.6])])),
    ("Rêve", rack(&[(SWIRL, [0.2, 0.7, 0.4]), (ECHO, [0.55, 0.55, 0.4]), (REVERB, [0.8, 0.75, 0.55])])),
    ("Haut-parleur crevé", rack(&[(DRIVE, [0.8, 0.85, 1.0]), (FILTER, [0.5, 0.55, 0.0])])),
];

/// Part of a second, from 0 to 1, that comes back `hz` times a second.
#[derive(Clone, Copy, Default)]
struct Turn(f32);

impl Turn {
    fn run(&mut self, hz: f32) -> f32 {
        self.0 = (self.0 + hz / RATE).fract();
        self.0
    }
    fn wave(&mut self, hz: f32) -> f32 {
        (TAU * self.run(hz)).sin()
    }
    /// A saw without the harsh whistles of the naive one: its corner is rounded over two samples.
    fn saw(&mut self, hz: f32) -> f32 {
        let step = hz / RATE;
        let t = self.run(hz);
        let corner = if t < step { let t = t / step; t + t - t * t - 1.0 } else if t > 1.0 - step { let t = (t - 1.0) / step; t * t + t + t + 1.0 } else { 0.0 };
        2.0 * t - 1.0 - corner
    }
}

fn dice(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / 8_388_608.0 - 1.0
}

/// A filter whose frequency can move all the time without a click.
#[derive(Clone, Copy, Default)]
struct Sweep([f32; 2]);

impl Sweep {
    /// What is below, around and above `freq`.
    fn run(&mut self, x: f32, freq: f32, q: f32) -> [f32; 3] {
        let g = (PI * (freq / RATE).min(0.45)).tan();
        let a = 1.0 / (1.0 + g * (g + 1.0 / q));
        let band = a * (self.0[0] + g * (x - self.0[1]));
        let low = self.0[1] + g * band;
        self.0 = [2.0 * band - self.0[0] + 1e-18, 2.0 * low - self.0[1]];
        [low, band / q, x - band / q - low]
    }
}

/// One of the effects. It gets one millisecond at a time, during which the knobs do not move.
trait Effect: Send {
    fn run(&mut self, sound: &mut [f32], knobs: [f32; 3]);
}
/// Places in the rack that `Morph` takes care of.
impl Effect for () {
    fn run(&mut self, _: &mut [f32], _: [f32; 3]) {}
}

/// Twenty bands of the voice open and close the same twenty bands of a synthesiser.
struct Vocoder {
    note: Note,
    sung: f32,
    /// Whether there is a note, then the same without a jump.
    sings: bool,
    voiced: f32,
    voices: [Turn; 3],
    seed: u32,
    /// Twice each band for the voice, twice for the synthesiser.
    bands: [[Biquad; 4]; Self::BANDS],
    /// How loud each band is, in the voice and in the synthesiser.
    loud: [[f32; 2]; Self::BANDS],
    even: Even,
}

impl Vocoder {
    const BANDS: usize = 20;

    fn new() -> Self {
        let bands = std::array::from_fn(|i| [Biquad::band_pass(110.0 * 1.25f32.powi(i as i32), 3.0); 4]);
        Vocoder { note: Note::new(), sung: 45.0, sings: false, voiced: 0.0, voices: [Turn(0.0), Turn(0.33), Turn(0.71)], seed: 1, bands, loud: [[0.0; 2]; Self::BANDS], even: Even::default() }
    }
}

impl Effect for Vocoder {
    fn run(&mut self, sound: &mut [f32], [note, chord, mix]: [f32; 3]) {
        let (held, chord) = (HELD[step(note, HELD.len())], CHORDS[step(chord, CHORDS.len())]);
        let (rise, fall, voicing) = (smoothing(4.0), smoothing(28.0), smoothing(8.0));
        let hz = |note: f32| RATE / period_of(note);
        for s in sound {
            let x = *s;
            if let Some(heard) = self.note.run(x) {
                self.sings = heard.is_some();
                // On the closest note, low enough for a synthesiser.
                self.sung = heard.map_or(self.sung, |n| { let n = n.round(); if n > 52.0 { n - 12.0 } else { n } });
            }
            self.voiced += (self.sings as u8 as f32 - self.voiced) * voicing;
            let root = if held > 0.0 { held } else { self.sung };
            let tones: f32 = self.voices.iter_mut().zip(chord).map(|(v, up)| v.saw(hz(root + up))).sum();
            // Consonants have no note: a hiss says them.
            let hiss = dice(&mut self.seed);
            let mut y = 0.0;
            for (i, (bands, loud)) in self.bands.iter_mut().zip(&mut self.loud).enumerate() {
                // The top of a voice is mostly breath.
                let airy = (1.0 - self.voiced).max((i as f32 - 14.0) / 6.0).clamp(0.0, 1.0);
                let [a, b, c, d] = bands;
                let voice = b.run(a.run(x));
                let synth = d.run(c.run(tones * (1.0 - airy) + hiss * airy));
                for (env, now) in loud.iter_mut().zip([voice.abs(), synth.abs()]) {
                    *env += (now - *env) * if now > *env { rise } else { fall } + 1e-12;
                }
                y += synth * (loud[0] / (loud[1] + 1e-4));
            }
            y *= self.even.run(x, y);
            *s = x + (y - x) * mix;
        }
        calm(self.bands.iter_mut().flatten());
    }
}

struct Drive {
    thin: Biquad,
    tone: Sweep,
    even: Even,
}

impl Effect for Drive {
    fn run(&mut self, sound: &mut [f32], [force, grain, mix]: [f32; 3]) {
        let cut = 2500.0 * 4f32.powf(grain);
        for s in sound {
            let x = self.thin.run(*s);
            // Driven by how loud the voice is, so that a quiet one gets as much of it.
            let hot = (1.0 + 30.0 * force * force) * 0.25 / self.even.loud()[0].max(0.004);
            let tube = (x * hot + 0.3).tanh() - 0.291;
            let fuzz = (x * hot * 2.0).clamp(-1.0, 1.0);
            let y = self.tone.run(tube + (fuzz - tube) * grain, cut, 0.7)[0];
            *s += (y * self.even.run(x, y) - *s) * mix;
        }
        calm([&mut self.thin]);
    }
}

#[derive(Default)]
struct Bits {
    held: f32,
    clock: f32,
    even: Even,
}

impl Effect for Bits {
    fn run(&mut self, sound: &mut [f32], [bits, rate, mix]: [f32; 3]) {
        let levels = 2f32.powi(7 - step(bits, 7) as i32);
        for s in sound {
            self.clock += 0.333 * 0.15f32.powf(rate);
            if self.clock >= 1.0 {
                self.clock -= 1.0;
                // The voice fills the few steps there are, whatever its volume.
                let full = 2.5 * self.even.loud()[0].max(0.003);
                self.held = ((*s / full).clamp(-1.0, 1.0) * levels).round() / levels * full;
            }
            *s += (self.held * self.even.run(*s, self.held) - *s) * mix;
        }
    }
}

/// Telephone, walkie-talkie, megaphone, old radio.
struct Radio {
    band: [Biquad; 4],
    ring: Biquad,
    kind: usize,
    even: Even,
    seed: u32,
    /// The hiss follows the voice, so that silence stays silent.
    open: f32,
    drift: [Turn; 2],
    tape: Line,
    fade: f32,
}

impl Radio {
    const EDGES: [(f32, f32, f32); 4] = [(320.0, 3300.0, 1800.0), (520.0, 2500.0, 1500.0), (430.0, 4200.0, 1700.0), (240.0, 2700.0, 800.0)];

    fn new() -> Self {
        let mut radio = Radio { band: Default::default(), ring: Biquad::default(), kind: 0, even: Even::default(), seed: 1, open: 0.0, drift: Default::default(), tape: Line::new(1024), fade: 1.0 };
        radio.tuned(0);
        radio
    }
    fn tuned(&mut self, kind: usize) {
        self.kind = kind;
        let (low, high, ring) = Self::EDGES[kind];
        let new = [Biquad::high_pass(low), Biquad::high_pass(low), Biquad::low_pass(high), Biquad::low_pass(high)];
        self.band.iter_mut().zip(new).for_each(|(f, new)| f.retune(new));
        self.ring.retune(Biquad::peak(ring, 1.8, [3.0, 7.0, 9.0, 5.0][kind]));
    }
}

impl Effect for Radio {
    fn run(&mut self, sound: &mut [f32], [kind, wear, hiss]: [f32; 3]) {
        let kind = step(kind, 4);
        if kind != self.kind {
            self.tuned(kind);
        }
        let hot = [1.0, 2.5, 4.0, 1.6][kind] * (0.5 + 5.0 * wear * wear);
        let (rise, fall) = (smoothing(5.0), smoothing(if kind == 3 { 400.0 } else { 110.0 }));
        for s in sound {
            // An old radio cannot hold its note, a walkie-talkie loses a syllable now and then.
            let old = if kind == 3 { wear } else { 0.0 };
            self.tape.push(*s);
            let late = 200.0 + old * (90.0 * self.drift[0].wave(0.9) + 12.0 * self.drift[1].wave(6.7));
            let x = if old > 0.0 { self.tape.at(late) } else { *s };
            let x = self.ring.run(self.band[..2].iter_mut().fold(x, |x, f| f.run(x)));
            let loud = self.even.loud()[0];
            let speaking = if loud > 0.004 { 1.0 } else { 0.0 };
            self.open += (speaking - self.open) * if speaking > self.open { rise } else { fall };
            let tilt = 0.15 * wear;
            let grit = (x * hot * 0.5 / loud.max(0.01) + tilt).tanh() - tilt.tanh();
            let crackle = if kind == 3 && dice(&mut self.seed) > 0.9996 - 0.0006 * wear { 2.0 * dice(&mut self.seed) } else { 0.0 };
            let lost = if kind == 1 && dice(&mut self.seed).abs() < 0.00005 * wear { 0.15 } else { 1.0 };
            self.fade = if lost < 1.0 { lost } else { self.fade + (1.0 - self.fade) * smoothing(60.0) };
            let noise = (dice(&mut self.seed) * 0.35 * hiss + crackle * hiss) * self.open;
            let y = self.band[2..].iter_mut().fold(grit * self.fade + noise, |x, f| f.run(x));
            // What the walkie-talkie says after the last word stays: that is its charm.
            *s = y * self.even.run(*s, y).min(0.5);
        }
        calm(self.band.iter_mut().chain([&mut self.ring]));
    }
}

#[derive(Default)]
struct Filter {
    stage: [Sweep; 2],
    turn: Turn,
    even: Even,
}

impl Effect for Filter {
    fn run(&mut self, sound: &mut [f32], [kind, place, moves]: [f32; 3]) {
        let kind = step(kind, 3);
        for s in sound {
            let freq = 150.0 * 40f32.powf((place + 0.22 * moves * self.turn.wave(0.55)).clamp(0.0, 1.0));
            let once = self.stage[0].run(*s, freq, [1.1, 1.6, 0.8][kind])[kind];
            // The band alone is narrow enough, the two others are made steeper.
            let y = if kind == 1 { once } else { self.stage[1].run(once, freq, 0.7)[kind] };
            // Gives back part of what it takes: behind a wall, one does hear less.
            *s = y * self.even.run(*s, y).min(2.2);
        }
    }
}

/// Six filters that each turn the wave a little: hollows appear, and move up and down.
#[derive(Default)]
struct Swirl {
    stage: [f32; 6],
    turn: Turn,
    back: f32,
    even: Even,
}

impl Effect for Swirl {
    fn run(&mut self, sound: &mut [f32], [speed, depth, ring]: [f32; 3]) {
        let hz = 0.08 * 50f32.powf(speed);
        for s in sound {
            let freq = 700.0 * 6f32.powf(depth * self.turn.wave(hz));
            let g = (PI * freq / RATE).tan();
            let a = (g - 1.0) / (g + 1.0);
            let mut y = *s + self.back * 0.75 * ring;
            for z in &mut self.stage {
                let out = a * y + *z;
                *z = y - a * out + 1e-18;
                y = out;
            }
            self.back = y;
            let y = *s + y;
            *s = y * self.even.run(*s, y);
        }
    }
}

struct Chorus {
    line: Line,
    turns: [Turn; 5],
}

impl Effect for Chorus {
    fn run(&mut self, sound: &mut [f32], [thick, moves, mix]: [f32; 3]) {
        const SINGERS: [(f32, f32); 5] = [(11.0, 0.61), (17.0, 0.83), (23.0, 0.47), (29.0, 0.97), (36.0, 0.71)];
        for s in sound {
            self.line.push(*s);
            let y: f32 = SINGERS.iter().zip(&mut self.turns).enumerate().map(|(i, ((ms, hz), turn))| {
                // Turning the knob brings them in one after the other.
                let here = (thick * 5.0 - i as f32 + 0.6).clamp(0.0, 1.0);
                here * self.line.at((ms + (0.4 + 3.2 * moves) * turn.wave(hz * (0.5 + 2.0 * moves))) * 48.0)
            }).sum();
            *s = *s * (1.0 - 0.45 * mix) + y * mix * 0.85 / (1.0 + 3.0 * thick).sqrt();
        }
    }
}

#[derive(Default)]
struct Chop(Turn);

impl Effect for Chop {
    fn run(&mut self, sound: &mut [f32], [speed, depth, sharp]: [f32; 3]) {
        let drive = 0.5 + 12.0 * sharp * sharp;
        for s in sound {
            let open = 0.5 + 0.5 * (drive * self.0.wave(1.0 + 24.0 * speed)).tanh() / drive.tanh();
            *s *= (1.0 - depth * (1.0 - open)) * (1.0 + 0.35 * depth);
        }
    }
}

struct Echo {
    line: Line,
    thin: Biquad,
    dull: f32,
    delay: f32,
}

impl Effect for Echo {
    fn run(&mut self, sound: &mut [f32], [time, again, volume]: [f32; 3]) {
        let wanted = (60.0 + 840.0 * time) * 48.0;
        if self.delay == 0.0 {
            self.delay = wanted;
        }
        for s in sound {
            // Turning the time bends the note, as on a tape.
            self.delay += (wanted - self.delay) * 0.0002;
            // Each repeat is a little duller and thinner than the one before.
            self.dull += (self.line.at(self.delay) - self.dull) * 0.4 + 1e-18;
            let heard = self.thin.run(self.dull);
            self.line.push(*s + heard * 0.88 * again);
            *s += heard * volume;
        }
        calm([&mut self.thin]);
    }
}

/// Eight echoes that all feed each other: within a few hundredths of a second they are thousands,
/// as between the walls of a real room.
struct Reverb {
    thin: Biquad,
    wait: Line,
    spread: [Line; 4],
    lines: [Line; 8],
    dull: [f32; 8],
    turns: [Turn; 4],
    size: f32,
}

impl Reverb {
    const SPREAD: [usize; 4] = [229, 173, 613, 449];
    const LINES: [f32; 8] = [1499.0, 1811.0, 1973.0, 2243.0, 2557.0, 2879.0, 3251.0, 3547.0];

    fn new() -> Self {
        Reverb { thin: Biquad::high_pass(170.0), wait: Line::new(4096), spread: std::array::from_fn(|_| Line::new(1024)), lines: std::array::from_fn(|_| Line::new(8192)), dull: [0.0; 8], turns: [Turn(0.0), Turn(0.25), Turn(0.5), Turn(0.75)], size: 0.0 }
    }
}

impl Effect for Reverb {
    fn run(&mut self, sound: &mut [f32], [size, bright, volume]: [f32; 3]) {
        let (lasts, scale) = (0.25 * 32f32.powf(size), 0.35 + 1.1 * size);
        if self.size == 0.0 {
            self.size = scale;
        }
        let fades = Self::LINES.map(|n| 10f32.powf(-3.0 * n * scale / RATE / lasts));
        let soft = 1.0 - (-TAU * 1200.0 * 12f32.powf(bright) / RATE).exp();
        // Bigger rooms pile up more sound: bring them back to the same loudness.
        let even = 1.5 * (1.0 - fades[3] * fades[3]).sqrt();
        let wait = (48.0 * 32.0 * size) as usize;
        for s in sound {
            // The walls take a moment to move, which nobody hears.
            self.size += (scale - self.size) * 0.0001;
            self.wait.push(self.thin.run(*s));
            let mut x = self.wait.back(wait);
            for (line, late) in self.spread.iter_mut().zip(Self::SPREAD) {
                let old = line.back(late - 1);
                let inside = x - 0.62 * old;
                line.push(inside);
                x = old + 0.62 * inside;
            }
            let heard: [f32; 8] = std::array::from_fn(|i| {
                // Never quite still, so that no metallic note settles in.
                let sway = if i % 2 == 0 { 7.0 * self.turns[i / 2].wave(0.31 + 0.17 * i as f32) } else { 0.0 };
                let y = self.lines[i].at((Self::LINES[i] * self.size).max(32.0) + sway);
                self.dull[i] += (y - self.dull[i]) * soft + 1e-18;
                self.dull[i] * fades[i]
            });
            let sum = heard.iter().sum::<f32>() * 0.25;
            for (i, line) in self.lines.iter_mut().enumerate() {
                line.push(if i % 2 == 0 { x } else { -x } * 0.5 + heard[i] - sum);
            }
            let y = heard[0] - heard[1] + heard[2] - heard[3] + heard[4] - heard[5] + heard[6] - heard[7];
            *s = *s * (1.0 - 0.45 * volume * volume) + y * even * volume;
        }
        calm([&mut self.thin]);
    }
}

fn unit(i: usize) -> Box<dyn Effect> {
    match i {
        VOCODER => Box::new(Vocoder::new()),
        DRIVE => Box::new(Drive { thin: Biquad::high_pass(110.0), tone: Sweep::default(), even: Even::default() }),
        BITS => Box::new(Bits::default()),
        RADIO => Box::new(Radio::new()),
        FILTER => Box::new(Filter::default()),
        SWIRL => Box::new(Swirl::default()),
        CHORUS => Box::new(Chorus { line: Line::new(4096), turns: std::array::from_fn(|i| Turn(i as f32 * 0.21)) }),
        CHOP => Box::new(Chop::default()),
        ECHO => Box::new(Echo { line: Line::new(48_000), thin: Biquad::high_pass(180.0), dull: 0.0, delay: 0.0 }),
        REVERB => Box::new(Reverb::new()),
        _ => Box::new(()),
    }
}

/// What the character wears over the voice that `Morph` has rebuilt: a tube, a synthesiser, metal, a helmet.
struct Costume {
    tube: Line,
    synth: Vocoder,
    turn: Turn,
    helmet: [Line; 2],
    shut: [Biquad; 3],
    even: Even,
}

impl Costume {
    fn new() -> Self {
        Costume {
            tube: Line::new(1024),
            synth: Vocoder::new(),
            turn: Turn::default(),
            helmet: [Line::new(256), Line::new(256)],
            shut: [Biquad::low_pass(3400.0), Biquad::peak(850.0, 1.4, 7.0), Biquad::peak(2300.0, 2.0, 5.0)],
            even: Even::default(),
        }
    }
    fn run(&mut self, sound: &mut [f32], fx: &Fx) {
        if fx.robot + fx.metal + fx.mask > 0.0 {
            let mut bare = [0.0; FxChain::STEP];
            bare[..sound.len()].copy_from_slice(sound);
            self.wear(sound, fx);
            sound.iter_mut().zip(bare).for_each(|(x, bare)| *x *= self.even.run(bare, *x));
        }
        if fx.synth > 0.0 {
            self.synth.run(sound, [0.0, 0.0, fx.synth]);
        }
    }
    fn wear(&mut self, sound: &mut [f32], fx: &Fx) {
        if fx.robot > 0.0 {
            for x in sound.iter_mut() {
                // A metal tube tuned to the robot's note.
                let ring = *x + 0.5 * fx.robot * self.tube.back((RATE / 220.0) as usize);
                self.tube.push(ring);
                *x = ring * (1.0 - 0.4 * fx.robot);
            }
        }
        if fx.metal > 0.0 {
            for x in sound.iter_mut() {
                let ring = *x * self.turn.wave(70.0 + 110.0 * fx.metal);
                *x += (ring - *x) * fx.metal.min(0.9);
            }
        }
        if fx.mask > 0.0 {
            for x in sound.iter_mut() {
                // Two very short echoes between the mouth and the visor.
                let [a, b] = &mut self.helmet;
                let inside = 0.5 * (a.back(82) + b.back(139));
                a.push(*x + 0.42 * inside);
                b.push(*x - 0.38 * inside);
                let y = self.shut.iter_mut().fold(*x + 0.9 * inside, |x, f| f.run(x));
                *x += (y - *x) * fx.mask;
            }
            calm(&mut self.shut);
        }
    }
}

pub struct FxChain {
    plan: Plan,
    /// What `morph` does: the plan, without the real voices.
    stand_in: Plan,
    morph: Morph,
    actor: Option<Box<Actor>>,
    /// What the actor said in this block, and how much of it is heard rather than `morph`.
    acted: Vec<f32>,
    real: f32,
    costume: Costume,
    rack: Rack,
    units: [Box<dyn Effect>; 12],
    /// Where the knobs are, gliding towards where they were put.
    knobs: [[f32; 3]; 12],
    /// How much of the other voice is heard, then of each effect.
    morphed: f32,
    here: [f32; 12],
    /// Asked for a rebuilt voice, and until it has faded out.
    asked: bool,
}

impl FxChain {
    /// The knobs move 1000 times a second.
    const STEP: usize = 48;

    pub fn new(fx: Fx, rack: Rack) -> Self {
        let plan = Plan { fx: fx.scaled(), tune: None, harmony: None, key: 0 };
        let mut chain = FxChain {
            plan,
            stand_in: plan,
            actor: None,
            acted: vec![],
            real: 0.0,
            morph: Morph::new(),
            costume: Costume::new(),
            rack,
            units: std::array::from_fn(unit),
            knobs: rack.0.map(|m| m.k),
            morphed: 0.0,
            here: [0.0; 12],
            asked: false,
        };
        chain.set(fx, &rack);
        chain
    }
    pub fn set(&mut self, fx: Fx, rack: &Rack) {
        self.rack = *rack;
        let [tune, harmony] = [TUNE, HARMONY].map(|i| rack.0[i]).map(|m| m.on.then_some(m.k));
        let fx = fx.scaled();
        self.asked = !fx.idle() || tune.is_some() || harmony.is_some();
        // Leaving a character: it speaks until it has faded out.
        if self.asked || self.morphed < 1e-3 {
            let key = tune.map_or(0, |t| step(t[1], KEYS.len()));
            self.plan = Plan { fx, tune, harmony, key };
            self.stand_in = Plan { fx: fx.stand_in(), ..self.plan };
        }
    }
    /// How late it answers, in samples.
    pub fn delay(&self) -> usize {
        match (self.asked, self.acts()) {
            (false, _) => 0,
            (true, false) => Morph::DELAY,
            (true, true) => Actor::DELAY,
        }
    }
    /// The note that is sung, and the one that is heard.
    pub fn notes(&self) -> Option<[f32; 2]> {
        let notes = if self.acts() { self.actor.as_ref()?.notes } else { self.morph.notes };
        notes.filter(|_| self.asked)
    }
    fn acts(&self) -> bool {
        self.plan.fx.real > 0 && self.actor.is_some()
    }
    pub fn run(&mut self, block: &mut [f32]) {
        if self.asked && self.plan.fx.real > 0 && self.actor.is_none() {
            self.actor = Actor::new().map(Box::new);
        }
        if let Some(actor) = &mut self.actor {
            self.acted.clear();
            self.acted.extend_from_slice(block);
            actor.run(&mut self.acted, &self.plan);
        }
        for (i, part) in block.chunks_mut(Self::STEP).enumerate() {
            self.moment(part, i * Self::STEP);
        }
        if self.real < 1e-3 && !self.acts() {
            self.actor = None;
        }
    }
    /// `at`: where this part is in the block.
    fn moment(&mut self, part: &mut [f32], at: usize) {
        let glide = smoothing(12.0);
        let mut dry = [0.0; Self::STEP];
        let mut mix = |part: &mut [f32], here: &mut f32, on: bool, run: &mut dyn FnMut(&mut [f32])| {
            let dry = &mut dry[..part.len()];
            dry.copy_from_slice(part);
            run(part);
            for (x, dry) in part.iter_mut().zip(dry) {
                *here += (on as u8 as f32 - *here) * glide;
                *x = *dry + (*x - *dry) * *here;
            }
        };
        if self.asked || self.morphed > 1e-3 {
            let acts = self.acts();
            if !acts && self.real > 0.999 {
                // It has not heard anything for a while.
                self.morph = Morph::new();
            }
            let (morph, costume, plan, real) = (&mut self.morph, &mut self.costume, &self.stand_in, &mut self.real);
            let acted = self.actor.as_ref().map(|_| &self.acted[at..]);
            mix(part, &mut self.morphed, self.asked, &mut |x| {
                for (i, x) in x.iter_mut().enumerate() {
                    *real += (acts as u8 as f32 - *real) * glide;
                    let transformed = if acts && *real > 0.999 { 0.0 } else { morph.run(*x, plan) };
                    *x = transformed + (acted.map_or(0.0, |a| a[i]) - transformed) * *real;
                }
                costume.run(x, &plan.fx);
            });
        } else if self.morphed > 0.0 {
            // Forget the sound still inside, or it would come back next time.
            (self.morphed, self.morph, self.costume) = (0.0, Morph::new(), Costume::new());
            (self.real, self.actor) = (0.0, None);
        }
        for i in VOCODER..12 {
            let (module, here) = (self.rack.0[i], &mut self.here[i]);
            if !module.on && *here < 1e-3 {
                if *here > 0.0 {
                    (*here, self.units[i]) = (0.0, unit(i));
                }
                self.knobs[i] = module.k;
                continue;
            }
            for ((now, k), knob) in self.knobs[i].iter_mut().zip(module.k).zip(&UNITS[i].knobs) {
                *now = if knob.1.steps().is_some() { k } else { *now + (k - *now) * 0.04 };
            }
            let knobs = self.knobs[i];
            mix(part, here, module.on, &mut |x| self.units[i].run(x, knobs));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{Limiter, db};
    use crate::voice::{Chain, PRESETS, tests::read};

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
    fn through(fx: Fx, rack: Rack, mut x: Vec<f32>) -> Vec<f32> {
        let mut chain = FxChain::new(fx, rack);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        x
    }
    fn only(unit: usize, k: [f32; 3]) -> Rack {
        rack(&[(unit, k)])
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
    const NONE: Fx = CHARACTERS[0].1;
    const EMPTY: Rack = RACKS[0].1;

    #[test]
    fn no_effect_changes_nothing() {
        let x = vowel(130.0, 1200.0, 0.5);
        assert_eq!(through(NONE, EMPTY, x.clone()), x);
        assert_eq!(through(Fx { amount: 0.0, ..CHARACTERS[19].1 }, EMPTY, x.clone()), x);
    }
    #[test]
    fn detector_hears_the_right_note() {
        for freq in [82.0, 110.0, 146.8, 220.0, 330.0, 440.0] {
            let expected = 69.0 + 12.0 * (freq / 440.0f32).log2();
            assert!((note_of(&vowel(freq, 900.0, 1.0)) - expected).abs() < 0.1, "{freq} Hz");
        }
        let mut seed = 1u32;
        let mut note = Note::new();
        assert!((0..48_000).filter_map(|_| note.run(dice(&mut seed) * 0.5).flatten()).count() < 15, "noise is not a note");
    }
    /// The heart of the matter: the note and the throat change separately.
    #[test]
    fn note_and_throat_move_independently() {
        for (freq, mouth) in [(105.0, 1500.0), (190.0, 1800.0)] {
            let x = vowel(freq, mouth, 2.0);
            let (note, ring) = (note_of(&x), mouth_of(&x));
            assert!(CHARACTERS[19].1.fitted(60.0) == [-6.0, -3.6], "a high voice gets the whole demon");
            for (pitch, size) in [(0.0, 0.0), (-7.0, 0.0), (7.0, 0.0), (0.0, -5.0), (0.0, 6.0), (8.0, 3.0), (-6.0, -5.0)] {
                let fx = Fx { pitch, size, melody: 1e-6, ..NONE };
                let [pitch, size] = fx.fitted(note);
                let y = through(fx, EMPTY, x.clone());
                let (got, moved) = (note_of(&y) - note, 12.0 * (mouth_of(&y) / ring).log2());
                println!("{freq} Hz, asked {pitch:+.2} and {size:+.2}: note {got:+.2}, throat {moved:+.2}, level {:+.1} dB", power(half(&y)) - power(half(&x)));
                assert!((got - pitch).abs() < 0.15, "note");
                assert!((moved - size).abs() < 1.3, "throat");
                assert!((power(half(&y)) - power(half(&x))).abs() < 1.0, "level");
            }
        }
    }
    /// A voice whose note follows `at`.
    fn sung(seconds: f32, at: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut phase = 0.0f64;
        (0..(seconds * RATE) as usize).map(|i| {
            phase += 440.0 * 2f64.powf((at(i as f32 / RATE) as f64 - 69.0) / 12.0) / 48_000.0;
            (1..12).map(|h| ((phase * h as f64).fract() as f32 * TAU).sin() / h as f32).sum::<f32>() * 0.1
        }).collect()
    }
    fn notes(x: &[f32]) -> Vec<f32> {
        let mut ear = Note::new();
        x[9600..].iter().filter_map(|v| ear.run(*v).flatten()).collect()
    }
    #[test]
    fn autotune_holds_the_note_flat_and_jumps_to_the_next() {
        // It slides up five semitones, with vibrato.
        let x = sung(3.0, |t| 50.3 + 5.0 * t / 3.0 + 0.4 * (TAU * 5.5 * t).sin());
        let notes = notes(&through(NONE, only(TUNE, [1.0, 1.0 / 12.0, 0.0]), x));
        let right = notes.iter().filter(|n| (*n - n.round()).abs() < 0.15 && [0, 2, 4, 5, 7, 9, 11].contains(&(n.round() as i32 % 12))).count();
        println!("on a note of C major {right} times out of {}", notes.len());
        assert!(notes.len() > 200 && right as f32 > notes.len() as f32 * 0.85);
        // Untouched, the same voice is on a note only by chance.
        for freq in [113.0f32, 151.0, 226.0, 320.0] {
            let sung = 69.0 + 12.0 * (freq / 440.0).log2();
            let got = note_of(&through(NONE, only(TUNE, [1.0, 0.0, 0.0]), vowel(freq, 900.0, 1.5)));
            assert!((got - sung.round()).abs() < 0.1, "{freq} Hz: {sung} became {got}");
        }
    }
    #[test]
    fn melody_flattens_or_sings() {
        // Three semitones up and down, as in a sentence.
        let x = sung(4.0, |t| 50.0 + 3.0 * (TAU * 0.8 * t).sin());
        let spread = |melody| {
            let mut n = notes(&through(Fx { melody, ..NONE }, EMPTY, x.clone())).split_off(100);
            n.sort_by(f32::total_cmp);
            n[n.len() * 9 / 10] - n[n.len() / 10]
        };
        let (flat, same, alive) = (spread(-1.0), spread(1e-6), spread(1.0));
        println!("spread: flat {flat:.1}, same {same:.1}, alive {alive:.1}");
        assert!(flat < 1.0 && (5.0..6.5).contains(&same) && alive > 9.5);
    }
    #[test]
    fn robot_speaks_on_one_note() {
        let of = |f| note_of(&through(Fx { robot: 1.0, ..NONE }, EMPTY, vowel(f, 900.0, 1.5)));
        let (a, b) = (of(105.0), of(125.0));
        assert!((a - b).abs() < 0.1, "{a} {b}");
    }
    /// Each ingredient must be heard: energy between the harmonics, below the note, or no note at all.
    #[test]
    fn growl_double_and_whisper_are_real() {
        let x = vowel(120.0, 1200.0, 2.0);
        // Around the mouth's own ring, where the ear listens, between two harmonics of the voice.
        let share = |y: &[f32], hz: f32| db(tone(half(y), 1080.0 + hz) / tone(half(y), 1200.0));
        let growl = through(Fx { rough: 1.0, ..NONE }, EMPTY, x.clone());
        let under = through(Fx { under: 1.0, ..NONE }, EMPTY, x.clone());
        println!("half note: clean {:.0} dB, growl {:.0} dB, double {:.0} dB", share(&x, 60.0), share(&growl, 60.0), share(&under, 60.0));
        assert!(share(&growl, 60.0) > share(&x, 60.0) + 20.0);
        assert!(share(&under, 60.0) > -10.0);
        let whisper = through(Fx { breath: 1.0, ..NONE }, EMPTY, x);
        let mut ear = Note::new();
        let sung = half(&whisper).iter().filter_map(|v| ear.run(*v).flatten()).count();
        assert!(sung < 15, "a whisper has no note, heard {sung} times out of 100");
    }
    /// Two characters that sound alike would be one too many.
    #[test]
    fn every_character_is_somebody_else() {
        for (i, (name, fx)) in CHARACTERS.iter().enumerate() {
            assert!(fx.who as usize == i && (i == 0) == fx.idle());
            for (other, g) in &CHARACTERS[..i] {
                let (mut a, mut b) = (*fx, *g);
                let weights = [4.0, 4.0, 1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.4, 0.5, 0.5];
                let far: f32 = a.parts().iter().zip(b.parts()).zip(weights).map(|((a, b), w)| ((**a - *b) / w).abs()).sum();
                // A real person is never one's own voice, nor another person.
                assert!(far > 1.0 || fx.real != g.real, "{name} is too close to {other}: {far}");
            }
        }
    }
    #[test]
    fn harmonies_sing_the_chord() {
        let x = vowel(130.8, 1000.0, 2.0);
        for (which, up) in [(0.0, -12.0), (0.4, 4.0), (0.6, 7.0), (0.8, 12.0)] {
            let y = through(NONE, only(HARMONY, [which, 1.0, 0.3]), x.clone());
            // Strongest next to the harmonic that rings in the mouth, wherever the singer sways.
            let near = |hz: f32| (-6..=6).map(|c| tone(&half(&y)[..19_200], hz * 2f32.powf(c as f32 / 60.0))).fold(0.0, f32::max);
            let (own, other) = (near(130.8 * 8.0), near(130.8 * 2f32.powf(up / 12.0) * if up < 0.0 { 15.0 } else { 6.0 }));
            assert!(db(other / own) > -26.0, "{up:+} semitones: {:.0} dB", db(other / own));
        }
    }
    #[test]
    fn vocoder_speaks_on_its_own_note() {
        let x = vowel(151.0, 1200.0, 1.5);
        // A2 whatever the voice does, then the closest note of the voice.
        assert!((note_of(&through(NONE, only(VOCODER, [1.0 / 7.0, 0.0, 1.0]), x.clone())) - 45.0).abs() < 0.2);
        assert!((note_of(&through(NONE, only(VOCODER, [0.0, 0.0, 1.0]), x)) - 50.0).abs() < 0.2);
        // The mouth is still there.
        let ring = |mouth| mouth_of(&through(NONE, only(VOCODER, [0.5, 0.5, 1.0]), vowel(120.0, mouth, 1.0)));
        assert!(ring(2400.0) > ring(900.0) * 1.7, "{} {}", ring(2400.0), ring(900.0));
    }
    #[test]
    fn echo_repeats_on_time_and_the_room_lasts_as_written() {
        let mut click = vec![0.0; 48_000 * 9];
        click[..48].fill(0.5);
        let y = through(NONE, only(ECHO, [0.4, 0.5, 0.8]), click.clone());
        let at = ((60.0 + 840.0 * 0.4) * 48.0) as usize;
        assert!(power(&y[at..at + 480]) > power(&y[at - 960..at - 480]) + 30.0);

        for size in [0.1, 0.5, 0.9] {
            let y = through(NONE, only(REVERB, [size, 1.0, 1.0]), click.clone());
            let lasts = 0.25 * 32f32.powf(size);
            // Between a tenth and four tenths of the way down.
            let around = |t: f32| power(&y[((t - 0.05 * lasts) * RATE) as usize..((t + 0.05 * lasts) * RATE) as usize]);
            let slope = (around(0.15 * lasts) - around(0.55 * lasts)) / 0.4;
            println!("ROOM {size}: written {lasts:.2} s, loses {slope:.0} dB in that time");
            assert!((40.0..75.0).contains(&slope), "size {size}: {slope} dB");
            // Thousands of echoes: the sound of the tail is spread like noise, not made of clicks.
            // Short enough for the fading not to count.
            let long = ((0.08 * lasts * RATE) as usize).min(4800);
            let tail = &y[(0.35 * lasts * RATE) as usize..][..long];
            let rms = (tail.iter().map(|v| v * v).sum::<f32>() / long as f32).sqrt();
            let beyond = tail.iter().filter(|v| v.abs() > rms).count() as f32 / long as f32 / 0.317;
            assert!(beyond > 0.8, "size {size}: density {beyond}");
        }
    }
    /// What each effect is meant to do, measured.
    #[test]
    fn units_do_what_they_say() {
        let mut seed = 3u32;
        let noise: Vec<f32> = (0..96_000).map(|_| dice(&mut seed) * 0.1).collect();
        let band = |x: &[f32], hz: f32| { let mut f = [Biquad::band_pass(hz, 2.0); 2]; power(&half(x).iter().map(|x| f.iter_mut().fold(*x, |x, f| f.run(x))).collect::<Vec<_>>()) };
        let tilt = |unit, k| { let y = through(NONE, only(unit, k), noise.clone()); [200.0, 1000.0, 6000.0].map(|hz| band(&y, hz) - band(&noise, hz)) };
        let ([a, b, c], [d, e, f], [g, h, i]) = (tilt(FILTER, [0.0, 0.3, 0.0]), tilt(FILTER, [0.5, 0.5, 0.0]), tilt(FILTER, [1.0, 0.7, 0.0]));
        println!("FILTER low {a:.0} {b:.0} {c:.0}, band {d:.0} {e:.0} {f:.0}, high {g:.0} {h:.0} {i:.0}");
        assert!(a > c + 30.0 && e > d + 8.0 && e > f + 8.0 && i > g + 25.0);
        let [low, mid, high] = tilt(RADIO, [0.0, 0.3, 0.0]);
        assert!(mid > low + 8.0 && mid > high + 15.0, "a telephone: {low} {mid} {high}");

        // The chopper cuts at the speed it shows.
        let cut = through(NONE, only(CHOP, [0.25, 1.0, 0.8]), noise.clone());
        let loud: Vec<bool> = half(&cut).chunks(240).map(|c| power(c) > -34.0).collect();
        let cuts = loud.windows(2).filter(|w| w[0] && !w[1]).count();
        assert!((6..=8).contains(&cuts), "7 a second: {cuts}");

        // New harmonics for the amplifier, steps for the console.
        let pure: Vec<f32> = (0..96_000).map(|i| 0.1 * (TAU * (300.0 * i as f64 / 48_000.0).fract() as f32).sin()).collect();
        let driven = through(NONE, only(DRIVE, [1.0, 0.0, 1.0]), pure.clone());
        assert!(db(tone(half(&driven), 900.0) / tone(half(&driven), 300.0)) > -16.0);
        let crushed = through(NONE, only(BITS, [1.0, 0.0, 1.0]), pure);
        let mut levels: Vec<i32> = half(&crushed).iter().map(|v| (v * 300.0).round() as i32).collect();
        levels.sort_unstable();
        levels.dedup();
        assert!(levels.len() < 60, "{} different levels", levels.len());
    }
    #[test]
    fn every_effect_stays_stable_and_dies_away() {
        let full = Fx { amount: 1.0, who: 0, real: 0, pitch: -12.0, size: -12.0, melody: 1.0, rough: 1.0, under: 1.0, breath: 0.5, wobble: 1.0, robot: 1.0, synth: 1.0, metal: 1.0, crowd: 1.0, mask: 1.0 };
        let high = Fx { pitch: 12.0, size: 12.0, ..full };
        let mut loud = Rack(UNITS.each_ref().map(|_| Module { on: true, k: [1.0; 3] }));
        let all = CHARACTERS.map(|(n, f)| (n, f, EMPTY)).into_iter().chain(RACKS.map(|(n, p)| (n, NONE, p)));
        let mut voice = vowel(140.0, 1000.0, 1.0);
        voice.iter_mut().for_each(|v| *v *= 3.0);
        let run = |name: &str, fx, rack, silence: usize| {
            let y = through(fx, rack, voice.iter().copied().chain(std::iter::repeat_n(0.0, 48_000 * silence)).collect());
            assert!(y.iter().all(|v| v.is_finite() && v.abs() < 8.0), "{name} explodes");
            assert!(power(&y[y.len() - 4800..]) < -45.0, "{name} never stops: {}", power(&y[y.len() - 4800..]));
        };
        std::thread::scope(|s| {
            for (name, fx, rack) in all {
                s.spawn(move || run(name, fx, rack, 6));
            }
            s.spawn(move || run("low", full, loud, 14));
            loud.0[REVERB].k[0] = 0.0;
            s.spawn(move || run("high", high, loud, 10));
        });
    }
    /// Choosing another effect must not make anyone reach for the volume.
    #[test]
    fn every_effect_is_as_loud_as_the_voice() {
        // Syllables, with a bright mouth now and then.
        let voice: Vec<f32> = vowel(125.0, 700.0, 4.0).into_iter().zip(vowel(125.0, 2300.0, 4.0)).enumerate().map(|(i, (a, b))| {
            let t = i as f32 / RATE;
            (if (t * 2.0).fract() < 0.5 { a } else { b }) * (PI * (t * 4.0).fract()).sin().powi(2)
        }).collect();
        for (name, fx, rack) in CHARACTERS.map(|(n, f)| (n, f, EMPTY)).into_iter().chain(RACKS.map(|(n, r)| (n, NONE, r))) {
            let change = power(half(&through(fx, rack, voice.clone()))) - power(half(&voice));
            println!("LOUD {name:18} {change:+.1} dB");
            assert!(change.abs() < 4.5, "{name}: {change:+.1} dB");
        }
    }
    #[test]
    fn switching_effects_does_not_click() {
        let x = vowel(150.0, 900.0, 3.0);
        let jump = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        for (name, fx, rack) in [("character", Fx { pitch: -4.0, size: -3.0, ..NONE }, EMPTY), ("room", NONE, RACKS[6].1), ("echo", NONE, RACKS[9].1), ("filter", NONE, RACKS[15].1), ("chorus", NONE, only(CHORUS, [1.0; 3])), ("swirl", NONE, only(SWIRL, [0.5; 3]))] {
            let (mut y, mut chain) = (x.clone(), FxChain::new(NONE, EMPTY));
            for (i, b) in y.chunks_mut(480).enumerate() {
                if i / 50 % 2 == 1 { chain.set(fx, &rack) } else { chain.set(NONE, &EMPTY) }
                chain.run(b);
            }
            assert!(jump(&y) < jump(&x) * 2.0, "{name}: {} {}", jump(&y), jump(&x));
        }
    }
    #[test]
    fn a_rack_from_another_version_still_loads() {
        let short: Rack = serde_json::from_str(r#"[{"on":true,"k":[0.2,0.3,7.0]}]"#).unwrap();
        assert!(short.0[0] == Module { on: true, k: [0.2, 0.3, 1.0] } && short.0[1..] == Rack::default().0[1..]);
        for (_, rack) in RACKS {
            assert!(serde_json::from_str::<Rack>(&serde_json::to_string(&rack).unwrap()).unwrap() == rack);
        }
    }
    #[test]
    fn knobs_read_well() {
        let show = |unit: usize, knob: usize, k| UNITS[unit].knobs[knob].1.text(k);
        assert_eq!([show(TUNE, 1, 1.0 / 12.0), show(BITS, 1, 0.0), show(REVERB, 0, 1.0), show(CHOP, 0, 0.25), show(ECHO, 0, 1.0), show(BITS, 0, 1.0)], ["Do", "16,0 kHz", "8,0 s", "7,0 Hz", "900 ms", "2 bits"]);
        assert!(UNITS.iter().all(|u| u.what.chars().count() < 32));
    }

    /// Prints cost and loudness, and writes the result next to the recording.
    #[test]
    #[ignore = "needs VELOURS_WAV, a mono 48 kHz f32 file"]
    fn recording_through_every_effect() {
        let path = std::env::var("VELOURS_WAV").unwrap();
        let mut x = read(&path);
        let mut chain = Chain::new(PRESETS[0].1);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        for (name, fx, rack) in CHARACTERS.map(|(n, f)| (n, f, EMPTY)).into_iter().chain(RACKS.map(|(n, r)| (n, NONE, r))) {
            let (mut y, mut chain, mut limiter) = (x.clone(), FxChain::new(fx, rack), Limiter::new());
            let start = std::time::Instant::now();
            y.chunks_mut(480).for_each(|b| chain.run(b));
            let cost = start.elapsed().as_secs_f32() / (x.len() as f32 / RATE) * 100.0;
            let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
            let mut frames: Vec<_> = y.iter().map(|v| [*v; 2]).collect();
            frames.chunks_mut(480).for_each(|b| limiter.run(b));
            println!("FX {name:18} {cost:.2}% of a core, {:+.1} dB against no effect, peak {peak:.2}", power(&y) - power(&x));
            std::fs::write(format!("{path}.fx-{name}"), frames.iter().flat_map(|v| v[0].to_le_bytes()).collect::<Vec<_>>()).unwrap();
        }
    }
}
