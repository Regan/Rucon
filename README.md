<div align="center">

<img src="docs/images/banner.png" alt="Rucon, a VALORANT match tracker and overlay for Windows" width="100%" />

[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-f74c00?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GPUI](https://img.shields.io/badge/UI-GPUI%200.3%20(D3D11)-55e6ca?style=flat-square)](https://www.gpui.rs/)
[![Safety](https://img.shields.io/badge/unsafe__code-forbid-2ea043?style=flat-square)](Cargo.toml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-0078d4?style=flat-square&logo=windows&logoColor=white)](#quick-start)

**Rucon shows your teammates during agent select and both teams once the match loads.**<br />
Open the overlay in game or review completed matches in the desktop app.

[Quick start](#quick-start) · [Screenshots](#screenshots) · [Stats](#reading-the-roster) · [Overlay](#overlay) · [Architecture](#architecture) · [Troubleshooting](#troubleshooting)

</div>

## Quick start

Rucon runs on **64-bit Windows**. To build from source, install the current stable Rust toolchain and a Windows linker. Run these commands from the workspace root.

```powershell
cargo build --release --locked -p rucon
.\target\release\rucon.exe
```

Start VALORANT normally and leave Rucon open. When you enter agent select, the **Live** tab fills in automatically. Rucon runs as a standalone Windows application. It uses the Riot Client session for live data and needs no Overwolf installation.

**Upgrading from an earlier build?** Launch `rucon.exe` and update any pinned shortcuts. Rucon builds fresh caches in `%LOCALAPPDATA%\Rucon\` and leaves the previous cache directory untouched. The first match may take longer to populate.

### Preview with sample players

Use either command to explore the interface without joining a match.

```powershell
.\target\release\rucon.exe --select     # Agent select
.\target\release\rucon.exe --preview    # Live match and match history
```

The **Sample data** indicator identifies fictional records. The Riot connection still starts in the background. A real match phase change ends the preview.

## Screenshots

### Live match

![Rucon Live tab with two five-player teams, agent portraits, party brackets and a sample 8–6 score](docs/images/live-match.png)

The colored brackets group players who appear to be in the same party. Hover over a bracket or column heading for details.

<details>
  <summary><b>Agent select</b></summary>
  <p>Rucon shows teammate picks, a lock counter, ranks and recent results. Opponents appear after the match loads.</p>
  <img src="docs/images/agent-select.png" alt="Rucon showing five sample teammates and three locked picks on Ascent" width="100%" />
</details>

## Reading the roster

**Games** tells you how many completed matches contributed to each row. Rucon requests up to **five recent matches per player** in the current queue. A row can appear while more results are loading. Deathmatch, custom games and unrecognized queues use Competitive history. Deathmatch also combines players into one lobby table.

| Column | How to read it |
|---|---|
| Rank, RR and peak | Current competitive tier, rank rating and highest available rank. These come from rank records, independent of the five-game sample. |
| K/D | Total kills divided by total deaths, using one as the denominator when deaths are zero. |
| Win % | Wins divided by completed games in the sample. |
| ACS | Total combat score divided by total rounds. |
| HS % | Head hits divided by all recorded head, body and leg hits. A dash means no hits were recorded. |

Open **Match History** and select a match for the post-game scoreboard, including kills, deaths, assists and average damage per round. **Refresh** checks for recent games. Player and match links open Tracker.gg in your browser. Rucon computes the roster statistics from match records.

## Overlay

Set **Settings → Video → General → Display Mode** in VALORANT to **Windowed Fullscreen**.

| Control | What it does |
|---|---|
| **Overlay** or **Alt+R** | Shows or hides the roster. If the shortcut is taken, Rucon tries **Alt+T**, **Alt+Shift+R**, then **F9**. Check the header for the active shortcut. |
| **Auto** | Opens the overlay during agent select and match loading. Turn it off to open the overlay manually. |
| **×** | Closes the overlay while the desktop app stays open. |

Rucon draws the overlay in a separate, always-on-top Windows window. Detecting **Fullscreen** or **Windowed** closes the overlay and releases the shortcut. Returning to **Windowed Fullscreen** enables both controls again.

## Architecture

[![Rucon desktop, domain and Riot integration crates](docs/images/architecture.png)](docs/architecture.md)

| Workspace directory | Cargo package | Responsibility |
|---|---|---|
| [`crates/rucon-app`](crates/rucon-app) | `rucon` | Builds `rucon.exe`, renders the GPUI windows and embeds portraits and rank icons. |
| [`crates/rucon-core`](crates/rucon-core) | `rucon-core` | Defines match state, stats, party grouping and overlay rules with no external dependencies. |
| [`crates/rucon-riot`](crates/rucon-riot) | `rucon-riot` | Connects to the Riot Client, retrieves match data and maintains the local caches. |

The [architecture guide](docs/architecture.md) traces a match from the client event to the roster and explains background work, cache limits and module ownership.

### Development checks

```powershell
cargo fmt --all -- --check
cargo test --workspace --release --locked
cargo clippy --workspace --all-targets --release --locked -- -D warnings
```

The default suite skips the live connection test. With VALORANT running, you can run it separately with `cargo test -p rucon-riot --release --locked live_probe -- --ignored --nocapture`.

## Troubleshooting

**Why does the window say it is waiting?**

“Waiting for VALORANT” means Rucon is waiting for the client or game. “Waiting for the next match” means the client is connected and no match is active.

**Why does a row show “Hidden player”?**

Rucon can only display a name when the current record contains a resolved Riot ID. Rows with no ID stay hidden.

**Where does Rucon store data?**

The [local cache](docs/architecture.md#local-storage) contains catalog metadata, combat summaries and recent scoreboards under `%LOCALAPPDATA%\Rucon\`. These files can contain player identifiers. Keep them out of bug reports.

## Acknowledgements & Legal

- Built with [GPUI](https://www.gpui.rs/) from the Zed team.
- Agent portraits, rank emblems, and map metadata sourced via [VALORANT-API](https://valorant-api.com).
- *Rucon isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.*
