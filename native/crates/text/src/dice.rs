//! Numbers that look thrown by chance, for the tests, and are the same ones on every run: a
//! test that fails fails again the next time.

pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// A number from 0 to `limit`, `limit` itself not included.
    pub fn below(&mut self, limit: usize) -> usize {
        // A well known way ("linear congruential") to get from one number to the next.
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % limit
    }
}
