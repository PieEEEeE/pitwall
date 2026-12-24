use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use chrono::Utc;
use flate2::read::DeflateDecoder;
use futures_util::{SinkExt, StreamExt};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{Notify, watch};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use url::Url;

use crate::model::{
    ConnectionState, F1DriverRow, F1MiniSectorStatus, F1RaceControlMessage, F1Sector,
    F1SessionInfo, F1Speeds, F1State, F1Stint, F1TrackStatus, F1Weather, RgbColor,
    mark_session_fastest,
};

const F1_STATIC_SESSION_INFO: &str = "https://livetiming.formula1.com/static/SessionInfo.json";
const F1_NEGOTIATE_URL: &str =
    "https://livetiming.formula1.com/signalrcore/negotiate?negotiateVersion=1";
const F1_WS_BASE_URL: &str = "wss://livetiming.formula1.com/signalrcore";
const RECORD_SEPARATOR: char = '\x1e';

const SUBSCRIBED_TOPICS: &[&str] = &[
    "Heartbeat",
    "ExtrapolatedClock",
    "TopThree",
    "TimingStats",
    "TimingAppData",
    "WeatherData",
    "TrackStatus",
    "DriverList",
    "RaceControlMessages",
    "SessionInfo",
    "SessionData",
    "LapCount",
    "TimingData",
    "TeamRadio",
];

#[derive(Debug, Deserialize)]
struct NegotiateResponse {
    #[serde(rename = "connectionToken")]
    connection_token: Option<String>,
    #[serde(rename = "connectionId")]
    connection_id: Option<String>,
}

/// Spawn the background F1 SignalR Core live timing worker.
pub async fn run_f1_loop(tx: watch::Sender<F1State>, refresh: Arc<Notify>) {
    let client = match Client::builder()
        .user_agent("PitWall-Rust/0.1 (Official Live Timing Client)")
        .timeout(Duration::from_secs(15))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            let mut st = F1State::default();
            st.connection = ConnectionState::Error(e.to_string());
            let _ = tx.send(st);
            return;
        }
    };

    let mut raw_topics: BTreeMap<String, Value> = BTreeMap::new();
    let mut backoff_secs = 2u64;

    loop {
        // 1. Seed SessionInfo from the official static endpoint so metadata appears immediately.
        if let Ok(session_val) = fetch_static_session_info(&client).await {
            raw_topics.insert("SessionInfo".to_string(), session_val);
            let mut state = build_f1_state(&raw_topics, ConnectionState::Connecting, 0);
            state.last_update = Some(Utc::now());
            let _ = tx.send(state);
        }

        // 2. Connect to official F1 SignalR Core WebSocket and stream updates.
        match stream_signalr_once(&client, &mut raw_topics, &tx, &refresh).await {
            Ok(StreamExit::RefreshRequested) => {
                backoff_secs = 2;
                let state = build_f1_state(
                    &raw_topics,
                    ConnectionState::Reconnecting("refreshing".to_string()),
                    0,
                );
                let _ = tx.send(state);
            }
            Ok(StreamExit::Closed) => {
                let state = build_f1_state(
                    &raw_topics,
                    ConnectionState::Reconnecting(format!("closed, retry {}s", backoff_secs)),
                    0,
                );
                let _ = tx.send(state);
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    _ = refresh.notified() => { backoff_secs = 2; }
                }
                backoff_secs = (backoff_secs * 2).min(30);
            }
            Err(err) => {
                let short_err = truncate_err(&err.to_string(), 48);
                let state = build_f1_state(
                    &raw_topics,
                    ConnectionState::Reconnecting(format!("{short_err}, retry {backoff_secs}s")),
                    0,
                );
                let _ = tx.send(state);
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    _ = refresh.notified() => { backoff_secs = 2; }
                }
                backoff_secs = (backoff_secs * 2).min(30);
            }
        }
    }
}

/// One-shot fetch used by CLI `--snapshot` mode to verify live F1 SignalR Core connectivity.
pub async fn fetch_f1_snapshot(timeout_secs: u64) -> Result<F1State> {
    let client = Client::builder()
        .user_agent("PitWall-Rust/0.1 (Official Live Timing Client)")
        .timeout(Duration::from_secs(15))
        .build()?;

    let mut raw_topics: BTreeMap<String, Value> = BTreeMap::new();
    if let Ok(session_val) = fetch_static_session_info(&client).await {
        raw_topics.insert("SessionInfo".to_string(), session_val);
    }

    let (token, cookie_header) = negotiate(&client).await?;
    let (mut ws_stream, _) = connect_websocket(&token, cookie_header.as_deref()).await?;

    // Send SignalR Core JSON handshake
    let handshake = format!("{{\"protocol\":\"json\",\"version\":1}}{RECORD_SEPARATOR}");
    ws_stream.send(Message::Text(handshake.into())).await?;

    // Wait for handshake ack
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
    let mut subscribed = false;
    let mut messages = 0u64;

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline - now;
        match tokio::time::timeout(remaining, ws_stream.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                for segment in text.split(RECORD_SEPARATOR) {
                    let trimmed = segment.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let val: Value = match serde_json::from_str(trimmed) {
                        Ok(v) => v,
                        Err(_) => continue,
                    };

                    if !subscribed {
                        if let Some(err) = val.get("error").and_then(Value::as_str) {
                            return Err(anyhow!("SignalR handshake error: {err}"));
                        }
                        let sub = build_subscribe_frame();
                        ws_stream.send(Message::Text(sub.into())).await?;
                        subscribed = true;
                        continue;
                    }

                    messages += 1;
                    let msg_type = val.get("type").and_then(Value::as_u64).unwrap_or(0);
                    match msg_type {
                        3 => {
                            if let Some(result) = val.get("result").and_then(Value::as_object) {
                                apply_initial_snapshot(&mut raw_topics, result);
                                let _ = ws_stream.close(None).await;
                                let conn = classify_connection(&raw_topics);
                                let mut state = build_f1_state(&raw_topics, conn, messages);
                                state.last_update = Some(Utc::now());
                                return Ok(state);
                            }
                            if let Some(err) = val.get("error").and_then(Value::as_str) {
                                return Err(anyhow!("Subscribe error: {err}"));
                            }
                        }
                        1 => {
                            apply_feed_invocation(&mut raw_topics, &val);
                        }
                        6 => {
                            let pong = format!("{{\"type\":6}}{RECORD_SEPARATOR}");
                            let _ = ws_stream.send(Message::Text(pong.into())).await;
                        }
                        7 => break,
                        _ => {}
                    }
                }
            }
            Ok(Some(Ok(Message::Ping(payload)))) => {
                let _ = ws_stream.send(Message::Pong(payload)).await;
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break,
            Ok(Some(Err(e))) => return Err(e.into()),
            Err(_) => break,
            _ => {}
        }
    }

    let conn = classify_connection(&raw_topics);
    let mut state = build_f1_state(&raw_topics, conn, messages);
    state.last_update = Some(Utc::now());
    Ok(state)
}

enum StreamExit {
    Closed,
    RefreshRequested,
}

async fn stream_signalr_once(
    client: &Client,
    raw_topics: &mut BTreeMap<String, Value>,
    tx: &watch::Sender<F1State>,
    refresh: &Arc<Notify>,
) -> Result<StreamExit> {
    let (token, cookie_header) = negotiate(client).await?;
    let (mut ws_stream, _) = connect_websocket(&token, cookie_header.as_deref()).await?;

    // Send SignalR Core JSON handshake
    let handshake = format!("{{\"protocol\":\"json\",\"version\":1}}{RECORD_SEPARATOR}");
    ws_stream.send(Message::Text(handshake.into())).await?;

    let mut subscribed = false;
    let mut messages = 0u64;
    let mut ping_interval = tokio::time::interval(Duration::from_secs(15));
    ping_interval.tick().await; // consume initial immediate tick

    loop {
        tokio::select! {
            _ = refresh.notified() => {
                let _ = ws_stream.close(None).await;
                return Ok(StreamExit::RefreshRequested);
            }
            _ = ping_interval.tick() => {
                let ping = format!("{{\"type\":6}}{RECORD_SEPARATOR}");
                if ws_stream.send(Message::Text(ping.into())).await.is_err() {
                    return Ok(StreamExit::Closed);
                }
            }
            frame = ws_stream.next() => {
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        let mut changed = false;
                        for segment in text.split(RECORD_SEPARATOR) {
                            let trimmed = segment.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            let val: Value = match serde_json::from_str(trimmed) {
                                Ok(v) => v,
                                Err(_) => continue,
                            };

                            if !subscribed {
                                if let Some(err) = val.get("error").and_then(Value::as_str) {
                                    return Err(anyhow!("SignalR handshake error: {err}"));
                                }
                                let sub = build_subscribe_frame();
                                ws_stream.send(Message::Text(sub.into())).await?;
                                subscribed = true;
                                continue;
                            }

                            messages += 1;
                            let msg_type = val.get("type").and_then(Value::as_u64).unwrap_or(0);
                            match msg_type {
                                3 => {
                                    if let Some(result) = val.get("result").and_then(Value::as_object) {
                                        apply_initial_snapshot(raw_topics, result);
                                        changed = true;
                                    } else if let Some(err) = val.get("error").and_then(Value::as_str) {
                                        return Err(anyhow!("Subscribe rejected: {err}"));
                                    }
                                }
                                1 => {
                                    if apply_feed_invocation(raw_topics, &val) {
                                        changed = true;
                                    }
                                }
                                6 => {
                                    let pong = format!("{{\"type\":6}}{RECORD_SEPARATOR}");
                                    let _ = ws_stream.send(Message::Text(pong.into())).await;
                                }
                                7 => {
                                    return Ok(StreamExit::Closed);
                                }
                                _ => {}
                            }
                        }

                        if changed {
                            let conn = classify_connection(raw_topics);
                            let mut state = build_f1_state(raw_topics, conn, messages);
                            state.last_update = Some(Utc::now());
                            let _ = tx.send(state);
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = ws_stream.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        return Ok(StreamExit::Closed);
                    }
                    Some(Err(e)) => {
                        return Err(e.into());
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn fetch_static_session_info(client: &Client) -> Result<Value> {
    let text = client
        .get(F1_STATIC_SESSION_INFO)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let cleaned = text.trim_start_matches('\u{feff}').trim();
    let val: Value = serde_json::from_str(cleaned)?;
    Ok(val)
}

async fn negotiate(client: &Client) -> Result<(String, Option<String>)> {
    let resp = client
        .post(F1_NEGOTIATE_URL)
        .header("Content-Length", "0")
        .send()
        .await
        .context("F1 SignalR negotiate failed")?
        .error_for_status()
        .context("F1 SignalR negotiate returned HTTP error")?;

    let cookies: Vec<String> = resp
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|s| s.split(';').next())
        .map(str::to_string)
        .collect();

    let cookie_header = if cookies.is_empty() {
        None
    } else {
        Some(cookies.join("; "))
    };

    let body: NegotiateResponse = resp.json().await.context("Invalid negotiate JSON")?;
    let token = body
        .connection_token
        .or(body.connection_id)
        .ok_or_else(|| anyhow!("Missing connectionToken in negotiate response"))?;

    Ok((token, cookie_header))
}

async fn connect_websocket(
    token: &str,
    cookie_header: Option<&str>,
) -> Result<(
    tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    tokio_tungstenite::tungstenite::handshake::client::Response,
)> {
    let url = Url::parse_with_params(F1_WS_BASE_URL, &[("id", token)])?;
    let mut request = url.as_str().into_client_request()?;
    let headers = request.headers_mut();
    headers.insert(
        "User-Agent",
        HeaderValue::from_static("PitWall-Rust/0.1 (Official Live Timing Client)"),
    );
    headers.insert(
        "Origin",
        HeaderValue::from_static("https://www.formula1.com"),
    );
    if let Some(cookie) = cookie_header {
        if let Ok(hv) = HeaderValue::from_str(cookie) {
            headers.insert("Cookie", hv);
        }
    }
    let res = connect_async(request)
        .await
        .context("F1 SignalR WebSocket connect failed")?;
    Ok(res)
}

fn build_subscribe_frame() -> String {
    let payload = json!({
        "type": 1,
        "invocationId": "1",
        "target": "Subscribe",
        "arguments": [SUBSCRIBED_TOPICS]
    });
    format!("{payload}{RECORD_SEPARATOR}")
}

fn apply_initial_snapshot(
    raw_topics: &mut BTreeMap<String, Value>,
    result: &serde_json::Map<String, Value>,
) {
    for (topic, val) in result {
        if topic.ends_with(".z") {
            if let Some(b64) = val.as_str() {
                if let Ok(decoded) = decode_compressed_feed(b64) {
                    raw_topics.insert(topic.trim_end_matches(".z").to_string(), decoded);
                }
            }
        } else {
            raw_topics.insert(topic.clone(), val.clone());
        }
    }
}

fn apply_feed_invocation(raw_topics: &mut BTreeMap<String, Value>, msg: &Value) -> bool {
    let target = msg.get("target").and_then(Value::as_str).unwrap_or("");
    if target != "feed" {
        return false;
    }
    let Some(args) = msg.get("arguments").and_then(Value::as_array) else {
        return false;
    };
    if args.len() < 2 {
        return false;
    }
    let Some(topic) = args[0].as_str() else {
        return false;
    };
    let payload = &args[1];

    if topic.ends_with(".z") {
        if let Some(b64) = payload.as_str() {
            if let Ok(decoded) = decode_compressed_feed(b64) {
                let clean = topic.trim_end_matches(".z").to_string();
                let entry = raw_topics.entry(clean).or_insert(Value::Null);
                deep_merge(entry, decoded);
                return true;
            }
        }
        return false;
    }

    let entry = raw_topics.entry(topic.to_string()).or_insert(Value::Null);
    deep_merge(entry, payload.clone());
    true
}

/// Decodes F1 `.z` base64 + raw DEFLATE compressed JSON payloads (`CarData.z`, `Position.z`).
pub fn decode_compressed_feed(b64: &str) -> Result<Value> {
    let raw_bytes = base64::engine::general_purpose::STANDARD.decode(b64)?;
    let mut decoder = DeflateDecoder::new(&raw_bytes[..]);
    let mut json_str = String::new();
    decoder.read_to_string(&mut json_str)?;
    let val: Value = serde_json::from_str(&json_str)?;
    Ok(val)
}

/// Deep-merges F1 SignalR differential JSON patches into the local topic state.
/// Handles F1's quirk where array fields (`Sectors`, `Stints`, `Messages`) receive
/// patches encoded as objects with stringified numeric indices (`{"0": {...}}`).
pub fn deep_merge(target: &mut Value, patch: Value) {
    match (target, patch) {
        (Value::Object(t_map), Value::Object(p_map)) => {
            for (k, v) in p_map {
                match t_map.get_mut(&k) {
                    Some(existing) => deep_merge(existing, v),
                    None => {
                        t_map.insert(k, v);
                    }
                }
            }
        }
        (Value::Array(t_arr), Value::Object(p_map)) => {
            let all_numeric = !p_map.is_empty() && p_map.keys().all(|k| k.parse::<usize>().is_ok());
            if all_numeric {
                for (k, v) in p_map {
                    if let Ok(idx) = k.parse::<usize>() {
                        if idx >= t_arr.len() {
                            t_arr.resize(idx + 1, Value::Null);
                        }
                        deep_merge(&mut t_arr[idx], v);
                    }
                }
            } else {
                // Non-numeric object replaces array
                // (Wait: handled by falling back cleanly)
                let mut map = serde_json::Map::new();
                for (i, item) in t_arr.drain(..).enumerate() {
                    map.insert(i.to_string(), item);
                }
                for (k, v) in p_map {
                    map.insert(k, v);
                }
                // keep as array only if numeric; otherwise rare case
                *t_arr = map.into_values().collect();
            }
        }
        (slot, patch_val) => {
            *slot = patch_val;
        }
    }
}

fn classify_connection(raw_topics: &BTreeMap<String, Value>) -> ConnectionState {
    let status = raw_topics
        .get("SessionInfo")
        .and_then(|s| s.get("SessionStatus"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if matches!(status, "Started" | "Inactive" | "Aborted") {
        ConnectionState::Live
    } else {
        ConnectionState::Connected
    }
}

fn build_f1_state(
    raw_topics: &BTreeMap<String, Value>,
    connection: ConnectionState,
    messages_received: u64,
) -> F1State {
    let session = parse_session_info(raw_topics);
    let track_status = parse_track_status(raw_topics);
    let weather = parse_weather(raw_topics);
    let drivers = parse_drivers(raw_topics);
    let fastest_lap_holder = drivers
        .iter()
        .find(|d| d.best_lap_overall_fastest && !d.best_lap.is_empty())
        .map(|d| (d.tla.clone(), d.best_lap.clone(), d.best_lap_num));
    let race_control = parse_race_control(raw_topics);

    F1State {
        connection,
        session,
        track_status,
        weather,
        drivers,
        fastest_lap_holder,
        race_control,
        last_update: None,
        messages_received,
        endpoint_info: F1_WS_BASE_URL.to_string(),
    }
}

fn parse_session_info(raw_topics: &BTreeMap<String, Value>) -> F1SessionInfo {
    let mut info = F1SessionInfo::default();
    if let Some(si) = raw_topics.get("SessionInfo") {
        if let Some(meeting) = si.get("Meeting") {
            info.meeting_name = get_str(meeting, "Name");
            info.official_name = get_str(meeting, "OfficialName");
            if let Some(circuit) = meeting.get("Circuit") {
                info.circuit_name = get_str(circuit, "ShortName");
            }
            if let Some(country) = meeting.get("Country") {
                info.country = get_str(country, "Name");
            }
        }
        info.session_name = get_str(si, "Name");
        info.session_type = get_str(si, "Type");
        info.session_status = get_str(si, "SessionStatus");
        info.path = get_str(si, "Path");
    }

    if let Some(clock) = raw_topics.get("ExtrapolatedClock") {
        info.remaining_clock = get_str(clock, "Remaining");
    }

    if let Some(lap_count) = raw_topics.get("LapCount") {
        info.current_lap = lap_count
            .get("CurrentLap")
            .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
            .map(|n| n as u32);
        info.total_laps = lap_count
            .get("TotalLaps")
            .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
            .map(|n| n as u32);
    }

    info
}

fn parse_track_status(raw_topics: &BTreeMap<String, Value>) -> F1TrackStatus {
    if let Some(ts) = raw_topics.get("TrackStatus") {
        let code = get_str(ts, "Status");
        let message = get_str(ts, "Message");
        if !code.is_empty() || !message.is_empty() {
            return F1TrackStatus {
                code: if code.is_empty() { "1".to_string() } else { code },
                message: if message.is_empty() {
                    "AllClear".to_string()
                } else {
                    message
                },
            };
        }
    }
    F1TrackStatus::default()
}

fn parse_weather(raw_topics: &BTreeMap<String, Value>) -> F1Weather {
    let mut w = F1Weather::default();
    if let Some(wd) = raw_topics.get("WeatherData") {
        w.air_temp = get_str(wd, "AirTemp");
        w.track_temp = get_str(wd, "TrackTemp");
        w.humidity = get_str(wd, "Humidity");
        w.pressure = get_str(wd, "Pressure");
        w.rainfall = get_str(wd, "Rainfall") == "1" || wd.get("Rainfall").and_then(Value::as_bool) == Some(true);
        w.wind_speed = get_str(wd, "WindSpeed");
        w.wind_direction = get_str(wd, "WindDirection");
    }
    w
}

fn parse_drivers(raw_topics: &BTreeMap<String, Value>) -> Vec<F1DriverRow> {
    let driver_list = raw_topics
        .get("DriverList")
        .and_then(Value::as_object);
    let timing_lines = raw_topics
        .get("TimingData")
        .and_then(|v| v.get("Lines"))
        .and_then(Value::as_object);
    let app_lines = raw_topics
        .get("TimingAppData")
        .and_then(|v| v.get("Lines"))
        .and_then(Value::as_object);

    // Collect all known racing numbers across DriverList & TimingData
    let mut numbers: BTreeMap<String, ()> = BTreeMap::new();
    if let Some(dl) = driver_list {
        for (k, v) in dl {
            if k != "_kf" && v.is_object() {
                numbers.insert(k.clone(), ());
            }
        }
    }
    if let Some(tl) = timing_lines {
        for (k, v) in tl {
            if k != "_kf" && v.is_object() {
                numbers.insert(k.clone(), ());
            }
        }
    }

    let mut rows = Vec::with_capacity(numbers.len());

    for num in numbers.keys() {
        let mut row = F1DriverRow {
            racing_number: num.clone(),
            ..Default::default()
        };

        // 1. Driver metadata from DriverList
        if let Some(d) = driver_list.and_then(|m| m.get(num)) {
            row.tla = get_str(d, "Tla");
            row.full_name = get_str(d, "BroadcastName");
            if row.full_name.is_empty() {
                row.full_name = get_str(d, "FullName");
            }
            row.team_name = get_str(d, "TeamName");
            let hex = get_str(d, "TeamColour");
            row.team_color = RgbColor::from_hex(&hex);
            if let Some(line) = d.get("Line").and_then(Value::as_u64) {
                row.position = line as u32;
            }
        }

        // 2. Live timing telemetry from TimingData.Lines[num]
        if let Some(t) = timing_lines.and_then(|m| m.get(num)) {
            let pos_str = get_str(t, "Position");
            if !pos_str.is_empty() {
                row.position_str = pos_str.clone();
                if let Ok(p) = pos_str.parse::<u32>() {
                    row.position = p;
                }
            } else if let Some(line) = t.get("Line").and_then(Value::as_u64) {
                row.position = line as u32;
                row.position_str = line.to_string();
            }

            row.laps_completed = t
                .get("NumberOfLaps")
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
                .map(|n| n as u32);

            // Gap to leader (Race vs Qualifying/Practice)
            let gap = get_str(t, "GapToLeader");
            if !gap.is_empty() {
                row.gap_to_leader = gap;
            } else {
                let q_gap = extract_quali_diff(t, "TimeDiffToFastest");
                if !q_gap.is_empty() {
                    row.gap_to_leader = q_gap;
                }
            }

            // Interval to car ahead
            let interval = t
                .get("IntervalToPositionAhead")
                .map(|v| get_str(v, "Value"))
                .unwrap_or_default();
            if !interval.is_empty() {
                row.interval = interval;
            } else {
                let q_int = extract_quali_diff(t, "TimeDiffToPositionAhead");
                if !q_int.is_empty() {
                    row.interval = q_int;
                }
            }

            // Last lap
            if let Some(last) = t.get("LastLapTime") {
                row.last_lap = get_str(last, "Value");
                row.last_lap_overall_fastest =
                    last.get("OverallFastest").and_then(Value::as_bool) == Some(true);
                row.last_lap_personal_fastest =
                    last.get("PersonalFastest").and_then(Value::as_bool) == Some(true);
            }

            // Best lap
            if let Some(best) = t.get("BestLapTime") {
                row.best_lap = get_str(best, "Value");
                row.best_lap_num = best
                    .get("Lap")
                    .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
                    .map(|n| n as u32);
            }

            // Sectors (array or map {"0":..., "1":..., "2":...})
            if let Some(sectors_val) = t.get("Sectors") {
                for idx in 0..3 {
                    let sec_opt = match sectors_val {
                        Value::Array(arr) => arr.get(idx),
                        Value::Object(map) => map.get(&idx.to_string()),
                        _ => None,
                    };
                    if let Some(sec) = sec_opt {
                        let segments = parse_mini_sectors(sec.get("Segments"));
                        row.sectors[idx] = F1Sector {
                            value: get_str(sec, "Value"),
                            overall_fastest: sec
                                .get("OverallFastest")
                                .and_then(Value::as_bool)
                                == Some(true),
                            personal_fastest: sec
                                .get("PersonalFastest")
                                .and_then(Value::as_bool)
                                == Some(true),
                            stopped: sec.get("Stopped").and_then(Value::as_bool) == Some(true),
                            segments,
                        };
                    }
                }
            }

            // Speed traps (I1, I2, FL, ST)
            if let Some(speeds) = t.get("Speeds") {
                let i1 = speeds.get("I1").map(|v| get_str(v, "Value")).unwrap_or_default();
                let i2 = speeds.get("I2").map(|v| get_str(v, "Value")).unwrap_or_default();
                let fl = speeds.get("FL").map(|v| get_str(v, "Value")).unwrap_or_default();
                let st = speeds.get("ST").map(|v| get_str(v, "Value")).unwrap_or_default();
                row.speed_trap = if !st.is_empty() {
                    st.clone()
                } else if !fl.is_empty() {
                    fl.clone()
                } else {
                    i2.clone()
                };
                row.speeds = F1Speeds { i1, i2, fl, st };
            }

            row.in_pit = t.get("InPit").and_then(Value::as_bool) == Some(true);
            row.pit_out = t.get("PitOut").and_then(Value::as_bool) == Some(true);
            row.retired = t.get("Retired").and_then(Value::as_bool) == Some(true);
            row.stopped = t.get("Stopped").and_then(Value::as_bool) == Some(true);
            row.knocked_out = t.get("KnockedOut").and_then(Value::as_bool) == Some(true);
        }

        // 3. Tyre stints & grid position from TimingAppData.Lines[num]
        if let Some(app) = app_lines.and_then(|m| m.get(num)) {
            row.grid_position = app
                .get("GridPos")
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
                .filter(|&g| g > 0)
                .map(|n| n as u32);

            if let (Some(grid), pos) = (row.grid_position, row.position) {
                if pos > 0 {
                    row.position_gain = Some(grid as i32 - pos as i32);
                }
            }

            if let Some(stints_val) = app.get("Stints") {
                let stint_list: Vec<&Value> = match stints_val {
                    Value::Array(arr) => arr.iter().collect(),
                    Value::Object(map) => {
                        let mut indexed: Vec<(usize, &Value)> = map
                            .iter()
                            .filter_map(|(k, v)| Some((k.parse::<usize>().ok()?, v)))
                            .collect();
                        indexed.sort_by_key(|(i, _)| *i);
                        indexed.into_iter().map(|(_, v)| v).collect()
                    }
                    _ => Vec::new(),
                };
                row.stints = stint_list.len();
                row.stint_history = stint_list
                    .iter()
                    .filter_map(|s| {
                        let compound = get_str(s, "Compound");
                        let total_laps = s
                            .get("TotalLaps")
                            .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
                            .map(|n| n as u32);
                        let new_tyre = get_str(s, "New").eq_ignore_ascii_case("true");
                        if compound.is_empty() && total_laps.is_none() {
                            None
                        } else {
                            Some(F1Stint {
                                compound,
                                total_laps,
                                new_tyre,
                            })
                        }
                    })
                    .collect();

                if let Some(latest) = row.stint_history.last() {
                    row.tyre_compound = latest.compound.clone();
                    row.tyre_age = latest.total_laps;
                    row.tyre_new = latest.new_tyre;
                }
            }
        }

        if row.position_str.is_empty() && row.position > 0 {
            row.position_str = row.position.to_string();
        }
        if row.tla.is_empty() {
            row.tla = format!("#{}", row.racing_number);
        }

        rows.push(row);
    }

    mark_session_fastest(
        &mut rows,
        |r| r.best_lap.as_str(),
        |r, v| r.best_lap_overall_fastest = v,
    );

    rows.sort_by(|a, b| {
        let pa = if a.position == 0 { 999 } else { a.position };
        let pb = if b.position == 0 { 999 } else { b.position };
        pa.cmp(&pb).then_with(|| {
            a.racing_number
                .parse::<u32>()
                .unwrap_or(999)
                .cmp(&b.racing_number.parse::<u32>().unwrap_or(999))
        })
    });

    rows
}

fn extract_quali_diff(line: &Value, field: &str) -> String {
    let direct = get_str(line, field);
    if !direct.is_empty() {
        return direct;
    }
    if let Some(stats) = line.get("Stats") {
        let items: Vec<&Value> = match stats {
            Value::Array(arr) => arr.iter().collect(),
            Value::Object(map) => {
                let mut idx: Vec<(usize, &Value)> = map
                    .iter()
                    .filter_map(|(k, v)| Some((k.parse::<usize>().ok()?, v)))
                    .collect();
                idx.sort_by_key(|(i, _)| *i);
                idx.into_iter().map(|(_, v)| v).collect()
            }
            _ => Vec::new(),
        };
        for item in items.into_iter().rev() {
            let v = get_str(item, field);
            if !v.is_empty() {
                return v;
            }
        }
    }
    String::new()
}

fn parse_race_control(raw_topics: &BTreeMap<String, Value>) -> Vec<F1RaceControlMessage> {
    let mut messages = Vec::new();
    let Some(rcm) = raw_topics.get("RaceControlMessages") else {
        return messages;
    };
    let Some(msgs_val) = rcm.get("Messages") else {
        return messages;
    };

    let items: Vec<&Value> = match msgs_val {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(map) => {
            let mut idx: Vec<(usize, &Value)> = map
                .iter()
                .filter_map(|(k, v)| Some((k.parse::<usize>().ok()?, v)))
                .collect();
            idx.sort_by_key(|(i, _)| *i);
            idx.into_iter().map(|(_, v)| v).collect()
        }
        _ => Vec::new(),
    };

    for item in items {
        let msg = get_str(item, "Message");
        if msg.is_empty() {
            continue;
        }
        let raw_utc = get_str(item, "Utc");
        let short_utc = raw_utc
            .split('T')
            .nth(1)
            .map(|t| t.chars().take(8).collect::<String>())
            .unwrap_or(raw_utc);
        messages.push(F1RaceControlMessage {
            utc: short_utc,
            category: get_str(item, "Category"),
            flag: get_str(item, "Flag"),
            message: msg,
        });
    }

    messages.reverse(); // newest first
    messages.truncate(100);
    messages
}

fn parse_mini_sectors(segments_val: Option<&Value>) -> Vec<F1MiniSectorStatus> {
    let Some(val) = segments_val else {
        return Vec::new();
    };
    let items: Vec<&Value> = match val {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(map) => {
            let mut idx: Vec<(usize, &Value)> = map
                .iter()
                .filter_map(|(k, v)| Some((k.parse::<usize>().ok()?, v)))
                .collect();
            idx.sort_by_key(|(i, _)| *i);
            idx.into_iter().map(|(_, v)| v).collect()
        }
        _ => Vec::new(),
    };
    items
        .into_iter()
        .map(|seg| {
            let code = seg
                .get("Status")
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
                .unwrap_or(0);
            F1MiniSectorStatus::from_code(code)
        })
        .collect()
}

fn get_str(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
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

    #[test]
    fn deep_merge_handles_array_indexed_object_patch() {
        let mut base = json!({
            "Sectors": [
                {"Value": "28.100", "PersonalFastest": false},
                {"Value": "", "PersonalFastest": false},
                {"Value": "", "PersonalFastest": false}
            ]
        });
        let patch = json!({
            "Sectors": {
                "1": {"Value": "35.420", "OverallFastest": true}
            }
        });
        deep_merge(&mut base, patch);
        assert_eq!(base["Sectors"][0]["Value"], "28.100");
        assert_eq!(base["Sectors"][1]["Value"], "35.420");
        assert_eq!(base["Sectors"][1]["OverallFastest"], true);
    }

    #[test]
    fn parses_grid_gain_stints_and_mini_sectors() {
        let mut topics = BTreeMap::new();
        topics.insert(
            "DriverList".to_string(),
            json!({
                "1": { "Tla": "VER", "FullName": "Max VERSTAPPEN", "TeamName": "Red Bull Racing", "TeamColour": "3671C6" }
            }),
        );
        topics.insert(
            "TimingData".to_string(),
            json!({
                "Lines": {
                    "1": {
                        "Position": "2",
                        "BestLapTime": { "Value": "1:27.335", "Lap": 42 },
                        "Sectors": [
                            { "Value": "17.100", "OverallFastest": true, "Segments": [{"Status": 2051}, {"Status": 2049}, {"Status": 2048}] },
                            { "Value": "36.200", "PersonalFastest": true },
                            { "Value": "34.035" }
                        ],
                        "Speeds": { "I1": {"Value": "290"}, "I2": {"Value": "305"}, "FL": {"Value": "255"}, "ST": {"Value": "328"} }
                    }
                }
            }),
        );
        topics.insert(
            "TimingAppData".to_string(),
            json!({
                "Lines": {
                    "1": {
                        "GridPos": "5",
                        "Stints": [
                            { "Compound": "MEDIUM", "TotalLaps": 18, "New": "true" },
                            { "Compound": "HARD", "TotalLaps": 24, "New": "false" }
                        ]
                    }
                }
            }),
        );

        let drivers = parse_drivers(&topics);
        assert_eq!(drivers.len(), 1);
        let d = &drivers[0];
        assert_eq!(d.grid_position, Some(5));
        assert_eq!(d.position_gain, Some(3));
        assert_eq!(d.stint_history.len(), 2);
        assert_eq!(d.stint_history[0].compound, "MEDIUM");
        assert_eq!(d.stint_history[1].compound, "HARD");
        assert_eq!(d.speeds.st, "328");
        assert_eq!(
            d.sectors[0].segments,
            vec![
                F1MiniSectorStatus::Purple,
                F1MiniSectorStatus::Green,
                F1MiniSectorStatus::Yellow
            ]
        );
        assert!(d.best_lap_overall_fastest);
    }
}
