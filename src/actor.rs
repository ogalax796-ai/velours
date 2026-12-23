//! A real voice: somebody else says the words. The networks are those of Beatrice 2, by Project
//! Beatrice (MIT), and the voices readers of LibriTTS-R (CC BY 4.0). They run here on the loops of
//! the noise removal, on the processor alone. `outils/vraies_voix.py` makes their weights, which
//! are fetched the first time a real voice is chosen: they weigh as much as Velours.
//!
//! Sound -> what is said, whoever says it -> the same said by the reader, as a mouth (one filter
//! every 10 ms), a breath, and a room -> beats of the vocal cords on the wanted note -> sound.
use crate::clean::{Reader, sigmoid, tanh};
use crate::morph::{Finish, Layer, Morph, Plan, Singer};
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::{PI, TAU};
use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

/// The readers, numbered from 1: women first, then men.
pub const WOMEN: u8 = 6;
pub const MEN: u8 = 6;
const READERS: usize = (WOMEN + MEN) as usize;
/// The two halves of the weights together.
const SIZE: usize = 10_768_592;
/// What they add up to, so that half a file or another version is never spoken.
const SUM: u64 = 0x29facfedb6385fe0;

/// 10 ms at 16 kHz, where it listens, and at 24 kHz, where it speaks.
const IN: usize = 160;
const OUT: usize = 240;
/// 35 ms at 16 kHz.
const HEARD: usize = 560;
/// The lowest note it knows: A1.
const LOWEST: f32 = 33.0;
/// Where the strongest moment of a beat is, in samples at 24 kHz.
const MIDDLE: f32 = 120.0;
/// The largest layer.
const WIDE: usize = 512;
const HEADS: usize = 4;
/// Words of the memory a reader has of their own voice.
const OWN: usize = 384;

static WEIGHTS: OnceLock<&'static [u8]> = OnceLock::new();

/// Takes the weights, once, if they are whole.
pub fn learn(file: Vec<u8>) -> bool {
    let sum = file.iter().fold(0xcbf2_9ce4_8422_2325, |sum: u64, b| (sum ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    let whole = file.len() == SIZE && sum == SUM;
    if whole {
        WEIGHTS.get_or_init(|| file.leak());
    }
    whole
}
#[cfg(test)]
pub fn ready() -> bool {
    WEIGHTS.get().is_some()
}

#[inline(always)]
fn gelu(x: &mut [f32]) {
    x.iter_mut().for_each(|x| *x *= 0.5 + 0.5 * tanh(0.797_884_6 * (*x + 0.044715 * *x * *x * *x)));
}
#[inline(always)]
fn silu(x: &mut [f32]) {
    x.iter_mut().for_each(|x| *x *= sigmoid(*x));
}
/// Right to a hundred thousandth from -80 to 80, and done eight at a time.
#[inline(always)]
fn exp(x: f32) -> f32 {
    // Adding this leaves the nearest whole number in the last bits.
    const WHOLE: f32 = 12_582_912.0;
    let t = x * std::f32::consts::LOG2_E;
    let n = t + WHOLE;
    let r = (t - (n - WHOLE)) * std::f32::consts::LN_2;
    let p = 1.0 + r * (1.0 + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0)))));
    p * f32::from_bits(n.to_bits().wrapping_sub(WHOLE.to_bits()).wrapping_add(127) << 23)
}
/// Eight at a time. Every layer is a multiple of eight wide.
#[inline(always)]
fn sum(x: &[f32], of: impl Fn(f32) -> f32) -> f32 {
    let mut parts = [0.0; 8];
    for x in x.as_chunks::<8>().0 {
        (0..8).for_each(|i| parts[i] += of(x[i]));
    }
    parts.iter().sum()
}
/// Brings a moment to the same loudness as all others.
#[inline(always)]
fn level(x: &mut [f32]) {
    let n = x.len() as f32;
    let mean = sum(x, |x| x) / n;
    let gain = 1.0 / (sum(x, |x| (x - mean) * (x - mean)) / n + 1e-5).sqrt();
    x.iter_mut().for_each(|x| *x = (*x - mean) * gain);
}

/// Weights of one byte, with a scale for each input, in panels of 32 outputs where inputs go by pairs.
struct Matrix {
    weights: &'static [u8],
    scale: Vec<f32>,
    outs: usize,
}
impl Matrix {
    const PANEL: usize = 32;

    fn new(r: &mut Reader, ins: usize, outs: usize) -> Self {
        let scale = r.plain(ins);
        let (weights, rest) = r.0.split_at(ins * outs.next_multiple_of(Self::PANEL));
        r.0 = rest;
        Matrix { weights, scale, outs }
    }
    /// Adds what the inputs give. `out` has room for whole panels.
    fn add(&self, x: &[f32], out: &mut [f32; WIDE]) {
        let mut scaled = [0.0; WIDE];
        let scaled = &mut scaled[..self.scale.len()];
        let mut most = 0f32;
        for ((s, x), scale) in scaled.iter_mut().zip(x).zip(&self.scale) {
            *s = x * scale;
            most = most.max(s.abs());
        }
        if most < 1e-20 {
            return;
        }
        // Whole numbers, as large as their sum allows: 16000 * 127 * 512 fits in 31 bits.
        let up = 16_000.0 / most;
        let mut pairs = [[0i16; 2]; WIDE / 2];
        for (pair, x) in pairs.iter_mut().zip(scaled.as_chunks::<2>().0) {
            *pair = x.map(|x| (x * up) as i16);
        }
        let pairs = &pairs[..x.len() / 2];
        for (panel, out) in self.weights.chunks_exact(Self::PANEL * x.len()).zip(out.as_chunks_mut::<32>().0) {
            #[cfg(target_arch = "x86_64")]
            if is_x86_feature_detected!("avx2") {
                unsafe { Self::panel_fast(panel, pairs, 1.0 / up, out) };
                continue;
            }
            Self::panel(panel, pairs, 1.0 / up, out);
        }
    }
    fn panel(weights: &[u8], pairs: &[[i16; 2]], scale: f32, out: &mut [f32; 32]) {
        let mut sum = [0i32; 32];
        for (w, x) in weights.as_chunks::<64>().0.iter().zip(pairs) {
            for (sum, w) in sum.iter_mut().zip(w.as_chunks::<2>().0) {
                *sum += w[0] as i8 as i32 * x[0] as i32 + w[1] as i8 as i32 * x[1] as i32;
            }
        }
        out.iter_mut().zip(sum).for_each(|(o, s)| *o += s as f32 * scale);
    }
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn panel_fast(weights: &[u8], pairs: &[[i16; 2]], scale: f32, out: &mut [f32; 32]) {
        use std::arch::x86_64::*;
        let mut sum = [_mm256_setzero_si256(); 4];
        for (w, x) in weights.as_chunks::<64>().0.iter().zip(pairs) {
            let x = _mm256_set1_epi32(x[0] as u16 as i32 | (x[1] as i32) << 16);
            for (sum, w) in sum.iter_mut().zip(w.as_chunks::<16>().0) {
                // Sound: `w` is 16 bytes long.
                let w = _mm256_cvtepi8_epi16(unsafe { _mm_loadu_si128(w.as_ptr().cast()) });
                *sum = _mm256_add_epi32(*sum, _mm256_madd_epi16(x, w));
            }
        }
        for (out, sum) in out.as_chunks_mut::<8>().0.iter_mut().zip(sum) {
            // Sound: `out` is 8 numbers long.
            unsafe {
                let more = _mm256_mul_ps(_mm256_cvtepi32_ps(sum), _mm256_set1_ps(scale));
                _mm256_storeu_ps(out.as_mut_ptr(), _mm256_add_ps(_mm256_loadu_ps(out.as_ptr()), more));
            }
        }
    }
}

struct Dense {
    mix: Matrix,
    bias: Vec<f32>,
}
impl Dense {
    fn new(r: &mut Reader, ins: usize, outs: usize) -> Self {
        Dense { mix: Matrix::new(r, ins, outs), bias: r.plain(outs) }
    }
    #[inline(always)]
    fn run<'a>(&self, x: &[f32], out: &'a mut [f32; WIDE]) -> &'a mut [f32] {
        out[..self.bias.len()].copy_from_slice(&self.bias);
        self.mix.add(x, out);
        &mut out[..self.bias.len()]
    }
}

/// The last moments, each `width` wide, in a circle.
struct Past {
    x: Vec<f32>,
    width: usize,
    at: usize,
}
impl Past {
    fn new(width: usize, moments: usize) -> Self {
        Past { x: vec![0.0; width * moments], width, at: 0 }
    }
    #[inline(always)]
    fn push(&mut self, x: &[f32]) {
        self.x[self.at..][..self.width].copy_from_slice(x);
        self.at = (self.at + self.width) % self.x.len();
    }
    /// From the oldest.
    #[inline(always)]
    fn oldest_first(&self) -> impl Iterator<Item = &[f32]> {
        let (new, old) = self.x.split_at(self.at);
        old.chunks_exact(self.width).chain(new.chunks_exact(self.width))
    }
}

/// Looks for what matters among keys, and answers with their values.
struct Attention {
    ask: Dense,
    answer: Dense,
    /// The reader's memory, or nothing when it looks at its own past.
    reader: Option<Dense>,
    keys: Vec<f32>,
    values: Vec<f32>,
}
impl Attention {
    /// Its own past is looked at every 40 ms, for 4 s.
    const PAST: usize = 100;
    const SIZE: usize = 128;

    fn new(r: &mut Reader, width: usize, own: bool) -> Self {
        let ask = Dense::new(r, width, if own { 3 * Self::SIZE } else { Self::SIZE });
        let answer = Dense::new(r, Self::SIZE, width);
        let reader = (!own).then(|| Dense::new(r, Self::SIZE, 2 * Self::SIZE));
        let kept = Self::SIZE * if own { 4 * Self::PAST } else { OWN };
        Attention { ask, answer, reader, keys: vec![0.0; kept], values: vec![0.0; kept] }
    }
    #[inline(always)]
    fn run(&mut self, x: &mut [f32], now: usize) {
        const S: usize = Attention::SIZE;
        const EACH: usize = S / HEADS;
        let (mut eased, mut asked, mut out) = ([0.0; WIDE], [0.0; WIDE], [0.0; WIDE]);
        let eased = &mut eased[..x.len()];
        eased.copy_from_slice(x);
        level(eased);
        let asked = self.ask.run(eased, &mut asked);
        let (mut from, mut count) = (0, OWN);
        if self.reader.is_none() {
            from = now % 4 * Self::PAST;
            count = (now / 4 + 1).min(Self::PAST);
            let at = (from + now / 4 % Self::PAST) * S;
            self.keys[at..][..S].copy_from_slice(&asked[S..2 * S]);
            self.values[at..][..S].copy_from_slice(&asked[2 * S..]);
        }
        let (keys, values) = (&self.keys[from * S..][..count * S], &self.values[from * S..][..count * S]);
        let mut found = [0.0; S];
        for h in 0..HEADS {
            let ask: &[f32; EACH] = asked[h * EACH..][..EACH].try_into().unwrap();
            let mut weight = [0.0f32; OWN];
            for (key, w) in keys.chunks_exact(S).zip(&mut weight) {
                let key: &[f32; EACH] = key[h * EACH..][..EACH].try_into().unwrap();
                let mut parts = [0.0; 8];
                for (a, k) in ask.as_chunks::<8>().0.iter().zip(key.as_chunks::<8>().0) {
                    for i in 0..8 {
                        parts[i] += a[i] * k[i];
                    }
                }
                *w = parts.iter().sum::<f32>() / (EACH as f32).sqrt();
            }
            let most = weight[..count].iter().fold(f32::MIN, |a, b| a.max(*b));
            for w in &mut weight[..count] {
                let kept = (*w - most > -14.0) as u8 as f32;
                *w = kept * exp((*w - most).max(-14.0));
            }
            let sum: f32 = weight[..count].iter().sum();
            let found: &mut [f32; EACH] = (&mut found[h * EACH..][..EACH]).try_into().unwrap();
            for (value, w) in values.chunks_exact(S).zip(weight) {
                if w > 0.0 {
                    let value: &[f32; EACH] = value[h * EACH..][..EACH].try_into().unwrap();
                    let w = w / sum;
                    for i in 0..EACH {
                        found[i] += w * value[i];
                    }
                }
            }
        }
        x.iter_mut().zip(self.answer.run(&found, &mut out)).for_each(|(x, y)| *x += *y);
    }
}

/// Looks around, then back at each channel, then mixes them.
struct Block {
    look: Option<Attention>,
    each: Vec<f32>,
    each_bias: Vec<f32>,
    past: Past,
    wide: Dense,
    back: Dense,
    eased: bool,
}
impl Block {
    #[inline(always)]
    fn run(&mut self, x: &mut [f32], now: usize) {
        if let Some(look) = &mut self.look {
            look.run(x, now);
        }
        self.past.push(x);
        let (mut near, mut wide, mut back) = ([0.0; WIDE], [0.0; WIDE], [0.0; WIDE]);
        let near = &mut near[..x.len()];
        near.copy_from_slice(&self.each_bias);
        for (w, x) in self.each.chunks_exact(x.len()).zip(self.past.oldest_first()) {
            for ((n, w), x) in near.iter_mut().zip(w).zip(x) {
                *n += w * x;
            }
        }
        if self.eased {
            level(near);
        }
        let wide = self.wide.run(near, &mut wide);
        gelu(wide);
        x.iter_mut().zip(self.back.run(wide, &mut back)).for_each(|(x, y)| *x += *y);
    }
}

struct Shape {
    width: usize,
    wide: usize,
    blocks: usize,
    /// How many moments it looks at to begin with, then in each block.
    first: usize,
    each: usize,
    /// Its own past, or a reader.
    look: Option<bool>,
    eased: bool,
}

struct Stack {
    into: Vec<Matrix>,
    bias: Vec<f32>,
    past: Past,
    /// Applied before the first block and after the last.
    ease: Option<[Vec<f32>; 2]>,
    blocks: Vec<Block>,
    end: Option<[Vec<f32>; 2]>,
}
impl Stack {
    fn new(r: &mut Reader, s: Shape) -> Self {
        let n = s.width;
        let into = (0..s.first).map(|_| Matrix::new(r, n, n)).collect();
        let bias = r.plain(n);
        let ease = s.eased.then(|| [r.plain(n), r.plain(n)]);
        let blocks = (0..s.blocks).map(|_| Block {
            look: s.look.map(|own| Attention::new(r, n, own)),
            each: r.plain(s.each * n),
            each_bias: r.plain(n),
            past: Past::new(n, s.each),
            wide: Dense::new(r, n, s.wide),
            back: Dense::new(r, s.wide, n),
            eased: s.eased,
        }).collect();
        let end = s.eased.then(|| [r.plain(n), r.plain(n)]);
        Stack { into, bias, past: Past::new(n, s.first), ease, blocks, end }
    }
    #[inline(always)]
    fn run<'a>(&mut self, x: &[f32], now: usize, out: &'a mut [f32; WIDE]) -> &'a mut [f32] {
        let ease = |x: &mut [f32], by: &Option<[Vec<f32>; 2]>| if let Some([w, b]) = by {
            level(x);
            x.iter_mut().zip(w).zip(b).for_each(|((x, w), b)| *x = *x * w + b);
        };
        self.past.push(x);
        out[..x.len()].copy_from_slice(&self.bias);
        for (w, x) in self.into.iter().zip(self.past.oldest_first()) {
            w.add(x, out);
        }
        let out = &mut out[..x.len()];
        ease(out, &self.ease);
        for block in &mut self.blocks {
            block.run(out, now);
        }
        ease(out, &self.end);
        out
    }
}

struct Net {
    /// Moments heard so far, and the note of this one.
    now: usize,
    note: f32,
    ear: Vec<f32>,
    ears: Vec<Vec<Matrix>>,
    words: Stack,
    word: Dense,

    pitch_in: [Dense; 4],
    pitch: Stack,
    pitch_out: Dense,
    spectrum: [Complex32; 64],

    say: Dense,
    feel: Dense,
    size: Vec<f32>,
    mouth: Stack,
    filter: (Stack, Dense),
    breath: (Stack, Matrix),
    room: (Stack, Matrix),
    window: Vec<f32>,
    readers: Vec<(Vec<f32>, Vec<f32>, &'static [u8])>,
    /// Who speaks, and how many of the layers know it.
    reader: usize,
    told: usize,

    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
}

/// What must be said in 10 ms.
struct Said {
    /// Logarithm of the strength of 257 frequencies, then phase of those between the ends.
    filter: [f32; WIDE],
    breath: [f32; WIDE],
    room: [f32; WIDE],
}

/// What was heard of the note, 20 ms before the end.
struct Heard {
    /// In semitones: the likeliest, even when nobody sings.
    note: f32,
    /// Nobody sings, half the note as likely, twice.
    doubts: [f32; 3],
    /// How loud it is 10 ms before the end: 1 more is ten times as loud.
    loud: f32,
}

impl Net {
    fn new(weights: &'static [u8]) -> Self {
        let r = &mut Reader(weights);
        let mut plan = RealFftPlanner::new();
        let std = |blocks| Shape { width: 256, wide: 512, blocks, first: 3, each: 33, look: None, eased: false };
        let mut net = Net {
            now: 0,
            note: 0.0,
            ear: r.plain(10 * 16),
            ears: [(16, 32, 3), (32, 64, 3), (64, 128, 3), (128, 128, 3), (128, 128, 2)].map(|(i, o, k)| (0..k).map(|_| Matrix::new(r, i, o)).collect()).into(),
            words: Stack::new(r, Shape { width: 128, wide: 384, blocks: 20, first: 9, each: 17, look: Some(true), eased: true }),
            word: Dense::new(r, 128, 128),
            pitch_in: [(192, 192), (192, 192), (256, 192), (192, 192)].map(|(i, o)| Dense::new(r, i, o)),
            pitch: Stack::new(r, Shape { width: 192, wide: 384, blocks: 9, first: 3, each: 33, look: None, eased: true }),
            pitch_out: Dense::new(r, 192, 448),
            spectrum: [Complex32::ZERO; 64],
            say: Dense::new(r, 128, 256),
            feel: Dense::new(r, 4, 256),
            size: r.plain(9 * 256),
            mouth: Stack::new(r, Shape { width: 256, wide: 512, blocks: 4, first: 7, each: 33, look: Some(false), eased: true }),
            filter: (Stack::new(r, std(2)), Dense::new(r, 256, 512)),
            breath: (Stack::new(r, std(1)), Matrix::new(r, 256, OUT)),
            room: (Stack::new(r, std(1)), Matrix::new(r, 256, 512)),
            window: r.plain(512),
            readers: Vec::new(),
            reader: usize::MAX,
            told: 0,
            fft: plan.plan_fft_forward(560),
            ifft: plan.plan_fft_inverse(560),
        };
        for _ in 0..READERS {
            let (own, scale) = (r.plain(256), r.plain(128));
            let (now, rest) = r.0.split_at(OWN * 128);
            r.0 = rest;
            net.readers.push((own, scale, now));
        }
        assert!(r.0.is_empty(), "the weights do not match");
        net
    }

    /// Tells the layers who speaks, one each time: all of them at once would be heard.
    #[inline(always)]
    fn tell(&mut self, reader: usize) {
        if self.reader != reader {
            (self.reader, self.told) = (reader, 0);
        }
        if self.told < self.mouth.blocks.len() {
            let look = self.mouth.blocks[self.told].look.as_mut().unwrap();
            let (_, scale, own) = &self.readers[reader];
            let mut out = [0.0; WIDE];
            for (i, own) in own.as_chunks::<128>().0.iter().enumerate() {
                let own: [f32; 128] = std::array::from_fn(|j| own[j] as i8 as f32 * scale[j]);
                let out = look.reader.as_ref().unwrap().run(&own, &mut out);
                look.keys[i * 128..][..128].copy_from_slice(&out[..128]);
                look.values[i * 128..][..128].copy_from_slice(&out[128..]);
            }
            self.told += 1;
        }
    }

    /// `x`: 240 samples from 2.5 ms before this moment.
    #[inline(always)]
    fn listen(&mut self, x: &[f32], word: &mut [f32; WIDE]) {
        let (mut from, mut to) = ([[0.0f32; WIDE]; 47], [[0.0f32; WIDE]; 47]);
        for (t, to) in from.iter_mut().enumerate() {
            for (w, x) in self.ear.as_chunks::<16>().0.iter().zip(&x[5 * t..]) {
                (0..16).for_each(|c| to[c] += w[c] * x);
            }
            gelu(&mut to[..16]);
        }
        let (mut ins, mut count) = (16, 47);
        for layer in &self.ears {
            let outs = layer[0].outs;
            count = (count - layer.len()) / 2 + 1;
            for (t, to) in to[..count].iter_mut().enumerate() {
                to[..outs].fill(0.0);
                for (k, w) in layer.iter().enumerate() {
                    w.add(&from[2 * t + k][..ins], to);
                }
                gelu(&mut to[..outs]);
            }
            std::mem::swap(&mut from, &mut to);
            ins = outs;
        }
        level(&mut from[0][..128]);
        let mut seen = [0.0; WIDE];
        let seen = self.words.run(&from[0][..128], self.now, &mut seen);
        gelu(seen);
        let word = self.word.run(seen, word);
        let gain = 1.0 / (sum(word, |x| x * x) / 128.0 + 1.2e-7).sqrt();
        word.iter_mut().for_each(|x| *x *= gain);
    }

    /// `x`: the last 35 ms.
    #[inline(always)]
    fn sing(&mut self, x: &[f32]) -> Heard {
        const N: usize = 560;
        const W: usize = 304;
        let turn = |fft: &dyn RealToComplex<f32>, mut x: [f32; N]| {
            let mut out = [Complex32::ZERO; N / 2 + 1];
            fft.process(&mut x, &mut out).unwrap();
            out
        };
        let now = turn(&*self.fft, x.try_into().unwrap());
        let mut seen = [0.0; 192];
        for i in 0..64 {
            let mut turned = now[i] * self.spectrum[i].conj();
            turned /= turned.norm() + 1e-5;
            (seen[i], seen[64 + i], seen[128 + i]) = ((now[i].norm() + 1e-5).log10(), turned.re, turned.im);
            self.spectrum[i] = now[i];
        }
        // How unlike itself it is when read a little earlier.
        let back: [f32; N] = std::array::from_fn(|i| x[N - 1 - i]);
        let end: [f32; N] = std::array::from_fn(|i| if i < W { x[N - W + i] } else { 0.0 });
        let (a, b) = (turn(&*self.fft, back), turn(&*self.fft, end));
        let mut both: [Complex32; N / 2 + 1] = std::array::from_fn(|i| a[i] * b[i]);
        (both[0].im, both[N / 2].im) = (0.0, 0.0);
        let mut alike = [0.0; N];
        self.ifft.process(&mut both, &mut alike).unwrap();
        let mut sum = [0f64; N + 1];
        for i in 0..N {
            sum[i + 1] = sum[i] + (back[i] * back[i]) as f64;
        }
        let unlike: [f32; 256] = std::array::from_fn(|i| {
            let energy = (sum[W] + sum[W + 1 + i] - sum[1 + i]) as f32;
            ((energy - 2.0 / N as f32 * alike[W + i]).max(0.0) * 2.0 / W as f32).sqrt()
        });
        let loud: f32 = x.iter().enumerate().map(|(i, x)| (x * (PI / N as f32 * (i as f32 + 0.5)).sin()).powi(2)).sum();
        let loud = 0.5 * loud.max(1e-3).log10();

        let (mut room, mut last) = ([[0.0; WIDE]; 5], [0.0; WIDE]);
        let [a, b, c, d, out] = &mut room;
        let [p0, p1, p2, p3] = &self.pitch_in;
        let a = p0.run(&seen, a);
        gelu(a);
        let b = p1.run(a, b);
        let c = p2.run(&unlike, c);
        gelu(c);
        b.iter_mut().zip(p3.run(c, d)).for_each(|(b, d)| *b += *d);
        gelu(b);
        let seen = self.pitch.run(b, self.now, out);
        let likely = self.pitch_out.run(seen, &mut last);
        let most = likely.iter().fold(f32::MIN, |a, b| a.max(*b));
        likely.iter_mut().for_each(|x| *x = (*x - most).exp());
        let sum: f32 = likely.iter().sum();
        likely.iter_mut().for_each(|x| *x /= sum);
        let nobody = std::mem::replace(&mut likely[0], -100.0);
        // The likeliest half semitone, then the likeliest step in it.
        let band = |i: usize| likely[i..i + 4].iter().sum::<f32>();
        let best = (0..445).max_by(|a, b| band(*a).total_cmp(&band(*b))).unwrap();
        let step = (best..best + 4).max_by(|a, b| likely[*a].total_cmp(&likely[*b])).unwrap();
        let sure = band(best) + 1e-6;
        let half = if best <= 96 { 0.0 } else { band(best - 96) / sure };
        let twice = if best > 448 - 4 - 96 { 0.0 } else { band((best + 96).min(444)) / sure };
        Heard { note: LOWEST + step as f32 / 8.0, doubts: [nobody, half, twice], loud }
    }

    /// The words, on this note, by this reader. `size`: of the throat, in half semitones from -4 to 4.
    #[inline(always)]
    fn speak(&mut self, word: &[f32], note: f32, heard: &Heard, size: f32) -> Said {
        let (mut from, mut feel, mut h) = ([0.0; WIDE], [0.0; WIDE], [0.0; WIDE]);
        let from = self.say.run(word, &mut from);
        let feel = self.feel.run(&[heard.loud, heard.doubts[0], heard.doubts[1], heard.doubts[2]], &mut feel);
        let step = ((note - LOWEST) * 8.0).round().clamp(1.0, 447.0);
        let size = &self.size[(size + 4.0).round().clamp(0.0, 8.0) as usize * 256..];
        let own = &self.readers[self.reader].0;
        for i in 0..256 {
            let (sin, cos) = (step * 10_000f32.powf((i / 2 * 2) as f32 / -256.0)).sin_cos();
            from[i] += feel[i] + 0.8f32.sqrt() * [sin, cos][i % 2] + own[i] + size[i];
        }
        silu(from);
        let h = self.mouth.run(from, self.now, &mut h);
        let mut said = Said { filter: [0.0; WIDE], breath: [0.0; WIDE], room: [0.0; WIDE] };
        let mut out = [0.0; WIDE];
        let seen = self.filter.0.run(h, self.now, &mut out);
        silu(seen);
        self.filter.1.run(seen, &mut said.filter);
        for ((stack, mix), to) in [(&mut self.breath, &mut said.breath), (&mut self.room, &mut said.room)] {
            let seen = stack.run(h, self.now, &mut out);
            silu(seen);
            mix.add(seen, to);
        }
        said.room[0] += 1.0;
        said
    }

    /// One moment. `x`: the last 35 ms at 16 kHz. `aim` chooses the note from the one that was heard.
    fn think(&mut self, x: &[f32; HEARD], reader: usize, size: f32, aim: &mut dyn FnMut(&Heard) -> f32) -> Said {
        #[cfg(target_arch = "x86_64")]
        {
            #[target_feature(enable = "avx2,fma")]
            fn fast(net: &mut Net, x: &[f32; HEARD], reader: usize, size: f32, aim: &mut dyn FnMut(&Heard) -> f32) -> Said {
                net.think_here(x, reader, size, aim)
            }
            if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
                return unsafe { fast(self, x, reader, size, aim) };
            }
        }
        self.think_here(x, reader, size, aim)
    }
    #[inline(always)]
    fn think_here(&mut self, x: &[f32; HEARD], reader: usize, size: f32, aim: &mut dyn FnMut(&Heard) -> f32) -> Said {
        self.tell(reader);
        let mut word = [0.0; WIDE];
        self.listen(&x[HEARD - 240..], &mut word);
        let heard = self.sing(x);
        self.note = aim(&heard);
        let said = self.speak(&word[..128], self.note, &heard, size);
        self.now += 1;
        said
    }
}

/// Somebody else who says the words, 10 ms at a time.
pub struct Actor {
    net: Box<Net>,
    reader: usize,
    singer: Singer,
    /// What was heard, at 48 kHz then at 16.
    dry: Vec<f32>,
    heard: [f32; HEARD],
    down: Vec<f32>,
    up: Vec<f32>,
    waiting: Vec<f32>,
    ready: VecDeque<f32>,
    /// Moments of pure silence in a row.
    silent: usize,
    /// Loudest of the last seconds, on the scale of `Heard::loud`.
    peak: f32,

    /// Beats of each layer still to be heard, in a circle, and how far each is from its next beat, in samples.
    beats: Vec<f32>,
    at: usize,
    next: [f32; Morph::LAYERS],
    count: [u32; Morph::LAYERS],
    seed: u32,
    noise: [f32; 2 * OUT],
    breath: [f32; 2 * OUT],
    room: Vec<f32>,
    /// The last samples at 24 kHz.
    said: Vec<f32>,
    turn: [(Arc<dyn RealToComplex<f32>>, Arc<dyn ComplexToReal<f32>>); 3],
    finish: Finish,
    pub notes: Option<[f32; 2]>,
}

impl Actor {
    const BLOCK: usize = 480;
    /// How late the voice comes out, in samples at 48 kHz: 29 ms.
    pub const DELAY: usize = 1412;
    const CIRCLE: usize = 4096;
    /// Usual note of a woman and of a man, in semitones.
    const HOME: [f32; 2] = [55.8, 44.7];
    const DOWN: usize = 121;
    const UP: usize = 64;

    /// None as long as the weights are not there.
    pub fn new() -> Option<Self> {
        WEIGHTS.get().map(|w| Self::of(w))
    }
    fn of(weights: &'static [u8]) -> Self {
        let mut plan = RealFftPlanner::new();
        // Low-pass filters on both sides of the change of speed.
        let filter = |n: usize, cut: f32, gain: f32| -> Vec<f32> {
            let h: Vec<f32> = (0..n).map(|i| {
                let (t, w) = (i as f32 - (n - 1) as f32 / 2.0, TAU * i as f32 / (n - 1) as f32);
                let sinc = if t == 0.0 { 1.0 } else { (PI * t * cut).sin() / (PI * t * cut) };
                sinc * (0.42 - 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
            }).collect();
            let all: f32 = h.iter().sum();
            h.iter().map(|x| x * gain / all).collect()
        };
        Actor {
            net: Box::new(Net::new(weights)),
            reader: 0,
            singer: Singer::new(800.0),
            dry: vec![0.0; 2 * Self::DELAY + Self::BLOCK],
            heard: [0.0; HEARD],
            down: filter(Self::DOWN, 0.95 / 3.0, 1.0),
            up: filter(2 * Self::UP - 1, 0.46, 2.0),
            waiting: vec![],
            ready: VecDeque::new(),
            silent: 1000,
            peak: -1.5,
            beats: vec![0.0; Self::CIRCLE],
            at: 0,
            next: [0.0; Morph::LAYERS],
            count: [0; Morph::LAYERS],
            seed: 1,
            noise: [0.0; 2 * OUT],
            breath: [0.0; 2 * OUT],
            room: vec![0.0; 768],
            said: vec![0.0; OUT + Self::UP],
            turn: [512, 2 * OUT, 768].map(|n| (plan.plan_fft_forward(n), plan.plan_fft_inverse(n))),
            finish: Finish::new(),
            notes: None,
        }
    }

    /// Between -1 and 1.
    fn chance(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 16) as f32 / 32_768.0 - 1.0
    }

    pub fn run(&mut self, block: &mut [f32], plan: &Plan) {
        self.waiting.extend_from_slice(block);
        while self.waiting.len() >= Self::BLOCK {
            let rest = self.waiting.split_off(Self::BLOCK);
            let mut now = std::mem::replace(&mut self.waiting, rest);
            self.moment(&mut now, plan);
            self.ready.extend(now);
        }
        // Blocks of another size come out a little later.
        for _ in self.ready.len()..block.len() {
            self.ready.push_front(0.0);
        }
        let ready = self.ready.drain(..block.len());
        block.iter_mut().zip(ready).for_each(|(x, y)| *x = y);
    }

    fn moment(&mut self, x: &mut [f32], plan: &Plan) {
        self.dry.drain(..Self::BLOCK);
        self.dry.extend_from_slice(x);
        self.silent = if x.iter().all(|x| x.abs() < 1e-7) { (self.silent + 1).min(1000) } else { 0 };
        // Nothing is left inside by then: there is nothing to say, nor to spend.
        if self.silent > 30 {
            x.fill(0.0);
            self.notes = None;
            return;
        }
        self.heard.copy_within(IN.., 0);
        let start = self.dry.len() - Self::BLOCK + 2;
        for i in 0..IN {
            let from = &self.dry[start + 3 * i + 1 - Self::DOWN..][..Self::DOWN];
            self.heard[HEARD - IN + i] = from.iter().zip(&self.down).map(|(x, h)| x * h).sum();
        }

        let fx = &plan.fx;
        // Leaving, the reader ends the word.
        if fx.real > 0 {
            self.reader = (fx.real as usize - 1).min(READERS - 1);
        }
        let reader = self.reader;
        let home = Self::HOME[(reader >= WOMEN as usize) as usize];
        // What the network knows how to do with a throat, and what is left to do by hand.
        let time = (self.net.now % 100_000) as f32 / 100.0;
        let wave = |hz: f32, from: f32| (TAU * (time * hz + from)).sin();
        let size = fx.size + fx.wobble * 1.2 * wave(3.3, 0.2);
        let known = (size.clamp(-2.0, 2.0) * 2.0).round() / 2.0;
        let (singer, notes, peak) = (&mut self.singer, &mut self.notes, &mut self.peak);
        let said = self.net.think(&self.heard, reader, 2.0 * known, &mut |heard| {
            *peak = (*peak - 0.002).max(heard.loud).max(-1.3);
            let sings = heard.loud > *peak - 0.9 && heard.doubts[0] < 0.4;
            if sings {
                singer.learn(heard.note);
            }
            let home = singer.usual + (home - singer.usual) * fx.amount + fx.pitch;
            let note = (singer.aim(plan, heard.note, home, 0.01) + fx.wobble * 0.7 * wave(5.6, 0.0)).clamp(LOWEST, 88.0);
            *notes = sings.then_some([heard.note, note]);
            note
        });
        let note = self.net.note;
        let layers = Morph::layers(plan, note);
        self.beat(&said, &layers, note, size - known, fx.rough, time);
        let words = layers.iter().map(|l| l.words * l.words).sum::<f32>().sqrt();
        self.breathe(&said, words);
        // Twice as many samples per second.
        self.said.drain(..OUT);
        self.said.extend_from_slice(&self.room[..OUT]);
        self.room.copy_within(OUT.., 0);
        self.room[768 - OUT..].fill(0.0);
        for (i, y) in x.iter_mut().enumerate() {
            let last = Self::UP - 1 + i / 2;
            let y24: f32 = self.up[i % 2..].iter().step_by(2).enumerate().map(|(k, h)| h * self.said[last - k]).sum();
            *y = self.finish.run(y24, self.dry[Self::DELAY + i], fx);
        }
    }

    /// The vocal cords of each layer, through the mouth.
    fn beat(&mut self, said: &Said, layers: &[Layer; Morph::LAYERS], note: f32, size: f32, rough: f32, time: f32) {
        const N: usize = 512;
        let mut mouth = [Complex32::ZERO; N / 2 + 1];
        for (k, z) in mouth.iter_mut().enumerate() {
            let phase = if k == 0 || k == N / 2 { 0.0 } else { said.filter[256 + k] };
            *z = Complex32::from_polar(said.filter[k].exp() / N as f32, phase + (k % 2) as f32 * PI);
        }
        for (which, layer) in layers.iter().enumerate() {
            if layer.amp <= 0.0 {
                self.next[which] = 0.0;
                continue;
            }
            let own = if which > 1 { 0.18 * (TAU * (time * (0.7 + 0.31 * which as f32) + 0.37 * which as f32)).sin() } else { 0.0 };
            let period = 24_000.0 / (440.0 * 2f32.powf((note + layer.shift + own - 69.0) / 12.0));
            let speed = 2f32.powf((size + layer.size) / 12.0);
            // As many beats, as strong.
            let crowd = 2f32.powf(layer.shift / -24.0).clamp(0.4, 1.6);
            while self.next[which] < OUT as f32 {
                let at = self.next[which];
                self.count[which] = self.count[which].wrapping_add(1);
                let (amp, step, late) = if which == Morph::BREATH {
                    // Slivers thrown at random: the note is gone, the mouth remains.
                    (layer.amp * 0.55 * self.chance().signum(), 0.3 + 0.14 * self.chance(), 0.0)
                } else {
                    // A growl: one beat out of two is weak, and none is quite on time.
                    let weak = if self.count[which] % 2 == 1 { 1.0 - 0.7 * rough } else { 1.0 };
                    let late = 0.045 * rough * (1.0 + self.chance()) * period;
                    (weak * (1.0 + 0.25 * rough * self.chance()) * layer.amp * crowd, 1.0, late)
                };
                self.next[which] = at + period * step;
                let at = at + late + layer.late * 0.5;
                let (whole, part) = (at as usize, at.fract());
                let mut wave: [Complex32; N / 2 + 1] = std::array::from_fn(|k| mouth[k] * Complex32::from_polar(1.0, -TAU / N as f32 * k as f32 * part));
                (wave[0].im, wave[N / 2].im) = (0.0, 0.0);
                let mut beat = [0.0; N];
                self.turn[0].1.process(&mut wave, &mut beat).unwrap();
                beat.iter_mut().zip(&self.net.window).for_each(|(x, w)| *x *= w);
                for i in 0..N {
                    let x = if speed == 1.0 {
                        beat[i]
                    } else {
                        // Played faster or slower around its strongest moment.
                        let from = MIDDLE + (i as f32 - MIDDLE) * speed;
                        let (j, t) = (from as usize, from.fract());
                        if from < 0.0 || j + 1 >= N { 0.0 } else { beat[j] + (beat[j + 1] - beat[j]) * t }
                    };
                    self.beats[(self.at + whole + i) % Self::CIRCLE] += amp * x;
                }
            }
            self.next[which] -= OUT as f32;
        }
    }

    /// Adds the breath to 10 ms of beats, and puts them in the room.
    fn breathe(&mut self, said: &Said, words: f32) {
        const N: usize = 2 * OUT;
        self.noise.copy_within(OUT.., 0);
        for i in OUT..N {
            self.noise[i] = 0.5 * self.chance();
        }
        let (mut wave, mut air, mut heard) = ([Complex32::ZERO; OUT + 1], self.noise, [0.0; N]);
        self.turn[1].0.process(&mut air, &mut wave).unwrap();
        wave[0] = Complex32::ZERO;
        wave[1..].iter_mut().zip(&said.breath).for_each(|(z, k)| *z *= k * words / N as f32);
        self.turn[1].1.process(&mut wave, &mut heard).unwrap();
        for (i, (x, new)) in self.breath.iter_mut().zip(heard).enumerate() {
            *x += new * (0.5 - 0.5 * (TAU * i as f32 / N as f32).cos());
        }
        let (mut mix, mut echo) = (vec![0.0; 768], vec![0.0; 768]);
        for i in 0..OUT {
            mix[i] = self.breath[i] + std::mem::take(&mut self.beats[(self.at + i) % Self::CIRCLE]);
        }
        self.at = (self.at + OUT) % Self::CIRCLE;
        self.breath.copy_within(OUT.., 0);
        self.breath[OUT..].fill(0.0);
        echo[..WIDE].copy_from_slice(&said.room);
        let [mut a, mut b] = [[Complex32::ZERO; 385]; 2];
        self.turn[2].0.process(&mut mix, &mut a).unwrap();
        self.turn[2].0.process(&mut echo, &mut b).unwrap();
        a.iter_mut().zip(b).for_each(|(a, b)| *a *= b / 768.0);
        (a[0].im, a[384].im) = (0.0, 0.0);
        self.turn[2].1.process(&mut a, &mut mix).unwrap();
        self.room.iter_mut().zip(mix).for_each(|(x, y)| *x += y);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn weights() -> Vec<u8> {
        [1, 2].iter().flat_map(|i| std::fs::read(format!("assets/vraies-voix.{i}.bin")).unwrap()).collect()
    }
    #[test]
    fn quick_exp_is_right() {
        for i in -800..=800 {
            let x = i as f32 / 10.0;
            assert!((exp(x) / x.exp() - 1.0).abs() < 1e-5, "{x}: {} for {}", exp(x), x.exp());
        }
    }
    #[test]
    fn half_a_file_is_refused() {
        assert!(!learn(vec![]) && !learn(vec![0; SIZE]) && !learn(weights()[..SIZE / 2].to_vec()));
        assert!(!ready());
    }
    #[test]
    fn both_panels_agree() {
        let mut seed = 1;
        let mut dice = || crate::dsp::tests::dice(&mut seed);
        let weights: Vec<u8> = (0..32 * 64).map(|_| (dice() * 127.0) as i8 as u8).collect();
        let pairs: Vec<[i16; 2]> = (0..32).map(|_| [dice(), dice()].map(|x| (x * 16_000.0) as i16)).collect();
        let (mut plain, mut fast) = ([1.0; 32], [1.0; 32]);
        Matrix::panel(&weights, &pairs, 1e-4, &mut plain);
        if is_x86_feature_detected!("avx2") {
            unsafe { Matrix::panel_fast(&weights, &pairs, 1e-4, &mut fast) };
            assert_eq!(plain, fast);
        }
        let first: i32 = pairs.iter().zip(weights.chunks(64)).map(|(x, w)| w[0] as i8 as i32 * x[0] as i32 + w[1] as i8 as i32 * x[1] as i32).sum();
        assert!((plain[0] - 1.0 - first as f32 * 1e-4).abs() < 1e-2);
    }
    /// `VELOURS_REF=folder`: what the original network made of `x.f32`, by the first reader, 6 semitones higher.
    #[test]
    #[ignore = "needs what the original network made"]
    fn network_is_the_original() {
        let bytes = weights();
        let folder = std::env::var("VELOURS_REF").unwrap();
        let read = |name: &str| -> Vec<f32> { std::fs::read(format!("{folder}/{name}.f32")).unwrap().as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect() };
        let start = std::time::Instant::now();
        let mut net = Net::new(bytes.leak());
        println!("ACTOR born in {:.1} ms", start.elapsed().as_secs_f32() * 1000.0);
        let (x, notes) = ([vec![0.0; 360], read("x")].concat(), read("note"));
        let wanted = [read("filter"), read("breath"), read("room")];
        let (mut same, mut off, mut wrong, mut worst, mut loud) = ([0f64; 3], [0f64; 3], 0, 0f32, false);
        let start = std::time::Instant::now();
        let moments = (x.len() - HEARD) / IN;
        for t in 0..moments {
            let begin = std::time::Instant::now();
            let said = net.think(x[t * IN..][..HEARD].try_into().unwrap(), 0, 0.0, &mut |h| {
                loud = h.loud > -0.8;
                h.note + 6.0
            });
            worst = worst.max(begin.elapsed().as_secs_f32() * 1000.0);
            if t < 100 {
                continue;
            }
            wrong += (loud && (notes[t - 2] - net.note).abs() > 1.5) as usize;
            for (i, (made, n)) in [(&said.filter, WIDE), (&said.breath, OUT), (&said.room, WIDE)].into_iter().enumerate() {
                for (a, b) in made[..n].iter().zip(&wanted[i][(t - 2) * n..]) {
                    same[i] += (*b as f64).powi(2);
                    off[i] += (*a as f64 - *b as f64).powi(2);
                }
            }
        }
        let alike: [f64; 3] = std::array::from_fn(|i| 10.0 * (same[i] / off[i]).log10());
        println!("ACTOR {alike:.1?} dB alike, {wrong} other notes of {moments}, {:.2} % of a core, worst {worst:.2} ms", start.elapsed().as_secs_f32() / moments as f32 * 1e4);
        assert!(alike.iter().all(|a| *a > 15.0) && wrong * 50 < moments);
    }
    /// Whatever is asked of a real voice, in any order and by blocks of any size.
    #[test]
    #[ignore = "needs recordings, and gives the voices to all other tests"]
    fn real_voices_hold_on() {
        use crate::fx::{CHARACTERS, Fx, FxChain, HARMONY, RACKS, Rack, TUNE};
        assert!(learn(weights()));
        let x = crate::voice::tests::read(&format!("{}/homme.f32", std::env::var("VELOURS_REF").unwrap()));
        let x = &x[..48_000 * 6];
        let jump = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let play = |sizes: &[usize], at: &dyn Fn(usize) -> (Fx, Rack)| {
            let (mut y, mut from, mut chain) = (x.to_vec(), 0, FxChain::new(at(0).0, at(0).1));
            for size in sizes.iter().cycle() {
                let to = (from + size).min(y.len());
                let (fx, rack) = at(from);
                chain.set(fx, &rack);
                chain.run(&mut y[from..to]);
                from = to;
                if to == y.len() {
                    break;
                }
            }
            assert!(y.iter().all(|y| y.abs() < 2.0), "it stays in bounds");
            y
        };
        let none = Rack::default();
        let woman = CHARACTERS[1].1;
        let steady = play(&[480], &|_| (woman, none));
        let odd = play(&[100, 441, 480, 960, 7], &|_| (woman, none));
        let level = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
        println!("HOLD jump {:.2}, by odd blocks {:.2}, level {:.3} for {:.3}", jump(&steady), jump(&odd), level(&steady), level(x));
        assert!((level(&odd) / level(&steady) - 1.0).abs() < 0.05 && (level(&steady) / level(x) - 1.0).abs() < 0.3);
        // From one to the next, twice a second.
        let turns = [1usize, 2, 19, 0, 1, 14, 3, 0, 0, 5, 6, 7];
        let switched = play(&[480], &|n| (CHARACTERS[turns[n / 24_000 % turns.len()]].1, none));
        println!("HOLD switched: jump {:.2}", jump(&switched));
        // All that can be added to it.
        let mut full = woman;
        full.parts().into_iter().for_each(|v| *v = 1.0);
        (full.pitch, full.size) = (12.0, -12.0);
        let mut choir = RACKS[2].1;
        (choir.0[TUNE].on, choir.0[HARMONY].on) = (true, true);
        play(&[480], &|_| (full, choir));
        // Silence is silence, and costs nothing.
        let mut chain = FxChain::new(woman, none);
        chain.run(&mut x[..48_000].to_vec());
        let mut quiet = vec![0.0; 48_000];
        let start = std::time::Instant::now();
        quiet.chunks_mut(480).for_each(|b| chain.run(b));
        println!("HOLD a second of silence: {:.1} ms", start.elapsed().as_secs_f32() * 1000.0);
        assert!(level(&quiet[24_000..]) < 1e-5);
    }
    /// `VELOURS_REF=folder`: reads `mots/{homme,texte}.f32` (a man, a woman) and writes what each character makes of them.
    #[test]
    #[ignore = "needs recordings"]
    fn characters_speak() {
        use crate::fx::{CHARACTERS, FxChain, Rack};
        use crate::voice::tests::read;
        let folder = std::env::var("VELOURS_REF").unwrap();
        assert!(learn(weights()));
        let mut all: Vec<_> = CHARACTERS.iter().filter(|c| c.1.real > 0).map(|c| (c.0.to_string(), c.1)).collect();
        all.extend((1..=READERS as u8).map(|real| (format!("Voix {real:02}"), crate::fx::Fx { real, ..CHARACTERS[if real > WOMEN { 2 } else { 1 }].1 })));
        std::thread::scope(|s| {
            for part in all.chunks(all.len().div_ceil(6)) {
                let folder = &folder;
                s.spawn(move || for (name, fx) in part {
                    for (letter, from) in [("H", "homme"), ("F", "texte")] {
                        let mut x = read(&format!("{folder}/{from}.f32"));
                        let mut chain = FxChain::new(*fx, Rack::default());
                        let (start, mut worst) = (std::time::Instant::now(), 0f32);
                        for b in x.chunks_exact_mut(480) {
                            let t = std::time::Instant::now();
                            chain.run(b);
                            worst = worst.max(t.elapsed().as_secs_f32() * 1000.0);
                        }
                        println!("SAID {letter}-{name}: {:.1} % of a core, worst {worst:.1} ms", start.elapsed().as_secs_f32() / x.len() as f32 * 4.8e6);
                        std::fs::write(format!("{folder}/{letter}-{name}.f32"), x.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>()).unwrap();
                    }
                });
            }
        });
    }
}
