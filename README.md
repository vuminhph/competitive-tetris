# Competitive Tetris

[![CI](https://github.com/YOUR_GITHUB_USERNAME/competitive-tetris/actions/workflows/ci.yml/badge.svg)](https://github.com/YOUR_GITHUB_USERNAME/competitive-tetris/actions)

Course-scale **client–server** Tetris duel: authoritative game simulation, thin Macroquad clients, optional **HTTP hub** (lobby, challenges, SQLite rankings, tournaments). Built for **CSS 553 — Software Architecture** (University of Washington).

After you push to GitHub, replace `YOUR_GITHUB_USERNAME` in this badge URL (or remove the badge line).

## Features

- **1v1 race**: independent 7-bag piece streams, first overflow loses; split-screen view.
- **Swap**: trade your active piece for the opponent’s **next** preview, with per-player cooldown and anti–ping-pong blocking.
- **Networking**: newline-delimited JSON over TCP; first message is always `Join { match_id, role }`.
- **Hub** (`tetris_hub`): register, challenges, `pending_match` routing, ELO-style ratings, tournament bracket state (see `docs/` for drift and limits).
- **Spectate** read-only clients; **offline demo** (`tetris_demo`) for core rules.

## Repository layout

| Path | Role |
|------|------|
| `crates/tetris_core` | Deterministic game rules (board, bags, swap, tests). |
| `crates/tetris_protocol` | Shared `ClientMsg` / `ServerMsg` serde types. |
| `crates/tetris_server` | Tokio TCP game server (gravity, authority). |
| `crates/tetris_client` | Macroquad UI + hub polling + TCP input. |
| `crates/tetris_hub` | Axum + SQLite lobby / rankings / webhooks. |
| `crates/tetris_demo` | Local Macroquad demo (no network). |
| `docs/` | Sprint plan, implementation drift log. |
| `tetris_requirements.md` | Product requirements snapshot. |

## Prerequisites

- **Rust** stable (2021 edition), `cargo`.
- Linux: for Macroquad binaries, dev packages such as `libx11-dev`, `libxi-dev`, `libgl1-mesa-dev`, `libasound2-dev` (see CI workflow).

## Quick start (no hub)

Terminal 1 — game server:

```bash
cargo run -p tetris_server
```

Terminal 2 & 3 — clients (same `match_id`, slots `0` and `1`):

```bash
TETRIS_MATCH_ID=dev TETRIS_SLOT=0 cargo run -p tetris_client
TETRIS_MATCH_ID=dev TETRIS_SLOT=1 cargo run -p tetris_client
```

Optional: `TETRIS_SERVER=127.0.0.1:7878` (default).

Offline rules demo:

```bash
cargo run -p tetris_demo
```

## Full stack (hub + server + clients)

See **`docs/PROJECT_DEVELOPMENT.md`** for environment variables (`TETRIS_HUB`, `TETRIS_HUB_SECRET`, `TETRIS_HUB_RESULT_URL`, `TETRIS_GAME_HOST`, etc.) and a scripted multi-terminal flow.

## Verification

```bash
cargo test
cargo clippy --workspace --all-targets -- -D warnings
```

## Documentation

- [Project development & runbook](docs/PROJECT_DEVELOPMENT.md)
- [Implementation drift](docs/IMPLEMENTATION_DRIFT.md) — intentional deviations from the original architecture sketch.

## Publishing to GitHub

This folder is a **standalone Git repository** (not the same as a dotfiles repo in your home directory). Initial commit is on branch **`main`**.

**Option A — GitHub CLI** (`gh`):

```bash
cd "/path/to/HW1 - Competitive Tetris"
gh auth login
gh repo create competitive-tetris --public --source=. --remote=origin --push
```

Pick another repo name if `competitive-tetris` is taken. Then fix the CI badge at the top of this README.

**Option B — create empty repo on github.com**, then:

```bash
git remote add origin https://github.com/YOUR_USER/YOUR_REPO.git
git push -u origin main
```

## License

Licensed under **MIT OR Apache-2.0** (same terms as the Rust project). See `LICENSE-MIT` and `LICENSE-APACHE`.
