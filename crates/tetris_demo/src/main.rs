//! Sprint 1 runnable UI: drives `tetris_core::PlayerState` locally (thin presentation layer; no server yet).

use macroquad::prelude::*;
use std::time::{SystemTime, UNIX_EPOCH};

use tetris_core::{ActivePiece, Cell, PlayerState, Tetromino, TetrominoColor, COLS, VISIBLE_ROWS};

const CELL: f32 = 28.0;
const GRID_LINE: f32 = 1.0;
/// Automatic gravity interval (seconds per cell).
const GRAVITY_SEC: f32 = 0.65;
/// Soft drop when holding Down (seconds per step).
const SOFT_REPEAT_SEC: f32 = 0.05;

#[macroquad::main(window_conf)]
async fn main() {
    let mut state = PlayerState::new(initial_seed());
    let mut gravity_acc = 0.0_f32;
    let mut soft_acc = 0.0_f32;

    loop {
        let dt = get_frame_time();
        clear_background(Color::from_rgba(12, 14, 22, 255));

        if is_key_pressed(KeyCode::R) {
            state = PlayerState::new(random_seed());
            gravity_acc = 0.0;
            soft_acc = 0.0;
        }

        if !state.game_over {
            if is_key_pressed(KeyCode::Left) {
                state.move_left();
            }
            if is_key_pressed(KeyCode::Right) {
                state.move_right();
            }

            if is_key_pressed(KeyCode::Z) || is_key_pressed(KeyCode::Up) {
                state.rotate_cw();
            }
            if is_key_pressed(KeyCode::X) {
                state.rotate_ccw();
            }
            if is_key_pressed(KeyCode::Space) {
                state.hard_drop();
                gravity_acc = 0.0;
            }

            if is_key_down(KeyCode::Down) {
                soft_acc += dt;
                while soft_acc >= SOFT_REPEAT_SEC {
                    soft_acc -= SOFT_REPEAT_SEC;
                    state.soft_drop();
                    gravity_acc = 0.0;
                }
            } else {
                soft_acc = 0.0;
            }

            if !is_key_down(KeyCode::Down) {
                gravity_acc += dt;
                while gravity_acc >= GRAVITY_SEC {
                    gravity_acc -= GRAVITY_SEC;
                    state.gravity_tick();
                }
            }
        }

        let ox = 40.0;
        let oy = 40.0;
        draw_playfield(ox, oy, &state);
        draw_sidebar(ox + CELL * COLS as f32 + 32.0, oy, &mut state);

        if state.game_over {
            let msg = "GAME OVER - press R to restart";
            let dims = measure_text(msg, None, 28, 1.0);
            draw_text(
                msg,
                screen_width() * 0.5 - dims.width * 0.5,
                screen_height() * 0.5,
                28.0,
                Color::from_rgba(255, 90, 90, 255),
            );
        }

        next_frame().await;
    }
}

fn window_conf() -> Conf {
    Conf {
        window_title: "CSS 553 — Sprint 1 Tetris (local demo)".to_owned(),
        window_width: 920,
        window_height: 700,
        window_resizable: true,
        ..Default::default()
    }
}

fn initial_seed() -> u64 {
    std::env::var("TETRIS_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(42)
}

fn random_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(42)
}

fn draw_playfield(ox: f32, oy: f32, state: &PlayerState) {
    let w = CELL * COLS as f32;
    let h = CELL * VISIBLE_ROWS as f32;
    draw_rectangle_lines(ox - 2.0, oy - 2.0, w + 4.0, h + 4.0, 2.0, WHITE);

    for y in 0..VISIBLE_ROWS {
        for x in 0..COLS {
            let px = ox + x as f32 * CELL;
            let py = oy + y as f32 * CELL;
            let fill = match state.board.get(x as i32, y as i32) {
                None | Some(Cell::Empty) => Color::from_rgba(18, 20, 32, 255),
                Some(Cell::Filled(c)) => color_locked(c),
            };
            draw_mino(px, py, fill);
        }
    }

    if let Some(ref ap) = state.active {
        for (x, y) in ap.mino_positions() {
            if y < 0 || y >= VISIBLE_ROWS as i32 || x < 0 || x >= COLS as i32 {
                continue;
            }
            let px = ox + x as f32 * CELL;
            let py = oy + y as f32 * CELL;
            let mut c = color_active(ap.kind);
            c.a = 0.92;
            draw_mino(px, py, c);
        }
    }
}

fn draw_sidebar(x: f32, y: f32, state: &mut PlayerState) {
    draw_text("NEXT", x, y, 26.0, WHITE);
    let next = state.peek_next_piece();
    draw_mini_piece(x, y + 34.0, next);

    draw_text(
        &format!("Lines: {}", state.lines_cleared),
        x,
        y + 140.0,
        24.0,
        Color::from_rgba(200, 210, 230, 255),
    );

    draw_text(
        "Controls",
        x,
        y + 200.0,
        24.0,
        Color::from_rgba(160, 170, 200, 255),
    );
    // ASCII-only: Macroquad's default font lacks many Unicode glyphs (arrows show as boxes).
    let help = [
        "Left / Right: move",
        "Down: soft drop",
        "Z or Up: rotate CW",
        "X: rotate CCW",
        "Space: hard drop",
        "R: restart",
    ];
    for (i, line) in help.iter().enumerate() {
        draw_text(line, x, y + 228.0 + i as f32 * 22.0, 18.0, GRAY);
    }

    draw_text(
        "Sprint 1 - local core only (no network).",
        x,
        screen_height() - 48.0,
        16.0,
        Color::from_rgba(100, 110, 140, 255),
    );
}

fn draw_mini_piece(x: f32, y: f32, kind: Tetromino) {
    let cell = CELL * 0.45;
    let ap = ActivePiece::spawn(kind);
    let c = color_active(kind);
    for (mx, my) in ap.mino_positions() {
        let px = x + (mx - ap.x) as f32 * cell;
        let py = y + (my - ap.y) as f32 * cell;
        draw_rectangle(px, py, cell - 1.0, cell - 1.0, c);
    }
}

fn draw_mino(px: f32, py: f32, fill: Color) {
    draw_rectangle_lines(
        px,
        py,
        CELL,
        CELL,
        GRID_LINE,
        Color::from_rgba(40, 45, 60, 255),
    );
    draw_rectangle(px + 1.5, py + 1.5, CELL - 3.0, CELL - 3.0, fill);
}

fn color_active(t: Tetromino) -> Color {
    color_tetromino_kind(t)
}

fn color_locked(c: TetrominoColor) -> Color {
    match c {
        TetrominoColor::I => color_tetromino_kind(Tetromino::I),
        TetrominoColor::O => color_tetromino_kind(Tetromino::O),
        TetrominoColor::T => color_tetromino_kind(Tetromino::T),
        TetrominoColor::S => color_tetromino_kind(Tetromino::S),
        TetrominoColor::Z => color_tetromino_kind(Tetromino::Z),
        TetrominoColor::J => color_tetromino_kind(Tetromino::J),
        TetrominoColor::L => color_tetromino_kind(Tetromino::L),
    }
}

fn color_tetromino_kind(t: Tetromino) -> Color {
    match t {
        Tetromino::I => Color::from_rgba(80, 220, 255, 255),
        Tetromino::O => Color::from_rgba(255, 214, 80, 255),
        Tetromino::T => Color::from_rgba(200, 120, 255, 255),
        Tetromino::S => Color::from_rgba(100, 220, 120, 255),
        Tetromino::Z => Color::from_rgba(255, 110, 110, 255),
        Tetromino::J => Color::from_rgba(100, 140, 255, 255),
        Tetromino::L => Color::from_rgba(255, 170, 80, 255),
    }
}
