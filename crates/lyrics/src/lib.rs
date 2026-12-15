//! Lyrics lookup, LRC parsing, and in-memory caching for CrateLink.

pub mod cache;
pub mod config;
pub mod lrc;
pub mod providers;
pub mod service;
pub mod types;

pub use config::{LyricsConfig, ProxyConfig};
pub use service::LyricsService;
pub use types::{LyricsData, LyricsLine, LyricsQuery, LyricsWord};
