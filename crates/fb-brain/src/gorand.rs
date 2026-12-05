//! Go's `math/rand` seeded source and `Rand::Perm`, reproduced bit for bit so
//! k-means starts from the same centroids as the Go implementation.

use crate::gorand_table::RNG_COOKED;

const RNG_LEN: usize = 607;
const RNG_TAP: usize = 273;
const INT32_MAX: i64 = (1 << 31) - 1;
const RNG_MASK: u64 = (1 << 63) - 1;

/// Seeded additive lagged Fibonacci generator.
pub(crate) struct GoRand {
    tap: usize,
    feed: usize,
    vec: [i64; RNG_LEN],
}

fn seedrand(x: i32) -> i32 {
    const A: i32 = 48271;
    const Q: i32 = 44488;
    const R: i32 = 3399;
    let hi = x / Q;
    let lo = x % Q;
    let mut x = A.wrapping_mul(lo).wrapping_sub(R.wrapping_mul(hi));
    if x < 0 {
        x = x.wrapping_add(INT32_MAX as i32);
    }
    x
}

impl GoRand {
    /// Equivalent of `rand.New(rand.NewSource(seed))`.
    pub(crate) fn new(seed: i64) -> Self {
        let mut seed = seed % INT32_MAX;
        if seed < 0 {
            seed += INT32_MAX;
        }
        if seed == 0 {
            seed = 89_482_311;
        }
        let mut vec = [0_i64; RNG_LEN];
        let mut x = seed as i32;
        for i in -20_i32..RNG_LEN as i32 {
            x = seedrand(x);
            if i >= 0 {
                let mut u = i64::from(x) << 40;
                x = seedrand(x);
                u ^= i64::from(x) << 20;
                x = seedrand(x);
                u ^= i64::from(x);
                u ^= RNG_COOKED[i as usize];
                vec[i as usize] = u;
            }
        }
        Self {
            tap: 0,
            feed: RNG_LEN - RNG_TAP,
            vec,
        }
    }

    fn uint64(&mut self) -> u64 {
        self.tap = if self.tap == 0 {
            RNG_LEN - 1
        } else {
            self.tap - 1
        };
        self.feed = if self.feed == 0 {
            RNG_LEN - 1
        } else {
            self.feed - 1
        };
        let x = self.vec[self.feed].wrapping_add(self.vec[self.tap]);
        self.vec[self.feed] = x;
        x as u64
    }

    fn int31(&mut self) -> i32 {
        ((self.uint64() & RNG_MASK) >> 32) as i32
    }

    fn int31n(&mut self, n: i32) -> i32 {
        if n & (n - 1) == 0 {
            return self.int31() & (n - 1);
        }
        let max = ((1_u32 << 31) - 1 - (1_u32 << 31) % n as u32) as i32;
        let mut v = self.int31();
        while v > max {
            v = self.int31();
        }
        v % n
    }

    /// Equivalent of `Rand.Perm(n)`.
    pub(crate) fn perm(&mut self, n: usize) -> Vec<usize> {
        let mut m = vec![0_usize; n];
        for i in 0..n {
            let j = self.int31n((i + 1) as i32) as usize;
            m[i] = m[j];
            m[j] = i;
        }
        m
    }
}
