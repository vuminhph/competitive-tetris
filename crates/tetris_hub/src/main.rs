//! HTTP lobby + SQLite persistence: players, challenges, match pairing, rankings, tournaments.

use std::collections::HashMap;
use std::env;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::{header::AUTHORIZATION, HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::{info, warn};
use uuid::Uuid;

const DEFAULT_ADDR: &str = "127.0.0.1:3000";

struct AppState {
    db: Mutex<Connection>,
    hub_secret: String,
    game_host: String,
    game_port: u16,
    /// Last-seen time per player for "online" (epoch millis).
    presence: Mutex<HashMap<i64, i64>>,
}

#[derive(Serialize)]
struct RegisterResponse {
    player_id: i64,
    token: String,
    name: String,
}

#[derive(Deserialize)]
struct RegisterBody {
    name: String,
}

#[derive(Serialize)]
struct PlayerRow {
    id: i64,
    name: String,
    rating: i32,
    wins: i32,
    losses: i32,
    online: bool,
}

#[derive(Deserialize)]
struct ChallengeBody {
    target_id: i64,
}

#[derive(Serialize)]
struct ChallengeCreated {
    challenge_id: i64,
}

#[derive(Serialize)]
struct PendingMatch {
    match_id: String,
    slot: u8,
    game_host: String,
    game_port: u16,
}

#[derive(Deserialize)]
struct RespondBody {
    accept: bool,
}

#[derive(Deserialize)]
struct MatchResultBody {
    match_id: String,
    /// `None` = tie.
    winner_slot: Option<u8>,
}

#[derive(Deserialize)]
struct TournamentCreateBody {
    participant_ids: Vec<i64>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let db_path = env::var("TETRIS_DB").unwrap_or_else(|_| "tetris_hub.db".to_string());
    let hub_secret =
        env::var("TETRIS_HUB_SECRET").unwrap_or_else(|_| "dev-secret-change-me".to_string());
    let game_host = env::var("TETRIS_GAME_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let game_port: u16 = env::var("TETRIS_GAME_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(7878);

    let conn = Connection::open(&db_path)?;
    init_schema(&conn)?;

    let state = Arc::new(AppState {
        db: Mutex::new(conn),
        hub_secret,
        game_host,
        game_port,
        presence: Mutex::new(HashMap::new()),
    });

    let app = Router::new()
        .route("/api/register", post(register))
        .route("/api/players", get(list_players))
        .route("/api/heartbeat", post(heartbeat))
        .route("/api/challenge", post(create_challenge))
        .route("/api/challenges/incoming", get(incoming_challenges))
        .route("/api/challenges/:id/respond", post(respond_challenge))
        .route("/api/pending_match", get(pending_match).post(clear_pending))
        .route("/api/rankings", get(rankings))
        .route("/internal/match-result", post(internal_match_result))
        .route(
            "/api/tournaments",
            get(list_tournaments).post(create_tournament),
        )
        .route("/api/tournaments/:id", get(get_tournament))
        .layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods(Any)
                .allow_headers(Any),
        )
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr = env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_ADDR.to_string());
    info!(%addr, db=%db_path, "tetris_hub listening");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

fn init_schema(c: &Connection) -> Result<(), rusqlite::Error> {
    c.execute_batch(
        r"
        CREATE TABLE IF NOT EXISTS players (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            rating INTEGER NOT NULL DEFAULT 1000,
            wins INTEGER NOT NULL DEFAULT 0,
            losses INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS sessions (
            token TEXT PRIMARY KEY,
            player_id INTEGER NOT NULL REFERENCES players(id)
        );
        CREATE TABLE IF NOT EXISTS challenges (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            from_id INTEGER NOT NULL REFERENCES players(id),
            to_id INTEGER NOT NULL REFERENCES players(id),
            status TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS player_pending_match (
            player_id INTEGER PRIMARY KEY REFERENCES players(id),
            match_id TEXT NOT NULL,
            slot INTEGER NOT NULL,
            game_host TEXT NOT NULL,
            game_port INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS match_history (
            match_id TEXT PRIMARY KEY,
            p0 INTEGER NOT NULL,
            p1 INTEGER NOT NULL,
            winner_slot INTEGER,
            reported INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS tournaments (
            id TEXT PRIMARY KEY,
            state_json TEXT NOT NULL
        );
        ",
    )?;
    Ok(())
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let v = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let rest = v.strip_prefix("Bearer ")?;
    Some(rest.to_string())
}

fn auth_player(state: &AppState, token: &str) -> Result<i64, StatusCode> {
    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let id: i64 = db
        .query_row(
            "SELECT player_id FROM sessions WHERE token = ?1",
            params![token],
            |r| r.get(0),
        )
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    Ok(id)
}

fn touch_presence(state: &AppState, player_id: i64) {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    if let Ok(mut p) = state.presence.lock() {
        p.insert(player_id, ms);
    }
}

fn is_online(state: &AppState, player_id: i64) -> bool {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    state
        .presence
        .lock()
        .ok()
        .and_then(|p| p.get(&player_id).copied())
        .map(|t| ms - t < 45_000)
        .unwrap_or(false)
}

async fn register(
    State(state): State<Arc<AppState>>,
    Json(body): Json<RegisterBody>,
) -> Result<Json<RegisterResponse>, StatusCode> {
    let name = body.name.trim().to_string();
    if name.is_empty() || name.len() > 32 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = Uuid::new_v4().to_string();
    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    db.execute(
        "INSERT INTO players (name) VALUES (?1)",
        params![name.clone()],
    )
    .map_err(|e| {
        if e.to_string().contains("UNIQUE") {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })?;
    let id = db.last_insert_rowid();
    db.execute(
        "INSERT INTO sessions (token, player_id) VALUES (?1, ?2)",
        params![&token, id],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    touch_presence(&state, id);
    Ok(Json(RegisterResponse {
        player_id: id,
        token,
        name,
    }))
}

async fn list_players(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<PlayerRow>>, StatusCode> {
    let token = bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let self_id = auth_player(&state, &token)?;
    touch_presence(&state, self_id);

    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut stmt = db
        .prepare("SELECT id, name, rating, wins, losses FROM players ORDER BY rating DESC")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i32>(2)?,
                r.get::<_, i32>(3)?,
                r.get::<_, i32>(4)?,
            ))
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut out = Vec::new();
    for row in rows {
        let (id, name, rating, wins, losses) =
            row.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        out.push(PlayerRow {
            id,
            name,
            rating,
            wins,
            losses,
            online: is_online(&state, id),
        });
    }
    Ok(Json(out))
}

async fn heartbeat(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let token = bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let id = auth_player(&state, &token)?;
    touch_presence(&state, id);
    Ok(StatusCode::NO_CONTENT)
}

async fn create_challenge(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ChallengeBody>,
) -> Result<Json<ChallengeCreated>, StatusCode> {
    let token = bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let from_id = auth_player(&state, &token)?;
    touch_presence(&state, from_id);
    if body.target_id == from_id {
        return Err(StatusCode::BAD_REQUEST);
    }
    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let tid = db
        .query_row(
            "SELECT id FROM players WHERE id = ?1",
            params![body.target_id],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if tid.is_none() {
        return Err(StatusCode::NOT_FOUND);
    }
    db.execute(
        "INSERT INTO challenges (from_id, to_id, status) VALUES (?1, ?2, 'pending')",
        params![from_id, body.target_id],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let id = db.last_insert_rowid();
    Ok(Json(ChallengeCreated { challenge_id: id }))
}

#[derive(Serialize)]
struct IncomingChallenge {
    id: i64,
    from_id: i64,
    from_name: String,
}

async fn incoming_challenges(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<IncomingChallenge>>, StatusCode> {
    let token = bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let to_id = auth_player(&state, &token)?;
    touch_presence(&state, to_id);
    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut stmt = db
        .prepare(
            "SELECT c.id, c.from_id, p.name FROM challenges c
             JOIN players p ON p.id = c.from_id
             WHERE c.to_id = ?1 AND c.status = 'pending'",
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rows = stmt
        .query_map(params![to_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut v = Vec::new();
    for row in rows {
        let (id, from_id, from_name): (i64, i64, String) =
            row.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        v.push(IncomingChallenge {
            id,
            from_id,
            from_name,
        });
    }
    Ok(Json(v))
}

async fn respond_challenge(
    State(state): State<Arc<AppState>>,
    Path(challenge_id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<RespondBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let token = bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let responder = auth_player(&state, &token)?;
    touch_presence(&state, responder);

    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let row: Option<(i64, i64)> = db
        .query_row(
            "SELECT from_id, to_id FROM challenges WHERE id = ?1 AND status = 'pending'",
            params![challenge_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (from_id, to_id) = row.ok_or(StatusCode::NOT_FOUND)?;
    if responder != to_id {
        return Err(StatusCode::FORBIDDEN);
    }

    if !body.accept {
        db.execute(
            "UPDATE challenges SET status = 'declined' WHERE id = ?1",
            params![challenge_id],
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        return Ok(Json(serde_json::json!({ "ok": true, "accepted": false })));
    }

    let match_id = Uuid::new_v4().to_string();
    db.execute(
        "UPDATE challenges SET status = 'accepted' WHERE id = ?1",
        params![challenge_id],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    db.execute(
        "INSERT INTO match_history (match_id, p0, p1, reported) VALUES (?1, ?2, ?3, 0)",
        params![&match_id, from_id, to_id],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let host = state.game_host.clone();
    let port = state.game_port;
    db.execute(
        "INSERT OR REPLACE INTO player_pending_match (player_id, match_id, slot, game_host, game_port) VALUES (?1, ?2, 0, ?3, ?4)",
        params![from_id, &match_id, &host, port as i64],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    db.execute(
        "INSERT OR REPLACE INTO player_pending_match (player_id, match_id, slot, game_host, game_port) VALUES (?1, ?2, 1, ?3, ?4)",
        params![to_id, &match_id, &host, port as i64],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    info!(%match_id, from_id, to_id, "challenge accepted, pending match assigned");

    Ok(Json(serde_json::json!({
        "ok": true,
        "accepted": true,
        "match_id": match_id,
        "slot": 1,
        "game_host": host,
        "game_port": port,
    })))
}

async fn clear_pending(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let token = bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let pid = auth_player(&state, &token)?;
    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    db.execute(
        "DELETE FROM player_pending_match WHERE player_id = ?1",
        params![pid],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn pending_match(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Option<PendingMatch>>, StatusCode> {
    let token = bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let pid = auth_player(&state, &token)?;
    touch_presence(&state, pid);

    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let row: Option<(String, i64, String, i64)> = db
        .query_row(
            "SELECT match_id, slot, game_host, game_port FROM player_pending_match WHERE player_id = ?1",
            params![pid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let Some((match_id, slot, game_host, game_port)) = row else {
        return Ok(Json(None));
    };

    Ok(Json(Some(PendingMatch {
        match_id,
        slot: slot as u8,
        game_host,
        game_port: game_port as u16,
    })))
}

#[derive(Serialize)]
struct RankingRow {
    rank: usize,
    id: i64,
    name: String,
    rating: i32,
    wins: i32,
    losses: i32,
}

async fn rankings(State(state): State<Arc<AppState>>) -> Result<Json<Vec<RankingRow>>, StatusCode> {
    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut stmt = db
        .prepare("SELECT id, name, rating, wins, losses FROM players ORDER BY rating DESC LIMIT 50")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i32>(2)?,
                r.get::<_, i32>(3)?,
                r.get::<_, i32>(4)?,
            ))
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut out = Vec::new();
    for (i, row) in rows.enumerate() {
        let (id, name, rating, wins, losses) =
            row.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        out.push(RankingRow {
            rank: i + 1,
            id,
            name,
            rating,
            wins,
            losses,
        });
    }
    Ok(Json(out))
}

async fn internal_match_result(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<MatchResultBody>,
) -> Result<StatusCode, StatusCode> {
    let secret = headers
        .get("X-Hub-Secret")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    if secret != state.hub_secret {
        warn!("match-result: bad secret");
        return Err(StatusCode::UNAUTHORIZED);
    }

    let mut db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let row: Option<(i64, i64, i32)> = db
        .query_row(
            "SELECT p0, p1, reported FROM match_history WHERE match_id = ?1",
            params![&body.match_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let Some((p0, p1, reported)) = row else {
        return Err(StatusCode::NOT_FOUND);
    };
    if reported != 0 {
        return Ok(StatusCode::OK);
    }

    let (winner_id, loser_id) = match body.winner_slot {
        None => {
            db.execute(
                "UPDATE match_history SET winner_slot = NULL, reported = 1 WHERE match_id = ?1",
                params![&body.match_id],
            )
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            db.execute(
                "DELETE FROM player_pending_match WHERE match_id = ?1",
                params![&body.match_id],
            )
            .ok();
            apply_tournament_result(&mut db, &body.match_id, None)?;
            return Ok(StatusCode::NO_CONTENT);
        }
        Some(0) => (p0, p1),
        Some(1) => (p1, p0),
        Some(_) => return Err(StatusCode::BAD_REQUEST),
    };

    db.execute(
        "UPDATE match_history SET winner_slot = ?1, reported = 1 WHERE match_id = ?2",
        params![body.winner_slot, &body.match_id],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    update_elo(&mut db, winner_id, loser_id)?;
    db.execute(
        "DELETE FROM player_pending_match WHERE match_id = ?1",
        params![&body.match_id],
    )
    .ok();

    apply_tournament_result(&mut db, &body.match_id, Some(winner_id))?;

    info!(match_id = %body.match_id, winner_id, "recorded match result");
    Ok(StatusCode::NO_CONTENT)
}

fn update_elo(db: &mut Connection, winner: i64, loser: i64) -> Result<(), StatusCode> {
    let rw: i32 = db
        .query_row(
            "SELECT rating FROM players WHERE id = ?1",
            params![winner],
            |r| r.get(0),
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rl: i32 = db
        .query_row(
            "SELECT rating FROM players WHERE id = ?1",
            params![loser],
            |r| r.get(0),
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let (new_w, new_l) = elo_pair(rw, rl);
    db.execute(
        "UPDATE players SET rating = ?1, wins = wins + 1 WHERE id = ?2",
        params![new_w, winner],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    db.execute(
        "UPDATE players SET rating = ?1, losses = losses + 1 WHERE id = ?2",
        params![new_l, loser],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(())
}

fn elo_pair(ra: i32, rb: i32) -> (i32, i32) {
    let ea = 1.0 / (1.0 + 10f64.powf((rb - ra) as f64 / 400.0));
    let eb = 1.0 - ea;
    let k = 32.0;
    let new_a = ra + (k * (1.0 - ea)).round() as i32;
    let new_b = rb + (k * (0.0 - eb)).round() as i32;
    (new_a, new_b)
}

#[derive(Serialize, Deserialize, Clone)]
struct TournamentState {
    participants: Vec<i64>,
    /// Seven matches: 0-3 round 0, 4-5 semi, 6 final.
    matches: Vec<TournamentMatch>,
}

#[derive(Serialize, Deserialize, Clone)]
struct TournamentMatch {
    match_id: String,
    player_a: Option<i64>,
    player_b: Option<i64>,
    winner: Option<i64>,
}

#[derive(Serialize)]
struct TournamentView {
    id: String,
    matches: Vec<TournamentMatch>,
}

async fn create_tournament(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TournamentCreateBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if body.participant_ids.len() != 8 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut ids: Vec<i64> = body.participant_ids.clone();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() != 8 {
        return Err(StatusCode::BAD_REQUEST);
    }

    let tid = Uuid::new_v4().to_string();
    let mut matches: Vec<TournamentMatch> = Vec::new();
    let p = &body.participant_ids;
    for i in 0..4 {
        matches.push(TournamentMatch {
            match_id: Uuid::new_v4().to_string(),
            player_a: Some(p[i * 2]),
            player_b: Some(p[i * 2 + 1]),
            winner: None,
        });
    }
    for _ in 0..2 {
        matches.push(TournamentMatch {
            match_id: Uuid::new_v4().to_string(),
            player_a: None,
            player_b: None,
            winner: None,
        });
    }
    matches.push(TournamentMatch {
        match_id: Uuid::new_v4().to_string(),
        player_a: None,
        player_b: None,
        winner: None,
    });

    let st = TournamentState {
        participants: p.clone(),
        matches,
    };
    let json = serde_json::to_string(&st).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    db.execute(
        "INSERT INTO tournaments (id, state_json) VALUES (?1, ?2)",
        params![&tid, &json],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    info!(%tid, "tournament created");
    Ok(Json(serde_json::json!({ "tournament_id": tid })))
}

async fn get_tournament(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<TournamentView>, StatusCode> {
    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let j: String = db
        .query_row(
            "SELECT state_json FROM tournaments WHERE id = ?1",
            params![&id],
            |r| r.get(0),
        )
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let st: TournamentState =
        serde_json::from_str(&j).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(TournamentView {
        id,
        matches: st.matches,
    }))
}

async fn list_tournaments(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<String>>, StatusCode> {
    let db = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut stmt = db
        .prepare("SELECT id FROM tournaments ORDER BY rowid DESC LIMIT 20")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut v = Vec::new();
    for r in rows {
        v.push(r.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?);
    }
    drop(stmt);
    Ok(Json(v))
}

fn apply_tournament_result(
    db: &mut Connection,
    finished_match_id: &str,
    winner: Option<i64>,
) -> Result<(), StatusCode> {
    let mut stmt = db
        .prepare("SELECT id, state_json FROM tournaments")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rows: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .collect::<Result<_, _>>()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    drop(stmt);

    let mut updates: Vec<(String, String)> = Vec::new();
    for (tid, json) in rows {
        let mut st: TournamentState =
            serde_json::from_str(&json).unwrap_or_else(|_| TournamentState {
                participants: vec![],
                matches: vec![],
            });
        let mut changed = false;
        for (mi, m) in st.matches.iter_mut().enumerate() {
            if m.match_id != finished_match_id {
                continue;
            }
            if m.winner.is_some() {
                break;
            }
            m.winner = winner;
            changed = true;
            if let Some(w) = winner {
                if mi < 4 {
                    let next = 4 + (mi / 2);
                    let side = mi % 2;
                    if let Some(slot) = st.matches.get_mut(next) {
                        if side == 0 {
                            slot.player_a = Some(w);
                        } else {
                            slot.player_b = Some(w);
                        }
                    }
                } else if mi < 6 {
                    let next = 6;
                    let side = mi - 4;
                    if let Some(slot) = st.matches.get_mut(next) {
                        if side == 0 {
                            slot.player_a = Some(w);
                        } else {
                            slot.player_b = Some(w);
                        }
                    }
                }
            }
            break;
        }
        if changed {
            if let Ok(nj) = serde_json::to_string(&st) {
                updates.push((tid, nj));
            }
        }
    }

    for (tid, json) in updates {
        let _ = db.execute(
            "UPDATE tournaments SET state_json = ?1 WHERE id = ?2",
            params![json, tid],
        );
    }
    Ok(())
}
