//! High-level lyrics lookup service with caching and provider orchestration.

use std::time::Duration;

use reqwest::Client;

use crate::cache::{CacheKey, LyricsCache};
use crate::config::LyricsConfig;
use crate::providers::lrclib::LrclibProvider;
use crate::types::{LyricsData, LyricsQuery};

const DEFAULT_CACHE_CAPACITY: usize = 512;
const DEFAULT_HIT_TTL: Duration = Duration::from_secs(3600);
const DEFAULT_MISS_TTL: Duration = Duration::from_secs(300);
const DEFAULT_HTTP_TIMEOUT: Duration = Duration::from_secs(8);

/// Orchestrates configured lyrics providers and caches resolved results in memory.
#[derive(Debug)]
pub struct LyricsService {
    config: LyricsConfig,
    lrclib: Option<LrclibProvider>,
    cache: LyricsCache,
}

impl LyricsService {
    /// Construct a [`LyricsService`] from the given [`LyricsConfig`].
    pub fn new(config: &LyricsConfig) -> Self {
        let client = Client::builder()
            .timeout(DEFAULT_HTTP_TIMEOUT)
            .pool_max_idle_per_host(16)
            .tcp_keepalive(Some(Duration::from_secs(30)))
            .user_agent("CrateLink/1.0.0 (https://github.com/CrateHost-in/CrateLink)")
            .build()
            .unwrap_or_else(|_| Client::new());

        let lrclib = config.lrclib.then(|| LrclibProvider::new(client));

        Self {
            config: config.clone(),
            lrclib,
            cache: LyricsCache::new(DEFAULT_CACHE_CAPACITY, DEFAULT_HIT_TTL, DEFAULT_MISS_TTL),
        }
    }

    /// Load lyrics for `query` using all enabled providers.
    pub async fn load_lyrics(&self, query: &LyricsQuery) -> Option<LyricsData> {
        self.load_inner(query, false, false).await
    }

    /// Load lyrics for `query`, skipping the track's own source provider.
    pub async fn load_lyrics_skip_source(&self, query: &LyricsQuery) -> Option<LyricsData> {
        self.load_inner(query, false, true).await
    }

    /// Load timed/synced lyrics for `query` (used by live lyrics subscriptions).
    pub async fn load_lyrics_synced(
        &self,
        query: &LyricsQuery,
        skip_track_source: bool,
    ) -> Option<LyricsData> {
        self.load_inner(query, true, skip_track_source).await
    }

    async fn load_inner(
        &self,
        query: &LyricsQuery,
        synced_only: bool,
        skip_track_source: bool,
    ) -> Option<LyricsData> {
        let key = CacheKey::from_query(query, synced_only, skip_track_source);
        if let Some(cached) = self.cache.get(&key) {
            return cached;
        }

        let mut result = None;

        if let Some(lrclib) = &self.lrclib {
            if !skip_track_source || !query.source_name.eq_ignore_ascii_case("lrclib") {
                result = lrclib.fetch(query, synced_only).await;
            }
        }

        self.cache.insert(key, result.clone());
        result
    }

    /// Returns the enabled provider names for this service.
    pub fn provider_names(&self) -> Vec<String> {
        self.config.provider_names()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_service_returns_none_when_no_provider_enabled() {
        let cfg = LyricsConfig::default();
        assert!(cfg.provider_names().is_empty());
        assert!(cfg.build_service().is_none());
    }

    #[test]
    fn build_service_returns_some_when_lrclib_enabled() {
        let cfg = LyricsConfig {
            lrclib: true,
            ..Default::default()
        };
        assert_eq!(cfg.provider_names(), vec!["lrclib"]);
        let svc = cfg.build_service().expect("service should build");
        assert_eq!(svc.provider_names(), vec!["lrclib"]);
    }

    #[tokio::test]
    async fn disabled_service_caches_negative_miss_and_returns_none() {
        let svc = LyricsService::new(&LyricsConfig::default());
        let query = LyricsQuery {
            title: "Test".to_owned(),
            author: "Artist".to_owned(),
            ..Default::default()
        };
        assert!(svc.load_lyrics(&query).await.is_none());
        // Second call hits the negative cache.
        assert!(svc.load_lyrics(&query).await.is_none());
    }
}
