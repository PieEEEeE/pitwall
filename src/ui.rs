use std::collections::HashSet;
use std::time::Instant;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Wrap};

use crate::model::{
    ConnectionState, F1DriverRow, F1MiniSectorStatus, F1Sector, F1State, F1Stint, F1TrackStatus,
    MotoGpRiderRow, MotoGpState, RgbColor, format_delta_secs, parse_lap_time,
};

const F1_RED: Color = Color::Rgb(225, 6, 0);
const MOTOGP_ORANGE: Color = Color::Rgb(255, 92, 0);
const PURPLE_BEST: Color = Color::Rgb(192, 92, 255);
const GREEN_PB: Color = Color::Rgb(50, 215, 75);
const YELLOW_FLAG: Color = Color::Rgb(255, 214, 10);
const CYAN_ACCENT: Color = Color::Rgb(56, 189, 248);
const GOLD_STAR: Color = Color::Rgb(255, 196, 0);
const MUTED: Color = Color::Rgb(140, 148, 160);
const ROW_HIGHLIGHT_BG: Color = Color::Rgb(38, 44, 58);
const PINNED_ROW_BG: Color = Color::Rgb(34, 30, 18);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Formula1,
    MotoGp,
    Split,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitFocus {
    Formula1,
    MotoGp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    Position,
    BestLap,
    LastLap,
    SpeedOrLaps,
}

impl SortMode {
    pub fn next(self) -> Self {
        match self {
            SortMode::Position => SortMode::BestLap,
            SortMode::BestLap => SortMode::LastLap,
            SortMode::LastLap => SortMode::SpeedOrLaps,
            SortMode::SpeedOrLaps => SortMode::Position,
        }
    }

    pub fn label_f1(self) -> &'static str {
        match self {
            SortMode::Position => "POS",
            SortMode::BestLap => "BEST LAP",
            SortMode::LastLap => "LAST LAP",
            SortMode::SpeedOrLaps => "SPEED TRAP",
        }
    }

    pub fn label_motogp(self) -> &'static str {
        match self {
            SortMode::Position => "POS",
            SortMode::BestLap => "BEST LAP",
            SortMode::LastLap => "LAST LAP",
            SortMode::SpeedOrLaps => "LAPS",
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LayoutRegions {
    pub top_bar: Rect,
    pub f1_table_area: Rect,
    pub motogp_table_area: Rect,
}

pub struct UiState {
    pub active_tab: ActiveTab,
    pub split_focus: SplitFocus,
    pub sort_mode: SortMode,
    pub show_race_control: bool,
    pub show_rc_modal: bool,
    pub rc_scroll: usize,
    pub show_inspector: bool,
    pub show_help: bool,
    pub paused: bool,
    pub bell_alerts: bool,
    pub search_mode: bool,
    pub search_query: String,
    pub favorites_only: bool,
    pub pinned_f1: HashSet<String>,
    pub pinned_motogp: HashSet<String>,
    pub compare_f1: Option<String>,
    pub compare_motogp: Option<String>,
    pub toast: Option<(String, Instant)>,
    pub f1_table: TableState,
    pub motogp_table: TableState,
    pub regions: LayoutRegions,
}

impl Default for UiState {
    fn default() -> Self {
        let mut f1_table = TableState::default();
        f1_table.select(Some(0));
        let mut motogp_table = TableState::default();
        motogp_table.select(Some(0));
        Self {
            active_tab: ActiveTab::Formula1,
            split_focus: SplitFocus::Formula1,
            sort_mode: SortMode::Position,
            show_race_control: true,
            show_rc_modal: false,
            rc_scroll: 0,
            show_inspector: false,
            show_help: false,
            paused: false,
            bell_alerts: false,
            search_mode: false,
            search_query: String::new(),
            favorites_only: false,
            pinned_f1: HashSet::new(),
            pinned_motogp: HashSet::new(),
            compare_f1: None,
            compare_motogp: None,
            toast: None,
            f1_table,
            motogp_table,
            regions: LayoutRegions::default(),
        }
    }
}

impl UiState {
    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn active_toast(&self) -> Option<&str> {
        self.toast
            .as_ref()
            .filter(|(_, ts)| ts.elapsed().as_secs() < 5)
            .map(|(msg, _)| msg.as_str())
    }

    pub fn is_f1_focused(&self) -> bool {
        match self.active_tab {
            ActiveTab::Formula1 => true,
            ActiveTab::MotoGp => false,
            ActiveTab::Split => self.split_focus == SplitFocus::Formula1,
        }
    }

    pub fn move_selection(&mut self, delta: isize, f1_len: usize, motogp_len: usize) {
        let (table, len) = if self.is_f1_focused() {
            (&mut self.f1_table, f1_len)
        } else {
            (&mut self.motogp_table, motogp_len)
        };
        if len == 0 {
            table.select(None);
            return;
        }
        let cur = table.selected().unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
        table.select(Some(next));
    }

    pub fn clamp_selection(&mut self, f1_len: usize, motogp_len: usize) {
        clamp_table(&mut self.f1_table, f1_len);
        clamp_table(&mut self.motogp_table, motogp_len);
    }

    pub fn visible_f1<'a>(&self, f1: &'a F1State) -> Vec<&'a F1DriverRow> {
        let q = self.search_query.trim().to_lowercase();
        let mut rows: Vec<&F1DriverRow> = f1
            .drivers
            .iter()
            .filter(|d| {
                if self.favorites_only && !self.pinned_f1.contains(&d.racing_number) {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                d.tla.to_lowercase().contains(&q)
                    || d.full_name.to_lowercase().contains(&q)
                    || d.team_name.to_lowercase().contains(&q)
                    || d.racing_number.to_lowercase().contains(&q)
                    || d.tyre_compound.to_lowercase().contains(&q)
            })
            .collect();

        match self.sort_mode {
            SortMode::Position => {} // already sorted by position
            SortMode::BestLap => rows.sort_by(|a, b| {
                cmp_lap_asc(&a.best_lap, &b.best_lap).then_with(|| a.position.cmp(&b.position))
            }),
            SortMode::LastLap => rows.sort_by(|a, b| {
                cmp_lap_asc(&a.last_lap, &b.last_lap).then_with(|| a.position.cmp(&b.position))
            }),
            SortMode::SpeedOrLaps => rows.sort_by(|a, b| {
                let sa = a.speed_trap.parse::<u32>().unwrap_or(0);
                let sb = b.speed_trap.parse::<u32>().unwrap_or(0);
                sb.cmp(&sa).then_with(|| a.position.cmp(&b.position))
            }),
        }
        rows
    }

    pub fn visible_motogp<'a>(&self, motogp: &'a MotoGpState) -> Vec<&'a MotoGpRiderRow> {
        let q = self.search_query.trim().to_lowercase();
        let mut rows: Vec<&MotoGpRiderRow> = motogp
            .riders
            .iter()
            .filter(|r| {
                if self.favorites_only && !self.pinned_motogp.contains(&r.number) {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                r.short_name.to_lowercase().contains(&q)
                    || r.full_name.to_lowercase().contains(&q)
                    || r.team_name.to_lowercase().contains(&q)
                    || r.bike_name.to_lowercase().contains(&q)
                    || r.nation.to_lowercase().contains(&q)
                    || r.number.to_lowercase().contains(&q)
            })
            .collect();

        match self.sort_mode {
            SortMode::Position => {}
            SortMode::BestLap => rows.sort_by(|a, b| {
                cmp_lap_asc(&a.best_lap, &b.best_lap).then_with(|| a.order.cmp(&b.order))
            }),
            SortMode::LastLap => rows.sort_by(|a, b| {
                cmp_lap_asc(&a.last_lap, &b.last_lap).then_with(|| a.order.cmp(&b.order))
            }),
            SortMode::SpeedOrLaps => rows.sort_by(|a, b| {
                b.total_laps
                    .cmp(&a.total_laps)
                    .then_with(|| a.order.cmp(&b.order))
            }),
        }
        rows
    }
}

fn clamp_table(table: &mut TableState, len: usize) {
    if len == 0 {
        table.select(None);
    } else {
        let cur = table.selected().unwrap_or(0);
        table.select(Some(cur.min(len - 1)));
    }
}

fn cmp_lap_asc(a: &str, b: &str) -> std::cmp::Ordering {
    let ta = parse_lap_time(a).unwrap_or(f64::INFINITY);
    let tb = parse_lap_time(b).unwrap_or(f64::INFINITY);
    ta.total_cmp(&tb)
}

pub fn render(frame: &mut Frame, ui: &mut UiState, f1: &F1State, motogp: &MotoGpState) {
    let f1_rows = ui.visible_f1(f1);
    let mgp_rows = ui.visible_motogp(motogp);
    ui.clamp_selection(f1_rows.len(), mgp_rows.len());

    let area = frame.area();
    let show_filter_bar = ui.search_mode || !ui.search_query.is_empty() || ui.favorites_only;
    let constraints = if show_filter_bar {
        vec![
            Constraint::Length(3), // Top header & tabs
            Constraint::Length(3), // Active search / filter strip
            Constraint::Min(8),    // Main timing viewport
            Constraint::Length(2), // Bottom keybinds & status bar
        ]
    } else {
        vec![
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(2),
        ]
    };

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    ui.regions = LayoutRegions::default();
    ui.regions.top_bar = root[0];
    render_top_bar(frame, root[0], ui, f1, motogp);

    let main_idx = if show_filter_bar {
        render_filter_bar(frame, root[1], ui, f1_rows.len(), f1.drivers.len(), mgp_rows.len(), motogp.riders.len());
        2
    } else {
        1
    };

    match ui.active_tab {
        ActiveTab::Formula1 => render_f1_full(frame, root[main_idx], ui, f1, &f1_rows),
        ActiveTab::MotoGp => render_motogp_full(frame, root[main_idx], ui, motogp, &mgp_rows),
        ActiveTab::Split => {
            render_split_view(frame, root[main_idx], ui, f1, &f1_rows, motogp, &mgp_rows)
        }
    }

    render_footer(frame, root[main_idx + 1], ui, f1, motogp);

    if ui.show_inspector {
        render_inspector_modal(frame, area, ui, f1, &f1_rows, motogp, &mgp_rows);
    } else if ui.show_rc_modal {
        render_rc_modal(frame, area, ui, f1);
    } else if ui.show_help {
        render_help_modal(frame, area);
    }
}

fn render_top_bar(
    frame: &mut Frame,
    area: Rect,
    ui: &UiState,
    f1: &F1State,
    motogp: &MotoGpState,
) {
    let f1_badge = connection_badge(&f1.connection);
    let mgp_badge = connection_badge(&motogp.connection);

    let tab_style = |active: bool, accent: Color| {
        if active {
            Style::default()
                .fg(Color::Black)
                .bg(accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        }
    };

    let mut spans = vec![
        Span::styled(
            " PITWALL ",
            Style::default()
                .fg(Color::White)
                .bg(F1_RED)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            " [1] FORMULA 1 ",
            tab_style(ui.active_tab == ActiveTab::Formula1, F1_RED),
        ),
        Span::raw(" "),
        Span::styled(
            " [2] MOTOGP ",
            tab_style(ui.active_tab == ActiveTab::MotoGp, MOTOGP_ORANGE),
        ),
        Span::raw(" "),
        Span::styled(
            " [3] SPLIT PIT-WALL ",
            tab_style(ui.active_tab == ActiveTab::Split, CYAN_ACCENT),
        ),
        Span::raw("  │ F1: "),
        f1_badge,
        Span::raw(" │ MotoGP: "),
        mgp_badge,
    ];

    if ui.paused {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            " ⏸ PAUSED ",
            Style::default()
                .fg(Color::Black)
                .bg(YELLOW_FLAG)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if ui.bell_alerts {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            " 🔔 ",
            Style::default().fg(GOLD_STAR).add_modifier(Modifier::BOLD),
        ));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(Span::styled(
            " Official F1 SignalR Core & MotoGP Pulselive Timing ",
            Style::default().fg(MUTED),
        ));

    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}

fn render_filter_bar(
    frame: &mut Frame,
    area: Rect,
    ui: &UiState,
    f1_shown: usize,
    f1_total: usize,
    mgp_shown: usize,
    mgp_total: usize,
) {
    let cursor = if ui.search_mode { "█" } else { "" };
    let mut spans = vec![
        Span::styled(
            " FILTER ",
            Style::default()
                .fg(Color::Black)
                .bg(if ui.search_mode { CYAN_ACCENT } else { MUTED })
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!("{}{}", ui.search_query, cursor),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
    ];

    if ui.favorites_only {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            " ★ FAVORITES ONLY ",
            Style::default()
                .fg(Color::Black)
                .bg(GOLD_STAR)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let counts = if ui.is_f1_focused() {
        format!("  ({f1_shown}/{f1_total} drivers)")
    } else {
        format!("  ({mgp_shown}/{mgp_total} riders)")
    };
    spans.push(Span::styled(counts, Style::default().fg(MUTED)));

    if ui.search_mode {
        spans.push(Span::styled(
            "   │ Enter: apply  Esc: clear",
            Style::default().fg(MUTED),
        ));
    } else {
        spans.push(Span::styled(
            "   │ /: edit  Esc: clear  F: toggle ★",
            Style::default().fg(MUTED),
        ));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if ui.search_mode {
            CYAN_ACCENT
        } else {
            Color::DarkGray
        }));
    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}

fn render_f1_full(
    frame: &mut Frame,
    area: Rect,
    ui: &mut UiState,
    f1: &F1State,
    rows: &[&F1DriverRow],
) {
    let constraints = if ui.show_race_control {
        vec![
            Constraint::Length(4), // Session, Fastest Lap & Weather banner
            Constraint::Min(8),    // Timing tower
            Constraint::Length(3), // Selected driver telemetry & strategy strip
            Constraint::Length(7), // Race Control messages
        ]
    } else {
        vec![
            Constraint::Length(4),
            Constraint::Min(8),
            Constraint::Length(3),
        ]
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    render_f1_session_banner(frame, chunks[0], f1);
    ui.regions.f1_table_area = chunks[1];
    render_f1_table(frame, chunks[1], ui, f1, rows, false, true);
    render_f1_selected_strip(frame, chunks[2], ui, f1, rows);

    if ui.show_race_control && chunks.len() > 3 {
        render_f1_race_control(frame, chunks[3], ui, f1);
    }
}

fn render_f1_session_banner(frame: &mut Frame, area: Rect, f1: &F1State) {
    let meeting = if f1.session.meeting_name.is_empty() {
        "Connecting to F1 Live Timing...".to_string()
    } else {
        format!(
            "{} — {}",
            f1.session.meeting_name,
            if f1.session.session_name.is_empty() {
                &f1.session.session_type
            } else {
                &f1.session.session_name
            }
        )
    };

    let lap_str = match (f1.session.current_lap, f1.session.total_laps) {
        (Some(cur), Some(tot)) if tot > 0 => format!("LAP {cur}/{tot}"),
        (Some(cur), _) => format!("LAP {cur}"),
        _ => {
            if !f1.session.remaining_clock.is_empty() {
                format!("REM {}", f1.session.remaining_clock)
            } else {
                "LAP --".to_string()
            }
        }
    };

    let status_pill = track_status_pill(&f1.track_status);

    let mut line1_spans = vec![
        Span::styled(
            format!(" {meeting} "),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("({})  ", f1.session.circuit_name),
            Style::default().fg(MUTED),
        ),
        Span::styled(
            format!(" {lap_str} "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        status_pill,
        Span::raw("  "),
        Span::styled(
            format!(
                "SESSION: {}",
                if f1.session.session_status.is_empty() {
                    "—"
                } else {
                    &f1.session.session_status
                }
            ),
            Style::default().fg(CYAN_ACCENT),
        ),
    ];

    if let Some((tla, lap, lap_num)) = &f1.fastest_lap_holder {
        let lap_suffix = lap_num.map(|l| format!(" L{l}")).unwrap_or_default();
        line1_spans.push(Span::raw("  │  "));
        line1_spans.push(Span::styled(
            format!("⚡ {tla} {lap}{lap_suffix}"),
            Style::default()
                .fg(PURPLE_BEST)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let rain_text = if f1.weather.rainfall {
        Span::styled(
            " RAIN: WET ",
            Style::default()
                .fg(Color::White)
                .bg(Color::Blue)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled("DRY", Style::default().fg(GREEN_PB))
    };

    let weather_line = if f1.weather.air_temp.is_empty() {
        Line::from(vec![
            Span::styled(" Weather: ", Style::default().fg(MUTED)),
            Span::styled(
                "Waiting for telemetry stream...",
                Style::default().fg(Color::DarkGray),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(" AIR ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{}°C", f1.weather.air_temp),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  TRACK ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{}°C", f1.weather.track_temp),
                Style::default()
                    .fg(YELLOW_FLAG)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  HUM ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{}%", f1.weather.humidity),
                Style::default().fg(Color::White),
            ),
            Span::styled("  WIND ", Style::default().fg(MUTED)),
            Span::styled(
                format!("{} m/s", f1.weather.wind_speed),
                Style::default().fg(Color::White),
            ),
            Span::styled("  COND ", Style::default().fg(MUTED)),
            rain_text,
            Span::styled(
                format!("   │  Msgs: {}", f1.messages_received),
                Style::default().fg(MUTED),
            ),
        ])
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(F1_RED))
        .title(Span::styled(
            " FORMULA 1 SESSION ",
            Style::default().fg(F1_RED).add_modifier(Modifier::BOLD),
        ));

    frame.render_widget(
        Paragraph::new(vec![Line::from(line1_spans), weather_line]).block(block),
        area,
    );
}

fn render_f1_table(
    frame: &mut Frame,
    area: Rect,
    ui: &mut UiState,
    f1: &F1State,
    visible_rows: &[&F1DriverRow],
    compact: bool,
    focused: bool,
) {
    let border_color = if focused { F1_RED } else { Color::DarkGray };

    if visible_rows.is_empty() {
        let msg = if !f1.drivers.is_empty() {
            "No F1 drivers match the current filter. Press [Esc] to clear filter or [F] to show all."
        } else {
            match &f1.connection {
                ConnectionState::Connecting => {
                    "Connecting to wss://livetiming.formula1.com/signalrcore...\nWaiting for initial SignalR Core subscription snapshot."
                }
                ConnectionState::Reconnecting(_) => {
                    "Reconnecting to official F1 SignalR Core feed...\nPress [r] to retry immediately."
                }
                _ => "Connected to F1 Live Timing. No driver timing lines available yet.",
            }
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(" F1 TIMING TOWER ");
        frame.render_widget(
            Paragraph::new(msg)
                .style(Style::default().fg(MUTED))
                .block(block)
                .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }

    let compare_ref = ui
        .compare_f1
        .as_deref()
        .and_then(|num| f1.drivers.iter().find(|d| d.racing_number == num));

    let header_style = Style::default()
        .fg(Color::Gray)
        .add_modifier(Modifier::BOLD);

    let gap_col_header = if let Some(cref) = compare_ref {
        format!("Δ{}", cref.tla)
    } else {
        "GAP".to_string()
    };

    let (headers, widths): (Vec<String>, Vec<Constraint>) = if compact {
        (
            vec![
                "POS".into(),
                "DRV".into(),
                "TYRE".into(),
                gap_col_header,
                "INT".into(),
                "LAST LAP".into(),
                "STATUS".into(),
            ],
            vec![
                Constraint::Length(4),
                Constraint::Length(8),
                Constraint::Length(6),
                Constraint::Length(9),
                Constraint::Length(8),
                Constraint::Length(10),
                Constraint::Min(6),
            ],
        )
    } else {
        (
            vec![
                "POS".into(),
                "+/-".into(),
                "#".into(),
                "DRIVER".into(),
                "TEAM".into(),
                "TYRE".into(),
                gap_col_header,
                "INT".into(),
                "LAST LAP".into(),
                "BEST LAP".into(),
                "S1".into(),
                "S2".into(),
                "S3".into(),
                "SPD".into(),
                "STATUS".into(),
            ],
            vec![
                Constraint::Length(4),
                Constraint::Length(4),
                Constraint::Length(3),
                Constraint::Length(9),
                Constraint::Length(15),
                Constraint::Length(7),
                Constraint::Length(9),
                Constraint::Length(8),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(8),
                Constraint::Length(8),
                Constraint::Length(8),
                Constraint::Length(5),
                Constraint::Min(6),
            ],
        )
    };

    let header = Row::new(headers.into_iter().map(Cell::from))
        .style(header_style)
        .bottom_margin(1);

    let rows: Vec<Row> = visible_rows
        .iter()
        .map(|d| {
            let pinned = ui.pinned_f1.contains(&d.racing_number);
            let is_ref = compare_ref.is_some_and(|c| c.racing_number == d.racing_number);
            build_f1_row(d, compact, pinned, is_ref, compare_ref)
        })
        .collect();

    let mut title = format!(
        " F1 TIMING TOWER ({} drivers) · SORT: {} ",
        visible_rows.len(),
        ui.sort_mode.label_f1()
    );
    if let Some(cref) = compare_ref {
        title.push_str(&format!("· COMPARE: {} ", cref.tla));
    }

    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color))
                .title(Span::styled(
                    title,
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                )),
        )
        .row_highlight_style(
            Style::default()
                .bg(ROW_HIGHLIGHT_BG)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▸");

    frame.render_stateful_widget(table, area, &mut ui.f1_table);
}

fn build_f1_row(
    d: &F1DriverRow,
    compact: bool,
    pinned: bool,
    is_compare_ref: bool,
    compare_ref: Option<&F1DriverRow>,
) -> Row<'static> {
    let team_col = rgb_or(d.team_color, Color::White);
    let mut drv_spans = vec![Span::styled("▌", Style::default().fg(team_col))];
    if pinned {
        drv_spans.push(Span::styled("★", Style::default().fg(GOLD_STAR)));
    } else if is_compare_ref {
        drv_spans.push(Span::styled("◆", Style::default().fg(CYAN_ACCENT)));
    } else {
        drv_spans.push(Span::raw(" "));
    }
    drv_spans.push(Span::styled(
        d.tla.clone(),
        Style::default()
            .fg(if d.retired || d.knocked_out {
                MUTED
            } else {
                Color::White
            })
            .add_modifier(Modifier::BOLD),
    ));
    let driver_cell = Cell::from(Line::from(drv_spans));

    let tyre_cell = format_tyre_cell(&d.tyre_compound, d.tyre_age);

    let gap_cell = if let Some(cref) = compare_ref {
        if is_compare_ref {
            Cell::from("REF").style(
                Style::default()
                    .fg(CYAN_ACCENT)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            match (parse_lap_time(&d.best_lap), parse_lap_time(&cref.best_lap)) {
                (Some(t), Some(rt)) => {
                    let delta = t - rt;
                    let col = if delta < -0.0005 {
                        GREEN_PB
                    } else if delta > 0.0005 {
                        F1_RED
                    } else {
                        Color::White
                    };
                    Cell::from(format_delta_secs(delta)).style(Style::default().fg(col))
                }
                _ => Cell::from("-").style(Style::default().fg(MUTED)),
            }
        }
    } else {
        let gap_text = if d.position == 1 && d.gap_to_leader.is_empty() {
            "LEADER".to_string()
        } else if d.gap_to_leader.is_empty() {
            "-".to_string()
        } else {
            d.gap_to_leader.clone()
        };
        Cell::from(gap_text).style(Style::default().fg(YELLOW_FLAG))
    };

    let int_text = if d.position == 1 && d.interval.is_empty() {
        "-".to_string()
    } else if d.interval.is_empty() {
        "-".to_string()
    } else {
        d.interval.clone()
    };

    let last_lap_style = if d.last_lap_overall_fastest {
        Style::default()
            .fg(PURPLE_BEST)
            .add_modifier(Modifier::BOLD)
    } else if d.last_lap_personal_fastest {
        Style::default().fg(GREEN_PB)
    } else {
        Style::default().fg(Color::White)
    };

    let last_lap_cell = Cell::from(if d.last_lap.is_empty() {
        "-".to_string()
    } else {
        d.last_lap.clone()
    })
    .style(last_lap_style);

    let status_cell = f1_status_cell(d);

    let pos_text = if d.position_str.is_empty() {
        "-".to_string()
    } else {
        format!("P{}", d.position_str)
    };

    let gain_cell = match d.position_gain {
        Some(g) if g > 0 => Cell::from(format!("▲{g}")).style(Style::default().fg(GREEN_PB)),
        Some(g) if g < 0 => Cell::from(format!("▼{}", -g)).style(Style::default().fg(F1_RED)),
        Some(_) => Cell::from("·").style(Style::default().fg(MUTED)),
        None => Cell::from("").style(Style::default().fg(MUTED)),
    };

    let row = if compact {
        Row::new(vec![
            Cell::from(pos_text).style(
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            driver_cell,
            tyre_cell,
            gap_cell,
            Cell::from(int_text).style(Style::default().fg(Color::Gray)),
            last_lap_cell,
            status_cell,
        ])
    } else {
        Row::new(vec![
            Cell::from(pos_text).style(
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            gain_cell,
            Cell::from(d.racing_number.clone()).style(Style::default().fg(MUTED)),
            driver_cell,
            Cell::from(truncate_str(&d.team_name, 14)).style(Style::default().fg(MUTED)),
            tyre_cell,
            gap_cell,
            Cell::from(int_text).style(Style::default().fg(Color::Gray)),
            last_lap_cell,
            Cell::from(if d.best_lap.is_empty() {
                "-".to_string()
            } else {
                d.best_lap.clone()
            })
            .style(if d.best_lap_overall_fastest {
                Style::default()
                    .fg(PURPLE_BEST)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(CYAN_ACCENT)
            }),
            format_sector_cell(&d.sectors[0]),
            format_sector_cell(&d.sectors[1]),
            format_sector_cell(&d.sectors[2]),
            Cell::from(if d.speed_trap.is_empty() {
                "-".to_string()
            } else {
                d.speed_trap.clone()
            })
            .style(Style::default().fg(Color::Gray)),
            status_cell,
        ])
    };

    if pinned {
        row.style(Style::default().bg(PINNED_ROW_BG))
    } else {
        row
    }
}

fn render_f1_selected_strip(
    frame: &mut Frame,
    area: Rect,
    ui: &UiState,
    f1: &F1State,
    rows: &[&F1DriverRow],
) {
    let line = if let Some(d) = ui.f1_table.selected().and_then(|i| rows.get(i)).copied() {
        let mut spans = vec![
            Span::styled(
                format!(" #{} {} ", d.racing_number, d.full_name),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("({})  ", d.team_name),
                Style::default().fg(rgb_or(d.team_color, CYAN_ACCENT)),
            ),
        ];

        if let Some(grid) = d.grid_position {
            spans.push(Span::styled("GRID ", Style::default().fg(MUTED)));
            spans.push(Span::styled(
                format!("P{grid} "),
                Style::default().fg(Color::White),
            ));
        }

        if !d.stint_history.is_empty() {
            spans.push(Span::styled(" STINTS ", Style::default().fg(MUTED)));
            for (idx, st) in d.stint_history.iter().enumerate() {
                if idx > 0 {
                    spans.push(Span::styled("→", Style::default().fg(MUTED)));
                }
                let (letter, col) = tyre_badge(&st.compound);
                let laps = st.total_laps.map(|l| format!("{l}L")).unwrap_or_default();
                spans.push(Span::styled(
                    format!("({letter}){laps}"),
                    Style::default().fg(col).add_modifier(Modifier::BOLD),
                ));
            }
        }

        if let Some(cref) = ui
            .compare_f1
            .as_deref()
            .and_then(|n| f1.drivers.iter().find(|x| x.racing_number == n))
        {
            if cref.racing_number != d.racing_number {
                if let (Some(t), Some(rt)) =
                    (parse_lap_time(&d.best_lap), parse_lap_time(&cref.best_lap))
                {
                    let delta = t - rt;
                    spans.push(Span::styled(
                        format!("   │ vs {}: ", cref.tla),
                        Style::default().fg(MUTED),
                    ));
                    spans.push(Span::styled(
                        format_delta_secs(delta),
                        Style::default()
                            .fg(if delta <= 0.0 { GREEN_PB } else { F1_RED })
                            .add_modifier(Modifier::BOLD),
                    ));
                }
            }
        }

        spans.push(Span::styled(
            "   │ Enter: Inspector  f: ★  c: Compare",
            Style::default().fg(MUTED),
        ));
        Line::from(spans)
    } else {
        Line::from(Span::styled(
            " Use ↑/↓ to select a driver · Enter to open Pit-Wall Inspector.",
            Style::default().fg(MUTED),
        ))
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(Span::styled(
            " SELECTED DRIVER ",
            Style::default().fg(MUTED),
        ));
    frame.render_widget(Paragraph::new(line).block(block), area);
}

fn format_sector_cell(sec: &F1Sector) -> Cell<'static> {
    if sec.stopped {
        return Cell::from(if sec.value.is_empty() {
            "STOP".to_string()
        } else {
            sec.value.clone()
        })
        .style(Style::default().fg(F1_RED).add_modifier(Modifier::BOLD));
    }
    if sec.value.is_empty() {
        return Cell::from("-").style(Style::default().fg(Color::DarkGray));
    }
    let style = if sec.overall_fastest {
        Style::default()
            .fg(PURPLE_BEST)
            .add_modifier(Modifier::BOLD)
    } else if sec.personal_fastest {
        Style::default().fg(GREEN_PB)
    } else {
        Style::default().fg(YELLOW_FLAG)
    };
    Cell::from(sec.value.clone()).style(style)
}

fn tyre_badge(compound: &str) -> (&'static str, Color) {
    match compound.to_uppercase().as_str() {
        "SOFT" => ("S", F1_RED),
        "MEDIUM" => ("M", YELLOW_FLAG),
        "HARD" => ("H", Color::White),
        "INTERMEDIATE" => ("I", GREEN_PB),
        "WET" => ("W", CYAN_ACCENT),
        other if other.starts_with('T') => ("T", Color::Gray),
        _ => ("?", Color::Gray),
    }
}

fn format_tyre_cell(compound: &str, age: Option<u32>) -> Cell<'static> {
    if compound.is_empty() {
        return Cell::from("-").style(Style::default().fg(Color::DarkGray));
    }
    let (letter, color) = tyre_badge(compound);
    let age_str = age.map(|a| format!(" {a}L")).unwrap_or_default();
    Cell::from(Line::from(vec![
        Span::styled(
            format!("({letter})"),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(age_str, Style::default().fg(MUTED)),
    ]))
}

fn f1_status_cell(d: &F1DriverRow) -> Cell<'static> {
    if d.retired {
        Cell::from("RET").style(Style::default().fg(F1_RED).add_modifier(Modifier::BOLD))
    } else if d.stopped {
        Cell::from("STOP").style(Style::default().fg(F1_RED))
    } else if d.in_pit {
        Cell::from("IN PIT").style(
            Style::default()
                .fg(CYAN_ACCENT)
                .add_modifier(Modifier::BOLD),
        )
    } else if d.pit_out {
        Cell::from("PIT OUT").style(Style::default().fg(YELLOW_FLAG))
    } else if d.knocked_out {
        Cell::from("OUT").style(Style::default().fg(MUTED))
    } else {
        Cell::from("TRACK").style(Style::default().fg(GREEN_PB))
    }
}

fn render_f1_race_control(frame: &mut Frame, area: Rect, ui: &UiState, f1: &F1State) {
    let lines: Vec<Line> = if f1.race_control.is_empty() {
        vec![Line::from(Span::styled(
            " No Race Control messages received yet.",
            Style::default().fg(MUTED),
        ))]
    } else {
        let start = ui
            .rc_scroll
            .min(f1.race_control.len().saturating_sub(1));
        f1.race_control
            .iter()
            .skip(start)
            .take(5)
            .map(format_rc_line)
            .collect()
    };

    let title = format!(
        " FIA RACE CONTROL ({} msgs · [m] hide · [l] full log · [[/]] scroll) ",
        f1.race_control.len()
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(Span::styled(
            title,
            Style::default()
                .fg(YELLOW_FLAG)
                .add_modifier(Modifier::BOLD),
        ));

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn format_rc_line(m: &crate::model::F1RaceControlMessage) -> Line<'static> {
    let flag_color = match m.flag.to_uppercase().as_str() {
        "GREEN" | "CLEAR" => GREEN_PB,
        "YELLOW" | "DOUBLE YELLOW" => YELLOW_FLAG,
        "RED" => F1_RED,
        "CHEQUERED" => Color::White,
        _ => CYAN_ACCENT,
    };
    let mut spans = vec![Span::styled(format!(" {} ", m.utc), Style::default().fg(MUTED))];
    if !m.flag.is_empty() {
        spans.push(Span::styled(
            format!("[{}] ", m.flag),
            Style::default().fg(flag_color).add_modifier(Modifier::BOLD),
        ));
    } else if !m.category.is_empty() {
        spans.push(Span::styled(
            format!("[{}] ", m.category),
            Style::default().fg(CYAN_ACCENT),
        ));
    }
    spans.push(Span::styled(
        m.message.clone(),
        Style::default().fg(Color::White),
    ));
    Line::from(spans)
}

fn render_motogp_full(
    frame: &mut Frame,
    area: Rect,
    ui: &mut UiState,
    motogp: &MotoGpState,
    rows: &[&MotoGpRiderRow],
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4), // Session & Circuit banner
            Constraint::Min(10),   // Rider timing tower
            Constraint::Length(3), // Selected rider detail strip
        ])
        .split(area);

    render_motogp_banner(frame, chunks[0], motogp);
    ui.regions.motogp_table_area = chunks[1];
    render_motogp_table(frame, chunks[1], ui, motogp, rows, false, true);
    render_motogp_selected_strip(frame, chunks[2], ui, motogp, rows);
}

fn render_motogp_selected_strip(
    frame: &mut Frame,
    area: Rect,
    ui: &UiState,
    motogp: &MotoGpState,
    rows: &[&MotoGpRiderRow],
) {
    let line = if let Some(r) = ui.motogp_table.selected().and_then(|i| rows.get(i)).copied() {
        let track_state = match r.trac_status.as_str() {
            "B" => "IN BOX",
            "G" => "GREEN / ON TRACK",
            "Y" => "YELLOW SECTOR",
            "R" => "RED FLAG",
            other if !other.is_empty() => other,
            _ => "—",
        };
        let mut spans = vec![
            Span::styled(
                format!(" #{} {} ", r.number, r.full_name),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("({})  ", r.nation), Style::default().fg(MUTED)),
            Span::styled("TEAM ", Style::default().fg(MUTED)),
            Span::styled(r.team_name.clone(), Style::default().fg(CYAN_ACCENT)),
            Span::styled("  BIKE ", Style::default().fg(MUTED)),
            Span::styled(r.bike_name.clone(), Style::default().fg(Color::White)),
            Span::styled("  TRACK ", Style::default().fg(MUTED)),
            Span::styled(track_state, Style::default().fg(YELLOW_FLAG)),
        ];
        if let Some(cref) = ui
            .compare_motogp
            .as_deref()
            .and_then(|n| motogp.riders.iter().find(|x| x.number == n))
        {
            if cref.number != r.number {
                if let (Some(t), Some(rt)) =
                    (parse_lap_time(&r.best_lap), parse_lap_time(&cref.best_lap))
                {
                    let delta = t - rt;
                    spans.push(Span::styled(
                        format!("  │ vs {}: ", cref.short_name),
                        Style::default().fg(MUTED),
                    ));
                    spans.push(Span::styled(
                        format_delta_secs(delta),
                        Style::default()
                            .fg(if delta <= 0.0 { GREEN_PB } else { F1_RED })
                            .add_modifier(Modifier::BOLD),
                    ));
                }
            }
        }
        spans.push(Span::styled(
            "  │ Enter: Inspector  f: ★  c: Compare",
            Style::default().fg(MUTED),
        ));
        Line::from(spans)
    } else {
        Line::from(Span::styled(
            " Use ↑/↓ to inspect a rider · Enter for Rider Inspector.",
            Style::default().fg(MUTED),
        ))
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(Span::styled(
            " SELECTED RIDER ",
            Style::default().fg(MUTED),
        ));
    frame.render_widget(Paragraph::new(line).block(block), area);
}

fn render_motogp_banner(frame: &mut Frame, area: Rect, motogp: &MotoGpState) {
    let s = &motogp.session;
    let title_str = if s.event_name.is_empty() {
        "Connecting to Official MotoGP Live Timing...".to_string()
    } else {
        format!(
            "{} — {} {}",
            s.event_name,
            if s.category.is_empty() {
                "MotoGP"
            } else {
                &s.category
            },
            if !s.session_shortname.is_empty() {
                format!("({})", s.session_shortname)
            } else {
                s.session_name.clone()
            }
        )
    };

    let status_color = match s.session_status_id.as_str() {
        "S" => GREEN_PB,
        "R" => F1_RED,
        "I" => YELLOW_FLAG,
        _ => CYAN_ACCENT,
    };

    let mut line1_spans = vec![
        Span::styled(
            format!(" {title_str} "),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!(
                " {} ",
                if s.session_status_name.is_empty() {
                    "—"
                } else {
                    &s.session_status_name
                }
            ),
            Style::default()
                .fg(Color::Black)
                .bg(status_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  REM: {}  DATE: {}", s.remaining, s.date_formatted),
            Style::default().fg(Color::Gray),
        ),
    ];

    if let Some((name, lap, lap_num)) = &motogp.fastest_lap_holder {
        line1_spans.push(Span::raw("  │  "));
        line1_spans.push(Span::styled(
            format!("⚡ {name} {lap} (L{lap_num})"),
            Style::default()
                .fg(PURPLE_BEST)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let mut circuit_parts = vec![
        Span::styled(" CIRCUIT ", Style::default().fg(MUTED)),
        Span::styled(
            if s.circuit_name.is_empty() {
                "—".to_string()
            } else if s.country.is_empty() {
                s.circuit_name.clone()
            } else {
                format!("{} ({})", s.circuit_name, s.country)
            },
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    if let Some(len) = s.circuit_length_m {
        circuit_parts.push(Span::styled("  LEN ", Style::default().fg(MUTED)));
        circuit_parts.push(Span::styled(
            format!("{:.2} km", len as f64 / 1000.0),
            Style::default().fg(Color::White),
        ));
    }
    if let Some(str_m) = s.longest_straight_m {
        circuit_parts.push(Span::styled("  STRAIGHT ", Style::default().fg(MUTED)));
        circuit_parts.push(Span::styled(
            format!("{str_m}m"),
            Style::default().fg(Color::White),
        ));
    }
    if let (Some(l), Some(r)) = (&s.left_corners, &s.right_corners) {
        circuit_parts.push(Span::styled("  CORNERS ", Style::default().fg(MUTED)));
        circuit_parts.push(Span::styled(
            format!("{l}L / {r}R"),
            Style::default().fg(Color::White),
        ));
    }
    circuit_parts.push(Span::styled(
        format!("   │  Polls: {}", motogp.polls_completed),
        Style::default().fg(MUTED),
    ));

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(MOTOGP_ORANGE))
        .title(Span::styled(
            " MOTOGP SESSION ",
            Style::default()
                .fg(MOTOGP_ORANGE)
                .add_modifier(Modifier::BOLD),
        ));

    frame.render_widget(
        Paragraph::new(vec![Line::from(line1_spans), Line::from(circuit_parts)]).block(block),
        area,
    );
}

fn render_motogp_table(
    frame: &mut Frame,
    area: Rect,
    ui: &mut UiState,
    motogp: &MotoGpState,
    visible_rows: &[&MotoGpRiderRow],
    compact: bool,
    focused: bool,
) {
    let border_color = if focused {
        MOTOGP_ORANGE
    } else {
        Color::DarkGray
    };

    if visible_rows.is_empty() {
        let msg = if !motogp.riders.is_empty() {
            "No MotoGP riders match the current filter. Press [Esc] to clear or [F] to show all."
        } else {
            "Fetching live timing from api.motogp.pulselive.com...\nPress [r] to refresh immediately."
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(" MOTOGP TIMING TOWER ");
        frame.render_widget(
            Paragraph::new(msg)
                .style(Style::default().fg(MUTED))
                .block(block)
                .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }

    let compare_ref = ui
        .compare_motogp
        .as_deref()
        .and_then(|num| motogp.riders.iter().find(|r| r.number == num));

    let header_style = Style::default()
        .fg(Color::Gray)
        .add_modifier(Modifier::BOLD);

    let gap_header = if let Some(cref) = compare_ref {
        format!("Δ#{}", cref.number)
    } else {
        "GAP 1ST".to_string()
    };

    let (headers, widths): (Vec<String>, Vec<Constraint>) = if compact {
        (
            vec![
                "POS".into(),
                "#".into(),
                "RIDER".into(),
                "BIKE".into(),
                "BEST LAP".into(),
                gap_header,
                "STATUS".into(),
            ],
            vec![
                Constraint::Length(4),
                Constraint::Length(3),
                Constraint::Length(14),
                Constraint::Length(8),
                Constraint::Length(10),
                Constraint::Length(9),
                Constraint::Min(6),
            ],
        )
    } else {
        (
            vec![
                "POS".into(),
                "#".into(),
                "RIDER".into(),
                "NAT".into(),
                "BIKE".into(),
                "TEAM".into(),
                "BEST LAP".into(),
                gap_header,
                "GAP PREV".into(),
                "LAST LAP".into(),
                "LAPS".into(),
                "STATUS".into(),
            ],
            vec![
                Constraint::Length(4),
                Constraint::Length(3),
                Constraint::Length(16),
                Constraint::Length(4),
                Constraint::Length(9),
                Constraint::Length(23),
                Constraint::Length(10),
                Constraint::Length(9),
                Constraint::Length(8),
                Constraint::Length(10),
                Constraint::Length(6),
                Constraint::Min(8),
            ],
        )
    };

    let header = Row::new(headers.into_iter().map(Cell::from))
        .style(header_style)
        .bottom_margin(1);

    let rows: Vec<Row> = visible_rows
        .iter()
        .map(|r| {
            let pinned = ui.pinned_motogp.contains(&r.number);
            let is_ref = compare_ref.is_some_and(|c| c.number == r.number);
            build_motogp_row(r, compact, pinned, is_ref, compare_ref)
        })
        .collect();

    let mut title = format!(
        " MOTOGP TIMING TOWER ({} riders) · SORT: {} ",
        visible_rows.len(),
        ui.sort_mode.label_motogp()
    );
    if let Some(cref) = compare_ref {
        title.push_str(&format!("· COMPARE: {} ", cref.short_name));
    }

    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color))
                .title(Span::styled(
                    title,
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                )),
        )
        .row_highlight_style(
            Style::default()
                .bg(ROW_HIGHLIGHT_BG)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▸");

    frame.render_stateful_widget(table, area, &mut ui.motogp_table);
}

fn build_motogp_row(
    r: &MotoGpRiderRow,
    compact: bool,
    pinned: bool,
    is_compare_ref: bool,
    compare_ref: Option<&MotoGpRiderRow>,
) -> Row<'static> {
    let pos_text = if r.pos > 0 {
        format!("P{}", r.pos)
    } else {
        "NC".to_string()
    };

    let team_col = rgb_or(r.color, Color::White);
    let mut r_spans = vec![Span::styled("▌", Style::default().fg(team_col))];
    if pinned {
        r_spans.push(Span::styled("★", Style::default().fg(GOLD_STAR)));
    } else if is_compare_ref {
        r_spans.push(Span::styled("◆", Style::default().fg(CYAN_ACCENT)));
    } else {
        r_spans.push(Span::raw(" "));
    }
    r_spans.push(Span::styled(
        truncate_str(&r.short_name, if compact { 10 } else { 13 }),
        Style::default()
            .fg(if r.pos <= 0 { MUTED } else { Color::White })
            .add_modifier(Modifier::BOLD),
    ));
    let rider_cell = Cell::from(Line::from(r_spans));

    let best_style = if r.best_lap_overall_fastest {
        Style::default()
            .fg(PURPLE_BEST)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(CYAN_ACCENT)
    };

    let gap_cell = if let Some(cref) = compare_ref {
        if is_compare_ref {
            Cell::from("REF").style(
                Style::default()
                    .fg(CYAN_ACCENT)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            match (parse_lap_time(&r.best_lap), parse_lap_time(&cref.best_lap)) {
                (Some(t), Some(rt)) => {
                    let delta = t - rt;
                    let col = if delta < -0.0005 {
                        GREEN_PB
                    } else if delta > 0.0005 {
                        F1_RED
                    } else {
                        Color::White
                    };
                    Cell::from(format_delta_secs(delta)).style(Style::default().fg(col))
                }
                _ => Cell::from("-").style(Style::default().fg(MUTED)),
            }
        }
    } else {
        let gap_first = if r.pos == 1 {
            "LEADER".to_string()
        } else if r.pos <= 0 || r.gap_first == "0.000" {
            "-".to_string()
        } else {
            format!("+{}", r.gap_first)
        };
        Cell::from(gap_first).style(Style::default().fg(YELLOW_FLAG))
    };

    let gap_prev = if r.pos <= 1 || r.gap_prev == "0.000" {
        "-".to_string()
    } else {
        format!("+{}", r.gap_prev)
    };

    let status_cell = if r.pos <= 0 || r.status_name == "NC" {
        Cell::from("NC").style(Style::default().fg(MUTED))
    } else if r.on_pit {
        Cell::from("IN PIT").style(
            Style::default()
                .fg(CYAN_ACCENT)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Cell::from("TRACK").style(Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD))
    };

    let row = if compact {
        Row::new(vec![
            Cell::from(pos_text).style(
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Cell::from(r.number.clone()).style(Style::default().fg(MUTED)),
            rider_cell,
            Cell::from(truncate_str(&r.bike_name, 7)).style(Style::default().fg(Color::Gray)),
            Cell::from(r.best_lap.clone()).style(best_style),
            gap_cell,
            status_cell,
        ])
    } else {
        Row::new(vec![
            Cell::from(pos_text).style(
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Cell::from(r.number.clone()).style(Style::default().fg(MUTED)),
            rider_cell,
            Cell::from(r.nation.clone()).style(Style::default().fg(MUTED)),
            Cell::from(truncate_str(&r.bike_name, 8)).style(Style::default().fg(Color::White)),
            Cell::from(truncate_str(&r.team_name, 22)).style(Style::default().fg(MUTED)),
            Cell::from(r.best_lap.clone()).style(best_style),
            gap_cell,
            Cell::from(gap_prev).style(Style::default().fg(Color::Gray)),
            Cell::from(r.last_lap.clone()).style(Style::default().fg(Color::White)),
            Cell::from(format!("{}/{}", r.best_lap_num, r.total_laps))
                .style(Style::default().fg(MUTED)),
            status_cell,
        ])
    };

    if pinned {
        row.style(Style::default().bg(PINNED_ROW_BG))
    } else {
        row
    }
}

fn render_split_view(
    frame: &mut Frame,
    area: Rect,
    ui: &mut UiState,
    f1: &F1State,
    f1_rows: &[&F1DriverRow],
    motogp: &MotoGpState,
    mgp_rows: &[&MotoGpRiderRow],
) {
    let dir = if area.width >= 115 {
        Direction::Horizontal
    } else {
        Direction::Vertical
    };

    let panes = Layout::default()
        .direction(dir)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    let f1_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(4), Constraint::Min(6)])
        .split(panes[0]);
    render_f1_session_banner(frame, f1_chunks[0], f1);
    ui.regions.f1_table_area = f1_chunks[1];
    render_f1_table(
        frame,
        f1_chunks[1],
        ui,
        f1,
        f1_rows,
        true,
        ui.split_focus == SplitFocus::Formula1,
    );

    let mgp_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(4), Constraint::Min(6)])
        .split(panes[1]);
    render_motogp_banner(frame, mgp_chunks[0], motogp);
    ui.regions.motogp_table_area = mgp_chunks[1];
    render_motogp_table(
        frame,
        mgp_chunks[1],
        ui,
        motogp,
        mgp_rows,
        true,
        ui.split_focus == SplitFocus::MotoGp,
    );
}

fn render_inspector_modal(
    frame: &mut Frame,
    area: Rect,
    ui: &UiState,
    f1: &F1State,
    f1_rows: &[&F1DriverRow],
    motogp: &MotoGpState,
    mgp_rows: &[&MotoGpRiderRow],
) {
    let popup = centered_rect(72, 68, area);
    frame.render_widget(Clear, popup);

    if ui.is_f1_focused() {
        let Some(d) = ui.f1_table.selected().and_then(|i| f1_rows.get(i)).copied() else {
            return;
        };
        let team_col = rgb_or(d.team_color, F1_RED);
        let grid_txt = match (d.grid_position, d.position_gain) {
            (Some(g), Some(gain)) if gain > 0 => format!("Grid P{g}  (▲+{gain})"),
            (Some(g), Some(gain)) if gain < 0 => format!("Grid P{g}  (▼{gain})"),
            (Some(g), _) => format!("Grid P{g}  (—)"),
            _ => "Grid —".to_string(),
        };

        let mut lines = vec![
            Line::from(vec![
                Span::styled("▌ ", Style::default().fg(team_col)),
                Span::styled(
                    format!("P{}  #{} {} ({})", d.position_str, d.racing_number, d.full_name, d.tla),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("   "),
                Span::styled(d.team_name.clone(), Style::default().fg(team_col).add_modifier(Modifier::BOLD)),
            ]),
            Line::from(vec![
                Span::styled(format!("  {grid_txt}   │  Laps: "), Style::default().fg(MUTED)),
                Span::styled(
                    d.laps_completed.map(|l| l.to_string()).unwrap_or_else(|| "-".into()),
                    Style::default().fg(Color::White),
                ),
                Span::styled("   │  Pit Stops: ", Style::default().fg(MUTED)),
                Span::styled(
                    d.stints.saturating_sub(1).to_string(),
                    Style::default().fg(Color::White),
                ),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("  TIMING      ", Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD)),
                Span::styled("Best: ", Style::default().fg(MUTED)),
                Span::styled(
                    if d.best_lap.is_empty() { "-".into() } else { d.best_lap.clone() },
                    Style::default()
                        .fg(if d.best_lap_overall_fastest { PURPLE_BEST } else { CYAN_ACCENT })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    d.best_lap_num.map(|l| format!(" (L{l})")).unwrap_or_default(),
                    Style::default().fg(MUTED),
                ),
                Span::styled("   Last: ", Style::default().fg(MUTED)),
                Span::styled(
                    if d.last_lap.is_empty() { "-".into() } else { d.last_lap.clone() },
                    Style::default().fg(Color::White),
                ),
                Span::styled(
                    match (parse_lap_time(&d.last_lap), parse_lap_time(&d.best_lap)) {
                        (Some(l), Some(b)) => format!(" ({} vs PB)", format_delta_secs(l - b)),
                        _ => String::new(),
                    },
                    Style::default().fg(MUTED),
                ),
            ]),
            Line::from(vec![
                Span::styled("  SPEED TRAPS ", Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD)),
                Span::styled("I1: ", Style::default().fg(MUTED)),
                Span::styled(non_empty_or(&d.speeds.i1, "-"), Style::default().fg(Color::White)),
                Span::styled("   I2: ", Style::default().fg(MUTED)),
                Span::styled(non_empty_or(&d.speeds.i2, "-"), Style::default().fg(Color::White)),
                Span::styled("   FL: ", Style::default().fg(MUTED)),
                Span::styled(non_empty_or(&d.speeds.fl, "-"), Style::default().fg(Color::White)),
                Span::styled("   ST: ", Style::default().fg(MUTED)),
                Span::styled(
                    format!("{} km/h", non_empty_or(&d.speeds.st, "-")),
                    Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "  SECTORS & MINI-SECTORS",
                Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD),
            )),
        ];

        for (idx, sec) in d.sectors.iter().enumerate() {
            let mut spans = vec![
                Span::styled(format!("    S{}: ", idx + 1), Style::default().fg(MUTED)),
                Span::styled(
                    format!("{:<9}", if sec.value.is_empty() { "-" } else { &sec.value }),
                    Style::default()
                        .fg(if sec.overall_fastest {
                            PURPLE_BEST
                        } else if sec.personal_fastest {
                            GREEN_PB
                        } else {
                            YELLOW_FLAG
                        })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(" "),
            ];
            if sec.segments.is_empty() {
                spans.push(Span::styled("no mini-sector data", Style::default().fg(Color::DarkGray)));
            } else {
                for seg in &sec.segments {
                    let c = match seg {
                        F1MiniSectorStatus::Purple => PURPLE_BEST,
                        F1MiniSectorStatus::Green => GREEN_PB,
                        F1MiniSectorStatus::Yellow => YELLOW_FLAG,
                        F1MiniSectorStatus::PitLane => CYAN_ACCENT,
                        F1MiniSectorStatus::Empty => Color::DarkGray,
                    };
                    spans.push(Span::styled("■ ", Style::default().fg(c)));
                }
            }
            lines.push(Line::from(spans));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  TYRE STINT STRATEGY",
            Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD),
        )));
        if d.stint_history.is_empty() {
            lines.push(Line::from(Span::styled(
                "    No tyre stint history available.",
                Style::default().fg(MUTED),
            )));
        } else {
            let mut stint_spans = vec![Span::raw("    ")];
            for (i, st) in d.stint_history.iter().enumerate() {
                if i > 0 {
                    stint_spans.push(Span::styled("  →  ", Style::default().fg(MUTED)));
                }
                stint_spans.extend(format_stint_spans(i + 1, st));
            }
            lines.push(Line::from(stint_spans));
        }

        // Head-to-head comparison if compare anchor is set
        if let Some(cref) = ui
            .compare_f1
            .as_deref()
            .and_then(|n| f1.drivers.iter().find(|x| x.racing_number == n))
        {
            if cref.racing_number != d.racing_number {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    format!("  HEAD-TO-HEAD vs {} ({})", cref.tla, cref.full_name),
                    Style::default()
                        .fg(CYAN_ACCENT)
                        .add_modifier(Modifier::BOLD),
                )));
                let best_cmp = match (parse_lap_time(&d.best_lap), parse_lap_time(&cref.best_lap)) {
                    (Some(a), Some(b)) => format_delta_secs(a - b),
                    _ => "-".to_string(),
                };
                let last_cmp = match (parse_lap_time(&d.last_lap), parse_lap_time(&cref.last_lap)) {
                    (Some(a), Some(b)) => format_delta_secs(a - b),
                    _ => "-".to_string(),
                };
                let mut s_deltas = Vec::new();
                for idx in 0..3 {
                    let sd = match (
                        parse_lap_time(&d.sectors[idx].value),
                        parse_lap_time(&cref.sectors[idx].value),
                    ) {
                        (Some(a), Some(b)) => format!("S{}: {}", idx + 1, format_delta_secs(a - b)),
                        _ => format!("S{}: -", idx + 1),
                    };
                    s_deltas.push(sd);
                }
                lines.push(Line::from(format!(
                    "    Best Δ: {best_cmp}   │   Last Δ: {last_cmp}   │   {}",
                    s_deltas.join("  ")
                )));
            }
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(team_col))
            .title(Span::styled(
                " PIT-WALL DRIVER INSPECTOR (Enter / Esc to close · ↑/↓ switch driver) ",
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ));
        frame.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), popup);
    } else {
        let Some(r) = ui.motogp_table.selected().and_then(|i| mgp_rows.get(i)).copied() else {
            return;
        };
        let team_col = rgb_or(r.color, MOTOGP_ORANGE);
        let pos_str = if r.pos > 0 {
            format!("P{}", r.pos)
        } else {
            "NC".to_string()
        };
        let last_vs_pb = match (parse_lap_time(&r.last_lap), parse_lap_time(&r.best_lap)) {
            (Some(l), Some(b)) => format!(" ({} vs PB)", format_delta_secs(l - b)),
            _ => String::new(),
        };

        let mut lines = vec![
            Line::from(vec![
                Span::styled("▌ ", Style::default().fg(team_col)),
                Span::styled(
                    format!("{pos_str}  #{} {} ({})", r.number, r.full_name, r.nation),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("  TEAM  ", Style::default().fg(MUTED)),
                Span::styled(r.team_name.clone(), Style::default().fg(CYAN_ACCENT)),
                Span::styled("   BIKE  ", Style::default().fg(MUTED)),
                Span::styled(r.bike_name.clone(), Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("  BEST LAP  ", Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD)),
                Span::styled(
                    r.best_lap.clone(),
                    Style::default()
                        .fg(if r.best_lap_overall_fastest { PURPLE_BEST } else { CYAN_ACCENT })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  (on Lap {} of {})", r.best_lap_num, r.total_laps),
                    Style::default().fg(MUTED),
                ),
            ]),
            Line::from(vec![
                Span::styled("  LAST LAP  ", Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD)),
                Span::styled(r.last_lap.clone(), Style::default().fg(Color::White)),
                Span::styled(last_vs_pb, Style::default().fg(MUTED)),
            ]),
            Line::from(vec![
                Span::styled("  GAPS      ", Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!(
                        "To 1st: {}   │   To Prev: {}",
                        if r.pos == 1 { "LEADER".into() } else { format!("+{}", r.gap_first) },
                        if r.pos <= 1 { "-".into() } else { format!("+{}", r.gap_prev) }
                    ),
                    Style::default().fg(Color::White),
                ),
            ]),
            Line::from(vec![
                Span::styled("  STATUS    ", Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!(
                        "{}  (Class: {} · Track code: {})",
                        if r.on_pit { "IN PIT / BOX" } else { "ON TRACK" },
                        r.status_name,
                        r.trac_status
                    ),
                    Style::default().fg(Color::White),
                ),
            ]),
        ];

        if let Some(cref) = ui
            .compare_motogp
            .as_deref()
            .and_then(|n| motogp.riders.iter().find(|x| x.number == n))
        {
            if cref.number != r.number {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    format!("  HEAD-TO-HEAD vs #{} {}", cref.number, cref.full_name),
                    Style::default()
                        .fg(CYAN_ACCENT)
                        .add_modifier(Modifier::BOLD),
                )));
                let best_cmp = match (parse_lap_time(&r.best_lap), parse_lap_time(&cref.best_lap)) {
                    (Some(a), Some(b)) => format_delta_secs(a - b),
                    _ => "-".to_string(),
                };
                let last_cmp = match (parse_lap_time(&r.last_lap), parse_lap_time(&cref.last_lap)) {
                    (Some(a), Some(b)) => format_delta_secs(a - b),
                    _ => "-".to_string(),
                };
                lines.push(Line::from(format!(
                    "    Best Δ: {best_cmp}   │   Last Δ: {last_cmp}   │   Laps: {} vs {}",
                    r.total_laps, cref.total_laps
                )));
            }
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(team_col))
            .title(Span::styled(
                " PIT-WALL RIDER INSPECTOR (Enter / Esc to close · ↑/↓ switch rider) ",
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ));
        frame.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), popup);
    }
}

fn format_stint_spans(idx: usize, st: &F1Stint) -> Vec<Span<'static>> {
    let (letter, col) = tyre_badge(&st.compound);
    let laps = st.total_laps.map(|l| format!(" {l}L")).unwrap_or_default();
    let tag = if st.new_tyre { " NEW" } else { "" };
    vec![
        Span::styled(format!("#{idx} "), Style::default().fg(MUTED)),
        Span::styled(
            format!("({letter})"),
            Style::default().fg(col).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("{laps}{tag}"), Style::default().fg(Color::White)),
    ]
}

fn render_rc_modal(frame: &mut Frame, area: Rect, ui: &UiState, f1: &F1State) {
    let popup = centered_rect(82, 75, area);
    frame.render_widget(Clear, popup);

    let max_lines = popup.height.saturating_sub(2) as usize;
    let start = ui
        .rc_scroll
        .min(f1.race_control.len().saturating_sub(1));
    let lines: Vec<Line> = if f1.race_control.is_empty() {
        vec![Line::from(Span::styled(
            " No FIA Race Control messages received yet.",
            Style::default().fg(MUTED),
        ))]
    } else {
        f1.race_control
            .iter()
            .skip(start)
            .take(max_lines.max(1))
            .map(format_rc_line)
            .collect()
    };

    let title = format!(
        " FIA RACE CONTROL LOG ({}/{} · ↑/↓ scroll · Esc / l to close) ",
        start.saturating_add(1).min(f1.race_control.len()),
        f1.race_control.len()
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(YELLOW_FLAG))
        .title(Span::styled(
            title,
            Style::default()
                .fg(YELLOW_FLAG)
                .add_modifier(Modifier::BOLD),
        ));
    frame.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), popup);
}

fn render_footer(
    frame: &mut Frame,
    area: Rect,
    ui: &UiState,
    f1: &F1State,
    motogp: &MotoGpState,
) {
    let status_right = if let Some(toast) = ui.active_toast() {
        Span::styled(
            toast.to_string(),
            Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD),
        )
    } else {
        let sync = match ui.active_tab {
            ActiveTab::Formula1 => f1
                .last_update
                .map(|t| format!("F1 {}", t.format("%H:%M:%S UTC")))
                .unwrap_or_else(|| "F1 awaiting".to_string()),
            ActiveTab::MotoGp => motogp
                .last_update
                .map(|t| format!("MotoGP {}", t.format("%H:%M:%S UTC")))
                .unwrap_or_else(|| "MotoGP awaiting".to_string()),
            ActiveTab::Split => format!(
                "Pane: {} (Tab)",
                match ui.split_focus {
                    SplitFocus::Formula1 => "F1",
                    SplitFocus::MotoGp => "MotoGP",
                }
            ),
        };
        Span::styled(sync, Style::default().fg(MUTED))
    };

    let line = Line::from(vec![
        Span::styled(" [1-3]", Style::default().fg(F1_RED).add_modifier(Modifier::BOLD)),
        Span::raw(" View "),
        Span::styled("[Enter]", Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD)),
        Span::raw(" Inspect "),
        Span::styled("[/]", Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD)),
        Span::raw(" Filter "),
        Span::styled("[s]", Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD)),
        Span::raw(" Sort "),
        Span::styled("[f]", Style::default().fg(GOLD_STAR).add_modifier(Modifier::BOLD)),
        Span::raw(" ★ "),
        Span::styled("[c]", Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD)),
        Span::raw(" Compare "),
        Span::styled("[Space]", Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD)),
        Span::raw(" Pause "),
        Span::styled("[e]", Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD)),
        Span::raw(" CSV "),
        Span::styled("[?]", Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
        Span::raw(" Help "),
        Span::styled("[q]", Style::default().fg(F1_RED).add_modifier(Modifier::BOLD)),
        Span::raw(" Quit │ "),
        status_right,
    ]);

    let p = Paragraph::new(line).block(
        Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(p, area);
}

fn render_help_modal(frame: &mut Frame, area: Rect) {
    let popup = centered_rect(72, 72, area);
    frame.render_widget(Clear, popup);

    let text = vec![
        Line::from(Span::styled(
            "PITWALL — Official F1 & MotoGP Live Timing",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Navigation & Views:",
            Style::default()
                .fg(CYAN_ACCENT)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from("  1 / 2 / 3      Switch between Formula 1, MotoGP, and Split Pit-Wall (or click tabs)"),
        Line::from("  Tab            Switch focused pane in Split view / cycle tabs"),
        Line::from("  ↑/↓ or j/k     Scroll driver / rider table (mouse wheel & click also supported)"),
        Line::from("  Enter          Open Pit-Wall Inspector (stint history, mini-sectors, speeds, H2H)"),
        Line::from(""),
        Line::from(Span::styled(
            "Analysis & Pit-Wall Tools:",
            Style::default()
                .fg(YELLOW_FLAG)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from("  /              Live search & filter by driver, team, bike, number, or tyre"),
        Line::from("  s              Cycle sort order (Position → Best Lap → Last Lap → Speed/Laps)"),
        Line::from("  f / F          Pin favorite driver/rider (★) / toggle Favorites-only filter"),
        Line::from("  c              Set/clear Head-to-Head compare anchor (◆) for live lap deltas"),
        Line::from("  Space          Pause / freeze live updates on screen (stream stays connected)"),
        Line::from("  e              Export current timing tower to a timestamped CSV file"),
        Line::from("  m / l / [/]    Toggle Race Control panel / open full scrollable log / scroll inline"),
        Line::from("  b              Toggle terminal bell alerts for flags & new purple fastest laps"),
        Line::from("  r              Force immediate reconnect / refresh on both feeds"),
        Line::from("  ? / Esc / q    Help / close modal / quit PitWall"),
        Line::from(""),
        Line::from(vec![
            Span::styled("Colors: ", Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD)),
            Span::styled("Purple", Style::default().fg(PURPLE_BEST).add_modifier(Modifier::BOLD)),
            Span::raw("=Session Best  "),
            Span::styled("Green", Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD)),
            Span::raw("=Personal Best  "),
            Span::styled("Yellow", Style::default().fg(YELLOW_FLAG)),
            Span::raw("=Timed  "),
            Span::styled("★", Style::default().fg(GOLD_STAR)),
            Span::raw("=Pinned  "),
            Span::styled("◆", Style::default().fg(CYAN_ACCENT)),
            Span::raw("=Compare"),
        ]),
    ];

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN_ACCENT))
        .title(" HELP (press ? or Esc to close) ");

    frame.render_widget(Paragraph::new(text).block(block).wrap(Wrap { trim: false }), popup);
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}

fn connection_badge(conn: &ConnectionState) -> Span<'static> {
    match conn {
        ConnectionState::Live => Span::styled(
            "● LIVE",
            Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD),
        ),
        ConnectionState::Connected => Span::styled(
            "● CONNECTED",
            Style::default()
                .fg(CYAN_ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        ConnectionState::Connecting => Span::styled("○ CONNECTING", Style::default().fg(YELLOW_FLAG)),
        ConnectionState::Reconnecting(_) => {
            Span::styled("◌ RECONNECTING", Style::default().fg(MOTOGP_ORANGE))
        }
        ConnectionState::Error(_) => Span::styled(
            "✖ ERROR",
            Style::default().fg(F1_RED).add_modifier(Modifier::BOLD),
        ),
    }
}

fn track_status_pill(ts: &F1TrackStatus) -> Span<'static> {
    let (label, fg, bg) = match ts.code.as_str() {
        "1" => (" TRACK CLEAR ", Color::Black, GREEN_PB),
        "2" => (" YELLOW FLAG ", Color::Black, YELLOW_FLAG),
        "4" => (" SAFETY CAR ", Color::Black, MOTOGP_ORANGE),
        "5" => (" RED FLAG ", Color::White, F1_RED),
        "6" => (" VSC DEPLOYED ", Color::Black, YELLOW_FLAG),
        "7" => (" VSC ENDING ", Color::Black, YELLOW_FLAG),
        _ => (" TRACK STATUS ", Color::White, Color::DarkGray),
    };
    Span::styled(
        label,
        Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD),
    )
}

fn rgb_or(opt: Option<RgbColor>, fallback: Color) -> Color {
    opt.map(|c| Color::Rgb(c.r, c.g, c.b)).unwrap_or(fallback)
}

fn non_empty_or<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.is_empty() { fallback } else { s }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
