//! Authoritative 1v1 game server: room-based TCP, JSON lines, optional hub result webhook.

use std::collections::HashMap;
use std::env;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex};
use tokio::time::{self, MissedTickBehavior};

use tetris_core::PlayerState;
use tetris_protocol::{
    decode_line, encode_line, ClientMsg, JoinRole, PlayerAction, ServerMsg, WirePlayer,
};
use tracing::{info, warn};

const DEFAULT_ADDR: &str = "127.0.0.1:7878";
const GRAVITY_MS: u64 = 650;
const SWAP_COOLDOWN: Duration = Duration::from_secs(10);

type ActionRx = mpsc::UnboundedReceiver<(u8, PlayerAction)>;
type SpecWriters = Arc<Mutex<Vec<Arc<Mutex<OwnedWriteHalf>>>>>;

struct Match {
    p0: PlayerState,
    p1: PlayerState,
    tick: u64,
    personal_swap_unlock: [Instant; 2],
    opp_swap_block: [Instant; 2],
}

impl Match {
    fn new(seed0: u64, seed1: u64) -> Self {
        let start = Instant::now();
        Self {
            p0: PlayerState::new(seed0),
            p1: PlayerState::new(seed1),
            tick: 0,
            personal_swap_unlock: [start, start],
            opp_swap_block: [start, start],
        }
    }

    fn swap_ready_at(&self, slot: usize) -> Instant {
        self.personal_swap_unlock[slot].max(self.opp_swap_block[slot])
    }

    fn swap_remaining_ms_for_slot(&self, slot: usize) -> u32 {
        let now = Instant::now();
        let ready = self.swap_ready_at(slot);
        if now >= ready {
            0
        } else {
            (ready - now).as_millis() as u32
        }
    }

    fn try_swap(&mut self, slot: u8) {
        let s = slot as usize;
        let now = Instant::now();
        if now < self.swap_ready_at(s) {
            return;
        }
        let ok = if slot == 0 {
            self.p0.try_swap_with_opponent(&mut self.p1).is_ok()
        } else {
            self.p1.try_swap_with_opponent(&mut self.p0).is_ok()
        };
        if ok {
            let until = now + SWAP_COOLDOWN;
            self.personal_swap_unlock[s] = until;
            self.opp_swap_block[1 - s] = until;
        }
    }

    fn apply(&mut self, slot: u8, action: PlayerAction) {
        if matches!(action, PlayerAction::Swap) {
            self.try_swap(slot);
            return;
        }
        let p = if slot == 0 {
            &mut self.p0
        } else {
            &mut self.p1
        };
        if p.game_over {
            return;
        }
        match action {
            PlayerAction::MoveLeft => {
                p.move_left();
            }
            PlayerAction::MoveRight => {
                p.move_right();
            }
            PlayerAction::SoftDrop => {
                p.soft_drop();
            }
            PlayerAction::RotateCw => {
                p.rotate_cw();
            }
            PlayerAction::RotateCcw => {
                p.rotate_ccw();
            }
            PlayerAction::HardDrop => {
                p.hard_drop();
            }
            PlayerAction::Swap => {}
        }
    }

    fn gravity(&mut self) {
        if !self.p0.game_over {
            self.p0.gravity_tick();
        }
        if !self.p1.game_over {
            self.p1.gravity_tick();
        }
    }

    fn winner(&self) -> Option<Option<u8>> {
        let a = self.p0.game_over;
        let b = self.p1.game_over;
        match (a, b) {
            (true, true) => Some(None),
            (true, false) => Some(Some(1)),
            (false, true) => Some(Some(0)),
            (false, false) => None,
        }
    }
}

struct HubNotify {
    url: String,
    secret: String,
    client: reqwest::Client,
}

struct WaitingRoom {
    /// Shared by both player read loops once the first player arrives.
    action_tx: mpsc::UnboundedSender<(u8, PlayerAction)>,
    /// Taken when the second player connects and the match starts.
    action_rx: Option<mpsc::UnboundedReceiver<(u8, PlayerAction)>>,
    p0_w: Option<Arc<Mutex<OwnedWriteHalf>>>,
    p1_w: Option<Arc<Mutex<OwnedWriteHalf>>>,
    /// Full TCP connections; split when the match begins.
    pending_spec: Vec<TcpStream>,
}

struct ServerState {
    rooms: Mutex<HashMap<String, WaitingRoom>>,
    running_specs: Mutex<HashMap<String, SpecWriters>>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let addr = env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_ADDR.to_string());
    let listener = TcpListener::bind(&addr).await?;
    info!(%addr, "tetris_server listening (join with ClientMsg::Join)");

    let hub = hub_config_from_env();
    let state = Arc::new(ServerState {
        rooms: Mutex::new(HashMap::new()),
        running_specs: Mutex::new(HashMap::new()),
    });

    loop {
        let (stream, peer) = listener.accept().await?;
        info!(%peer, "incoming tcp");
        let state = Arc::clone(&state);
        let hub = hub.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_incoming(stream, state, hub).await {
                warn!(%peer, "connection handler error: {e:?}");
            }
        });
    }
}

fn hub_config_from_env() -> Option<Arc<HubNotify>> {
    let url = env::var("TETRIS_HUB_RESULT_URL").ok()?;
    let secret = env::var("TETRIS_HUB_SECRET").unwrap_or_default();
    if url.is_empty() {
        return None;
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?;
    Some(Arc::new(HubNotify {
        url,
        secret,
        client,
    }))
}

async fn handle_incoming(
    stream: TcpStream,
    state: Arc<ServerState>,
    hub: Option<Arc<HubNotify>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut buf = BufReader::new(stream);
    let mut line = String::new();
    buf.read_line(&mut line).await?;
    let stream = buf.into_inner();
    let msg = decode_line::<ClientMsg>(&line)?;

    let ClientMsg::Join { match_id, role } = msg else {
        warn!("first message was not Join; closing");
        return Ok(());
    };

    match role {
        JoinRole::Spectator => join_spectator(stream, match_id, state).await,
        JoinRole::Player { slot } => join_player(stream, match_id, slot, state, hub).await,
    }
}

async fn join_spectator(
    stream: TcpStream,
    match_id: String,
    state: Arc<ServerState>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    {
        let running = state.running_specs.lock().await;
        if let Some(specs) = running.get(&match_id) {
            let (r, w) = stream.into_split();
            let w = Arc::new(Mutex::new(w));
            specs.lock().await.push(Arc::clone(&w));
            info!(%match_id, "spectator attached to running match");
            tokio::spawn(drain_reader(r));
            return Ok(());
        }
    }

    let mut rooms = state.rooms.lock().await;
    let room = rooms
        .entry(match_id.clone())
        .or_insert_with(create_empty_room);
    room.pending_spec.push(stream);
    Ok(())
}

fn create_empty_room() -> WaitingRoom {
    let (tx, rx) = mpsc::unbounded_channel();
    WaitingRoom {
        action_tx: tx,
        action_rx: Some(rx),
        p0_w: None,
        p1_w: None,
        pending_spec: Vec::new(),
    }
}

async fn join_player(
    stream: TcpStream,
    match_id: String,
    slot: u8,
    state: Arc<ServerState>,
    hub: Option<Arc<HubNotify>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if slot > 1 {
        return Ok(());
    }

    let (r, w) = stream.into_split();
    let w = Arc::new(Mutex::new(w));

    let mut rooms = state.rooms.lock().await;
    let room = rooms
        .entry(match_id.clone())
        .or_insert_with(create_empty_room);

    let occupied = if slot == 0 {
        room.p0_w.is_some()
    } else {
        room.p1_w.is_some()
    };
    if occupied {
        warn!(%match_id, slot, "slot already taken");
        return Ok(());
    }

    if slot == 0 {
        room.p0_w = Some(Arc::clone(&w));
    } else {
        room.p1_w = Some(Arc::clone(&w));
    }

    let tx = room.action_tx.clone();
    tokio::spawn(read_inputs(r, slot, tx));

    send_str(
        &mut *w.lock().await,
        &encode_line(&ServerMsg::Welcome { slot })?,
    )
    .await?;

    let start_match = room.p0_w.is_some() && room.p1_w.is_some();
    if !start_match {
        let n = room.p0_w.is_some() as u8 + room.p1_w.is_some() as u8;
        send_str(
            &mut *w.lock().await,
            &encode_line(&ServerMsg::Waiting { players: n })?,
        )
        .await?;
        drop(rooms);
        return Ok(());
    }

    // Both players present: start match
    let mut room = rooms.remove(&match_id).expect("room must exist");
    drop(rooms);

    let action_rx = room.action_rx.take().expect("rx");
    let s0_w = room.p0_w.take().expect("p0");
    let s1_w = room.p1_w.take().expect("p1");
    let pending_spec = room.pending_spec;

    let spec_writers: SpecWriters = Arc::new(Mutex::new(Vec::new()));
    for s in pending_spec {
        let (sr, sw) = s.into_split();
        spec_writers.lock().await.push(Arc::new(Mutex::new(sw)));
        tokio::spawn(drain_reader(sr));
    }

    {
        let mut running = state.running_specs.lock().await;
        running.insert(match_id.clone(), Arc::clone(&spec_writers));
    }

    let seed0 = rand_seed();
    let seed1 = rand_seed();
    info!(%match_id, "match start");

    let res = run_match(RunMatchArgs {
        rx: action_rx,
        s0_w,
        s1_w,
        spec_writers: spec_writers.clone(),
        seed0,
        seed1,
        match_id: match_id.clone(),
        hub,
    })
    .await;

    state.running_specs.lock().await.remove(&match_id);
    res
}

async fn drain_reader(read: OwnedReadHalf) {
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(_)) = lines.next_line().await {}
}

async fn read_inputs(read: OwnedReadHalf, slot: u8, tx: mpsc::UnboundedSender<(u8, PlayerAction)>) {
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(msg) = decode_line::<ClientMsg>(&line) else {
            continue;
        };
        let ClientMsg::Input { action } = msg else {
            continue;
        };
        let _ = tx.send((slot, action));
    }
}

async fn send_str(w: &mut OwnedWriteHalf, line: &str) -> std::io::Result<()> {
    w.write_all(line.as_bytes()).await
}

fn rand_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(42)
}

struct RunMatchArgs {
    rx: ActionRx,
    s0_w: Arc<Mutex<OwnedWriteHalf>>,
    s1_w: Arc<Mutex<OwnedWriteHalf>>,
    spec_writers: SpecWriters,
    seed0: u64,
    seed1: u64,
    match_id: String,
    hub: Option<Arc<HubNotify>>,
}

async fn run_match(
    RunMatchArgs {
        mut rx,
        s0_w,
        s1_w,
        spec_writers,
        seed0,
        seed1,
        match_id,
        hub,
    }: RunMatchArgs,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut m = Match::new(seed0, seed1);
    let mut interval = time::interval(Duration::from_millis(GRAVITY_MS));
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval.tick().await;

    broadcast_frame(&mut m, &s0_w, &s1_w, &spec_writers).await?;

    loop {
        tokio::select! {
            biased;
            Some((slot, action)) = rx.recv() => {
                m.apply(slot, action);
                if let Some(w) = m.winner() {
                    broadcast_end(w, &s0_w, &s1_w, &spec_writers).await?;
                    notify_hub(&hub, &match_id, w).await;
                    break;
                }
                broadcast_frame(&mut m, &s0_w, &s1_w, &spec_writers).await?;
            }
            _ = interval.tick() => {
                m.gravity();
                if let Some(w) = m.winner() {
                    broadcast_end(w, &s0_w, &s1_w, &spec_writers).await?;
                    notify_hub(&hub, &match_id, w).await;
                    break;
                }
                broadcast_frame(&mut m, &s0_w, &s1_w, &spec_writers).await?;
            }
        }
    }

    Ok(())
}

async fn notify_hub(hub: &Option<Arc<HubNotify>>, match_id: &str, winner: Option<u8>) {
    let Some(h) = hub else { return };
    let body = serde_json::json!({
        "match_id": match_id,
        "winner_slot": winner,
    });
    match h
        .client
        .post(&h.url)
        .header("X-Hub-Secret", &h.secret)
        .json(&body)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => info!(%match_id, "hub acknowledged match result"),
        Ok(resp) => warn!(%match_id, status = %resp.status(), "hub rejected match result"),
        Err(e) => warn!(%match_id, "hub notify failed: {e}"),
    }
}

async fn broadcast_frame(
    m: &mut Match,
    s0: &Arc<Mutex<OwnedWriteHalf>>,
    s1: &Arc<Mutex<OwnedWriteHalf>>,
    specs: &SpecWriters,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    m.tick += 1;
    let w0 = WirePlayer::from_player(&mut m.p0);
    let w1 = WirePlayer::from_player(&mut m.p1);
    let y0 = m.swap_remaining_ms_for_slot(0);
    let y1 = m.swap_remaining_ms_for_slot(1);

    let msg0 = ServerMsg::Frame {
        tick: m.tick,
        your_swap_ms: y0,
        opp_swap_ms: y1,
        you: w0.clone(),
        opponent: w1.clone(),
    };
    let msg1 = ServerMsg::Frame {
        tick: m.tick,
        your_swap_ms: y1,
        opp_swap_ms: y0,
        you: w1,
        opponent: w0,
    };

    let line0 = encode_line(&msg0)?;
    let line1 = encode_line(&msg1)?;
    s0.lock().await.write_all(line0.as_bytes()).await?;
    s1.lock().await.write_all(line1.as_bytes()).await?;

    let spec_line = encode_line(&msg0)?;
    let list = specs.lock().await;
    for sw in list.iter() {
        let _ = sw.lock().await.write_all(spec_line.as_bytes()).await;
    }
    Ok(())
}

async fn broadcast_end(
    winner: Option<u8>,
    s0: &Arc<Mutex<OwnedWriteHalf>>,
    s1: &Arc<Mutex<OwnedWriteHalf>>,
    specs: &SpecWriters,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let msg = ServerMsg::MatchEnd { winner };
    let line = encode_line(&msg)?;
    s0.lock().await.write_all(line.as_bytes()).await?;
    s1.lock().await.write_all(line.as_bytes()).await?;
    let list = specs.lock().await;
    for sw in list.iter() {
        let _ = sw.lock().await.write_all(line.as_bytes()).await;
    }
    Ok(())
}
