<div align="center">

<img src="assets/banner.jpg" alt="CrateLink" width="100%" />

# CrateLink

A standalone, Lavalink v4-compatible Discord audio node written in Rust.

[![CI](https://img.shields.io/github/actions/workflow/status/CrateHost-in/CrateLink/rust.yml?branch=main&style=flat-square&label=CI)](https://github.com/CrateHost-in/CrateLink/actions/workflows/rust.yml)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange?style=flat-square)](https://www.rust-lang.org/)
[![Protocol](https://img.shields.io/badge/protocol-Lavalink%20v4-18181b?style=flat-square)](#api-reference)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)

Maintained by [CrateHost](https://cratehost.in).

</div>

---

## Overview

CrateLink implements the [Lavalink v4](https://lavalink.dev/) REST and WebSocket specification as a single native binary backed by `tokio`, `axum`, `symphonia`, `libopus`, and `mimalloc`. Existing Lavalink v4 client libraries (Shoukaku, Kazagumo, Wavelink, Poru, Lavalink-Client, DisCatSharp) connect without modification.

### Features

- **Audio pipeline (`crates/player`):** Multi-format decoding via Symphonia, 48 kHz stereo Opus encoding, linear and 4-point Hermite resampling, crossfade/gapless transitions, track markers, and an identity-bypass `FilterChain` (volume, 15-band EQ, karaoke, timescale, tremolo, vibrato, rotation, distortion, channel mix, low/high-pass, normalization, echo).
- **Discord voice transport (`crates/voice`):** Voice Gateway v8 WebSocket, UDP hole-punching and IP discovery, zero-allocation in-place RTP encryption (`aead_xchacha20_poly1305_rtpsize`, `aead_aes256_gcm_rtpsize`, `xsalsa20_poly1305*`), and a drift-compensated 20 ms frame pacer with 5-frame silence tails.
- **Media sources (`crates/sources`):** Pooled HTTP/2 keep-alive streaming with range-request seeking, local files, YouTube (`ytsearch:` / `ytmsearch:` + SABR/`yt-dlp` fallback), SoundCloud, Bandcamp, JioSaavn, Flowery TTS, mirror resolution, and an in-memory TTL `LoadCache`.
- **Lyrics (`crates/lyrics`):** Synced and plain lyrics via LRCLIB with LRC/word-timing parsing and bounded LRU+TTL caching.
- **IP rotation (`src/network`):** IPv4/IPv6 `RoutePlanner` supporting `RotateOnBan`, `LoadBalance`, `NanoSwitch`, and `RotatingNanoSwitch`.
- **Observability:** Structured logging, SponsorBlock segment skipping, and optional Prometheus metrics (`/metrics`).

---

## Benchmarks

Measured on a 4-vCPU (`Intel Xeon Gold 6152 @ 2.10GHz`), 8 GB RAM Ubuntu 24.04 host comparing `target/release/cratelink` against `Lavalink.jar` under an identical load: **10 concurrent WebSocket sessions**, **10 concurrent players** (`PATCH` with EQ/timescale filters and identity fast-path), and **1,000 concurrent HTTP requests across 50 workers** (`/v4/info`, `/v4/stats`, `/v4/loadtracks`, `/v4/decodetrack`).

| Metric | CrateLink (Rust) | Lavalink (Java) |
|---|---:|---:|
| Cold start (spawn to HTTP 200) | `47.15 ms` | — |
| Idle memory (`VmRSS` / container) | `13.44 MB` | `501.20 MB` |
| Peak memory (1k burst + 10 players) | `22.23 MB` | `514.40 MB` |
| 10 concurrent WebSocket connects | `16.83 ms` | `30.03 ms` |
| 10 concurrent player `PATCH` (avg) | `8.10 ms` | `66.61 ms` |
| 1,000 HTTP requests (50 workers) | `1,042.5 ms` (`959.3 req/s`) | `2,029.5 ms` (`492.7 req/s`) |
| Burst latency (`avg` / `p50`) | `37.49 ms` / `34.10 ms` | `91.88 ms` / `77.83 ms` |
| Burst latency (`p95` / `p99`) | `81.83 ms` / `102.13 ms` | `200.48 ms` / `274.01 ms` |
| Warm `ytsearch:` (`LoadCache` hit) | `1.31 ms` | `4.00 ms` |
| `/v4/decodetrack` (50 req avg) | `0.78 ms` | `2.24 ms` |

---

## Quick Start

### Build from Source

Prerequisites: Rust `1.85+`, `gcc`, `cmake`, `pkg-config`, and `libopus-dev`.

```sh
git clone https://github.com/CrateHost-in/CrateLink.git
cd CrateLink
cp config.example.toml config.toml
# Edit config.toml: set lavalink.server.password and enable desired [sources.*]
cargo build --release --bin cratelink
./target/release/cratelink config.toml
```

### Docker Compose

```sh
git clone https://github.com/CrateHost-in/CrateLink.git
cd CrateLink
cp config.example.toml config.toml
docker compose up -d
```

Verify the node is responding:

```sh
curl -H "Authorization: your-password" http://127.0.0.1:2333/v4/info
```

### Configuration Precedence

1. First CLI argument (`cratelink /path/to/config.toml`)
2. `CRATELINK_CONFIG` environment variable
3. `./config.toml`

Additional environment variables:
- `PORT`: overrides `server.port`
- `CRATELINK_NO_UPDATE_CHECK`: disables startup release checks when set

See [`config.example.toml`](config.example.toml) for all options.

---

## API Reference

| Method & Path | Description |
|---|---|
| `GET /v4/websocket` | Lavalink v4 WebSocket event and stats stream |
| `GET /v4/info` | Node build info, enabled sources, and filter capabilities |
| `GET /v4/stats` | Active players, CPU load, memory, and frame statistics |
| `GET /v4/loadtracks` | Resolve direct URLs or `ytsearch:` / `ytmsearch:` / `scsearch:` |
| `GET /v4/decodetrack` | Decode a single base64 Lavalink v4 track |
| `POST /v4/decodetracks` | Batch-decode base64 Lavalink v4 tracks |
| `PATCH /v4/sessions/{id}/players/{guildId}` | Play, seek, pause, filter, or update voice state |
| `DELETE /v4/sessions/{id}/players/{guildId}` | Destroy a guild player |
| `GET /v4/lyrics` | Fetch synced or plain lyrics by query |
| `GET /v4/routeplanner/status` | Inspect RoutePlanner IP block state |
| `GET /metrics` | Prometheus metrics endpoint (when enabled) |

---

## Project Structure

```text
├── src/
│   ├── api/        # Axum REST v4 + WebSocket handlers & Prometheus metrics
│   ├── wire/       # Lavalink v4 serde DTOs & event payloads
│   ├── engine/     # Node state, session manager, player orchestration, SponsorBlock, SABR
│   ├── settings/   # TOML config parsing & validation
│   ├── network/    # IP RoutePlanner & rotation strategies
│   └── common/     # Logging, banner, lock & time utilities
└── crates/
    ├── player/     # Symphonia decoder, Opus encoder, DSP filters, resampling, crossfade
    ├── voice/      # Discord Voice Gateway v8, UDP/RTP, AEAD/XSalsa20, 20 ms pacer
    ├── sources/    # HTTP/2, YouTube, SoundCloud, Bandcamp, JioSaavn, Flowery, LoadCache
    └── lyrics/     # LRCLIB client, LRC parser, TTL/LRU cache
```

Run the full test suite:

```sh
cargo test --locked
```

---

## License

MIT License — see [LICENSE](LICENSE). Third-party protocol notices are documented in [NOTICES.md](NOTICES.md).
