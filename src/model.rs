use chrono::{DateTime, Utc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Live,
    Connected,
    Reconnecting(String),
    Error(String),
}

impl ConnectionState {
    pub fn label(&self) -> String {
        match self {
            ConnectionState::Connecting => "CONNECTING".to_string(),
            ConnectionState::Live => "LIVE".to_string(),
            ConnectionState::Connected => "CONNECTED".to_string(),
            ConnectionState::Reconnecting(reason) => format!("RECONNECTING ({reason})"),
            ConnectionState::Error(err) => format!("ERROR ({err})"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub fn from_hex(hex: &str) -> Option<Self> {
        let cleaned = hex.trim().trim_start_matches('#');
        if cleaned.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&cleaned[0..2], 16).ok()?;
        let g = u8::from_str_radix(&cleaned[2..4], 16).ok()?;
        let b = u8::from_str_radix(&cleaned[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }
}

/// Parses lap time strings like `1:27.335`, `1'29.271`, or `58.123` into seconds.
pub fn parse_lap_time(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() || t == "-" {
        return None;
    }
    let normalized = t.replace('\'', ":");
    let mut total = 0.0;
    for part in normalized.split(':') {
        total = total * 60.0 + part.trim().parse::<f64>().ok()?;
    }
    (total > 0.0).then_some(total)
}

/// Formats a signed lap-time difference in seconds, e.g. `-0.241s` or `+0.388s`.
pub fn format_delta_secs(delta: f64) -> String {
    if delta.abs() < 0.0005 {
        "0.000s".to_string()
    } else if delta > 0.0 {
        format!("+{delta:.3}s")
    } else {
        format!("{delta:.3}s")
    }
}

/// Marks the row(s) holding the fastest best lap of the session.
pub fn mark_session_fastest<T>(rows: &mut [T], best: impl Fn(&T) -> &str, set: impl Fn(&mut T, bool)) {
    let fastest = rows
        .iter()
        .filter_map(|r| parse_lap_time(best(r)))
        .fold(f64::INFINITY, f64::min);
    for r in rows.iter_mut() {
        let is_fastest = fastest.is_finite()
            && parse_lap_time(best(r)).is_some_and(|t| (t - fastest).abs() < 0.0005);
        set(r, is_fastest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lap_times() {
        let close = |a: Option<f64>, b: f64| a.is_some_and(|v| (v - b).abs() < 1e-9);
        assert!(close(parse_lap_time("1:27.335"), 87.335));
        assert!(close(parse_lap_time("1'29.271"), 89.271));
        assert!(close(parse_lap_time("58.5"), 58.5));
        assert_eq!(parse_lap_time(""), None);
        assert_eq!(parse_lap_time("-"), None);
    }

    #[test]
    fn formats_signed_deltas() {
        assert_eq!(format_delta_secs(-0.241), "-0.241s");
        assert_eq!(format_delta_secs(0.388), "+0.388s");
        assert_eq!(format_delta_secs(0.0), "0.000s");
    }

    #[test]
    fn marks_only_session_fastest() {
        let mut laps = vec![
            ("1:28.070".to_string(), false),
            ("1:27.335".to_string(), false),
            ("".to_string(), false),
        ];
        mark_session_fastest(&mut laps, |r| r.0.as_str(), |r, v| r.1 = v);
        assert_eq!(laps.iter().map(|r| r.1).collect::<Vec<_>>(), [false, true, false]);
    }
}

// =======================
// Formula 1 Timing Models
// =======================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum F1MiniSectorStatus {
    Empty,
    Yellow,
    Green,
    Purple,
    PitLane,
}

impl F1MiniSectorStatus {
    pub fn from_code(code: u64) -> Self {
        match code {
            2048 => Self::Yellow,
            2049 => Self::Green,
            2051 => Self::Purple,
            2064 => Self::PitLane,
            _ => Self::Empty,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct F1Sector {
    pub value: String,
    pub overall_fastest: bool,
    pub personal_fastest: bool,
    pub stopped: bool,
    pub segments: Vec<F1MiniSectorStatus>,
}

#[derive(Debug, Clone, Default)]
pub struct F1Stint {
    pub compound: String,
    pub total_laps: Option<u32>,
    pub new_tyre: bool,
}

#[derive(Debug, Clone, Default)]
pub struct F1Speeds {
    pub i1: String,
    pub i2: String,
    pub fl: String,
    pub st: String,
}

#[derive(Debug, Clone, Default)]
pub struct F1DriverRow {
    pub position: u32,
    pub position_str: String,
    pub grid_position: Option<u32>,
    pub position_gain: Option<i32>,
    pub racing_number: String,
    pub tla: String,
    pub full_name: String,
    pub team_name: String,
    pub team_color: Option<RgbColor>,
    pub gap_to_leader: String,
    pub interval: String,
    pub last_lap: String,
    pub last_lap_overall_fastest: bool,
    pub last_lap_personal_fastest: bool,
    pub best_lap: String,
    pub best_lap_num: Option<u32>,
    pub best_lap_overall_fastest: bool,
    pub laps_completed: Option<u32>,
    pub sectors: [F1Sector; 3],
    pub speed_trap: String,
    pub speeds: F1Speeds,
    pub tyre_compound: String,
    pub tyre_age: Option<u32>,
    pub tyre_new: bool,
    pub stints: usize,
    pub stint_history: Vec<F1Stint>,
    pub in_pit: bool,
    pub pit_out: bool,
    pub retired: bool,
    pub stopped: bool,
    pub knocked_out: bool,
}

#[derive(Debug, Clone, Default)]
pub struct F1Weather {
    pub air_temp: String,
    pub track_temp: String,
    pub humidity: String,
    pub pressure: String,
    pub rainfall: bool,
    pub wind_speed: String,
    pub wind_direction: String,
}

#[derive(Debug, Clone)]
pub struct F1RaceControlMessage {
    pub utc: String,
    pub category: String,
    pub flag: String,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct F1SessionInfo {
    pub meeting_name: String,
    pub official_name: String,
    pub circuit_name: String,
    pub country: String,
    pub session_name: String,
    pub session_type: String,
    pub session_status: String,
    pub path: String,
    pub remaining_clock: String,
    pub current_lap: Option<u32>,
    pub total_laps: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct F1TrackStatus {
    pub code: String,
    pub message: String,
}

impl Default for F1TrackStatus {
    fn default() -> Self {
        Self {
            code: "1".to_string(),
            message: "AllClear".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct F1State {
    pub connection: ConnectionState,
    pub session: F1SessionInfo,
    pub track_status: F1TrackStatus,
    pub weather: F1Weather,
    pub drivers: Vec<F1DriverRow>,
    pub fastest_lap_holder: Option<(String, String, Option<u32>)>,
    pub race_control: Vec<F1RaceControlMessage>,
    pub last_update: Option<DateTime<Utc>>,
    pub messages_received: u64,
    pub endpoint_info: String,
}

impl Default for F1State {
    fn default() -> Self {
        Self {
            connection: ConnectionState::Connecting,
            session: F1SessionInfo::default(),
            track_status: F1TrackStatus::default(),
            weather: F1Weather::default(),
            drivers: Vec::new(),
            fastest_lap_holder: None,
            race_control: Vec::new(),
            last_update: None,
            messages_received: 0,
            endpoint_info: "wss://livetiming.formula1.com/signalrcore".to_string(),
        }
    }
}

// ====================
// MotoGP Timing Models
// ====================

#[derive(Debug, Clone, Default)]
pub struct MotoGpSessionInfo {
    pub category: String,
    pub event_name: String,
    pub event_shortname: String,
    pub circuit_name: String,
    pub country: String,
    pub session_name: String,
    pub session_shortname: String,
    pub session_status_id: String,
    pub session_status_name: String,
    pub date_formatted: String,
    pub remaining: String,
    pub num_laps: u32,
    pub circuit_length_m: Option<u32>,
    pub longest_straight_m: Option<u32>,
    pub left_corners: Option<String>,
    pub right_corners: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MotoGpRiderRow {
    pub order: u32,
    pub pos: i32,
    pub number: String,
    pub short_name: String,
    pub full_name: String,
    pub nation: String,
    pub team_name: String,
    pub bike_name: String,
    pub color: Option<RgbColor>,
    pub best_lap: String,
    pub best_lap_num: u32,
    pub best_lap_overall_fastest: bool,
    pub last_lap: String,
    pub total_laps: u32,
    pub gap_first: String,
    pub gap_prev: String,
    pub on_pit: bool,
    pub status_name: String,
    pub trac_status: String,
}

#[derive(Debug, Clone)]
pub struct MotoGpState {
    pub connection: ConnectionState,
    pub session: MotoGpSessionInfo,
    pub riders: Vec<MotoGpRiderRow>,
    pub fastest_lap_holder: Option<(String, String, u32)>,
    pub last_update: Option<DateTime<Utc>>,
    pub polls_completed: u64,
    pub endpoint_info: String,
}

impl Default for MotoGpState {
    fn default() -> Self {
        Self {
            connection: ConnectionState::Connecting,
            session: MotoGpSessionInfo::default(),
            riders: Vec::new(),
            fastest_lap_holder: None,
            last_update: None,
            polls_completed: 0,
            endpoint_info: "https://api.motogp.pulselive.com/motogp/v1/timing-gateway/livetiming-lite"
                .to_string(),
        }
    }
}
