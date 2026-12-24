//! Repeatable random numbers.
//!
//! Shuffling data and choosing a network's starting weights both need random
//! numbers. For the record to be honest they must also be repeatable: the
//! same seed (starting number) always gives the same sequence, so anyone can
//! rerun a training run and get the same file.
//!
//! The generator is xoshiro256**, a published design by David Blackman and
//! Sebastiano Vigna, with splitmix64 (also Vigna's) to turn one seed number
//! into its starting state. Both are a few lines of arithmetic. This is not
//! for secrets, only for shuffling and sampling.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rng {
    state: [u64; 4],
}

impl Rng {
    /// A generator that will always produce the same sequence for this seed.
    pub fn new(seed: u64) -> Rng {
        let mut s = seed;
        let mut next = || {
            s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        Rng { state: [next(), next(), next(), next()] }
    }

    /// Continues from a saved state (see `state`). Used to resume a training
    /// run exactly where it stopped. The state must not be all zeros.
    pub fn from_state(state: [u64; 4]) -> Rng {
        assert!(state != [0; 4], "the generator state must not be all zeros");
        Rng { state }
    }

    /// The current state, for saving.
    pub fn state(&self) -> [u64; 4] {
        self.state
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        let s = &mut self.state;
        let result = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    /// A whole number from 0 up to but not including `n`, each equally likely.
    pub fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "below(0) has no possible answer");
        // 2^64 is usually not a multiple of n, so the top few values would
        // make some answers slightly more likely. Throw those away and draw
        // again.
        let leftover = (u64::MAX % n + 1) % n;
        let limit = u64::MAX - leftover;
        loop {
            let x = self.next_u64();
            if x <= limit {
                return x % n;
            }
        }
    }

    /// A decimal number from 0 up to but not including 1.
    pub fn unit_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A decimal number from `low` up to but not including `high`.
    pub fn range_f64(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit_f64()
    }

    /// Puts the items in a random order, every order equally likely
    /// (the Fisher-Yates shuffle).
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            items.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_sequence() {
        // The reference output of xoshiro256** from the state 1, 2, 3, 4.
        let mut rng = Rng::from_state([1, 2, 3, 4]);
        assert_eq!(rng.next_u64(), 11_520);
        assert_eq!(rng.next_u64(), 0);
        assert_eq!(rng.next_u64(), 1_509_978_240);
        assert_eq!(rng.next_u64(), 1_215_971_899_390_074_240);
    }

    #[test]
    fn the_same_seed_gives_the_same_numbers() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        let mut c = Rng::new(43);
        let from_a: Vec<u64> = (0..100).map(|_| a.next_u64()).collect();
        let from_b: Vec<u64> = (0..100).map(|_| b.next_u64()).collect();
        let from_c: Vec<u64> = (0..100).map(|_| c.next_u64()).collect();
        assert_eq!(from_a, from_b);
        assert_ne!(from_a, from_c);
    }

    #[test]
    fn saving_and_restoring_the_state_continues_the_sequence() {
        let mut rng = Rng::new(7);
        for _ in 0..10 {
            rng.next_u64();
        }
        let mut copy = Rng::from_state(rng.state());
        for _ in 0..10 {
            assert_eq!(rng.next_u64(), copy.next_u64());
        }
    }

    #[test]
    fn below_stays_in_range_and_reaches_every_value() {
        let mut rng = Rng::new(1);
        let mut counts = [0u32; 7];
        for _ in 0..70_000 {
            let x = rng.below(7);
            assert!(x < 7);
            counts[x as usize] += 1;
        }
        // Each value should turn up about 10,000 times.
        for count in counts {
            assert!((9_000..11_000).contains(&count), "{counts:?}");
        }
        assert_eq!(rng.below(1), 0);
    }

    #[test]
    fn decimals_stay_in_range() {
        let mut rng = Rng::new(2);
        for _ in 0..10_000 {
            let x = rng.unit_f64();
            assert!((0.0..1.0).contains(&x));
            let y = rng.range_f64(-0.1, 0.1);
            assert!((-0.1..0.1).contains(&y));
        }
    }

    #[test]
    fn shuffling_keeps_every_item_exactly_once() {
        let mut rng = Rng::new(3);
        let mut items: Vec<u32> = (0..1000).collect();
        rng.shuffle(&mut items);
        assert_ne!(items, (0..1000).collect::<Vec<u32>>());
        let mut sorted = items.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..1000).collect::<Vec<u32>>());
    }
}
