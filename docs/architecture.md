# Ruvealer Architecture

Ruvealer is structured as a three-crate Rust workspace following **Hexagonal Architecture (Ports & Adapters)**, **Domain-Driven Value Objects**, an **Anti-Corruption Layer (ACL)** for external API schemas, and a **Unidirectional State Machine (MVU)** for the desktop UI.

## Workspace Dependency Graph

```mermaid
flowchart TD
    app["crates/ruvealer-app\n(GPUI Desktop Presentation & Embedded Assets)"]
    riot["crates/ruvealer-riot\n(Riot Local/Remote API Adapter & Disk Caches)"]
    core["crates/ruvealer-core\n(Pure Domain, Ports, & Application State)"]

    app --> core
    app --> riot
    riot --> core
```

- **`ruvealer-core`** has **zero external dependencies** (no IO, no HTTP, no serialization, no UI). All domain invariants and algorithms are unit-tested deterministically.
- **`ruvealer-riot`** depends only on `ruvealer-core` and implements the CQRS `MatchEvents` & `MatchCommands` ports (`RiotEvents`, `RiotCommands`). Riot wire DTOs are strictly isolated inside `dto/` and translated into core domain types at the boundary.
- **`ruvealer-app`** is the composition root (`main.rs`), embedded static asset bundle (`assets/`), design token system (`ui/theme.rs`), reusable GPUI components (`ui/components.rs`), and modular views (`ui/views/`).

## Crate Breakdown

### `crates/ruvealer-core`
| Module | Responsibility |
|---|---|
| `domain/rank.rs` | `RankTier` & `RankDivision` value objects (`0` Unrated, `3..=27` Iron 1–Radiant, pre-Ascendant tier normalization). |
| `domain/riot_id.rs` | `RiotId` value object with validation and percent-encoded Tracker.gg URL generation. |
| `domain/stats.rs` | `CompletedGame`, `Career`, `HISTORY_LIMIT`, and weighted totals (`summarize`, `percent`, `per_round`). |
| `domain/party.rs` | Pure union-find party clustering and team display ordering (`assign_parties`). |
| `domain/match_state.rs` | `Phase`, `Mode` (including FFA/career queue mapping), `Stats`, `Player`, and `Match`. |
| `domain/history.rs` | `Outcome`, `ScoreboardPlayer`, `HistoryEntry`, and `HistoryState`. |
| `ports/mod.rs` | CQRS `MatchEvents` (blocking snapshot stream) & `MatchCommands` (non-blocking requests) ports, `Connection`, `DisplayMode`, and immutable `Update` snapshots. |
| `state/` | `Tracker` MVU reducer (`Action`), `OverlayState` auto-show & hotkey toggle machine (`OverlayEffect`), and offline preview fixtures. |

### `crates/ruvealer-riot`
| Module | Responsibility |
|---|---|
| `config.rs` | Centralised `RiotConfig` timing/rate-limit/concurrency parameters and injectable `AppPaths`. |
| `error.rs` | Structured `RiotError` enum mapping cleanly to domain `Connection` status. |
| `transport/` | `Lockfile` parser, `RiotClient` (local self-signed TLS + remote platform TLS + transparent token rotation), and shared `with_rate_limit_retry` backoff. |
| `dto/` | Anti-Corruption Layer for Riot payloads (`presence`, `live`, `match_data`, `mmr`). |
| `storage/` | Disk adapters for `Catalog` (instant warm disk load + 3-way parallel `valorant-api.com` refresh), `DisplayModeWatcher` (`GameUserSettings.ini` Exclusive Fullscreen detection), and `MatchCacheStorage` (immutable completed match summaries). |
| `services/names.rs` | Shared `NameDirectory` deduplicating `/name-service/v2/players` lookups across both live matches and match history. |
| `services/ranks.rs` | Shared `RankDirectory` caching `/mmr/v1/players` & active season metadata (single-flight `/content-service/v3/content`) across live careers and Match History scoreboards. |
| `services/careers/` | 4-worker priority pool (`mod.rs`) and 3-stage blocking `SharedQueue` (`queue.rs`: `Ranks -> Match IDs -> Round-Robin Match Details`) with serialized detail pacing, mid-match pinning, and 429 backoff. |
| `services/history/` | On-demand personal match history loader & 4-way parallel rank/RR hydration (`mod.rs`), plus pure DTO -> scoreboard translation (`scoreboard.rs`). |
| `services/session.rs` | `LiveSession` orchestrator with `CoreCache` (zero remote `core-game` re-polling once loaded) and FFA Deathmatch handling. |
| `lib.rs` | Supervised `RiotSource` adapter returning `(RiotEvents, RiotCommands)`. |

### `crates/ruvealer-app`
| Module | Responsibility |
|---|---|
| `build.rs` | Multi-threaded (`std::thread::scope`) PNG resizer compiling agent portraits (`96×96`), rank emblems (`64×64`), and Windows icon into the binary. |
| `assets/` | Cached `OnceLock<Arc<Image>>` decoders and GPUI canvas vectors (`brand_mark`, `radar`, `party_rail`). |
| `hotkey.rs` | Global overlay shortcut (`Alt+R` with fallback) via standard Win32 `RegisterHotKey` (`WM_HOTKEY`, zero hooks). |
| `ui/theme.rs` | Semantic color tokens, rank & party palettes, and window/overlay/table layout metrics. |
| `ui/components/` | Modular GPUI widgets: core primitives & shared `table_header_bar`/`player_link` (`mod.rs`), styled tooltips & stat glossary (`tooltip.rs`), and multi-lane party brackets (`party_rail.rs`). |
| `ui/store.rs` | Shared GPUI `AppStore` entity bridging `MatchEvents`, `MatchCommands`, and global hotkey events. |
| `ui/window.rs` | `TrackerWindow` main view observing `AppStore`, Exclusive Fullscreen advice banner, and auto-height sizing. |
| `ui/overlay.rs` | `OverlayWindow` borderless always-on-top (`WindowKind::PopUp`, `focus: false`) centered roster overlay. |
| `ui/views/` | Focused views: `header`, `waiting`, `roster` (shared by main window & overlay), and `history/` (`list`, `scoreboard`). |
