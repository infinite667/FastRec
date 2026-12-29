//! Takes the place of the crate `easyfft` (see `[patch.crates-io]` in the main
//! Cargo.toml), for `nnnoiseless` alone. The original brings `rustfft`, which has
//! code for every size and processor; the noise filter only ever transforms 960
//! real numbers. Same names, same results, same scale: neither way divides.

pub use num_complex;

pub mod prelude {
    pub use crate::dyn_size::realfft::{DynRealFft, DynRealIfft};
}

pub mod dyn_size {
    pub mod realfft {
        pub use crate::{DynRealDft, DynRealFft, DynRealIfft};
    }
}

use num_complex::Complex32;
use std::cell::RefCell;
use std::f64::consts::TAU;
use std::ops::{Deref, MulAssign};

/// What a real signal is made of, from the offset up to half its length.
#[derive(Debug, Clone)]
pub struct DynRealDft<T = f32> {
    bins: Vec<Complex32>,
    signal_len: usize,
    of: std::marker::PhantomData<T>,
}

impl DynRealDft<f32> {
    pub fn new(offset: f32, bins: &[Complex32], signal_len: usize) -> Self {
        assert_eq!(bins.len(), signal_len / 2);
        let bins = std::iter::once(Complex32::new(offset, 0.0)).chain(bins.iter().copied()).collect();
        Self { bins, signal_len, of: std::marker::PhantomData }
    }

    pub fn get_offset(&self) -> &f32 {
        &self.bins[0].re
    }

    pub fn get_offset_mut(&mut self) -> &mut f32 {
        &mut self.bins[0].re
    }

    pub fn get_frequency_bins(&self) -> &[Complex32] {
        &self.bins[1..]
    }

    pub fn get_frequency_bins_mut(&mut self) -> &mut [Complex32] {
        &mut self.bins[1..]
    }
}

impl Deref for DynRealDft<f32> {
    type Target = [Complex32];

    fn deref(&self) -> &[Complex32] {
        &self.bins
    }
}

impl MulAssign<f32> for DynRealDft<f32> {
    fn mul_assign(&mut self, by: f32) {
        self.bins.iter_mut().for_each(|bin| *bin *= by);
    }
}

impl MulAssign<&[f32]> for DynRealDft<f32> {
    fn mul_assign(&mut self, by: &[f32]) {
        assert_eq!(self.bins.len(), by.len());
        self.bins.iter_mut().zip(by).for_each(|(bin, by)| *bin *= by);
    }
}

pub trait DynRealFft<T> {
    fn real_fft_using(&self, output: &mut DynRealDft<T>);
}

pub trait DynRealIfft<T> {
    fn real_ifft_using(&self, output: &mut [T]);
}

impl DynRealFft<f32> for [f32] {
    fn real_fft_using(&self, output: &mut DynRealDft<f32>) {
        assert_eq!(self.len(), output.signal_len);
        with_plan(self.len(), |plan| plan.forward(self, &mut output.bins));
    }
}

impl DynRealIfft<f32> for DynRealDft<f32> {
    fn real_ifft_using(&self, output: &mut [f32]) {
        assert_eq!(output.len(), self.signal_len);
        with_plan(self.signal_len, |plan| plan.back(&self.bins, output));
    }
}

/// Everything that is the same each time. One per thread, as there is one length.
fn with_plan(len: usize, work: impl FnOnce(&mut Plan)) {
    thread_local!(static PLAN: RefCell<Option<Plan>> = const { RefCell::new(None) });
    PLAN.with_borrow_mut(|kept| {
        let plan = kept.take().filter(|plan| plan.len == len).unwrap_or_else(|| Plan::new(len));
        work(kept.insert(plan));
    });
}

/// A real signal is transformed as a complex one of half the length, with every
/// second number as the imaginary part, and taken apart afterwards.
struct Plan {
    len: usize,
    /// The half length as a product of 4, 2, 3 and 5.
    factors: Vec<usize>,
    /// `e^(-i * TAU * n / half)` and `e^(-i * TAU * n / len)`.
    turns: Vec<Complex32>,
    half_turns: Vec<Complex32>,
    from: Vec<Complex32>,
    to: Vec<Complex32>,
}

fn turn(n: usize, of: usize) -> Complex32 {
    let angle = -TAU * n as f64 / of as f64;
    Complex32::new(angle.cos() as f32, angle.sin() as f32)
}

impl Plan {
    fn new(len: usize) -> Self {
        let half = len / 2;
        assert!(len > 0 && len % 2 == 0, "an even length");
        let (mut left, mut factors) = (half, Vec::new());
        for factor in [4, 2, 3, 5] {
            while left % factor == 0 {
                factors.push(factor);
                left /= factor;
            }
        }
        assert_eq!(left, 1, "a length of 2, 3 and 5 only");
        Self {
            len,
            factors,
            turns: (0..half).map(|n| turn(n, half)).collect(),
            half_turns: (0..=half / 2).map(|n| turn(n, len)).collect(),
            from: vec![Complex32::default(); half],
            to: vec![Complex32::default(); half],
        }
    }

    fn forward(&mut self, signal: &[f32], bins: &mut [Complex32]) {
        for (z, pair) in self.from.iter_mut().zip(signal.chunks_exact(2)) {
            *z = Complex32::new(pair[0], pair[1]);
        }
        transform(&self.from, 1, &mut self.to, &self.factors, &self.turns);
        let half = self.from.len();
        for k in 0..=half / 2 {
            let (a, b) = (self.to[k], self.to[(half - k) % half].conj());
            let (even, odd) = ((a + b) * 0.5, (a - b) * 0.5);
            // Times -i and the turn that the second numbers are behind.
            let odd = Complex32::new(odd.im, -odd.re) * self.half_turns[k];
            bins[half - k] = (even - odd).conj();
            bins[k] = even + odd;
        }
    }

    fn back(&mut self, bins: &[Complex32], signal: &mut [f32]) {
        let half = self.from.len();
        // These two have no imaginary part in a real signal.
        let real = |k: usize| if k == 0 || k == half { Complex32::new(bins[k].re, 0.0) } else { bins[k] };
        for k in 0..=half / 2 {
            let (a, b) = (real(k), real(half - k).conj());
            let (even, odd) = (a + b, (a - b) * self.half_turns[k].conj());
            let odd = Complex32::new(-odd.im, odd.re);
            // Turned around, so that the way forward leads back.
            self.from[k] = (even + odd).conj();
            self.from[(half - k) % half] = even - odd;
        }
        transform(&self.from, 1, &mut self.to, &self.factors, &self.turns);
        for (pair, z) in signal.chunks_exact_mut(2).zip(&self.to) {
            (pair[0], pair[1]) = (z.re, -z.im);
        }
    }
}

/// Every `step`th number of `from`, transformed into `to`.
fn transform(from: &[Complex32], step: usize, to: &mut [Complex32], factors: &[usize], turns: &[Complex32]) {
    let Some((&factor, others)) = factors.split_first() else {
        to[0] = from[0];
        return;
    };
    let part = to.len() / factor;
    if part == 1 {
        to.iter_mut().zip(from.iter().step_by(step)).for_each(|(to, from)| *to = *from);
    } else {
        for (n, to) in to.chunks_exact_mut(part).enumerate() {
            transform(&from[n * step..], step * factor, to, others, turns);
        }
    }
    match factor {
        2 => join::<2>(to, part, step, turns, |[a, b]| [a + b, a - b]),
        3 => join::<3>(to, part, step, turns, |[a, b, c]| {
            let (sum, off) = (b + c, turned(b - c) * 0.866_025_4);
            let mid = a - sum * 0.5;
            [a + sum, mid + off, mid - off]
        }),
        4 => join::<4>(to, part, step, turns, |[a, b, c, d]| {
            let (ac, a_c, bd, b_d) = (a + c, a - c, b + d, turned(b - d));
            [ac + bd, a_c + b_d, ac - bd, a_c - b_d]
        }),
        _ => join::<5>(to, part, step, turns, |[a, b, c, d, e]| {
            const COS: [f32; 2] = [0.309_017, -0.809_017];
            const SIN: [f32; 2] = [0.951_056_5, 0.587_785_25];
            let (be, b_e, cd, c_d) = (b + e, turned(b - e), c + d, turned(c - d));
            let (near, near_off) = (a + be * COS[0] + cd * COS[1], b_e * SIN[0] + c_d * SIN[1]);
            let (far, far_off) = (a + be * COS[1] + cd * COS[0], b_e * SIN[1] - c_d * SIN[0]);
            [a + be + cd, near + near_off, far + far_off, far - far_off, near - near_off]
        }),
    }
}

/// Times -i.
fn turned(z: Complex32) -> Complex32 {
    Complex32::new(z.im, -z.re)
}

#[inline(always)]
fn join<const N: usize>(
    to: &mut [Complex32],
    part: usize,
    step: usize,
    turns: &[Complex32],
    small: impl Fn([Complex32; N]) -> [Complex32; N],
) {
    assert!(to.len() == N * part && turns.len() >= to.len() * step);
    for k in 0..part {
        let parts = std::array::from_fn(|n| match k {
            0 => to[n * part],
            _ => to[n * part + k] * turns[n * k * step],
        });
        for (n, value) in small(parts).into_iter().enumerate() {
            to[n * part + k] = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize) -> Vec<f32> {
        let mut seed = 1_u32;
        let next = |_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 32_768.0 - 1.0
        };
        (0..len).map(next).collect()
    }

    fn empty(len: usize) -> DynRealDft<f32> {
        DynRealDft::new(0.0, &vec![Complex32::default(); len / 2], len)
    }

    #[test]
    fn it_is_what_the_formula_says() {
        for len in [2, 4, 6, 8, 10, 30, 32, 60, 120, 960] {
            let (signal, mut dft) = (noise(len), empty(len));
            signal[..].real_fft_using(&mut dft);
            for (k, is) in dft.iter().enumerate() {
                let (mut re, mut im) = (0.0_f64, 0.0_f64);
                for (n, x) in signal.iter().enumerate() {
                    let angle = -TAU * (k * n % len) as f64 / len as f64;
                    re += f64::from(*x) * angle.cos();
                    im += f64::from(*x) * angle.sin();
                }
                let off = (f64::from(is.re) - re).hypot(f64::from(is.im) - im);
                assert!(off < 1e-5 * len as f64, "{len}, {k}: {is} is not {re} {im}");
            }
        }
    }

    #[test]
    fn there_and_back_is_the_signal_times_its_length() {
        for len in [2, 4, 6, 10, 32, 120, 960] {
            let (signal, mut dft, mut back) = (noise(len), empty(len), vec![0.0; len]);
            signal[..].real_fft_using(&mut dft);
            dft.real_ifft_using(&mut back);
            assert!(signal.iter().zip(&back).all(|(a, b)| (a - b / len as f32).abs() < 1e-5), "{len}");
        }
    }

    #[test]
    fn offset_and_bins_are_one_list() {
        let mut dft = DynRealDft::new(2.0, &[Complex32::new(1.0, 1.0); 2], 4);
        dft *= 2.0;
        dft *= &[1.0, 0.5, 2.0][..];
        assert_eq!((*dft.get_offset(), dft.len()), (4.0, 3));
        assert_eq!(dft.get_frequency_bins(), [Complex32::new(1.0, 1.0), Complex32::new(4.0, 4.0)]);
    }
}
