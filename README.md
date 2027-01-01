<div align="center">

<img src="docs/images/rucon-banner.png" alt="Rucon for VALORANT on Windows. Alt+T is the default overlay shortcut." width="100%" />

<h1>Rucon · VALORANT match tracker and overlay</h1>

[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-f74c00?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GPUI](https://img.shields.io/badge/UI-GPUI%200.3%20(D3D11)-55e6ca?style=flat-square)](https://www.gpui.rs/)
[![Safety](https://img.shields.io/badge/unsafe__code-forbid-2ea043?style=flat-square)](Cargo.toml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-0078d4?style=flat-square&logo=windows&logoColor=white)](#quick-start)

**[Download rucon.exe for Windows x64](https://github.com/Regan/Rucon/releases/latest/download/rucon.exe)** · [ZIP](https://github.com/Regan/Rucon/releases/latest/download/Rucon-windows-x64.zip) · [All releases](https://github.com/Regan/Rucon/releases)

**See your teammates’ account levels, ranks and recent stats in VALORANT agent select, then compare both teams when the match loads.**<br />
Rucon tracks your lobby automatically and shows the same roster in the desktop app and in-game overlay. It runs on Windows without Overwolf.

[Quick start](#quick-start) · [Screenshots](#screenshots) · [Stats](#reading-the-roster) · [Match history](#match-history) · [Overlay](#overlay) · [Architecture](#architecture) · [Development](#development) · [Troubleshooting](#troubleshooting)

</div>

## Quick start

### Download and play

You need a **Windows x64 PC** with VALORANT installed. The download contains a ready-to-run app. You can skip Rust, Git and the command line.

1. [Download rucon.exe](https://github.com/Regan/Rucon/releases/latest/download/rucon.exe) and save it in a folder you want to keep.
2. Double-click **rucon.exe** and leave the **Live** tab open.
3. Start VALORANT, sign in as usual and join a match. Rucon detects your Riot Client session automatically.

### Your first match

| VALORANT phase | What appears in Rucon |
|---|---|
| In menus | “Waiting for the next match” until agent select begins. |
| Agent select | Your team’s agent picks, lock count, available Riot IDs, account levels, ranks and recent stats. |
| Live match | Both teams, agent portraits and the current score when available. Deathmatch uses one lobby table. |

To see the roster over the game, set VALORANT to **Windowed Fullscreen**. Look at the **Overlay** button for your shortcut. Rucon tries **Alt+T** first, then **Alt+R**, **Alt+Shift+T**, and **F9**.

Release builds check GitHub for updates at startup. Click **Update & restart** in the header to download the latest stable release, verify its SHA-256 checksum and restart. The previous executable is kept as `rucon.exe.rucon-backup`. If the check fails or the folder is read-only, close Rucon and replace the old `rucon.exe` with the [latest copy](https://github.com/Regan/Rucon/releases/latest/download/rucon.exe). Your [local match history](docs/architecture.md#local-storage) lives in a separate folder.

## Screenshots

Rucon renders these screenshots using the same desktop and overlay views you see in the app. The players and results are fictional. The examples show the default **Alt+T** shortcut.

### VALORANT live match

![Live VALORANT roster with account levels below player names, agent portraits, ranks and an 8–6 score](docs/images/live-match.png)

Colored brackets mark likely parties based on current party information and past matches. Hover over a bracket or column heading for details.

<details>
  <summary><b>VALORANT agent select</b></summary>
  <p>Rucon shows teammate picks, a lock counter, account levels, ranks and recent results. Opponents appear after the match loads.</p>
  <img src="docs/images/agent-select.png" alt="VALORANT agent select on Ascent with five sample teammates and three locked picks" width="100%" />
</details>

<details>
  <summary><b>Waiting for the next match</b></summary>
  <img src="docs/images/waiting.png" alt="Rucon connected to VALORANT in the menus, waiting for the next match" width="100%" />
</details>

## Reading the roster

**Account level** appears below the player’s name in the desktop app and overlay. In the screenshot, Northstar is **Level 214** and has a Competitive rank of **Diamond 2**. Level tracks overall account progression. Rank and RR describe Competitive standing.

Rucon calculates each player’s stats locally from **up to five recent VALORANT matches** in the current queue. In Swiftplay, for example, the roster shows each player’s recent Swiftplay results alongside their Competitive rank. Deathmatch, custom games and unknown queues fall back to Competitive. Team Deathmatch uses its own queue.

The sample can be smaller while results load or if a player has fewer eligible matches. Rucon skips games with zero rounds and uses totals across the sample for K/D, ACS and HS %.

| Column | How to read it |
|---|---|
| Rank, RR and peak | Current VALORANT Competitive rank, Rank Rating and highest available rank. These come from separate rank records, even in other queues. |
| K/D | Total kills divided by total deaths, using one as the denominator when deaths are zero. |
| Win % | Wins divided by completed games in the sample. |
| ACS | Average combat score, calculated as total combat score divided by total rounds. |
| HS % | Head hits divided by all recorded head, body and leg hits. A dash means no hits were recorded. |

## Match history

Open **Match History** to see up to 10 matches at a time. When more matches are available, use the mouse wheel or drag the scrollbar on the right to see older results. **Refresh** checks up to 12 of your most recent matches across queues. Rucon keeps up to 30 scoreboards [on disk](docs/architecture.md#local-storage). If a refresh fails, the available cards stay open. Use **Refresh** to try again.

For Competitive matches, look under the score for your **RR change**. Green **+18 RR** means you gained 18 points. Red **-14 RR** means you lost 14. Rucon shows **0 RR** when your rating stayed the same and leaves the change blank if VALORANT has no result for that match. Rucon keeps the rank recorded for that match. The RR beside it is your current rating and only appears when the ranks match.

Click a match to see kills, deaths, assists and average damage per round. The scoreboard shows the account level recorded for that match when available. It can differ from the player’s current level. Click **Back** to return to the same place in the list.

<details>
  <summary><b>Recent matches</b></summary>
  <img src="docs/images/history.png" alt="Ten recent Competitive matches with RR gains and losses under each score" width="100%" />
</details>

<details>
  <summary><b>Match History scoreboard</b></summary>
  <img src="docs/images/scoreboard.png" alt="Completed Ascent match showing account levels and post-game stats for both teams" width="100%" />
</details>

Rucon uses your local Riot Client session to detect the match and retrieves rosters, ranks and match records from [VALORANT services](docs/architecture.md#data-sources). Tracker.gg is optional. It opens in your browser when you click a player or match link.

## Overlay

In VALORANT, open **Settings → Video → General** and set **Display Mode** to **Windowed Fullscreen**. The overlay shows the same roster as the desktop app.

| Control | What it does |
|---|---|
| **Overlay** or **Alt+T** | Shows or hides the roster. If the shortcut is taken, Rucon tries **Alt+R**, **Alt+Shift+T**, then **F9**. Check the header for the active shortcut. |
| **Auto-show overlay** | The switch starts on. Rucon opens the overlay during agent select and match loading. Turn it off to open the overlay manually with the button or shortcut. |
| **×** | Closes the overlay while the desktop app stays open. |

Rucon draws the overlay in a separate, always-on-top Windows window that displays only while VALORANT is connected, focused, and set to **Windowed Fullscreen**. Tabbing out of VALORANT, closing the game, or detecting **Fullscreen** or **Windowed** hides the overlay and releases the global shortcut (`Alt+T`) so other apps are unaffected. Returning to VALORANT restores both controls automatically; clicking **Overlay** in the desktop header or tray while tabbed out arms or disarms it for when you switch back.

Closing the main window minimizes Rucon to the **Windows system tray** so the overlay and hotkey stay ready in the background. Click the tray icon to reopen the window, or right-click it to toggle the overlay, switch **Auto-show Overlay**, or choose **Quit Rucon**.

![Rucon overlay showing both teams, account levels below player names and the active shortcut at the top right](docs/images/overlay.png)

## Architecture

Background workers load VALORANT data while the desktop window and overlay display the latest available roster. Both views share one session and one set of caches.

| Workspace directory | Cargo package | Responsibility |
|---|---|---|
| [`crates/rucon-app`](crates/rucon-app) | `rucon` | Builds `rucon.exe`, renders the GPUI windows and embeds portraits and rank icons. |
| [`crates/rucon-core`](crates/rucon-core) | `rucon-core` | Defines match state, stats, party grouping and overlay rules with no external dependencies. |
| [`crates/rucon-riot`](crates/rucon-riot) | `rucon-riot` | Connects to the Riot Client, retrieves match data and maintains the local caches. |
| [`crates/rucon-storage`](crates/rucon-storage) | `rucon-storage` | Saves settings and caches through a shared file replacement helper. |

The [architecture guide](docs/architecture.md) covers [live updates](docs/architecture.md#live-updates), [career stats](docs/architecture.md#career-stats), [shared requests](docs/architecture.md#shared-match-requests) and [module ownership](docs/architecture.md#module-index).

## Development

### Build from source

Rucon uses Rust and GPUI. Install stable Rust and a Windows linker, then run these commands from the folder containing the workspace [Cargo.toml](Cargo.toml).

```powershell
cargo build --release --locked -p rucon
.\target\release\rucon.exe
```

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
cargo clippy --workspace --all-targets --locked -- -D warnings
$env:RUSTDOCFLAGS = "-D warnings"; cargo doc --workspace --no-deps --locked
cargo test --workspace --locked
cargo bench --locked -p rucon-core --bench tracker
cargo bench --locked -p rucon-riot --bench cache
cargo bench --locked -p rucon-riot --bench decode
```

The [CI workflow](.github/workflows/ci.yml) checks the Windows build and tests, and runs `cargo audit` on the lockfile. Performance checks use synthetic records and exclude network requests, GPU rendering and disk access.

The default suite skips the live connection test. With VALORANT running, you can run it separately with `cargo test -p rucon-riot --release --locked live_probe -- --ignored --nocapture`.

### Refresh the screenshots

On Windows, run the [documentation renderer](crates/rucon-app/src/ui/store/tests/screenshots.rs) from the workspace root. It uses hidden GPUI windows with sample data. It runs without a Riot session and leaves global shortcuts alone.

```powershell
cargo test --locked -p rucon render_documentation -- --ignored --test-threads=1
```

Review the PNGs in `target/docs-images` before copying them into `docs/images`. The [banner](crates/rucon-app/src/ui/store/tests/screenshots/artwork.rs) uses the app icon, waiting-screen radar and preferred shortcut from the current build.

### Publishing a release

Set the workspace version in [Cargo.toml](Cargo.toml), update `Cargo.lock` and commit both to `main`. Tag the release commit with the same version prefixed by `v` (for example, `v0.4.0`) and push the tag to GitHub.

[GitHub Actions](.github/workflows/ci.yml) checks the tag against the desktop package version. After the Windows checks and dependency audit pass, it publishes `rucon.exe`, an optional `Rucon-windows-x64.zip` containing the same executable, and a SHA-256 checksum for each download. The download links above always point to the latest release.

## Troubleshooting

**I downloaded a folder full of code. Where is the app?**

Open the [latest release](https://github.com/Regan/Rucon/releases/latest) and expand **Assets**. Choose **rucon.exe** and double-click it when the download finishes. The green **Code** button downloads the source files.

### Why is the overlay missing?

Check the top right of the desktop window. You can keep the live roster open in all three cases.

| What you see | What to do |
|---|---|
| **Auto-show overlay** switched off | Click **Overlay** or use the shortcut shown on the button. Turn the switch on to open the roster automatically at the next agent select or match loading screen. |
| **Overlay** and **Auto-show overlay** dimmed with an amber banner | VALORANT is running in **Fullscreen** or **Windowed**. In **Settings → Video → General**, set **Display Mode** to **Windowed Fullscreen**. Rucon detects the change and re-enables the controls automatically. |
| VALORANT tabbed out or closed | The overlay stays hidden while VALORANT does not have focus. Click **Overlay** in the header or tray to arm it for when you switch back. |

Click **×** at the right end of the amber banner to dismiss the warning. The overlay controls stay disabled until VALORANT switches back to **Windowed Fullscreen**. Changing tabs or joining a match keeps the banner dismissed; it returns if the display mode changes again or you restart Rucon.

<details>
  <summary><b>Auto-show switched off · manual controls available</b></summary>
  <img src="docs/images/overlay-manual.png" alt="Manual overlay button and shortcut available with Auto-show overlay switched off" width="100%" />
</details>

<details>
  <summary><b>Overlay disabled · Fullscreen</b></summary>
  <img src="docs/images/overlay-fullscreen.png" alt="Agent select with dimmed overlay controls and a dismissible Fullscreen warning" width="100%" />
</details>

<details>
  <summary><b>Overlay disabled · Windowed</b></summary>
  <img src="docs/images/overlay-windowed.png" alt="Live roster with dimmed overlay controls and a dismissible Windowed mode warning" width="100%" />
</details>

### Other questions

**Why does Cargo say “package ID specification … did not match any packages” and exit with code 101?**

A saved run configuration can retain an old package name after a rename. The [app manifest](crates/rucon-app/Cargo.toml) names both the package and binary `rucon`. Check both `--package` and `--bin` in the [RustRover configuration](#running-from-rustrover). The folder name can stay as it is.

**Why does the window say it is waiting?**

“Waiting for VALORANT” means Rucon is waiting for the client or game. “Waiting for the next match” means the client is connected and no match is active.

**Why does a row show “Hidden player”?**

When a player’s name is hidden, the live roster and overlay show “Hidden player” and omit the profile link. Their available stats can still appear.

**Why is a player’s level missing?**

Rucon leaves the level off when VALORANT marks it hidden or supplies no positive value. Scoreboards cached before version 0.4.1 still open, but they have no saved levels.

**Why does a player have a rank but no stats?**

Rank and match history load separately. Rucon can show a partial sample while it retries missing records. If Rucon reports no recent matches, it found no eligible results for the displayed queue. “Career unavailable” means Rucon could not retrieve the data. A partial sample can still appear if some records are unavailable.

**Where does Rucon store data?**

The [local cache](docs/architecture.md#local-storage) contains catalog metadata, combat summaries and recent scoreboards under `%LOCALAPPDATA%\Rucon\`. These files can contain player identifiers. Keep them out of bug reports.

**How can I diagnose repeated connection or cache errors?**

Set `$env:RUCON_DIAGNOSTICS = "1"` in PowerShell before launching Rucon. This enables a small log at `%LOCALAPPDATA%\Rucon\diagnostics.log` with timestamps and event names. Logging is off by default. To disable it in that shell, run `Remove-Item Env:RUCON_DIAGNOSTICS` before the next launch.

## Acknowledgements & Legal

- Built with [GPUI](https://www.gpui.rs/) from the Zed team.
- VALORANT agent portraits, rank emblems and map metadata sourced via [VALORANT-API](https://valorant-api.com).
- Rucon's source code is licensed under the [MIT License](LICENSE). VALORANT art assets (agent portraits and rank emblems) remain the property of Riot Games.
- *Rucon isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.*
