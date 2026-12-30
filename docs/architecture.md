# Ruvealer Architecture

Ruvealer is a lightweight, GPU-accelerated Windows VALORANT companion app built in safe Rust (`#![forbid(unsafe_code)]`) and [GPUI](https://www.gpui.rs/). It is structured as a **three-crate Rust workspace** following **Hexagonal Architecture (Ports & Adapters)**, **CQRS event/command separation**, **Domain-Driven Value Objects**, an **Anti-Corruption Layer (ACL)** for external Riot API payloads, and a **Unidirectional State Machine (MVU)** for the desktop UI.

---

## Table of Contents

1. [Workspace Dependency & Hexagonal Architecture](#workspace-dependency--hexagonal-architecture)
2. [Real-Time Concurrency & Event-Driven Data Flow](#real-time-concurrency--event-driven-data-flow)
3. [3-Stage Rate-Limit-Aware Career Pipeline](#3-stage-rate-limit-aware-career-pipeline)
4. [Overlay & Vanguard Safety Architecture](#overlay--vanguard-safety-architecture)
5. [Persistence & Caching Strategy](#persistence--caching-strategy)
6. [Crate & Module Breakdown](#crate--module-breakdown)
7. [Key Architectural Decision Records (ADRs)](#key-architectural-decision-records-adrs)

---

## Workspace Dependency & Hexagonal Architecture

![Ruvealer Hexagonal Workspace Architecture](images/architecture.png)

Dependencies point strictly inward toward `ruvealer-core`:

```mermaid
flowchart LR
    app["crates/ruvealer-app\n(GPUI Desktop Presentation & Assets)"]
    riot["crates/ruvealer-riot\n(Riot API Adapter, WS Push & Disk Caches)"]
    core["crates/ruvealer-core\n(Pure Domain, CQRS Ports & MVU State)"]

    app --> core
    app -. "main.rs wires RiotSource::start()" .-> riot
    riot --> core
```

- **`crates/ruvealer-core`** has **zero external dependencies** (no IO, no HTTP, no JSON, no UI). Every domain invariant, party clustering solver, career aggregator, and overlay transition is unit-tested deterministically.
- **`crates/ruvealer-riot`** depends only on `ruvealer-core` and implements the CQRS inbound/outbound ports (`MatchEvents` and `MatchCommands`). All Riot wire JSON schemas are strictly isolated inside `dto/` and translated into core domain value objects at the boundary.
- **`crates/ruvealer-app`** is the composition root (`main.rs`), build-time embedded asset pipeline (`build.rs` + `assets/`), shared GPUI store (`ui/store.rs`), design token system (`ui/theme.rs`), modular UI primitives (`ui/components/`), main & overlay windows (`ui/window.rs`, `ui/overlay.rs`), and views (`ui/views/`).

---

## Real-Time Concurrency & Event-Driven Data Flow

![Real-Time Concurrency and Event-Driven Data Flow](images/data-flow.png)

Ruvealer achieves sub-50ms responsiveness and zero idle UI polling without pulling in `tokio` or heavy async HTTP runtimes. Instead, it combines lightweight OS threads (`std::thread` + `std::thread::scope`) for network I/O with GPUI's native async executor for main-thread reactivity.

### Thread Inventory

| Thread | Crate | Responsibility & Blocking Behavior |
|---|---|---|
| **GPUI Main Thread** | `ruvealer-app` | Direct3D 11 rendering (`TrackerWindow` + `OverlayWindow`), Win32 `GetMessageW` loop (`WM_HOTKEY` for `Alt+R`), `AppStore` entity updates. Zero idle polling timers. |
| `riot-session` | `ruvealer-riot` | Supervises `RiotClient::connect()` / `LiveSession`, publishes deduplicated snapshots via `SnapshotSink` (`mpsc::Sender<Update>`), wakes immediately on WS pushes, commands, or worker completions (60ms burst coalescing). |
| `riot-local-ws` | `ruvealer-riot` | Connects to `wss://127.0.0.1:<port>/` (`tungstenite` + `native-tls`), subscribes to WAMP events `OnJsonApiEvent_chat_v4_presences` and `OnJsonApiEvent_product-session_v1_external-sessions`, wakes `riot-session` in `<50ms`. |
| `riot-warmup` | `ruvealer-riot` | Short-lived startup thread running `std::thread::scope` to refresh `Catalog` (3-way parallel) and pre-warm `/content-service/v3/content` + local player rank/RR concurrently on connection. |
| `riot-career-0..3` | `ruvealer-riot` | 4-worker pool pulling from the 3-stage priority `SharedQueue` (`Condvar`). Stages 1 & 2 run 4-way parallel; Stage 3 serializes behind `detail_lock`. |
| `riot-history` | `ruvealer-riot` | Event-driven command thread loading Match History (`history.json` + new `/match-details`) and spawning 4 scoped threads (`std::thread::scope`) for parallel non-Competitive & RR rank hydration. |

### Match Entry Critical Path

When `riot-local-ws` pushes a transition into `PREGAME` or `INGAME`:

```mermaid
sequenceDiagram
    participant Riot as Riot Client (127.0.0.1)
    participant WS as riot-local-ws
    participant Session as riot-session (LiveSession)
    participant Workers as riot-career-0..3
    participant UI as GPUI AppStore

    Riot->>WS: WAMP OnJsonApiEvent_chat_v4_presences (<50ms)
    WS->>Session: dirty = true + wake()
    Session->>Riot: GET /pregame or /core-game (once per match)
    Session->>Workers: prime(puuids, mode, match_id)
    par Parallel Lobby Enrichment
        Session->>Riot: GET /parties/v1/parties/{id}
        Session->>Riot: PUT /name-service/v2/players
        Workers->>Riot: 4× parallel GET /mmr/v1/players/{puuid}
    end
    Session->>UI: mpsc Update snapshot
    UI->>UI: OverlayState::on_game_update() → Open OverlayWindow
```

---

## 3-Stage Rate-Limit-Aware Career Pipeline

![3-Stage Rate-Limit-Aware Career Pipeline](images/career-pipeline.png)

Riot's regional `pd` API enforces a strict rate limit on `/match-details/v1/matches/{id}` (~30–40 requests/minute), whereas `/mmr/v1/players/{puuid}` and `/match-history/v1/history/{puuid}` are significantly faster and less restricted. Naively fetching 5–10 matches sequentially per player causes players 7–10 to stall on HTTP 429 errors.

`CareerService` (`crates/ruvealer-riot/src/services/careers/`) solves this with three design mechanisms:

1. **Strict 3-Stage Priority (`SharedQueue`)**:
   - **Stage 1 — Ranks & RR** (4 workers parallel): Fetches `/mmr/v1/players/{puuid}` for all 10 players first (~0.5s total) using a single-flight cached `SeasonIndex` (`/content-service/v3/content`, pre-warmed at startup).
   - **Stage 2 — Match History IDs** (4 workers parallel): Fetches the newest `HISTORY_LIMIT = 5` queue-scoped match IDs per player, immediately resolving any player whose matches are already in `matches.json` (`0ms`).
   - **Stage 3 — Round-Robin Match Details** (serialized via `detail_lock` with `60ms` pacing): Pulls one missing match per player per pass (`Pass 0` → `Pass 1` → … → `Pass 4`) so **every** player receives live stats after Pass 0, shared matches across premade stacks are fetched once, and any HTTP 429 backoff preserves partial `Stats::Ready` results cleanly.
2. **Mid-Match Pinning (`CoreCache` + `is_stale`)**:
   - Once loaded for a `match_id`, `CoreCache` suppresses all remote `/core-game` re-polling and `CareerService` pins loaded career entries until the next match begins. Live round scores and match-end transitions arrive exclusively via localhost WebSocket/presences.
3. **Off-Lock Atomic Disk Saves**:
   - Every 5 newly downloaded matches (and on `Drop`), `CareerService` clones a snapshot under `Store`, releases both `Store` and `detail_lock`, and writes `matches.json` via `write_json_atomic` (`*.tmp` → `fs::rename`) so UI snapshot assembly and HTTP fetches never block on disk I/O.

---

## Overlay & Vanguard Safety Architecture

Ruvealer is designed to be **100% read-only and Vanguard-safe**:

- **Zero process interaction**: Never opens `VALORANT-Win64-Shipping.exe`, never reads or patches memory, never injects DirectX DLLs, and never installs `SetWindowsHookEx` keyboard hooks.
- **Native GPUI always-on-top window**: `OverlayWindow` opens as `WindowKind::PopUp` (`WS_EX_TOPMOST | WS_EX_TOOLWINDOW`) with `focus: false` (`SW_SHOWNOACTIVATE`) and `WindowBackgroundAppearance::Transparent`. Because it relies on standard Windows DWM compositing rather than DirectX hooking, VALORANT must run in **Windowed Fullscreen**.
- **Dynamic OS Hotkey**: `GlobalHotkey` (`crates/ruvealer-app/src/hotkey.rs`) registers `Alt+R` via Win32 `RegisterHotKey` (`WM_HOTKEY` on GPUI's main message loop), falling back to `Alt+T` → `Alt+Shift+R` → `F9` if another overlay already owns `Alt+R`. Whenever VALORANT is in **FullScreen** or **Windowed**, `GlobalHotkey` calls `UnregisterHotKey` so the shortcut is completely disabled at the OS level and re-registers automatically upon switching back to **Windowed Fullscreen**.
- **Live Display Mode Auto-Detection**: `DisplayModeWatcher` (`crates/ruvealer-riot/src/storage/display_mode.rs`) performs lightweight 400ms `stat` checks on VALORANT's `GameUserSettings.ini` (comparing machine-wide `WindowsClient\GameUserSettings.ini`, active account `<puuid>-*\WindowsClient\GameUserSettings.ini`, and `RiotLocalMachine.ini`'s `LastKnownUser`, properly handling Unreal Engine's omitted default `FullscreenMode=0`). Whenever **FullScreen** (`0`) or **Windowed** (`2`) is detected, `OverlayState` immediately closes and disables the overlay, `AppStore` unregisters the OS hotkey, and `TrackerWindow` shows an inline advice banner guiding the user to switch to **Windowed Fullscreen**.

```mermaid
stateDiagram-v2
    [*] --> Hidden
    Hidden --> Visible : Auto-show (Select or Loading 0-0)\n[if Windowed Fullscreen & auto_enabled]
    Hidden --> Visible : Global Hotkey (Alt+R) / Header Button\n[if Windowed Fullscreen]
    Visible --> Hidden : Global Hotkey (Alt+R) / Close (✕)
    Visible --> Disabled : FullScreen or Windowed detected
    Hidden --> Disabled : FullScreen or Windowed detected
    Disabled --> Hidden : Windowed Fullscreen detected
```

---

## Persistence & Caching Strategy

All local caches live under `%LOCALAPPDATA%\Ruvealer\` and are written via `storage::write_json_atomic` (temp sibling file + atomic rename) to prevent corruption on unexpected exit:

| File | Owner | Purpose & Eviction |
|---|---|---|
| `catalog.json` | `Catalog` | Agent UUID → name, map path → name, and Riot client version from `valorant-api.com`. Loaded synchronously (`0ms`) on warm start; refreshed asynchronously in 3-way parallel. |
| `matches.json` | `MatchCacheStorage` | Compact per-player combat totals & `partyId` maps for completed matches. Capped at 500 entries; flushed off-lock every 5 new entries and on shutdown. |
| `history.json` | `HistoryCacheStorage` | Full personal `HistoryEntry` scoreboards (including resolved Riot IDs, ranks, and RR). Capped at the 30 most recent matches by `started_ms`. |

---

## Crate & Module Breakdown

### `crates/ruvealer-core` *(0 external dependencies)*

| Module | Responsibility |
|---|---|
| `domain/rank.rs` | `RankTier` & `RankDivision` value objects (`0` Unrated, `3..=27` Iron 1–Radiant, pre-Ascendant tier normalization). |
| `domain/riot_id.rs` | Validated `RiotId` value object and zero-allocation percent-encoded Tracker.gg URL generation. |
| `domain/stats.rs` | `CompletedGame`, `Career`, `HISTORY_LIMIT` (`5`), and round/hit-weighted aggregation (`summarize`, `percent`, `per_round`). |
| `domain/party.rs` | Pure `DisjointSet` union-find party clustering and team display ordering (`assign_parties`). |
| `domain/match_state.rs` | `Phase`, `Mode` (including FFA & career queue mapping), `Stats`, `Player`, and `Match`. |
| `domain/history.rs` | `Outcome`, `ScoreboardPlayer`, `HistoryEntry` (`tracker_url`), and `HistoryState`. |
| `ports/mod.rs` | CQRS `MatchEvents` (blocking snapshot stream) & `MatchCommands` (non-blocking requests), `Connection`, `DisplayMode`, and `Update`. |
| `state/mod.rs` | `Tracker` MVU reducer (`Action::SetTab`, `OpenMatch`, `CloseMatch`, `ToggleReveal`) with snapshot diffing. |
| `state/overlay.rs` | Pure `OverlayState` auto-show, Windowed Fullscreen gating, and manual toggle state machine (`OverlayEffect`). |
| `state/preview.rs` | Offline fictional preview fixtures for `--preview` and `--select`. |

### `crates/ruvealer-riot`

| Module | Responsibility |
|---|---|
| `config.rs` | Centralized `RiotConfig` timing/rate-limit/concurrency parameters and injectable `AppPaths`. |
| `error.rs` | Structured `RiotError` enum mapping cleanly to domain `Connection` status. |
| `transport/lockfile.rs` | Riot Client lockfile parser and Basic auth header builder. |
| `transport/client.rs` | `RiotClient` (`127.0.0.1` self-signed TLS + platform TLS for `pd`/`glz`/`shared`, transparent 400/401 token refresh). |
| `transport/ws.rs` | `LocalWsWatcher` connecting to Riot's local WAMP WebSocket for `<50ms` presence/session pushes. |
| `transport/retry.rs` | Shared HTTP 429 `Retry-After` exponential backoff helper (`with_rate_limit_retry`). |
| `dto/` | Anti-Corruption Layer for Riot payloads (`presence`, `live`, `match_data`, `mmr`). |
| `storage/` | `write_json_atomic`, `Catalog`, `DisplayModeWatcher`, `MatchCacheStorage`, and `HistoryCacheStorage`. |
| `services/names.rs` | Shared `NameDirectory` deduplicating `/name-service/v2/players` lookups across live matches and match history. |
| `services/ranks.rs` | Shared `RankDirectory` caching `/mmr/v1/players` & single-flight `/content-service/v3/content` (pre-warmed at startup). |
| `services/careers/` | 4-worker priority pool (`mod.rs`) with off-lock disk saves and 3-stage `SharedQueue` (`queue.rs`). |
| `services/history/` | Disk-cached personal match history loader & 4-way parallel rank/RR hydration (`mod.rs`), plus pure DTO → scoreboard translation (`scoreboard.rs`). |
| `services/session.rs` | `LiveSession` orchestrator with WS push, startup warm-up, parallel party/name fetches, immediate career priming, `CoreCache`, and Deathmatch FFA handling. |
| `lib.rs` | Supervised `RiotSource` adapter returning `(RiotEvents, RiotCommands)`. |

### `crates/ruvealer-app`

| Module | Responsibility |
|---|---|
| `build.rs` | Multi-threaded (`std::thread::scope`) PNG resizer compiling 30 agent portraits (`96×96`), 26 rank emblems (`64×64`), and Windows icon at build time. |
| `assets/` | `OnceLock<Arc<Image>>` binary-searched asset decoders and GPUI vector canvases (`brand_mark`, `radar`, `party_rail`). |
| `hotkey.rs` | `GlobalHotkey` wrapping Win32 `RegisterHotKey` (`Alt+R` with automatic fallback chain). |
| `ui/theme.rs` | Semantic color tokens, non-clashing rank & party palettes, and auto-fit window/overlay layout formulas. |
| `ui/components/` | Modular widgets: core primitives & `table_header_bar` / `player_link` (`mod.rs`), styled tooltips & stat acronym glossary (`tooltip.rs`), and multi-lane party brackets (`party_rail.rs`). |
| `ui/store.rs` | Shared GPUI `AppStore` entity bridging `MatchEvents`, `MatchCommands`, and global hotkey events. |
| `ui/window.rs` | `TrackerWindow` main view observing `AppStore`, display-mode advice banner, and auto-height sizing. |
| `ui/overlay.rs` | `OverlayWindow` borderless always-on-top (`WindowKind::PopUp`, `focus: false`) centered roster overlay. |
| `ui/views/` | Focused views: `header`, `waiting`, `roster` (shared by main window & overlay), and `history/` (`mod`, `list`, `scoreboard`). |

---

## Key Architectural Decision Records (ADRs)

| Decision | Choice | Rationale |
|---|---|---|
| **UI Framework** | GPUI `0.3.0` (Direct3D 11) | Native GPU-accelerated rendering, tiny RAM footprint (~30–50 MB vs 300+ MB for Electron/Overwolf), instant startup, built-in `WindowKind::PopUp` overlay support. |
| **Concurrency Model** | `std::thread` + `ureq` + `tungstenite` + GPUI executor | Avoids `tokio`/`reqwest` binary and compile-time bloat; Riot's HTTP 429 limits—not thread scalability—are the bottleneck. |
| **Safety Policy** | `unsafe_code = "forbid"` workspace-wide | Enforces memory safety across all workspace crates; all OS/TLS/Direct3D bindings live inside audited upstream dependencies (`gpui`, `global-hotkey`, `native-tls`). |
| **Incognito Names** | Show `"Hidden player"` when masked; conditional **Reveal** | Riot's servers strip `GameName`/`TagLine` (`""`) for incognito players across `/name-service/v2/players`, `/match-details`, and local chat. Ruvealer caches empty lookups and only renders **Reveal** when a resolved Riot ID is genuinely available. |
| **Live Scoreboard** | Career stats in Live Match; full K/D/A in Match History | Riot omits in-match live K/D/A from all HTTP/local APIs (only round score is exposed in local presence). Full K/D/A, ACS, HS%, and ADR appear immediately post-game in Match History. |
