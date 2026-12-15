//! Configuration types for lyrics providers.

use std::sync::Arc;

use serde::Deserialize;

use crate::service::LyricsService;

/// Optional HTTP/SOCKS proxy configuration for a lyrics provider.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProxyConfig {
    /// Proxy URL (e.g. `http://host:3128` or `socks5://host:1080`).
    pub url: String,
    /// Optional proxy username.
    pub username: String,
    /// Optional proxy password.
    pub password: String,
}

/// Per-provider lyrics configuration, flattened under `[lyrics]` in config.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LyricsConfig {
    pub lrclib: bool,
    pub lrcred: bool,
    pub musixmatch: bool,
    pub genius: bool,
    pub deezer: bool,
    pub netease: bool,
    pub letrasmus: bool,
    pub youtubemusic: bool,
    pub unison: bool,
    pub simpmusic: bool,
    pub megalobiz: bool,
    pub betterlyrics: bool,
    pub betterlyrics_portato: bool,
    pub binilyrics: bool,
    pub lyricsplus: bool,
    pub kugou: bool,
    pub paxsenix: bool,
    pub paxsenix_spotify: bool,
    pub paxsenix_musixmatch: bool,
    pub paxsenix_api_key: String,
    pub deezer_proxy: Option<ProxyConfig>,
    pub simpmusic_proxy: Option<ProxyConfig>,
}

impl LyricsConfig {
    /// Returns the names of all enabled providers in priority order.
    pub fn provider_names(&self) -> Vec<String> {
        let flags: [(&str, bool); 19] = [
            ("lrclib", self.lrclib),
            ("lrcred", self.lrcred),
            ("musixmatch", self.musixmatch),
            ("genius", self.genius),
            ("deezer", self.deezer),
            ("netease", self.netease),
            ("letrasmus", self.letrasmus),
            ("youtubemusic", self.youtubemusic),
            ("unison", self.unison),
            ("simpmusic", self.simpmusic),
            ("megalobiz", self.megalobiz),
            ("betterlyrics", self.betterlyrics),
            ("betterlyricsPortato", self.betterlyrics_portato),
            ("binilyrics", self.binilyrics),
            ("lyricsplus", self.lyricsplus),
            ("kugou", self.kugou),
            ("paxsenix", self.paxsenix),
            ("paxsenixSpotify", self.paxsenix_spotify),
            ("paxsenixMusixmatch", self.paxsenix_musixmatch),
        ];

        flags
            .into_iter()
            .filter_map(|(name, enabled)| enabled.then(|| name.to_owned()))
            .collect()
    }

    /// Build a [`LyricsService`] if at least one provider is enabled, or `None` otherwise.
    pub fn build_service(&self) -> Option<Arc<LyricsService>> {
        if self.provider_names().is_empty() {
            return None;
        }
        Some(Arc::new(LyricsService::new(self)))
    }
}
