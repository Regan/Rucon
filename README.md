# Ruvealer 0.4

Lightweight VALORANT live match tracker built with Rust and GPUI.

## What it does

- Connects directly to the running Riot Client local API (`%LOCALAPPDATA%\Riot Games\Riot Client\Config\lockfile`) instead of scraping game logs.
- Detects menus, agent select (`pregame`), and live matches (`core-game`), including map, queue, and live round score from presence data.
- Displays career statistics (current rank with official VALORANT rank emblems and RR, peak rank, K/D, Win %, ACS, HS %, and games from up to 5 recent matches) for the current game mode.
  - During **Agent select**, shows teammates' career stats for the current queue along with agent pick/lock state.
  - During a **Live match**, shows both teams' career stats and the live round score. (Riot's API does not expose live per-player in-match K/D/A, so no empty scoreboard tab is shown.)
- **Match History tab**: Loads your recent matches across all queues on demand and opens the full post-game scoreboard (ACS, K/D/A, K/D, HS%, ADR, ranks, party indicators, and clickable Tracker.gg links) when you click any match.
- Groups players queued together in parties (from your active party, live presence, and recent match history) with color-coded Tracker.gg-style brackets.
- Player names are clickable and open each player's [Tracker.gg](https://tracker.gg/valorant) profile in your default browser.
- When any player in the lobby has a hidden (incognito) name, a **Reveal** button appears to unmask their Riot ID and make it clickable.
- Agent portraits and rank emblems are embedded in the executable; agent/map UUID metadata is fetched from [valorant-api.com](https://valorant-api.com) and cached locally.

## Build and test

```powershell
cargo build --release
cargo test --workspace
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
