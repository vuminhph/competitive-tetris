//! Authoritative Tetris rules for competitive (race) mode.
//!
//! Sprint 1 scope: single-player [`PlayerState`] with independent 7-bag sequence,
//! no hold, standard loss conditions. See workspace `docs/IMPLEMENTATION_DRIFT.md`
//! for rule interpretations.

mod bag;
mod board;
mod piece;
mod player;

pub use bag::PieceBag;
pub use board::{Board, Cell, TetrominoColor, COLS, VISIBLE_ROWS};
pub use piece::{ActivePiece, Tetromino};
pub use player::{LineClear, PlayerState, SwapError};
