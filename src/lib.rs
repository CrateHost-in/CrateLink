//! A Lavalink v4 compatible audio node.
//!
//! The crate is the node's control plane: [`api`] serves the HTTP API and the WebSocket,
//! [`engine`] owns the players, node state, SABR, and SponsorBlock integrations, [`network`] handles
//! route planning, [`wire`] defines the Lavalink v4 protocol types, [`settings`] reads
//! `config.toml`, and [`common`] holds shared utilities. Audio decoding and voice transport live
//! in the `player` and `voice` crates.

pub mod api;
pub mod common;
pub mod engine;
pub mod network;
pub mod settings;
pub mod wire;

use std::sync::LazyLock;

use mimalloc::MiMalloc;

pub use settings::Config;

#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;

/// The configuration, read from disk on first use.
pub static CONFIG: LazyLock<Config> = LazyLock::new(Config::new);
