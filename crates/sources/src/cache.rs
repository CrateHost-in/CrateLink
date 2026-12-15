//! Fast bounded TTL in-memory cache for `LoadResult` and `AudioSearchResult` lookups.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use player::track::playlist::AudioPlaylist;
use player::{AudioTrack, LoadResult};

const DEFAULT_MAX_ENTRIES: usize = 512;
const DEFAULT_TTL: Duration = Duration::from_secs(300);

enum CachedEntry {
    Track(Box<dyn AudioTrack>),
    Playlist {
        name: String,
        tracks: Vec<Box<dyn AudioTrack>>,
        selected_track: Option<usize>,
        is_search_result: bool,
        plugin_info: serde_json::Map<String, serde_json::Value>,
    },
    NoMatches,
}

impl CachedEntry {
    fn from_load_result(res: &LoadResult) -> Option<Self> {
        match res {
            LoadResult::Track(t) => Some(Self::Track(t.clone_track())),
            LoadResult::Playlist(p) => Some(Self::Playlist {
                name: p.name.clone(),
                tracks: p.tracks.iter().map(|t| t.clone_track()).collect(),
                selected_track: p.selected_track,
                is_search_result: p.is_search_result,
                plugin_info: p.plugin_info.clone(),
            }),
            LoadResult::NoMatches => Some(Self::NoMatches),
            LoadResult::LoadFailed(_) => None,
        }
    }

    fn to_load_result(&self) -> LoadResult {
        match self {
            Self::Track(t) => LoadResult::Track(t.clone_track()),
            Self::Playlist {
                name,
                tracks,
                selected_track,
                is_search_result,
                plugin_info,
            } => LoadResult::Playlist(AudioPlaylist {
                name: name.clone(),
                tracks: tracks.iter().map(|t| t.clone_track()).collect(),
                selected_track: *selected_track,
                is_search_result: *is_search_result,
                plugin_info: plugin_info.clone(),
            }),
            Self::NoMatches => LoadResult::NoMatches,
        }
    }
}

struct Entry {
    value: CachedEntry,
    expires_at: Instant,
}

/// Thread-safe TTL cache for source load/search results.
pub struct LoadCache {
    inner: Mutex<HashMap<String, Entry>>,
    ttl: Duration,
    max_entries: usize,
}

impl LoadCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            inner: Mutex::new(HashMap::with_capacity(max_entries.min(256))),
            ttl,
            max_entries: max_entries.max(1),
        }
    }

    pub fn get(&self, key: &str) -> Option<LoadResult> {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some(entry) = map.get(key) {
            if now < entry.expires_at {
                return Some(entry.value.to_load_result());
            }
        }
        map.remove(key);
        None
    }

    pub fn insert(&self, key: String, result: &LoadResult) {
        let Some(value) = CachedEntry::from_load_result(result) else {
            return;
        };
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if map.len() >= self.max_entries {
            map.retain(|_, v| now < v.expires_at);
            if map.len() >= self.max_entries {
                if let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, v)| v.expires_at)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest_key);
                }
            }
        }
        map.insert(
            key,
            Entry {
                value,
                expires_at: now + self.ttl,
            },
        );
    }
}

impl Default for LoadCache {
    fn default() -> Self {
        Self::new(DEFAULT_TTL, DEFAULT_MAX_ENTRIES)
    }
}
