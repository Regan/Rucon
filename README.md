# Ruvealer 0.3

Run **Ruvealer.exe**. This Windows build is a standalone Rust and GPUI application. It does not launch a web browser, require a companion app, read session credentials, monitor the clipboard or capture windows.

## What works

- VALORANT game-log detection for the menu, agent selection, a live match and return to the menu. It reads new lines from `%LOCALAPPDATA%\VALORANT\Saved\Logs\ShooterGame.log`. Map, completed rounds and Swiftplay are displayed when the log gives a recognizable marker.
- **Preview** shows fictional players. Select **Agent select** for teammates only or **Live match** for both teams. **Career** shows recent statistics. Click the mode button to change the filter. A real game phase change closes the preview.
- Thirty agent portraits are embedded in the executable. No runtime image requests are made.
- Local history calculations filter by queue, order newest first, and use at most 20 matches per player. K/D, ACS and HS% use totals. Unlabeled summaries stay separate under Legacy.

## Current limit

Automatic live player names, ranks and online match history are not connected. The game log contains match transitions and round markers, but it does not supply a complete roster. Player data stays unavailable when no real records are present.

## Source and testing

Build with `cargo build --release --locked` and run tests with `cargo test --release --locked`. For log replay, set `RUVEALER_REPLAY` to a completed local match log and run `cargo test --release replay -- --ignored --nocapture`.

The native data model retains support for local JSON test records at `%LOCALAPPDATA%\Ruvealer-match.json` and `%LOCALAPPDATA%\Ruvealer-profiles.json`. The game does not generate these files. See the fixtures in src/feed.rs. No automatic network retrieval or external adapter is included.

Agent artwork © Riot Games, sourced through the public [VALORANT-API agent catalog](https://valorant-api.com/v1/agents?isPlayableCharacter=true). Ruvealer is an independent project and is not endorsed by Riot Games.