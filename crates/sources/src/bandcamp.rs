//! Bandcamp source manager (`*.bandcamp.com/track/...`, `/album/...`, `bcsearch:`).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use player::source::AudioSourceManager;
use player::track::playlist::AudioPlaylist;
use player::track::TrackStream;
use player::{AudioTrack, AudioTrackInfo, FriendlyException, LoadResult};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

use crate::cache::LoadCache;
use crate::config::BandcampConfig;
use crate::http_media::{build_http_client, HttpMediaSource};

pub struct BandcampAudioSourceManager {
    config: Arc<BandcampConfig>,
    client: Arc<Client>,
    cache: LoadCache,
}

impl BandcampAudioSourceManager {
    pub fn new(config: BandcampConfig) -> Self {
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

    /// Extract `data-tralbum="..."` JSON from a Bandcamp track/album HTML page.
    pub fn parse_tralbum_from_html(html: &str) -> Option<Value> {
        let re = Regex::new(r#"data-tralbum="([^"]+)""#).ok()?;
        let cap = re.captures(html)?;
        let unescaped = cap[1]
            .replace("&quot;", "\"")
            .replace("&amp;", "&")
            .replace("&#39;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">");
        serde_json::from_str(&unescaped).ok()
    }

    fn tracks_from_tralbum(&self, page_url: &str, val: &Value) -> Vec<Box<dyn AudioTrack>> {
        let album_artist = val
            .get("artist")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown artist");
        let base_url = url::Url::parse(page_url)
            .ok()
            .map(|u| format!("{}://{}", u.scheme(), u.host_str().unwrap_or("")))
            .unwrap_or_default();

        val.get("trackinfo")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let stream_url = item
                            .pointer("/file/mp3-128")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let title = item
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Unknown title")
                            .to_string();
                        let author = item
                            .get("artist")
                            .and_then(|v| v.as_str())
                            .unwrap_or(album_artist)
                            .to_string();
                        let duration_ms = item
                            .get("duration")
                            .and_then(|v| v.as_f64())
                            .map(|s| (s * 1000.0) as u64)
                            .unwrap_or(u64::MAX);
                        let id = item
                            .get("track_id")
                            .or_else(|| item.get("id"))
                            .and_then(|v| v.as_u64())
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| title.clone());
                        let track_path = item
                            .get("title_link")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let uri = if track_path.starts_with("http") {
                            track_path.to_string()
                        } else if !base_url.is_empty() && !track_path.is_empty() {
                            format!("{base_url}{track_path}")
                        } else {
                            page_url.to_string()
                        };

                        let info = AudioTrackInfo::builder(&id)
                            .title(title)
                            .author(author)
                            .length(duration_ms)
                            .is_stream(false)
                            .uri(uri)
                            .build();

                        Some(Box::new(BandcampAudioTrack {
                            info,
                            stream_url,
                            client: Arc::clone(&self.client),
                        }) as Box<dyn AudioTrack>)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[async_trait]
impl AudioSourceManager for BandcampAudioSourceManager {
    fn source_name(&self) -> &str {
        "bandcamp"
    }

    async fn load_item(&self, identifier: &str) -> LoadResult {
        if let Some(cached) = self.cache.get(identifier) {
            return cached;
        }
        let result = if let Some(query) = identifier.strip_prefix("bcsearch:") {
            let enc = utf8_percent_encode(query.trim(), NON_ALPHANUMERIC).to_string();
            let search_url = format!("https://bandcamp.com/search?q={enc}&item_type=t");
            let html = match self.client.get(&search_url).send().await {
                Ok(r) => r.text().await.unwrap_or_default(),
                Err(e) => {
                    return LoadResult::LoadFailed(
                        FriendlyException::suspicious("Bandcamp search failed.")
                            .with_cause(e.to_string()),
                    );
                }
            };
            let url_re =
                Regex::new(r#"href="(https://[a-zA-Z0-9-]+\.bandcamp\.com/track/[^"?#]+)"#).unwrap();
            let mut tracks: Vec<Box<dyn AudioTrack>> = Vec::new();
            let limit = self.config.search_limit.max(1);
            for cap in url_re.captures_iter(&html).take(limit) {
                let u = cap[1].to_string();
                let slug = u.rsplit('/').next().unwrap_or("Bandcamp Track").replace('-', " ");
                let info = AudioTrackInfo::builder(&u)
                    .title(slug)
                    .author("Bandcamp")
                    .length(u64::MAX)
                    .is_stream(false)
                    .uri(u)
                    .build();
                tracks.push(Box::new(BandcampAudioTrack {
                    info,
                    stream_url: None,
                    client: Arc::clone(&self.client),
                }));
            }
            if tracks.is_empty() {
                LoadResult::NoMatches
            } else {
                LoadResult::Playlist(AudioPlaylist {
                    name: format!("Bandcamp search: {}", query.trim()),
                    tracks,
                    selected_track: None,
                    is_search_result: true,
                    plugin_info: Default::default(),
                })
            }
        } else if identifier.contains(".bandcamp.com/") {
            let html = match self.client.get(identifier).send().await {
                Ok(r) if r.status().is_success() => r.text().await.unwrap_or_default(),
                Ok(r) => {
                    return LoadResult::LoadFailed(FriendlyException::suspicious(format!(
                        "Bandcamp returned HTTP {}",
                        r.status().as_u16()
                    )));
                }
                Err(e) => {
                    return LoadResult::LoadFailed(
                        FriendlyException::suspicious("Bandcamp request failed.")
                            .with_cause(e.to_string()),
                    );
                }
            };
            let Some(val) = Self::parse_tralbum_from_html(&html) else {
                return LoadResult::NoMatches;
            };
            let tracks = self.tracks_from_tralbum(identifier, &val);
            if tracks.is_empty() {
                LoadResult::NoMatches
            } else if tracks.len() == 1 && identifier.contains("/track/") {
                LoadResult::Track(tracks.into_iter().next().unwrap())
            } else {
                let name = val
                    .pointer("/current/title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Bandcamp Album")
                    .to_string();
                LoadResult::Playlist(AudioPlaylist {
                    name,
                    tracks,
                    selected_track: None,
                    is_search_result: false,
                    plugin_info: Default::default(),
                })
            }
        } else {
            return LoadResult::NoMatches;
        };

        self.cache.insert(identifier.to_string(), &result);
        result
    }

    fn decode_track(
        &self,
        info: AudioTrackInfo,
        _data: &[u8],
    ) -> player::Result<Option<Box<dyn AudioTrack>>> {
        Ok(Some(Box::new(BandcampAudioTrack {
            info,
            stream_url: None,
            client: Arc::clone(&self.client),
        })))
    }
}

pub struct BandcampAudioTrack {
    pub info: AudioTrackInfo,
    pub stream_url: Option<String>,
    pub client: Arc<Client>,
}

impl AudioTrack for BandcampAudioTrack {
    fn info(&self) -> &AudioTrackInfo {
        &self.info
    }

    fn source_name(&self) -> &str {
        "bandcamp"
    }

    fn open_stream(&self) -> player::Result<TrackStream> {
        let url = if let Some(ref u) = self.stream_url {
            u.clone()
        } else {
            let page_url = self
                .info
                .uri
                .as_deref()
                .ok_or_else(|| FriendlyException::common("Bandcamp track URI missing."))?;
            let html = crate::http_media::block_on(async {
                self.client
                    .get(page_url)
                    .send()
                    .await
                    .map_err(|e| {
                        FriendlyException::suspicious("Failed to load Bandcamp page.")
                            .with_cause(e.to_string())
                    })?
                    .text()
                    .await
                    .map_err(|e| {
                        FriendlyException::suspicious("Failed to read Bandcamp page.")
                            .with_cause(e.to_string())
                    })
            })?;
            let val = BandcampAudioSourceManager::parse_tralbum_from_html(&html)
                .ok_or_else(|| FriendlyException::common("Bandcamp track metadata missing."))?;
            val.pointer("/trackinfo/0/file/mp3-128")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .ok_or_else(|| FriendlyException::common("Bandcamp mp3-128 stream missing."))?
        };
        let media = HttpMediaSource::open((*self.client).clone(), url, &[])?;
        Ok(TrackStream::new(Box::new(media)).with_mime_type("audio/mpeg"))
    }

    fn clone_track(&self) -> Box<dyn AudioTrack> {
        Box::new(Self {
            info: self.info.clone(),
            stream_url: self.stream_url.clone(),
            client: Arc::clone(&self.client),
        })
    }
}
