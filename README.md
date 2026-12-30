<div align="center">

<img src="docs/images/banner.png" alt="Ruvealer — Lightweight VALORANT Live Match Tracker & Overlay" width="100%" />

<br />

[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-f74c00?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GPUI](https://img.shields.io/badge/UI-GPUI%200.3%20(D3D11)-55e6ca?style=flat-square)](https://www.gpui.rs/)
[![Safety](https://img.shields.io/badge/unsafe__code-forbid-2ea043?style=flat-square)](Cargo.toml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-0078d4?style=flat-square&logo=windows&logoColor=white)](#quick-start)
[![Vanguard Safe](https://img.shields.io/badge/Vanguard-Read--Only%20API%20%E2%80%A2%20No%20Hooks-ffc96b?style=flat-square)](#vanguard-safety)

**A fast, native, GPU-accelerated VALORANT live match tracker, in-game overlay, and match history viewer written in safe Rust.**
<br />
Zero Electron bloat · Zero Overwolf required · Instant local WebSocket push · 100% read-only Riot API

[Features](#features) · [Screenshots](#screenshots) · [In-Game Overlay](#in-game-overlay) · [Vanguard Safety](#vanguard-safety) · [Architecture](#architecture) · [Quick Start](#quick-start) · [FAQ](#faq)

</div>

---

## Screenshots

<div align="center">
  <img src="docs/images/live-match.png" alt="Ruvealer Live Match View" width="96%" />
  <br />
  <sub><b>Live Match</b> — Both teams' ranks, current RR, peak rank, queue-scoped career stats (last 5 matches), color-coded party brackets, and clickable Tracker.gg profiles.</sub>
</div>

<br />

<details>
  <summary><b>📸 View Agent Select Screenshot</b></summary>
  <br />
  <div align="center">
    <img src="docs/images/agent-select.png" alt="Ruvealer Agent Select View" width="96%" />
    <br />
    <sub><b>Agent Select</b> — Auto-fits window height, shows real-time agent picks &amp; lock counter, teammate ranks + RR, premade stacks, and career stats before the match starts.</sub>
  </div>
</details>

---

## Features

### Live Match & Agent Select
- **Instant Local WebSocket Push (`<50ms`)** — Subscribes directly to the Riot Client's local WAMP WebSocket (`wss://127.0.0.1`) so Agent Select, match loading, round score updates, and match end appear instantaneously with virtually zero idle polling.
- **Queue-Scoped Career Stats** — Displays K/D, Win %, ACS, HS %, Games, Current Rank + RR, and Peak Rank aggregated over each player's last 5 matches in the current queue.
- **Deathmatch (FFA) Mode** — Automatically switches to a unified `LOBBY` table with a live kill/leader counter and each player's Competitive rank & career stats.
- **Smart Party Detection** — Groups premade stacks across both teams using active party data, live presence, and cached match history, connected with color-coded brackets and hover tooltips.
- **Zero Mid-Match Remote Polling** — Once a match loads, `CoreCache` and career pinning keep remote API traffic at zero until the next game begins.

### Always-On-Top In-Game Overlay
- **Auto-Shows on Agent Select & Loading Screen** — Pops up a borderless, translucent, centered roster overlay without stealing focus from VALORANT (`WS_EX_TOPMOST` + `SW_SHOWNOACTIVATE`).
- **Global Hotkey (`Alt+R`)** — Toggle the overlay anytime mid-match via standard Win32 `RegisterHotKey` (automatically falls back to `Alt+T` → `Alt+Shift+R` → `F9` if another GPU overlay holds `Alt+R`).
- **Live Display Mode Auto-Detection** — Monitors VALORANT's `GameUserSettings.ini` every 400ms; if VALORANT is in **FullScreen** or **Windowed** mode, Ruvealer automatically closes the overlay, unregisters the global hotkey, and guides you to switch to **Windowed Fullscreen** (re-enabling automatically the moment you switch).

### Personal Match History & Scoreboards
- **Instant Disk-Cached History** — Persists your recent matches locally (`history.json`) so the Match History tab opens immediately and only fetches newly played games.
- **Full Post-Game Scoreboards** — Inspect every match's complete scoreboard (ACS, K/D/A, K/D, HS %, ADR, multi-lane split-party brackets, and 4-way parallel rank + current RR hydration across non-Competitive queues).
- **One-Click Tracker.gg Links** — Click any player name to open their [Tracker.gg](https://tracker.gg/valorant) profile, or click **Open match ↗** to jump straight to the full match report.
- **Built-In Stat Glossary** — Hover any stat column (`ACS`, `K/D`, `HS %`, `ADR`, `WIN %`, `RANK`, `PEAK`) or party bracket for instant explanations.

### Lightweight Native Engineering
- **Embedded Assets** — All 30 agent portraits and 26 official VALORANT rank emblems are Lanczos3-resized in parallel at build time (`build.rs`) and embedded directly into the single binary — zero runtime image downloads.
- **3-Stage Rate-Limit-Aware Pipeline** — Loads 10/10 lobby players fast (4 parallel workers for Ranks & Match IDs, serialized round-robin for `/match-details`) without getting stuck on Riot's HTTP 429 limits.

---

## In-Game Overlay

| Setting / Control | Behavior |
|---|---|
| **`Alt+R`** *(or fallback)* | Toggles the centered always-on-top roster overlay anytime, even while VALORANT is focused. |
| **`Auto: On / Off`** | Automatically opens the overlay on **Agent Select** and the **match loading screen**. Stays open until you press the hotkey or click `✕`. |
| **Display Mode Requirement** | Set VALORANT to **Windowed Fullscreen** (`Settings → Video → General → Display Mode`). Both **FullScreen** and **Windowed** automatically disable the overlay and unregister the global hotkey until you switch back to **Windowed Fullscreen** (auto-detected live). |

---

## Vanguard Safety

Ruvealer is strictly **read-only** and built with `#![forbid(unsafe_code)]` across the entire workspace.

| What Ruvealer Does ✅ | What Ruvealer NEVER Does ❌ |
|---|---|
| Reads Riot's local `lockfile` & local WebSocket/HTTP API (`127.0.0.1`) | Never reads or writes VALORANT process memory |
| Queries standard Riot shard endpoints (`pd`, `glz`, `shared`) read-only | Never injects DLLs or hooks DirectX / rendering pipelines |
| Uses standard Win32 `WS_EX_TOPMOST` window + `RegisterHotKey` | Never installs `SetWindowsHookEx` keyboard/mouse hooks |
| Reads `GameUserSettings.ini` read-only for display mode detection | Never modifies game files, sends automated inputs, or automates gameplay |

---

## Architecture

Ruvealer follows **Hexagonal Architecture (Ports & Adapters)**, **CQRS**, **Domain-Driven Value Objects**, and a **Unidirectional State Machine (MVU)** split across three workspace crates:

<div align="center">
  <img src="docs/images/architecture.png" alt="Ruvealer Hexagonal Workspace Architecture" width="96%" />
</div>

| Crate | Purpose | Key Highlights |
|---|---|---|
| [`crates/ruvealer-core`](crates/ruvealer-core) | Pure domain models, CQRS ports, MVU state | **Zero external dependencies**, 100% deterministic unit tests |
| [`crates/ruvealer-riot`](crates/ruvealer-riot) | Riot Client / Shard API adapter & caches | Local WAMP WebSocket push, 3-stage career pool, atomic disk caches |
| [`crates/ruvealer-app`](crates/ruvealer-app) | GPUI desktop app & overlay (`ruvealer`) | Direct3D 11 UI, embedded portraits/ranks, `Alt+R` global hotkey |

📖 Read the full deep-dive — including concurrency flowcharts, the 3-stage rate-limit pipeline, persistence format, and ADRs — in **[docs/architecture.md](docs/architecture.md)**.

---

## Quick Start

### Prerequisites
- **Windows 10 / 11 (x64)**
- **Rust toolchain** (Edition 2024 / `rustc 1.85+`, GNU or MSVC target)
- **VALORANT / Riot Client** installed (for live tracking; not needed for preview mode)

### Build & Run

```powershell
# Build optimized release binary
cargo build --release

# Run Ruvealer
.\target\release\ruvealer.exe
```

### Offline UI Preview Mode

Inspect the full UI with fictional sample data without launching VALORANT:

```powershell
cargo run -- --preview   # Live match + Match History preview
cargo run -- --select    # Agent Select preview
```

### Testing & Linting

```powershell
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Optional live smoke test while VALORANT is running:
cargo test -p ruvealer-riot live_probe -- --ignored --nocapture
```

### Local Cache Paths
Ruvealer stores small atomic JSON caches under `%LOCALAPPDATA%\Ruvealer\`:
- `catalog.json` — Agent & map metadata from `valorant-api.com`
- `matches.json` — Completed match summaries for instant career stats (up to 500 matches)
- `history.json` — Personal Match History scoreboards (up to 30 matches)

---

## FAQ

<details>
  <summary><b>Why do some players show as "Hidden player"?</b></summary>
  <br />
  Riot's servers strip <code>GameName</code> and <code>TagLine</code> for players using Streamer / Incognito mode across all live API endpoints (<code>/name-service/v2/players</code>, <code>/match-details</code>, and local chat). Ruvealer respects Riot's server-side masking, caches empty responses so they never stall on "Loading …", and only shows the <b>Reveal</b> button when a resolved name is genuinely available.
</details>

<details>
  <summary><b>Why doesn't the Live Match tab show live in-match K/D/A?</b></summary>
  <br />
  Riot does not expose live per-round K/D/A over any local or shard HTTP API (only round scores are available in local presence). Full K/D/A, ACS, HS%, and ADR scoreboards are available immediately after each match in the <b>Match History</b> tab.
</details>

<details>
  <summary><b>Why is the overlay disabled in FullScreen or Windowed mode?</b></summary>
  <br />
  Because Ruvealer refuses to inject DirectX DLLs into VALORANT (to stay 100% Vanguard-safe), the overlay is supported only in <b>Windowed Fullscreen</b> (not <b>FullScreen</b> or <b>Windowed</b>). When either unsupported mode is detected, Ruvealer automatically closes the overlay and unregisters the global hotkey. Switch VALORANT to <b>Windowed Fullscreen</b> (<code>Settings → Video → General → Display Mode</code>) and Ruvealer will auto-detect the change and re-enable both the overlay and hotkey.
</details>

---

## Acknowledgements & Legal

- Built with [GPUI](https://www.gpui.rs/) from the Zed team.
- Agent portraits, rank emblems, and map metadata sourced via [VALORANT-API](https://valorant-api.com).
- *Ruvealer isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.*
