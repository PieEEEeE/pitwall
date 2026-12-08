mod f1;
mod model;
mod motogp;
mod ui;

use std::io;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
};
use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::{Notify, watch};

use crate::model::{F1State, MotoGpState};
use crate::ui::{ActiveTab, SplitFocus, UiState};

#[cfg(windows)]
fn init_windows_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleOutputCP(w_code_page_id: u32) -> i32;
        fn SetConsoleCP(w_code_page_id: u32) -> i32;
    }
    const CP_UTF8: u32 = 65001;
    unsafe {
        let _ = SetConsoleOutputCP(CP_UTF8);
        let _ = SetConsoleCP(CP_UTF8);
    }
}

#[cfg(not(windows))]
fn init_windows_console() {}

#[tokio::main]
async fn main() -> Result<()> {
    init_windows_console();
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_cli_help();
        return Ok(());
    }

    if args.iter().any(|a| a == "--snapshot" || a == "--check") {
        return run_snapshot_check().await;
    }

    let initial_tab = match args
        .windows(2)
        .find(|w| w[0] == "--view" || w[0] == "--series")
        .map(|w| w[1].to_lowercase())
        .as_deref()
    {
        Some("motogp") | Some("mgp") => ActiveTab::MotoGp,
        Some("split") | Some("both") => ActiveTab::Split,
        _ => ActiveTab::Formula1,
    };

    if let Err(err) = run_tui(initial_tab).await {
        let _ = restore_terminal();
        eprintln!("\nPitWall encountered an error: {err:#}\nPress Enter to exit...");
        let mut buf = String::new();
        let _ = io::stdin().read_line(&mut buf);
        return Err(err);
    }

    Ok(())
}

fn print_cli_help() {
    println!(
        "pitwall — Official Formula 1 & MotoGP Live Timing TUI\n\
         \n\
         USAGE:\n\
         \tpitwall [OPTIONS]\n\
         \n\
         OPTIONS:\n\
         \t--view <f1|motogp|split>   Initial timing dashboard view (default: f1)\n\
         \t--snapshot, --check        Fetch a live snapshot from both official APIs and print to stdout\n\
         \t-h, --help                 Show this help message"
    );
}

async fn run_snapshot_check() -> Result<()> {
    println!("Fetching official Formula 1 (SignalR Core) and MotoGP (Pulselive) live timing...\n");

    let (f1_res, mgp_res) = tokio::join!(f1::fetch_f1_snapshot(12), motogp::fetch_motogp_snapshot());

    println!("================ FORMULA 1 (OFFICIAL SIGNALR CORE) ================");
    match f1_res {
        Ok(state) => {
            println!(
                "Status:  {} | Endpoint: {}",
                state.connection.label(),
                state.endpoint_info
            );
            println!(
                "Session: {} — {} ({}) [{}]",
                state.session.meeting_name,
                state.session.session_name,
                state.session.circuit_name,
                state.session.session_status
            );
            if let (Some(cur), Some(tot)) = (state.session.current_lap, state.session.total_laps) {
                println!("Laps:    {cur}/{tot} | Track: {}", state.track_status.message);
            }
            if !state.weather.air_temp.is_empty() {
                println!(
                    "Weather: Air {}°C | Track {}°C | Hum {}% | Wind {} m/s",
                    state.weather.air_temp,
                    state.weather.track_temp,
                    state.weather.humidity,
                    state.weather.wind_speed
                );
            }
            println!(
                "Drivers: {} loaded | Race Control msgs: {}",
                state.drivers.len(),
                state.race_control.len()
            );
            for d in state.drivers.iter().take(10) {
                println!(
                    "  P{:<2} #{:<2} {:<3} ({:<18}) | Tyre: {:<12} | Gap: {:<8} | Last: {:<10} | Best: {}",
                    d.position_str,
                    d.racing_number,
                    d.tla,
                    d.team_name.chars().take(18).collect::<String>(),
                    format!(
                        "{} {}",
                        d.tyre_compound,
                        d.tyre_age.map(|a| format!("{a}L")).unwrap_or_default()
                    )
                    .trim(),
                    if d.gap_to_leader.is_empty() { "-" } else { &d.gap_to_leader },
                    if d.last_lap.is_empty() { "-" } else { &d.last_lap },
                    if d.best_lap.is_empty() { "-" } else { &d.best_lap },
                );
            }
        }
        Err(e) => {
            eprintln!("F1 live timing error: {e:#}");
        }
    }

    println!("\n================= MOTOGP (OFFICIAL PULSELIVE API) =================");
    match mgp_res {
        Ok(state) => {
            println!(
                "Status:  {} | Endpoint: {}",
                state.connection.label(),
                state.endpoint_info
            );
            println!(
                "Session: {} — {} {} ({}) [{}]",
                state.session.event_name,
                state.session.category,
                state.session.session_shortname,
                state.session.circuit_name,
                state.session.session_status_name
            );
            println!("Riders:  {} loaded", state.riders.len());
            for r in state.riders.iter().take(10) {
                let pos = if r.pos > 0 {
                    format!("P{:<2}", r.pos)
                } else {
                    "NC ".to_string()
                };
                println!(
                    "  {} #{:<2} {:<14} ({:<8}) | Best: {:<10} | Gap: {:<7} | Laps: {}/{} | {}",
                    pos,
                    r.number,
                    r.short_name,
                    r.bike_name,
                    r.best_lap,
                    if r.pos == 1 { "LEADER" } else { &r.gap_first },
                    r.best_lap_num,
                    r.total_laps,
                    if r.on_pit { "PIT" } else { "TRACK" }
                );
            }
        }
        Err(e) => {
            eprintln!("MotoGP live timing error: {e:#}");
        }
    }

    Ok(())
}

async fn run_tui(initial_tab: ActiveTab) -> Result<()> {
    // Ensure terminal restores cleanly even on panic.
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = restore_terminal();
        original_hook(panic_info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        SetTitle("PitWall — Official F1 & MotoGP Live Timing")
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let (f1_tx, f1_rx) = watch::channel(F1State::default());
    let (mgp_tx, mgp_rx) = watch::channel(MotoGpState::default());
    let f1_refresh = Arc::new(Notify::new());
    let mgp_refresh = Arc::new(Notify::new());

    let f1_handle = tokio::spawn(f1::run_f1_loop(f1_tx, Arc::clone(&f1_refresh)));
    let mgp_handle = tokio::spawn(motogp::run_motogp_loop(mgp_tx, Arc::clone(&mgp_refresh)));

    let mut ui_state = UiState {
        active_tab: initial_tab,
        ..Default::default()
    };

    let run_result = event_loop(
        &mut terminal,
        &mut ui_state,
        f1_rx,
        mgp_rx,
        f1_refresh,
        mgp_refresh,
    )
    .await;

    f1_handle.abort();
    mgp_handle.abort();
    restore_terminal()?;

    run_result
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    ui_state: &mut UiState,
    mut f1_rx: watch::Receiver<F1State>,
    mut mgp_rx: watch::Receiver<MotoGpState>,
    f1_refresh: Arc<Notify>,
    mgp_refresh: Arc<Notify>,
) -> Result<()> {
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));

    loop {
        let f1_snapshot = f1_rx.borrow().clone();
        let mgp_snapshot = mgp_rx.borrow().clone();

        terminal.draw(|frame| {
            ui::render(frame, ui_state, &f1_snapshot, &mgp_snapshot);
        })?;

        tokio::select! {
            _ = tick.tick() => {}
            _ = f1_rx.changed() => {}
            _ = mgp_rx.changed() => {}
            maybe_event = events.next() => {
                match maybe_event {
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Press => {
                        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                            break;
                        }
                        if ui_state.show_help {
                            match key.code {
                                KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => {
                                    ui_state.show_help = false;
                                }
                                _ => {}
                            }
                            continue;
                        }
                        match key.code {
                            KeyCode::Char('q') => break,
                            KeyCode::Char('1') => ui_state.active_tab = ActiveTab::Formula1,
                            KeyCode::Char('2') => ui_state.active_tab = ActiveTab::MotoGp,
                            KeyCode::Char('3') => ui_state.active_tab = ActiveTab::Split,
                            KeyCode::Tab => {
                                if ui_state.active_tab == ActiveTab::Split {
                                    ui_state.split_focus = match ui_state.split_focus {
                                        SplitFocus::Formula1 => SplitFocus::MotoGp,
                                        SplitFocus::MotoGp => SplitFocus::Formula1,
                                    };
                                } else {
                                    ui_state.active_tab = match ui_state.active_tab {
                                        ActiveTab::Formula1 => ActiveTab::MotoGp,
                                        ActiveTab::MotoGp => ActiveTab::Split,
                                        ActiveTab::Split => ActiveTab::Formula1,
                                    };
                                }
                            }
                            KeyCode::Up | KeyCode::Char('k') => {
                                ui_state.move_selection(-1, f1_snapshot.drivers.len(), mgp_snapshot.riders.len());
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                ui_state.move_selection(1, f1_snapshot.drivers.len(), mgp_snapshot.riders.len());
                            }
                            KeyCode::PageUp => {
                                ui_state.move_selection(-5, f1_snapshot.drivers.len(), mgp_snapshot.riders.len());
                            }
                            KeyCode::PageDown => {
                                ui_state.move_selection(5, f1_snapshot.drivers.len(), mgp_snapshot.riders.len());
                            }
                            KeyCode::Char('m') => {
                                ui_state.show_race_control = !ui_state.show_race_control;
                            }
                            KeyCode::Char('r') => {
                                f1_refresh.notify_one();
                                mgp_refresh.notify_one();
                            }
                            KeyCode::Char('?') => {
                                ui_state.show_help = true;
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Event::Resize(_, _))) => {}
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                    _ => {}
                }
            }
        }
    }

    Ok(())
}

fn restore_terminal() -> Result<()> {
    disable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, LeaveAlternateScreen)?;
    Ok(())
}
