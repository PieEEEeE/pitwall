use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Utc;
use reqwest::Client;
use serde_json::Value;
use tokio::sync::{Notify, watch};

use crate::model::{
    ConnectionState, MotoGpRiderRow, MotoGpSessionInfo, MotoGpState, RgbColor,
    mark_session_fastest,
};

const MOTOGP_LIVE_URL: &str =
    "https://api.motogp.pulselive.com/motogp/v1/timing-gateway/livetiming-lite";

/// Background worker that continuously polls the official MotoGP live timing gateway.
pub async fn run_motogp_loop(tx: watch::Sender<MotoGpState>, refresh: Arc<Notify>) {
    let client = match Client::builder()
        .user_agent("PitWall-Rust/0.1 (Official MotoGP Live Timing Client)")
        .timeout(Duration::from_secs(12))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            let mut st = MotoGpState::default();
            st.connection = ConnectionState::Error(e.to_string());
            let _ = tx.send(st);
            return;
        }
    };

    let mut polls = 0u64;
    let mut last_good: Option<MotoGpState> = None;

    loop {
        match fetch_once(&client, polls + 1).await {
            Ok(state) => {
                polls += 1;
                let is_live = matches!(state.connection, ConnectionState::Live);
                last_good = Some(state.clone());
                let _ = tx.send(state);

                let delay = if is_live {
                    Duration::from_secs(2)
                } else {
                    Duration::from_secs(8)
                };

                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = refresh.notified() => {}
                }
            }
            Err(err) => {
                let mut state = last_good.clone().unwrap_or_default();
                state.connection =
                    ConnectionState::Reconnecting(truncate_err(&err.to_string(), 44));
                let _ = tx.send(state);

                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                    _ = refresh.notified() => {}
                }
            }
        }
    }
}

/// One-shot fetch used by CLI `--snapshot` verification mode.
pub async fn fetch_motogp_snapshot() -> Result<MotoGpState> {
    let client = Client::builder()
        .user_agent("PitWall-Rust/0.1 (Official MotoGP Live Timing Client)")
        .timeout(Duration::from_secs(12))
        .build()?;
    fetch_once(&client, 1).await
}

async fn fetch_once(client: &Client, poll_num: u64) -> Result<MotoGpState> {
    let text = client
        .get(MOTOGP_LIVE_URL)
        .header("Accept", "application/json")
        .send()
        .await
        .context("MotoGP live timing request failed")?
        .error_for_status()
        .context("MotoGP live timing HTTP error")?
        .text()
        .await?;

    let cleaned = text.trim_start_matches('\u{feff}').trim();
    let root: Value = serde_json::from_str(cleaned).context("Invalid MotoGP JSON payload")?;
    Ok(parse_motogp_payload(&root, poll_num))
}

pub fn parse_motogp_payload(root: &Value, poll_num: u64) -> MotoGpState {
    let head = root.get("head");
    let event = root.get("event");

    let mut session = MotoGpSessionInfo::default();
    if let Some(h) = head {
        session.category = get_str(h, "category");
        session.event_name = get_str(h, "event_tv_name");
        session.event_shortname = get_str(h, "event_shortname");
        session.circuit_name = get_str(h, "circuit_name");
        session.session_name = get_str(h, "session_name");
        session.session_shortname = get_str(h, "session_shortname");
        session.session_status_id = get_str(h, "session_status_id");
        session.session_status_name =
            expand_status(&session.session_status_id, &get_str(h, "session_status_name"));
        session.date_formatted = get_str(h, "date_formated");
        session.remaining = format_remaining(&get_str(h, "remaining"));
        session.num_laps = get_u32(h, "num_laps");
    }

    if let Some(ev) = event {
        if session.event_name.is_empty() {
            session.event_name = get_str(ev, "name");
        }
        if let Some(circuit) = ev.get("circuit") {
            if session.circuit_name.is_empty() {
                session.circuit_name = get_str(circuit, "name");
            }
            session.country = get_str(circuit, "country");
            session.circuit_length_m = circuit
                .get("length")
                .and_then(|l| l.get("meters"))
                .and_then(Value::as_u64)
                .map(|m| m as u32);
            session.longest_straight_m = circuit
                .get("longest_straight")
                .and_then(|l| l.get("meters"))
                .and_then(Value::as_u64)
                .map(|m| m as u32);
            let left = get_str(circuit, "left_corners");
            if !left.is_empty() {
                session.left_corners = Some(left);
            }
            let right = get_str(circuit, "right_corners");
            if !right.is_empty() {
                session.right_corners = Some(right);
            }
        }
    }

    let mut riders = Vec::new();
    if let Some(riders_val) = root.get("rider") {
        let iter_vals: Vec<&Value> = match riders_val {
            Value::Object(map) => map.values().collect(),
            Value::Array(arr) => arr.iter().collect(),
            _ => Vec::new(),
        };

        for r in iter_vals {
            if !r.is_object() {
                continue;
            }
            let first = get_str(r, "rider_name");
            let last = get_str(r, "rider_surname");
            let full_name = format!("{first} {last}").trim().to_string();
            let short_name = get_str(r, "rider_shortname");
            let order = get_u32(r, "order");
            let pos = r
                .get("pos")
                .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
                .unwrap_or(order as i64) as i32;

            let best_lap_num = get_u32(r, "num_lap");
            let total_laps = get_u32(r, "last_lap").max(best_lap_num);

            riders.push(MotoGpRiderRow {
                order,
                pos,
                number: get_str(r, "rider_number"),
                short_name: if short_name.is_empty() {
                    full_name.clone()
                } else {
                    short_name
                },
                full_name,
                nation: get_str(r, "rider_nation"),
                team_name: get_str(r, "team_name"),
                bike_name: get_str(r, "bike_name"),
                color: RgbColor::from_hex(&get_str(r, "color")),
                best_lap: clean_lap_time(&get_str(r, "lap_time")),
                best_lap_num,
                best_lap_overall_fastest: false,
                last_lap: clean_lap_time(&get_str(r, "last_lap_time")),
                total_laps,
                gap_first: get_str(r, "gap_first"),
                gap_prev: get_str(r, "gap_prev"),
                on_pit: r.get("on_pit").and_then(Value::as_bool).unwrap_or(false),
                status_name: get_str(r, "status_name"),
                trac_status: get_str(r, "trac_status"),
            });
        }
    }

    mark_session_fastest(
        &mut riders,
        |r| r.best_lap.as_str(),
        |r, v| r.best_lap_overall_fastest = v,
    );

    riders.sort_by(|a, b| {
        let a_classified = a.pos > 0;
        let b_classified = b.pos > 0;
        b_classified
            .cmp(&a_classified)
            .then_with(|| a.order.cmp(&b.order))
            .then_with(|| a.pos.cmp(&b.pos))
    });

    let fastest_lap_holder = riders
        .iter()
        .find(|r| r.best_lap_overall_fastest && r.best_lap != "-" && !r.best_lap.is_empty())
        .map(|r| (r.short_name.clone(), r.best_lap.clone(), r.best_lap_num));

    let connection = match session.session_status_id.as_str() {
        "S" | "R" | "I" => ConnectionState::Live,
        _ => ConnectionState::Connected,
    };

    MotoGpState {
        connection,
        session,
        riders,
        fastest_lap_holder,
        last_update: Some(Utc::now()),
        polls_completed: poll_num,
        endpoint_info: MOTOGP_LIVE_URL.to_string(),
    }
}

fn expand_status(id: &str, raw_name: &str) -> String {
    match id {
        "S" => "STARTED / LIVE".to_string(),
        "F" => "FINISHED".to_string(),
        "N" => "NOT STARTED".to_string(),
        "R" => "RED FLAG".to_string(),
        "I" => "INTERRUPTED".to_string(),
        "C" => "CANCELLED".to_string(),
        _ if !raw_name.is_empty() && raw_name != id => raw_name.to_string(),
        _ => id.to_string(),
    }
}

fn format_remaining(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "0" {
        return "00:00".to_string();
    }
    if trimmed.contains(':') {
        return trimmed.to_string();
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        // MotoGP remaining can be seconds or milliseconds if > 86400
        let total_secs = if secs > 86_400 { secs / 1000 } else { secs };
        let h = total_secs / 3600;
        let m = (total_secs % 3600) / 60;
        let s = total_secs % 60;
        if h > 0 {
            return format!("{h:02}:{m:02}:{s:02}");
        }
        return format!("{m:02}:{s:02}");
    }
    trimmed.to_string()
}

fn clean_lap_time(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() || t == "0.000" {
        "-".to_string()
    } else {
        t.to_string()
    }
}

fn get_str(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn get_u32(v: &Value, key: &str) -> u32 {
    v.get(key)
        .and_then(|val| val.as_u64().or_else(|| val.as_str()?.parse().ok()))
        .unwrap_or(0) as u32
}

fn truncate_err(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_official_motogp_payload() {
        let sample = json!({
            "head": {
                "category": "MotoGP",
                "circuit_name": "Circuit Ricardo Tormo",
                "event_tv_name": "VALENCIA TEST",
                "session_name": "Session 2",
                "session_shortname": "FP2",
                "session_status_id": "F",
                "remaining": "0"
            },
            "rider": {
                "1": {
                    "order": 1,
                    "pos": 1,
                    "rider_number": "20",
                    "rider_shortname": "Quartararo",
                    "rider_name": "Fabio",
                    "rider_surname": "QUARTARARO",
                    "rider_nation": "FRA",
                    "color": "e50000",
                    "lap_time": "1'29.271",
                    "num_lap": 27,
                    "last_lap_time": "1'39.010",
                    "last_lap": 33,
                    "team_name": "Honda HRC Castrol",
                    "bike_name": "Honda",
                    "gap_first": "0.000",
                    "gap_prev": "0.000",
                    "on_pit": true,
                    "status_name": "CL"
                }
            }
        });
        let st = parse_motogp_payload(&sample, 1);
        assert_eq!(st.session.category, "MotoGP");
        assert_eq!(st.riders.len(), 1);
        assert_eq!(st.riders[0].short_name, "Quartararo");
        assert_eq!(st.riders[0].best_lap, "1'29.271");
        assert_eq!(st.riders[0].color, Some(RgbColor { r: 229, g: 0, b: 0 }));
    }
}
