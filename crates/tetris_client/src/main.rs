//! Split-screen network client: thin UI + input; rules on `tetris_server`.
//! With `TETRIS_HUB`, polls the lobby HTTP API until a match is assigned.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use macroquad::prelude::*;

use tetris_core::{ActivePiece, Tetromino, COLS, VISIBLE_ROWS};
use tetris_protocol::{
    encode_line, u8_to_tetromino, ClientMsg, JoinRole, PlayerAction, ServerMsg, WirePlayer,
};

const CELL: f32 = 22.0;
const GRID_LINE: f32 = 1.0;
const SOFT_REPEAT: Duration = Duration::from_millis(50);

fn default_game_addr() -> String {
    std::env::var("TETRIS_SERVER").unwrap_or_else(|_| "127.0.0.1:7878".to_string())
}

fn match_id_env() -> String {
    std::env::var("TETRIS_MATCH_ID").unwrap_or_else(|_| "dev".to_string())
}

fn slot_env() -> u8 {
    std::env::var("TETRIS_SLOT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn spectate_env() -> bool {
    matches!(
        std::env::var("TETRIS_SPECTATE")
            .unwrap_or_default()
            .as_str(),
        "1" | "true" | "yes"
    )
}

struct PendingFromHub {
    game_host: String,
    game_port: u16,
    match_id: String,
    slot: u8,
    token: String,
    hub: String,
}

enum UiPhase {
    Lobby {
        status_line: String,
        rankings: Vec<String>,
    },
    Connecting,
    Waiting {
        slot: u8,
    },
    Playing {
        slot: u8,
        tick: u64,
        your_swap_ms: u32,
        opp_swap_ms: u32,
        you: WirePlayer,
        opponent: WirePlayer,
        spectate: bool,
    },
    Ended {
        slot: u8,
        winner: Option<u8>,
    },
}

#[macroquad::main(window_conf)]
async fn main() {
    let hub_base = std::env::var("TETRIS_HUB").ok();
    let spectate = spectate_env();

    let (pending_tx, pending_rx) = mpsc::channel::<PendingFromHub>();

    if let Some(ref hub) = hub_base {
        let name = std::env::var("TETRIS_NAME").unwrap_or_else(|_| "Player".to_string());
        let token_existing = std::env::var("TETRIS_TOKEN").ok();
        let hub = hub.clone();
        thread::spawn(move || hub_poll_thread(hub, name, token_existing, pending_tx));
    }

    let mut phase = if hub_base.is_some() {
        UiPhase::Lobby {
            status_line: "Lobby: waiting for hub / pending match…".to_string(),
            rankings: fetch_rankings(hub_base.as_deref()),
        }
    } else {
        UiPhase::Connecting
    };

    let mut net: Option<(mpsc::Receiver<ServerMsg>, Arc<Mutex<TcpStream>>)> = None;
    let mut last_sent_soft = Instant::now();
    let mut last_rank_poll = Instant::now();

    loop {
        let _dt = get_frame_time();
        clear_background(Color::from_rgba(12, 14, 22, 255));

        if let Some(ref h) = hub_base {
            if last_rank_poll.elapsed() > Duration::from_secs(3) {
                if let UiPhase::Lobby { rankings, .. } = &mut phase {
                    *rankings = fetch_rankings(Some(h));
                }
                last_rank_poll = Instant::now();
            }
        }

        if hub_base.is_some() {
            if let Ok(p) = pending_rx.try_recv() {
                let addr = format!("{}:{}", p.game_host, p.game_port);
                let join = if spectate {
                    ClientMsg::Join {
                        match_id: p.match_id.clone(),
                        role: JoinRole::Spectator,
                    }
                } else {
                    ClientMsg::Join {
                        match_id: p.match_id.clone(),
                        role: JoinRole::Player { slot: p.slot },
                    }
                };
                phase = UiPhase::Connecting;
                net = connect_net(&addr, join).ok();
                let _ = clear_pending_http(&p.hub, &p.token);
                if net.is_none() {
                    phase = UiPhase::Lobby {
                        status_line: "Failed to connect to game server.".to_string(),
                        rankings: fetch_rankings(hub_base.as_deref()),
                    };
                }
            }
        }

        if net.is_none() && matches!(phase, UiPhase::Connecting) && hub_base.is_none() {
            let join = if spectate {
                ClientMsg::Join {
                    match_id: match_id_env(),
                    role: JoinRole::Spectator,
                }
            } else {
                ClientMsg::Join {
                    match_id: match_id_env(),
                    role: JoinRole::Player { slot: slot_env() },
                }
            };
            let addr = default_game_addr();
            match connect_net(&addr, join) {
                Ok(n) => net = Some(n),
                Err(e) => eprintln!("connect {} failed: {}", addr, e),
            }
        }

        while let Some((ref net_rx, _)) = net {
            if let Ok(msg) = net_rx.try_recv() {
                match msg {
                    ServerMsg::Welcome { slot } => {
                        phase = UiPhase::Waiting { slot };
                    }
                    ServerMsg::Waiting { .. } => {}
                    ServerMsg::Frame {
                        tick,
                        your_swap_ms,
                        opp_swap_ms,
                        you,
                        opponent,
                    } => {
                        let slot = match &phase {
                            UiPhase::Waiting { slot } | UiPhase::Playing { slot, .. } => *slot,
                            UiPhase::Ended { slot, .. } => *slot,
                            UiPhase::Lobby { .. } | UiPhase::Connecting => 0,
                        };
                        phase = UiPhase::Playing {
                            slot,
                            tick,
                            your_swap_ms,
                            opp_swap_ms,
                            you,
                            opponent,
                            spectate,
                        };
                    }
                    ServerMsg::MatchEnd { winner } => {
                        let slot = match &phase {
                            UiPhase::Waiting { slot }
                            | UiPhase::Playing { slot, .. }
                            | UiPhase::Ended { slot, .. } => *slot,
                            UiPhase::Lobby { .. } | UiPhase::Connecting => 0,
                        };
                        phase = UiPhase::Ended { slot, winner };
                    }
                }
            } else {
                break;
            }
        }

        if let UiPhase::Playing {
            spectate: false, ..
        } = &phase
        {
            if let Some((_, writer)) = &net {
                if is_key_pressed(KeyCode::Left) {
                    send_action(writer, PlayerAction::MoveLeft);
                }
                if is_key_pressed(KeyCode::Right) {
                    send_action(writer, PlayerAction::MoveRight);
                }
                if is_key_pressed(KeyCode::Z) || is_key_pressed(KeyCode::Up) {
                    send_action(writer, PlayerAction::RotateCw);
                }
                if is_key_pressed(KeyCode::X) {
                    send_action(writer, PlayerAction::RotateCcw);
                }
                if is_key_pressed(KeyCode::Space) {
                    send_action(writer, PlayerAction::HardDrop);
                }
                if is_key_down(KeyCode::Down) && last_sent_soft.elapsed() >= SOFT_REPEAT {
                    send_action(writer, PlayerAction::SoftDrop);
                    last_sent_soft = Instant::now();
                }
                if is_key_pressed(KeyCode::C) {
                    send_action(writer, PlayerAction::Swap);
                }
            }
        }

        let w = screen_width();
        let margin = 24.0;
        let board_px = CELL * COLS as f32;
        let gap = 32.0;
        let total_w = board_px * 2.0 + gap + margin * 2.0;
        let ox0 = (w - total_w) * 0.5 + margin;
        let oy = 56.0;

        match &phase {
            UiPhase::Lobby {
                status_line,
                rankings,
                ..
            } => {
                draw_center(
                    "Tetris — lobby (set TETRIS_NAME / accept challenge on hub)",
                    22.0,
                );
                draw_text(status_line, 40.0, 120.0, 18.0, WHITE);
                draw_text(
                    "Top ratings (public):",
                    40.0,
                    160.0,
                    20.0,
                    Color::from_rgba(180, 190, 220, 255),
                );
                for (i, line) in rankings.iter().take(12).enumerate() {
                    draw_text(
                        line,
                        40.0,
                        190.0 + i as f32 * 22.0,
                        18.0,
                        Color::from_rgba(160, 170, 200, 255),
                    );
                }
            }
            UiPhase::Connecting => {
                draw_center("Connecting to game server...", 28.0);
            }
            UiPhase::Waiting { slot } => {
                draw_center(
                    &format!("Waiting for opponent... (you are player {slot})"),
                    24.0,
                );
            }
            UiPhase::Playing {
                tick,
                your_swap_ms,
                opp_swap_ms,
                you,
                opponent,
                spectate,
                ..
            } => {
                let title = if *spectate {
                    "SPECTATING (read-only)"
                } else {
                    "YOU"
                };
                draw_text(title, ox0, 28.0, 22.0, WHITE);
                draw_text("OPPONENT", ox0 + board_px + gap, 28.0, 22.0, WHITE);
                draw_text(
                    &format!("srv tick {tick}"),
                    ox0 + board_px * 0.35,
                    6.0,
                    14.0,
                    Color::from_rgba(120, 130, 160, 255),
                );
                if !spectate {
                    let y_sec = (*your_swap_ms as f32) / 1000.0;
                    let o_sec = (*opp_swap_ms as f32) / 1000.0;
                    let your_line = if *your_swap_ms == 0 {
                        "Your swap: READY (C)".to_string()
                    } else {
                        format!("Your swap: {y_sec:.1}s")
                    };
                    let opp_line = if *opp_swap_ms == 0 {
                        "Opp swap: READY".to_string()
                    } else {
                        format!("Opp swap: {o_sec:.1}s")
                    };
                    draw_text(
                        &your_line,
                        ox0 + board_px * 0.05,
                        22.0,
                        16.0,
                        if *your_swap_ms == 0 {
                            Color::from_rgba(120, 220, 160, 255)
                        } else {
                            Color::from_rgba(220, 180, 100, 255)
                        },
                    );
                    draw_text(
                        &opp_line,
                        ox0 + board_px * 0.05,
                        40.0,
                        14.0,
                        Color::from_rgba(150, 160, 190, 255),
                    );
                }
                draw_wire_board(ox0, oy, you, true);
                draw_wire_board(ox0 + board_px + gap, oy, opponent, false);
                draw_next_mini(ox0 + board_px - 4.0, oy + board_px * 0.72, you.next_kind);
                draw_next_mini(
                    ox0 + board_px * 2.0 + gap - 4.0,
                    oy + board_px * 0.72,
                    opponent.next_kind,
                );
                draw_help(ox0, oy + CELL * VISIBLE_ROWS as f32 + 16.0, *spectate);
            }
            UiPhase::Ended { slot, winner } => {
                let msg = if spectate_env() {
                    match winner {
                        None => "Match over — tie (spectator)".to_string(),
                        Some(w) => format!("Match over — winner: player {w}"),
                    }
                } else {
                    match winner {
                        None => "Match over - tie".to_string(),
                        Some(w) if *w == *slot => "You win!".to_string(),
                        Some(_) => "You lose.".to_string(),
                    }
                };
                draw_center(&msg, 36.0);
            }
        }

        next_frame().await;
    }
}

fn window_conf() -> Conf {
    Conf {
        window_title: "CSS 553 - Tetris (network)".to_owned(),
        window_width: 1100,
        window_height: 720,
        window_resizable: true,
        ..Default::default()
    }
}

fn hub_poll_thread(
    hub: String,
    name: String,
    token_existing: Option<String>,
    pending_tx: mpsc::Sender<PendingFromHub>,
) {
    let token = match token_existing {
        Some(t) => t,
        None => match hub_register(&hub, &name) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("hub register failed: {e}");
                return;
            }
        },
    };

    loop {
        match hub_pending(&hub, &token) {
            Ok(Some((match_id, slot, host, port))) => {
                let _ = pending_tx.send(PendingFromHub {
                    game_host: host,
                    game_port: port,
                    match_id,
                    slot,
                    token: token.clone(),
                    hub: hub.clone(),
                });
                return;
            }
            Ok(None) => {}
            Err(e) => eprintln!("hub pending poll: {e}"),
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn hub_register(hub: &str, name: &str) -> Result<String, String> {
    let url = format!("{}/api/register", hub.trim_end_matches('/'));
    let body = serde_json::json!({ "name": name });
    let resp = ureq::post(&url)
        .send_json(body)
        .map_err(|e| e.to_string())?;
    if resp.status() >= 400 {
        return Err(format!("HTTP {}", resp.status()));
    }
    let v: serde_json::Value = resp.into_json().map_err(|e| e.to_string())?;
    v.get("token")
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "no token".to_string())
}

fn hub_pending(hub: &str, token: &str) -> Result<Option<(String, u8, String, u16)>, String> {
    let url = format!("{}/api/pending_match", hub.trim_end_matches('/'));
    let resp = ureq::get(&url)
        .set("Authorization", &format!("Bearer {}", token))
        .call()
        .map_err(|e| e.to_string())?;
    if resp.status() >= 400 {
        return Err(format!("HTTP {}", resp.status()));
    }
    let v: serde_json::Value = resp.into_json().map_err(|e| e.to_string())?;
    if v.is_null() {
        return Ok(None);
    }
    let obj = v.as_object().ok_or_else(|| "bad json".to_string())?;
    if obj.is_empty() {
        return Ok(None);
    }
    let match_id = obj
        .get("match_id")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "match_id".to_string())?
        .to_string();
    let slot = obj.get("slot").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
    let host = obj
        .get("game_host")
        .and_then(|x| x.as_str())
        .unwrap_or("127.0.0.1")
        .to_string();
    let port = obj
        .get("game_port")
        .and_then(|x| x.as_u64())
        .unwrap_or(7878) as u16;
    Ok(Some((match_id, slot, host, port)))
}

fn clear_pending_http(hub: &str, token: &str) -> Result<(), String> {
    let url = format!("{}/api/pending_match", hub.trim_end_matches('/'));
    ureq::post(&url)
        .set("Authorization", &format!("Bearer {}", token))
        .call()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn fetch_rankings(hub: Option<&str>) -> Vec<String> {
    let Some(hub) = hub else {
        return vec![];
    };
    let url = format!("{}/api/rankings", hub.trim_end_matches('/'));
    let Ok(resp) = ureq::get(&url).call() else {
        return vec!["(rankings unavailable)".to_string()];
    };
    if resp.status() >= 400 {
        return vec!["(rankings unavailable)".to_string()];
    };
    let Ok(v): Result<serde_json::Value, _> = resp.into_json() else {
        return vec![];
    };
    let Some(arr) = v.as_array() else {
        return vec![];
    };
    arr.iter()
        .filter_map(|row| {
            let o = row.as_object()?;
            let rank = o.get("rank")?.as_u64()?;
            let name = o.get("name")?.as_str()?;
            let rating = o.get("rating")?.as_i64()?;
            Some(format!("{rank}. {name} — {rating}"))
        })
        .collect()
}

fn connect_net(
    addr: &str,
    join: ClientMsg,
) -> std::io::Result<(mpsc::Receiver<ServerMsg>, Arc<Mutex<TcpStream>>)> {
    let mut stream = TcpStream::connect(addr)?;
    let join_line = encode_line(&join)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    stream.write_all(join_line.as_bytes())?;
    let read_half = stream.try_clone()?;
    let write = Arc::new(Mutex::new(stream));
    let (tx, rx) = mpsc::channel::<ServerMsg>();
    thread::spawn(move || {
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if let Ok(msg) = tetris_protocol::decode_line::<ServerMsg>(&line) {
                        if tx.send(msg).is_err() {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
    });
    Ok((rx, write))
}

fn send_action(w: &Arc<Mutex<TcpStream>>, action: PlayerAction) {
    let msg = ClientMsg::Input { action };
    if let Ok(line) = encode_line(&msg) {
        let _ = w.lock().expect("tcp write").write_all(line.as_bytes());
    }
}

fn draw_center(text: &str, size: f32) {
    let dims = measure_text(text, None, size as u16, 1.0);
    draw_text(
        text,
        screen_width() * 0.5 - dims.width * 0.5,
        screen_height() * 0.5,
        size,
        WHITE,
    );
}

fn draw_help(x: f32, y: f32, spectate: bool) {
    let lines = if spectate {
        vec![
            "Spectator view (same camera as player 0).".to_string(),
            "No inputs.".to_string(),
        ]
    } else {
        vec![
            "Inputs go to tetris_server (no local gravity).".to_string(),
            "Left/Right  Z/Up  X  Down  Space  C=swap".to_string(),
        ]
    };
    for (i, line) in lines.iter().enumerate() {
        draw_text(line, x, y + i as f32 * 18.0, 16.0, GRAY);
    }
}

fn draw_wire_board(ox: f32, oy: f32, wp: &WirePlayer, _is_you: bool) {
    let bw = CELL * COLS as f32;
    let bh = CELL * VISIBLE_ROWS as f32;
    draw_rectangle_lines(ox - 2.0, oy - 2.0, bw + 4.0, bh + 4.0, 2.0, WHITE);
    for y in 0..VISIBLE_ROWS {
        for x in 0..COLS {
            let idx = y * COLS + x;
            let fill = if idx < wp.cells.len() {
                cell_color_u8(wp.cells[idx])
            } else {
                Color::from_rgba(18, 20, 32, 255)
            };
            let px = ox + x as f32 * CELL;
            let py = oy + y as f32 * CELL;
            draw_mino(px, py, fill);
        }
    }
    if let Some(a) = wp.active {
        if let Some(kind) = u8_to_tetromino(a.kind) {
            let ap = ActivePiece {
                kind,
                rotation: a.rotation,
                x: a.x,
                y: a.y,
            };
            for (mx, my) in ap.mino_positions() {
                if my < 0 || my >= VISIBLE_ROWS as i32 || mx < 0 || mx >= COLS as i32 {
                    continue;
                }
                let px = ox + mx as f32 * CELL;
                let py = oy + my as f32 * CELL;
                let mut c = color_tetromino(kind);
                c.a = 0.92;
                draw_mino(px, py, c);
            }
        }
    }
    draw_text(
        &format!("Lines {}", wp.lines),
        ox,
        oy + bh + 8.0,
        18.0,
        Color::from_rgba(200, 210, 230, 255),
    );
}

fn draw_next_mini(x: f32, y: f32, next_u8: u8) {
    draw_text("NEXT", x, y, 18.0, GRAY);
    let Some(kind) = u8_to_tetromino(next_u8) else {
        return;
    };
    let cell = CELL * 0.42;
    let ap = ActivePiece::spawn(kind);
    let c = color_tetromino(kind);
    for (mx, my) in ap.mino_positions() {
        let px = x + (mx - ap.x) as f32 * cell;
        let py = y + 20.0 + (my - ap.y) as f32 * cell;
        draw_rectangle(px, py, cell - 1.0, cell - 1.0, c);
    }
}

fn cell_color_u8(b: u8) -> Color {
    if b == 0 {
        return Color::from_rgba(18, 20, 32, 255);
    }
    let Some(t) = u8_to_tetromino(b) else {
        return Color::from_rgba(18, 20, 32, 255);
    };
    color_tetromino(t)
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

fn color_tetromino(t: Tetromino) -> Color {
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
