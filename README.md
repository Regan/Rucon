<div align="center">

<img src="docs/images/banner.png" alt="Rucon, a VALORANT match tracker and overlay for Windows" width="100%" />

<h1>Rucon · VALORANT match tracker and overlay</h1>

[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-f74c00?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GPUI](https://img.shields.io/badge/UI-GPUI%200.3%20(D3D11)-55e6ca?style=flat-square)](https://www.gpui.rs/)
[![Safety](https://img.shields.io/badge/unsafe__code-forbid-2ea043?style=flat-square)](Cargo.toml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-0078d4?style=flat-square&logo=windows&logoColor=white)](#quick-start)

**See your teammates’ ranks and recent stats in VALORANT agent select, then compare both teams when the match loads.**<br />
Rucon tracks your lobby automatically and shows the same roster in the desktop app and in-game overlay. Built with Rust and GPUI for Windows. No Overwolf required.

[Quick start](#quick-start) · [Screenshots](#screenshots) · [Stats](#reading-the-roster) · [Match history](#match-history) · [Overlay](#overlay) · [Architecture](#architecture) · [Development](#development) · [Troubleshooting](#troubleshooting)

</div>

## Quick start

On **64-bit Windows**, install stable Rust and a Windows linker. Open PowerShell in the folder containing the workspace [Cargo.toml](Cargo.toml), then build and launch the release executable.

```powershell
cargo build --release --locked -p rucon
.\target\release\rucon.exe
```

Start VALORANT and leave Rucon open on **Live**. You can launch either app first. Rucon connects to your Riot Client session automatically.

| VALORANT phase | What appears in Rucon |
|---|---|
| In menus | “Waiting for the next match” until agent select begins. |
| Agent select | Your team’s agent picks, lock count, available Riot IDs, ranks and recent stats. |
| Live match | Both teams, agent portraits and the current score when available. Deathmatch uses one lobby table. |

For the [in-game overlay](#overlay), set VALORANT to **Windowed Fullscreen**. **Alt+R** toggles the roster by default.

## Screenshots

These screenshots use fictional player data from an earlier build. The current app displays the live connection status in the header.

### VALORANT live match

![Rucon Live tab with two five-player teams, agent portraits, party brackets and a sample 8–6 score](docs/images/live-match.png)

Colored brackets mark likely parties based on current party information and past matches. Hover over a bracket or column heading for details.

<details>
  <summary><b>VALORANT agent select</b></summary>
  <p>Rucon shows teammate picks, a lock counter, ranks and recent results. Opponents appear after the match loads.</p>
  <img src="docs/images/agent-select.png" alt="VALORANT agent select on Ascent with five sample teammates and three locked picks" width="100%" />
</details>

## Reading the roster

Rucon calculates each player’s stats locally from **up to five recent VALORANT matches** in the current queue. In Swiftplay, for example, the roster shows each player’s recent Swiftplay results alongside their Competitive rank. Deathmatch, custom games and unknown queues fall back to Competitive. Team Deathmatch uses its own queue.

**Games** counts the matches that contributed to the row. It can increase as results arrive. Rucon skips games with zero rounds and uses totals across the sample for K/D, ACS and HS %.

| Column | How to read it |
|---|---|
| Rank, RR and peak | Current VALORANT Competitive rank, Rank Rating and highest available rank. These come from separate rank records, even in other queues. |
| K/D | Total kills divided by total deaths, using one as the denominator when deaths are zero. |
| Win % | Wins divided by completed games in the sample. |
| ACS | Average combat score, calculated as total combat score divided by total rounds. |
| HS % | Head hits divided by all recorded head, body and leg hits. A dash means no hits were recorded. |

## Match history

Open **Match History** and select a VALORANT match to see its scoreboard, including kills, deaths, assists and average damage per round. **Refresh** checks up to 12 of your most recent matches across queues. Rucon keeps up to 30 scoreboards [on disk](docs/architecture.md#local-storage).

Rucon uses your local Riot Client session to detect the match and retrieves rosters, ranks and match records from [VALORANT services](docs/architecture.md#data-sources). Tracker.gg is optional. It opens in your browser when you click a player or match link.

## Overlay

In VALORANT, open **Settings → Video → General** and set **Display Mode** to **Windowed Fullscreen**. The overlay shows the same roster as the desktop app.

| Control | What it does |
|---|---|
| **Overlay** or **Alt+R** | Shows or hides the roster. If the shortcut is taken, Rucon tries **Alt+T**, **Alt+Shift+R**, then **F9**. Check the header for the active shortcut. |
| **Auto** | Enabled by default. Opens the overlay during agent select and match loading. Turn it off to open the overlay manually. |
| **×** | Closes the overlay while the desktop app stays open. |

Rucon draws the overlay in a separate, always-on-top Windows window. Detecting **Fullscreen** or **Windowed** closes the overlay and releases the shortcut. Returning to **Windowed Fullscreen** enables both controls again.

## Architecture

Background workers load VALORANT data while the desktop window and overlay display the latest available roster. Both views share one session and one set of caches.

| Workspace directory | Cargo package | Responsibility |
|---|---|---|
| [`crates/rucon-app`](crates/rucon-app) | `rucon` | Builds `rucon.exe`, renders the GPUI windows and embeds portraits and rank icons. |
| [`crates/rucon-core`](crates/rucon-core) | `rucon-core` | Defines match state, stats, party grouping and overlay rules with no external dependencies. |
| [`crates/rucon-riot`](crates/rucon-riot) | `rucon-riot` | Connects to the Riot Client, retrieves match data and maintains the local caches. |

The [architecture guide](docs/architecture.md) covers [live updates](docs/architecture.md#live-updates), [career stats](docs/architecture.md#career-stats), [shared requests](docs/architecture.md#shared-match-requests) and [module ownership](docs/architecture.md#module-index).

## Development

### Running from RustRover

Open the folder containing the workspace [Cargo.toml](Cargo.toml). In **Run → Edit Configurations**, create or edit a **Cargo** configuration with these settings.

| Field | Value |
|---|---|
| Name | `Run rucon` |
| Command | `run --package rucon --bin rucon` |
| Working directory | `$PROJECT_DIR$` |

RustRover supplies the `cargo` prefix. The equivalent PowerShell command is `cargo run --package rucon --bin rucon`. Both use the debug build by default. For regular play, use the [release build](#quick-start).

### Development checks

```powershell
cargo fmt --all -- --check
cargo test --workspace --release --locked
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo bench --locked -p rucon-core --bench tracker
cargo bench --locked -p rucon-riot --bench cache
```

The [CI workflow](.github/workflows/ci.yml) checks the Windows build and tests, and runs `cargo audit` on the lockfile. Performance checks use synthetic records and exclude network requests, GPU rendering and disk access.

The default suite skips the live connection test. With VALORANT running, you can run it separately with `cargo test -p rucon-riot --release --locked live_probe -- --ignored --nocapture`.

## Troubleshooting

**Why does Cargo say “package ID specification … did not match any packages” and exit with code 101?**

A saved run configuration can retain an old package name after a rename. The [app manifest](crates/rucon-app/Cargo.toml) names both the package and binary `rucon`. Check both `--package` and `--bin` in the [RustRover configuration](#running-from-rustrover). The folder name can stay as it is.

**Why does the window say it is waiting?**

“Waiting for VALORANT” means Rucon is waiting for the client or game. “Waiting for the next match” means the client is connected and no match is active.

**Why does a row show “Hidden player”?**

Rucon hides flagged names by default. **Reveal** can display a Riot ID already available in the roster. A hidden row without a resolved ID stays hidden.

**Why does a player have a rank but no stats?**

Rank and match history load separately. If Rucon reports no recent matches, it found no eligible results for the displayed queue. “Career unavailable” means Rucon could not retrieve the data. A partial sample can still appear if some records are unavailable.

**Where does Rucon store data?**

The [local cache](docs/architecture.md#local-storage) contains catalog metadata, combat summaries and recent scoreboards under `%LOCALAPPDATA%\Rucon\`. These files can contain player identifiers. Keep them out of bug reports.

**How can I diagnose repeated connection or cache errors?**

Set `$env:RUCON_DIAGNOSTICS = "1"` in PowerShell before launching Rucon. This enables a small log at `%LOCALAPPDATA%\Rucon\diagnostics.log` with timestamps and event names. Logging is off by default. To disable it in that shell, run `Remove-Item Env:RUCON_DIAGNOSTICS` before the next launch.

## Acknowledgements & Legal

- Built with [GPUI](https://www.gpui.rs/) from the Zed team.
- VALORANT agent portraits, rank emblems and map metadata sourced via [VALORANT-API](https://valorant-api.com).
- *Rucon isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.*
