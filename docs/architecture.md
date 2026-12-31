# Rucon architecture

[Back to the README](../README.md) · [Workspace](#workspace) · [Data sources](#data-sources) · [Live updates](#live-updates) · [Career stats](#career-stats) · [Match history](#match-history) · [Overlay](#overlay) · [Local storage](#local-storage) · [Module index](#module-index)

Rucon tracks VALORANT matches in a native Windows app. The desktop window and overlay render the same state. One background session owns the Riot Client connection, fetches match records and manages the caches. Opening the overlay adds a view to the running session.

## Workspace

The [workspace manifest](../Cargo.toml) defines the shared version, dependencies and lints. All four crates inherit `unsafe_code = "forbid"`. The arrows show which crates depend on each other.

```mermaid
flowchart LR
    App["rucon · GPUI desktop and overlay"] --> Core["rucon-core · Match rules and interfaces"]
    App --> Riot["rucon-riot · Client, workers and storage"]
    Riot --> Core
    App --> Storage["rucon-storage · Atomic file replacement"]
    Riot --> Storage
```

| Manifest | Cargo package | Rust target | Responsibility |
|---|---|---|---|
| [crates/rucon-app](../crates/rucon-app/Cargo.toml) | `rucon` | `rucon` binary | Owns the GPUI event loop, views and global shortcut. |
| [crates/rucon-riot](../crates/rucon-riot/Cargo.toml) | `rucon-riot` | `rucon_riot` library | Translates Riot responses into core types and runs background work. |
| [crates/rucon-core](../crates/rucon-core/Cargo.toml) | `rucon-core` | `rucon_core` library | Defines match state, statistics, party grouping and overlay rules. It has no external dependencies. |
| [crates/rucon-storage](../crates/rucon-storage/Cargo.toml) | `rucon-storage` | `rucon_storage` library | Replaces complete files atomically and retries transient Windows sharing errors. |

Cargo takes the package and binary names from the app manifest. Run `cargo run --package rucon --bin rucon` from the workspace root or use the [RustRover configuration](../README.md#running-from-rustrover). Run `cargo test -p rucon-core --locked` to check domain rules without compiling GPUI or starting VALORANT.

### Startup and ownership

[`main.rs`](../crates/rucon-app/src/main.rs) starts [`RiotSource`](../crates/rucon-riot/src/lib.rs) once. It passes two [core interfaces](../crates/rucon-core/src/ports/mod.rs) to `AppStore` and keeps the returned `SessionGuard` alive until GPUI exits.

- **MatchEvents** delivers the latest complete snapshot of the match, connection status, personal history and display mode.
- **MatchCommands** queues requests to refresh personal history or fill in missing ranks for a selected scoreboard.
- **SessionGuard** closes the mailbox and joins the supervisor on shutdown.

## Data sources

| Source | What Rucon uses it for |
|---|---|
| Local Riot Client | [Session access](../crates/rucon-riot/src/transport/client.rs), presence information and change notifications. |
| VALORANT services | Pregame and live rosters, parties, player names, account levels, ranks, seasons, match lists and match details. |
| VALORANT-API | The [catalog](../crates/rucon-riot/src/storage/catalog.rs) fetches agent names, map names and version metadata. The desktop build embeds the agent portraits and rank icons. |
| Local VALORANT settings | The display mode watcher reads the game configuration to decide whether to enable the overlay. |

Player and match links open Tracker.gg in the default browser. The career workers calculate statistics from Riot match records.

## Live updates

### From agent select to a rendered row

1. The [local WebSocket](../crates/rucon-riot/src/transport/ws.rs) tells the session when presence or client state changes. It ignores updates identified as belonging only to other contacts and keeps events with unknown identities. [`LiveSession`](../crates/rucon-riot/src/services/session.rs) reads local presence for the phase, queue and score, when available. It also checks on a schedule in case an event is missed.
2. The session retrieves the roster from VALORANT services. Agent select supplies the allied team. The live match can supply both teams. The first roster can appear before names, party membership, ranks or combat statistics finish loading. Those results arrive independently. The [roster builder](../crates/rucon-riot/src/services/session/roster.rs) groups teammates and opponents, or builds one table for Deathmatch.
3. `SnapshotSink` skips identical snapshots. The [mailbox](../crates/rucon-riot/src/runtime.rs) holds one pending update. A newer snapshot replaces an unread one, so the UI can skip intermediate states during a burst of results.
4. GPUI registers a wakeup for the next snapshot. The mailbox wakes the task on publication or shutdown, leaving the background workers free while idle. [`AppStore`](../crates/rucon-app/src/ui/store/mod.rs) passes each snapshot to `Tracker::receive` and applies overlay and shortcut changes. The main window tracks the selected tab and header, while the overlay observes the roster revision and hotkey. Each window reuses unchanged roster rows. Hidden tabs keep receiving data, and the main window redraws with the latest state when restored.

```mermaid
sequenceDiagram
    participant Client as Riot Client
    participant Session as LiveSession
    participant Workers as Career workers
    participant Mailbox as Latest snapshot
    participant Store as AppStore
    Client->>Session: Presence change
    Session->>Workers: Queue rank and game lookups
    Session->>Mailbox: Publish available roster
    Mailbox-->>Store: Deliver current snapshot
    loop As results arrive
        Workers-->>Session: Signal new results
        Session->>Mailbox: Replace pending snapshot if changed
        Mailbox-->>Store: Deliver latest snapshot
    end
```

The session checks the [current game player](https://valapidocs.techchrism.me/endpoint/current-game-player) for a new `MatchID` on a score regression, map or queue mismatch, or WebSocket reconnection. It also rechecks after 60 seconds with presence or 15 seconds without it. A matching ID lets the session reuse the roster. A score change alone reuses the projected players. Returning to the menus clears the pregame ID and live roster cache.

On a cold start only the version request needs to finish before authenticated calls. Workers refresh the catalog in the background. The live cache keeps raw agent and map IDs so a catalog update can refresh the UI without a second roster request.

### Player names and account levels

The session queues career work for the full roster and requests names only for visible players. Hidden live rows omit the Riot ID even if the shared directory already contains it. The desktop and overlay render the same placeholder without a profile link. A successful name batch that omits a player marks the name unavailable. Concurrent lookups share requests for overlapping player IDs.

Only a matching [party response](https://valapidocs.techchrism.me/endpoint/party) containing both players can establish shared membership for name visibility. Historical grouping is a display hint. The session invalidates old requests on a roster, match or party change. It checks membership after 20 seconds, expires it after 30 seconds and clears it on lookup failure. These intervals are Rucon defaults.

The [agent select and live match payloads](../crates/rucon-riot/src/dto/live.rs) carry `PlayerIdentity.AccountLevel` and `HideAccountLevel`. The roster builder passes an optional level to `Player` without making another request. The [scoreboard builder](../crates/rucon-riot/src/services/history/scoreboard.rs) reads `accountLevel` from the completed match instead. Historical values never fill gaps in the live roster.

Both paths use [`visible_account_level`](../crates/rucon-riot/src/dto/mod.rs) to discard missing, zero or explicitly hidden values. The shared [player row](../crates/rucon-app/src/ui/components/player_table.rs) places the level below the name when present and centers the name otherwise. Name visibility and account level visibility are independent.

### Background work

| Worker | Responsibility |
|---|---|
| `riot-session` | Connects, supervises the session, handles commands and publishes updates. |
| `riot-local-ws` | Listens for local presence and client session events. |
| `riot-career-0..3` | Runs live lookups and match details. Up to three workers can also refresh the catalog, prepare season and local rank data, or fetch scoreboard ranks. |
| `riot-history` | Loads personal history and applies scoreboard ranks as the shared workers return them. |

The [default configuration](../crates/rucon-riot/src/config.rs) sets a 1.5-second agent select check. With a connected WebSocket, the menu and live match fallback interval is 10 seconds. Without it, menu checks run every 2 seconds and live checks every 3 seconds. Events and commands can wake the session sooner. The supervisor groups worker notifications that arrive close together, for up to 16 ms. Client events and commands interrupt that wait.

### Session lifetime

A change of account during token refresh terminates the old session. Closing the mailbox wakes the reader and signals the session supervisor. When a session ends, the supervisor cancels queued work, waits for active workers and flushes pending match summaries. An HTTP request already in progress may take until its timeout to finish.

The application always starts the live source. Offline tests supply synthetic records through the same repository interface as the network adapter.

## Career stats

The [career queue](../crates/rucon-riot/src/services/careers/queue.rs) prioritizes names and party information, then ranks, recent match lists and finally missing match details. One job fetches season metadata. Rank jobs wait in the queue while other workers handle names, lists and details. Workers give players with fewer cached matches earlier passes. A roster change cancels obsolete queued work. This lets several rows show their first results while other matches are still loading.

1. **Rank** comes from the shared rank directory. Current RR and peak rank are independent of the recent match sample.
2. **Recent games** come from the selected career queue. The worker requests up to `HISTORY_LIMIT` IDs, currently five. [Mode::career_mode](../crates/rucon-core/src/domain/match_state.rs) maps custom games, Deathmatch and unknown queues to Competitive.
3. **Details** come from the shared match cache when possible. Rate limits and unavailable records can leave a partial sample. Each team heading shows the queue and sample limit. The actual number of games is tracked per player for aggregation.

[`summarize`](../crates/rucon-core/src/domain/stats.rs) skips games with zero rounds and uses the newest eligible records. It divides total kills by total deaths with a minimum denominator of one, combat score by rounds, and head hits by all recorded hits. With no hit locations, headshot percentage is absent. Wins are counted per game.

Career requests carry a generation number. Late results from a superseded request cannot overwrite a replacement. Complete and empty results stay associated with the current match. A temporary failure keeps usable stats and the bounded list of match IDs. The next attempt reuses cached details and waits for the longer of 60 seconds or the server cooldown. A new match can reuse results for up to five minutes. Unavailable results become eligible for retry after 60 seconds and stalled loads after 90 seconds.

## Match history

The [history service](../crates/rucon-riot/src/services/history/mod.rs) loads cached scoreboards for the active account when the session starts (persisted per account as `history-<puuid>.json`, with automatic fallback from legacy `history.json`). Opening **Match History** from an idle, partial, or error state requests a list. **Refresh** requests it again. The service asks for the latest 12 matches across queues and publishes available scoreboards as it goes. Rucon reconciles the returned IDs with cached cards in list order before requesting details. A partial refresh keeps available cards and the selected scoreboard accessible. A successful empty response clears the list. Selecting a match queues missing rank and RR lookups for that scoreboard.

The worker refreshes stale [player MMR](https://valapidocs.techchrism.me/endpoint/player-mmr) in parallel with loading cards. A newly listed Competitive result can trigger an earlier refresh. Rucon preserves the historical tier from [match details](https://valapidocs.techchrism.me/endpoint/match-details) and shows current RR only beside the corresponding tier. Stored current RR is cleared at session start.

The [history list](../crates/rucon-app/src/ui/views/history/list.rs) displays up to 10 rows at a time. The heading and refresh control stay fixed while the cards scroll. The shared [scrollbar](../crates/rucon-app/src/ui/components/scrollbar.rs) appears whenever the cards, live roster, or overlay overflow. It shares the desktop window’s scroll position with the mouse wheel, so opening a scoreboard and going back preserves the selected row’s position. Scrolling uses the matches already loaded and makes no additional requests.

When Competitive entries lack an RR change, the history worker makes at most one [competitive updates](https://valapidocs.techchrism.me/endpoint/competitive-updates) request for the signed-in player after loading the cards. It checks the account ID and joins `RankedRatingEarned` to the matching `MatchID`. This keeps gains and losses accurate across rank changes. The cache stores this signed value separately from current RR. Older cache entries load with no change recorded. A failed lookup leaves the cards usable.

| | Live roster | Personal match history |
|---|---|---|
| Scope | Each player in the current lobby | Signed-in player |
| Requested records | Up to five per player in the selected career queue | Up to 12 across queues per refresh |
| Result | Aggregated recent statistics | One scoreboard per match |
| Disk cache | Up to 500 compact match summaries | Up to 30 scoreboards |

### Shared match requests

```mermaid
flowchart TD
    Career["Career workers"] -->|Missing summary| Repo["MatchRepository"]
    History["History worker"] -->|Missing scoreboard| Repo
    Repo -->|Cache hit| Result["Shared match result"]
    Repo -->|Cache miss| Gate["Wait for request lock and check cache again"]
    Gate -->|Another worker filled the cache| Result
    Gate -->|Still missing and requests allowed| Riot["VALORANT match details"]
    Riot --> Result
```

The [match repository](../crates/rucon-riot/src/repositories/matches.rs) keeps up to 12 recent results in memory (`cfg.history_list_limit.max(HISTORY_LIMIT)`). It allows one detail request at a time with at least 60 ms between starts. A waiting live lookup takes priority over the next personal history request. Round results are reduced to per-player combat totals during decoding. Rechecking the cache under the lock lets two workers requesting the same match share a response.

If a request still returns a rate limit after retries, the repository pauses new requests for the longer of 15 seconds and the server’s requested delay. Three consecutive transport failures also pause requests for 15 seconds. Cached results remain available during a pause. Failed lookups expire after 15 seconds.

## Overlay

The desktop and overlay use the [same roster renderer](../crates/rucon-app/src/ui/views/roster.rs). GPUI creates the overlay as a transparent, non-focusing popup. [OverlayState](../crates/rucon-core/src/state/overlay.rs) determines visibility. The store applies window and hotkey changes.

| Input | Effect |
|---|---|
| Enter agent select with **Auto-show overlay** enabled | Open the overlay when VALORANT is connected, focused, and in Windowed Fullscreen (or reveal it when focus returns). |
| Enter a live game with **Auto-show overlay** enabled | Open after agent select, or when the score is missing or 0–0. Starting Rucon during an ongoing game with rounds played avoids an automatic popup. |
| Tab out of VALORANT or disconnect | Hide the overlay immediately and release the global shortcut (`Alt+T`) so other apps are unaffected. Tabbing back into VALORANT restores an active overlay and re-registers the shortcut. |
| Press the registered shortcut or click Overlay | Toggle visibility while VALORANT is focused, or arm/disarm the overlay from the desktop header or tray while tabbed out so it appears when focus returns. Closing the popup leaves the main window open. |
| Turn off **Auto-show overlay** | Suppress automatic opening on phase changes. Keep the current popup state, manual button and shortcut. |
| Detect Fullscreen or Windowed | Close the popup and unregister the shortcut. |
| Dismiss the display warning | Hide the banner and reclaim its height. The **Overlay off** indicator and shortcut restrictions remain in effect. The tracker resets dismissal on a display mode change. |
| Detect Windowed Fullscreen | Enable the controls and allow hotkey registration whenever VALORANT is connected and focused. An unknown display mode also permits the overlay. |

While connected, [DisplayModeWatcher](../crates/rucon-riot/src/storage/display_mode.rs) listens for changes to the settings files and rechecks them every three seconds in case an event was missed. If file notifications are unavailable, it checks every 400 ms. The watcher also discovers account folders every 15 seconds, even with a valid shared file. The [focus detector](../crates/rucon-app/src/focus.rs) checks public foreground window metadata (`GetForegroundWindow`, class `VALORANTUnrealWindow` / `UnrealWindow`, title `VALORANT`, and `MonitorFromWindow` so multi-monitor setups center over VALORANT's display) without opening the game process or installing OS hooks, and pauses completely when disconnected. The [hotkey handler](../crates/rucon-app/src/hotkey.rs) tries Alt+T, Alt+R, Alt+Shift+T and F9 in order while VALORANT is connected, focused, and in Windowed Fullscreen. The header shows the active or preferred shortcut label at all times.

While connected, the watcher tracks both the active account’s `<puuid>-*` `GameUserSettings.ini` and the shared `WindowsClient/GameUserSettings.ini`, choosing whichever file VALORANT saved most recently (breaking equal-timestamp ties in favor of the active account’s regional folder, then other folders for that account, then shared settings). Offline, the newest usable settings for the last known account or shared configuration apply. Detection uses saved VALORANT settings (including `LastConfirmedFullscreenMode` when UE omits default `FullscreenMode=0` or leaves a stale `FullscreenMode=1`) and does not inspect the running game’s graphics device.

## Local storage

[`AppPaths::from_env`](../crates/rucon-riot/src/config.rs) places all three cache files under `%LOCALAPPDATA%\Rucon\`. These files may contain player IDs, ranks, party information and match results.

| File | Contents | Retention |
|---|---|---|
| `catalog.json` | Agent names, map names and client version metadata | Reused on startup and refreshed in the background. |
| `matches.json` | Per-player combat summaries and party identifiers shared by multiple players | Up to 500 matches on disk, saved in oldest-first LRU order (legacy maps still load). The service saves after 20 new entries, when the detail queue drains, and on shutdown. |
| `history-<puuid>.json` | Per-account personal post-game scoreboards, including resolved player names, optional account levels and ranks (reads legacy `history.json` as fallback) | Up to 30 entries per account on disk, newest first. A history refresh requests up to 12 recent matches. |
| `settings.json` | Persisted user preferences (`auto_show_overlay`) | Schema version 1, updated atomically on change. |
| `rucon.lock` / `rucon.wake` | Exclusive single-instance OS file lock and sibling loopback wakeup endpoint (`<port>:<nonce>`) | Held for the lifetime of the primary `rucon.exe` process so a second launch focuses the running window. |

The in-memory match cache evicts the least recently used record when full. A pair index counts shared parties across retained matches. Removing a match decrements its counts. Grouping honors conflicting live party IDs even when historical links include a third player. Names, ranks and career records each have a 1,000-entry budget. Personal history checks the local player ID before reusing cached scoreboards.

Career workers share immutable summaries with a background writer. It combines pending changes, marks them saved only after successful replacement and retries on later activity or shutdown. Settings changes also use a background writer that drains the last value on exit. [The storage helper](../crates/rucon-riot/src/storage/mod.rs) reads legacy JSON, writes schema version 1 and caps each file at 16 MiB. It writes a unique sibling file before replacing the destination. If a write fails, the old file remains intact.

The [scoreboard cache](../crates/rucon-riot/src/storage/history_cache.rs) omits unavailable levels and reads missing fields as `None`. Scoreboards saved before 0.4.1 remain readable without a migration or a network refresh.

Set [`RUCON_DIAGNOSTICS=1`](../crates/rucon-riot/src/diagnostics.rs) to log timestamps and event names in the same directory. When `diagnostics.log` reaches 256 KiB, the logger rotates it to `diagnostics.log.1` and starts a fresh file.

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
| [`ports/mod.rs`](../crates/rucon-core/src/ports/mod.rs) | `MatchEvents` (asynchronous or blocking snapshot stream) & `MatchCommands` (non-blocking requests), `Connection`, `DisplayMode`, and `Update`. |
| [`state/mod.rs`](../crates/rucon-core/src/state/mod.rs) | `Tracker` state transitions (`Action::SetTab`, `OpenMatch`, `CloseMatch`, `DismissDisplayWarning`) with snapshot diffing. |
| [`state/overlay.rs`](../crates/rucon-core/src/state/overlay.rs) | Pure `OverlayState` auto-show, Windowed Fullscreen, connection & focus gating, and manual toggle/arming state machine (`OverlayEffect`). |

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
| [`transport/api.rs`](../crates/rucon-riot/src/transport/api.rs) | Object-safe `RiotApi` trait seam and `ApiMatchProvider` enabling offline unit testing of `LiveSession`, `CareerService`, and `MatchHistoryService`. |
| [`transport/client.rs`](../crates/rucon-riot/src/transport/client.rs) | `RiotClient` (`127.0.0.1` self-signed TLS + platform TLS for `pd`/`glz`/`shared`, transparent 400/401 token refresh). |
| [`transport/ws.rs`](../crates/rucon-riot/src/transport/ws.rs) | `LocalWsWatcher` connecting to Riot's local WAMP WebSocket for presence and session updates. |
| [`transport/retry.rs`](../crates/rucon-riot/src/transport/retry.rs) | Shared HTTP 429 `Retry-After` exponential backoff helper (`with_rate_limit_retry`). |
| [`dto/`](../crates/rucon-riot/src/dto/) | Riot payload definitions (`presence`, `live`, `match_data`, `mmr`). |
| [`storage/`](../crates/rucon-riot/src/storage/) | `write_json_atomic`, `Catalog`, `DisplayModeWatcher`, `MatchCacheStorage`, and `HistoryCacheStorage`. |
| [`services/names.rs`](../crates/rucon-riot/src/services/names.rs) | Shared `NameDirectory` deduplicating `/name-service/v2/players` lookups across live matches and match history. |
| [`services/ranks.rs`](../crates/rucon-riot/src/services/ranks.rs) | Shared `RankDirectory` caching `/mmr/v1/players` & single-flight `/content-service/v3/content` (pre-warmed at startup). |
| [`services/careers/`](../crates/rucon-riot/src/services/careers/) | Four workers (`mod.rs`) with priority scheduling (`queue.rs`) and coalesced background saves. |
| [`services/history/`](../crates/rucon-riot/src/services/history/) | Disk-cached personal match history loader and parallel rank lookups (`mod.rs`), plus pure DTO → scoreboard translation (`scoreboard.rs`). |
| [`services/session.rs`](../crates/rucon-riot/src/services/session.rs) | `LiveSession` orchestrator owning `catalog: RwLock<Arc<Catalog>>`, WebSocket updates, background lookups, roster reuse and Deathmatch/Custom handling. |
| [`services/session/live_match.rs`](../crates/rucon-riot/src/services/session/live_match.rs) | `CoreCache` and `glz` pregame / live match fetchers with presence-based invalidation and observer filtering. |
| [`lib.rs`](../crates/rucon-riot/src/lib.rs) | Session supervisor, snapshot deduplication (`Update.game: Arc<Match>`) and `RiotSource::start()` returning `(RiotEvents, RiotCommands, SessionGuard)`. |

### rucon-storage

| Module | Responsibility |
|---|---|
| [`lib.rs`](../crates/rucon-storage/src/lib.rs) | Shared crash-durable atomic file replacement (`sync_data` + Windows `PermissionDenied` / `ERROR_SHARING_VIOLATION` / `ERROR_LOCK_VIOLATION` rename retries) for settings, instance notifications and Riot caches. |

### rucon-app

| Module | Responsibility |
|---|---|
| [`main.rs`](../crates/rucon-app/src/main.rs) | Acquires the single-instance lock, loads settings, starts the Riot session, creates the shared store and opens the main GPUI window. |
| [`focus.rs`](../crates/rucon-app/src/focus.rs) | Safe read-only Windows foreground focus & monitor detection (`VALORANTUnrealWindow` / `UnrealWindow` / `VALORANT` and active `Zed::Window` overlay) with zero process handles or hooks. |
| [`instance.rs`](../crates/rucon-app/src/instance.rs) | Safe `File::try_lock` single-instance guard (`rucon.lock`) with blocking zero-poll loopback wake-to-focus signaling (`rucon.wake`). |
| [`signal.rs`](../crates/rucon-app/src/signal.rs) | Generic single-consumer `EventQueue<T>` future bridging OS callbacks and focus wakes onto GPUI's foreground executor for `tray.rs`, `hotkey.rs`, and `ui/store/mod.rs`. |
| [`settings.rs`](../crates/rucon-app/src/settings.rs) | Atomic schema-1 persistence for `UserSettings` (`settings.json`). |
| [`build.rs`](../crates/rucon-app/build.rs) | Build script for 30 agent portraits (`96×96`), 26 rank emblems (`64×64`), the `32×32` tray icon RGBA asset, and the multi-size Windows icon (`16`/`32`/`48`/`256`) plus `VS_VERSION_INFO` metadata. |
| [`tray.rs`](../crates/rucon-app/src/tray.rs) | `TrayController` owning the Windows system tray icon, context menu (`Open`/`Hide to Tray`, `Overlay`, `Auto-show Overlay`, `Quit Rucon`), and non-blocking async event queue. |
| [`assets/`](../crates/rucon-app/src/assets/) | `OnceLock<Arc<Image>>` binary-searched asset decoders and GPUI vector canvases (`brand_mark`, `radar`, `party_rail`, `external_link`, `close_icon`, `arrow_left`). |
| [`hotkey.rs`](../crates/rucon-app/src/hotkey.rs) | `GlobalHotkey` wrapping Win32 `RegisterHotKey` (`Alt+T` with automatic fallback chain) and non-blocking `set_event_handler` async wakeup. |
| [`ui/theme.rs`](../crates/rucon-app/src/ui/theme.rs) | Semantic color tokens, non-clashing rank & party palettes, and auto-fit window/overlay layout formulas. |
| [`ui/components/`](../crates/rucon-app/src/ui/components/) | Shared primitives & `table_header_bar` / `player_link` (`mod.rs`), styled tooltips & stat acronym glossary (`tooltip.rs`), multi-lane party brackets (`party_rail.rs`), and reusable vertical scrollbar (`scrollbar.rs`). |
| [`ui/store/`](../crates/rucon-app/src/ui/store/mod.rs) | Shared GPUI `AppStore` entity (`mod.rs`), main/overlay window lifecycles (`windows.rs`), and UI integration tests (`tests.rs`). |
| [`ui/window.rs`](../crates/rucon-app/src/ui/window.rs) | `TrackerWindow` main view observing `AppStore`, display-mode advice banner, Escape-to-close scoreboard, and DPI-clamped auto-height sizing. |
| [`ui/overlay.rs`](../crates/rucon-app/src/ui/overlay.rs) | `OverlayWindow` borderless always-on-top (`WindowKind::PopUp`, `focus: false`) centered roster overlay, active only while VALORANT is focused and connected. |
| [`ui/views/`](../crates/rucon-app/src/ui/views/) | `header`, `waiting`, `roster` (shared by main window & overlay), and `history/` (`mod`, `list`, `scoreboard`). |
| [`ui/components/player_table.rs`](../crates/rucon-app/src/ui/components/player_table.rs) | Shared identity cells, party brackets and column widths. |

<details>
  <summary>Downloadable architecture diagrams</summary>

The [workspace dependencies](images/architecture.png), [event flow](images/data-flow.png) and [career stats](images/career-pipeline.png) diagrams summarize the current design. The [documentation renderer](../README.md#refresh-the-screenshots) generates them alongside the application screenshots.

</details>
