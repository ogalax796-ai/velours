//! Turns a voice into another one. The voice is cut at each beat of the vocal cords, and rebuilt
//! beat by beat (PSOLA): how often they follow each other gives the note, how fast each one is
//! played gives the size of the throat. The two are independent, unlike a tape played faster.
//! Several voices can be rebuilt from the same beats: a double, a choir in tune, a crowd.
use crate::dsp::{Biquad, Even, RATE};
use crate::fx::Fx;
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

/// Finds which note is being sung, a hundred times a second.
pub struct Note {
    low: Biquad,
    /// 40 ms at 12 kHz: enough for the lowest voices.
    heard: [f32; Self::SIZE],
    fresh: usize,
    skip: usize,
    singing: bool,
}

impl Note {
    const SIZE: usize = 480;
    const STEP: usize = 120;
    const LAGS: std::ops::RangeInclusive<usize> = 24..=172;

    pub fn new() -> Self {
        Note { low: Biquad::low_pass(1000.0), heard: [0.0; Self::SIZE], fresh: 0, skip: 0, singing: false }
    }
    /// Every 10 ms, the note in semitones (69 is the A of a tuning fork), or that there is none.
    pub fn run(&mut self, x: f32) -> Option<Option<f32>> {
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
        self.singing = note.is_some();
        self.fresh = 0;
        self.heard.copy_within(Self::STEP.., 0);
        Some(note)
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
        // A hiss or an S has no note. A note that has begun is allowed to fade.
        if best < if self.singing { 0.55 } else { 0.7 } {
            return None;
        }
        // The first strong repeat: later ones are the same note counted twice.
        let lag = Self::LAGS.clone().find(|&l| alike[l] > 0.9 * best && alike[l] >= alike[l - 1] && alike[l] >= alike[l + 1])?;
        let (a, b, c) = (alike[lag - 1], alike[lag], alike[lag + 1]);
        let between = 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-6);
        Some(note_of(4.0 * (lag as f32 + between)))
    }
}

/// From a period in samples to a note in semitones, and back.
fn note_of(period: f32) -> f32 {
    69.0 + 12.0 * (RATE / period / 440.0).log2()
}
pub fn period_of(note: f32) -> f32 {
    RATE / (440.0 * 2f32.powf((note - 69.0) / 12.0))
}

fn in_key(note: i32, key: usize) -> bool {
    key == 0 || [0, 2, 4, 5, 7, 9, 11].contains(&(note - (key as i32 - 1)).rem_euclid(12))
}
/// The closest allowed note, holding on to the previous one so that it does not flutter between two.
fn nearest(note: f32, key: usize, previous: i32) -> i32 {
    let middle = note.round() as i32;
    let far = |n: i32| (note - n as f32).abs() - if n == previous { 0.3 } else { 0.0 };
    (middle - 2..=middle + 2).filter(|&n| in_key(n, key)).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(middle)
}
/// A second voice `steps` notes of the scale higher, as a choir would sing it.
fn above(note: f32, steps: usize, key: usize) -> f32 {
    if key == 0 {
        return [0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 11.0, 12.0][steps];
    }
    let from = nearest(note, key, i32::MIN);
    ((from + 1..).filter(|n| in_key(*n, key)).nth(steps - 1).unwrap() - from) as f32
}

/// What to do with the voice: the character, and the two effects that need to know the note.
#[derive(Clone, Copy)]
pub struct Plan {
    pub fx: Fx,
    /// Strength, key (0: every note, 1..=12: C major, C# major...) and vibrato.
    pub tune: Option<[f32; 3]>,
    /// Which voices, how loud, how far behind.
    pub harmony: Option<[f32; 3]>,
    pub key: usize,
}

/// One beat of the vocal cords in the recording. Breath and consonants get regular ones.
#[derive(Clone, Copy)]
struct Beat {
    at: f64,
    period: f32,
    voiced: bool,
}

/// One of the voices rebuilt from the same beats.
#[derive(Clone, Copy, Default)]
pub struct Layer {
    pub amp: f32,
    /// How much of the consonants it says.
    pub words: f32,
    pub shift: f32,
    pub size: f32,
    pub late: f32,
}

/// Who speaks, and which note they are asked to hold.
pub struct Singer {
    target: i32,
    correction: f32,
    /// How long the same note has been held, in seconds.
    held: f32,
    /// Average note of the speaker, and how many times it was heard.
    pub usual: f32,
    known: f32,
    /// How many times count.
    memory: f32,
}

impl Singer {
    pub fn new(memory: f32) -> Self {
        Singer { target: 0, correction: 0.0, held: 0.0, usual: 50.0, known: 0.0, memory }
    }
    pub fn learn(&mut self, sung: f32) {
        // Quick over the first words, then slowly.
        self.known = (self.known + 1.0).min(self.memory);
        self.usual += (sung - self.usual) / self.known;
    }
    /// The note that was sung must become this one. `home`: the usual note of the new voice.
    pub fn aim(&mut self, plan: &Plan, sung: f32, home: f32, seconds: f32) -> f32 {
        // Flat as a machine, as it was, or livelier.
        let mut note = home + (sung - self.usual) * (1.0 + plan.fx.melody);
        if let Some([force, _, vibrato]) = plan.tune {
            let target = nearest(note, plan.key, self.target);
            self.held = if target == self.target { self.held + seconds } else { 0.0 };
            self.target = target;
            // A slow correction sounds natural. An instant one holds the note perfectly flat and
            // jumps to the next: the famous sound.
            let slow = 0.11 * (1.0 - force);
            let step = if slow < 1e-3 { 1.0 } else { 1.0 - (-seconds / slow).exp() };
            self.correction += (target as f32 - note - self.correction) * step;
            note += self.correction * (force * 2.0).min(1.0);
            // Singers let a held note settle before they make it sway.
            note += 0.5 * vibrato * ((self.held - 0.2) * 3.0).clamp(0.0, 1.0) * (TAU * 5.6 * self.held).sin();
        }
        // A robot never leaves its note: A2 for low voices, A3 for high ones.
        let flat = if home > 52.0 { 57.0 } else { 45.0 };
        note + (flat - note) * plan.fx.robot
    }
}

/// What a transformed voice still needs: chest for the double, air for the breath, grit for the growl.
pub struct Finish {
    even: Even,
    airy: Biquad,
    chest: Biquad,
}

impl Finish {
    pub fn new() -> Self {
        Finish { even: Even::default(), airy: Biquad::high_pass(420.0), chest: Biquad::shelf(170.0, 7.0, false) }
    }
    /// `dry` is the voice that `y` was made from.
    pub fn run(&mut self, mut y: f32, dry: f32, fx: &Fx) -> f32 {
        let (chest, airy) = (self.chest.run(y), self.airy.run(y));
        y += (chest - y) * fx.under + (airy - y) * fx.breath;
        if fx.rough > 0.0 {
            let hot = (1.0 + 2.5 * fx.rough) / (3.0 * self.even.loud()[1]).max(1e-4);
            y += ((y * hot).tanh() / hot * 1.4 - y) * fx.rough * 0.8;
        }
        y * self.even.run(dry, y)
    }
}

pub struct Morph {
    heard: Vec<f32>,
    out: Vec<f32>,
    /// Samples received so far.
    n: usize,
    note: Note,
    /// The last period found, if the voice is singing.
    period: Option<f32>,
    beats: VecDeque<Beat>,
    /// When the next beat of each layer falls.
    next: [f64; Self::LAYERS],
    count: [u32; Self::LAYERS],
    singer: Singer,
    /// The note that came in and the one that goes out, while there is one.
    pub notes: Option<[f32; 2]>,
    seed: u32,
    finish: Finish,
}

impl Morph {
    const SIZE: usize = 16_384;
    /// 40 ms: two beats of the lowest voices, needed before and after the one being rebuilt.
    pub const DELAY: usize = 1920;
    /// Length of the slices where there is no note.
    const SLICE: f32 = 240.0;
    /// The voice, its double an octave lower, three singers, three other people, the breath.
    pub const LAYERS: usize = 9;
    pub const BREATH: usize = 8;
    /// The other people of the crowd: note, throat, how late in samples, how loud.
    const CROWD: [[f32; 4]; 3] = [[-3.4, -2.4, 620.0, 0.8], [2.7, 1.7, 1150.0, 0.75], [5.6, 3.4, 1700.0, 0.6]];

    pub fn new() -> Self {
        Morph {
            heard: vec![0.0; Self::SIZE],
            out: vec![0.0; Self::SIZE],
            // Room to look back from the very start.
            n: Self::SIZE,
            note: Note::new(),
            period: None,
            beats: VecDeque::from([Beat { at: Self::SIZE as f64 - 4800.0, period: Self::SLICE, voiced: false }]),
            next: [Self::SIZE as f64; Self::LAYERS],
            count: [0; Self::LAYERS],
            singer: Singer::new(250.0),
            notes: None,
            seed: 1,
            finish: Finish::new(),
        }
    }

    /// Between -1 and 1.
    fn chance(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 16) as f32 / 32_768.0 - 1.0
    }

    /// Cuts what has been heard, up to where the next beat can be seen whole.
    fn listen(&mut self) {
        loop {
            let last = *self.beats.back().unwrap();
            let period = self.period.unwrap_or(Self::SLICE);
            if last.at + 1.75 * period as f64 + 8.0 > self.n as f64 {
                return;
            }
            let beat = match self.period {
                None => Beat { at: last.at + period as f64, period, voiced: false },
                Some(_) if !last.voiced => {
                    // The first beat goes where the voice is strongest, the others follow it.
                    let from = last.at as usize + (period * 0.35) as usize;
                    let loud = |i: usize| (0..9).map(|k| self.sample(i + 4 - k)).sum::<f32>().abs();
                    let at = (from..from + period as usize).max_by(|a, b| loud(*a).total_cmp(&loud(*b))).unwrap();
                    Beat { at: at as f64, period, voiced: true }
                }
                Some(_) => {
                    let lag = self.lag(last.at.round() as usize, period);
                    Beat { at: last.at + lag as f64, period: lag, voiced: true }
                }
            };
            self.beats.push_back(beat);
            if self.beats.len() > 160 {
                self.beats.pop_front();
            }
        }
    }
    fn sample(&self, i: usize) -> f32 {
        self.heard[i & (Self::SIZE - 1)]
    }
    /// The exact distance to the next beat: where the voice best repeats itself.
    fn lag(&self, from: usize, period: f32) -> f32 {
        let half = (period * 0.5) as usize;
        let alike = |lag: usize| {
            let (mut dot, mut energy) = (0.0, 1e-9);
            for k in (0..2 * half).step_by(2) {
                let (a, b) = (self.sample(from + k - half), self.sample(from + lag + k - half));
                dot += a * b;
                energy += b * b;
            }
            dot / f32::sqrt(energy)
        };
        let reach = (period * 0.2) as usize;
        let first = period as usize - reach;
        let found: Vec<f32> = (first..=first + 2 * reach).map(alike).collect();
        let best = (1..found.len() - 1).max_by(|a, b| found[*a].total_cmp(&found[*b])).unwrap();
        let (a, b, c) = (found[best - 1], found[best], found[best + 1]);
        let between = if b >= a && b >= c { 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-9) } else { 0.0 };
        (first + best) as f32 + between
    }

    /// Adds one beat to the sound going out. `size` is the speed at which it is played, `width`
    /// how much of it is kept, in periods.
    fn place(&mut self, beat: Beat, at: f64, size: f32, width: f32, amp: f32) {
        // Between two samples, along a smooth curve.
        let read = |x: f64| {
            let (i, t) = (x as usize, x.fract() as f32);
            let [a, b, c, d] = [i - 1, i, i + 1, i + 2].map(|i| self.heard[i & (Self::SIZE - 1)]);
            b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
        };
        let half = (width * beat.period / size).min(Self::DELAY as f32 - 1.5 * beat.period);
        for i in (at - half as f64).ceil() as usize..=(at + half as f64) as usize {
            let k = (i as f64 - at) as f32;
            let x = read(beat.at + (k * size) as f64);
            self.out[i & (Self::SIZE - 1)] += amp * (0.5 + 0.5 * (PI * k / half).cos()) * x;
        }
    }

    pub fn layers(plan: &Plan, sung: f32) -> [Layer; Self::LAYERS] {
        let (fx, mut all) = (&plan.fx, [Layer::default(); Self::LAYERS]);
        let said = 1.0 - fx.breath;
        all[0] = Layer { amp: said, words: 1.0, ..all[0] };
        all[1] = Layer { amp: fx.under * 0.9 * said, shift: -12.0, size: -1.8, ..all[1] };
        all[Self::BREATH].amp = fx.breath;
        if let Some([which, loud, late]) = plan.harmony {
            let (third, fifth) = (above(sung, 2, plan.key), above(sung, 4, plan.key));
            let voices: [Option<f32>; 3] = match (which * 5.0).round() as usize {
                0 => [Some(-12.0), None, None],
                1 => [Some(fifth - 12.0), None, None],
                2 => [Some(third), None, None],
                3 => [Some(fifth), None, None],
                4 => [Some(12.0), None, None],
                _ => [Some(third), Some(fifth), Some(-12.0)],
            };
            for (i, shift) in voices.into_iter().enumerate() {
                if let Some(shift) = shift {
                    let amp = loud * if voices[1].is_some() { 0.75 } else { 1.0 };
                    // Each of them is somebody else.
                    all[2 + i] = Layer { amp, words: 0.3 * amp, shift, size: [0.8, -0.7, -1.2][i], late: late * [900.0, 1500.0, 500.0][i] };
                }
            }
        }
        for (layer, [shift, size, late, amp]) in all[5..].iter_mut().zip(Self::CROWD) {
            *layer = Layer { amp: amp * fx.crowd, words: amp * fx.crowd, shift, size, late };
        }
        all
    }

    /// Rebuilds the voice for the time to come.
    fn speak(&mut self, plan: &Plan) {
        let fx = plan.fx;
        let layers = Self::layers(plan, self.notes.map_or(self.singer.usual, |n| n[1]));
        for (which, layer) in layers.into_iter().enumerate() {
            loop {
                let at = self.next[which];
                if layer.amp <= 0.0 && which != 0 {
                    self.next[which] = self.n as f64;
                    break;
                }
                let heard = at - Self::DELAY as f64 - layer.late as f64;
                let i = self.beats.partition_point(|b| b.at < heard).clamp(1, self.beats.len() - 1);
                let (before, after) = (self.beats[i - 1], self.beats[i]);
                let near = if heard - before.at < after.at - heard { before } else { after };
                if at - (Self::DELAY as f64 - 1.5 * near.period as f64) > self.n as f64 {
                    break;
                }
                let time = (at / RATE as f64 % 1000.0) as f32;
                let wave = |hz: f32, from: f32| (TAU * (time * hz + from)).sin();
                let [pitch, size] = fx.fitted(self.singer.usual);
                let size = size + layer.size + fx.wobble * 2.6 * wave(3.3, 0.2);
                self.count[which] = self.count[which].wrapping_add(1);
                if !near.voiced {
                    // Consonants keep their own sound, only half as much moved: they stay clear.
                    if layer.words > 0.0 {
                        self.place(near, at, 2f32.powf(size / 24.0), 1.0, layer.words);
                    }
                    self.next[which] = at + near.period as f64;
                    if which == 0 {
                        self.notes = None;
                    }
                    continue;
                }
                let speed = 2f32.powf(size / 12.0);
                if which == Self::BREATH {
                    // Slivers thrown at random, upside down or not: the note is gone, the mouth remains.
                    let (sign, jump) = (self.chance().signum(), 0.3 + 0.14 * self.chance());
                    self.place(near, at, speed, 0.55, sign * layer.amp);
                    self.next[which] = at + (near.period * jump) as f64;
                    continue;
                }
                let sung = note_of(near.period);
                let base = if which == 0 {
                    self.singer.learn(sung);
                    let aimed = self.singer.aim(plan, sung, self.singer.usual, near.period / RATE);
                    self.notes = Some([sung, aimed]);
                    aimed
                } else {
                    self.notes.map_or(sung, |n| n[1])
                };
                // Nobody in a crowd or a choir holds quite the same note.
                let own = if which > 1 { 0.18 * wave(0.7 + 0.31 * which as f32, 0.37 * which as f32) } else { 0.0 };
                let note = base + layer.shift + own + pitch + fx.wobble * 0.9 * wave(5.6, 0.0);
                let period = period_of(note.clamp(24.0, 88.0));
                // A growl: one beat out of two is weak, and none is quite on time.
                let weak = if self.count[which] % 2 == 1 { 1.0 - 0.7 * fx.rough } else { 1.0 };
                let amp = weak * (1.0 + 0.25 * fx.rough * self.chance());
                let late = 0.045 * fx.rough * self.chance() * period;
                if layer.amp > 0.0 {
                    let crowd = (period * speed / near.period).sqrt().clamp(0.4, 1.6);
                    let (at, amp) = (at + late as f64, amp * layer.amp * crowd);
                    // Halfway between two beats, a little of both: the same one twice would buzz.
                    let t = ((heard - before.at) / (after.at - before.at)) as f32;
                    if before.voiced && after.voiced && (0.15..0.85).contains(&t) {
                        self.place(before, at, speed, 1.0, amp * (1.0 - t));
                        self.place(after, at, speed, 1.0, amp * t);
                    } else {
                        self.place(near, at, speed, 1.0, amp);
                    }
                }
                self.next[which] = at + period as f64;
            }
        }
    }

    /// Takes a sample in, gives back the one from 40 ms ago, transformed.
    pub fn run(&mut self, x: f32, plan: &Plan) -> f32 {
        self.n += 1;
        self.heard[self.n & (Self::SIZE - 1)] = x;
        if let Some(note) = self.note.run(x) {
            self.period = note.map(period_of);
        }
        if self.n % 16 == 0 {
            self.listen();
            self.speak(plan);
        }
        let y = std::mem::take(&mut self.out[(self.n - 32) & (Self::SIZE - 1)]);
        let dry = self.sample(self.n - Self::DELAY - 32);
        self.finish.run(y, dry, &plan.fx)
    }
}
