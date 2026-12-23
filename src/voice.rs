//! The voice, treated as in a studio: cleaned, levelled, shaped. Mono, 48 kHz.
use crate::clean::{Cleaner, DELAY, HOP};
use crate::dsp::{Biquad, Even, Leveller, RATE, Steady, calm, gain, smoothing};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub on: bool,
    /// The ready-made style it started from.
    pub style: u8,
    /// Tone, from -1 to 1.
    pub bass: f32,
    pub body: f32,
    pub mids: f32,
    pub presence: f32,
    pub air: f32,
    /// The rest goes from 0 to 1. A tube, a compressor, a de-esser.
    pub warmth: f32,
    pub steady: f32,
    pub soft_s: f32,
    /// Automatic level and tone, learned from the voice itself.
    pub studio: f32,
    /// How much of the noise the AI removes, then of the echo of the room.
    pub clean: f32,
    pub room: f32,
    /// How firmly the way closes between the sentences.
    pub hush: f32,
}

impl Default for Voice {
    fn default() -> Self {
        PRESETS[0].1
    }
}

const fn preset(style: u8, [bass, body, mids, presence, air]: [f32; 5], [warmth, steady, soft_s, studio]: [f32; 4], [clean, room, hush]: [f32; 3]) -> Voice {
    Voice { on: true, style, bass, body, mids, presence, air, warmth, steady, soft_s, studio, clean, room, hush }
}

pub const PRESETS: [(&str, Voice); 12] = [
    ("Studio", preset(0, [0.35, 0.15, -0.2, 0.4, 0.4], [0.35, 0.6, 0.6, 1.0], [1.0, 0.5, 0.5])),
    ("Podcast", preset(1, [0.6, 0.3, -0.25, 0.3, 0.3], [0.5, 0.75, 0.6, 0.9], [1.0, 0.6, 0.6])),
    ("Radio", preset(2, [0.8, 0.3, -0.3, 0.6, 0.5], [0.7, 1.0, 0.9, 0.8], [1.0, 0.6, 0.6])),
    ("Stream", preset(3, [0.4, 0.1, -0.3, 0.65, 0.6], [0.3, 0.85, 0.8, 0.9], [1.0, 0.5, 0.6])),
    ("Jeu", preset(4, [-0.2, -0.2, -0.1, 0.8, 0.4], [0.1, 1.0, 0.8, 0.7], [1.0, 0.4, 0.8])),
    ("Réunion", preset(5, [-0.1, 0.0, -0.1, 0.5, 0.3], [0.1, 0.8, 0.6, 1.0], [1.0, 0.9, 0.7])),
    ("Naturelle", preset(6, [0.1, 0.0, 0.0, 0.1, 0.15], [0.05, 0.3, 0.3, 0.5], [0.8, 0.2, 0.2])),
    ("Chaude", preset(7, [0.55, 0.6, -0.15, 0.1, 0.1], [0.8, 0.6, 0.5, 0.6], [1.0, 0.5, 0.5])),
    ("Profonde", preset(8, [1.0, 0.4, -0.4, 0.3, 0.2], [0.6, 0.8, 0.6, 0.7], [1.0, 0.5, 0.5])),
    ("Claire", preset(9, [0.0, -0.2, -0.3, 0.9, 0.8], [0.1, 0.65, 0.9, 0.6], [1.0, 0.5, 0.5])),
    ("Douce", preset(10, [0.5, 0.4, -0.1, -0.15, -0.2], [0.5, 0.8, 0.8, 0.8], [1.0, 0.5, 0.5])),
    ("Chant", preset(11, [0.2, 0.1, -0.15, 0.35, 0.6], [0.3, 0.45, 0.5, 0.6], [0.9, 0.1, 0.2])),
];

/// The five handles of the tone, and where they act most.
pub const BANDS: [(&str, f32); 5] = [("Basses", 100.0), ("Corps", 280.0), ("Médiums", 900.0), ("Présence", 3500.0), ("Air", 12_000.0)];

impl Voice {
    pub fn band(&mut self, i: usize) -> &mut f32 {
        [&mut self.bass, &mut self.body, &mut self.mids, &mut self.presence, &mut self.air].into_iter().nth(i).unwrap()
    }
    /// Shared by the sound and by the curve on screen, so the drawing never lies.
    pub fn filters(&self) -> [Biquad; 6] {
        [
            Biquad::high_pass(65.0),
            // High enough to be heard on a phone or a laptop, which play almost nothing below 150 Hz.
            Biquad::shelf(210.0, self.bass * if self.bass > 0.0 { 16.0 } else { 14.0 }, false),
            Biquad::peak(280.0, 0.8, self.body * 8.0),
            Biquad::peak(900.0, 0.8, self.mids * 10.0),
            Biquad::peak(3500.0, 0.8, self.presence * 10.0),
            Biquad::shelf(9000.0, self.air * 12.0, true),
        ]
    }
    pub fn response_db(&self, freq: f32) -> f32 {
        self.filters().iter().map(|b| b.response_db(freq)).sum()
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
    level_db: f32,
    tone_db: [f32; 4],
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
    /// How loud this person usually speaks, in dB. Very low until it knows.
    fn usual_db(&self) -> f32 {
        if self.frames < 20.0 { -60.0 } else { 10.0 * self.loudness.max(1e-9).log10() }
    }
    fn hear(&mut self, frame: &[f32], speech: bool) {
        let mean = |sum: f32| sum / frame.len() as f32;
        let bands: [f32; 5] = std::array::from_fn(|i| {
            let ear = &mut self.ears[i];
            mean(frame.iter().map(|x| ear.run(*x).powi(2)).sum())
        });
        let loud = mean(frame.iter().map(|x| x * x).sum());
        // Learn from speech only, never from silence or typing.
        if !speech || loud < 1e-7 {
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

/// USB asks for the sound 1000 times a second, and many microphones let that leak in: a whistle at
/// every multiple of 1 kHz. What comes back the same each millisecond is learned, then taken away.
struct Whistle {
    shape: [f32; Self::PERIOD],
    at: usize,
}

impl Whistle {
    const PERIOD: usize = 48;
    /// The loudest whistle it believes in: a held note is much louder, and stays.
    const MOST: f32 = 0.001;

    fn run(&mut self, x: &mut f32) {
        let shape = &mut self.shape[self.at];
        // 80 ms to learn: the clocks of the computer and of the microphone slowly drift apart.
        *shape = (*shape + (*x - *shape).clamp(-4.0 * Self::MOST, 4.0 * Self::MOST) / 80.0).clamp(-Self::MOST, Self::MOST);
        *x -= *shape;
        self.at = (self.at + 1) % Self::PERIOD;
    }
}

/// Closes the way between the sentences. The network keeps every voice: a television or somebody
/// else in the room, much fainter than the person at the microphone, stops here.
#[derive(Default)]
struct Gate {
    /// Moments of speech in a row, then how many it still stays open.
    heard: u32,
    held: u32,
    open: f32,
}

impl Gate {
    /// 180 ms after the last sound of speech, so that the end of a word is never cut.
    const HOLD: u32 = 18;
    /// `clear` is about the coming moment: that is enough notice to open before a word.
    const SPEECH: f32 = -8.0;

    fn run(&mut self, frame: &mut [f32], clear: f32, usual_db: f32, amount: f32) {
        let loud = 10.0 * (frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32).max(1e-12).log10();
        let speaks = clear > Self::SPEECH && loud > usual_db - (48.0 - 26.0 * amount);
        self.heard = if speaks { self.heard + 1 } else { 0 };
        // A key hit alone may look like speech, but not twice in a row.
        self.held = if self.heard > 1 { Self::HOLD } else { self.held.saturating_sub(1) };
        let wanted = if self.held > 0 { 1.0 } else { gain(-50.0 * amount) };
        let glide = smoothing(if wanted > self.open { 2.5 } else { 40.0 });
        for x in frame {
            self.open += (wanted - self.open) * glide;
            *x *= self.open;
        }
    }
}

/// Blocks of any size in, whole moments of 10 ms to the network, blocks of the same size out.
#[derive(Default)]
struct Moments {
    input: Vec<f32>,
    ready: VecDeque<f32>,
}

impl Moments {
    fn run(&mut self, block: &mut [f32], mut each: impl FnMut(&mut [f32])) {
        self.input.extend_from_slice(block);
        while self.input.len() >= HOP {
            each(&mut self.input[..HOP]);
            self.ready.extend(self.input.drain(..HOP));
        }
        // Blocks that are not whole moments cost a little delay, once.
        for _ in self.ready.len()..block.len() {
            self.ready.push_front(0.0);
        }
        let ready = self.ready.drain(..block.len());
        block.iter_mut().zip(ready).for_each(|(x, y)| *x = y);
    }
}

/// The whole chain: whistle of the USB, rumble filter, noise and room removal, gate, automatic level and tone, tone,
/// brilliance, soft S, warmth, levelling. Between the words, the noise is never made louder.
pub struct Chain {
    voice: Voice,
    whistle: Whistle,
    eq: [Biquad; 6],
    moments: Moments,
    cleaner: Cleaner,
    gate: Gate,
    auto: Auto,
    auto_eq: [Biquad; 4],
    /// Corrections in use. They glide towards what `auto` asks for.
    pub tone_db: [f32; 4],
    level_db: f32,
    /// How far the voice stands above the noise, in dB: -15 when nobody speaks.
    pub clear: f32,
    shine: [Biquad; 2],
    s_ear: Biquad,
    s_low: f32,
    s_env: [f32; 2],
    level: Leveller,
    even: Even,
    /// Moments left before the lift given to the voice is taken back, and what is left of it.
    talks: u32,
    rest: f32,
}

impl Chain {
    /// Above this `clear`, somebody speaks: a real room alone reaches 7, a real voice starts at 11.
    const SURE: f32 = 9.0;

    pub fn new(voice: Voice) -> Self {
        Chain {
            voice,
            whistle: Whistle { shape: [0.0; Whistle::PERIOD], at: 0 },
            eq: voice.filters(),
            moments: Moments::default(),
            cleaner: Cleaner::new(),
            gate: Gate::default(),
            auto: Auto::new(),
            auto_eq: auto_eq([0.0; 4]),
            tone_db: [0.0; 4],
            level_db: 0.0,
            clear: -15.0,
            shine: [Biquad::high_pass(3000.0), Biquad::high_pass(6500.0)],
            s_ear: Biquad::high_pass(4500.0),
            s_low: 0.0,
            s_env: [0.0; 2],
            level: Leveller::default(),
            even: Even::default(),
            talks: 0,
            rest: 1.0,
        }
    }
    pub fn set(&mut self, voice: Voice) {
        if voice != self.voice {
            self.voice = voice;
            self.eq.iter_mut().zip(voice.filters()).for_each(|(f, new)| f.retune(new));
        }
    }
    /// How late it answers, in samples.
    pub fn delay(&self) -> usize {
        if self.voice.on && self.listens() { DELAY } else { 0 }
    }
    fn listens(&self) -> bool {
        self.voice.clean + self.voice.room + self.voice.hush + self.voice.studio > 0.0
    }
    pub fn run(&mut self, block: &mut [f32]) {
        let v = self.voice;
        if !v.on {
            self.tone_db = [0.0; 4];
            return;
        }
        for x in block.iter_mut() {
            *x = self.eq[0].run(*x);
            self.whistle.run(x);
        }
        if self.listens() {
            let (cleaner, gate, auto, clear, talks) = (&mut self.cleaner, &mut self.gate, &mut self.auto, &mut self.clear, &mut self.talks);
            self.moments.run(block, |frame| {
                *clear = cleaner.run(frame, v.clean, v.room);
                if v.hush > 0.0 {
                    gate.run(frame, *clear, auto.usual_db(), v.hush);
                }
                let speech = *clear > Self::SURE;
                auto.hear(frame, speech);
                *talks = if speech { Gate::HOLD } else { talks.saturating_sub(1) };
            });
        }

        let old_level = self.level_db;
        self.level_db += (self.auto.level_db * v.studio - self.level_db) * 0.03;
        for (now, wanted) in self.tone_db.iter_mut().zip(self.auto.tone_db) {
            *now += (wanted * v.studio - *now) * 0.03;
        }
        self.auto_eq.iter_mut().zip(auto_eq(self.tone_db)).for_each(|(f, new)| f.retune(new));
        let (mut level, step) = (gain(old_level), (gain(self.level_db) - gain(old_level)) / block.len() as f32);

        let s_split = 1.0 - (-TAU * 4000.0 / RATE).exp();
        let (s_attack, s_release) = (smoothing(1.0), smoothing(40.0));
        let steady = Steady::new(v.steady, -10.0, 0.65);
        // Off centre, so that it adds the even harmonics of a tube rather than a harsh buzz.
        let (drive, bias) = (1.0 + 2.0 * v.warmth, 0.25f32);
        let (rest, slope) = (bias.tanh(), 1.0 - bias.tanh().powi(2));

        let speaks = self.talks > 0 || !self.listens();
        let glide = smoothing(if speaks { 2.5 } else { 150.0 });

        for s in block.iter_mut() {
            let dry = *s;
            level += step;
            let mut x = *s * level;
            if v.studio > 0.0 {
                x = self.auto_eq.iter_mut().fold(x, |x, f| f.run(x));
            }
            x = self.eq[1..].iter_mut().fold(x, |x, f| f.run(x));
            if v.air > 0.0 {
                // Cheap microphones record nothing up there: the harmonics of what is just below
                // bring some back.
                let high = self.shine[0].run(x).abs();
                x += self.shine[1].run(high) * 0.6 * v.air;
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
            // All of this lifts a voice; alone, the noise goes out as loud as it came in.
            let same = self.even.run(dry, x).min(1.0);
            self.rest += (if speaks { 1.0 } else { same } - self.rest) * glide;
            *s = x * self.rest;
        }
        calm(self.eq.iter_mut().chain(&mut self.auto_eq).chain(&mut self.auto.ears).chain(&mut self.shine).chain([&mut self.s_ear]));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::dsp::tests::{dice, level, sine};
    use crate::dsp::{Frame, Limiter, db};

    const FLAT: Voice = Voice { on: true, style: 0, bass: 0.0, body: 0.0, mids: 0.0, presence: 0.0, air: 0.0, warmth: 0.0, steady: 0.0, soft_s: 0.0, studio: 0.0, clean: 0.0, room: 0.0, hush: 0.0 };

    fn whole(voice: Voice, mut x: Vec<f32>) -> Vec<f32> {
        let mut chain = Chain::new(voice);
        x.chunks_mut(480).for_each(|b| chain.run(b));
        x
    }
    /// The steady second half.
    fn through(voice: Voice, x: Vec<f32>) -> Vec<f32> {
        whole(voice, x).split_off(24_000)
    }
    pub fn read(path: &str) -> Vec<f32> {
        std::fs::read(path).unwrap().as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }
    /// Someone typing: a hard click for each key going down, a softer one coming up, each with the
    /// knock of the desk and a little room.
    fn typing(len: usize, loud: f32) -> Vec<f32> {
        let mut seed = 7u32;
        let (mut x, mut at) = (vec![0.0; len], 2000.0);
        while (at as usize) < len {
            let mut chance = || 0.5 + 0.5 * dice(&mut seed);
            let (hit, pitch, up) = (loud * (0.5 + 0.5 * chance()), 2000.0 + 2500.0 * chance(), at + 3000.0 + 3000.0 * chance());
            let next = at + 4000.0 + 5000.0 * chance();
            for (start, hit) in [(at, hit), (up, hit * 0.5)] {
                let mut plastic = Biquad::band_pass(pitch, 1.2);
                for (i, x) in x.iter_mut().skip(start as usize).take(4800).enumerate() {
                    let t = i as f32 / RATE;
                    let body = (-t * 350.0).exp() + 0.08 * (-t * 40.0).exp();
                    *x += hit * (3.0 * plastic.run(dice(&mut seed)) * body + 0.4 * (TAU * 180.0 * t).sin() * (-t * 90.0).exp());
                }
            }
            at = next;
        }
        x
    }

    #[test]
    fn styles_know_their_place() {
        assert!(PRESETS.iter().enumerate().all(|(i, (_, v))| v.style as usize == i));
    }
    #[test]
    fn effects_off_leaves_the_voice_untouched() {
        let x = sine(300.0, 0.3);
        assert_eq!(whole(Voice { on: false, ..Voice::default() }, x.clone()), x);
    }
    #[test]
    fn each_band_acts_where_it_says() {
        for (i, (name, freq)) in BANDS.into_iter().enumerate() {
            for way in [-1.0, 1.0] {
                let mut v = FLAT;
                *v.band(i) = way;
                let lift = |f| level(&through(v, sine(f, 0.05))) - level(&through(FLAT, sine(f, 0.05)));
                assert!(lift(freq) * way > 6.0, "{name}: {}", lift(freq));
                // Two octaves and a half away, the others hear nothing.
                for far in [freq / 6.0, freq * 6.0].into_iter().filter(|f| (120.0..16_000.0).contains(f)) {
                    assert!(lift(far).abs() < 1.5, "{name} moves {far} Hz by {}", lift(far));
                }
            }
        }
        // 150 Hz too: that is what small speakers can still play.
        assert!(level(&through(Voice { bass: 1.0, ..FLAT }, sine(150.0, 0.05))) - db(0.05) > 9.0);
    }
    #[test]
    fn drawn_curve_matches_the_sound() {
        let v = Voice { bass: 0.7, presence: 0.6, mids: -0.5, ..FLAT };
        for f in [80.0, 140.0, 1000.0, 3500.0, 10_000.0] {
            let heard = level(&through(v, sine(f, 0.05))) - db(0.05);
            assert!((v.response_db(f) - heard).abs() < 0.3, "{f} Hz: drawn {}, heard {heard}", v.response_db(f));
        }
    }
    #[test]
    fn air_brings_back_what_the_microphone_misses() {
        // Nothing above 5 kHz goes in.
        let v = Voice { air: 1.0, ..FLAT };
        let mut only_high = [Biquad::high_pass(8000.0); 2];
        let out: Vec<f32> = through(v, sine(4700.0, 0.1)).into_iter().map(|x| only_high.iter_mut().fold(x, |x, f| f.run(x))).collect();
        assert!(level(&out) > db(0.1) - 24.0, "{}", level(&out));
    }
    #[test]
    fn clean_removes_a_fan() {
        // Low-passed noise, close to a fan or a computer.
        let (mut seed, mut low) = (1u32, 0.0);
        let fan: Vec<f32> = (0..96_000).map(|_| { low += (dice(&mut seed) * 0.05 - low) * 0.03; low }).collect();
        let without = level(&through(FLAT, fan.clone()));
        let after = |clean| without - level(&through(Voice { clean, ..FLAT }, fan.clone()));
        assert!(after(1.0) > 25.0, "only {} dB removed", after(1.0));
        assert!((9.0..14.0).contains(&after(0.5)), "half: {} dB", after(0.5));
    }
    #[test]
    fn whistles_of_the_usb_go_and_notes_stay() {
        // A clock 35 millionths slow, as measured on a real microphone.
        let mut x = vec![0.0; 48_000];
        for k in 1..=10 {
            x.iter_mut().zip(sine(999.965 * k as f32, 1e-4)).for_each(|(x, s)| *x += s);
        }
        let before = level(&x[24_000..]);
        let after = level(&through(FLAT, x));
        assert!(after < before - 15.0, "from {before} to {after} dB");
        for f in [1000.0, 2000.0, 440.0] {
            let kept = level(&through(FLAT, sine(f, 0.2))) - db(0.2);
            assert!(kept.abs() < 0.2, "a held note at {f} Hz moved by {kept} dB");
        }
    }
    #[test]
    fn noise_alone_is_not_made_louder() {
        let (mut seed, mut low) = (1u32, 0.0);
        let room: Vec<f32> = (0..96_000).map(|_| { low += (dice(&mut seed) * 0.02 - low) * 0.03; low }).collect();
        for (name, preset) in PRESETS {
            let v = Voice { clean: 0.0, room: 0.0, hush: 0.0, ..preset };
            let more = level(&through(v, room.clone())) - level(&room[24_000..]);
            // It takes back 20 dB at most, and « Radio » adds a little more.
            assert!(more < 3.0, "{name} adds {more} dB");
        }
    }
    #[test]
    fn typing_is_silenced_when_nobody_speaks() {
        let keys = typing(96_000, 0.3);
        let without = level(&through(FLAT, keys.clone()));
        let after = without - level(&through(PRESETS[0].1, keys));
        assert!(after > 50.0, "only {after} dB removed");
    }
    #[test]
    fn chain_copes_with_any_block_size() {
        let mut chain = Chain::new(Voice::default());
        for size in [441, 480, 1000, 7, 480, 960, 1] {
            let mut block = vec![0.1; size];
            chain.run(&mut block);
            assert!(chain.moments.ready.len() < 2 * HOP && block.len() == size);
        }
    }
    #[test]
    fn auto_finds_what_a_voice_lacks() {
        // One tone per third of octave at the levels of real speech, with its treble turned by `tilt` dB.
        let learn = |tilt: f32, speech: bool| {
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
        let [low, mud, presence, air] = learn(0.0, true).tone_db;
        for (got, taste) in [(low, 0.0), (mud, -1.5), (presence, 2.5), (air, 1.5)] {
            assert!((got - taste).abs() < 0.7, "a balanced voice only gets the studio touch: {got} for {taste}");
        }
        let (dull, sharp) = (learn(-3.0, true), learn(6.0, true));
        let (up, down) = (dull.tone_db[3] - air, sharp.tone_db[3] - air);
        assert!((1.5..3.5).contains(&up) && (-6.5..-4.5).contains(&down), "dull {up}, sharp {down}");
        assert!(dull.level_db > 0.0);
        let noise = learn(-3.0, false);
        assert_eq!((noise.level_db, noise.tone_db), (0.0, [0.0; 4]), "it must not learn from noise");
    }
    #[test]
    fn soft_s_tames_hissing_and_spares_the_voice() {
        let v = Voice { soft_s: 1.0, ..FLAT };
        assert!(level(&through(v, sine(8000.0, 0.2))) - db(0.2) < -4.5);
        for f in [150.0, 1000.0, 3000.0] {
            assert!((level(&through(v, sine(f, 0.2))) - db(0.2)).abs() < 0.6, "{f} Hz changed");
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
        for way in [-1.0, 1.0] {
            let v = Voice { on: true, style: 0, bass: way, body: way, mids: way, presence: way, air: way, warmth: 1.0, steady: 1.0, soft_s: 1.0, studio: 1.0, clean: 1.0, room: 1.0, hush: 1.0 };
            let mut out: Vec<Frame> = through(v, sine(120.0, 1.0)).iter().map(|x| [x * 4.0; 2]).collect();
            Limiter::new().run(&mut out);
            assert!(out.iter().flatten().all(|x| x.is_finite() && x.abs() <= Limiter::CEILING + 1e-4));
        }
    }

    /// Share of `x` that is not a copy of `voice`, in dB under it.
    fn faithful(x: &[f32], voice: &[f32]) -> f32 {
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| *a as f64 * *b as f64).sum::<f64>();
        let k = dot(x, voice) / dot(voice, voice).max(1e-12);
        let off = dot(x, x) - k * k * dot(voice, voice);
        (10.0 * (k * k * dot(voice, voice) / off.max(1e-12)).log10()) as f32
    }
    /// `VELOURS_REF=folder` of recordings `x.clean`: typing over each, in the pauses and under the words.
    #[test]
    #[ignore = "needs recordings"]
    fn measure_typing() {
        let folder = std::env::var("VELOURS_REF").unwrap();
        for path in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "clean")) {
            let raw = read(path.to_str().unwrap());
            // The chain also takes the rumble away: that is not a loss.
            let voice = whole(FLAT, raw.clone());
            let power = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32;
            let loudest = voice.chunks(480).map(power).fold(0.0, f32::max);
            let talk: Vec<bool> = voice.chunks_exact(480).map(|f| power(f) > loudest * 5e-4).collect();
            let pause: Vec<bool> = (0..talk.len()).map(|i| !talk[i.saturating_sub(22)..(i + 4).min(talk.len())].contains(&true)).collect();
            let pick = |x: &[f32], on: &[bool]| -> Vec<f32> { x.chunks_exact(480).zip(on).filter(|(_, on)| **on).flat_map(|(f, _)| f.to_vec()).collect() };
            for loud in [0.0, 0.15, 0.4] {
                let mix: Vec<f32> = raw.iter().zip(typing(raw.len(), loud)).map(|(a, b)| a + b).collect();
                for (name, v) in [("AI", Voice { clean: 1.0, ..FLAT }), ("room, gate too", Voice { clean: 1.0, room: 0.5, hush: 0.5, ..FLAT })] {
                    let out = &whole(v, mix.clone())[DELAY..];
                    println!("TYPING {} keys {loud}: {name:15} pauses {:6.1} -> {:6.1} dB, under words {:5.1} -> {:5.1} dB", path.file_stem().unwrap().display(),
                        db(power(&pick(&mix, &pause)).sqrt()), db(power(&pick(out, &pause)).sqrt()), faithful(&pick(&mix, &talk), &pick(&voice, &talk)), faithful(&pick(out, &talk), &pick(&voice, &talk)));
                }
            }
        }
    }
    /// Runs a raw f32 mono 48 kHz recording through every preset:
    /// `VELOURS_WAV=voice.f32 cargo test --release recording -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a recording"]
    fn recording_through_every_preset() {
        let path = std::env::var("VELOURS_WAV").unwrap();
        let x = read(&path);
        for (name, voice) in PRESETS {
            let (mut y, mut chain) = (x.clone(), Chain::new(voice));
            let start = std::time::Instant::now();
            y.chunks_mut(480).for_each(|b| chain.run(b));
            let cost = start.elapsed().as_secs_f32() / (x.len() as f32 / RATE) * 100.0;
            println!("VOICE {name:10} {cost:.2} % of a core, level {:+.1} dB, tone {:.1?}, peak {:.2}", chain.level_db, chain.tone_db, y.iter().fold(0f32, |m, v| m.max(v.abs())));
            std::fs::write(format!("{path}.{name}"), y.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
        }
    }
}
