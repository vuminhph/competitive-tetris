# Implementation drift log

When the running implementation diverges from the original architecture or requirements **interpretation**, record it here: **what changed**, **why**, and **impact** on other components.

Entries are append-only (newest first within a sprint section if preferred, or chronological — this file uses **newest first**).

---

## Template

```
### DRIFT-XXX — Short title
**Date:** YYYY-MM-DD  
**Sprint:** N  
**Original intent:** …  
**Actual decision:** …  
**Rationale:** …  
**Impact:** …  
```

---

### DRIFT-012 — Tournament bracket vs lobby pairing

**Date:** 2026-04-08  
**Sprint:** 7  

**Original intent:** Eight-player single elimination with automatic progression and routed matches.

**Actual decision:** **`tetris_hub`** stores tournament state (seven `match_id`s, winners, next-round slots) and advances the JSON bracket when **`/internal/match-result`** references a known tournament `match_id`. **Challenge-based** `player_pending_match` rows are only created for **invite/accept** duels. Running a tournament round still requires both players to connect to the **same** `match_id` as shown in `GET /api/tournaments/:id` (e.g. copy ids into `TETRIS_MATCH_ID` / `TETRIS_SLOT` for a manual demo, or extend the hub to enqueue pending rows per round).

**Rationale:** Delivers inspectable bracket persistence and progression without blocking the rest of the stack; full auto-scheduling is a thin follow-on (enqueue pending_match when a round opens).

**Impact:** Architecture doc should show **hub** as owning tournament state; **game server** remains match-scoped TCP.

---

### DRIFT-011 — Match-making service as HTTP + SQLite (`tetris_hub`)

**Date:** 2026-04-08  
**Sprint:** 4–5  

**Original intent:** Separate match-making / API service and persistence per class diagrams.

**Actual decision:** One **`tetris_hub`** binary (**Axum** + **rusqlite**, bundled SQLite): register, sessions, challenges, **`player_pending_match`**, rankings, ELO updates on **`POST /internal/match-result`** (HMAC-style shared secret header **`X-Hub-Secret`**). **Presence** is coarse (45s heartbeat window on authenticated requests).

**Rationale:** Fast to ship for a course repo; clear HTTP boundaries for later extraction to separate hosts.

**Impact:** Clients poll **`GET /api/pending_match`** (or use **`TETRIS_HUB`** env in **`tetris_client`**) before opening TCP to **`tetris_server`**.

---

### DRIFT-010 — First wire message is `Join` (room-based game server)

**Date:** 2026-04-08  
**Sprint:** 4 / 6  

**Original intent:** Game server accepts players in FIFO order only.

**Actual decision:** Every TCP connection sends **`ClientMsg::Join { match_id, role }`** first; **`tetris_server`** multiplexes **`match_id`** rooms, supports **spectators** (same `Frame` as player 0), and optional **`TETRIS_HUB_RESULT_URL`** + **`TETRIS_HUB_SECRET`** to POST results to the hub. Quick local play without hub: **`TETRIS_MATCH_ID=dev`**, **`TETRIS_SLOT=0|1`**.

**Rationale:** Unlocks hub-assigned UUID matches and multiple concurrent matches on one port; spectators reuse the same snapshot stream.

**Impact:** Older clients that sent only **`Input`** no longer work; **`tetris_client`** was updated.

---

### DRIFT-009 — Per-player swap cooldown + opponent block

**Date:** 2026-04-08  
**Sprint:** 3  

**Original intent:** Requirements describe per-player cooldown and opponent “cannot swap back until the cooldown expires.”

**Actual decision:** Two wall-clock arrays on the match: **`personal_swap_unlock[0..2]`** (you cannot swap until your own timer expires) and **`opp_swap_block[0..2]`** (after the opponent swaps, you are blocked from swapping for 10s). A swap is allowed when `now >= max(personal_swap_unlock[s], opp_swap_block[s])`. On success by player `S`: set `personal_swap_unlock[S] = now + 10s` and `opp_swap_block[1-S] = now + 10s`.

**Rationale:** Aligns with per-player “your” cooldown; the opponent block enforces anti ping-pong without a single global lock that freezes both players after every swap.

**Impact:** `Frame` carries **`your_swap_ms`** and **`opp_swap_ms`** (remaining ms for each rule from this client’s perspective); UI can show both lines.

---

### DRIFT-008 — Sprint 2 transport and simulation split

**Date:** 2026-04-08  
**Sprint:** 2  

**Original intent:** Architecture diagrams show clients talking to a game server over a network; rules stay server-side.

**Actual decision:** **JSON lines over TCP** (`\n`-delimited `serde_json`), default **`127.0.0.1:7878`**, Tokio on the server, **blocking std I/O thread** on the Macroquad client for reads/writes. **Gravity** runs only on the server (650 ms per step, both players). Clients send **discrete actions** (`move_left`, `soft_drop`, …), not local simulation.

**Rationale:** Fast to debug in a course project; no extra infra (TLS, WebSockets) for localhost. Thin client is preserved: **no** `PlayerState` in the client process.

**Impact:** Bandwidth scales with snapshot frequency; later sprints can switch to binary framing or deltas and add swap-specific messages without changing `tetris_core` rules.

---

### DRIFT-007 — Tetromino rotation offset corrections (Z / S / L)

**Date:** 2026-04-08  
**Sprint:** 1  

**Original intent:** SRS-style shape tables in `piece::offsets` for each `(kind, rotation)`.

**Actual decision:** Several hand-entered states (notably **Z**, **S**, and **L** at specific rotations) placed one mino diagonally adjacent to the rest, so the “piece” was not a valid 4-omino until rotation/kicks moved it. Gameplay showed **disconnected red/green blocks** after rotate.

**Rationale:** Tables were replaced with orthogonally connected sets; a unit test now requires **4-connectivity** for every `Tetromino` × rotation.

**Impact:** Wall-kick behavior may differ slightly from full Guideline SRS for edge cases; kicks remain the simplified list in `player.rs` until we adopt full SRS offset tables.

**Follow-up (same area):** The **T** tetromino rotation **R** state was still wrong (cells matched an **L** shape: `(1,0),(2,0),(1,1),(1,2)`). It was replaced with Guideline **T** states `R` and `2` and `L` so rotating from upside-down no longer flashes an L-like silhouette.

---

### DRIFT-006 — Sprint 1 UI demo is local-only (no game server)

**Date:** 2026-04-08  
**Sprint:** 1  

**Original intent:** Architecture emphasizes a **thin client** talking to servers.

**Actual decision:** `tetris_demo` uses **Macroquad** and calls `tetris_core::PlayerState` **in-process** for the Sprint 1 demo.

**Rationale:** Sprint 1 scope is rules + tests; there is no server binary yet. The **Deliverable policy** still requires a runnable UI demo, so we ship a local presentation layer that mirrors future client responsibilities (render + input only).

**Impact:** Sprint 2+ demos should move gameplay I/O to the **game server** and shrink the client to protocol + rendering; this crate may be refactored into `tetris_client` or gain a network backend.

---

### DRIFT-005 — `PieceBag::peek_next` requires `&mut self`

**Date:** 2026-04-08  
**Sprint:** 1  

**Original intent:** Peek is conceptually read-only.

**Actual decision:** `peek_next(&mut self)` refills the bag when the queue is empty (same as `pop`), so the next piece is always defined during an active match.

**Rationale:** Avoids a sentinel “fake” piece and matches `pop`’s refill timing.

**Impact:** Callers that need a read-only snapshot for networking may clone the next piece id after a lock step, or we expose a dedicated snapshot type in Sprint 2.

---

### DRIFT-001 — Game logic crate before game-server binary

**Date:** 2026-04-08  
**Sprint:** 1  

**Original intent:** Architecture describes a **Game Server** process as the authority for rules.

**Actual decision:** Implement rules in a library crate `tetris_core` first; no `game-server` binary yet.

**Rationale:** Sprint plan explicitly sequences **simulation before networking**. A library is the natural unit for unit tests and future embedding in the server without UI.

**Impact:** Game server (Sprint 2+) will depend on `tetris_core` and remain a thin orchestration + I/O layer.

---

### DRIFT-002 — 7-bag randomizer vs “pure” independent random

**Date:** 2026-04-08  
**Sprint:** 1  

**Original intent:** Requirements: “each player receives their own **independent random** piece sequence.”

**Actual decision:** Use a **7-bag** randomizer (each permutation of all seven tetrominoes appears before reshuffle), with a **seeded** RNG per player for determinism in tests.

**Rationale:** Still independent per player and statistically random; avoids long droughts of a piece, which keeps race-mode matches playable. Pure `Uniform` sampling over seven pieces is a one-line swap if course demo prefers literal interpretation.

**Impact:** Match replays / tests must record bag RNG seed per player; swap feature (later) must read “next” from the same queue abstraction.

---

### DRIFT-003 — SRS-style rotations with simplified wall kicks

**Date:** 2026-04-08  
**Sprint:** 1  

**Original intent:** Requirements do not specify rotation system (SRS, Nintendo, etc.).

**Actual decision:** Tetromino definitions follow **SRS shape states**; kicks are **basic** (try rotation, then up to ±2 horizontal shifts, then ±1 vertical) — not the full SRS kick tables.

**Rationale:** Full SRS tables are large and easy to mistype; basic kicks cover most legal spins for coursework and can be upgraded without changing the public `PlayerState` API.

**Impact:** Some T-spins / complex kicks may behave differently from guideline Tetris; document if competitive parity becomes a requirement.

---

### DRIFT-004 — Playfield height and “overflow”

**Date:** 2026-04-08  
**Sprint:** 1  

**Original intent:** “First player whose board **overflows** loses.”

**Actual decision:** **Loss** when (1) a new piece **cannot spawn** without collision, or (2) after a lock, any placed mino lies **above** the visible playfield (negative row index in our coordinate system).

**Rationale:** Matches common Tetris “block out” / lock-out semantics and is easy to test headlessly.

**Impact:** Client rendering later should map the same row origin so spectators see consistent game-over moments.
