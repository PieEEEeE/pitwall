# PitWall — Official F1 & MotoGP Live Timing (Rust TUI)

A pit-wall style terminal live timing dashboard written in Rust (`ratatui` + `tokio`), connected directly to the **official Formula 1** and **official MotoGP** live timing feeds.

## Official Data Sources

- **Formula 1 (ASP.NET Core SignalR WebSocket)**
  - Negotiation: `POST https://livetiming.formula1.com/signalrcore/negotiate?negotiateVersion=1`
  - Live Stream: `wss://livetiming.formula1.com/signalrcore`
  - Static Session Metadata: `https://livetiming.formula1.com/static/SessionInfo.json`
  - Subscribed topics: `TimingData`, `TimingAppData`, `DriverList`, `WeatherData`, `TrackStatus`, `LapCount`, `SessionInfo`, `SessionData`, `ExtrapolatedClock`, `RaceControlMessages`, `TopThree`, `TimingStats`, `TeamRadio`, `Heartbeat`.
- **MotoGP (Pulselive Live Timing Gateway)**
  - Live Timing: `GET https://api.motogp.pulselive.com/motogp/v1/timing-gateway/livetiming-lite`

## Running

```bash
# Launch the interactive TUI (defaults to Formula 1 view)
cargo run --release

# Launch directly into MotoGP or Split Pit-Wall view
cargo run --release -- --view motogp
cargo run --release -- --view split

# Verify live connectivity and print a snapshot from both official feeds
cargo run --release -- --snapshot
```

## Keyboard Controls

| Key | Action |
| --- | --- |
| `1` | Formula 1 full timing tower + FIA Race Control |
| `2` | MotoGP full timing tower + circuit info |
| `3` | Split Pit-Wall view (F1 & MotoGP side by side) |
| `Tab` | Switch focused pane in Split view (or cycle tabs) |
| `↑` / `↓` or `j` / `k` | Scroll driver / rider table |
| `PgUp` / `PgDn` | Page scroll |
| `m` | Toggle FIA Race Control feed in F1 view |
| `r` | Force immediate reconnect / refresh on both feeds |
| `?` | Toggle help overlay |
| `q` / `Ctrl+C` | Quit |
