//! The toolbox of the sound: filters, levellers, limiter. 48 kHz, no allocation while running.
use std::f32::consts::TAU;

pub const RATE: f32 = 48_000.0;
pub type Frame = [f32; 2];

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
    pub fn band_pass(freq: f32, q: f32) -> Self {
        let (s, c) = (TAU * freq / RATE).sin_cos();
        let alpha = s / (2.0 * q);
        Self::new([alpha, 0.0, -alpha], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }
    pub fn peak(freq: f32, q: f32, db: f32) -> Self {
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
    pub fn retune(&mut self, new: Biquad) {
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

/// Digital silence leaves tiny leftovers in the filters, and those are very slow to compute.
pub fn calm<'a>(filters: impl IntoIterator<Item = &'a mut Biquad>) {
    for z in filters.into_iter().flat_map(|f| &mut f.z).filter(|z| z.abs() < 1e-15) {
        *z = 0.0;
    }
}

/// A delay line that can be read between two samples.
pub struct Line {
    buf: Vec<f32>,
    write: usize,
}

impl Line {
    pub fn new(size: usize) -> Self {
        Line { buf: vec![0.0; size.next_power_of_two()], write: 0 }
    }
    pub fn push(&mut self, x: f32) {
        self.write = (self.write + 1) & (self.buf.len() - 1);
        self.buf[self.write] = x;
    }
    /// 0 is the sample just pushed.
    pub fn back(&self, delay: usize) -> f32 {
        self.buf[(self.write + self.buf.len() - delay) & (self.buf.len() - 1)]
    }
    pub fn at(&self, delay: f32) -> f32 {
        let (whole, t) = (delay as usize, delay.fract());
        self.back(whole) * (1.0 - t) + self.back(whole + 1) * t
    }
}

/// How a volume leveller behaves for a given slider position.
pub struct Steady {
    threshold: f32,
    slope: f32,
    makeup: f32,
    attack: f32,
    release: f32,
}

impl Steady {
    /// Around the threshold it starts gently, over this many dB.
    const KNEE: f32 = 10.0;

    /// `back` is how much of what it takes from a sound at `loud` dB it gives back to everything.
    pub fn new(amount: f32, loud: f32, back: f32) -> Self {
        let (threshold, slope) = (-12.0 - 20.0 * amount, 1.0 - 1.0 / (1.0 + 4.0 * amount));
        Steady { threshold, slope, makeup: (loud - threshold) * slope * back, attack: smoothing(8.0), release: smoothing(140.0) }
    }
}

/// Brings quiet and loud passages closer. Returns the gain to apply.
#[derive(Default)]
pub struct Leveller(f32);

impl Leveller {
    pub fn run(&mut self, now: f32, s: &Steady) -> f32 {
        self.0 += (now - self.0) * if now > self.0 { s.attack } else { s.release };
        let over = db(self.0) - s.threshold;
        let over = if over.abs() < Steady::KNEE / 2.0 { (over + Steady::KNEE / 2.0).powi(2) / (2.0 * Steady::KNEE) } else { over.max(0.0) };
        gain(s.makeup - over * s.slope)
    }
}

/// Keeps a transformed sound as loud as it was, whatever has been done to it.
#[derive(Default)]
pub struct Even([f32; 2]);

impl Even {
    /// The gain to apply to `wet`, made from `dry`.
    pub fn run(&mut self, dry: f32, wet: f32) -> f32 {
        let k = smoothing(45.0);
        for (power, x) in self.0.iter_mut().zip([dry, wet]) {
            *power += (x * x - *power) * k + 1e-20;
        }
        (self.0[0] / self.0[1].max(1e-12)).sqrt().clamp(0.1, 4.0)
    }
    /// How loud the last moments were, before and after.
    pub fn loud(&self) -> [f32; 2] {
        self.0.map(f32::sqrt)
    }
}

/// Untouched up to 0.75, then bends gently and never passes 0.98.
pub fn round_off(x: f32) -> f32 {
    const KNEE: f32 = 0.75;
    let over = x.abs() - KNEE;
    if over <= 0.0 { x } else { (KNEE + (0.98 - KNEE) * (over / (0.98 - KNEE)).tanh()).copysign(x) }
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
pub mod tests {
    use super::*;

    pub fn sine(freq: f32, amp: f32) -> Vec<f32> {
        (0..48_000).map(|i| amp * (TAU * (freq as f64 * i as f64 / 48_000.0).fract() as f32).sin()).collect()
    }
    pub fn level(x: &[f32]) -> f32 {
        db((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt() * std::f32::consts::SQRT_2)
    }
    /// From -1 to 1, always the same.
    pub fn dice(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f32 / 8_388_608.0 - 1.0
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
}
