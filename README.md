# Ruvealer 0.4

Lightweight VALORANT live match tracker built with Rust and GPUI.

## Features

- **Direct Riot local API integration**: Connects via the Riot Client lockfile (`%LOCALAPPDATA%\Riot Games\Riot Client\Config\lockfile`) with strictly read-only HTTP requests and `#![forbid(unsafe_code)]`.
- **Zero mid-match remote polling**: Once loaded into a match, live round scores and match-end detection come exclusively from localhost `/chat/v4/presences`, with career stats pinned for the duration of the match.
- **Live & Agent Select views**:
  - **Agent select**: Displays teammates' career stats (last 5 matches in the current queue), official rank emblems + RR, peak rank, party brackets, and agent pick/lock state.
  - **Live match**: Displays both teams' career stats, live round score, and party stacks.
  - **Deathmatch (FFA)**: Displays a single unified `LOBBY` table, kill/leader counter, and each player's Competitive rank & career stats.
- **Match History tab**: On-demand personal match history across all queues with clickable full post-game scoreboards (ACS, K/D/A, K/D, HS%, ADR, ranks, and party indicators).
- **Clickable Tracker.gg links**: Hovering and clicking any visible player name opens their [Tracker.gg](https://tracker.gg/valorant) overview in your default browser.
- **Party detection**: Connects premade teammates and opponents with color-coded Tracker.gg-style brackets using active party data, live presence, and cached match history.
- **Embedded assets**: All 30 agent portraits and 26 official rank emblems are resized and embedded at build time with zero runtime image requests.

## Workspace Architecture

See [docs/architecture.md](docs/architecture.md) for the full architectural overview:

- `crates/ruvealer-core` — Pure domain models, value objects, hexagonal ports, and MVU application state (zero external dependencies).
- `crates/ruvealer-riot` — Riot Client transport, Anti-Corruption Layer DTOs, disk caches, and background services.
- `crates/ruvealer-app` — GPUI desktop binary (`ruvealer`), embedded assets, design tokens, and views.

## Build and Test

```powershell
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Optional preview flags for inspecting the UI without a live match:

```powershell
cargo run -- --select
cargo run -- --preview
```

Live API smoke test while Riot Client / VALORANT is running:

```powershell
cargo test -p ruvealer-riot live_probe -- --ignored --nocapture
```

Agent and rank artwork © Riot Games, sourced through the public [VALORANT-API](https://valorant-api.com). Ruvealer is an independent project and is not endorsed by Riot Games.
