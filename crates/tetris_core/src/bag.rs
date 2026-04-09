use rand::seq::SliceRandom;
use rand::Rng;

use crate::piece::Tetromino;

/// Independent 7-bag sequence per player (see `docs/IMPLEMENTATION_DRIFT.md`).
#[derive(Debug)]
pub struct PieceBag<R: Rng> {
    rng: R,
    queue: Vec<Tetromino>,
}

impl<R: Rng> PieceBag<R> {
    pub fn new(rng: R) -> Self {
        let mut s = Self {
            rng,
            queue: Vec::with_capacity(7),
        };
        s.refill();
        s
    }

    fn refill(&mut self) {
        self.queue.clear();
        self.queue.extend_from_slice(&[
            Tetromino::I,
            Tetromino::O,
            Tetromino::T,
            Tetromino::S,
            Tetromino::Z,
            Tetromino::J,
            Tetromino::L,
        ]);
        self.queue.shuffle(&mut self.rng);
    }

    /// Next piece for play; refills bag when empty.
    pub fn pop(&mut self) -> Tetromino {
        if self.queue.is_empty() {
            self.refill();
        }
        self.queue.remove(0)
    }

    /// Peek at the next piece without consuming (used later for swap UI / rules).
    pub fn peek_next(&mut self) -> Tetromino {
        if self.queue.is_empty() {
            self.refill();
        }
        self.queue[0]
    }

    /// Replace the queued "next" piece (bag head) without advancing spawn — used for piece swap.
    pub fn replace_next_with(&mut self, kind: Tetromino) {
        if self.queue.is_empty() {
            self.refill();
        }
        self.queue[0] = kind;
    }

    #[cfg(test)]
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    #[test]
    fn bag_contains_seven_distinct_before_refill() {
        let mut bag = PieceBag::new(StdRng::seed_from_u64(42));
        let mut seen = std::collections::HashSet::new();
        for _ in 0..7 {
            seen.insert(bag.pop());
        }
        assert_eq!(seen.len(), 7);
    }

    #[test]
    fn independent_seeds_differ() {
        let seq = |seed: u64| {
            let mut bag = PieceBag::new(StdRng::seed_from_u64(seed));
            std::iter::repeat_with(|| bag.pop())
                .take(14)
                .collect::<Vec<_>>()
        };
        assert_ne!(seq(1), seq(2));
    }
}
