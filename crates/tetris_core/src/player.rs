use rand::rngs::StdRng;
use rand::SeedableRng;

use crate::bag::PieceBag;
use crate::board::Board;
use crate::piece::{ActivePiece, Tetromino};

/// Result of locking a piece after line clears.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct LineClear {
    pub lines: u32,
}

/// Why a competitive [`PlayerState::try_swap_with_opponent`] was rejected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SwapError {
    NoActivePiece,
    CannotPlaceSwappedPiece,
}

/// Single-player authoritative state (one board + one bag). Duel wiring comes in Sprint 2.
#[derive(Debug)]
pub struct PlayerState {
    pub board: Board,
    bag: PieceBag<StdRng>,
    pub active: Option<ActivePiece>,
    pub game_over: bool,
    pub lines_cleared: u32,
}

/// Simplified wall kicks (not full SRS tables); see `docs/IMPLEMENTATION_DRIFT.md`.
const KICKS: &[(i32, i32)] = &[
    (0, 0),
    (-1, 0),
    (1, 0),
    (-2, 0),
    (2, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];

impl PlayerState {
    pub fn new(seed: u64) -> Self {
        let mut bag = PieceBag::new(StdRng::seed_from_u64(seed));
        let first = bag.pop();
        let active = ActivePiece::spawn(first);
        let board = Board::new();
        let game_over = board.collides_piece(&active);
        Self {
            board,
            bag,
            active: if game_over { None } else { Some(active) },
            game_over,
            lines_cleared: 0,
        }
    }

    /// Next piece that will spawn after the current one locks (or the bag head if idle).
    pub fn peek_next_piece(&mut self) -> Tetromino {
        self.bag.peek_next()
    }

    pub fn move_left(&mut self) -> bool {
        self.translate(-1, 0)
    }

    pub fn move_right(&mut self) -> bool {
        self.translate(1, 0)
    }

    /// One cell down; if blocked, locks the piece. Returns `true` if the piece moved down.
    pub fn soft_drop(&mut self) -> bool {
        let Some(p) = self.active else {
            return false;
        };
        let mut n = p;
        n.y += 1;
        if self.board.collides_piece(&n) {
            self.lock_active_piece();
            return false;
        }
        self.active = Some(n);
        true
    }

    /// Drop to floor and lock.
    pub fn hard_drop(&mut self) {
        let Some(mut p) = self.active else {
            return;
        };
        loop {
            let mut n = p;
            n.y += 1;
            if self.board.collides_piece(&n) {
                break;
            }
            p = n;
        }
        self.active = Some(p);
        self.lock_active_piece();
    }

    pub fn rotate_cw(&mut self) -> bool {
        self.rotate_with(|p| p.rotated_cw())
    }

    pub fn rotate_ccw(&mut self) -> bool {
        self.rotate_with(|p| p.rotated_ccw())
    }

    /// Gravity tick: same semantics as [`Self::soft_drop`].
    pub fn gravity_tick(&mut self) -> bool {
        self.soft_drop()
    }

    /// Trade this player's active tetromino for the opponent's **next** bag piece (Sprint 3).
    /// Incoming piece uses **spawn rotation** at the current `(x, y)` with simplified kicks.
    /// On success, the opponent's queue head becomes this player's former `kind`.
    pub fn try_swap_with_opponent(&mut self, opponent: &mut PlayerState) -> Result<(), SwapError> {
        let Some(cur) = self.active else {
            return Err(SwapError::NoActivePiece);
        };
        if self.game_over || opponent.game_over {
            return Err(SwapError::NoActivePiece);
        }
        let incoming = opponent.peek_next_piece();
        let outgoing = cur.kind;
        let base = ActivePiece {
            kind: incoming,
            rotation: 0,
            x: cur.x,
            y: cur.y,
        };
        let placed = self
            .find_swap_placement(base)
            .ok_or(SwapError::CannotPlaceSwappedPiece)?;
        opponent.bag.replace_next_with(outgoing);
        self.active = Some(placed);
        Ok(())
    }

    fn find_swap_placement(&self, base: ActivePiece) -> Option<ActivePiece> {
        for &(dx, dy) in KICKS {
            let c = ActivePiece {
                x: base.x + dx,
                y: base.y + dy,
                kind: base.kind,
                rotation: base.rotation,
            };
            if !self.board.collides_piece(&c) {
                return Some(c);
            }
        }
        None
    }

    fn translate(&mut self, dx: i32, dy: i32) -> bool {
        let Some(p) = self.active else {
            return false;
        };
        let mut n = p;
        n.x += dx;
        n.y += dy;
        if self.board.collides_piece(&n) {
            return false;
        }
        self.active = Some(n);
        true
    }

    fn rotate_with(&mut self, f: impl Fn(ActivePiece) -> ActivePiece) -> bool {
        let Some(p) = self.active else {
            return false;
        };
        let rotated = f(p);
        for &(dx, dy) in KICKS {
            let c = ActivePiece {
                x: p.x + dx,
                y: p.y + dy,
                kind: rotated.kind,
                rotation: rotated.rotation,
            };
            if !self.board.collides_piece(&c) {
                self.active = Some(c);
                return true;
            }
        }
        false
    }

    fn lock_active_piece(&mut self) {
        let Some(p) = self.active.take() else {
            return;
        };
        let overflow = self.board.lock_piece(&p);
        if overflow {
            self.game_over = true;
            return;
        }
        let cleared = self.board.clear_full_lines();
        self.lines_cleared += cleared as u32;
        self.spawn_next();
    }

    fn spawn_next(&mut self) {
        let next = self.bag.pop();
        let piece = ActivePiece::spawn(next);
        if self.board.collides_piece(&piece) {
            self.game_over = true;
            return;
        }
        self.active = Some(piece);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Cell, TetrominoColor, COLS, VISIBLE_ROWS};

    #[test]
    fn new_game_has_active_and_peek() {
        let mut s = PlayerState::new(99);
        assert!(!s.game_over);
        assert!(s.active.is_some());
        let _ = s.peek_next_piece();
    }

    #[test]
    fn repeated_drops_end_in_game_over() {
        let mut s = PlayerState::new(7);
        for _ in 0..512 {
            if s.game_over {
                break;
            }
            s.hard_drop();
        }
        assert!(s.game_over);
    }

    #[test]
    fn swap_trades_active_with_opponent_next() {
        let mut a = PlayerState::new(100);
        let mut b = PlayerState::new(200);
        let a_kind = a.active.unwrap().kind;
        let b_next_before = b.peek_next_piece();
        a.try_swap_with_opponent(&mut b).expect("swap");
        assert_eq!(a.active.unwrap().kind, b_next_before);
        assert_eq!(b.peek_next_piece(), a_kind);
    }

    #[test]
    fn line_clear_updates_counter() {
        let mut s = PlayerState::new(3);
        let bottom = VISIBLE_ROWS - 1;
        for x in 0..COLS.saturating_sub(1) {
            s.board.rows[bottom][x] = Cell::Filled(TetrominoColor::T);
        }
        // Vertical I in column 9; bottom mino lands in the only hole.
        s.active = Some(ActivePiece {
            kind: Tetromino::I,
            rotation: 1,
            x: 7,
            y: (bottom - 3) as i32,
        });
        s.hard_drop();
        assert!(s.lines_cleared >= 1);
    }
}
