# Rucon architecture

[Back to the README](../README.md) · [Workspace](#workspace) · [Live updates](#live-updates) · [Career stats](#career-stats) · [Overlay](#overlay) · [Local storage](#local-storage) · [Module index](#module-index)

Rucon is a Windows desktop application built with Rust and GPUI. The desktop window and overlay share a single match state. The Riot integration owns network and disk access. The core library defines what each update means and how it changes the interface.

## Workspace

![Rucon workspace showing the GPUI application, core rules and Riot integration](images/architecture.png)

| Directory | Cargo package | Workspace dependencies |
|---|---|---|
| [`crates/rucon-app`](../crates/rucon-app) | `rucon` | `rucon-core`, `rucon-riot` |
| [`crates/rucon-riot`](../crates/rucon-riot) | `rucon-riot` | `rucon-core` |
| [`crates/rucon-core`](../crates/rucon-core) | `rucon-core` | None |

The [workspace manifest](../Cargo.toml) defines the shared version, dependency versions and lints. All three crates inherit `unsafe_code = "forbid"`. The desktop package and its binary are both named `rucon`. Run `cargo build --release --locked -p rucon` to produce `target\release\rucon.exe`.

[`main.rs`](../crates/rucon-app/src/main.rs) connects the two [core interfaces](../crates/rucon-core/src/ports/mod.rs) returned by `RiotSource::start()` to the GPUI store.

- **MatchEvents** delivers complete snapshots containing the current match, connection status, personal history and display mode.
- **MatchCommands** queues requests to refresh personal history or fill in missing ranks for a selected scoreboard.

The core has no external dependencies. Run `cargo test -p rucon-core --locked` to test its rules without compiling GPUI or connecting to a running client.

## Live updates

![How the Riot session and background workers deliver snapshots to the two GPUI windows](images/data-flow.png)

The diagrams capture an earlier version of the design. The module index and runtime behavior below describe the current implementation. Treat latency figures as illustrative. Actual timing depends on the client, cached data, network availability and rate limits.

### From agent select to a rendered row

1. A local WebSocket event marks the session for refresh. The session checks the current game phase and reads the relevant roster. Scheduled checks also run if no event arrives.
2. The session starts career work while it resolves names and party information. Agent select supplies teammates. The live match can add opponents. Deathmatch uses a single lobby table.
3. `SnapshotSink` skips identical updates. `RiotEvents::next_update` waits on a single-slot mailbox. During bursts, a new snapshot replaces the pending one. GPUI runs the blocking wait on its background executor.
4. [`AppStore`](../crates/rucon-app/src/ui/store.rs) passes the snapshot to `Tracker::receive` and evaluates the overlay and hotkey state. Both windows observe the same store. The overlay only redraws when its roster revision or hotkey changes. Scoreboards are immutable shared snapshots, so live score updates can reuse an entire history list. Worker completions can update individual rows as results become available.

```mermaid
sequenceDiagram
    participant Client as Riot Client
    participant Session as LiveSession
    participant Workers as Career workers
    participant Store as AppStore
    participant UI as Window and overlay
    Client->>Session: Presence or session change
    Session->>Workers: Request ranks and recent games
    Session->>Store: Publish available roster
    Store->>UI: Render current state
    loop As more data arrives
        Workers-->>Session: Notify session of new results
        Session->>Store: Publish changed snapshot
        Store->>UI: Refresh views
    end
```

### Background work

| Worker | Responsibility |
|---|---|
| `riot-session` | Connects, supervises the session, handles commands and publishes updates. |
| `riot-local-ws` | Listens for local presence and client session events. |
| `riot-warmup` | Refreshes cached catalog data and prepares season and local rank information. |
| `riot-career-0..3` | Shares a priority queue for ranks, recent match IDs and missing details. |
| `riot-history` | Loads personal history and uses up to four scoped workers to fill in ranks for a scoreboard. |

The [default configuration](../crates/rucon-riot/src/config.rs) sets a 1.5-second agent select check. With a connected WebSocket, the menu and live match fallback interval is 10 seconds. Without it, menu checks run every 2 seconds and live checks every 3 seconds. The session can wake sooner for events or commands. It reuses a matching live roster when possible.

### Session lifetime

The application owns a session guard for the lifetime of the GPUI event loop. Closing the mailbox wakes a blocked reader and signals the session supervisor. When a session ends, the supervisor cancels queued work, waits for active workers and flushes pending match summaries. An HTTP request already in progress may take until its timeout to finish.

The event source uses live data only. Offline tests provide synthetic match records through the same repository interface used by the network adapter.

## Career stats

![The three career queue priorities for rank, recent match IDs and match details](images/career-pipeline.png)

The [career queue](../crates/rucon-riot/src/services/careers/queue.rs) gives pending rank lookups priority over history lists, then processes missing match details in passes across players. A player with five missing matches need not finish loading before another player gets a first result.

1. **Rank** comes from the shared rank directory. Current RR and peak rank are independent of the recent match sample.
2. **Recent games** come from the selected career queue. The worker requests up to `HISTORY_LIMIT` IDs, currently five. [Mode::career_mode](../crates/rucon-core/src/domain/match_state.rs) maps custom games, Deathmatch and unknown queues to Competitive.
3. **Details** come from the shared match cache when possible. Career workers serialize missing detail requests and use a 60 ms pacing delay. Rate limits and unavailable records can leave a partial sample. The Games column reports the number actually summarized.

[`summarize`](../crates/rucon-core/src/domain/stats.rs) skips games with zero rounds and uses the newest eligible records. It divides total kills by total deaths with a minimum denominator of one, combat score by rounds, and head hits by all recorded hits. With no hit locations, headshot percentage is absent. Wins are counted per game.

The [match repository](../crates/rucon-riot/src/repositories/matches.rs) serializes network misses across both the career and personal history services. It checks the five-entry response cache again after acquiring the request lock. A rate limit pauses new requests. Three consecutive transport failures also open the circuit for 15 seconds. Cached responses remain available.

Career requests carry a generation number. Late results from a superseded request cannot overwrite a replacement. Ready and empty results stay associated with the current match. A new match can reuse results for up to five minutes. Unavailable results become eligible for retry after 60 seconds and stalled loads after 90 seconds.

## Overlay

The desktop and overlay use the [same roster renderer](../crates/rucon-app/src/ui/views/roster.rs). GPUI creates the overlay as a transparent, non-focusing popup. [OverlayState](../crates/rucon-core/src/state/overlay.rs) determines visibility. The store applies window and hotkey changes.

| Input | Effect |
|---|---|
| Enter agent select with Auto enabled | Open the overlay if supported. |
| Enter a live game with Auto enabled | Open after agent select, or when the score is missing or 0–0. Starting Rucon during an ongoing game with rounds played avoids an automatic popup. |
| Press the registered shortcut or click Overlay | Toggle visibility. Closing the popup leaves the main window open. |
| Detect Fullscreen or Windowed | Close the popup and unregister the shortcut. |
| Detect Windowed Fullscreen | Enable the controls and attempt hotkey registration. An unknown display mode also permits the overlay. |

The connected session checks for display mode changes on a 400 ms schedule using [DisplayModeWatcher](../crates/rucon-riot/src/storage/display_mode.rs). The [hotkey handler](../crates/rucon-app/src/hotkey.rs) tries Alt+R, Alt+T, Alt+Shift+R and F9 in order. The header shows the registered shortcut when available.

## Local storage

[`AppPaths::from_env`](../crates/rucon-riot/src/config.rs) places all three cache files under `%LOCALAPPDATA%\Rucon\`. The renamed build starts a new cache directory and leaves older directories untouched. These files may contain player IDs, ranks, party information and match results.

| File | Contents | Retention |
|---|---|---|
| `catalog.json` | Agent names, map names and client version metadata | Reused on startup and refreshed in the background. |
| `matches.json` | Per-player combat summaries and party identifiers shared by career workers | Up to 500 matches on disk. The service saves after five new entries and flushes pending changes on drop. |
| `history.json` | Personal post-game scoreboards, including resolved player names and ranks | Up to 30 entries on disk, newest first. A history refresh requests up to 12 recent matches. |

The in-memory match cache evicts the least recently used record when full. A pair index counts shared parties across retained matches. Removing a match decrements its counts. Grouping honors conflicting live party IDs even when historical links include a third player. Names, ranks and career records each have a 1,000-entry budget. Personal history checks the local player ID before reusing cached scoreboards.

Career workers share immutable summaries with the disk writer. [The storage helper](../crates/rucon-riot/src/storage/mod.rs) reads legacy JSON, writes schema version 1 and caps each file at 16 MiB. It writes a unique sibling file before replacing the destination. If a write fails, the old file remains intact. Opt-in diagnostics record error categories without serializing player data or connection details.

## Module index

### rucon-core

| Module | Responsibility |
|---|---|
| [`domain/rank.rs`](../crates/rucon-core/src/domain/rank.rs) | `RankTier` & `RankDivision` value objects (`0` Unrated, `3..=27` Iron 1–Radiant, pre-Ascendant tier normalization). |
| [`domain/riot_id.rs`](../crates/rucon-core/src/domain/riot_id.rs) | Validated `RiotId` value object and percent-encoded Tracker.gg URL generation. |
| [`domain/stats.rs`](../crates/rucon-core/src/domain/stats.rs) | `CompletedGame`, `Career`, `HISTORY_LIMIT` (`5`), and round/hit-weighted aggregation (`summarize`, `percent`, `per_round`). |
| [`domain/party.rs`](../crates/rucon-core/src/domain/party.rs) | Pure `DisjointSet` union-find party clustering and team display ordering (`assign_parties`). |
| [`domain/match_state.rs`](../crates/rucon-core/src/domain/match_state.rs) | `Phase`, `Mode` (including FFA & career queue mapping), `Stats`, `Player`, and `Match`. |
| [`domain/history.rs`](../crates/rucon-core/src/domain/history.rs) | `Outcome`, `ScoreboardPlayer`, `HistoryEntry` (`tracker_url`), and `HistoryState`. |
| [`ports/mod.rs`](../crates/rucon-core/src/ports/mod.rs) | `MatchEvents` (blocking snapshot stream) & `MatchCommands` (non-blocking requests), `Connection`, `DisplayMode`, and `Update`. |
| [`state/mod.rs`](../crates/rucon-core/src/state/mod.rs) | `Tracker` state transitions (`Action::SetTab`, `OpenMatch`, `CloseMatch`, `ToggleReveal`) with snapshot diffing. |
| [`state/overlay.rs`](../crates/rucon-core/src/state/overlay.rs) | Pure `OverlayState` auto-show, Windowed Fullscreen gating, and manual toggle state machine (`OverlayEffect`). |

### rucon-riot

| Module | Responsibility |
|---|---|
| [`cache.rs`](../crates/rucon-riot/src/cache.rs) | Bounded least-recently-used storage. |
| [`runtime.rs`](../crates/rucon-riot/src/runtime.rs) | Latest update mailbox and shutdown notification. |
| [`diagnostics.rs`](../crates/rucon-riot/src/diagnostics.rs) | Optional, size-limited event log. |
| [`repositories/matches.rs`](../crates/rucon-riot/src/repositories/matches.rs) | Shared match requests, retry pacing and circuit breaker. |
| [`services/session/roster.rs`](../crates/rucon-riot/src/services/session/roster.rs) | Roster construction and live team grouping. |
| [`services/careers/index.rs`](../crates/rucon-riot/src/services/careers/index.rs) | Match summaries and party index. |
| [`config.rs`](../crates/rucon-riot/src/config.rs) | Centralized `RiotConfig` timing/rate-limit/concurrency parameters and injectable `AppPaths`. |
| [`error.rs`](../crates/rucon-riot/src/error.rs) | Structured `RiotError` enum mapping cleanly to domain `Connection` status. |
| [`transport/lockfile.rs`](../crates/rucon-riot/src/transport/lockfile.rs) | Riot Client lockfile parser and Basic auth header builder. |
| [`transport/client.rs`](../crates/rucon-riot/src/transport/client.rs) | `RiotClient` (`127.0.0.1` self-signed TLS + platform TLS for `pd`/`glz`/`shared`, transparent 400/401 token refresh). |
| [`transport/ws.rs`](../crates/rucon-riot/src/transport/ws.rs) | `LocalWsWatcher` connecting to Riot's local WAMP WebSocket for presence and session updates. |
| [`transport/retry.rs`](../crates/rucon-riot/src/transport/retry.rs) | Shared HTTP 429 `Retry-After` exponential backoff helper (`with_rate_limit_retry`). |
| [`dto/`](../crates/rucon-riot/src/dto/) | Riot payload definitions (`presence`, `live`, `match_data`, `mmr`). |
| [`storage/`](../crates/rucon-riot/src/storage/) | `write_json_atomic`, `Catalog`, `DisplayModeWatcher`, `MatchCacheStorage`, and `HistoryCacheStorage`. |
| [`services/names.rs`](../crates/rucon-riot/src/services/names.rs) | Shared `NameDirectory` deduplicating `/name-service/v2/players` lookups across live matches and match history. |
| [`services/ranks.rs`](../crates/rucon-riot/src/services/ranks.rs) | Shared `RankDirectory` caching `/mmr/v1/players` & single-flight `/content-service/v3/content` (pre-warmed at startup). |
| [`services/careers/`](../crates/rucon-riot/src/services/careers/) | 4-worker priority pool (`mod.rs`) with off-lock disk saves and 3-stage `SharedQueue` (`queue.rs`). |
| [`services/history/`](../crates/rucon-riot/src/services/history/) | Disk-cached personal match history loader and parallel rank lookups (`mod.rs`), plus pure DTO → scoreboard translation (`scoreboard.rs`). |
| [`services/session.rs`](../crates/rucon-riot/src/services/session.rs) | `LiveSession` orchestrator with WebSocket updates, background lookups, roster reuse and Deathmatch handling. |
| [`lib.rs`](../crates/rucon-riot/src/lib.rs) | Supervised `RiotSource` adapter returning `(RiotEvents, RiotCommands)`. |

### rucon-app

| Module | Responsibility |
|---|---|
| [`build.rs`](../crates/rucon-app/build.rs) | Build script for 30 agent portraits (`96×96`), 26 rank emblems (`64×64`), and the Windows icon. |
| [`assets/`](../crates/rucon-app/src/assets/) | `OnceLock<Arc<Image>>` binary-searched asset decoders and GPUI vector canvases (`brand_mark`, `radar`, `party_rail`). |
| [`hotkey.rs`](../crates/rucon-app/src/hotkey.rs) | `GlobalHotkey` wrapping Win32 `RegisterHotKey` (`Alt+R` with automatic fallback chain). |
| [`ui/theme.rs`](../crates/rucon-app/src/ui/theme.rs) | Semantic color tokens, non-clashing rank & party palettes, and auto-fit window/overlay layout formulas. |
| [`ui/components/`](../crates/rucon-app/src/ui/components/) | Shared primitives & `table_header_bar` / `player_link` (`mod.rs`), styled tooltips & stat acronym glossary (`tooltip.rs`), and multi-lane party brackets (`party_rail.rs`). |
| [`ui/store.rs`](../crates/rucon-app/src/ui/store.rs) | Shared GPUI `AppStore` entity bridging `MatchEvents`, `MatchCommands`, and global hotkey events. |
| [`ui/window.rs`](../crates/rucon-app/src/ui/window.rs) | `TrackerWindow` main view observing `AppStore`, display-mode advice banner, and auto-height sizing. |
| [`ui/overlay.rs`](../crates/rucon-app/src/ui/overlay.rs) | `OverlayWindow` borderless always-on-top (`WindowKind::PopUp`, `focus: false`) centered roster overlay. |
| [`ui/views/`](../crates/rucon-app/src/ui/views/) | `header`, `waiting`, `roster` (shared by main window & overlay), and `history/` (`mod`, `list`, `scoreboard`). |
| [`ui/components/player_table.rs`](../crates/rucon-app/src/ui/components/player_table.rs) | Shared identity cells, party brackets and column widths. |
