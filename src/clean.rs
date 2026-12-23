//! Keeps the voice and nothing else, even under the words. The network is DeepFilterNet 3, by
//! Hendrik Schröter (MIT or Apache-2.0). It runs here on a few loops written for it alone, several
//! times lighter than a general machine learning library. `outils/voix.py` makes its weights.
//!
//! Sound -> spectrum -> one mask over 32 bands -> below 4.8 kHz, where a voice has its harmonics,
//! each frequency is then rebuilt from the five nearest moments -> sound.
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// 10 ms.
pub const HOP: usize = 480;
/// How late the voice comes out: the network looks 20 ms ahead.
pub const DELAY: usize = 3 * HOP;
pub const BINS: usize = HOP + 1;
pub const BANDS: usize = 32;
/// Frequencies rebuilt one by one.
const LOW: usize = 96;
const MOMENTS: usize = 5;
const CH: usize = 64;
const H: usize = 256;
type Map<const N: usize> = [[f32; CH]; N];

/// The weights, read in the order in which they were written.
pub struct Reader(pub &'static [u8]);

impl Reader {
    pub fn plain(&mut self, n: usize) -> Vec<f32> {
        let (now, rest) = self.0.split_at(4 * n);
        self.0 = rest;
        now.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }
    fn matrix(&mut self, ins: usize, outs: usize) -> Matrix {
        let scale = self.plain(ins);
        let (now, rest) = self.0.split_at(ins * outs);
        self.0 = rest;
        Matrix { weights: now, scale, outs }
    }
    fn conv(&mut self) -> Conv {
        Conv { each: self.plain(3 * CH), mix: self.matrix(CH, CH), bias: self.plain(CH) }
    }
    fn gru(&mut self) -> Gru {
        Gru { new: self.matrix(H, 3 * H), old: self.matrix(H, 3 * H), bias: self.plain(6 * H), h: vec![0.0; H] }
    }
    fn skip(&mut self) -> [Vec<f32>; 2] {
        [self.plain(CH), self.plain(CH)]
    }
}

/// Weights of one byte, with a scale for each input. As they are read byte by byte, all of them
/// stay in the processor's own memory, away from the games.
struct Matrix {
    weights: &'static [u8],
    scale: Vec<f32>,
    outs: usize,
}

impl Matrix {
    #[inline(always)]
    fn add(&self, x: &[f32], out: &mut [f32]) {
        self.add_group(0, x, out);
    }
    /// Adds to `out` what the inputs from `first` on give.
    #[inline(always)]
    fn add_group(&self, first: usize, x: &[f32], out: &mut [f32]) {
        let n = self.outs;
        let out = &mut out[..n];
        for (i, x) in x.as_chunks::<4>().0.iter().enumerate() {
            // Half of the network is silent at any moment.
            if *x == [0.0; 4] {
                continue;
            }
            let at = first + 4 * i;
            let k: [f32; 4] = std::array::from_fn(|j| x[j] * self.scale[at + j]);
            let row = |j: usize| &self.weights[(at + j) * n..][..n];
            let (a, b, c, d) = (row(0), row(1), row(2), row(3));
            for o in 0..n {
                let w = |r: &[u8]| r[o] as i8 as f32;
                out[o] += k[0] * w(a) + k[1] * w(b) + k[2] * w(c) + k[3] * w(d);
            }
        }
    }
    /// The input is cut in `groups`, each of which only feeds its own part of the output.
    #[inline(always)]
    fn grouped<const OUT: usize>(&self, groups: usize, x: &[f32]) -> [f32; OUT] {
        let mut out = [0.0; OUT];
        let size = x.len() / groups;
        for g in 0..groups {
            self.add_group(g * size, &x[g * size..][..size], &mut out[g * self.outs..][..self.outs]);
        }
        out
    }
}

#[inline(always)]
fn relu(x: &mut [f32]) {
    x.iter_mut().for_each(|x| *x = x.max(0.0));
}
/// Right to 1e-6, and done eight at a time, unlike the one of the standard library.
#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    let x = x.clamp(-7.905, 7.905);
    let s = x * x;
    let p = ((((((-2.760_768_5e-16 * s + 2.000_188e-13) * s - 8.604_672e-11) * s + 5.122_297e-8) * s + 1.485_722_4e-5) * s + 6.372_619e-4) * s + 4.893_524_6e-3) * x;
    p / (((1.198_258_4e-6 * s + 1.185_347_1e-4) * s + 2.268_434_6e-3) * s + 4.893_525e-3)
}
#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    0.5 + 0.5 * tanh(0.5 * x)
}

/// A filter of three neighbours for each channel, then a mix of the channels.
struct Conv {
    each: Vec<f32>,
    mix: Matrix,
    bias: Vec<f32>,
}

impl Conv {
    #[inline(always)]
    fn mix<const N: usize>(&self, x: &Map<N>) -> Map<N> {
        let mut out = [[0.0; CH]; N];
        for (x, out) in x.iter().zip(&mut out) {
            out.copy_from_slice(&self.bias);
            self.mix.add(x, out);
            relu(out);
        }
        out
    }
    /// `from(f, k)`: where the k-th neighbour of f is.
    #[inline(always)]
    fn run<const I: usize, const O: usize>(&self, x: &Map<I>) -> Map<O> {
        let (stride, mut near) = (I / O, [[0.0; CH]; O]);
        for (f, near) in near.iter_mut().enumerate() {
            for (k, w) in self.each.as_chunks::<CH>().0.iter().enumerate() {
                if let Some(x) = (f * stride + k).checked_sub(1).and_then(|at| x.get(at)) {
                    (0..CH).for_each(|c| near[c] += w[c] * x[c]);
                }
            }
        }
        self.mix(&near)
    }
    /// Twice as many frequencies come out.
    #[inline(always)]
    fn widen<const I: usize, const O: usize>(&self, x: &Map<I>) -> Map<O> {
        let mut near = [[0.0; CH]; O];
        for (f, x) in x.iter().enumerate() {
            for (k, w) in self.each.as_chunks::<CH>().0.iter().enumerate() {
                if let Some(near) = (2 * f + k).checked_sub(1).and_then(|at| near.get_mut(at)) {
                    (0..CH).for_each(|c| near[c] += w[c] * x[c]);
                }
            }
        }
        self.mix(&near)
    }
}

/// Adds what the first half of the network saw at this size.
#[inline(always)]
fn join<const N: usize>([w, bias]: &[Vec<f32>; 2], seen: &Map<N>, to: &mut Map<N>) {
    let (w, bias) = (&w[..CH], &bias[..CH]);
    for (seen, to) in seen.iter().zip(to) {
        (0..CH).for_each(|c| to[c] += (seen[c] * w[c] + bias[c]).max(0.0));
    }
}

/// The memory of the network.
struct Gru {
    new: Matrix,
    old: Matrix,
    bias: Vec<f32>,
    h: Vec<f32>,
}

impl Gru {
    #[inline(always)]
    fn run(&mut self, x: &[f32; H]) -> [f32; H] {
        let (mut a, mut b) = ([0.0; 3 * H], [0.0; 3 * H]);
        a.copy_from_slice(&self.bias[..3 * H]);
        b.copy_from_slice(&self.bias[3 * H..]);
        self.new.add(x, &mut a);
        self.old.add(&self.h, &mut b);
        let mut out = [0.0; H];
        for i in 0..H {
            let keep = sigmoid(a[i] + b[i]);
            let recall = sigmoid(a[H + i] + b[H + i]);
            let fresh = tanh(a[2 * H + i] + recall * b[2 * H + i]);
            out[i] = fresh + keep * (self.h[i] - fresh);
        }
        self.h.copy_from_slice(&out);
        out
    }
}

struct Net {
    /// The last three moments: loudness of the bands, then the low frequencies, real and imaginary.
    bands: [[f32; BANDS]; 3],
    low: [[[f32; LOW]; 2]; 3],
    /// What the network made of the low frequencies at the last five.
    seen: Box<[Map<LOW>; MOMENTS]>,

    e0: [Vec<f32>; 2],
    e: [Conv; 3],
    c: [Conv; 2],
    c_out: Matrix,
    into: Matrix,
    memory: Gru,
    out: Matrix,
    clear: [Vec<f32>; 2],

    mask_in: Matrix,
    mask_memory: [Gru; 2],
    mask_out: Matrix,
    up: [([Vec<f32>; 2], Conv); 3],
    last: [Vec<f32>; 2],
    mask: [Vec<f32>; 2],

    fine_in: Matrix,
    fine_memory: [Gru; 2],
    fine_skip: Matrix,
    fine_near: Vec<f32>,
    fine_mix: [Vec<f32>; 2],
    fine_out: Matrix,
}

struct Answer {
    /// How far the voice stands above the noise, in dB, from -15 to 35.
    clear: f32,
    mask: [f32; BANDS],
    /// For each low frequency, what to take from each of the five moments: real, imaginary.
    fine: [[f32; 2 * MOMENTS]; LOW],
}

impl Net {
    fn new() -> Self {
        let mut r = Reader(include_bytes!("../assets/voix.bin"));
        let net = Net {
            bands: [[0.0; BANDS]; 3],
            low: [[[0.0; LOW]; 2]; 3],
            seen: vec![[[0.0; CH]; LOW]; MOMENTS].into_boxed_slice().try_into().unwrap(),
            e0: [r.plain(9 * CH), r.plain(CH)],
            e: [r.conv(), r.conv(), r.conv()],
            c: [Conv { each: r.plain(9 * CH), mix: r.matrix(CH, CH), bias: r.plain(CH) }, r.conv()],
            c_out: r.matrix(48 * CH, 16),
            into: r.matrix(2 * H, 16),
            memory: r.gru(),
            out: r.matrix(H, 32),
            clear: [r.plain(2 * H), r.plain(1)],
            mask_in: r.matrix(2 * H, 16),
            mask_memory: [r.gru(), r.gru()],
            mask_out: r.matrix(H, 32),
            up: std::array::from_fn(|_| (r.skip(), r.conv())),
            last: r.skip(),
            mask: [r.plain(3 * CH), r.plain(1)],
            fine_in: r.matrix(2 * H, 32),
            fine_memory: [r.gru(), r.gru()],
            fine_skip: r.matrix(2 * H, 16),
            fine_near: r.plain(10 * MOMENTS * 32),
            fine_mix: [r.plain(100), r.plain(10)],
            fine_out: r.matrix(H, 60),
        };
        assert!(r.0.is_empty(), "assets/voix.bin does not match");
        net
    }

    fn think(&mut self) -> Answer {
        #[cfg(target_arch = "x86_64")]
        {
            #[target_feature(enable = "avx2,fma")]
            fn fast(net: &mut Net) -> Answer {
                net.think_here()
            }
            if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
                return unsafe { fast(self) };
            }
        }
        self.think_here()
    }

    /// Always inlined, so that it is compiled once for each kind of processor.
    #[inline(always)]
    fn think_here(&mut self) -> Answer {
        // What it hears.
        let mut e0: Map<BANDS> = [[0.0; CH]; BANDS];
        for (f, e) in e0.iter_mut().enumerate() {
            e.copy_from_slice(&self.e0[1]);
            for (i, w) in self.e0[0].as_chunks::<CH>().0.iter().enumerate() {
                if let Some(x) = (f + i % 3).checked_sub(1).and_then(|at| self.bands[i / 3].get(at)) {
                    (0..CH).for_each(|c| e[c] += w[c] * x);
                }
            }
            relu(e);
        }
        let e1: Map<16> = self.e[0].run(&e0);
        let e2: Map<8> = self.e[1].run(&e1);
        let e3: Map<8> = self.e[2].run(&e2);

        let mut near: Map<LOW> = [[0.0; CH]; LOW];
        for (f, near) in near.iter_mut().enumerate() {
            for (i, w) in self.c[0].each.as_chunks::<CH>().0.iter().enumerate() {
                let Some(at) = (f + i % 3).checked_sub(1).filter(|at| *at < LOW) else { continue };
                let (re, im) = (self.low[i / 3][0][at], self.low[i / 3][1][at]);
                (0..CH / 2).for_each(|c| near[c] += w[c] * re);
                (CH / 2..CH).for_each(|c| near[c] += w[c] * im);
            }
        }
        self.seen.rotate_left(1);
        self.seen[MOMENTS - 1] = self.c[0].mix(&near);
        let c1: Map<48> = self.c[1].run(&self.seen[MOMENTS - 1]);

        let mut x: [f32; 2 * H] = self.c_out.grouped(32, c1.as_flattened());
        relu(&mut x);
        x.iter_mut().zip(e3.as_flattened()).for_each(|(x, e)| *x += e);
        let mut x: [f32; H] = self.into.grouped(16, &x);
        relu(&mut x);
        let x = self.memory.run(&x);
        let mut heard: [f32; 2 * H] = self.out.grouped(16, &x);
        relu(&mut heard);
        let clear = heard.iter().zip(&self.clear[0]).map(|(x, w)| x * w).sum::<f32>() + self.clear[1][0];

        // The mask over the bands.
        let mut x: [f32; H] = self.mask_in.grouped(16, &heard);
        relu(&mut x);
        for memory in &mut self.mask_memory {
            x = memory.run(&x);
        }
        let mut x: [f32; 2 * H] = self.mask_out.grouped(16, &x);
        relu(&mut x);
        let mut m3: Map<8> = std::array::from_fn(|f| std::array::from_fn(|c| x[f * CH + c]));
        join(&self.up[0].0, &e3, &mut m3);
        let mut m2: Map<8> = self.up[0].1.run(&m3);
        join(&self.up[1].0, &e2, &mut m2);
        let mut m1: Map<16> = self.up[1].1.widen(&m2);
        join(&self.up[2].0, &e1, &mut m1);
        let mut m0: Map<BANDS> = self.up[2].1.widen(&m1);
        join(&self.last, &e0, &mut m0);
        let mask = std::array::from_fn(|f| {
            let near = self.mask[0].as_chunks::<CH>().0.iter().enumerate().filter_map(|(k, w)| Some((w, m0.get((f + k).checked_sub(1)?)?)));
            sigmoid(near.map(|(w, x)| w.iter().zip(x).map(|(w, x)| w * x).sum::<f32>()).sum::<f32>() + self.mask[1][0])
        });

        // The low frequencies, one by one.
        let mut x: [f32; H] = self.fine_in.grouped(8, &heard);
        relu(&mut x);
        for memory in &mut self.fine_memory {
            x = memory.run(&x);
        }
        let skip: [f32; H] = self.fine_skip.grouped(16, &heard);
        x.iter_mut().zip(skip).for_each(|(x, s)| *x += s);
        let mut flat: [f32; 10 * LOW] = self.fine_out.grouped(16, &x);
        flat.iter_mut().for_each(|x| *x = tanh(*x));
        let fine = std::array::from_fn(|f| {
            let near: [f32; 10] = std::array::from_fn(|o| {
                let mut sum = [0.0; 8];
                for (t, w) in self.fine_near[o * MOMENTS * 32..].as_chunks::<32>().0.iter().take(MOMENTS).enumerate() {
                    let x = &self.seen[t][f][if o < 5 { 0 } else { 32 }..][..32];
                    for (w, x) in w.as_chunks::<8>().0.iter().zip(x.as_chunks::<8>().0) {
                        (0..8).for_each(|i| sum[i] += w[i] * x[i]);
                    }
                }
                sum.iter().sum()
            });
            let mut mixed: [f32; 10] = std::array::from_fn(|o| self.fine_mix[1][o]);
            for (x, w) in near.iter().zip(self.fine_mix[0].as_chunks::<10>().0) {
                (0..10).for_each(|o| mixed[o] += w[o] * x);
            }
            std::array::from_fn(|o| flat[f * 10 + o] + mixed[o].max(0.0))
        });
        Answer { clear: sigmoid(clear) * 50.0 - 15.0, mask, fine }
    }
}

/// How many of the 481 frequencies each band holds, as an ear would cut them.
fn bands() -> [usize; BANDS] {
    let erb = |hz: f32| 9.265 * (hz / (24.7 * 9.265)).ln_1p();
    let hz = |erb: f32| 24.7 * 9.265 * ((erb / 9.265).exp() - 1.0);
    let step = erb(24_000.0) / BANDS as f32;
    let (mut before, mut over) = (0i32, 0i32);
    let mut sizes = std::array::from_fn(|i| {
        let end = (hz((i + 1) as f32 * step) / 50.0).round() as i32;
        let size = (end - before - over).max(2);
        over = size - (end - before - over);
        before = end;
        size as usize
    });
    sizes[BANDS - 1] = BINS - sizes[..BANDS - 1].iter().sum::<usize>();
    sizes
}

/// A room answers for a while after each sound. What is heard now but was already there 50 ms ago,
/// and has only been fading since, is the room and not the voice.
struct Room {
    /// Power of each frequency, smoothed, over the last moments.
    past: [[f32; BINS]; 5],
    left: [f32; BINS],
    gain: [f32; BINS],
}

impl Room {
    fn new() -> Box<Self> {
        Box::new(Room { past: [[0.0; BINS]; 5], left: [0.0; BINS], gain: [1.0; BINS] })
    }
    fn run(&mut self, sound: &mut [Complex32], amount: f32) {
        // It loses 60 dB in half a second.
        let fade = 10f32.powf(-6.0 * 0.01 / 0.5);
        let power: [f32; BINS] = std::array::from_fn(|f| sound[f].norm_sqr());
        for f in 0..BINS {
            self.left[f] = (self.left[f] * fade).max(self.past[0][f] * 0.25 * amount);
        }
        let last = self.past[4];
        self.past.rotate_left(1);
        for f in 0..BINS {
            self.past[4][f] = 0.5 * (last[f] + power[f]) + 1e-30;
            let around = 0.25 * (power[f.max(1) - 1] + power[(f + 1).min(BINS - 1)]) + 0.5 * power[f];
            let wanted = (1.0 - self.left[f] / (around + 1e-20)).max(0.01).sqrt();
            self.gain[f] = if wanted > self.gain[f] { wanted } else { 0.6 * self.gain[f] + 0.4 * wanted };
            sound[f] *= self.gain[f];
        }
    }
}

pub struct Cleaner {
    net: Net,
    bands: [usize; BANDS],
    window: Vec<f32>,
    there: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
    work: Vec<Complex32>,
    /// The previous 10 ms that came in, and the half already made of the next that goes out.
    before: Vec<f32>,
    after: Vec<f32>,
    /// Usual loudness of each band and frequency, so that the network always hears at one volume.
    usual: [f32; BANDS],
    usual_low: [f32; LOW],
    past: [Vec<Complex32>; MOMENTS],
    room: Box<Room>,
    /// Moments of pure silence in a row: there is nothing to clean then, nor to spend.
    silent: usize,
}

impl Cleaner {
    pub fn new() -> Self {
        let mut plans = RealFftPlanner::new();
        let (there, back) = (plans.plan_fft_forward(2 * HOP), plans.plan_fft_inverse(2 * HOP));
        let half = std::f64::consts::FRAC_PI_2;
        let line = |from: f32, to: f32, i: usize, n: usize| from + (to - from) * i as f32 / (n - 1) as f32;
        Cleaner {
            net: Net::new(),
            bands: bands(),
            window: (0..2 * HOP).map(|i| (half * (half * (i as f64 + 0.5) / HOP as f64).sin().powi(2)).sin() as f32).collect(),
            work: vec![Complex32::default(); there.get_scratch_len().max(back.get_scratch_len())],
            there,
            back,
            before: vec![0.0; HOP],
            after: vec![0.0; HOP],
            usual: std::array::from_fn(|i| line(-60.0, -90.0, i, BANDS)),
            usual_low: std::array::from_fn(|i| line(0.001, 0.0001, i, LOW)),
            past: std::array::from_fn(|_| vec![Complex32::default(); BINS]),
            room: Room::new(),
            silent: MOMENTS + 1,
        }
    }

    /// Cleans 10 ms in place; what comes out is `DELAY` samples old. `amount` and `room`, from 0 to
    /// 1, are how much of the noise and of the echo of the room to remove. Returns how far the
    /// voice stands above the noise, in dB, from -15 (no voice) to 35 (no noise).
    pub fn run(&mut self, sound: &mut [f32], amount: f32, room: f32) -> f32 {
        self.silent = if sound.iter().all(|x| x.abs() < 1e-7) { (self.silent + 1).min(1000) } else { 0 };
        if self.silent > MOMENTS + 1 {
            sound.fill(0.0);
            return -15.0;
        }
        let mut wave: Vec<f32> = self.before.iter().chain(&*sound).zip(&self.window).map(|(x, w)| x * w).collect();
        self.before.copy_from_slice(sound);
        self.past.rotate_left(1);
        let now = &mut self.past[MOMENTS - 1];
        self.there.process_with_scratch(&mut wave, now, &mut self.work).unwrap();
        now.iter_mut().for_each(|z| *z *= 1.0 / (2 * HOP) as f32);

        const SLOW: f32 = 0.99;
        self.net.bands.rotate_left(1);
        self.net.low.rotate_left(1);
        let mut at = 0;
        for ((x, usual), n) in self.net.bands[2].iter_mut().zip(&mut self.usual).zip(self.bands) {
            let power = now[at..at + n].iter().map(|z| z.norm_sqr()).sum::<f32>() / n as f32;
            at += n;
            let loud = 10.0 * (power + 1e-10).log10();
            *usual = loud * (1.0 - SLOW) + *usual * SLOW;
            *x = (loud - *usual) / 40.0;
        }
        for (i, (z, usual)) in now.iter().zip(&mut self.usual_low).enumerate() {
            *usual = z.norm() * (1.0 - SLOW) + *usual * SLOW;
            let k = 1.0 / usual.sqrt();
            self.net.low[2][0][i] = z.re * k;
            self.net.low[2][1][i] = z.im * k;
        }
        let Answer { clear, mask, fine } = self.net.think();

        // The answer is about the moment two steps back, which now has its future.
        let mut out = self.past[MOMENTS - 3].clone();
        let mut at = 0;
        for (n, k) in self.bands.into_iter().zip(mask) {
            out[at..at + n].iter_mut().for_each(|z| *z *= k);
            at += n;
        }
        for (f, take) in fine.iter().enumerate() {
            out[f] = self.past.iter().zip(take.as_chunks::<2>().0).map(|(past, [re, im])| past[f] * Complex32::new(*re, *im)).sum();
        }
        self.room.run(&mut out, room);
        if amount < 1.0 {
            // Squared, so that the slider feels even: 80 % leaves 28 dB less noise, not 14.
            let left = (1.0 - amount).powi(2);
            out.iter_mut().zip(&self.past[MOMENTS - 3]).for_each(|(z, dry)| *z += (dry - *z) * left);
        }
        (out[0].im, out[HOP].im) = (0.0, 0.0);
        self.back.process_with_scratch(&mut out, &mut wave, &mut self.work).unwrap();
        for i in 0..HOP {
            sound[i] = wave[i] * self.window[i] + self.after[i];
            self.after[i] = wave[HOP + i] * self.window[HOP + i];
        }
        clear
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_tanh_is_right() {
        for i in -1000..=1000 {
            let x = i as f32 / 100.0;
            assert!((tanh(x) - x.tanh()).abs() < 2e-6, "{x}: {} for {}", tanh(x), x.tanh());
        }
    }
    #[test]
    fn bands_cover_everything() {
        let sizes = bands();
        assert_eq!((sizes.iter().sum::<usize>(), sizes[0], sizes.iter().min()), (BINS, 2, Some(&2)));
    }
    /// `VELOURS_REF=folder`: every file there that has a twin `.full`, made by the original engine.
    #[test]
    #[ignore = "needs the recordings made by the original engine"]
    fn measure_against_the_original() {
        let read = |p: &std::path::Path| -> Vec<f32> { std::fs::read(p).unwrap().as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect() };
        for path in std::fs::read_dir(std::env::var("VELOURS_REF").unwrap()).unwrap().map(|f| f.unwrap().path()) {
            let twin = std::path::PathBuf::from(format!("{}.full", path.display()));
            if !twin.exists() {
                continue;
            }
            let (mut x, wanted) = (read(&path), read(&twin));
            let (mut cleaner, mut worst) = (Cleaner::new(), 0f32);
            let start = std::time::Instant::now();
            for b in x.chunks_exact_mut(HOP) {
                let t = std::time::Instant::now();
                cleaner.run(b, 1.0, 0.0);
                worst = worst.max(t.elapsed().as_secs_f32() * 1000.0);
            }
            let spent = start.elapsed().as_secs_f32() / (x.len() as f32 / 48_000.0) * 100.0;
            let (mut same, mut off) = (0f64, 0f64);
            for (a, b) in x.iter().zip(&wanted) {
                same += (*b as f64).powi(2);
                off += (*a as f64 - *b as f64).powi(2);
            }
            println!("CLEAN {}: {:.1} dB alike, {spent:.2} % of a core, worst {worst:.2} ms", path.file_name().unwrap().display(), 10.0 * (same / off).log10());
            std::fs::write(format!("{}.moi", path.display()), x.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
        }
    }
}
