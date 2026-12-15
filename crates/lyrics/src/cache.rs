//! In-memory TTL + LRU cache for lyrics lookups.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::types::{LyricsData, LyricsQuery};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    title: String,
    author: String,
    duration_secs: Option<u64>,
    synced_only: bool,
    skip_track_source: bool,
}

impl CacheKey {
    pub fn from_query(query: &LyricsQuery, synced_only: bool, skip_track_source: bool) -> Self {
        Self {
            title: query.title.trim().to_lowercase(),
            author: query.author.trim().to_lowercase(),
            duration_secs: query.duration_ms.map(|ms| ms / 1000),
            synced_only,
            skip_track_source,
        }
    }
}

#[derive(Debug, Clone)]
struct CacheEntry {
    value: Option<LyricsData>,
    expires_at: Instant,
    last_used: u64,
}

/// Bounded in-memory TTL + LRU cache for resolved lyrics (and negative misses).
#[derive(Debug)]
pub struct LyricsCache {
    max_entries: usize,
    hit_ttl: Duration,
    miss_ttl: Duration,
    inner: Mutex<CacheState>,
}

#[derive(Debug, Default)]
struct CacheState {
    entries: HashMap<CacheKey, CacheEntry>,
    clock: u64,
}

impl LyricsCache {
    pub fn new(max_entries: usize, hit_ttl: Duration, miss_ttl: Duration) -> Self {
        Self {
            max_entries: max_entries.max(1),
            hit_ttl,
            miss_ttl,
            inner: Mutex::new(CacheState::default()),
        }
    }

    /// Look up a cached result. Returns `Some(cached_value)` if present and unexpired,
    /// or `None` on a cache miss / expired entry.
    pub fn get(&self, key: &CacheKey) -> Option<Option<LyricsData>> {
        let mut state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();

        let expired = state
            .entries
            .get(key)
            .is_some_and(|entry| now >= entry.expires_at);
        if expired {
            state.entries.remove(key);
            return None;
        }

        state.clock += 1;
        let tick = state.clock;
        let entry = state.entries.get_mut(key)?;
        entry.last_used = tick;
        Some(entry.value.clone())
    }

    /// Insert a resolved result (hit or negative miss) into the cache, evicting LRU if full.
    pub fn insert(&self, key: CacheKey, value: Option<LyricsData>) {
        let mut state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let ttl = if value.is_some() {
            self.hit_ttl
        } else {
            self.miss_ttl
        };

        // Prune expired entries first if we are at capacity.
        if state.entries.len() >= self.max_entries && !state.entries.contains_key(&key) {
            state.entries.retain(|_, v| now < v.expires_at);
        }

        // Evict least-recently-used entry if still at capacity.
        while state.entries.len() >= self.max_entries && !state.entries.contains_key(&key) {
            if let Some(lru_key) = state
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
            {
                state.entries.remove(&lru_key);
            } else {
                break;
            }
        }

        state.clock += 1;
        let tick = state.clock;
        state.entries.insert(
            key,
            CacheEntry {
                value,
                expires_at: now + ttl,
                last_used: tick,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_query(title: &str) -> LyricsQuery {
        LyricsQuery {
            title: title.to_owned(),
            author: "Artist".to_owned(),
            duration_ms: Some(180_000),
            ..Default::default()
        }
    }

    #[test]
    fn lru_eviction_keeps_recent_entries() {
        let cache = LyricsCache::new(2, Duration::from_secs(60), Duration::from_secs(10));
        let k1 = CacheKey::from_query(&sample_query("One"), false, false);
        let k2 = CacheKey::from_query(&sample_query("Two"), false, false);
        let k3 = CacheKey::from_query(&sample_query("Three"), false, false);

        cache.insert(k1.clone(), None);
        cache.insert(k2.clone(), None);
        // Touch k1 so k2 becomes the LRU entry.
        assert!(cache.get(&k1).is_some());
        cache.insert(k3.clone(), None);

        assert!(cache.get(&k1).is_some());
        assert!(cache.get(&k2).is_none());
        assert!(cache.get(&k3).is_some());
    }

    #[test]
    fn expired_entries_are_evicted_on_get() {
        let cache = LyricsCache::new(4, Duration::from_millis(1), Duration::from_millis(1));
        let k = CacheKey::from_query(&sample_query("Short"), false, false);
        cache.insert(k.clone(), None);
        std::thread::sleep(Duration::from_millis(5));
        assert!(cache.get(&k).is_none());
    }
}
