//! Voice effects. Mono, 48 kHz, no allocation while running.
use nnnoiseless::DenoiseState;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f32::consts::TAU;

pub const RATE: f32 = 48_000.0;
pub type Frame = [f32; 2];

/// Everything is 0..1 except `pitch`, in semitones.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub on: bool,
    pub bass: f32,
    pub warmth: f32,
    pub clarity: f32,
    pub steady: f32,
    pub pitch: f32,
    /// Automatic level and tone, learned from the voice itself.
    pub studio: f32,
    pub soft_s: f32,
    /// How much of the background noise the AI removes.
    pub clean: f32,
}

impl Default for Voice {
    fn default() -> Self {
        PRESETS[0].1
    }
}

const fn preset(tone: [f32; 4], pitch: f32, [studio, soft_s, clean]: [f32; 3]) -> Voice {
    let [bass, warmth, clarity, steady] = tone;
    Voice { on: true, bass, warmth, clarity, steady, pitch, studio, soft_s, clean }
}

pub const PRESETS: [(&str, Voice); 10] = [
    ("Studio", preset([0.45, 0.4, 0.45, 0.65], 0.0, [1.0, 0.7, 1.0])),
    ("Podcast", preset([0.7, 0.6, 0.35, 0.75], 0.0, [0.9, 0.7, 1.0])),
    ("Radio", preset([0.9, 0.7, 0.7, 1.0], -1.0, [0.8, 1.0, 1.0])),
    ("Stream", preset([0.45, 0.35, 0.75, 0.85], 0.0, [0.9, 0.9, 1.0])),
    ("Jeu", preset([0.0, 0.1, 0.9, 1.0], 0.0, [0.7, 1.0, 1.0])),
    ("Naturelle", preset([0.15, 0.1, 0.2, 0.3], 0.0, [0.5, 0.4, 0.8])),
    ("Chaude", preset([0.65, 0.9, 0.2, 0.6], 0.0, [0.6, 0.6, 1.0])),
    ("Grave", preset([0.9, 0.5, 0.35, 0.7], -3.0, [0.6, 0.6, 1.0])),
    ("Claire", preset([0.05, 0.1, 1.0, 0.65], 0.0, [0.6, 1.0, 1.0])),
    ("Douce", preset([0.6, 0.7, 0.05, 0.8], -0.5, [0.8, 1.0, 1.0])),
];

impl Voice {
    /// Shared by the sound and by the curve on screen, so the drawing never lies.
    pub fn filters(&self) -> [Biquad; 6] {
        [
            Biquad::high_pass(60.0),
            // High enough to be heard on a phone or a laptop, which play almost nothing below 150 Hz.
            Biquad::shelf(210.0, self.bass * 16.0, false),
            Biquad::peak(280.0, 0.8, self.warmth * 6.0),
            Biquad::peak(450.0, 1.0, self.clarity * -5.0),
            Biquad::peak(3500.0, 0.8, self.clarity * 10.0),
            Biquad::shelf(9000.0, self.clarity * 9.0, true),
        ]
    }
}

/// The sound of the PC in the headset. Tones go from -1 to 1, the rest from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ear {
    pub on: bool,
    pub bass: f32,
    pub mids: f32,
    pub speech: f32,
    pub treble: f32,
    pub width: f32,
    pub steady: f32,
}

impl Default for Ear {
    fn default() -> Self {
        Ear { on: false, ..EAR_PRESETS[1].1 }
    }
}

const fn ear([bass, mids, speech, treble]: [f32; 4], width: f32, steady: f32) -> Ear {
    Ear { on: true, bass, mids, speech, treble, width, steady }
}

pub const EAR_PRESETS: [(&str, Ear); 10] = [
    ("Neutre", ear([0.0, 0.0, 0.0, 0.0], 0.0, 0.0)),
    ("Musique", ear([0.4, -0.2, 0.1, 0.4], 0.3, 0.1)),
    ("Basses +", ear([0.8, -0.1, 0.0, 0.1], 0.1, 0.1)),
    ("Rap", ear([1.0, -0.2, 0.3, 0.3], 0.2, 0.2)),
    ("Rock", ear([0.45, -0.3, 0.35, 0.5], 0.3, 0.1)),
    ("Jeu", ear([-0.2, 0.0, 0.6, 0.5], 0.5, 0.5)),
    ("Film", ear([0.5, 0.0, 0.4, 0.2], 0.7, 0.5)),
    ("Voix claires", ear([-0.4, 0.1, 0.8, 0.2], 0.0, 0.6)),
    ("Nuit", ear([-0.2, 0.0, 0.3, -0.2], 0.0, 1.0)),
    ("Doux", ear([0.3, 0.1, -0.3, -0.5], 0.1, 0.2)),
];

impl Ear {
    /// Mids and highs. The bass has its own path, see `Bass`.
    fn filters(&self) -> [Biquad; 3] {
        [
            Biquad::peak(900.0, 0.6, self.mids * 9.0),
            Biquad::peak(2800.0, 0.9, self.speech * 11.0),
            Biquad::shelf(7500.0, self.treble * 14.0, true),
        ]
    }
    fn bass_gain(&self) -> f32 {
        gain(self.bass * 18.0)
    }
    /// What the user sees on the curve.
    pub fn response_db(&self, freq: f32) -> f32 {
        let x = (freq / Bass::CROSS).powi(4);
        db((self.bass_gain() + x) / (1.0 + x)) + self.filters().iter().map(|b| b.response_db(freq)).sum::<f32>()
    }
}

pub fn db(gain: f32) -> f32 {
    20.0 * gain.max(1e-6).log10()
}
pub fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}
pub fn smoothing(ms: f32) -> f32 {
    1.0 - (-1000.0 / (ms * RATE)).exp()
}

/// RBJ cookbook filter.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Biquad { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], z: [0.0; 2] }
    }
    pub fn high_pass(freq: f32) -> Self {
        let (s, c) = (TAU * freq / RATE).sin_cos();
        let alpha = s * std::f32::consts::FRAC_1_SQRT_2;
        let k = (1.0 + c) / 2.0;
        Self::new([k, -2.0 * k, k], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }
    pub fn low_pass(freq: f32) -> Self {
        let (s, c) = (TAU * freq / RATE).sin_cos();
        let alpha = s * std::f32::consts::FRAC_1_SQRT_2;
        let k = (1.0 - c) / 2.0;
        Self::new([k, 2.0 * k, k], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }
    fn band_pass(freq: f32, q: f32) -> Self {
        let (s, c) = (TAU * freq / RATE).sin_cos();
        let alpha = s / (2.0 * q);
        Self::new([alpha, 0.0, -alpha], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }
    fn peak(freq: f32, q: f32, db: f32) -> Self {
        let (s, c) = (TAU * freq / RATE).sin_cos();
        let (a, alpha) = (gain(db / 2.0), s / (2.0 * q));
        Self::new(
            [1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a],
            [1.0 + alpha / a, -2.0 * c, 1.0 - alpha / a],
        )
    }
    pub fn shelf(freq: f32, db: f32, high: bool) -> Self {
        let (s, c) = (TAU * freq / RATE).sin_cos();
        let a = gain(db / 2.0);
        let beta = a.sqrt() * s * std::f32::consts::SQRT_2;
        // A high shelf is the low shelf mirrored around the centre frequency.
        let c = if high { -c } else { c };
        let sign = if high { -1.0 } else { 1.0 };
        let (p, m) = (a + 1.0, a - 1.0);
        Self::new(
            [a * (p - m * c + beta), sign * 2.0 * a * (m - p * c), a * (p - m * c - beta)],
            [p + m * c + beta, sign * -2.0 * (m + p * c), p + m * c - beta],
        )
    }
    /// Changes the filter without restarting it, which would click.
    fn retune(&mut self, new: Biquad) {
        *self = Biquad { z: self.z, ..new };
    }
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
    pub fn response_db(&self, freq: f32) -> f32 {
        let w = TAU * freq / RATE;
        let mag = |c0: f32, c1: f32, c2: f32| {
            let re = c0 + c1 * w.cos() + c2 * (2.0 * w).cos();
            let im = c1 * w.sin() + c2 * (2.0 * w).sin();
            re.hypot(im)
        };
        db(mag(self.b[0], self.b[1], self.b[2]) / mag(1.0, self.a[0], self.a[1]))
    }
}

/// Reads a delay line faster or slower than it is written. When the delay runs out of range it
/// jumps by the lag where the voice best repeats itself, so the splice falls on a pitch period.
pub struct Pitch {
    buf: Vec<f32>,
    write: usize,
    delay: f32,
    old_delay: f32,
    fade: usize,
}

impl Pitch {
    const SIZE: usize = 8192;
    const FADE: usize = 256;
    const LAGS: std::ops::Range<usize> = 160..960;

    pub fn new() -> Self {
        Pitch { buf: vec![0.0; Self::SIZE], write: 0, delay: 600.0, old_delay: 0.0, fade: 0 }
    }
    fn at(&self, delay: f32) -> f32 {
        let whole = delay as usize;
        let t = delay - whole as f32;
        let s = |d: usize| self.buf[(self.write + Self::SIZE - d) % Self::SIZE];
        s(whole) * (1.0 - t) + s(whole + 1) * t
    }
    fn best_lag(&self, forward: bool) -> f32 {
        let s = |d: usize| self.buf[(self.write + Self::SIZE - d) % Self::SIZE];
        let here = self.delay as usize;
        let score = |lag: usize| {
            let there = if forward { here - lag } else { here + lag };
            let (mut dot, mut energy) = (0.0, 1e-9);
            for k in (0..720).step_by(3) {
                let (a, b) = (s(here + k), s(there + k));
                dot += a * b;
                energy += b * b;
            }
            dot / f32::sqrt(energy)
        };
        Self::LAGS.map(|l| (score(l), l)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1 as f32
    }
    pub fn run(&mut self, x: f32, ratio: f32) -> f32 {
        self.write = (self.write + 1) % Self::SIZE;
        self.buf[self.write] = x;
        let drift = 1.0 - ratio;
        self.delay += drift;
        self.old_delay += drift;
        if self.fade == 0 {
            let jump = if self.delay > 1200.0 {
                -self.best_lag(true)
            } else if self.delay < 160.0 {
                self.best_lag(false)
            } else {
                0.0
            };
            if jump != 0.0 {
                self.old_delay = self.delay;
                self.delay += jump;
                self.fade = Self::FADE;
            }
        }
        let new = self.at(self.delay);
        if self.fade == 0 {
            return new;
        }
        self.fade -= 1;
        let t = self.fade as f32 / Self::FADE as f32;
        new * (1.0 - t) + self.at(self.old_delay.max(0.0)) * t
    }
}

/// Removes background noise with RNNoise, a small neural network that runs on the processor.
struct Cleaner {
    ai: Box<DenoiseState<'static>>,
    /// The network leaves a good part of a keyboard, but never takes it for a voice: between the
    /// words, the way closes. Frames it still stays open, and how far it is open.
    held: u32,
    open: f32,
    input: Vec<f32>,
    /// The network answers one frame late; the untouched voice is delayed to match.
    previous: [f32; Self::FRAME],
    ready: VecDeque<f32>,
}

impl Cleaner {
    const FRAME: usize = DenoiseState::FRAME_SIZE;
    const SPEECH: f32 = 0.3;
    /// 180 ms after the last sound of speech, so that the end of a word is never cut.
    const HOLD: u32 = 18;

    fn new() -> Self {
        Cleaner { ai: DenoiseState::new(), held: 0, open: 0.0, input: vec![], previous: [0.0; Self::FRAME], ready: VecDeque::new() }
    }
    /// `heard` receives each cleaned frame and how likely it is to be speech, 0..1.
    fn run(&mut self, block: &mut [f32], amount: f32, mut heard: impl FnMut(&[f32], f32)) {
        // Squared, so that the slider feels even: 80 % leaves 28 dB less noise, not 14.
        let dry_part = (1.0 - amount).powi(2);
        // The network expects 16-bit sized samples.
        self.input.extend(block.iter().map(|x| x * 32768.0));
        while self.input.len() >= Self::FRAME {
            let mut frame = [0.0; Self::FRAME];
            let speech = self.ai.process_frame(&mut frame, &self.input[..Self::FRAME]);
            // `speech` is about the coming frame: that is enough notice to open before a word.
            self.held = if speech > Self::SPEECH { Self::HOLD } else { self.held.saturating_sub(1) };
            let wanted = (self.held > 0) as u8 as f32;
            let glide = smoothing(if wanted > self.open { 2.5 } else { 25.0 });
            for (out, dry) in frame.iter_mut().zip(&self.previous) {
                self.open += (wanted - self.open) * glide;
                *out = (*out * self.open * (1.0 - dry_part) + dry * dry_part) / 32768.0;
            }
            self.previous.copy_from_slice(&self.input[..Self::FRAME]);
            self.input.drain(..Self::FRAME);
            heard(&frame, speech);
            self.ready.extend(frame);
        }
        // Blocks that are not whole frames cost a little delay, once.
        for _ in self.ready.len()..block.len() {
            self.ready.push_front(0.0);
        }
        let ready = self.ready.drain(..block.len());
        block.iter_mut().zip(ready).for_each(|(x, y)| *x = y);
    }
}

/// Listens to the voice and works out what brings it to a studio level and balance.
struct Auto {
    ears: [Biquad; 5],
    /// Level of each band relative to 1 kHz in a well-balanced voice, dB.
    wanted: [f32; 5],
    power: [f32; 5],
    loudness: f32,
    frames: f32,
    pub level_db: f32,
    pub tone_db: [f32; 4],
}

/// Average speech spectrum by third of octave, 100 Hz to 12.5 kHz (Byrne et al., 1994).
const SPEECH: [f32; 22] = [
    54.4, 57.7, 56.8, 60.2, 60.3, 59.0, 62.1, 62.1, 60.5, 56.8, 53.7, 53.0, 52.0, 48.7, 48.1, 46.8, 45.6, 44.5, 44.3,
    43.7, 43.4, 41.3,
];

/// The four corrections `Auto` can make. The screen uses it too, to draw them.
pub fn auto_eq([low, mud, presence, air]: [f32; 4]) -> [Biquad; 4] {
    [
        Biquad::shelf(170.0, low, false),
        Biquad::peak(380.0, 0.9, mud),
        Biquad::peak(3200.0, 0.8, presence),
        Biquad::shelf(7500.0, air, true),
    ]
}

impl Auto {
    const LOUDNESS: f32 = -20.0;

    fn new() -> Self {
        let ears = [1000.0, 130.0, 380.0, 3200.0, 8000.0].map(|f| Biquad::band_pass(f, 1.0));
        let through = |ear: &Biquad| {
            let power = SPEECH.iter().enumerate().map(|(i, db)| {
                let freq = 100.0 * 2f32.powf(i as f32 / 3.0);
                10f32.powf((db + ear.response_db(freq)) / 10.0)
            });
            10.0 * power.sum::<f32>().log10()
        };
        let mid = through(&ears[0]);
        // A studio voice is a touch leaner in the low mids and more present than the average one.
        let taste = [0.0, 0.0, -1.5, 2.5, 1.5];
        let wanted = std::array::from_fn(|i| through(&ears[i]) - mid + taste[i]);
        Auto { ears, wanted, power: [0.0; 5], loudness: 0.0, frames: 0.0, level_db: 0.0, tone_db: [0.0; 4] }
    }
    fn hear(&mut self, frame: &[f32], speech: f32) {
        let mean = |sum: f32| sum / frame.len() as f32;
        let bands: [f32; 5] = std::array::from_fn(|i| {
            let ear = &mut self.ears[i];
            mean(frame.iter().map(|x| ear.run(*x).powi(2)).sum())
        });
        let loud = mean(frame.iter().map(|x| x * x).sum());
        // Learn from speech only, never from silence or typing.
        if speech < 0.8 || loud < 1e-7 {
            return;
        }
        // Quick over the first words, then slowly: about 4 seconds of speech.
        self.frames = (self.frames + 1.0).min(400.0);
        let k = 1.0 / self.frames;
        self.loudness += (loud - self.loudness) * k;
        self.power.iter_mut().zip(bands).for_each(|(p, b)| *p += (b - *p) * k);
        if self.frames < 20.0 {
            return;
        }
        let db = |p: f32| 10.0 * p.max(1e-12).log10();
        self.level_db = (Self::LOUDNESS - db(self.loudness)).clamp(-12.0, 18.0);
        for i in 0..4 {
            let has = db(self.power[i + 1]) - db(self.power[0]);
            self.tone_db[i] = (self.wanted[i + 1] - has).clamp(-9.0, 9.0);
        }
    }
}

/// The whole voice chain: rumble filter, noise removal, automatic level and tone, pitch, tone,
/// soft S, warmth, levelling.
pub struct Chain {
    voice: Voice,
    eq: [Biquad; 6],
    cleaner: Cleaner,
    auto: Auto,
    auto_eq: [Biquad; 4],
    /// Corrections in use. They glide towards what `auto` asks for.
    pub tone_db: [f32; 4],
    level_db: f32,
    pitch: Pitch,
    s_ear: Biquad,
    s_low: f32,
    s_env: [f32; 2],
    level: Leveller,
}

impl Chain {
    pub fn new(voice: Voice) -> Self {
        Chain {
            voice,
            eq: voice.filters(),
            cleaner: Cleaner::new(),
            auto: Auto::new(),
            auto_eq: auto_eq([0.0; 4]),
            tone_db: [0.0; 4],
            level_db: 0.0,
            pitch: Pitch::new(),
            s_ear: Biquad::high_pass(4500.0),
            s_low: 0.0,
            s_env: [0.0; 2],
            level: Leveller::default(),
        }
    }
    pub fn set(&mut self, voice: Voice) {
        if voice != self.voice {
            self.voice = voice;
            self.eq.iter_mut().zip(voice.filters()).for_each(|(f, new)| f.retune(new));
        }
    }
    pub fn run(&mut self, block: &mut [f32]) {
        let v = self.voice;
        if !v.on {
            self.tone_db = [0.0; 4];
            return;
        }
        block.iter_mut().for_each(|x| *x = self.eq[0].run(*x));
        if v.clean > 0.0 || v.studio > 0.0 {
            self.cleaner.run(block, v.clean, |frame, speech| self.auto.hear(frame, speech));
        }

        let old_level = self.level_db;
        self.level_db += (self.auto.level_db * v.studio - self.level_db) * 0.03;
        for (now, wanted) in self.tone_db.iter_mut().zip(self.auto.tone_db) {
            *now += (wanted * v.studio - *now) * 0.03;
        }
        self.auto_eq.iter_mut().zip(auto_eq(self.tone_db)).for_each(|(f, new)| f.retune(new));
        let (mut level, step) = (gain(old_level), (gain(self.level_db) - gain(old_level)) / block.len() as f32);

        let ratio = 2f32.powf(v.pitch / 12.0);
        let s_split = 1.0 - (-TAU * 4000.0 / RATE).exp();
        let (s_attack, s_release) = (smoothing(1.0), smoothing(40.0));
        let steady = Steady::new(v.steady);
        // Off centre, so that it adds the even harmonics of a tube rather than a harsh buzz.
        let (drive, bias) = (1.0 + 2.0 * v.warmth, 0.25f32);
        let (rest, slope) = (bias.tanh(), 1.0 - bias.tanh().powi(2));

        for s in block.iter_mut() {
            level += step;
            let mut x = *s * level;
            if v.studio > 0.0 {
                for f in &mut self.auto_eq {
                    x = f.run(x);
                }
            }
            if v.pitch != 0.0 {
                x = self.pitch.run(x, ratio);
            }
            for f in &mut self.eq[1..] {
                x = f.run(x);
            }
            if v.soft_s > 0.0 {
                // `low` and `x - low` add up exactly to `x`, so turning one down is a clean tone change.
                self.s_low += (x - self.s_low) * s_split;
                let treble = x - self.s_low;
                for (env, now) in self.s_env.iter_mut().zip([self.s_ear.run(x).abs(), self.s_low.abs()]) {
                    *env += (now - *env) * if now > *env { s_attack } else { s_release };
                }
                // Only an S has more treble than everything else.
                let [hiss, rest] = self.s_env;
                let excess = hiss / (rest * 0.7 + 1e-5);
                if excess > 1.0 {
                    x -= treble * (1.0 - excess.powf(-1.5)) * v.soft_s;
                }
            }
            if v.warmth > 0.0 {
                x = ((x * drive + bias).tanh() - rest) / (slope * drive.sqrt());
            }
            if v.steady > 0.0 {
                x *= self.level.run(x.abs(), &steady);
            }
            *s = x;
        }
        // Digital silence leaves denormals in the filters, and those are very slow to compute.
        let filters = self.eq.iter_mut().chain(&mut self.auto_eq).chain(&mut self.auto.ears).chain([&mut self.s_ear]);
        for z in filters.flat_map(|f| &mut f.z) {
            if z.abs() < 1e-15 {
                *z = 0.0;
            }
        }
    }
}

/// How a volume leveller behaves for a given slider position.
struct Steady {
    threshold: f32,
    slope: f32,
    makeup: f32,
    attack: f32,
    release: f32,
}

impl Steady {
    fn new(amount: f32) -> Self {
        let (threshold, slope) = (-12.0 - 20.0 * amount, 1.0 - 1.0 / (1.0 + 4.0 * amount));
        let makeup = (-10.0 - threshold) * slope * 0.65;
        Steady { threshold, slope, makeup, attack: smoothing(8.0), release: smoothing(140.0) }
    }
}

/// Brings quiet and loud passages closer. Returns the gain to apply.
#[derive(Default)]
struct Leveller(f32);

impl Leveller {
    fn run(&mut self, now: f32, s: &Steady) -> f32 {
        self.0 += (now - self.0) * if now > self.0 { s.attack } else { s.release };
        gain(s.makeup - (db(self.0) - s.threshold).max(0.0) * s.slope)
    }
}

/// Strong bass on its own path. A finished song already fills the whole scale, so boosting its
/// lows with an equaliser alone forces everything else down. Here the lows are squeezed and
/// rounded by themselves; the rounding adds harmonics, which small headphones play well.
struct Bass {
    /// Linkwitz-Riley split: two low-pass and two high-pass filters a side, which add back up flat.
    split: [[Biquad; 4]; 2],
    held: f32,
}

impl Bass {
    /// Every bass note below gets the same boost: an ordinary shelf gave 14 dB at 40 Hz and 5 at 150.
    const CROSS: f32 = 180.0;
    const PEAK: f32 = 1.35;
    const ROUND: f32 = 0.95;

    fn new() -> Self {
        let (low, high) = (Biquad::low_pass(Self::CROSS), Biquad::high_pass(Self::CROSS));
        Bass { split: [[low, low, high, high]; 2], held: 1.0 }
    }
    /// `amount` fades it in, so that nothing changes when the slider is in the middle.
    fn run(&mut self, f: Frame, boost: f32, amount: f32, release: f32) -> Frame {
        let [left, right] = [0, 1].map(|i| {
            let [a, b, c, d] = &mut self.split[i];
            (b.run(a.run(f[i])) * boost, d.run(c.run(f[i])))
        });
        let peak = left.0.abs().max(right.0.abs());
        self.held = (self.held + (1.0 - self.held) * release).min(Self::PEAK / peak.max(Self::PEAK));
        let side = |(low, high): (f32, f32), dry: f32| dry + (high + Self::ROUND * (low * self.held / Self::ROUND).tanh() - dry) * amount;
        [side(left, f[0]), side(right, f[1])]
    }
}

/// Untouched up to 0.75, then bends gently and never passes 0.98.
fn round_off(x: f32) -> f32 {
    const KNEE: f32 = 0.75;
    let over = x.abs() - KNEE;
    if over <= 0.0 { x } else { (KNEE + (0.98 - KNEE) * (over / (0.98 - KNEE)).tanh()).copysign(x) }
}

/// Moves the sound out of the head, as in a cinema: the sides are spread, and the walls of a small
/// room answer each ear at its own time. What is in the middle (voices) and the bass stay as they are.
struct Cinema {
    /// The last 85 ms, without the bass.
    past: Vec<Frame>,
    now: usize,
    low: Frame,
    soft: Frame,
    /// 0..1, so that switching it never clicks.
    amount: f32,
}

impl Cinema {
    const SIZE: usize = 4096;
    /// When each ear hears each wall, in samples, and how strongly.
    const WALLS: [([usize; 2], f32); 6] = [([341, 397], 0.34), ([541, 631], 0.28), ([859, 787], 0.22), ([1117, 1291], 0.18), ([1523, 1637], 0.13), ([2011, 1839], 0.10)];

    fn new() -> Self {
        Cinema { past: vec![[0.0; 2]; Self::SIZE], now: 0, low: [0.0; 2], soft: [0.0; 2], amount: 0.0 }
    }
    fn run(&mut self, f: Frame, on: bool) -> Frame {
        self.amount += (on as u8 as f32 - self.amount) * smoothing(30.0);
        let split = 1.0 - (-TAU * 160.0 / RATE).exp();
        let dull = 1.0 - (-TAU * 5000.0 / RATE).exp();
        let high: Frame = std::array::from_fn(|i| {
            self.low[i] += (f[i] - self.low[i]) * split;
            f[i] - self.low[i]
        });
        self.now = (self.now + 1) % Self::SIZE;
        self.past[self.now] = high;
        if self.amount < 1e-4 {
            return f;
        }
        let side = (high[0] - high[1]) / 2.0;
        std::array::from_fn(|ear| {
            // Walls take turns between the two sides of the room.
            let room: f32 = Self::WALLS.iter().enumerate().map(|(i, (at, k))| k * self.past[(self.now + Self::SIZE - at[ear]) % Self::SIZE][(ear + i) % 2]).sum();
            self.soft[ear] += (room - self.soft[ear]) * dull;
            let spread = if ear == 0 { side } else { -side };
            f[ear] + (0.6 * spread + 0.55 * self.soft[ear]) * self.amount
        })
    }
}

/// Headset chain: tone, width, levelling, bass, then a limiter so that big boosts never crackle.
pub struct EarChain {
    ear: Ear,
    pub cinema: bool,
    around: Cinema,
    eq: [[Biquad; 3]; 2],
    level: Leveller,
    bass: Bass,
    hold: f32,
    room: f32,
}

impl EarChain {
    const ROUNDED: f32 = 1.25;

    pub fn new(ear: Ear) -> Self {
        EarChain { ear, cinema: false, around: Cinema::new(), eq: [ear.filters(); 2], level: Leveller::default(), bass: Bass::new(), hold: 1.0, room: Self::room(&ear) }
    }
    /// Turns down a little before boosting the mids or highs. The bass has its own path.
    fn room(ear: &Ear) -> f32 {
        let boost = [900.0, 2800.0, 12_000.0]
            .map(|f| ear.filters().iter().map(|b| b.response_db(f)).sum::<f32>())
            .into_iter()
            .fold(0.0, f32::max);
        gain(-0.2 * boost)
    }
    pub fn set(&mut self, ear: Ear) {
        if ear != self.ear {
            self.ear = ear;
            self.room = Self::room(&ear);
            for side in &mut self.eq {
                side.iter_mut().zip(ear.filters()).for_each(|(f, new)| f.retune(new));
            }
        }
    }
    pub fn run(&mut self, block: &mut [Frame]) {
        let mut steady = Steady::new(self.ear.steady);
        // The PC has no background noise to bring up: give back nearly all that levelling takes.
        steady.makeup = (-6.0 - steady.threshold) * steady.slope * 0.8;
        let (boost, amount) = (self.ear.bass_gain(), (self.ear.bass.abs() * 20.0).min(1.0));
        let (release, recover) = ( smoothing(150.0), smoothing(50.0));
        for f in block.iter_mut() {
            *f = self.around.run(*f, self.cinema);
            // Before the boost: more bass must not make the leveller turn everything down.
            let level = if self.ear.steady > 0.0 { self.level.run(f[0].abs().max(f[1].abs()), &steady) } else { 1.0 };
            for (x, eq) in f.iter_mut().zip(&mut self.eq) {
                *x = eq.iter_mut().fold(*x * self.room * level, |x, b| b.run(x));
            }
            let (mid, side) = ((f[0] + f[1]) / 2.0, (f[0] - f[1]) / 2.0 * (1.0 + self.ear.width));
            *f = self.bass.run([mid + side, mid - side], boost, amount, release);
            // Short peaks are rounded off, only what goes further turns the sound down for a moment.
            let peak = f[0].abs().max(f[1].abs());
            self.hold = (self.hold + (1.0 - self.hold) * recover).min(Self::ROUNDED / peak.max(Self::ROUNDED));
            *f = f.map(|x| round_off(x * self.hold));
        }
        for z in self.eq.iter_mut().flatten().chain(self.bass.split.iter_mut().flatten()).flat_map(|f| &mut f.z) {
            if z.abs() < 1e-15 {
                *z = 0.0;
            }
        }
        for z in self.around.low.iter_mut().chain(&mut self.around.soft).filter(|z| z.abs() < 1e-15) {
            *z = 0.0;
        }
    }
}

/// Keeps a mix below full scale without the crackle of clipping.
pub struct Limiter(f32);

impl Limiter {
    pub const CEILING: f32 = 0.89;
    pub fn new() -> Self {
        Limiter(1.0)
    }
    pub fn run(&mut self, block: &mut [Frame]) {
        let release = smoothing(80.0);
        for f in block {
            let peak = f[0].abs().max(f[1].abs());
            self.0 = (self.0 + (1.0 - self.0) * release).min(Self::CEILING / peak.max(Self::CEILING));
            *f = f.map(|x| x * self.0);
        }
    }
}

/// Two sound devices never run at exactly the same speed. This stretches a stream by a
/// fraction of a percent so that the buffer between them neither empties nor overflows.
#[derive(Default)]
pub struct Drift {
    hist: [Frame; 4],
    phase: f64,
}

impl Drift {
    /// Above 1, `step` produces fewer frames than it receives.
    pub fn run(&mut self, input: &[Frame], step: f64, mut out: impl FnMut(Frame)) {
        for x in input {
            self.hist.rotate_left(1);
            self.hist[3] = *x;
            while self.phase < 1.0 {
                let t = self.phase as f32;
                let [a, b, c, d] = self.hist;
                out(std::array::from_fn(|i| {
                    let c1 = 0.5 * (c[i] - a[i]);
                    let c2 = a[i] - 2.5 * b[i] + 2.0 * c[i] - 0.5 * d[i];
                    let c3 = 0.5 * (d[i] - a[i]) + 1.5 * (b[i] - c[i]);
                    ((c3 * t + c2) * t + c1) * t + b[i]
                }));
                self.phase += step;
            }
            self.phase -= 1.0;
        }
    }
    /// Aim for `target` frames waiting; correct by at most 0.5 %, which is inaudible.
    pub fn step_for(waiting: f32, target: f32) -> f64 {
        1.0 + ((waiting - target) / target * 0.004).clamp(-0.005, 0.005) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAT: Voice = Voice { on: true, bass: 0.0, warmth: 0.0, clarity: 0.0, steady: 0.0, pitch: 0.0, studio: 0.0, soft_s: 0.0, clean: 0.0 };

    fn sine(freq: f32, amp: f32) -> Vec<f32> {
        (0..48_000).map(|i| amp * (TAU * (freq as f64 * i as f64 / 48_000.0).fract() as f32).sin()).collect()
    }
    fn through(voice: Voice, mut x: Vec<f32>) -> Vec<f32> {
        let mut chain = Chain::new(voice);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        x.split_off(24_000)
    }
    fn level(x: &[f32]) -> f32 {
        db((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt() * std::f32::consts::SQRT_2)
    }
    fn frequency(x: &[f32]) -> f32 {
        x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 * RATE / x.len() as f32
    }

    #[test]
    fn effects_off_leaves_the_voice_untouched() {
        let x = sine(300.0, 0.3);
        assert_eq!(through(Voice { on: false, ..Voice::default() }, x.clone()), x[24_000..]);
    }
    #[test]
    fn bass_lifts_lows_only() {
        let v = Voice { bass: 1.0, ..FLAT };
        // 150 Hz too: that is what small speakers can still play.
        for f in [90.0, 150.0] {
            assert!(level(&through(v, sine(f, 0.05))) - db(0.05) > 9.0);
        }
        assert!((level(&through(v, sine(2000.0, 0.05))) - db(0.05)).abs() < 0.5);
    }
    #[test]
    fn clarity_lifts_highs_only() {
        let v = Voice { clarity: 1.0, ..FLAT };
        assert!(level(&through(v, sine(4000.0, 0.05))) - db(0.05) > 9.0);
        assert!((level(&through(v, sine(150.0, 0.05))) - db(0.05)).abs() < 1.0);
    }
    #[test]
    fn drawn_curve_matches_the_sound() {
        let v = Voice { bass: 0.7, clarity: 0.6, ..FLAT };
        for f in [80.0, 140.0, 1000.0, 3500.0, 10_000.0] {
            let drawn: f32 = v.filters().iter().map(|b| b.response_db(f)).sum();
            let heard = level(&through(v, sine(f, 0.05))) - db(0.05);
            assert!((drawn - heard).abs() < 0.3, "{f} Hz: drawn {drawn}, heard {heard}");
        }
    }
    #[test]
    fn headset_tones_width_and_ceiling() {
        let run = |ear: Ear, left: Vec<f32>, right: Vec<f32>| {
            let mut x: Vec<Frame> = left.into_iter().zip(right).map(|(l, r)| [l, r]).collect();
            let mut chain = EarChain::new(ear);
            x.chunks_mut(480).for_each(|b| chain.run(b));
            x.split_off(24_000)
        };
        let side = |x: &[Frame], i: usize| level(&x.iter().map(|f| f[i]).collect::<Vec<_>>());
        let neutral = EAR_PRESETS[0].1;
        let same = run(neutral, sine(300.0, 0.3), sine(300.0, 0.3));
        assert!(same.iter().zip(&sine(300.0, 0.3)[24_000..]).all(|(f, x)| (f[0] - x).abs() < 1e-3), "neutral changes nothing");

        let bassy = Ear { bass: 1.0, ..neutral };
        let lift = |f| side(&run(bassy, sine(f, 0.02), sine(f, 0.02)), 0);
        assert!(lift(50.0) - lift(1000.0) > 11.0);
        // Only the left plays: widening pushes the opposite sound to the right.
        let wide = run(Ear { width: 1.0, ..neutral }, sine(500.0, 0.1), vec![0.0; 48_000]);
        assert!(side(&wide, 0) > db(0.1) + 2.0 && side(&wide, 1) > -35.0);
        for (name, ear) in EAR_PRESETS {
            let loud = run(ear, sine(60.0, 1.0), sine(60.0, -1.0));
            assert!(loud.iter().flatten().all(|x| x.abs() <= 1.0), "{name} clips");
        }
    }
    #[test]
    fn cinema_opens_the_sides_and_spares_voices_and_bass() {
        let run = |on: bool, x: &[Frame]| {
            let (mut y, mut chain) = (x.to_vec(), EarChain::new(EAR_PRESETS[0].1));
            chain.cinema = on;
            y.chunks_mut(480).for_each(|b| chain.run(b));
            y.split_off(24_000)
        };
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 16_777_216.0 * 0.2 - 0.1
        };
        let middle: Vec<Frame> = (0..96_000).map(|_| [noise(); 2]).collect();
        let stereo: Vec<Frame> = (0..96_000).map(|_| [noise(), noise()]).collect();
        let part = |x: &[Frame], sign: f32| level(&x.iter().map(|f| (f[0] + sign * f[1]) / 2.0).collect::<Vec<_>>());
        for x in [&middle, &stereo] {
            assert_eq!(run(false, x), run(false, x));
            assert!(run(false, x).iter().zip(&x[24_000..]).all(|(a, b)| (a[0] - b[0]).abs() < 1e-3), "off changes nothing");
        }
        let (voice, music) = (run(true, &middle), run(true, &stereo));
        let (same, wider) = (part(&voice, 1.0) - part(&middle, 1.0), part(&music, -1.0) - part(&stereo, -1.0));
        println!("CINEMA middle {same:+.1} dB, its room {:.1} dB under, sides {wider:+.1} dB, whole middle of a song {:+.1}", part(&voice, 1.0) - part(&voice, -1.0), part(&music, 1.0) - part(&stereo, 1.0));
        assert!(same.abs() < 1.0 && wider > 3.0, "middle {same}, sides {wider}");
        // The middle now has some room around it, well below the voice itself.
        assert!((8.0..20.0).contains(&(part(&voice, 1.0) - part(&voice, -1.0))));
        let low: Vec<Frame> = sine(50.0, 0.2).iter().map(|x| [*x; 2]).collect();
        assert!((part(&run(true, &low), 1.0) - part(&low, 1.0)).abs() < 1.0, "bass {}", part(&run(true, &low), 1.0) - part(&low, 1.0));
        assert!(run(true, &song(true)).iter().flatten().all(|x| x.abs() <= 1.0));
    }
    #[test]
    fn cinema_switches_without_a_click() {
        let x: Vec<Frame> = sine(300.0, 0.3).iter().map(|x| [*x, -*x]).collect();
        let (mut y, mut chain) = (x.clone(), EarChain::new(EAR_PRESETS[0].1));
        for (i, b) in y.chunks_mut(480).enumerate() {
            chain.cinema = (i / 25) % 2 == 1;
            chain.run(b);
        }
        let step = |x: &[Frame]| x.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(step(&y) < 2.0 * step(&x), "{} against {}", step(&y), step(&x));
    }
    #[test]
    fn pitch_moves_the_voice_both_ways() {
        for semis in [-6.0, -2.0, 3.0, 6.0] {
            let out = through(Voice { pitch: semis, ..FLAT }, sine(200.0, 0.3));
            let want = 200.0 * 2f32.powf(semis / 12.0);
            assert!((frequency(&out) - want).abs() < 3.0, "{semis}: {} instead of {want}", frequency(&out));
            assert!((level(&out) - db(0.3)).abs() < 1.0, "{semis}: level {}", level(&out));
        }
    }
    #[test]
    fn clean_removes_a_fan() {
        // Low-passed noise, close to a fan or a computer. Pure white hiss takes the AI a few seconds.
        let (mut seed, mut low) = (1u32, 0.0);
        let fan: Vec<f32> = (0..48_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                low += (seed as f32 / u32::MAX as f32 * 0.1 - 0.05 - low) * 0.03;
                low
            })
            .collect();
        let without = level(&through(FLAT, fan.clone()));
        let after = |clean| without - level(&through(Voice { clean, ..FLAT }, fan.clone()));
        assert!(after(1.0) > 18.0, "only {} dB removed", after(1.0));
        assert!((9.0..14.0).contains(&after(0.5)), "half: {} dB", after(0.5));
    }
    /// Someone typing: a hard click for each key going down, a softer one coming up, each with the
    /// knock of the desk and a little room.
    fn typing(len: usize, loud: f32) -> Vec<f32> {
        let mut seed = 7u32;
        let mut dice = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 16_777_216.0
        };
        let (mut x, mut at) = (vec![0.0; len], 2000.0);
        while (at as usize) < len {
            let (hit, pitch) = (loud * (0.5 + 0.5 * dice()), 2000.0 + 2500.0 * dice());
            for (start, hit) in [(at, hit), (at + 3000.0 + 3000.0 * dice(), hit * 0.5)] {
                let mut plastic = Biquad::band_pass(pitch, 1.2);
                for (i, x) in x.iter_mut().skip(start as usize).take(4800).enumerate() {
                    let t = i as f32 / RATE;
                    let body = (-t * 350.0).exp() + 0.08 * (-t * 40.0).exp();
                    *x += hit * (3.0 * plastic.run(dice() * 2.0 - 1.0) * body + 0.4 * (TAU * 180.0 * t).sin() * (-t * 90.0).exp());
                }
            }
            at += 4000.0 + 5000.0 * dice();
        }
        x
    }
    #[test]
    fn typing_is_silenced_when_nobody_speaks() {
        let keys = typing(96_000, 0.3);
        let without = level(&through(FLAT, keys.clone()));
        let after = without - level(&through(Voice { clean: 1.0, ..FLAT }, keys));
        assert!(after > 30.0, "only {after} dB removed");
    }
    /// `VELOURS_WAV=voice.f32`: how much typing gets through, during the pauses and under the words.
    #[test]
    #[ignore = "needs a recording"]
    fn measure_typing() {
        let voice: Vec<f32> = std::fs::read(std::env::var("VELOURS_WAV").unwrap()).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let peak = voice.iter().fold(0f32, |m, x| m.max(x.abs()));
        let voice: Vec<f32> = voice.iter().map(|x| x * 0.4 / peak).collect();
        let clean = |x: &[f32]| {
            let (mut cleaner, mut y, mut said) = (Cleaner::new(), x.to_vec(), vec![]);
            y.chunks_mut(480).for_each(|b| cleaner.run(b, 1.0, |_, p| said.push(p)));
            (y, said)
        };
        let power = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32;
        let mean = |x: Vec<f32>| 10.0 * (x.iter().sum::<f32>() / x.len() as f32).max(1e-12).log10();
        let (alone, said) = clean(&voice);
        // What the network alone would give, to hear what the finish costs the voice.
        let mut ai = DenoiseState::new();
        let mut bare = vec![];
        for f in voice.chunks_exact(480) {
            let mut out = [0.0; 480];
            ai.process_frame(&mut out, &f.iter().map(|x| x * 32768.0).collect::<Vec<_>>());
            bare.extend(out.map(|x| x / 32768.0));
        }
        // A pause has nothing said for 150 ms on either side.
        let talk: Vec<bool> = voice.chunks(480).map(|f| power(f) > 1e-5).collect();
        let pause: Vec<bool> = (0..talk.len()).map(|i| !talk[i.saturating_sub(15)..(i + 15).min(talk.len())].contains(&true)).collect();
        let pick = |x: &[f32], on: &[bool]| mean(x.chunks(480).zip(on).filter(|(_, on)| **on).map(|(f, _)| power(f)).collect());
        let lost: Vec<f32> = bare.iter().zip(&alone).map(|(a, b)| a - b).collect();
        let late: Vec<bool> = (0..talk.len()).map(|i| i > 0 && talk[i - 1]).collect();
        println!("TYPING lost of the voice {:.1} dB under it; speech heard in {} of {} frames", pick(&bare, &late) - pick(&lost, &late), said.iter().filter(|p| **p > 0.5).count(), talk.iter().filter(|t| **t).count());
        println!("TYPING voice {:.1} dB, cleaned alone {:.1}, {} pauses of {}", pick(&voice, &talk), pick(&alone, &talk), pause.iter().filter(|p| **p).count(), talk.len());
        for loud in [0.05, 0.15, 0.4] {
            let keys = typing(voice.len(), loud);
            let mix: Vec<f32> = voice.iter().zip(&keys).map(|(a, b)| a + b).collect();
            let (out, said) = clean(&mix);
            let left: Vec<f32> = out.iter().zip(&alone).map(|(a, b)| a - b).collect();
            let fooled = said.iter().zip(&pause).filter(|(p, on)| **on && **p > 0.5).count();
            println!("TYPING keys at {loud}: pauses {:.1} -> {:.1} dB, under words {:.1} -> {:.1} dB, voice {:.1}, taken for speech {fooled}",
                pick(&mix, &pause), pick(&out, &pause), pick(&keys, &talk), pick(&left, &talk), pick(&out, &talk));
        }
    }
    #[test]
    fn clean_copes_with_any_block_size() {
        let mut cleaner = Cleaner::new();
        for size in [441, 480, 1000, 7, 480, 960] {
            cleaner.run(&mut vec![0.1; size], 1.0, |_, _| ());
            assert!(cleaner.ready.len() < 2 * Cleaner::FRAME);
        }
    }
    #[test]
    fn auto_finds_what_a_voice_lacks() {
        // One tone per third of octave at the levels of real speech, with its treble turned by `tilt` dB.
        let learn = |tilt: f32, speech: f32| {
            let mut x = vec![0.0; 48_000];
            for (i, db) in SPEECH.iter().enumerate() {
                let freq = 100.0 * 2f32.powf(i as f32 / 3.0);
                let turned = if freq > 2000.0 { tilt } else { 0.0 };
                x.iter_mut().zip(sine(freq, gain(db + turned - 90.0))).for_each(|(x, s)| *x += s);
            }
            let mut auto = Auto::new();
            x.chunks(480).for_each(|f| auto.hear(f, speech));
            auto
        };
        let [low, mud, presence, air] = learn(0.0, 1.0).tone_db;
        for (got, taste) in [(low, 0.0), (mud, -1.5), (presence, 2.5), (air, 1.5)] {
            assert!((got - taste).abs() < 0.7, "a balanced voice only gets the studio touch: {got} for {taste}");
        }
        let (dull, sharp) = (learn(-3.0, 1.0), learn(6.0, 1.0));
        let (up, down) = (dull.tone_db[3] - air, sharp.tone_db[3] - air);
        assert!((1.5..3.5).contains(&up) && (-6.5..-4.5).contains(&down), "dull {up}, sharp {down}");
        assert!(dull.level_db > 0.0);
        let noise = learn(-3.0, 0.1);
        assert_eq!((noise.level_db, noise.tone_db), (0.0, [0.0; 4]), "it must not learn from noise");
    }
    #[test]
    fn soft_s_tames_hissing_and_spares_the_voice() {
        let v = Voice { soft_s: 1.0, ..FLAT };
        assert!(level(&through(v, sine(8000.0, 0.2))) - db(0.2) < -4.5);
        for f in [150.0, 1000.0, 3000.0] {
            assert!((level(&through(v, sine(f, 0.2))) - db(0.2)).abs() < 0.5, "{f} Hz changed");
        }
    }
    #[test]
    fn steady_brings_quiet_and_loud_closer() {
        let v = Voice { steady: 1.0, ..FLAT };
        let gap = level(&through(v, sine(400.0, 0.5))) - level(&through(v, sine(400.0, 0.05)));
        assert!(gap < 10.0, "20 dB apart going in, {gap} coming out");
    }
    #[test]
    fn everything_at_full_never_clips_or_breaks() {
        for pitch in [-6.0, 6.0] {
            let v = Voice { on: true, bass: 1.0, warmth: 1.0, clarity: 1.0, steady: 1.0, pitch, studio: 1.0, soft_s: 1.0, clean: 1.0 };
            let mut out: Vec<Frame> = through(v, sine(120.0, 1.0)).iter().map(|x| [x * 4.0; 2]).collect();
            Limiter::new().run(&mut out);
            assert!(out.iter().flatten().all(|x| x.is_finite() && x.abs() <= Limiter::CEILING + 1e-4));
        }
    }
    #[test]
    fn drift_holds_the_buffer_when_devices_disagree() {
        // The output device eats 0.1 % faster than the microphone delivers.
        let (mut drift, mut waiting, mut avg) = (Drift::default(), 960.0f32, 960.0f32);
        let mut low = f32::MAX;
        for _ in 0..30_000 {
            avg += (waiting - avg) * 0.02;
            let mut made = 0;
            drift.run(&[[0.1; 2]; 480], Drift::step_for(avg, 960.0), |_| made += 1);
            waiting += made as f32 - 480.48;
            low = low.min(waiting);
        }
        assert!(low > 480.0 && waiting < 1440.0, "low {low}, end {waiting}");
    }
    /// Runs a raw f32 mono 48 kHz recording through every preset:
    /// `VELOURS_WAV=voice.f32 cargo test --release recording -- --ignored --nocapture`
    /// Eight seconds that behave like a finished song: kick, bass line, chords, cymbals,
    /// squeezed until it is `loud` (peaks at full scale, as on a record) or not.
    fn song(loud: bool) -> Vec<Frame> {
        let (mut seed, mut hiss) = (1u32, Biquad::high_pass(6000.0));
        let saw = |f: f64, t: f64| ((f * t).fract() * 2.0 - 1.0) as f32;
        let mut chords = [Biquad::high_pass(220.0), Biquad::low_pass(3000.0)];
        let mut bass = [Biquad::low_pass(260.0); 2];
        (0..48_000 * 8)
            .map(|i| {
                let t = i as f64 / 48_000.0;
                let beat = (t * 2.0).fract() as f32 / 2.0;
                let kick = (TAU * (48.0 * beat + 5.0 * (1.0 - (-beat * 30.0).exp()) / 1.5)).sin() * (-beat * 9.0).exp();
                let note = [55.0, 65.4, 49.0, 73.4][(t as usize / 2) % 4];
                let line = bass.iter_mut().fold(saw(note, t), |x, f| f.run(x));
                let chord = chords.iter_mut().fold([4.0, 5.0, 6.0].map(|k| saw(note * k, t)).iter().sum::<f32>(), |x, f| f.run(x));
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let hat = hiss.run((seed >> 16) as f32 / 32768.0 - 1.0) * (-((t * 4.0).fract() as f32) * 8.0).exp();
                let mix = 0.55 * kick + 0.35 * line + 0.16 * chord + 0.25 * hat;
                let x = if loud { (mix * 1.9).tanh() * 0.98 } else { mix * 0.5 };
                [x, x]
            })
            .collect()
    }
    /// Loudness as the ear hears it, then level of the lows (30-130 Hz) and of the rest (300 Hz up).
    fn weigh(x: &[Frame]) -> [f32; 3] {
        let through = |mut f: Vec<Biquad>| {
            let y: Vec<f32> = x.iter().map(|x| f.iter_mut().fold(x[0], |x, f| f.run(x))).collect();
            db((y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt())
        };
        [
            through(vec![Biquad::high_pass(38.0), Biquad::shelf(1700.0, 4.0, true)]),
            through(vec![Biquad::high_pass(30.0), Biquad::low_pass(130.0), Biquad::low_pass(130.0)]),
            through(vec![Biquad::high_pass(300.0), Biquad::high_pass(300.0)]),
        ]
    }
    fn compare(label: &str, x: &[Frame]) {
        let before = weigh(x);
        println!("BASS {label}: before {before:.1?}, peak {:.2}", x.iter().flatten().fold(0f32, |m, v| m.max(v.abs())));
        let neutral = EAR_PRESETS[0].1;
        for (name, ear) in [("50 %", Ear { bass: 0.5, ..neutral }), ("100 %", Ear { bass: 1.0, ..neutral })].into_iter().chain(EAR_PRESETS) {
            let (mut y, mut chain) = (x.to_vec(), EarChain::new(ear));
            y.chunks_mut(480).for_each(|b| chain.run(b));
            let after = weigh(&y);
            println!("BASS {name:13} loudness {:+5.1}  lows {:+5.1}  rest {:+5.1}  peak {:.2}", after[0] - before[0], after[1] - before[1], after[2] - before[2], y.iter().flatten().fold(0f32, |m, v| m.max(v.abs())));
        }
    }
    #[test]
    fn headset_bass_is_added_without_turning_the_rest_down() {
        let lift = |bass: f32, loud: bool| {
            let x = song(loud);
            let (mut y, mut chain) = (x.clone(), EarChain::new(Ear { bass, ..EAR_PRESETS[0].1 }));
            y.chunks_mut(480).for_each(|b| chain.run(b));
            let (a, b) = (weigh(&x), weigh(&y));
            [0, 1, 2].map(|i| b[i] - a[i])
        };
        // At a usual volume there is room for all of it.
        let [loudness, lows, rest] = lift(0.8, false);
        assert!(loudness > 5.0 && lows > 9.0 && rest > -0.5, "{loudness} {lows} {rest}");
        // This song already fills the scale: something has to give, but never the overall volume.
        let [loudness, lows, rest] = lift(0.8, true);
        assert!(loudness > 1.0 && lows > 3.5 && rest > -3.0, "{loudness} {lows} {rest}");
        // Each step of the slider is heard.
        let steps = [0.0, 0.25, 0.5, 0.75, 1.0].map(|b| lift(b, false)[1]);
        assert!(steps.windows(2).all(|w| w[1] > w[0] + 1.0), "{steps:?}");
    }
    /// How far a pure note is from staying pure, in dB, alone and under a strong bass.
    #[test]
    fn headset_bass_does_not_crackle() {
        let at = |x: &[f32], f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in x.iter().enumerate() {
                let a = std::f64::consts::TAU * f as f64 * i as f64 / 48_000.0;
                re += *v as f64 * a.cos();
                im += *v as f64 * a.sin();
            }
            db((2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32)
        };
        for (level_in, wanted) in [(0.03, 40.0), (0.1, 26.0), (0.4, 16.0)] {
            let mut chain = EarChain::new(EAR_PRESETS[2].1);
            let mut x: Vec<Frame> = sine(50.0, level_in).iter().zip(sine(1000.0, 0.1)).map(|(a, b)| [a + b; 2]).collect();
            x.chunks_mut(480).for_each(|b| chain.run(b));
            let y: Vec<f32> = x[24_000..].iter().map(|f| f[0]).collect();
            let note = at(&y, 1000.0);
            let dirt = [900.0, 950.0, 1050.0, 1100.0].map(|f| at(&y, f)).into_iter().fold(-120.0, f32::max);
            println!("BASS at {level_in}: bass {:.1} dB, its harmonics {:.1} and {:.1}, note {note:.1}, dirt {:.1} under the note", at(&y, 50.0), at(&y, 100.0) - at(&y, 50.0), at(&y, 150.0) - at(&y, 50.0), note - dirt);
            assert!(note - dirt > wanted, "{level_in}: {}", note - dirt);
        }
    }
    /// What the headset chain adds to a lasting note of this height and level.
    fn note_lift(ear: Ear, freq: f32, amp: f32) -> f32 {
        let mut x: Vec<Frame> = sine(freq, amp).iter().map(|v| [*v; 2]).collect();
        let mut chain = EarChain::new(ear);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        level(&x[24_000..].iter().map(|f| f[0]).collect::<Vec<_>>()) - db(amp)
    }
    #[test]
    fn every_bass_note_gets_the_same_boost() {
        let ear = Ear { bass: 0.8, ..EAR_PRESETS[0].1 };
        for amp in [0.05, 0.2, 0.5] {
            let lifts = [30.0, 40.0, 50.0, 60.0, 80.0, 100.0, 120.0].map(|f| note_lift(ear, f, amp));
            let (min, max) = lifts.iter().fold((99f32, -99f32), |(a, b), v| (a.min(*v), b.max(*v)));
            assert!(max - min < 1.5 && min > 5.0, "at {amp}: {lifts:?}");
        }
        // Voices start above: they must not boom.
        assert!(note_lift(ear, 400.0, 0.05) < 2.0);
        for (bass, f) in [(0.8, 40.0), (0.8, 150.0), (0.8, 250.0), (-0.8, 60.0), (-0.8, 200.0)] {
            let ear = Ear { bass, ..ear };
            let (real, drawn) = (note_lift(ear, f, 0.02), ear.response_db(f));
            assert!((real - drawn).abs() < 0.5, "{bass} at {f} Hz: {real} but the curve shows {drawn}");
        }
    }
    #[test]
    #[ignore = "prints the measurements"]
    fn measure_headset_bass() {
        compare("loud song", &song(true));
        compare("quiet song", &song(false));
    }

    #[test]
    #[ignore = "needs a recording"]
    fn recording_through_every_preset() {
        let path = std::env::var("VELOURS_WAV").unwrap();
        let x: Vec<f32> = std::fs::read(&path).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        for (name, voice) in PRESETS {
            let (mut y, mut chain) = (x.clone(), Chain::new(voice));
            let start = std::time::Instant::now();
            y.chunks_mut(480).for_each(|b| chain.run(b));
            let cost = start.elapsed().as_secs_f32() / (x.len() as f32 / RATE) * 100.0;
            println!("{name:10} {cost:.2}% of a core, level {:+.1} dB, tone {:.1?}, peak {:.2}", chain.level_db, chain.tone_db, y.iter().fold(0f32, |m, v| m.max(v.abs())));
            std::fs::write(format!("{path}.{name}"), y.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
        }
    }
}
