# Competitive Tetris — project development plan

**Course:** CSS 553 — Software Architecture  
**Stack:** Rust (workspace: core logic crate first; servers + client in later sprints)  
**Architecture baseline:** Client–server from class materials — thin client; match-making/API service; authoritative game server; persistence for players, matches, rankings.

**Related documents (review at sprint start):**

| Document | Purpose |
|----------|---------|
| `tetris_requirements.md` | Product / functional requirements |
| `Class_notes/WK01_W/HW1 - Tetris Architecture Document.md` | Assignment constraints & deliverables |
| `CSS 553 - HW1 - Tetris Architecture.pdf` | Component diagram & responsibilities |
| `docs/IMPLEMENTATION_DRIFT.md` | Recorded deviations from the baseline architecture with rationale |

---

## Sprint start checklist (every sprint)

1. Re-read **functional requirements** and confirm this sprint’s scope still serves them.
2. Re-read **architecture PDF** — component boundaries and who owns authority (game server vs match-making).
3. Skim **IMPLEMENTATION_DRIFT.md** — prior decisions constrain new work.
4. Confirm the **sprint UI demo** runs and reflects this sprint’s scope (update demo if the sprint goal shifted).
5. Update this file’s **current sprint** section with goals vs outcomes when the sprint ends.

---

## Deliverable policy (every sprint)

Each sprint’s **deliverables must include a runnable demo with a graphical UI** that exercises the sprint’s scope:

- **Purpose:** Make progress visible to instructors/teammates and catch integration issues early.
- **Minimum bar:** Launch with one command from this workspace (documented below); interactive or clearly scripted; error states (e.g. game over) visible where relevant.
- **Architecture:** Until networking lands, demos may call core logic **locally** (same process). After the game server exists, demos should prefer **client → server** for gameplay, with exceptions noted in `docs/IMPLEMENTATION_DRIFT.md`.

**Run the Sprint 1 UI demo (offline core):**

```bash
cd "Assignments/HW1 - Competitive Tetris"
cargo run -p tetris_demo
```

Optional: `TETRIS_SEED=123 cargo run -p tetris_demo` for a fixed bag sequence.

**Run the Sprint 2 UI demo (two processes + server):**

```bash
cd "Assignments/HW1 - Competitive Tetris"
# Terminal A — authoritative server (waits for two TCP clients)
cargo run -p tetris_server
# Terminal B and C — one client each (split screen: YOU | OPPONENT)
TETRIS_MATCH_ID=dev TETRIS_SLOT=0 cargo run -p tetris_client
TETRIS_MATCH_ID=dev TETRIS_SLOT=1 cargo run -p tetris_client
```

Default bind is `127.0.0.1:7878`. Override with `TETRIS_SERVER=host:port` for the clients or `cargo run -p tetris_server 0.0.0.0:7878` for the server.

**Run full stack (hub + game server + clients):**

```bash
cd "Assignments/HW1 - Competitive Tetris"
# Terminal A — SQLite lobby + rankings API (default :3000)
TETRIS_HUB_SECRET=devsecret TETRIS_GAME_HOST=127.0.0.1 TETRIS_GAME_PORT=7878 cargo run -p tetris_hub
# Terminal B — game server posts results to hub (same secret)
TETRIS_HUB_RESULT_URL=http://127.0.0.1:3000/internal/match-result TETRIS_HUB_SECRET=devsecret cargo run -p tetris_server
# Terminal C & D — clients poll hub until a challenge is accepted, then join TCP
TETRIS_HUB=http://127.0.0.1:3000 TETRIS_NAME=Alice cargo run -p tetris_client
TETRIS_HUB=http://127.0.0.1:3000 TETRIS_NAME=Bob cargo run -p tetris_client
```

Use `curl` or any HTTP client to register a second player, then `POST /api/challenge` with Bearer token; the challenged player calls `POST /api/challenges/:id/respond` with `{"accept":true}`. Both clients then receive the same `match_id` via pending-match polling and connect automatically.

**Spectate:** `TETRIS_SPECTATE=1 TETRIS_MATCH_ID=<uuid> cargo run -p tetris_client` while a match is running (same `TETRIS_SERVER` as players).

---

## Milestones

| Milestone | Outcome |
|-----------|---------|
| M1 — Playable duel | Authoritative 1v1 match, split-board sync, loss condition |
| M2 — Online lobby | Identity, online list, challenge accept/decline, start match |
| M3 — Rankings + spectate | Persisted rankings; spectators receive match state |
| M4 — Tournaments | 8-player single elimination, auto progression |

---

## Sprint overview

### Sprint 0 — Foundations (spike)

Repo layout, CI, shared protocol sketch, dev runbook. Transport + DB choice documented. **UI demo:** minimal “hello” window or placeholder screen wired to CI (optional if timeboxed).

### Sprint 1 — Core Tetris simulation (this sprint)

**Goal:** Deterministic, testable **authoritative** game rules in a library — no networking.

**Deliverables:**

- 10-wide playfield, standard loss: **cannot spawn** or **lock with mino above playfield**
- Per-player **independent** piece sequence (no hold / save)
- Move, rotate (with basic wall kicks), soft/hard drop, lock, line clear
- Unit + integration tests; documented rule choices
- **Runnable UI demo:** `tetris_demo` (Macroquad) — local `PlayerState`, next-piece panel, controls, game over + restart

### Sprint 2 — Realtime 1v1 state sync

Protocol + game server holding two `PlayerBoard` states; client split view (stub client OK). **UI demo:** split-screen client showing both boards + next pieces, driven by live server (localhost OK).

### Sprint 3 — Swap + cooldowns

Swap active ↔ opponent **next**; 10s cooldown + anti ping-pong rule from requirements. **UI demo:** swap key, cooldown indicators on both sides.

### Sprint 4 — Match-making + persistence

Lobby, challenges, DB schema minimum, route players to game server. **UI demo:** lobby list, challenge flow, transition into match.

### Sprint 5 — Rankings

Post-match updates; leaderboard API. **UI demo:** rankings screen + post-match rank change.

### Sprint 6 — Spectating

Read-only subscribers to match stream. **UI demo:** spectate mode (no inputs) watching a live match.

### Sprint 7 — Tournaments

8-player bracket orchestration + storage. **UI demo:** bracket view + progression through rounds.

### Sprint 8 — Hardening

Reconnect policy, logging, demo checklist. **UI demo:** polished “vertical slice” script for final presentation.

---

## Sprint 1 — kickoff review (2026-04-08)

**Requirements alignment:** Sprint 1 implements the **race-format Tetris core** only: independent sequences, no hold, overflow/loss. Swap, lobby, rankings, spectate, and tournaments are **out of scope** until later sprints.

**Architecture alignment:** Logic lives in a **shared Rust library** (`tetris_core`) suitable for embedding in the future **game server** — consistent with “game server owns rules.” No client or match-making code in this sprint.

**Risks:** Rotation / kick rules and exact “overflow” definition must be stable; otherwise later network sync tests churn. Decisions are recorded in `IMPLEMENTATION_DRIFT.md`.

---

## Sprint 1 — completion (2026-04-08)

**Delivered:** `crates/tetris_core` — `Board`, `ActivePiece` / `Tetromino`, `PieceBag` (7-bag + seed), `PlayerState` (movement, rotation with simplified kicks, soft/hard drop, lock, line clear, game over). Unit tests cover bag, board, piece cycles, line clear, and long-run game over.

**UI demo:** `crates/tetris_demo` — Macroquad window; renders locked grid + active piece; **Next** preview via `peek_next_piece`; gravity + controls; **GAME OVER** overlay; **R** restart (`TETRIS_SEED` optional).

**Verification:** `cargo test -p tetris_core`, `cargo clippy -p tetris_core -p tetris_demo --all-targets -- -D warnings`, and `cargo run -p tetris_demo` from workspace root.

---

## Sprint 2 — kickoff review (2026-04-08)

**Requirements alignment:** Implements **M1** slice: two independent bags, both boards visible to each client, **race loss** when a player tops out (server reports `MatchEnd`).

**Architecture alignment:** **`tetris_server`** is the **game server** (authoritative rules + gravity). **`tetris_client`** is thin UI + input only. **`tetris_protocol`** is the shared wire format. Match-making and persistence are **out of scope** (Sprint 4+).

---

## Sprint 2 — completion (2026-04-08)

**Delivered:**

- `crates/tetris_protocol` — newline-delimited **JSON** messages; `WirePlayer` snapshots from `PlayerState`; `ClientMsg` / `ServerMsg`; unit tests for serde.
- `crates/tetris_server` — **Tokio** TCP: accepts **two** players in order; **650 ms** gravity on **both** boards; applies **`PlayerAction`** per slot; broadcasts **per-player** `Frame { you, opponent }`; **`MatchEnd`** when either player `game_over`.
- `crates/tetris_client` — **Macroquad** split view (YOU | OPPONENT), next-piece hints, inputs sent to server only (no local gravity).

**Verification:** `cargo test`, `cargo clippy --all-targets -- -D warnings`; manual run: server + two clients as in **Deliverable policy** above.

---

## Sprint 3 — kickoff review (2026-04-08)

**Requirements alignment:** Piece swap between active and opponent **next**; **10s** cooldown; opponent cannot immediately swap back.

**Architecture alignment:** Swap resolution stays in **`tetris_core`** (`try_swap_with_opponent`); **`tetris_server`** enforces per-player personal cooldown and opponent block with wall-clock `Instant`s; **`tetris_client`** sends `PlayerAction::Swap` and renders `your_swap_ms` / `opp_swap_ms` from `Frame`.

---

## Sprint 3 — completion (2026-04-08)

**Delivered:**

- `tetris_core` — `PieceBag::replace_next_with`; `PlayerState::try_swap_with_opponent` (spawn rotation + existing kick table); `SwapError`; unit test `swap_trades_active_with_opponent_next`.
- `tetris_protocol` — `PlayerAction::Swap`; `Frame.your_swap_ms` / `Frame.opp_swap_ms`.
- `tetris_server` — per-player **`personal_swap_unlock`** and **`opp_swap_block`** (10s); anti ping-pong via opponent block.
- `tetris_client` — **C** sends swap; HUD shows separate **Your swap** / **Opp swap** timers.

**Verification:** `cargo test`, `cargo clippy --all-targets -- -D warnings`; manual: server + two clients, press **C** to swap when green, observe cooldowns.

---

## Sprint 4 — completion (2026-04-08)

**Delivered:** `crates/tetris_hub` — HTTP API: register, Bearer sessions, online list + rankings read, challenge + accept/decline, **`player_pending_match`** routing to `TETRIS_GAME_HOST`/`TETRIS_GAME_PORT`; SQLite schema (`players`, `sessions`, `challenges`, `match_history`, `tournaments`).

**UI demo:** `tetris_client` with **`TETRIS_HUB`** shows lobby + live rankings; background thread polls **`/api/pending_match`** until a challenge is accepted. Issuing a challenge (picking `target_id`) is done with **`curl`/HTTP** in this slice so the flow stays easy to script; the in-window client focuses on **connecting into the duel** once the hub assigns match details.

---

## Sprint 5 — completion (2026-04-08)

**Delivered:** ELO-style rating updates on **`POST /internal/match-result`** (called by **`tetris_server`** when `TETRIS_HUB_RESULT_URL` and **`TETRIS_HUB_SECRET`** are set); public **`GET /api/rankings`**.

---

## Sprint 6 — completion (2026-04-08)

**Delivered:** `JoinRole::Spectator`; game server broadcasts **`Frame`** / **`MatchEnd`** to spectators (player-0 camera); client **`TETRIS_SPECTATE=1`**.

---

## Sprint 7 — completion (2026-04-08)

**Delivered:** `POST /api/tournaments` (eight distinct player ids), **`GET /api/tournaments/:id`**, **`GET /api/tournaments`**; bracket JSON advances when duel results are reported for a `match_id` that appears in the stored tournament. See **DRIFT-012** for pairing limitations.

---

## Sprint 8 — completion (2026-04-08)

**Delivered:** `tracing` / `tracing-subscriber` on **`tetris_server`** and **`tetris_hub`** (env `RUST_LOG`); hub match-result idempotency (`reported` flag); documented env matrix in this file and drift log.

---

## Current sprint

**Status:** Sprints 1–8 implemented in-repo for the **vertical slice** demo; extend tournament→auto-pending and production TLS as follow-ons.
