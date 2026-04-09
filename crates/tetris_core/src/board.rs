use crate::piece::ActivePiece;

/// Playfield width (Guideline).
pub const COLS: usize = 10;
/// Visible rows; locked cells only exist in `0..VISIBLE_ROWS`.
pub const VISIBLE_ROWS: usize = 20;

/// A locked mino or empty cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cell {
    #[default]
    Empty,
    Filled(TetrominoColor),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum TetrominoColor {
    I,
    O,
    T,
    S,
    Z,
    J,
    L,
}

impl From<crate::piece::Tetromino> for TetrominoColor {
    fn from(t: crate::piece::Tetromino) -> Self {
        match t {
            crate::piece::Tetromino::I => TetrominoColor::I,
            crate::piece::Tetromino::O => TetrominoColor::O,
            crate::piece::Tetromino::T => TetrominoColor::T,
            crate::piece::Tetromino::S => TetrominoColor::S,
            crate::piece::Tetromino::Z => TetrominoColor::Z,
            crate::piece::Tetromino::J => TetrominoColor::J,
            crate::piece::Tetromino::L => TetrominoColor::L,
        }
    }
}

/// Fixed grid of locked cells (`y` grows downward; `y == 0` is top).
#[derive(Clone, Debug, Default)]
pub struct Board {
    pub(crate) rows: [[Cell; COLS]; VISIBLE_ROWS],
}

impl Board {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32) -> Option<Cell> {
        if x < 0 || y < 0 {
            return None;
        }
        let x = x as usize;
        let y = y as usize;
        if x >= COLS || y >= VISIBLE_ROWS {
            return None;
        }
        Some(self.rows[y][x])
    }

    pub fn is_occupied(&self, x: i32, y: i32) -> bool {
        matches!(self.get(x, y), Some(Cell::Filled(_)))
    }

    /// Returns false if any mino lies out of bounds horizontally or below the floor.
    pub fn collides_piece(&self, piece: &ActivePiece) -> bool {
        for (x, y) in piece.mino_positions() {
            if x < 0 || x >= COLS as i32 {
                return true;
            }
            if y >= VISIBLE_ROWS as i32 {
                return true;
            }
            if y >= 0 && self.is_occupied(x, y) {
                return true;
            }
        }
        false
    }

    /// Merge locked piece; returns true if any mino ended above the visible top (loss / overflow).
    pub fn lock_piece(&mut self, piece: &ActivePiece) -> bool {
        let mut overflow = false;
        for (x, y) in piece.mino_positions() {
            if y < 0 {
                overflow = true;
                continue;
            }
            if y < VISIBLE_ROWS as i32 {
                self.rows[y as usize][x as usize] = Cell::Filled(piece.kind.into());
            }
        }
        overflow
    }

    /// Remove full rows; remaining rows keep order and **sink** to the bottom.
    pub fn clear_full_lines(&mut self) -> usize {
        let mut kept: Vec<[Cell; COLS]> = Vec::with_capacity(VISIBLE_ROWS);
        for r in 0..VISIBLE_ROWS {
            let full = (0..COLS).all(|c| matches!(self.rows[r][c], Cell::Filled(_)));
            if !full {
                kept.push(self.rows[r]);
            }
        }
        let cleared = VISIBLE_ROWS - kept.len();
        let mut new_rows = [[Cell::Empty; COLS]; VISIBLE_ROWS];
        let offset = VISIBLE_ROWS - kept.len();
        for (i, row) in kept.into_iter().enumerate() {
            new_rows[offset + i] = row;
        }
        self.rows = new_rows;
        cleared
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piece::Tetromino;

    #[test]
    fn clear_two_lines() {
        let mut b = Board::new();
        for x in 0..COLS {
            b.rows[VISIBLE_ROWS - 1][x] = Cell::Filled(TetrominoColor::I);
            b.rows[VISIBLE_ROWS - 2][x] = Cell::Filled(TetrominoColor::I);
        }
        b.rows[VISIBLE_ROWS - 3][0] = Cell::Filled(TetrominoColor::T);
        let n = b.clear_full_lines();
        assert_eq!(n, 2);
        assert!(matches!(b.rows[VISIBLE_ROWS - 1][0], Cell::Filled(_)));
        assert!(b.rows[VISIBLE_ROWS - 2]
            .iter()
            .all(|c| matches!(c, Cell::Empty)));
    }

    #[test]
    fn collision_respects_floor() {
        let b = Board::new();
        let mut p = ActivePiece::spawn(Tetromino::O);
        p.y = (VISIBLE_ROWS - 2) as i32;
        assert!(!b.collides_piece(&p));
        p.y = (VISIBLE_ROWS - 1) as i32;
        assert!(b.collides_piece(&p));
    }
}
