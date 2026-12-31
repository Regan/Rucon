//! Render documentation through the same GPUI views as the desktop application.
//! Only fictional inputs are supplied. No Riot session, tray, keyboard registration or live data.
mod artwork;

use super::{NoCommands, fixture_store};
use crate::{
    hotkey::GlobalHotkey,
    ui::{TrackerWindow, overlay::OverlayWindow, theme::layout},
};
use gpui::{
    AnyWindowHandle, AppContext, AsyncApp, Bounds, QuitMode, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, px, size,
};
use rucon_core::{
    Action, Career, Connection, DisplayMode, HistoryEntry, HistoryState, Match, Mode, Outcome,
    OverlayState, Phase, Player, RankTier, RiotId, ScoreboardPlayer, Stats, Tab, Tracker, Update,
};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn roster(phase: Phase) -> Match {
    let data = [
        ("Northstar#042", "Jett", 19, 62, 21, 1.27, 60, 246, 27),
        ("Tidal#WAVE", "Omen", 20, 14, 22, 1.09, 60, 214, 25),
        ("Apricot#003", "Killjoy", 18, 87, 20, 0.96, 40, 190, 17),
        ("PaperKite#INK", "Sova", 19, 41, 21, 1.18, 80, 229, 23),
        ("EchoBloom#VLT", "Sage", 18, 56, 19, 0.89, 40, 183, 19),
        ("Daybreak#SUN", "Raze", 20, 73, 22, 1.27, 60, 255, 22),
        ("Juniper#007", "Clove", 19, 45, 21, 1.05, 40, 219, 26),
        ("Halflight#DUSK", "Cypher", 18, 88, 20, 0.94, 60, 186, 19),
        ("Frostline#ICE", "Fade", 19, 22, 20, 1.12, 60, 221, 21),
        ("Orbital#MOON", "Reyna", 20, 37, 23, 1.24, 80, 242, 32),
    ];
    let select = phase == Phase::Select;
    let players = data
        .into_iter()
        .take(if select { 5 } else { 10 })
        .enumerate()
        .map(
            |(i, (name, agent, rank, rr, peak, kd, win, acs, hs))| Player {
                puuid: format!("example-{i}"),
                riot_id: if i == 7 { None } else { RiotId::parse(name) },
                account_level: [
                    Some(214),
                    Some(86),
                    Some(347),
                    Some(128),
                    Some(59),
                    Some(421),
                    Some(173),
                    None,
                    Some(301),
                    Some(112),
                ][i],
                agent: if select && i == 4 {
                    String::new()
                } else {
                    agent.to_owned()
                },
                local: i == 0,
                teammate: i < 5,
                locked: !select || i < 3,
                hidden: i == 7,
                name_unavailable: false,
                party: match i {
                    0 | 1 => Some(1),
                    5 | 6 => Some(2),
                    _ => None,
                },
                rank: RankTier::from_tier(rank),
                rr: Some(rr),
                peak: RankTier::from_tier(peak),
                stats: Stats::Ready(Career {
                    games: 5,
                    kd,
                    win,
                    acs,
                    hs: Some(hs),
                }),
            },
        )
        .collect();

    Match {
        phase,
        mode: Mode::Competitive,
        map: "Ascent".into(),
        score: (!select).then_some([8, 6]),
        players,
    }
}

fn scoreboard() -> Vec<ScoreboardPlayer> {
    roster(Phase::Live)
        .players
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            let [kills, deaths, assists, acs, hs, adr] = [
                [23, 16, 4, 286, 27, 181],
                [19, 15, 5, 240, 20, 148],
                [17, 13, 6, 214, 25, 143],
                [15, 17, 8, 196, 24, 127],
                [12, 12, 11, 159, 18, 112],
                [22, 19, 3, 274, 21, 167],
                [17, 17, 7, 232, 32, 147],
                [14, 16, 2, 195, 24, 122],
                [11, 18, 5, 159, 20, 102],
                [9, 16, 2, 121, 30, 89],
            ][idx];
            ScoreboardPlayer {
                puuid: p.puuid.clone(),
                riot_id: if p.hidden {
                    RiotId::parse("Halflight#DUSK")
                } else {
                    p.riot_id.clone()
                },
                local: p.local,
                teammate: p.teammate,
                agent: p.agent.clone(),
                rank: p.rank,
                rr: p.rr,
                party: p.party,
                account_level: p.account_level,
                kills,
                deaths,
                assists,
                acs,
                hs: Some(hs as u8),
                adr,
            }
        })
        .collect()
}

fn history() -> HistoryState {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut entries: Vec<Arc<HistoryEntry>> = [
        ("Ascent", "Jett", 13, 8, 23, 16, 4, 286, 27, 21),
        ("Bind", "Sova", 10, 13, 16, 18, 7, 193, 23, 75),
        ("Haven", "Jett", 13, 11, 26, 15, 5, 291, 32, 130),
        ("Lotus", "Omen", 13, 7, 15, 11, 9, 222, 21, 450),
        ("Pearl", "Jett", 11, 13, 20, 19, 2, 239, 29, 1470),
        ("Split", "Sage", 9, 13, 12, 16, 10, 164, 18, 1530),
        ("Icebox", "Sova", 13, 6, 19, 11, 8, 253, 25, 1590),
        ("Sunset", "Omen", 13, 9, 18, 15, 4, 219, 23, 3020),
        ("Abyss", "Jett", 13, 10, 22, 16, 6, 263, 31, 3080),
        ("Corrode", "Jett", 8, 13, 14, 17, 3, 196, 24, 4430),
        ("Ascent", "Jett", 13, 8, 23, 16, 4, 286, 27, 4630),
        ("Haven", "Jett", 13, 11, 26, 15, 5, 291, 32, 5000),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (map, agent, a, b, k, d, h, acs, hs, mins))| {
        HistoryEntry {
            match_id: i.to_string(),
            map: map.into(),
            outcome: if a > b { Outcome::Win } else { Outcome::Loss },
            mode: Mode::Competitive,
            score: [a, b],
            local_agent: agent.into(),
            local_kda: [k, d, h],
            local_acs: acs,
            local_hs: Some(hs),
            local_rank: RankTier::from_tier(19),
            local_rr: Some(62),
            local_rr_change: Some([18, -14, 21, 16, -13, -19, 20, 17, 22, -15, 18, 21][i]),
            started_ms: now - mins * 60000,
            ..Default::default()
        }
        .into()
    })
    .collect();
    Arc::make_mut(&mut entries[0]).players = scoreboard();
    HistoryState::Ready(entries)
}

#[derive(Clone, Copy)]
enum Screen {
    Live,
    Select,
    Overlay,
    Manual,
    Fullscreen,
    Windowed,
    History,
    Scoreboard,
    Waiting,
}

impl Screen {
    fn name(self) -> &'static str {
        match self {
            Self::Live => "live-match",
            Self::Select => "agent-select",
            Self::Overlay => "overlay",
            Self::Manual => "overlay-manual",
            Self::Fullscreen => "overlay-fullscreen",
            Self::Windowed => "overlay-windowed",
            Self::History => "history",
            Self::Scoreboard => "scoreboard",
            Self::Waiting => "waiting",
        }
    }

    fn state(self) -> (Tracker, OverlayState) {
        let mut tracker = Tracker::default();
        let game = match self {
            Self::History | Self::Scoreboard | Self::Waiting => Match::default(),
            Self::Select | Self::Fullscreen => roster(Phase::Select),
            _ => roster(Phase::Live),
        };
        let display_mode = match self {
            Self::Fullscreen => DisplayMode::Fullscreen,
            Self::Windowed => DisplayMode::Windowed,
            _ => DisplayMode::WindowedFullscreen,
        };
        let mut overlay = OverlayState::with_auto_enabled(!matches!(self, Self::Manual));
        overlay.on_connection(true);
        overlay.on_display_mode(display_mode);
        overlay.on_game_focus(true);
        if game.phase == Phase::Live {
            overlay.on_game_update(Phase::Select, None);
        }
        overlay.on_game_update(game.phase, game.score);
        let in_history = matches!(self, Self::History | Self::Scoreboard);
        tracker.receive(Update {
            game: game.into(),
            connection: Connection::Connected,
            display_mode,
            history: if in_history {
                history()
            } else {
                HistoryState::Idle
            }
            .into(),
        });
        if in_history {
            tracker.dispatch(Action::SetTab(Tab::History));
        }
        if matches!(self, Self::Scoreboard) {
            tracker.dispatch(Action::OpenMatch("0".into()));
        }
        (tracker, overlay)
    }
}

#[test]
#[ignore = "Runs the native Windows renderer and writes documentation images"]
fn render_documentation() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let output = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/docs-images");
                std::fs::create_dir_all(&output).unwrap();
                for screen in [
                    Screen::Live,
                    Screen::Select,
                    Screen::Overlay,
                    Screen::History,
                    Screen::Scoreboard,
                    Screen::Manual,
                    Screen::Fullscreen,
                    Screen::Windowed,
                    Screen::Waiting,
                ] {
                    let (tracker, overlay) = screen.state();
                    let popup = matches!(screen, Screen::Overlay);
                    if popup {
                        assert!(overlay.visible());
                    }
                    let (width, height) = if popup {
                        layout::overlay_size(&tracker)
                    } else {
                        (layout::WINDOW_WIDTH, layout::window_height(&tracker))
                    };
                    let open = cx.update(|cx| {
                        let store = cx.new(|_| {
                            let mut state = fixture_store(NoCommands, !popup, false);
                            state.tracker = tracker;
                            state.overlay = overlay;
                            // Use the preferred label without claiming a system-wide shortcut.
                            state.hotkey = GlobalHotkey::new();
                            assert!(state.hotkey_label().is_some());
                            state
                        });
                        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
                        let options = WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            titlebar: None,
                            show: false,
                            focus: false,
                            ..Default::default()
                        };
                        if popup {
                            let task = cx.open_window(
                                WindowOptions {
                                    kind: WindowKind::PopUp,
                                    window_background: WindowBackgroundAppearance::Transparent,
                                    ..options
                                },
                                move |window, cx| {
                                    cx.new(|cx| OverlayWindow::new(store, window, cx))
                                },
                            );
                            cx.spawn(async move |_| AnyWindowHandle::from(task.await.unwrap()))
                        } else {
                            let task = cx.open_window(options, move |window, cx| {
                                cx.new(|cx| TrackerWindow::new(store, height as u32, window, cx))
                            });
                            cx.spawn(async move |_| AnyWindowHandle::from(task.await.unwrap()))
                        }
                    });
                    let handle = open.await;
                    capture(
                        cx,
                        handle,
                        width,
                        height,
                        &output.join(format!("{}.png", screen.name())),
                    )
                    .await;
                }
                artwork::render(cx, &output).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

async fn capture(cx: &mut AsyncApp, handle: AnyWindowHandle, width: f32, height: f32, path: &Path) {
    cx.update_window(handle, |_, win, _| win.resize(size(px(width), px(height))))
        .unwrap();
    // Allow the native text and image caches to settle before reading back the GPU surface.
    for _ in 0..4 {
        cx.background_executor()
            .timer(Duration::from_millis(165))
            .await;
        cx.update_window(handle, |_, win, cx| {
            // GPUI initializes a hidden window's hover state from the system pointer.
            // Send only this view a pointer move outside its content before drawing.
            let _ = win.dispatch_event(
                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: gpui::point(px(-1.), px(-1.)),
                    pressed_button: None,
                    modifiers: Default::default(),
                }),
                cx,
            );
            win.refresh();
            win.draw(cx).clear(cx);
        })
        .unwrap();
    }
    cx.update_window(handle, |_, win, _| {
        let frame = win.render_to_image().unwrap();
        println!(
            "{} ({} x {})",
            path.display(),
            frame.width(),
            frame.height()
        );
        frame.save(path).unwrap();
        win.remove_window();
    })
    .unwrap();
}
