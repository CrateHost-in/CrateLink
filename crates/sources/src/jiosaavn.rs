//! JioSaavn source manager (`jiosaavn.com/...`, `jssearch:`, `jsrec:`, `jsprev:`).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use player::search::{AudioSearchResult, SearchType};
use player::source::AudioSourceManager;
use player::track::playlist::AudioPlaylist;
use player::track::TrackStream;
use player::{AudioTrack, AudioTrackInfo, FriendlyException, LoadResult};
use reqwest::Client;
use serde_json::Value;

use crate::cache::LoadCache;
use crate::config::JioSaavnConfig;
use crate::http_media::{build_http_client, HttpMediaSource};

pub struct JioSaavnAudioSourceManager {
    config: Arc<JioSaavnConfig>,
    client: Arc<Client>,
    cache: LoadCache,
}

impl JioSaavnAudioSourceManager {
    pub fn new(config: JioSaavnConfig) -> Self {
        let client = Arc::new(build_http_client(
            config.proxy.as_ref(),
            Duration::from_secs(15),
        ));
        Self {
            config: Arc::new(config),
            client,
            cache: LoadCache::default(),
        }
    }

    fn api_base(&self) -> &str {
        self.config
            .api_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("https://www.jiosaavn.com/api.php")
    }

    fn parse_song(&self, val: &Value) -> Option<Box<dyn AudioTrack>> {
        let id = val.get("id").and_then(|v| v.as_str())?.to_string();
        let title = val
            .get("title")
            .or_else(|| val.get("song"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown title")
            .to_string();
        let author = val
            .pointer("/more_info/artistMap/primary_artists/0/name")
            .or_else(|| val.get("primary_artists"))
            .or_else(|| val.get("singers"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown artist")
            .to_string();
        let duration_ms = val
            .pointer("/more_info/duration")
            .or_else(|| val.get("duration"))
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| v.as_u64())
            })
            .map(|s| s * 1000)
            .unwrap_or(u64::MAX);
        let uri = val
            .get("perma_url")
            .or_else(|| val.get("url"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let artwork = val
            .get("image")
            .and_then(|v| v.as_str())
            .map(|s| s.replace("150x150", "500x500"));

        let direct_url = val
            .get("media_preview_url")
            .or_else(|| val.pointer("/more_info/vlink"))
            .and_then(|v| v.as_str())
            .map(str::to_string);

        let mut builder = AudioTrackInfo::builder(&id)
            .title(title)
            .author(author)
            .length(duration_ms)
            .is_stream(false);
        if let Some(u) = uri {
            builder = builder.uri(u);
        }
        if let Some(a) = artwork {
            builder = builder.artwork_url(a);
        }

        Some(Box::new(JioSaavnAudioTrack {
            info: builder.build(),
            stream_url: direct_url,
            client: Arc::clone(&self.client),
        }))
    }

    async fn search_songs(&self, query: &str, limit: usize) -> LoadResult {
        let enc = utf8_percent_encode(query.trim(), NON_ALPHANUMERIC).to_string();
        let url = format!(
            "{}?__call=search.getResults&_format=json&_marker=0&api_version=4&ctx=web6dot0&n={}&p=1&q={}",
            self.api_base().trim_end_matches('/'),
            limit.max(1),
            enc
        );
        let resp = match self.client.get(&url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                return LoadResult::LoadFailed(FriendlyException::suspicious(format!(
                    "JioSaavn returned HTTP {}",
                    r.status().as_u16()
                )));
            }
            Err(e) => {
                return LoadResult::LoadFailed(
                    FriendlyException::suspicious("JioSaavn search failed.")
                        .with_cause(e.to_string()),
                );
            }
        };
        let val: Value = match resp.json().await {
            Ok(v) => v,
            Err(e) => {
                return LoadResult::LoadFailed(
                    FriendlyException::fault("Invalid JSON from JioSaavn.")
                        .with_cause(e.to_string()),
                );
            }
        };

        let tracks: Vec<Box<dyn AudioTrack>> = val
            .get("results")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|s| self.parse_song(s)).collect())
            .unwrap_or_default();

        if tracks.is_empty() {
            LoadResult::NoMatches
        } else {
            LoadResult::Playlist(AudioPlaylist {
                name: format!("JioSaavn search: {}", query.trim()),
                tracks,
                selected_track: None,
                is_search_result: true,
                plugin_info: Default::default(),
            })
        }
    }
}

#[async_trait]
impl AudioSourceManager for JioSaavnAudioSourceManager {
    fn source_name(&self) -> &str {
        "jiosaavn"
    }

    async fn load_item(&self, identifier: &str) -> LoadResult {
        if let Some(cached) = self.cache.get(identifier) {
            return cached;
        }
        let result = if let Some(q) = identifier.strip_prefix("jssearch:") {
            self.search_songs(q, self.config.search_limit).await
        } else if let Some(q) = identifier.strip_prefix("jsprev:") {
            self.search_songs(q, 5).await
        } else if let Some(q) = identifier.strip_prefix("jsrec:") {
            self.search_songs(q, self.config.recommendations_limit).await
        } else if identifier.contains("jiosaavn.com/") {
            let slug = identifier
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(identifier);
            self.search_songs(slug, 5).await
        } else {
            return LoadResult::NoMatches;
        };

        self.cache.insert(identifier.to_string(), &result);
        result
    }

    async fn load_search(&self, query: &str, types: &[SearchType]) -> Option<AudioSearchResult> {
        if !types.is_empty() && !types.contains(&SearchType::Track) {
            return None;
        }
        match self.load_item(&format!("jssearch:{query}")).await {
            LoadResult::Playlist(pl) => Some(AudioSearchResult {
                tracks: pl.tracks,
                albums: Vec::new(),
                artists: Vec::new(),
                playlists: Vec::new(),
                texts: Vec::new(),
            }),
            _ => None,
        }
    }

    fn decode_track(
        &self,
        info: AudioTrackInfo,
        _data: &[u8],
    ) -> player::Result<Option<Box<dyn AudioTrack>>> {
        Ok(Some(Box::new(JioSaavnAudioTrack {
            info,
            stream_url: None,
            client: Arc::clone(&self.client),
        })))
    }
}

pub struct JioSaavnAudioTrack {
    pub info: AudioTrackInfo,
    pub stream_url: Option<String>,
    pub client: Arc<Client>,
}

impl AudioTrack for JioSaavnAudioTrack {
    fn info(&self) -> &AudioTrackInfo {
        &self.info
    }

    fn source_name(&self) -> &str {
        "jiosaavn"
    }

    fn open_stream(&self) -> player::Result<TrackStream> {
        let Some(ref url) = self.stream_url else {
            return Err(FriendlyException::common(
                "JioSaavn track has no playable preview/stream URL.",
            ));
        };
        let media = HttpMediaSource::open((*self.client).clone(), url.clone(), &[])?;
        Ok(TrackStream::new(Box::new(media)))
    }

    fn clone_track(&self) -> Box<dyn AudioTrack> {
        Box::new(Self {
            info: self.info.clone(),
            stream_url: self.stream_url.clone(),
            client: Arc::clone(&self.client),
        })
    }
}
