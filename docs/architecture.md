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
- **`ruvealer-riot`** depends only on `ruvealer-core` and implements the `MatchSource` inbound port. Riot wire DTOs are strictly isolated inside `dto/` and translated into core domain types at the boundary.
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
| `ports/mod.rs` | `MatchSource` trait, `Connection`, and immutable `Update` snapshots. |
| `state/` | `Tracker` state machine with unidirectional `Action` dispatch (`SetTab`, `OpenMatch`, `CloseMatch`, `ToggleReveal`) and offline preview fixtures. |

### `crates/ruvealer-riot`
| Module | Responsibility |
|---|---|
| `config.rs` | Centralised `RiotConfig` timing/rate-limit parameters and injectable `AppPaths`. |
| `error.rs` | Structured `RiotError` enum mapping cleanly to domain `Connection` status. |
| `transport/` | `Lockfile` parser, `RiotClient` (local self-signed TLS + remote platform TLS + transparent token rotation), and shared `with_rate_limit_retry` backoff. |
| `dto/` | Anti-Corruption Layer for Riot payloads (`presence`, `live`, `match_data`, `mmr`). |
| `storage/` | Disk persistence adapters for `Catalog` (`valorant-api.com` metadata) and `MatchCacheStorage` (immutable completed match summaries). |
| `services/names.rs` | Shared `NameDirectory` deduplicating `/name-service/v2/players` lookups across both live matches and match history. |
| `services/ranks.rs` | Shared `RankDirectory` caching `/mmr/v1/players` & active season metadata across live careers and Match History scoreboards. |
| `services/careers.rs` | 3-stage priority worker pool (`Ranks -> Match IDs -> Round-Robin Match Details`) with mid-match pinning and 429 backoff. |
| `services/history.rs` | On-demand personal match history loader and full post-game scoreboard builder. |
| `services/session.rs` | `LiveSession` orchestrator with `CoreCache` (zero remote `core-game` re-polling once loaded) and FFA Deathmatch handling. |
| `lib.rs` | Supervised `RiotSource` adapter implementing `ruvealer_core::MatchSource`. |

### `crates/ruvealer-app`
| Module | Responsibility |
|---|---|
| `build.rs` | Compiles and embeds resized agent portraits (`96×96`), rank emblems (`64×64`), and Windows icon into the binary. |
| `assets/` | Cached `OnceLock<Arc<Image>>` decoders and GPUI canvas vectors (`brand_mark`, `radar`, `party_bracket`). |
| `ui/theme.rs` | Semantic color tokens, rank & party palettes, and window/table layout metrics. |
| `ui/components.rs` | Reusable GPUI widgets (`button`, `rank_badge`, `player_link`, `stat_cell`). |
| `ui/window.rs` | `TrackerWindow` root view, phase/tab auto-height sizing, async channel bridge, and `Action` dispatch. |
| `ui/views/` | Focused view modules: `header`, `waiting`, `roster` (team & FFA Deathmatch), and `history` (list & post-game scoreboard). |
