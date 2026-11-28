//! NumPy's `default_rng(seed)` as far as `navwater_mesh.validate` uses it (round PX1): `SeedSequence` (its entropy
//! pool and `generate_state`), the `PCG64` bit generator (128-bit LCG, XSL-RR output, its buffered 32-bit draws), and
//! `Generator.choice(n, size, replace=False)`'s set of picks (the tail shuffle, or Floyd's algorithm with its hash
//! set; the final shuffle does not change the set). Checked against NumPy 2.5's answers (the tests below).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    reason = "NumPy's integer arithmetic, word for word"
)]

const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_MULT_L: u32 = 0xca01_f9dd;
const MIX_MULT_R: u32 = 0x4973_f715;
const XSHIFT: u32 = 16;
const PCG_MULT: u128 = 0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645;

/// `SeedSequence(entropy).generate_state(4, np.uint64)` for an int entropy below 2 ** 32.
#[must_use]
pub fn seed_state(entropy: u32) -> [u64; 4] {
    let mut hc = INIT_A;
    let mut hashmix = |v: u32| {
        let mut v = v ^ hc;
        hc = hc.wrapping_mul(MULT_A);
        v = v.wrapping_mul(hc);
        v ^ (v >> XSHIFT)
    };
    let mix = |x: u32, y: u32| {
        let r = x.wrapping_mul(MIX_MULT_L).wrapping_sub(y.wrapping_mul(MIX_MULT_R));
        r ^ (r >> XSHIFT)
    };
    let ent = [entropy];
    let mut pool = [0u32; 4];
    for (i, slot) in pool.iter_mut().enumerate() {
        *slot = hashmix(ent.get(i).copied().unwrap_or(0));
    }
    for src in 0..4 {
        for dst in 0..4 {
            if src != dst {
                let h = hashmix(pool[src]);
                pool[dst] = mix(pool[dst], h);
            }
        }
    }
    let mut hb = INIT_B;
    let mut words = [0u32; 8];
    for (k, w) in words.iter_mut().enumerate() {
        let mut v = pool[k % 4] ^ hb;
        hb = hb.wrapping_mul(MULT_B);
        v = v.wrapping_mul(hb);
        *w = v ^ (v >> XSHIFT);
    }
    let mut out = [0u64; 4];
    for (k, o) in out.iter_mut().enumerate() {
        *o = u64::from(words[2 * k]) | (u64::from(words[2 * k + 1]) << 32);
    }
    out
}

/// NumPy's `PCG64`.
#[derive(Debug, Clone)]
pub struct Pcg64 {
    /// The LCG's state.
    pub state: u128,
    /// Its increment.
    pub inc: u128,
    has32: bool,
    buf32: u32,
}

impl Pcg64 {
    /// `default_rng(seed)`'s bit generator.
    #[must_use]
    pub fn new(seed: u32) -> Self {
        let v = seed_state(seed);
        let s = (u128::from(v[0]) << 64) | u128::from(v[1]);
        let i = (u128::from(v[2]) << 64) | u128::from(v[3]);
        let mut g = Pcg64 {
            state: 0,
            inc: (i << 1) | 1,
            has32: false,
            buf32: 0,
        };
        g.step();
        g.state = g.state.wrapping_add(s);
        g.step();
        g
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
    }

    /// `next_uint64`.
    pub fn next_u64(&mut self) -> u64 {
        self.step();
        let hi = (self.state >> 64) as u64;
        let lo = self.state as u64;
        (hi ^ lo).rotate_right((self.state >> 122) as u32)
    }

    /// `next_uint32` (half of a 64-bit draw, the other half kept for the next call).
    pub fn next_u32(&mut self) -> u32 {
        if self.has32 {
            self.has32 = false;
            return self.buf32;
        }
        let n = self.next_u64();
        self.has32 = true;
        self.buf32 = (n >> 32) as u32;
        n as u32
    }

    /// `random_interval(max)`: uniform in 0..=max by masked rejection.
    pub fn interval(&mut self, max: u64) -> u64 {
        if max == 0 {
            return 0;
        }
        let mut mask = max;
        for s in [1, 2, 4, 8, 16, 32] {
            mask |= mask >> s;
        }
        if max <= 0xffff_ffff {
            loop {
                let v = u64::from(self.next_u32()) & mask;
                if v <= max {
                    return v;
                }
            }
        }
        loop {
            let v = self.next_u64() & mask;
            if v <= max {
                return v;
            }
        }
    }

    /// `random_bounded_uint64(0, rng)` (Lemire's method): uniform in 0..=rng.
    pub fn bounded(&mut self, rng: u64) -> u64 {
        if rng == 0 {
            return 0;
        }
        if rng <= 0xffff_ffff {
            if rng == 0xffff_ffff {
                return u64::from(self.next_u32());
            }
            let excl = rng + 1;
            let mut m = u64::from(self.next_u32()) * excl;
            let mut left = m & 0xffff_ffff;
            if left < excl {
                let threshold = (0xffff_ffff - rng) % excl;
                while left < threshold {
                    m = u64::from(self.next_u32()) * excl;
                    left = m & 0xffff_ffff;
                }
            }
            return m >> 32;
        }
        if rng == u64::MAX {
            return self.next_u64();
        }
        let excl = u128::from(rng) + 1;
        let mut m = u128::from(self.next_u64()) * excl;
        let mut left = m as u64;
        if u128::from(left) < excl {
            let threshold = (u128::from(u64::MAX - rng) % excl) as u64;
            while left < threshold {
                m = u128::from(self.next_u64()) * excl;
                left = m as u64;
            }
        }
        (m >> 64) as u64
    }

    /// The set of `Generator.choice(pop, size, replace=False)`'s picks (in no particular order).
    pub fn choice_set(&mut self, pop: u64, size: u64) -> Vec<u64> {
        if pop > 10_000 && size > pop / 50 {
            let mut idx: Vec<u64> = (0..pop).collect();
            let first = pop.saturating_sub(size).max(1);
            let mut i = pop;
            while i > first {
                i -= 1;
                let j = self.bounded(i);
                idx.swap(i as usize, j as usize);
            }
            return idx[(pop - size) as usize..].to_vec();
        }
        let set_size = (1.2 * size as f64) as u64;
        let mut mask = set_size;
        for s in [1, 2, 4, 8, 16, 32] {
            mask |= mask >> s;
        }
        let mut hash = vec![u64::MAX; (mask + 1) as usize];
        let mut out = Vec::with_capacity(size as usize);
        for j in pop - size..pop {
            let val = self.bounded(j);
            let mut loc = val & mask;
            while hash[loc as usize] != u64::MAX && hash[loc as usize] != val {
                loc = (loc + 1) & mask;
            }
            if hash[loc as usize] == u64::MAX {
                hash[loc as usize] = val;
                out.push(val);
            } else {
                let mut loc = j & mask;
                while hash[loc as usize] != u64::MAX {
                    loc = (loc + 1) & mask;
                }
                hash[loc as usize] = j;
                out.push(j);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_and_state_as_numpy() {
        assert_eq!(
            seed_state(0),
            [
                0xdb2c_d7e7_b0f4_78be,
                0xabf4_641a_2c71_ba49,
                0x20c6_ed6d_9d7b_8d41,
                0x2c40_99de_223c_39d4
            ]
        );
        let mut g = Pcg64::new(0);
        assert_eq!(g.state, 0x1aa1_b534_5996_452d_0958_5eb7_a695_61e3);
        assert_eq!(g.inc, 0x418d_dadb_3af7_1a82_5881_33bc_4478_73a9);
        // g.integers(0, 2**64, 3, dtype=np.uint64): full-range draws are next_uint64
        assert_eq!(
            [g.next_u64(), g.next_u64(), g.next_u64()],
            [
                11_749_869_230_777_074_271,
                4_976_686_463_289_251_617,
                755_828_109_848_996_024
            ]
        );
    }

    #[test]
    fn choice_sets_as_numpy() {
        // (population, the sum of the sorted picks of default_rng(0).choice(n, min(2000, n), replace=False))
        for (n, sum) in [
            (5u64, 10u64),
            (2000, 1_999_000),
            (2001, 1_999_858),
            (9999, 10_135_235),
            (10_001, 10_151_645),
            (50_000, 51_539_105),
            (100_000, 102_274_588),
            (100_001, 102_040_486),
            (250_000, 255_700_212),
            (1_000_000, 1_023_845_479),
        ] {
            let mut g = Pcg64::new(0);
            let p = g.choice_set(n, n.min(2000));
            assert_eq!(p.iter().sum::<u64>(), sum, "n = {n}");
        }
    }
}
