# PitWall — Official F1 & MotoGP Live Timing (Rust TUI)

A pit-wall style terminal live timing dashboard written in Rust (`ratatui` + `tokio`), connected directly to the **official Formula 1** and **official MotoGP** live timing feeds.

## Features

- **Formula 1 Live Timing (ASP.NET Core SignalR WebSocket)**: Full timing tower with starting grid position gain (`▲`/`▼`), team color bars, tyre compounds & stint ages, purple/green/yellow lap & sector highlights, speed traps, live weather, and FIA Race Control messages.
- **MotoGP Live Timing (Pulselive Live Timing Gateway)**: Live rider tower, session & circuit specs, best/last lap timing, gaps, pit/track status, and session fastest lap banner.
- **Split Pit-Wall View**: Watch Formula 1 and MotoGP side-by-side simultaneously.
- **Pit-Wall Inspector (`Enter`)**: Deep telemetry drawer showing full **tyre stint strategy timeline**, **colored F1 mini-sector bars** (S1/S2/S3), all 4 speed traps (`I1`, `I2`, `FL`, `ST`), last-vs-PB delta, and head-to-head comparison.
- **Head-to-Head Compare (`c`)**: Pin any driver or rider as a reference (`◆`) to see live best-lap and sector deltas against everyone else in the session.
- **Favorites & Pinning (`f` / `F`)**: Star favorite drivers/riders (`★`) and optionally filter to favorites only.
- **Instant Search & Filter (`/`)**: Live filter by driver/rider name, TLA, racing number, team, bike, or tyre compound.
- **Interactive Column Sorting (`s`)**: Cycle between Position, Best Lap (true pace), Last Lap, and Speed Trap (F1) / Total Laps (MotoGP).
- **Scrollable FIA Race Control Log (`l`, `[` / `]`)**: Browse up to 100 timestamped FIA messages with flag color tags.
- **Pause / Freeze Display (`Space`)**: Freeze the timing screen while live feeds remain connected in the background.
- **CSV Export (`e`)**: Export the active timing table to a timestamped `.csv` file.
- **Live Flag & Fastest-Lap Alerts (`b`)**: Optional terminal bell + toast notifications when track flags change or a new purple fastest lap is set.
- **Full Mouse & Keyboard Support**: Click tabs/rows and scroll with the mouse wheel, or drive entirely from the keyboard.

## Official Data Sources

- **Formula 1 (ASP.NET Core SignalR WebSocket)**
  - Negotiation: `POST https://livetiming.formula1.com/signalrcore/negotiate?negotiateVersion=1`
  - Live Stream: `wss://livetiming.formula1.com/signalrcore`
  - Static Session Metadata: `https://livetiming.formula1.com/static/SessionInfo.json`
- **MotoGP (Pulselive Live Timing Gateway)**
  - Live Timing: `GET https://api.motogp.pulselive.com/motogp/v1/timing-gateway/livetiming-lite`

## Running

```bash
# Double-click pitwall.exe on Windows, or run via Cargo:
cargo run --release

# Launch directly into MotoGP or Split Pit-Wall view
cargo run --release -- --view motogp
cargo run --release -- --view split

# Verify live connectivity and print a snapshot from both official feeds
cargo run --release -- --snapshot
```

## Controls

| Key / Mouse | Action |
| --- | --- |
| `1` / `2` / `3` (or click tabs) | Formula 1 / MotoGP / Split Pit-Wall view |
| `Tab` | Switch focused pane in Split view (or cycle tabs) |
| `↑` / `↓` / `j` / `k` / Wheel / Click | Select & scroll driver / rider timing tower |
| `Enter` | Open Pit-Wall Inspector (stints, mini-sectors, speeds, H2H) |
| `/` | Live search & filter (press `Esc` to clear) |
| `s` | Cycle sort order (Pos → Best Lap → Last Lap → Speed/Laps) |
| `f` / `F` | Pin favorite (`★`) / toggle Favorites-only view |
| `c` | Set / clear Head-to-Head compare anchor (`◆`) |
| `Space` | Pause / resume screen updates |
| `e` | Export current timing tower to CSV |
| `m` / `l` / `[` `]` | Toggle Race Control / open full log / scroll inline |
| `b` | Toggle bell alerts for flags & fastest laps |
| `r` | Force immediate reconnect / refresh on both feeds |
| `?` / `Esc` | Help overlay / close modal / clear active filter |
| `q` / `Ctrl+C` | Quit |
