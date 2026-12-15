//! SoundCloud source manager (`soundcloud.com/...` + `scsearch:`).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use player::search::{AudioSearchResult, SearchType};
use player::source::AudioSourceManager;
use player::track::playlist::AudioPlaylist;
use player::track::TrackStream;
use player::{AudioTrack, AudioTrackInfo, FriendlyException, LoadResult};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use tokio::sync::RwLock;

use crate::cache::LoadCache;
use crate::config::SoundCloudConfig;
use crate::http_media::{build_http_client, HttpMediaSource};

const SOUNDCLOUD_API_V2: &str = "https://api-v2.soundcloud.com";

pub struct SoundCloudAudioSourceManager {
    config: Arc<SoundCloudConfig>,
    client: Arc<Client>,
    client_id: Arc<RwLock<Option<String>>>,
    cache: LoadCache,
}

impl SoundCloudAudioSourceManager {
    pub fn new(config: SoundCloudConfig) -> Self {
        let initial_id = config
            .client_id
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let client = Arc::new(build_http_client(
            config.proxy.as_ref(),
            Duration::from_secs(15),
        ));
        Self {
            config: Arc::new(config),
            client,
            client_id: Arc::new(RwLock::new(initial_id)),
            cache: LoadCache::default(),
        }
    }

    async fn get_client_id(&self) -> player::Result<String> {
        if let Some(ref id) = *self.client_id.read().await {
            return Ok(id.clone());
        }
        let discovered = self.discover_client_id().await?;
        *self.client_id.write().await = Some(discovered.clone());
        Ok(discovered)
    }

    async fn discover_client_id(&self) -> player::Result<String> {
        let html = self
            .client
            .get("https://soundcloud.com")
            .send()
            .await
            .map_err(|e| {
                FriendlyException::suspicious("Failed to reach SoundCloud.").with_cause(e.to_string())
            })?
            .text()
            .await
            .map_err(|e| {
                FriendlyException::suspicious("Failed to read SoundCloud page.")
                    .with_cause(e.to_string())
            })?;

        let script_re = Regex::new(r#"https://a-v2\.sndcdn\.com/assets/[^"]+\.js"#).unwrap();
        let id_re = Regex::new(r#"client_id:"([a-zA-Z0-9]{20,40})""#).unwrap();
        let urls: Vec<String> = script_re
            .find_iter(&html)
            .map(|m| m.as_str().to_string())
            .collect();

        for js_url in urls.into_iter().rev().take(6) {
            if let Ok(resp) = self.client.get(&js_url).send().await {
                if let Ok(js) = resp.text().await {
                    if let Some(cap) = id_re.captures(&js) {
                        return Ok(cap[1].to_string());
                    }
                }
            }
        }

        Err(FriendlyException::fault(
            "Could not discover SoundCloud client_id.",
        ))
    }

    async fn api_get(&self, path: &str) -> player::Result<Value> {
        let mut cid = self.get_client_id().await?;
        for attempt in 0..2 {
            let sep = if path.contains('?') { '&' } else { '?' };
            let url = format!("{SOUNDCLOUD_API_V2}{path}{sep}client_id={cid}");
            let resp = self.client.get(&url).send().await.map_err(|e| {
                FriendlyException::suspicious("SoundCloud API request failed.")
                    .with_cause(e.to_string())
            })?;
            if resp.status().as_u16() == 401 && attempt == 0 {
                *self.client_id.write().await = None;
                cid = self.discover_client_id().await?;
                *self.client_id.write().await = Some(cid.clone());
                continue;
            }
            if !resp.status().is_success() {
                return Err(FriendlyException::suspicious(format!(
                    "SoundCloud API returned HTTP {}",
                    resp.status().as_u16()
                )));
            }
            return resp.json::<Value>().await.map_err(|e| {
                FriendlyException::fault("Invalid JSON from SoundCloud.")
                    .with_cause(e.to_string())
            });
        }
        Err(FriendlyException::suspicious(
            "SoundCloud API authentication failed.",
        ))
    }

    fn parse_track(&self, val: &Value) -> Option<Box<dyn AudioTrack>> {
        if self.config.filter_out_preview_tracks
            && val.get("policy").and_then(|v| v.as_str()) == Some("SNIP")
        {
            return None;
        }
        let id = val.get("id").and_then(|v| v.as_u64())?.to_string();
        let title = val
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown title")
            .to_string();
        let author = val
            .pointer("/user/username")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown artist")
            .to_string();
        let duration = val
            .get("duration")
            .and_then(|v| v.as_u64())
            .unwrap_or(u64::MAX);
        let uri = val
            .get("permalink_url")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let artwork = val
            .get("artwork_url")
            .and_then(|v| v.as_str())
            .map(|s| s.replace("-large.", "-t500x500."));

        let transcoding_url = val
            .pointer("/media/transcodings")
            .and_then(|v| v.as_array())
            .and_then(|arr| {
                arr.iter()
                    .find(|t| {
                        t.pointer("/format/protocol").and_then(|p| p.as_str()) == Some("progressive")
                    })
                    .or_else(|| arr.first())
            })
            .and_then(|t| t.get("url"))
            .and_then(|u| u.as_str())
            .map(str::to_string);

        let mut builder = AudioTrackInfo::builder(&id)
            .title(title)
            .author(author)
            .length(duration)
            .is_stream(false);
        if let Some(u) = uri {
            builder = builder.uri(u);
        }
        if let Some(a) = artwork {
            builder = builder.artwork_url(a);
        }

        Some(Box::new(SoundCloudAudioTrack {
            info: builder.build(),
            transcoding_url,
            client: Arc::clone(&self.client),
            client_id: Arc::clone(&self.client_id),
        }))
    }
}

#[async_trait]
impl AudioSourceManager for SoundCloudAudioSourceManager {
    fn source_name(&self) -> &str {
        "soundcloud"
    }

    async fn load_item(&self, identifier: &str) -> LoadResult {
        if let Some(cached) = self.cache.get(identifier) {
            return cached;
        }
        let result = if let Some(query) = identifier.strip_prefix("scsearch:") {
            if !self.config.allow_search {
                return LoadResult::NoMatches;
            }
            let enc = utf8_percent_encode(query.trim(), NON_ALPHANUMERIC).to_string();
            match self
                .api_get(&format!("/search/tracks?q={enc}&limit=20"))
                .await
            {
                Ok(val) => {
                    let tracks: Vec<Box<dyn AudioTrack>> = val
                        .get("collection")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().filter_map(|t| self.parse_track(t)).collect())
                        .unwrap_or_default();
                    if tracks.is_empty() {
                        LoadResult::NoMatches
                    } else {
                        LoadResult::Playlist(AudioPlaylist {
                            name: format!("Search results for: {}", query.trim()),
                            tracks,
                            selected_track: None,
                            is_search_result: true,
                            plugin_info: Default::default(),
                        })
                    }
                }
                Err(e) => LoadResult::LoadFailed(e),
            }
        } else if identifier.contains("soundcloud.com/") {
            let enc = utf8_percent_encode(identifier, NON_ALPHANUMERIC).to_string();
            match self.api_get(&format!("/resolve?url={enc}")).await {
                Ok(val) => match val.get("kind").and_then(|v| v.as_str()) {
                    Some("track") => match self.parse_track(&val) {
                        Some(t) => LoadResult::Track(t),
                        None => LoadResult::NoMatches,
                    },
                    Some("playlist") => {
                        let name = val
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("SoundCloud Playlist")
                            .to_string();
                        let tracks: Vec<Box<dyn AudioTrack>> = val
                            .get("tracks")
                            .and_then(|v| v.as_array())
                            .map(|arr| arr.iter().filter_map(|t| self.parse_track(t)).collect())
                            .unwrap_or_default();
                        if tracks.is_empty() {
                            LoadResult::NoMatches
                        } else {
                            LoadResult::Playlist(AudioPlaylist {
                                name,
                                tracks,
                                selected_track: None,
                                is_search_result: false,
                                plugin_info: Default::default(),
                            })
                        }
                    }
                    _ => LoadResult::NoMatches,
                },
                Err(e) => LoadResult::LoadFailed(e),
            }
        } else {
            return LoadResult::NoMatches;
        };

        self.cache.insert(identifier.to_string(), &result);
        result
    }

    async fn load_search(&self, query: &str, types: &[SearchType]) -> Option<AudioSearchResult> {
        if !self.config.allow_search || (!types.is_empty() && !types.contains(&SearchType::Track))
        {
            return None;
        }
        match self.load_item(&format!("scsearch:{query}")).await {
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
        Ok(Some(Box::new(SoundCloudAudioTrack {
            info,
            transcoding_url: None,
            client: Arc::clone(&self.client),
            client_id: Arc::clone(&self.client_id),
        })))
    }
}

pub struct SoundCloudAudioTrack {
    pub info: AudioTrackInfo,
    pub transcoding_url: Option<String>,
    pub client: Arc<Client>,
    pub client_id: Arc<RwLock<Option<String>>>,
}

impl AudioTrack for SoundCloudAudioTrack {
    fn info(&self) -> &AudioTrackInfo {
        &self.info
    }

    fn source_name(&self) -> &str {
        "soundcloud"
    }

    fn open_stream(&self) -> player::Result<TrackStream> {
        let Some(ref tc_url) = self.transcoding_url else {
            return Err(FriendlyException::common(
                "SoundCloud track has no playable transcoding URL.",
            ));
        };
        let stream_url = crate::http_media::block_on(async {
            let cid = self.client_id.read().await.clone().unwrap_or_default();
                let sep = if tc_url.contains('?') { '&' } else { '?' };
                let full = format!("{tc_url}{sep}client_id={cid}");
                let val: Value = self
                    .client
                    .get(&full)
                    .send()
                    .await
                    .map_err(|e| {
                        FriendlyException::suspicious("Failed to resolve SoundCloud stream.")
                            .with_cause(e.to_string())
                    })?
                    .json()
                    .await
                    .map_err(|e| {
                        FriendlyException::fault("Invalid SoundCloud stream JSON.")
                            .with_cause(e.to_string())
                    })?;
                val.get("url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .ok_or_else(|| {
                        FriendlyException::suspicious("SoundCloud stream URL missing.")
                    })
        })?;
        let media = HttpMediaSource::open((*self.client).clone(), stream_url, &[])?;
        Ok(TrackStream::new(Box::new(media)))
    }

    fn clone_track(&self) -> Box<dyn AudioTrack> {
        Box::new(Self {
            info: self.info.clone(),
            transcoding_url: self.transcoding_url.clone(),
            client: Arc::clone(&self.client),
            client_id: Arc::clone(&self.client_id),
        })
    }
}
