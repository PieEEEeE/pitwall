use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Wrap,
};

use crate::model::{
    ConnectionState, F1DriverRow, F1Sector, F1State, F1TrackStatus, MotoGpRiderRow, MotoGpState,
    RgbColor,
};

const F1_RED: Color = Color::Rgb(225, 6, 0);
const MOTOGP_ORANGE: Color = Color::Rgb(255, 92, 0);
const PURPLE_BEST: Color = Color::Rgb(192, 92, 255);
const GREEN_PB: Color = Color::Rgb(50, 215, 75);
const YELLOW_FLAG: Color = Color::Rgb(255, 214, 10);
const CYAN_ACCENT: Color = Color::Rgb(56, 189, 248);
const MUTED: Color = Color::Rgb(140, 148, 160);
const ROW_HIGHLIGHT_BG: Color = Color::Rgb(38, 44, 58);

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

pub struct UiState {
    pub active_tab: ActiveTab,
    pub split_focus: SplitFocus,
    pub show_race_control: bool,
    pub show_help: bool,
    pub f1_table: TableState,
    pub motogp_table: TableState,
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
            show_race_control: true,
            show_help: false,
            f1_table,
            motogp_table,
        }
    }
}

impl UiState {
    pub fn move_selection(&mut self, delta: isize, f1_len: usize, motogp_len: usize) {
        let target = match self.active_tab {
            ActiveTab::Formula1 => (&mut self.f1_table, f1_len),
            ActiveTab::MotoGp => (&mut self.motogp_table, motogp_len),
            ActiveTab::Split => match self.split_focus {
                SplitFocus::Formula1 => (&mut self.f1_table, f1_len),
                SplitFocus::MotoGp => (&mut self.motogp_table, motogp_len),
            },
        };
        let (table, len) = target;
        if len == 0 {
            table.select(None);
            return;
        }
        let cur = table.selected().unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
        table.select(Some(next));
    }
}

pub fn render(frame: &mut Frame, ui: &mut UiState, f1: &F1State, motogp: &MotoGpState) {
    let area = frame.area();
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Top header & tabs
            Constraint::Min(10),   // Main timing viewport
            Constraint::Length(2), // Bottom keybinds & status bar
        ])
        .split(area);

    render_top_bar(frame, root[0], ui, f1, motogp);

    match ui.active_tab {
        ActiveTab::Formula1 => render_f1_full(frame, root[1], ui, f1),
        ActiveTab::MotoGp => render_motogp_full(frame, root[1], ui, motogp),
        ActiveTab::Split => render_split_view(frame, root[1], ui, f1, motogp),
    }

    render_footer(frame, root[2], ui, f1, motogp);

    if ui.show_help {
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

    let line = Line::from(vec![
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
        Span::raw("   │  F1: "),
        f1_badge,
        Span::raw("  │  MotoGP: "),
        mgp_badge,
    ]);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(Span::styled(
            " Official F1 SignalR Core & MotoGP Pulselive Timing ",
            Style::default().fg(MUTED),
        ));

    let p = Paragraph::new(line).block(block);
    frame.render_widget(p, area);
}

fn render_f1_full(frame: &mut Frame, area: Rect, ui: &mut UiState, f1: &F1State) {
    let constraints = if ui.show_race_control {
        vec![
            Constraint::Length(4), // Session & Weather header
            Constraint::Min(10),   // Timing tower
            Constraint::Length(7), // Race Control messages
        ]
    } else {
        vec![
            Constraint::Length(4),
            Constraint::Min(10),
        ]
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    render_f1_session_banner(frame, chunks[0], f1);
    render_f1_table(frame, chunks[1], &mut ui.f1_table, f1, false, true);

    if ui.show_race_control && chunks.len() > 2 {
        render_f1_race_control(frame, chunks[2], f1);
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

    let line1 = Line::from(vec![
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
            format!("SESSION: {}", if f1.session.session_status.is_empty() { "—" } else { &f1.session.session_status }),
            Style::default().fg(CYAN_ACCENT),
        ),
    ]);

    let rain_text = if f1.weather.rainfall {
        Span::styled(" RAIN: WET ", Style::default().fg(Color::White).bg(Color::Blue).add_modifier(Modifier::BOLD))
    } else {
        Span::styled("DRY", Style::default().fg(GREEN_PB))
    };

    let weather_line = if f1.weather.air_temp.is_empty() {
        Line::from(vec![
            Span::styled(" Weather: ", Style::default().fg(MUTED)),
            Span::styled("Waiting for telemetry stream...", Style::default().fg(Color::DarkGray)),
        ])
    } else {
        Line::from(vec![
            Span::styled(" AIR ", Style::default().fg(MUTED)),
            Span::styled(format!("{}°C", f1.weather.air_temp), Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            Span::styled("  TRACK ", Style::default().fg(MUTED)),
            Span::styled(format!("{}°C", f1.weather.track_temp), Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD)),
            Span::styled("  HUM ", Style::default().fg(MUTED)),
            Span::styled(format!("{}%", f1.weather.humidity), Style::default().fg(Color::White)),
            Span::styled("  WIND ", Style::default().fg(MUTED)),
            Span::styled(format!("{} m/s", f1.weather.wind_speed), Style::default().fg(Color::White)),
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

    let p = Paragraph::new(vec![line1, weather_line]).block(block);
    frame.render_widget(p, area);
}

fn render_f1_table(
    frame: &mut Frame,
    area: Rect,
    table_state: &mut TableState,
    f1: &F1State,
    compact: bool,
    focused: bool,
) {
    let border_color = if focused { F1_RED } else { Color::DarkGray };

    if f1.drivers.is_empty() {
        let msg = match &f1.connection {
            ConnectionState::Connecting => {
                "Connecting to wss://livetiming.formula1.com/signalrcore...\nWaiting for initial SignalR Core subscription snapshot."
            }
            ConnectionState::Reconnecting(r) => {
                let _ = r;
                "Reconnecting to official F1 SignalR Core feed...\nPress [r] to retry immediately."
            }
            _ => "Connected to F1 Live Timing. No driver timing lines available yet for the current session.",
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(" F1 TIMING TOWER ");
        let p = Paragraph::new(msg)
            .style(Style::default().fg(MUTED))
            .block(block)
            .wrap(Wrap { trim: true });
        frame.render_widget(p, area);
        return;
    }

    let header_style = Style::default()
        .fg(Color::Gray)
        .add_modifier(Modifier::BOLD);

    let (headers, widths): (Vec<&str>, Vec<Constraint>) = if compact {
        (
            vec!["POS", "DRV", "TYRE", "GAP", "INT", "LAST LAP", "STATUS"],
            vec![
                Constraint::Length(4),
                Constraint::Length(7),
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
                "POS", "#", "DRIVER", "TEAM", "TYRE", "GAP", "INT", "LAST LAP", "BEST LAP",
                "S1", "S2", "S3", "SPD", "STATUS",
            ],
            vec![
                Constraint::Length(4),
                Constraint::Length(3),
                Constraint::Length(8),
                Constraint::Length(17),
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

    let rows: Vec<Row> = f1
        .drivers
        .iter()
        .map(|d| build_f1_row(d, compact))
        .collect();

    let title = format!(" F1 TIMING TOWER ({} drivers) ", f1.drivers.len());
    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color))
                .title(Span::styled(
                    title,
                    Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                )),
        )
        .row_highlight_style(Style::default().bg(ROW_HIGHLIGHT_BG).add_modifier(Modifier::BOLD))
        .highlight_symbol("▸");

    frame.render_stateful_widget(table, area, table_state);
}

fn build_f1_row(d: &F1DriverRow, compact: bool) -> Row<'static> {
    let team_col = rgb_or(d.team_color, Color::White);
    let driver_cell = Cell::from(Line::from(vec![
        Span::styled("▌", Style::default().fg(team_col)),
        Span::styled(
            format!(" {}", d.tla),
            Style::default()
                .fg(if d.retired || d.knocked_out { MUTED } else { Color::White })
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let tyre_cell = format_tyre_cell(&d.tyre_compound, d.tyre_age);

    let gap_text = if d.position == 1 && d.gap_to_leader.is_empty() {
        "LEADER".to_string()
    } else if d.gap_to_leader.is_empty() {
        "-".to_string()
    } else {
        d.gap_to_leader.clone()
    };

    let int_text = if d.position == 1 && d.interval.is_empty() {
        "-".to_string()
    } else if d.interval.is_empty() {
        "-".to_string()
    } else {
        d.interval.clone()
    };

    let last_lap_style = if d.last_lap_overall_fastest {
        Style::default().fg(PURPLE_BEST).add_modifier(Modifier::BOLD)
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

    if compact {
        Row::new(vec![
            Cell::from(pos_text).style(Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            driver_cell,
            tyre_cell,
            Cell::from(gap_text).style(Style::default().fg(YELLOW_FLAG)),
            Cell::from(int_text).style(Style::default().fg(Color::Gray)),
            last_lap_cell,
            status_cell,
        ])
    } else {
        Row::new(vec![
            Cell::from(pos_text).style(Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            Cell::from(d.racing_number.clone()).style(Style::default().fg(MUTED)),
            driver_cell,
            Cell::from(truncate_str(&d.team_name, 16)).style(Style::default().fg(MUTED)),
            tyre_cell,
            Cell::from(gap_text).style(Style::default().fg(YELLOW_FLAG)),
            Cell::from(int_text).style(Style::default().fg(Color::Gray)),
            last_lap_cell,
            Cell::from(if d.best_lap.is_empty() {
                "-".to_string()
            } else {
                d.best_lap.clone()
            })
            .style(if d.best_lap_overall_fastest {
                Style::default().fg(PURPLE_BEST).add_modifier(Modifier::BOLD)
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
    }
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
        Style::default().fg(PURPLE_BEST).add_modifier(Modifier::BOLD)
    } else if sec.personal_fastest {
        Style::default().fg(GREEN_PB)
    } else {
        Style::default().fg(YELLOW_FLAG)
    };
    Cell::from(sec.value.clone()).style(style)
}

fn format_tyre_cell(compound: &str, age: Option<u32>) -> Cell<'static> {
    let (letter, color) = match compound.to_uppercase().as_str() {
        "SOFT" => ("S", F1_RED),
        "MEDIUM" => ("M", YELLOW_FLAG),
        "HARD" => ("H", Color::White),
        "INTERMEDIATE" => ("I", GREEN_PB),
        "WET" => ("W", CYAN_ACCENT),
        "" => return Cell::from("-").style(Style::default().fg(Color::DarkGray)),
        other => (
            if other.starts_with('T') { "T" } else { "?" },
            Color::Gray,
        ),
    };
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
        Cell::from("IN PIT").style(Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD))
    } else if d.pit_out {
        Cell::from("PIT OUT").style(Style::default().fg(YELLOW_FLAG))
    } else if d.knocked_out {
        Cell::from("OUT").style(Style::default().fg(MUTED))
    } else {
        Cell::from("TRACK").style(Style::default().fg(GREEN_PB))
    }
}

fn render_f1_race_control(frame: &mut Frame, area: Rect, f1: &F1State) {
    let lines: Vec<Line> = if f1.race_control.is_empty() {
        vec![Line::from(Span::styled(
            " No Race Control messages received yet.",
            Style::default().fg(MUTED),
        ))]
    } else {
        f1.race_control
            .iter()
            .take(5)
            .map(|m| {
                let flag_color = match m.flag.to_uppercase().as_str() {
                    "GREEN" | "CLEAR" => GREEN_PB,
                    "YELLOW" | "DOUBLE YELLOW" => YELLOW_FLAG,
                    "RED" => F1_RED,
                    "CHEQUERED" => Color::White,
                    _ => CYAN_ACCENT,
                };
                let mut spans = vec![
                    Span::styled(format!(" {} ", m.utc), Style::default().fg(MUTED)),
                ];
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
                spans.push(Span::styled(m.message.clone(), Style::default().fg(Color::White)));
                Line::from(spans)
            })
            .collect()
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(Span::styled(
            " FIA RACE CONTROL (press [m] to hide) ",
            Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD),
        ));

    let p = Paragraph::new(lines).block(block);
    frame.render_widget(p, area);
}

fn render_motogp_full(frame: &mut Frame, area: Rect, ui: &mut UiState, motogp: &MotoGpState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4), // Session & Circuit banner
            Constraint::Min(10),   // Rider timing tower
            Constraint::Length(3), // Selected rider detail strip
        ])
        .split(area);

    render_motogp_banner(frame, chunks[0], motogp);
    render_motogp_table(frame, chunks[1], &mut ui.motogp_table, motogp, false, true);
    render_motogp_selected_strip(frame, chunks[2], &ui.motogp_table, motogp);
}

fn render_motogp_selected_strip(
    frame: &mut Frame,
    area: Rect,
    table_state: &TableState,
    motogp: &MotoGpState,
) {
    let line = if let Some(r) = table_state.selected().and_then(|i| motogp.riders.get(i)) {
        let track_state = match r.trac_status.as_str() {
            "B" => "IN BOX",
            "G" => "GREEN / ON TRACK",
            "Y" => "YELLOW SECTOR",
            "R" => "RED FLAG",
            other if !other.is_empty() => other,
            _ => "—",
        };
        Line::from(vec![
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
        ])
    } else {
        Line::from(Span::styled(
            " Use ↑/↓ to inspect a rider.",
            Style::default().fg(MUTED),
        ))
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(Span::styled(" SELECTED RIDER ", Style::default().fg(MUTED)));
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
            if s.category.is_empty() { "MotoGP" } else { &s.category },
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

    let line1 = Line::from(vec![
        Span::styled(
            format!(" {title_str} "),
            Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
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
            format!("   REM: {}   DATE: {}", s.remaining, s.date_formatted),
            Style::default().fg(Color::Gray),
        ),
    ]);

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
            Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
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
            Style::default().fg(MOTOGP_ORANGE).add_modifier(Modifier::BOLD),
        ));

    let p = Paragraph::new(vec![line1, Line::from(circuit_parts)]).block(block);
    frame.render_widget(p, area);
}

fn render_motogp_table(
    frame: &mut Frame,
    area: Rect,
    table_state: &mut TableState,
    motogp: &MotoGpState,
    compact: bool,
    focused: bool,
) {
    let border_color = if focused {
        MOTOGP_ORANGE
    } else {
        Color::DarkGray
    };

    if motogp.riders.is_empty() {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(" MOTOGP TIMING TOWER ");
        let p = Paragraph::new(
            "Fetching live timing from api.motogp.pulselive.com...\nPress [r] to refresh immediately.",
        )
        .style(Style::default().fg(MUTED))
        .block(block)
        .wrap(Wrap { trim: true });
        frame.render_widget(p, area);
        return;
    }

    let header_style = Style::default()
        .fg(Color::Gray)
        .add_modifier(Modifier::BOLD);

    let (headers, widths): (Vec<&str>, Vec<Constraint>) = if compact {
        (
            vec!["POS", "#", "RIDER", "BIKE", "BEST LAP", "GAP", "STATUS"],
            vec![
                Constraint::Length(4),
                Constraint::Length(3),
                Constraint::Length(13),
                Constraint::Length(8),
                Constraint::Length(10),
                Constraint::Length(8),
                Constraint::Min(6),
            ],
        )
    } else {
        (
            vec![
                "POS", "#", "RIDER", "NAT", "BIKE", "TEAM", "BEST LAP", "GAP 1ST", "GAP PREV",
                "LAST LAP", "LAPS", "STATUS",
            ],
            vec![
                Constraint::Length(4),
                Constraint::Length(3),
                Constraint::Length(15),
                Constraint::Length(4),
                Constraint::Length(9),
                Constraint::Length(24),
                Constraint::Length(10),
                Constraint::Length(8),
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

    let rows: Vec<Row> = motogp
        .riders
        .iter()
        .map(|r| build_motogp_row(r, compact))
        .collect();

    let title = format!(" MOTOGP TIMING TOWER ({} riders) ", motogp.riders.len());
    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color))
                .title(Span::styled(
                    title,
                    Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                )),
        )
        .row_highlight_style(Style::default().bg(ROW_HIGHLIGHT_BG).add_modifier(Modifier::BOLD))
        .highlight_symbol("▸");

    frame.render_stateful_widget(table, area, table_state);
}

fn build_motogp_row(r: &MotoGpRiderRow, compact: bool) -> Row<'static> {
    let pos_text = if r.pos > 0 {
        format!("P{}", r.pos)
    } else {
        "NC".to_string()
    };

    let team_col = rgb_or(r.color, Color::White);
    let rider_cell = Cell::from(Line::from(vec![
        Span::styled("▌", Style::default().fg(team_col)),
        Span::styled(
            format!(" {}", truncate_str(&r.short_name, if compact { 10 } else { 13 })),
            Style::default()
                .fg(if r.pos <= 0 { MUTED } else { Color::White })
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let best_style = if r.best_lap_overall_fastest {
        Style::default().fg(PURPLE_BEST).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(CYAN_ACCENT)
    };

    let gap_first = if r.pos == 1 {
        "LEADER".to_string()
    } else if r.pos <= 0 || r.gap_first == "0.000" {
        "-".to_string()
    } else {
        format!("+{}", r.gap_first)
    };

    let gap_prev = if r.pos <= 1 || r.gap_prev == "0.000" {
        "-".to_string()
    } else {
        format!("+{}", r.gap_prev)
    };

    let status_cell = if r.pos <= 0 || r.status_name == "NC" {
        Cell::from("NC").style(Style::default().fg(MUTED))
    } else if r.on_pit {
        Cell::from("IN PIT").style(Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD))
    } else {
        Cell::from("TRACK").style(Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD))
    };

    if compact {
        Row::new(vec![
            Cell::from(pos_text).style(Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            Cell::from(r.number.clone()).style(Style::default().fg(MUTED)),
            rider_cell,
            Cell::from(truncate_str(&r.bike_name, 7)).style(Style::default().fg(Color::Gray)),
            Cell::from(r.best_lap.clone()).style(best_style),
            Cell::from(gap_first).style(Style::default().fg(YELLOW_FLAG)),
            status_cell,
        ])
    } else {
        Row::new(vec![
            Cell::from(pos_text).style(Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            Cell::from(r.number.clone()).style(Style::default().fg(MUTED)),
            rider_cell,
            Cell::from(r.nation.clone()).style(Style::default().fg(MUTED)),
            Cell::from(truncate_str(&r.bike_name, 8)).style(Style::default().fg(Color::White)),
            Cell::from(truncate_str(&r.team_name, 23)).style(Style::default().fg(MUTED)),
            Cell::from(r.best_lap.clone()).style(best_style),
            Cell::from(gap_first).style(Style::default().fg(YELLOW_FLAG)),
            Cell::from(gap_prev).style(Style::default().fg(Color::Gray)),
            Cell::from(r.last_lap.clone()).style(Style::default().fg(Color::White)),
            Cell::from(format!("{}/{}", r.best_lap_num, r.total_laps))
                .style(Style::default().fg(MUTED)),
            status_cell,
        ])
    }
}

fn render_split_view(
    frame: &mut Frame,
    area: Rect,
    ui: &mut UiState,
    f1: &F1State,
    motogp: &MotoGpState,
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
    render_f1_table(
        frame,
        f1_chunks[1],
        &mut ui.f1_table,
        f1,
        true,
        ui.split_focus == SplitFocus::Formula1,
    );

    let mgp_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(4), Constraint::Min(6)])
        .split(panes[1]);
    render_motogp_banner(frame, mgp_chunks[0], motogp);
    render_motogp_table(
        frame,
        mgp_chunks[1],
        &mut ui.motogp_table,
        motogp,
        true,
        ui.split_focus == SplitFocus::MotoGp,
    );
}

fn render_footer(
    frame: &mut Frame,
    area: Rect,
    ui: &UiState,
    f1: &F1State,
    motogp: &MotoGpState,
) {
    let last_sync = match ui.active_tab {
        ActiveTab::Formula1 => f1
            .last_update
            .map(|t| format!("F1 sync {}", t.format("%H:%M:%S UTC")))
            .unwrap_or_else(|| "F1 awaiting stream".to_string()),
        ActiveTab::MotoGp => motogp
            .last_update
            .map(|t| format!("MotoGP sync {}", t.format("%H:%M:%S UTC")))
            .unwrap_or_else(|| "MotoGP awaiting poll".to_string()),
        ActiveTab::Split => format!(
            "Focus: {}  |  Tab: switch pane",
            match ui.split_focus {
                SplitFocus::Formula1 => "F1",
                SplitFocus::MotoGp => "MotoGP",
            }
        ),
    };

    let line = Line::from(vec![
        Span::styled(" [1]", Style::default().fg(F1_RED).add_modifier(Modifier::BOLD)),
        Span::raw(" F1  "),
        Span::styled("[2]", Style::default().fg(MOTOGP_ORANGE).add_modifier(Modifier::BOLD)),
        Span::raw(" MotoGP  "),
        Span::styled("[3]", Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD)),
        Span::raw(" Split  "),
        Span::styled("[↑/↓]", Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
        Span::raw(" Scroll  "),
        Span::styled("[r]", Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD)),
        Span::raw(" Refresh  "),
        Span::styled("[m]", Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD)),
        Span::raw(" Race Ctrl  "),
        Span::styled("[?]", Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
        Span::raw(" Help  "),
        Span::styled("[q]", Style::default().fg(F1_RED).add_modifier(Modifier::BOLD)),
        Span::raw(" Quit   │  "),
        Span::styled(last_sync, Style::default().fg(MUTED)),
    ]);

    let p = Paragraph::new(line).block(
        Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(p, area);
}

fn render_help_modal(frame: &mut Frame, area: Rect) {
    let popup = centered_rect(64, 58, area);
    frame.render_widget(Clear, popup);

    let text = vec![
        Line::from(Span::styled(
            "PITWALL — Official F1 & MotoGP Live Timing",
            Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("Official Data Sources:", Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD)),
        ]),
        Line::from("  • Formula 1: wss://livetiming.formula1.com/signalrcore (ASP.NET Core SignalR)"),
        Line::from("  • MotoGP:    https://api.motogp.pulselive.com/motogp/v1/timing-gateway/livetiming-lite"),
        Line::from(""),
        Line::from(Span::styled("Controls:", Style::default().fg(YELLOW_FLAG).add_modifier(Modifier::BOLD))),
        Line::from("  1 / 2 / 3   Switch between Formula 1, MotoGP, and Split Pit-Wall"),
        Line::from("  Tab         Toggle active pane in Split view"),
        Line::from("  ↑/↓ or j/k  Scroll driver / rider timing tower"),
        Line::from("  m           Toggle FIA Race Control feed (F1 view)"),
        Line::from("  r           Force immediate reconnect / refresh on both feeds"),
        Line::from("  ? or Esc    Toggle / close this help window"),
        Line::from("  q / Ctrl+C  Exit PitWall"),
        Line::from(""),
        Line::from(Span::styled("Timing Colors:", Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD))),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("Purple", Style::default().fg(PURPLE_BEST).add_modifier(Modifier::BOLD)),
            Span::raw(" = Overall Best   "),
            Span::styled("Green", Style::default().fg(GREEN_PB).add_modifier(Modifier::BOLD)),
            Span::raw(" = Personal Best   "),
            Span::styled("Yellow", Style::default().fg(YELLOW_FLAG)),
            Span::raw(" = Timed Sector"),
        ]),
    ];

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN_ACCENT))
        .title(" HELP (press ? or Esc to close) ");

    let p = Paragraph::new(text).block(block).wrap(Wrap { trim: false });
    frame.render_widget(p, popup);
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
            Style::default().fg(CYAN_ACCENT).add_modifier(Modifier::BOLD),
        ),
        ConnectionState::Connecting => Span::styled(
            "○ CONNECTING",
            Style::default().fg(YELLOW_FLAG),
        ),
        ConnectionState::Reconnecting(_) => Span::styled(
            "◌ RECONNECTING",
            Style::default().fg(MOTOGP_ORANGE),
        ),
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

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
