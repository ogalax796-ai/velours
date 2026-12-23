//! The sound of the PC, treated for the headset. Stereo, 48 kHz.
use crate::dsp::{Biquad, Frame, Leveller, Line, RATE, Steady, calm, db, gain, round_off, smoothing};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ear {
    pub on: bool,
    /// The ready-made style it started from.
    pub style: u8,
    /// Tone, from -1 to 1.
    pub bass: f32,
    pub warmth: f32,
    pub mids: f32,
    pub speech: f32,
    pub detail: f32,
    pub treble: f32,
    /// The rest goes from 0 to 1. The sound all around instead of inside the head, and in what room.
    pub cinema: f32,
    pub hall: f32,
    pub width: f32,
    pub steady: f32,
    /// Brings up what is faint: footsteps, whispers.
    pub faint: f32,
    /// Lets each ear hear a little of the other side, as with speakers: less tiring.
    pub relax: f32,
    /// From -1, only the left, to 1.
    pub balance: f32,
}

impl Default for Ear {
    fn default() -> Self {
        Ear { on: false, ..EAR_PRESETS[1].1 }
    }
}

const fn ear(style: u8, [bass, warmth, mids, speech, detail, treble]: [f32; 6], [cinema, hall, width]: [f32; 3], [steady, faint, relax]: [f32; 3]) -> Ear {
    Ear { on: true, style, bass, warmth, mids, speech, detail, treble, cinema, hall, width, steady, faint, relax, balance: 0.0 }
}

pub const EAR_PRESETS: [(&str, Ear); 12] = [
    ("Neutre", ear(0, [0.0; 6], [0.0, 0.4, 0.0], [0.0; 3])),
    ("Musique", ear(1, [0.4, 0.05, -0.2, 0.1, 0.2, 0.35], [0.0, 0.4, 0.3], [0.1, 0.0, 0.1])),
    ("Basses +", ear(2, [0.8, 0.0, -0.1, 0.0, 0.0, 0.15], [0.0, 0.4, 0.1], [0.1, 0.0, 0.0])),
    ("Rap", ear(3, [1.0, 0.1, -0.2, 0.3, 0.15, 0.25], [0.0, 0.4, 0.2], [0.2, 0.0, 0.0])),
    ("Rock", ear(4, [0.45, 0.15, -0.3, 0.3, 0.35, 0.35], [0.0, 0.4, 0.3], [0.1, 0.0, 0.0])),
    ("Électro", ear(5, [0.9, -0.15, -0.3, 0.1, 0.3, 0.5], [0.25, 0.3, 0.5], [0.1, 0.0, 0.0])),
    ("Jeu", ear(6, [0.1, -0.1, 0.0, 0.4, 0.4, 0.3], [0.35, 0.3, 0.4], [0.3, 0.4, 0.0])),
    ("Pas et tirs", ear(7, [-0.5, 0.1, 0.1, 0.6, 0.6, 0.2], [0.0, 0.3, 0.4], [0.5, 1.0, 0.0])),
    ("Film", ear(8, [0.5, 0.05, 0.0, 0.4, 0.1, 0.15], [0.7, 0.6, 0.3], [0.4, 0.2, 0.0])),
    ("Voix claires", ear(9, [-0.4, -0.1, 0.15, 0.8, 0.3, 0.0], [0.0, 0.4, 0.0], [0.6, 0.3, 0.0])),
    ("Nuit", ear(10, [-0.2, 0.0, 0.0, 0.3, 0.0, -0.2], [0.0, 0.4, 0.0], [1.0, 0.5, 0.2])),
    ("Doux", ear(11, [0.3, 0.2, 0.1, -0.3, -0.4, -0.4], [0.0, 0.4, 0.1], [0.2, 0.0, 0.5])),
];

/// The six handles of the tone, and where they act most.
pub const EAR_BANDS: [(&str, f32); 6] = [("Basses", 60.0), ("Chaleur", 300.0), ("Médiums", 900.0), ("Voix", 2600.0), ("Détails", 6000.0), ("Aigus", 14_000.0)];

impl Ear {
    pub fn band(&mut self, i: usize) -> &mut f32 {
        [&mut self.bass, &mut self.warmth, &mut self.mids, &mut self.speech, &mut self.detail, &mut self.treble].into_iter().nth(i).unwrap()
    }
    /// All but the bass, which has its own path, see `Bass`.
    fn filters(&self) -> [Biquad; 5] {
        [
            Biquad::peak(300.0, 0.7, self.warmth * 9.0),
            Biquad::peak(900.0, 0.7, self.mids * 10.0),
            Biquad::peak(2600.0, 0.9, self.speech * 11.0),
            Biquad::peak(6000.0, 1.1, self.detail * 10.0),
            Biquad::shelf(10_500.0, self.treble * 13.0, true),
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

/// Moves the sound out of the head, as in a cinema. The sides are spread, the walls of a room
/// answer from where they stand, and what they send back dies slowly behind. Each answer reaches
/// the far ear a little later and duller than the near one: that is how one hears where it comes
/// from. What is in the middle (voices) and the bass stay as they are.
struct Cinema {
    /// The last 85 ms, without the bass: it would pile up in the room.
    past: [Line; 2],
    thin: [Biquad; 2],
    low: Frame,
    dull: [Frame; Self::WALLS.len()],
    tail: [(Line, f32); 4],
    /// They glide, so that nothing clicks.
    amount: f32,
    size: f32,
}

impl Cinema {
    /// Where each wall stands, from -1 (left) to 1, after how many milliseconds it answers, how loudly.
    const WALLS: [(f32, f32, f32); 8] = [
        (-0.85, 6.1, 0.30), (0.85, 7.3, 0.30), (0.25, 10.7, 0.22), (-0.3, 13.1, 0.20), (1.0, 17.9, 0.19), (-1.0, 19.3, 0.19), (0.6, 26.3, 0.13), (-0.6, 29.9, 0.13),
    ];
    const TAIL: [f32; 4] = [31.7, 37.3, 41.1, 47.9];

    fn new() -> Self {
        Cinema { past: [Line::new(4096), Line::new(4096)], thin: [Biquad::high_pass(220.0); 2], low: [0.0; 2], dull: Default::default(), tail: std::array::from_fn(|_| (Line::new(4096), 0.0)), amount: 0.0, size: 1.0 }
    }
    fn run(&mut self, f: Frame, ear: &Ear) -> Frame {
        self.amount += (ear.cinema - self.amount) * smoothing(30.0);
        self.size += (0.6 + 1.5 * ear.hall - self.size) * smoothing(200.0);
        let split = 1.0 - (-TAU * 160.0 / RATE).exp();
        let high: Frame = std::array::from_fn(|i| {
            self.low[i] += (f[i] - self.low[i]) * split;
            f[i] - self.low[i]
        });
        for i in 0..2 {
            self.past[i].push(self.thin[i].run(f[i]));
        }
        if self.amount < 1e-4 {
            return f;
        }
        let mut room = [0.0; 2];
        let mut sent = 0.0;
        for ((at, ms, k), dull) in Self::WALLS.iter().zip(&mut self.dull) {
            let (side, late) = ((*at > 0.0) as usize, (ms * 48.0 * self.size) as usize);
            let line = &self.past[side];
            let far = at.abs();
            let (near_x, far_x) = (line.back(late), line.back(late + (31.0 * far) as usize));
            dull[0] += (near_x - dull[0]) * 0.55;
            dull[1] += (far_x - dull[1]) * (0.55 - 0.4 * far);
            room[side] += dull[0] * k;
            room[1 - side] += dull[1] * k * (1.0 - 0.35 * far);
            sent += dull[0] * k;
        }
        // The room itself: four long echoes that feed each other.
        let heard: [f32; 4] = std::array::from_fn(|i| {
            let (line, soft) = &mut self.tail[i];
            *soft += (line.back((Self::TAIL[i] * 48.0 * self.size.min(1.7)) as usize) - *soft) * 0.4 + 1e-18;
            *soft
        });
        let sum: f32 = heard.iter().sum::<f32>() * 0.5;
        let lasts = 0.2 + 0.9 * ear.hall * ear.hall;
        for (i, (line, _)) in self.tail.iter_mut().enumerate() {
            let fade = 10f32.powf(-3.0 * Self::TAIL[i] * self.size.min(1.7) / 1000.0 / lasts);
            line.push(sent * 0.6 + (heard[i] - sum) * fade);
        }
        room[0] += 0.8 * (heard[0] - heard[2]);
        room[1] += 0.8 * (heard[1] - heard[3]);
        let side = (high[0] - high[1]) / 2.0;
        [0, 1].map(|ear| f[ear] + (0.6 * if ear == 0 { side } else { -side } + 0.85 * room[ear]) * self.amount)
    }
}

/// What is faint in the part of the scale where footsteps and whispers are, brought up. What is
/// already loud, and the hiss under everything, stay where they are.
struct Faint {
    band: [[Biquad; 2]; 2],
    loud: f32,
    lift: f32,
}

impl Faint {
    fn new() -> Self {
        Faint { band: [[Biquad::high_pass(900.0), Biquad::low_pass(9000.0)]; 2], loud: 0.0, lift: 0.0 }
    }
    fn run(&mut self, f: Frame, amount: f32, tick: usize) -> Frame {
        let part = [0, 1].map(|i| self.band[i].iter_mut().fold(f[i], |x, b| b.run(x)));
        let now = part[0].abs().max(part[1].abs());
        self.loud += (now - self.loud) * if now > self.loud { smoothing(3.0) } else { smoothing(120.0) };
        if tick % 16 == 0 {
            let loud = db(self.loud);
            let wanted = ((-30.0 - loud) * 0.6).clamp(0.0, 14.0) * ((loud + 82.0) / 12.0).clamp(0.0, 1.0);
            self.lift = gain(wanted * amount) - 1.0;
        }
        [0, 1].map(|i| f[i] + part[i] * self.lift)
    }
}

/// The whole chain: cinema, faint sounds, levelling, tone, width, bass, rest, balance, then a limiter so
/// that big boosts never crackle.
pub struct EarChain {
    ear: Ear,
    around: Cinema,
    faint: Faint,
    eq: [[Biquad; 5]; 2],
    level: Leveller,
    bass: Bass,
    /// What each ear lets through to the other, 0.3 ms late.
    cross: [(f32, Line); 2],
    hold: f32,
    room: f32,
    used: bool,
}

impl EarChain {
    const ROUNDED: f32 = 1.25;

    pub fn new(ear: Ear) -> Self {
        EarChain {
            ear,
            around: Cinema::new(),
            faint: Faint::new(),
            eq: [ear.filters(); 2],
            level: Leveller::default(),
            bass: Bass::new(),
            cross: [(0.0, Line::new(16)), (0.0, Line::new(16))],
            hold: 1.0,
            room: Self::room(&ear),
            used: false,
        }
    }
    /// Turns down a little before boosting the mids or highs. The bass has its own path.
    fn room(ear: &Ear) -> f32 {
        let boost = [300.0, 900.0, 2600.0, 6000.0, 14_000.0]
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
        let e = self.ear;
        // The PC has no background noise to bring up: give back nearly all that levelling takes.
        let steady = Steady::new(e.steady, -6.0, 0.8);
        let (boost, amount) = (e.bass_gain(), (e.bass.abs() * 20.0).min(1.0));
        let (release, recover) = (smoothing(150.0), smoothing(50.0));
        let through = 1.0 - (-TAU * 700.0 / RATE).exp();
        let turn = [1.0 - e.balance.max(0.0), 1.0 + e.balance.min(0.0)];
        // It keeps running until it has faded out, then forgets the sound still inside, or it would
        // come back next time.
        let used = e.cinema > 0.0 || self.used && self.around.amount > 1e-4;
        if self.used && !used {
            self.around = Cinema::new();
        }
        self.used = used;
        for (tick, f) in block.iter_mut().enumerate() {
            if self.used {
                *f = self.around.run(*f, &e);
            }
            if e.faint > 0.0 {
                *f = self.faint.run(*f, e.faint, tick);
            }
            // Before the boost: more bass must not make the leveller turn everything down.
            let level = if e.steady > 0.0 { self.level.run(f[0].abs().max(f[1].abs()), &steady) } else { 1.0 };
            for (x, eq) in f.iter_mut().zip(&mut self.eq) {
                *x = eq.iter_mut().fold(*x * self.room * level, |x, b| b.run(x));
            }
            let (mid, side) = ((f[0] + f[1]) / 2.0, (f[0] - f[1]) / 2.0 * (1.0 + e.width));
            *f = self.bass.run([mid + side, mid - side], boost, amount, release);
            if e.relax > 0.0 {
                for (x, (low, line)) in f.iter().zip(&mut self.cross) {
                    *low += (x - *low) * through + 1e-18;
                    line.push(*low);
                }
                *f = [0, 1].map(|i| f[i] + 0.42 * e.relax * (self.cross[1 - i].1.back(14) - self.cross[i].1.back(14)));
            }
            // Short peaks are rounded off, only what goes further turns the sound down for a moment.
            let peak = f[0].abs().max(f[1].abs());
            self.hold = (self.hold + (1.0 - self.hold) * recover).min(Self::ROUNDED / peak.max(Self::ROUNDED));
            *f = [0, 1].map(|i| round_off(f[i] * self.hold) * turn[i]);
        }
        calm(self.eq.iter_mut().flatten().chain(self.bass.split.iter_mut().flatten()).chain(self.faint.band.iter_mut().flatten()).chain(&mut self.around.thin));
        for z in self.around.low.iter_mut().chain(self.around.dull.iter_mut().flatten()).filter(|z| z.abs() < 1e-15) {
            *z = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::tests::{dice, level, sine};

    const NEUTRAL: Ear = EAR_PRESETS[0].1;

    /// The steady part, after half a second.
    fn run(ear: Ear, x: &[Frame]) -> Vec<Frame> {
        let (mut y, mut chain) = (x.to_vec(), EarChain::new(ear));
        y.chunks_mut(480).for_each(|b| chain.run(b));
        y.split_off(24_000)
    }
    fn both(left: Vec<f32>, right: Vec<f32>) -> Vec<Frame> {
        left.into_iter().zip(right).map(|(l, r)| [l, r]).collect()
    }
    fn side(x: &[Frame], i: usize) -> f32 {
        level(&x.iter().map(|f| f[i]).collect::<Vec<_>>())
    }
    /// The middle (1.0) or the sides (-1.0).
    fn part(x: &[Frame], sign: f32) -> f32 {
        level(&x.iter().map(|f| (f[0] + sign * f[1]) / 2.0).collect::<Vec<_>>())
    }
    fn noise(seed: &mut u32, same: bool) -> Vec<Frame> {
        (0..96_000).map(|_| { let l = dice(seed) * 0.1; [l, if same { l } else { dice(seed) * 0.1 }] }).collect()
    }

    #[test]
    fn styles_know_their_place() {
        assert!(EAR_PRESETS.iter().enumerate().all(|(i, (_, e))| e.style as usize == i));
    }
    #[test]
    fn headset_tones_width_and_ceiling() {
        let tone = both(sine(300.0, 0.3), sine(300.0, 0.3));
        assert!(run(NEUTRAL, &tone).iter().zip(&tone[24_000..]).all(|(a, b)| (a[0] - b[0]).abs() < 1e-3), "neutral changes nothing");
        // Only the left plays: widening pushes the opposite sound to the right.
        let left = both(sine(500.0, 0.1), vec![0.0; 48_000]);
        let wide = run(Ear { width: 1.0, ..NEUTRAL }, &left);
        assert!(side(&wide, 0) > db(0.1) + 2.0 && side(&wide, 1) > -35.0);
        for (name, ear) in EAR_PRESETS {
            let loud = run(ear, &both(sine(60.0, 1.0), sine(60.0, -1.0)));
            assert!(loud.iter().flatten().all(|x| x.abs() <= 1.0), "{name} clips");
        }
    }
    #[test]
    fn each_band_acts_where_it_says() {
        for (i, (name, freq)) in EAR_BANDS.into_iter().enumerate() {
            for way in [-1.0, 1.0] {
                let mut ear = NEUTRAL;
                *ear.band(i) = way;
                let (real, drawn) = (note_lift(ear, freq, 0.02), ear.response_db(freq));
                assert!(drawn * way > 6.0, "{name}: {drawn}");
                // A boost of the highs leaves itself a little room.
                assert!((real - drawn).abs() < 0.3 + 0.2 * drawn.abs(), "{name}: {real} but the curve shows {drawn}");
            }
        }
    }
    #[test]
    fn cinema_opens_the_sides_and_spares_voices_and_bass() {
        let mut seed = 1u32;
        let (middle, stereo) = (noise(&mut seed, true), noise(&mut seed, false));
        for hall in [0.0, 0.5, 1.0] {
            let on = Ear { cinema: 1.0, hall, ..NEUTRAL };
            let (voice, music) = (run(on, &middle), run(on, &stereo));
            let (same, wider, room) = (part(&voice, 1.0) - part(&middle, 1.0), part(&music, -1.0) - part(&stereo, -1.0), part(&voice, 1.0) - part(&voice, -1.0));
            println!("CINEMA hall {hall}: middle {same:+.1} dB, its room {room:.1} dB under, sides {wider:+.1} dB");
            assert!(same.abs() < 1.3 && wider > 3.0 && (6.0..20.0).contains(&room), "middle {same}, sides {wider}, room {room}");
            let low: Vec<Frame> = sine(50.0, 0.2).iter().map(|x| [*x; 2]).collect();
            assert!((part(&run(on, &low), 1.0) - part(&low, 1.0)).abs() < 1.0);
            assert!(run(on, &song(true)).iter().flatten().all(|x| x.abs() <= 1.0));
        }
        // A bigger hall lasts longer after the sound has stopped.
        let mut stops = noise(&mut seed, false);
        stops[48_000..].fill([0.0; 2]);
        let after = |hall| part(&run(Ear { cinema: 1.0, hall, ..NEUTRAL }, &stops)[24_000 + 7200..24_000 + 12_000], 1.0);
        assert!(after(1.0) > after(0.2) + 12.0, "{} {}", after(1.0), after(0.2));
    }
    #[test]
    fn cinema_switches_without_a_click() {
        let x: Vec<Frame> = sine(300.0, 0.3).iter().map(|x| [*x, -*x]).collect();
        let step = |every: usize| {
            let (mut y, mut chain) = (x.clone(), EarChain::new(NEUTRAL));
            for (i, b) in y.chunks_mut(480).enumerate() {
                chain.set(Ear { cinema: (i / every % 2 == 1 || every == 1) as u8 as f32, ..NEUTRAL });
                chain.run(b);
            }
            y.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max)
        };
        // Never steeper while it switches than when it stays on.
        assert!(step(25) < 1.1 * step(1), "{} against {}", step(25), step(1));
    }
    #[test]
    fn cinema_forgets_the_old_sound() {
        let (on, mut chain, mut seed) = (Ear { cinema: 1.0, hall: 1.0, ..NEUTRAL }, EarChain::new(NEUTRAL), 1u32);
        let mut hear = |ear: Ear, mut x: Vec<Frame>| {
            chain.set(ear);
            x.chunks_mut(480).for_each(|b| chain.run(b));
            x.iter().flatten().fold(0f32, |m, x| m.max(x.abs()))
        };
        assert!(hear(on, noise(&mut seed, false)) > 0.05);
        hear(NEUTRAL, vec![[0.0; 2]; 48_000]);
        let ghost = hear(on, vec![[0.0; 2]; 48_000]);
        assert!(ghost < 1e-6, "{ghost}");
    }
    #[test]
    fn footsteps_come_up_and_the_rest_stays() {
        let lift = |freq, amp| note_lift(Ear { faint: 1.0, ..NEUTRAL }, freq, gain(amp));
        assert!(lift(2500.0, -50.0) > 8.0, "a faint step: {}", lift(2500.0, -50.0));
        for (freq, amp) in [(2500.0, -15.0), (2500.0, -90.0), (100.0, -50.0)] {
            assert!(lift(freq, amp).abs() < 1.0, "{freq} Hz at {amp} dB moves by {}", lift(freq, amp));
        }
    }
    #[test]
    fn relaxed_listening_brings_the_far_ear_in() {
        let ear = Ear { relax: 1.0, ..NEUTRAL };
        let left = run(ear, &both(sine(200.0, 0.1), vec![0.0; 48_000]));
        assert!((2.0..9.0).contains(&(side(&left, 0) - side(&left, 1))), "{}", side(&left, 0) - side(&left, 1));
        // What is in the middle stays exactly as it was.
        assert!(note_lift(ear, 400.0, 0.1).abs() < 0.1 && note_lift(ear, 5000.0, 0.1).abs() < 0.1);
    }
    #[test]
    fn balance_turns_one_side_down() {
        let out = run(Ear { balance: 0.5, ..NEUTRAL }, &both(sine(400.0, 0.1), sine(400.0, 0.1)));
        assert!((side(&out, 1) - db(0.1)).abs() < 0.1 && (side(&out, 0) - db(0.05)).abs() < 0.1);
    }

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
                let hat = hiss.run(dice(&mut seed)) * (-((t * 4.0).fract() as f32) * 8.0).exp();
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
        for (name, ear) in [("50 %", Ear { bass: 0.5, ..NEUTRAL }), ("100 %", Ear { bass: 1.0, ..NEUTRAL })].into_iter().chain(EAR_PRESETS) {
            let (mut y, mut chain) = (x.to_vec(), EarChain::new(ear));
            let start = std::time::Instant::now();
            y.chunks_mut(480).for_each(|b| chain.run(b));
            let cost = start.elapsed().as_secs_f32() / (x.len() as f32 / RATE) * 100.0;
            let after = weigh(&y);
            println!("BASS {name:13} loudness {:+5.1}  lows {:+5.1}  rest {:+5.1}  peak {:.2}  {cost:.2} % of a core", after[0] - before[0], after[1] - before[1], after[2] - before[2], y.iter().flatten().fold(0f32, |m, v| m.max(v.abs())));
        }
    }
    #[test]
    fn headset_bass_is_added_without_turning_the_rest_down() {
        let lift = |bass: f32, loud: bool| {
            let x = song(loud);
            let (mut y, mut chain) = (x.clone(), EarChain::new(Ear { bass, ..NEUTRAL }));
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
        side(&run(ear, &both(sine(freq, amp), sine(freq, amp))), 0) - db(amp)
    }
    #[test]
    fn every_bass_note_gets_the_same_boost() {
        let ear = Ear { bass: 0.8, ..NEUTRAL };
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
}
