//! `mulberry32`: a tiny seeded generator with the same output in Rust and
//! in the browser (`lib/games/engine/rng.ts`: `Math.imul` and `>>> 0`).
//! Only 32-bit integer operations, so both sides agree bit for bit.

#[derive(Debug, Clone, serde::Serialize)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        t ^ (t >> 14)
    }

    /// `0..n` (`n > 0`), by modulo (the bias is irrelevant for a game).
    pub fn below(&mut self, n: u32) -> u32 {
        if n == 0 { 0 } else { self.next_u32() % n }
    }

    /// `lo..=hi`.
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        if hi <= lo {
            return lo;
        }
        lo + i64::from(self.below((hi - lo + 1) as u32))
    }

    /// `true` with probability `percent / 100`.
    pub fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }
}

/// Triangle wave of period `period` and amplitude `amp`, as integers:
/// `0` at phase 0, `amp` at a quarter, `0` at half, `-amp` at three quarters.
pub fn triangle(t: i64, period: i64, amp: i64) -> i64 {
    if period <= 0 || amp == 0 {
        return 0;
    }
    let p = t.rem_euclid(period);
    let q = period / 4;
    if q == 0 {
        return 0;
    }
    if p < q {
        amp * p / q
    } else if p < 3 * q {
        amp - amp * (p - q) / q
    } else {
        -amp + amp * (p - 3 * q) / q.max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_sequence() {
        // The same numbers `engine/rng.spec.ts` expects.
        let mut r = Rng::new(42);
        let v: Vec<u32> = (0..4).map(|_| r.next_u32()).collect();
        assert_eq!(v, vec![2_581_720_956, 1_925_393_290, 3_661_312_704, 2_876_485_805]);
    }

    #[test]
    fn triangle_wave() {
        assert_eq!(triangle(0, 100, 40), 0);
        assert_eq!(triangle(25, 100, 40), 40);
        assert_eq!(triangle(50, 100, 40), 0);
        assert_eq!(triangle(75, 100, 40), -40);
        assert_eq!(triangle(100, 100, 40), 0);
        assert!((0..400).all(|t| triangle(t, 100, 40).abs() <= 40));
    }
}
