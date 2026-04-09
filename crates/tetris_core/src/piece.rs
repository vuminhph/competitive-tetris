//! Tetromino geometry (SRS-style shape states, simplified kicks in `player`).

/// The seven Guideline tetrominoes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tetromino {
    I,
    O,
    T,
    S,
    Z,
    J,
    L,
}

/// Active piece: kind + rotation + **4×4 SRS box** origin (top-left of the virtual box).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ActivePiece {
    pub kind: Tetromino,
    /// 0..4 (O uses 0 only; rotations normalize to 0).
    pub rotation: u8,
    pub x: i32,
    pub y: i32,
}

impl ActivePiece {
    /// Guideline-style spawn (hidden rows allowed via negative `y`).
    pub fn spawn(kind: Tetromino) -> Self {
        Self {
            kind,
            rotation: 0,
            x: 3,
            y: -1,
        }
    }

    /// World-space mino coordinates `(col, row)`.
    pub fn mino_positions(self) -> [(i32, i32); 4] {
        let o = offsets(self.kind, self.rotation);
        let mut out = [(0i32, 0i32); 4];
        for i in 0..4 {
            out[i] = (self.x + o[i].0 as i32, self.y + o[i].1 as i32);
        }
        out
    }

    pub fn rotated_cw(self) -> Self {
        let r = next_rotation_cw(self.kind, self.rotation);
        Self {
            rotation: r,
            ..self
        }
    }

    pub fn rotated_ccw(self) -> Self {
        let r = next_rotation_ccw(self.kind, self.rotation);
        Self {
            rotation: r,
            ..self
        }
    }
}

fn next_rotation_cw(kind: Tetromino, r: u8) -> u8 {
    match kind {
        Tetromino::O => 0,
        _ => (r + 1) % 4,
    }
}

fn next_rotation_ccw(kind: Tetromino, r: u8) -> u8 {
    match kind {
        Tetromino::O => 0,
        _ => (r + 3) % 4,
    }
}

/// Offsets inside the 4×4 SRS bounding box for each rotation state.
fn offsets(kind: Tetromino, rotation: u8) -> [(i8, i8); 4] {
    let r = (rotation % 4) as usize;
    match kind {
        Tetromino::I => [
            [(0, 1), (1, 1), (2, 1), (3, 1)],
            [(2, 0), (2, 1), (2, 2), (2, 3)],
            [(0, 2), (1, 2), (2, 2), (3, 2)],
            [(1, 0), (1, 1), (1, 2), (1, 3)],
        ][r],
        Tetromino::O => [(1, 0), (2, 0), (1, 1), (2, 1)],
        // SRS shape states (4×4 bounding box), y increases downward.
        // T: SRS states 0, R, 2, L (previous R1 was an L-shaped set of cells, not a T).
        Tetromino::T => [
            [(1, 0), (0, 1), (1, 1), (2, 1)], // spawn
            [(0, 0), (0, 1), (1, 1), (0, 2)], // R
            [(0, 0), (1, 0), (2, 0), (1, 1)], // 2 (upside-down)
            [(2, 0), (1, 1), (2, 1), (2, 2)], // L
        ][r],
        // S/Z: every state must be 4 orthogonally connected minos (SRS has two vertical states each).
        Tetromino::S => [
            [(1, 0), (2, 0), (0, 1), (1, 1)],
            [(1, 0), (0, 1), (1, 1), (0, 2)],
            [(0, 1), (1, 1), (1, 2), (2, 2)],
            [(0, 0), (0, 1), (1, 1), (1, 2)],
        ][r],
        Tetromino::Z => [
            [(0, 0), (1, 0), (1, 1), (2, 1)],
            [(1, 0), (0, 1), (1, 1), (0, 2)],
            [(1, 0), (2, 0), (0, 1), (1, 1)],
            [(0, 0), (0, 1), (1, 1), (1, 2)],
        ][r],
        Tetromino::J => [
            [(0, 0), (0, 1), (1, 1), (2, 1)],
            [(1, 0), (1, 1), (0, 2), (1, 2)],
            [(0, 0), (1, 0), (2, 0), (2, 1)],
            [(0, 0), (1, 0), (0, 1), (0, 2)],
        ][r],
        Tetromino::L => [
            [(2, 0), (0, 1), (1, 1), (2, 1)],
            [(0, 0), (0, 1), (0, 2), (1, 2)],
            [(0, 0), (1, 0), (2, 0), (0, 1)],
            [(0, 0), (1, 0), (1, 1), (1, 2)],
        ][r],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every mino must share an edge with the polyomino graph (no diagonal-only contact).
    fn offsets_are_orthogonally_connected(cells: &[(i8, i8); 4]) -> bool {
        let mut seen = [false; 4];
        seen[0] = true;
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            for j in 0..4 {
                if seen[j] {
                    continue;
                }
                let dr = (cells[i].0 - cells[j].0).abs();
                let dc = (cells[i].1 - cells[j].1).abs();
                if dr + dc == 1 {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        seen.iter().all(|&v| v)
    }

    #[test]
    fn all_tetromino_rotations_are_four_connected() {
        for kind in [
            Tetromino::I,
            Tetromino::O,
            Tetromino::T,
            Tetromino::S,
            Tetromino::Z,
            Tetromino::J,
            Tetromino::L,
        ] {
            for r in 0u8..4 {
                let o = offsets(kind, r);
                assert!(
                    offsets_are_orthogonally_connected(&o),
                    "{:?} rot {} broken: {:?}",
                    kind,
                    r,
                    o
                );
            }
        }
    }

    #[test]
    fn four_rotations_cycle_i() {
        let p = ActivePiece::spawn(Tetromino::I);
        let p1 = p.rotated_cw();
        let p2 = p1.rotated_cw();
        let p3 = p2.rotated_cw();
        let p4 = p3.rotated_cw();
        assert_eq!(p4.rotation, p.rotation);
    }

    #[test]
    fn o_rotation_stable() {
        let p = ActivePiece::spawn(Tetromino::O);
        assert_eq!(p.rotated_cw().rotation, 0);
    }
}
