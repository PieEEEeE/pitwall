mod f1;
mod model;
mod motogp;
mod ui;

use std::fs::File;
use std::io::{self, Write};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use chrono::Local;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, EventStream, KeyCode, KeyEventKind,
    KeyModifiers, MouseButton, MouseEventKind,
};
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

    let (f1_res, mgp_res) =
        tokio::join!(f1::fetch_f1_snapshot(12), motogp::fetch_motogp_snapshot());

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
                println!(
                    "Laps:    {cur}/{tot} | Track: {}",
                    state.track_status.message
                );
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
            if let Some((tla, lap, lap_num)) = &state.fastest_lap_holder {
                println!(
                    "Fastest: {tla} {lap}{}",
                    lap_num.map(|l| format!(" (Lap {l})")).unwrap_or_default()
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
                    if d.gap_to_leader.is_empty() {
                        "-"
                    } else {
                        &d.gap_to_leader
                    },
                    if d.last_lap.is_empty() {
                        "-"
                    } else {
                        &d.last_lap
                    },
                    if d.best_lap.is_empty() {
                        "-"
                    } else {
                        &d.best_lap
                    },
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
            if let Some((name, lap, lap_num)) = &state.fastest_lap_holder {
                println!("Fastest: {name} {lap} (Lap {lap_num})");
            }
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
        EnableMouseCapture,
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

    let mut frozen_f1: Option<F1State> = None;
    let mut frozen_mgp: Option<MotoGpState> = None;

    let mut last_track_code: Option<String> = None;
    let mut last_f1_fastest: Option<(String, String)> = None;
    let mut last_mgp_fastest: Option<(String, String)> = None;

    loop {
        let live_f1 = f1_rx.borrow().clone();
        let live_mgp = mgp_rx.borrow().clone();

        // Check for live alert transitions (track flags / new fastest laps).
        if !live_f1.drivers.is_empty() {
            let cur_code = live_f1.track_status.code.clone();
            if let Some(prev) = &last_track_code {
                if prev != &cur_code && matches!(cur_code.as_str(), "2" | "4" | "5" | "6") {
                    ui_state.set_toast(format!("⚠ Track Status: {}", live_f1.track_status.message));
                    if ui_state.bell_alerts {
                        ring_bell();
                    }
                }
            }
            last_track_code = Some(cur_code);

            let cur_fast = live_f1
                .fastest_lap_holder
                .as_ref()
                .map(|(t, l, _)| (t.clone(), l.clone()));
            if let (Some(prev), Some(cur)) = (&last_f1_fastest, &cur_fast) {
                if prev != cur {
                    ui_state.set_toast(format!("⚡ New F1 Fastest Lap: {} {}", cur.0, cur.1));
                    if ui_state.bell_alerts {
                        ring_bell();
                    }
                }
            }
            if cur_fast.is_some() {
                last_f1_fastest = cur_fast;
            }
        }

        if !live_mgp.riders.is_empty() {
            let cur_fast = live_mgp
                .fastest_lap_holder
                .as_ref()
                .map(|(n, l, _)| (n.clone(), l.clone()));
            if let (Some(prev), Some(cur)) = (&last_mgp_fastest, &cur_fast) {
                if prev != cur {
                    ui_state.set_toast(format!("⚡ New MotoGP Fastest Lap: {} {}", cur.0, cur.1));
                    if ui_state.bell_alerts {
                        ring_bell();
                    }
                }
            }
            if cur_fast.is_some() {
                last_mgp_fastest = cur_fast;
            }
        }

        let f1_snapshot = if ui_state.paused {
            frozen_f1.get_or_insert_with(|| live_f1.clone()).clone()
        } else {
            frozen_f1 = None;
            live_f1
        };
        let mgp_snapshot = if ui_state.paused {
            frozen_mgp.get_or_insert_with(|| live_mgp.clone()).clone()
        } else {
            frozen_mgp = None;
            live_mgp
        };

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

                        // 1. Live search input mode
                        if ui_state.search_mode {
                            match key.code {
                                KeyCode::Enter => {
                                    ui_state.search_mode = false;
                                }
                                KeyCode::Esc => {
                                    ui_state.search_mode = false;
                                    ui_state.search_query.clear();
                                }
                                KeyCode::Backspace => {
                                    ui_state.search_query.pop();
                                }
                                KeyCode::Char(ch) => {
                                    ui_state.search_query.push(ch);
                                }
                                _ => {}
                            }
                            continue;
                        }

                        // 2. Help modal
                        if ui_state.show_help {
                            if matches!(key.code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q')) {
                                ui_state.show_help = false;
                            }
                            continue;
                        }

                        // 3. Full Race Control log modal
                        if ui_state.show_rc_modal {
                            let max_idx = f1_snapshot.race_control.len().saturating_sub(1);
                            match key.code {
                                KeyCode::Esc | KeyCode::Char('l') | KeyCode::Char('q') => {
                                    ui_state.show_rc_modal = false;
                                }
                                KeyCode::Up | KeyCode::Char('k') => {
                                    ui_state.rc_scroll = ui_state.rc_scroll.saturating_sub(1);
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    ui_state.rc_scroll = (ui_state.rc_scroll + 1).min(max_idx);
                                }
                                KeyCode::PageUp => {
                                    ui_state.rc_scroll = ui_state.rc_scroll.saturating_sub(8);
                                }
                                KeyCode::PageDown => {
                                    ui_state.rc_scroll = (ui_state.rc_scroll + 8).min(max_idx);
                                }
                                _ => {}
                            }
                            continue;
                        }

                        let f1_vis = ui_state.visible_f1(&f1_snapshot);
                        let mgp_vis = ui_state.visible_motogp(&mgp_snapshot);
                        let f1_len = f1_vis.len();
                        let mgp_len = mgp_vis.len();

                        // 4. Pit-Wall Inspector modal
                        if ui_state.show_inspector {
                            match key.code {
                                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
                                    ui_state.show_inspector = false;
                                }
                                KeyCode::Up | KeyCode::Char('k') => {
                                    ui_state.move_selection(-1, f1_len, mgp_len);
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    ui_state.move_selection(1, f1_len, mgp_len);
                                }
                                KeyCode::Char('f') => {
                                    toggle_pin_selected(ui_state, &f1_snapshot, &mgp_snapshot);
                                }
                                KeyCode::Char('c') => {
                                    toggle_compare_selected(ui_state, &f1_snapshot, &mgp_snapshot);
                                }
                                _ => {}
                            }
                            continue;
                        }

                        // 5. Normal dashboard controls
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
                                ui_state.move_selection(-1, f1_len, mgp_len);
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                ui_state.move_selection(1, f1_len, mgp_len);
                            }
                            KeyCode::PageUp => {
                                ui_state.move_selection(-5, f1_len, mgp_len);
                            }
                            KeyCode::PageDown => {
                                ui_state.move_selection(5, f1_len, mgp_len);
                            }
                            KeyCode::Enter => {
                                if (ui_state.is_f1_focused() && f1_len > 0)
                                    || (!ui_state.is_f1_focused() && mgp_len > 0)
                                {
                                    ui_state.show_inspector = true;
                                }
                            }
                            KeyCode::Char('/') => {
                                ui_state.search_mode = true;
                            }
                            KeyCode::Esc => {
                                if !ui_state.search_query.is_empty() || ui_state.favorites_only {
                                    ui_state.search_query.clear();
                                    ui_state.favorites_only = false;
                                    ui_state.set_toast("Cleared active filters");
                                } else if ui_state.compare_f1.is_some() || ui_state.compare_motogp.is_some() {
                                    ui_state.compare_f1 = None;
                                    ui_state.compare_motogp = None;
                                    ui_state.set_toast("Cleared Head-to-Head compare");
                                }
                            }
                            KeyCode::Char('s') => {
                                ui_state.sort_mode = ui_state.sort_mode.next();
                                let label = if ui_state.is_f1_focused() {
                                    ui_state.sort_mode.label_f1()
                                } else {
                                    ui_state.sort_mode.label_motogp()
                                };
                                ui_state.set_toast(format!("Sorted by {label}"));
                            }
                            KeyCode::Char('f') => {
                                toggle_pin_selected(ui_state, &f1_snapshot, &mgp_snapshot);
                            }
                            KeyCode::Char('F') => {
                                ui_state.favorites_only = !ui_state.favorites_only;
                                ui_state.set_toast(if ui_state.favorites_only {
                                    "Showing ★ favorites only"
                                } else {
                                    "Showing all drivers/riders"
                                });
                            }
                            KeyCode::Char('c') => {
                                toggle_compare_selected(ui_state, &f1_snapshot, &mgp_snapshot);
                            }
                            KeyCode::Char(' ') => {
                                ui_state.paused = !ui_state.paused;
                                ui_state.set_toast(if ui_state.paused {
                                    "Display paused (live stream still active)"
                                } else {
                                    "Resumed live updates"
                                });
                            }
                            KeyCode::Char('e') => {
                                match export_csv(ui_state, &f1_snapshot, &mgp_snapshot) {
                                    Ok(path) => ui_state.set_toast(format!("Exported {path}")),
                                    Err(e) => ui_state.set_toast(format!("Export failed: {e}")),
                                }
                            }
                            KeyCode::Char('m') => {
                                ui_state.show_race_control = !ui_state.show_race_control;
                            }
                            KeyCode::Char('l') => {
                                ui_state.rc_scroll = 0;
                                ui_state.show_rc_modal = true;
                            }
                            KeyCode::Char('[') => {
                                ui_state.rc_scroll = ui_state.rc_scroll.saturating_sub(1);
                            }
                            KeyCode::Char(']') => {
                                let max_idx = f1_snapshot.race_control.len().saturating_sub(1);
                                ui_state.rc_scroll = (ui_state.rc_scroll + 1).min(max_idx);
                            }
                            KeyCode::Char('b') => {
                                ui_state.bell_alerts = !ui_state.bell_alerts;
                                ui_state.set_toast(if ui_state.bell_alerts {
                                    "Bell alerts ON (flags & fastest laps)"
                                } else {
                                    "Bell alerts OFF"
                                });
                            }
                            KeyCode::Char('r') => {
                                f1_refresh.notify_one();
                                mgp_refresh.notify_one();
                                ui_state.set_toast("Refreshing official F1 & MotoGP feeds...");
                            }
                            KeyCode::Char('?') => {
                                ui_state.show_help = true;
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        handle_mouse(mouse, ui_state, &f1_snapshot, &mgp_snapshot);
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

fn handle_mouse(
    mouse: crossterm::event::MouseEvent,
    ui_state: &mut UiState,
    f1: &F1State,
    motogp: &MotoGpState,
) {
    let f1_len = ui_state.visible_f1(f1).len();
    let mgp_len = ui_state.visible_motogp(motogp).len();

    match mouse.kind {
        MouseEventKind::ScrollUp => {
            if ui_state.show_rc_modal {
                ui_state.rc_scroll = ui_state.rc_scroll.saturating_sub(1);
            } else {
                ui_state.move_selection(-1, f1_len, mgp_len);
            }
        }
        MouseEventKind::ScrollDown => {
            if ui_state.show_rc_modal {
                let max_idx = f1.race_control.len().saturating_sub(1);
                ui_state.rc_scroll = (ui_state.rc_scroll + 1).min(max_idx);
            } else {
                ui_state.move_selection(1, f1_len, mgp_len);
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if ui_state.show_help || ui_state.show_rc_modal || ui_state.show_inspector {
                return;
            }
            let x = mouse.column;
            let y = mouse.row;

            // Top tab clicks (matches layout in render_top_bar)
            let tb = ui_state.regions.top_bar;
            if y >= tb.y && y < tb.y + tb.height {
                let rel_x = x.saturating_sub(tb.x + 1);
                if (11..=26).contains(&rel_x) {
                    ui_state.active_tab = ActiveTab::Formula1;
                    return;
                } else if (28..=39).contains(&rel_x) {
                    ui_state.active_tab = ActiveTab::MotoGp;
                    return;
                } else if (41..=60).contains(&rel_x) {
                    ui_state.active_tab = ActiveTab::Split;
                    return;
                }
            }

            // Table row clicks (border=1, header+bottom_margin=2 -> data starts at area.y + 3)
            let f1_area = ui_state.regions.f1_table_area;
            if in_rect(x, y, f1_area) && f1_len > 0 {
                if ui_state.active_tab == ActiveTab::Split {
                    ui_state.split_focus = SplitFocus::Formula1;
                }
                if y >= f1_area.y + 3 && y < f1_area.y + f1_area.height.saturating_sub(1) {
                    let row_idx = ui_state.f1_table.offset() + (y - (f1_area.y + 3)) as usize;
                    if row_idx < f1_len {
                        ui_state.f1_table.select(Some(row_idx));
                    }
                }
                return;
            }

            let mgp_area = ui_state.regions.motogp_table_area;
            if in_rect(x, y, mgp_area) && mgp_len > 0 {
                if ui_state.active_tab == ActiveTab::Split {
                    ui_state.split_focus = SplitFocus::MotoGp;
                }
                if y >= mgp_area.y + 3 && y < mgp_area.y + mgp_area.height.saturating_sub(1) {
                    let row_idx = ui_state.motogp_table.offset() + (y - (mgp_area.y + 3)) as usize;
                    if row_idx < mgp_len {
                        ui_state.motogp_table.select(Some(row_idx));
                    }
                }
            }
        }
        _ => {}
    }
}

fn in_rect(x: u16, y: u16, r: ratatui::layout::Rect) -> bool {
    r.width > 0 && r.height > 0 && x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
}

fn toggle_pin_selected(ui_state: &mut UiState, f1: &F1State, motogp: &MotoGpState) {
    if ui_state.is_f1_focused() {
        let rows = ui_state.visible_f1(f1);
        if let Some(d) = ui_state.f1_table.selected().and_then(|i| rows.get(i)) {
            let num = d.racing_number.clone();
            let tla = d.tla.clone();
            if ui_state.pinned_f1.remove(&num) {
                ui_state.set_toast(format!("Unpinned {tla}"));
            } else {
                ui_state.pinned_f1.insert(num);
                ui_state.set_toast(format!("Pinned ★ {tla}"));
            }
        }
    } else {
        let rows = ui_state.visible_motogp(motogp);
        if let Some(r) = ui_state.motogp_table.selected().and_then(|i| rows.get(i)) {
            let num = r.number.clone();
            let name = r.short_name.clone();
            if ui_state.pinned_motogp.remove(&num) {
                ui_state.set_toast(format!("Unpinned {name}"));
            } else {
                ui_state.pinned_motogp.insert(num);
                ui_state.set_toast(format!("Pinned ★ {name}"));
            }
        }
    }
}

fn toggle_compare_selected(ui_state: &mut UiState, f1: &F1State, motogp: &MotoGpState) {
    if ui_state.is_f1_focused() {
        let rows = ui_state.visible_f1(f1);
        if let Some(d) = ui_state.f1_table.selected().and_then(|i| rows.get(i)) {
            let num = d.racing_number.clone();
            let tla = d.tla.clone();
            if ui_state.compare_f1.as_deref() == Some(num.as_str()) {
                ui_state.compare_f1 = None;
                ui_state.set_toast("Cleared F1 compare reference");
            } else {
                ui_state.compare_f1 = Some(num);
                ui_state.set_toast(format!("Comparing all F1 best laps vs ◆ {tla}"));
            }
        }
    } else {
        let rows = ui_state.visible_motogp(motogp);
        if let Some(r) = ui_state.motogp_table.selected().and_then(|i| rows.get(i)) {
            let num = r.number.clone();
            let name = r.short_name.clone();
            if ui_state.compare_motogp.as_deref() == Some(num.as_str()) {
                ui_state.compare_motogp = None;
                ui_state.set_toast("Cleared MotoGP compare reference");
            } else {
                ui_state.compare_motogp = Some(num);
                ui_state.set_toast(format!("Comparing all MotoGP best laps vs ◆ {name}"));
            }
        }
    }
}

fn export_csv(ui_state: &UiState, f1: &F1State, motogp: &MotoGpState) -> Result<String> {
    let ts = Local::now().format("%Y%m%d_%H%M%S");
    if ui_state.is_f1_focused() {
        let filename = format!("pitwall_f1_{ts}.csv");
        let mut file = File::create(&filename)?;
        writeln!(
            file,
            "Position,Grid,Gain,Number,TLA,Driver,Team,Tyre,TyreAge,Stints,Gap,Interval,LastLap,BestLap,S1,S2,S3,SpeedTrap,Status"
        )?;
        for d in ui_state.visible_f1(f1) {
            let status = if d.retired {
                "RET"
            } else if d.stopped {
                "STOP"
            } else if d.in_pit {
                "IN PIT"
            } else if d.pit_out {
                "PIT OUT"
            } else if d.knocked_out {
                "OUT"
            } else {
                "TRACK"
            };
            writeln!(
                file,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                csv_escape(&d.position_str),
                d.grid_position.map(|g| g.to_string()).unwrap_or_default(),
                d.position_gain.map(|g| g.to_string()).unwrap_or_default(),
                csv_escape(&d.racing_number),
                csv_escape(&d.tla),
                csv_escape(&d.full_name),
                csv_escape(&d.team_name),
                csv_escape(&d.tyre_compound),
                d.tyre_age.map(|a| a.to_string()).unwrap_or_default(),
                d.stints,
                csv_escape(&d.gap_to_leader),
                csv_escape(&d.interval),
                csv_escape(&d.last_lap),
                csv_escape(&d.best_lap),
                csv_escape(&d.sectors[0].value),
                csv_escape(&d.sectors[1].value),
                csv_escape(&d.sectors[2].value),
                csv_escape(&d.speed_trap),
                status
            )?;
        }
        Ok(filename)
    } else {
        let filename = format!("pitwall_motogp_{ts}.csv");
        let mut file = File::create(&filename)?;
        writeln!(
            file,
            "Position,Number,ShortName,FullName,Nation,Bike,Team,BestLap,BestLapNum,TotalLaps,GapFirst,GapPrev,LastLap,OnPit,Status"
        )?;
        for r in ui_state.visible_motogp(motogp) {
            writeln!(
                file,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                r.pos,
                csv_escape(&r.number),
                csv_escape(&r.short_name),
                csv_escape(&r.full_name),
                csv_escape(&r.nation),
                csv_escape(&r.bike_name),
                csv_escape(&r.team_name),
                csv_escape(&r.best_lap),
                r.best_lap_num,
                r.total_laps,
                csv_escape(&r.gap_first),
                csv_escape(&r.gap_prev),
                csv_escape(&r.last_lap),
                r.on_pit,
                csv_escape(&r.status_name)
            )?;
        }
        Ok(filename)
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn ring_bell() {
    let mut out = io::stdout();
    let _ = out.write_all(b"\x07");
    let _ = out.flush();
}

fn restore_terminal() -> Result<()> {
    disable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, DisableMouseCapture, LeaveAlternateScreen)?;
    Ok(())
}
