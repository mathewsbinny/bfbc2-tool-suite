//! The NumPy the harness's run uses, by value: `np.random.default_rng(entropy).choice(n, size, replace=False)`
//! (`SeedSequence`, `PCG64`, the `Generator`'s Floyd / tail-shuffle draws and its bounded integers), `np.sum`'s
//! pairwise summation, `np.linalg.norm(.., axis=1)` of 3-vectors, `np.median` and `np.percentile` (linear), and
//! `zlib.crc32`. Each is checked against NumPy's own answers (the tests below hold values NumPy 2 gave).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    reason = "NumPy's integer and float arithmetic, indexes inside the lengths just checked"
)]

const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_MULT_L: u32 = 0xca01_f9dd;
const MIX_MULT_R: u32 = 0x4973_f715;
const POOL: usize = 4;
const MULTIPLIER: u128 = 0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645;

fn hashmix(value: u32, hash_const: &mut u32) -> u32 {
    let mut v = value ^ *hash_const;
    *hash_const = hash_const.wrapping_mul(MULT_A);
    v = v.wrapping_mul(*hash_const);
    v ^ (v >> 16)
}

fn mix(x: u32, y: u32) -> u32 {
    let r = MIX_MULT_L.wrapping_mul(x).wrapping_sub(MIX_MULT_R.wrapping_mul(y));
    r ^ (r >> 16)
}

/// `_coerce_to_uint32_array` of a list of non-negative ints: each as its 32-bit words, low first (0 as one word).
#[must_use]
pub fn entropy_words(ints: &[u128]) -> Vec<u32> {
    let mut out = Vec::new();
    for &n in ints {
        if n == 0 {
            out.push(0);
        }
        let mut n = n;
        while n > 0 {
            out.push((n & 0xFFFF_FFFF) as u32);
            n >>= 32;
        }
    }
    out
}

/// `SeedSequence(entropy).generate_state(4, np.uint64)`.
fn seed_state(entropy: &[u32]) -> [u64; 4] {
    let mut pool = [0u32; POOL];
    let mut hc = INIT_A;
    for (i, slot) in pool.iter_mut().enumerate() {
        *slot = hashmix(entropy.get(i).copied().unwrap_or(0), &mut hc);
    }
    for i_src in 0..POOL {
        for i_dst in 0..POOL {
            if i_src != i_dst {
                let h = hashmix(pool[i_src], &mut hc);
                pool[i_dst] = mix(pool[i_dst], h);
            }
        }
    }
    for &e in entropy.iter().skip(POOL) {
        for slot in &mut pool {
            let h = hashmix(e, &mut hc);
            *slot = mix(*slot, h);
        }
    }
    let mut hb = INIT_B;
    let mut words = [0u32; 8];
    for (i, w) in words.iter_mut().enumerate() {
        let mut v = pool[i % POOL] ^ hb;
        hb = hb.wrapping_mul(MULT_B);
        v = v.wrapping_mul(hb);
        *w = v ^ (v >> 16);
    }
    let mut out = [0u64; 4];
    for (k, o) in out.iter_mut().enumerate() {
        *o = u64::from(words[2 * k]) | (u64::from(words[2 * k + 1]) << 32);
    }
    out
}

/// `np.random.default_rng(entropy)`: PCG64 (XSL-RR) with its 32-bit buffer.
#[derive(Debug, Clone)]
pub struct Generator {
    state: u128,
    inc: u128,
    has32: bool,
    buf32: u32,
}

impl Generator {
    /// The generator of a list of non-negative ints (`default_rng([seed, crc, ...])`).
    #[must_use]
    pub fn new(ints: &[u128]) -> Self {
        let s = seed_state(&entropy_words(ints));
        let initstate = (u128::from(s[0]) << 64) | u128::from(s[1]);
        let initseq = (u128::from(s[2]) << 64) | u128::from(s[3]);
        let mut g = Self {
            state: 0,
            inc: (initseq << 1) | 1,
            has32: false,
            buf32: 0,
        };
        g.step();
        g.state = g.state.wrapping_add(initstate);
        g.step();
        g
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(MULTIPLIER).wrapping_add(self.inc);
    }

    fn next64(&mut self) -> u64 {
        self.step();
        let s = self.state;
        let x = ((s >> 64) as u64) ^ (s as u64);
        x.rotate_right((s >> 122) as u32)
    }

    fn next32(&mut self) -> u32 {
        if self.has32 {
            self.has32 = false;
            return self.buf32;
        }
        let n = self.next64();
        self.has32 = true;
        self.buf32 = (n >> 32) as u32;
        (n & 0xFFFF_FFFF) as u32
    }

    /// `random_bounded_uint64(bitgen, 0, rng, 0, use_masked=False)`: a value in `0..=rng` (Lemire's method). `None`
    /// for a range past 32 bits (not reached by the harness's draws).
    fn bounded(&mut self, rng: u64) -> Option<u64> {
        if rng == 0 {
            return Some(0);
        }
        if rng > 0xFFFF_FFFF {
            return None;
        }
        if rng == 0xFFFF_FFFF {
            return Some(u64::from(self.next32()));
        }
        let excl = (rng as u32) + 1;
        let mut m = u64::from(self.next32()) * u64::from(excl);
        let mut left = m as u32;
        if left < excl {
            let threshold = (u32::MAX - rng as u32) % excl;
            while left < threshold {
                m = u64::from(self.next32()) * u64::from(excl);
                left = m as u32;
            }
        }
        Some(m >> 32)
    }

    fn shuffle(&mut self, data: &mut [u64], first: usize) -> Option<()> {
        for i in (first..data.len()).rev() {
            let j = self.bounded(i as u64)? as usize;
            data.swap(i, j);
        }
        Some(())
    }

    /// `choice(pop, size=size, replace=False)` (shuffle on): `None` where NumPy raises (size above pop) or the draw
    /// leaves 32 bits.
    pub fn choice(&mut self, pop: usize, size: usize) -> Option<Vec<usize>> {
        if size > pop {
            return None;
        }
        if size == 0 {
            return Some(Vec::new());
        }
        let out: Vec<u64> = if pop > 10_000 && size > pop / 50 {
            // tail shuffle of size elements
            let mut idx: Vec<u64> = (0..pop as u64).collect();
            self.shuffle(&mut idx, (pop - size).max(1))?;
            idx[pop - size..].to_vec()
        } else {
            // Floyd's algorithm over a hash set (smallest power of 2 above 1.2 * size), then a shuffle
            let set_size = (1.2 * size as f64) as u64;
            let mask = gen_mask(set_size);
            let mut hash = vec![u64::MAX; (mask + 1) as usize];
            let mut idx = vec![0u64; size];
            for j in (pop - size)..pop {
                let val = self.bounded(j as u64)?;
                let mut loc = val & mask;
                while hash[loc as usize] != u64::MAX && hash[loc as usize] != val {
                    loc = (loc + 1) & mask;
                }
                if hash[loc as usize] == u64::MAX {
                    hash[loc as usize] = val;
                    idx[j - (pop - size)] = val;
                } else {
                    let mut loc = (j as u64) & mask;
                    while hash[loc as usize] != u64::MAX {
                        loc = (loc + 1) & mask;
                    }
                    hash[loc as usize] = j as u64;
                    idx[j - (pop - size)] = j as u64;
                }
            }
            self.shuffle(&mut idx, 1)?;
            idx
        };
        Some(out.into_iter().map(|v| v as usize).collect())
    }
}

/// `_gen_mask(max)`: the smallest all-ones mask covering max.
fn gen_mask(max: u64) -> u64 {
    let mut m = max;
    m |= m >> 1;
    m |= m >> 2;
    m |= m >> 4;
    m |= m >> 8;
    m |= m >> 16;
    m |= m >> 32;
    m
}

/// `np.sum` of a float64 vector (pairwise summation in blocks of 8, from 0).
#[must_use]
pub fn sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        let mut res = 0.0;
        for &x in a {
            res += x;
        }
        return res;
    }
    if n <= 128 {
        let mut r = [0.0f64; 8];
        r.copy_from_slice(&a[..8]);
        let mut i = 8;
        while i < n - n % 8 {
            for (k, rk) in r.iter_mut().enumerate() {
                *rk += a[i + k];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        return res;
    }
    let mut n2 = n / 2;
    n2 -= n2 % 8;
    sum(&a[..n2]) + sum(&a[n2..])
}

/// `np.linalg.norm(v)` of one row of an (n, 3) array taken along axis 1: `sqrt((x*x + y*y) + z*z)`.
#[must_use]
pub fn norm_row(v: [f64; 3]) -> f64 {
    ((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2]).sqrt()
}

fn sorted(a: &[f64]) -> Vec<f64> {
    let mut s = a.to_vec();
    s.sort_by(f64::total_cmp);
    s
}

/// `float(np.median(a))` (a non-empty list without NaN).
#[must_use]
pub fn median(a: &[f64]) -> f64 {
    let s = sorted(a);
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        f64::midpoint(s[n / 2 - 1], s[n / 2])
    }
}

/// `float(np.percentile(a, q))`, method linear (a non-empty list without NaN).
#[must_use]
pub fn percentile(a: &[f64], q: f64) -> f64 {
    let s = sorted(a);
    let n = s.len() as f64;
    let qq = q / 100.0;
    #[allow(clippy::eq_op, reason = "exact NumPy alpha - beta - 1 linear percentile formula")]
    let virt = n * qq + (1.0 + qq * (1.0 - 1.0 - 1.0)) - 1.0;
    let prev = virt.floor();
    let gamma = virt - prev;
    let last = s.len() - 1;
    let clip = |x: f64| -> usize { if x < 0.0 { 0 } else { (x as usize).min(last) } };
    let (a0, b0) = (s[clip(prev)], s[clip(prev + 1.0)]);
    let diff = b0 - a0;
    if gamma >= 0.5 {
        b0 - diff * (1.0 - gamma)
    } else {
        a0 + diff * gamma
    }
}

/// `zlib.crc32(data)`.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(data);
    c.sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values NumPy 2 gave (`default_rng(entropy).choice(pop, size=size, replace=False)[:12]`).
    #[test]
    fn choice_as_numpy() {
        let cases: [(&[u128], usize, usize, &[usize]); 5] = [
            (&[1, 12345], 50, 10, &[35, 33, 4, 26, 16, 24, 20, 2, 43, 49]),
            (
                &[1, 3_735_928_559],
                20000,
                400,
                &[
                    15056, 539, 3871, 3586, 19393, 8438, 15482, 75, 11252, 18160, 16951, 13072,
                ],
            ),
            (
                &[7, 1, 1],
                6000,
                100,
                &[958, 2019, 3428, 1247, 3720, 3456, 5915, 1877, 4041, 3076, 2178, 4956],
            ),
            (
                &[1, 0],
                15000,
                400,
                &[3248, 5471, 1863, 11591, 6967, 14374, 5431, 6723, 6527, 1880, 386, 5726],
            ),
            (&[2, 99, 1], 9, 9, &[3, 2, 6, 7, 4, 1, 0, 5, 8]),
        ];
        for (ent, pop, size, want) in cases {
            let got = Generator::new(ent).choice(pop, size).unwrap_or_default();
            assert_eq!(&got[..want.len()], want, "{ent:?} {pop} {size}");
        }
    }

    #[test]
    fn statistics_as_numpy() {
        assert!((median(&[3.0, 1.0, 2.0, 10.0]) - 2.5).abs() < 1e-15);
        assert!((percentile(&[1.0, 2.5, 3.25, 7.0, 11.0], 90.0) - 9.4).abs() < 1e-12);
        assert_eq!(crc32(b"sp_009"), 4_074_797_724);
        assert_eq!(crc32(b"sp_004_b"), 3_132_780_439);
    }
}
