//! Wire messages between game client and authoritative game server (Sprint 2).
//! Framing: one JSON object per line (newline-delimited).

use serde::{Deserialize, Serialize};
use tetris_core::{Cell, PlayerState, Tetromino, COLS, VISIBLE_ROWS};

/// Player-facing board snapshot for rendering and opponent view.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WirePlayer {
    /// Row-major, `cells[y * COLS + x]`; `0` = empty, `1..=7` = mino color id.
    pub cells: Vec<u8>,
    pub active: Option<WireActive>,
    pub next_kind: u8,
    pub game_over: bool,
    pub lines: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WireActive {
    pub kind: u8,
    pub rotation: u8,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Welcome {
        slot: u8,
    },
    Waiting {
        players: u8,
    },
    Frame {
        tick: u64,
        /// Ms until **you** may swap (`0` = ready). Combines personal cooldown + opponent-swap block.
        your_swap_ms: u32,
        /// Ms until **opponent** may swap (for UI / strategy).
        opp_swap_ms: u32,
        you: WirePlayer,
        opponent: WirePlayer,
    },
    MatchEnd {
        /// `None` if both topped out in the same tick (tie); `Some(0|1)` = winning slot.
        winner: Option<u8>,
    },
}

/// First message on a TCP connection to `tetris_server` must be [`ClientMsg::Join`].
/// Afterwards only [`ClientMsg::Input`] is valid (ignored for spectators).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Join {
        /// Same id for both players (from hub); spectators use the same id.
        match_id: String,
        role: JoinRole,
    },
    Input {
        action: PlayerAction,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JoinRole {
    /// Slot `0` or `1` as assigned by the hub when a challenge is accepted.
    Player { slot: u8 },
    /// Read-only: receives [`ServerMsg::Frame`] as player 0’s perspective (left = slot 0).
    Spectator,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PlayerAction {
    MoveLeft,
    MoveRight,
    SoftDrop,
    RotateCw,
    RotateCcw,
    HardDrop,
    /// Competitive swap (Sprint 3): active piece vs opponent's next; server applies cooldown.
    Swap,
}

pub fn tetromino_to_u8(t: Tetromino) -> u8 {
    match t {
        Tetromino::I => 1,
        Tetromino::O => 2,
        Tetromino::T => 3,
        Tetromino::S => 4,
        Tetromino::Z => 5,
        Tetromino::J => 6,
        Tetromino::L => 7,
    }
}

pub fn u8_to_tetromino(b: u8) -> Option<Tetromino> {
    match b {
        1 => Some(Tetromino::I),
        2 => Some(Tetromino::O),
        3 => Some(Tetromino::T),
        4 => Some(Tetromino::S),
        5 => Some(Tetromino::Z),
        6 => Some(Tetromino::J),
        7 => Some(Tetromino::L),
        _ => None,
    }
}

fn color_to_u8(c: tetris_core::TetrominoColor) -> u8 {
    use tetris_core::TetrominoColor::*;
    match c {
        I => 1,
        O => 2,
        T => 3,
        S => 4,
        Z => 5,
        J => 6,
        L => 7,
    }
}

impl WirePlayer {
    pub fn from_player(p: &mut PlayerState) -> Self {
        let mut cells = vec![0u8; COLS * VISIBLE_ROWS];
        for y in 0..VISIBLE_ROWS {
            for x in 0..COLS {
                let idx = y * COLS + x;
                cells[idx] = match p.board.get(x as i32, y as i32) {
                    None | Some(Cell::Empty) => 0,
                    Some(Cell::Filled(c)) => color_to_u8(c),
                };
            }
        }
        let active = p.active.map(|a| WireActive {
            kind: tetromino_to_u8(a.kind),
            rotation: a.rotation,
            x: a.x,
            y: a.y,
        });
        let next_kind = tetromino_to_u8(p.peek_next_piece());
        Self {
            cells,
            active,
            next_kind,
            game_over: p.game_over,
            lines: p.lines_cleared,
        }
    }
}

pub fn encode_line<T: Serialize>(msg: &T) -> Result<String, serde_json::Error> {
    let mut s = serde_json::to_string(msg)?;
    s.push('\n');
    Ok(s)
}

pub fn decode_line<'a, T: Deserialize<'a>>(line: &'a str) -> Result<T, serde_json::Error> {
    serde_json::from_str(line.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_msg_frame_roundtrips_json() {
        let wp = WirePlayer {
            cells: vec![0; COLS * VISIBLE_ROWS],
            active: None,
            next_kind: 3,
            game_over: false,
            lines: 0,
        };
        let msg = ServerMsg::Frame {
            tick: 42,
            your_swap_ms: 0,
            opp_swap_ms: 0,
            you: wp.clone(),
            opponent: wp,
        };
        let line = encode_line(&msg).unwrap();
        let back: ServerMsg = decode_line(line.trim_end()).unwrap();
        assert!(matches!(back, ServerMsg::Frame { tick: 42, .. }));
    }

    #[test]
    fn client_msg_input_serializes() {
        let msg = ClientMsg::Input {
            action: PlayerAction::MoveLeft,
        };
        let s = serde_json::to_string(&msg).unwrap();
        assert!(s.contains("input"));
        assert!(s.contains("move_left"));
    }

    #[test]
    fn client_msg_join_roundtrips() {
        let msg = ClientMsg::Join {
            match_id: "abc-123".into(),
            role: JoinRole::Player { slot: 1 },
        };
        let line = encode_line(&msg).unwrap();
        let back: ClientMsg = decode_line(line.trim_end()).unwrap();
        assert_eq!(back, msg);
    }
}
