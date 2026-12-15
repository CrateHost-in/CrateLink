//! YouTube / YouTube Music source manager using Innertube API + optional `yt-dlp` fallback.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use player::search::{AudioSearchResult, SearchType};
use player::source::AudioSourceManager;
use player::track::playlist::AudioPlaylist;
use player::track::TrackStream;
use player::{AudioTrack, AudioTrackInfo, FriendlyException, LoadResult};
use regex::Regex;
use reqwest::Client;
use serde_json::{json, Value};

use crate::cache::LoadCache;
use crate::config::YouTubeConfig;
use crate::http_media::{build_http_client, HttpMediaSource};

const INNERTUBE_PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const INNERTUBE_SEARCH_URL: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";
const INNERTUBE_BROWSE_URL: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YTMUSIC_SEARCH_URL: &str = "https://music.youtube.com/youtubei/v1/search?prettyPrint=false";

#[derive(Clone, Copy)]
struct InnertubeClient {
    name: &'static str,
    version: &'static str,
    user_agent: &'static str,
    client_id: &'static str,
    os_name: Option<&'static str>,
    os_version: Option<&'static str>,
    device_make: Option<&'static str>,
    device_model: Option<&'static str>,
}

impl InnertubeClient {
    fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_uppercase().as_str() {
            "ANDROID_VR" => Some(Self {
                name: "ANDROID_VR",
                version: "1.60.19",
                user_agent: "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
                client_id: "28",
                os_name: Some("Android"),
                os_version: Some("12L"),
                device_make: Some("Oculus"),
                device_model: Some("Quest 3"),
            }),
            "VISIONOS" => Some(Self {
                name: "VISIONOS",
                version: "0.1",
                user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15",
                client_id: "101",
                os_name: Some("visionOS"),
                os_version: Some("1.0"),
                device_make: Some("Apple"),
                device_model: Some("RealityDevice14,1"),
            }),
            "IOS" => Some(Self {
                name: "IOS",
                version: "19.45.4",
                user_agent: "com.google.ios.youtube/19.45.4 (iPhone16,2; U; CPU iOS 18_1_0 like Mac OS X;)",
                client_id: "5",
                os_name: Some("iPhone"),
                os_version: Some("18.1.0.22B83"),
                device_make: Some("Apple"),
                device_model: Some("iPhone16,2"),
            }),
            "ANDROID" => Some(Self {
                name: "ANDROID",
                version: "19.44.38",
                user_agent: "com.google.android.youtube/19.44.38 (Linux; U; Android 14) gzip",
                client_id: "3",
                os_name: Some("Android"),
                os_version: Some("14"),
                device_make: None,
                device_model: None,
            }),
            "MUSIC" | "ANDROID_MUSIC" => Some(Self {
                name: "ANDROID_MUSIC",
                version: "7.29.52",
                user_agent: "com.google.android.apps.youtube.music/7.29.52 (Linux; U; Android 14) gzip",
                client_id: "21",
                os_name: Some("Android"),
                os_version: Some("14"),
                device_make: None,
                device_model: None,
            }),
            "WEB_SAFARI" => Some(Self {
                name: "WEB",
                version: "2.20241126.01.00",
                user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
                client_id: "1",
                os_name: None,
                os_version: None,
                device_make: None,
                device_model: None,
            }),
            "WEB_EMBEDDED" | "WEB_EMBEDDED_PLAYER" => Some(Self {
                name: "WEB_EMBEDDED_PLAYER",
                version: "1.20241126.01.00",
                user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
                client_id: "56",
                os_name: None,
                os_version: None,
                device_make: None,
                device_model: None,
            }),
            "WEB" => Some(Self {
                name: "WEB",
                version: "2.20241126.01.00",
                user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
                client_id: "1",
                os_name: None,
                os_version: None,
                device_make: None,
                device_model: None,
            }),
            _ => None,
        }
    }

    fn context(&self) -> Value {
        let mut client = json!({
            "clientName": self.name,
            "clientVersion": self.version,
            "hl": "en",
            "gl": "US"
        });
        if let Some(os) = self.os_name {
            client["osName"] = json!(os);
        }
        if let Some(ver) = self.os_version {
            client["osVersion"] = json!(ver);
        }
        if let Some(make) = self.device_make {
            client["deviceMake"] = json!(make);
        }
        if let Some(model) = self.device_model {
            client["deviceModel"] = json!(model);
        }
        json!({ "client": client })
    }
}

pub struct YouTubeAudioSourceManager {
    config: Arc<YouTubeConfig>,
    client: Arc<Client>,
    cache: LoadCache,
    video_id_re: Regex,
    playlist_id_re: Regex,
}

impl YouTubeAudioSourceManager {
    pub fn new(config: YouTubeConfig) -> Self {
        let client = Arc::new(build_http_client(
            config.proxy.as_ref(),
            Duration::from_secs(15),
        ));
        Self {
            config: Arc::new(config),
            client,
            cache: LoadCache::default(),
            video_id_re: Regex::new(r"^[a-zA-Z0-9_-]{11}$").unwrap(),
            playlist_id_re: Regex::new(r"^(PL|OLAK5uy_|UU|RD|LL)[a-zA-Z0-9_-]+$").unwrap(),
        }
    }

    fn extract_video_id(&self, identifier: &str) -> Option<String> {
        if self.config.allow_direct_video_ids && self.video_id_re.is_match(identifier) {
            return Some(identifier.to_string());
        }
        let url = url::Url::parse(identifier).ok()?;
        let host = url.host_str()?.to_ascii_lowercase();
        if host == "youtu.be" {
            let seg = url.path_segments()?.next()?;
            if self.video_id_re.is_match(seg) {
                return Some(seg.to_string());
            }
        }
        if host.ends_with("youtube.com") || host.ends_with("youtube-nocookie.com") {
            if let Some((_, v)) = url.query_pairs().find(|(k, _)| k == "v") {
                if self.video_id_re.is_match(&v) {
                    return Some(v.into_owned());
                }
            }
            let segs: Vec<&str> = url.path_segments()?.collect();
            if segs.len() >= 2 && matches!(segs[0], "shorts" | "live" | "embed" | "v") {
                if self.video_id_re.is_match(segs[1]) {
                    return Some(segs[1].to_string());
                }
            }
        }
        None
    }

    fn extract_playlist_id(&self, identifier: &str) -> Option<String> {
        if self.config.allow_direct_playlist_ids && self.playlist_id_re.is_match(identifier) {
            return Some(identifier.to_string());
        }
        let url = url::Url::parse(identifier).ok()?;
        let host = url.host_str()?.to_ascii_lowercase();
        if host.ends_with("youtube.com") || host == "youtu.be" {
            if let Some((_, list)) = url.query_pairs().find(|(k, _)| k == "list") {
                if !list.is_empty() {
                    return Some(list.into_owned());
                }
            }
        }
        None
    }

    async fn innertube_post(
        &self,
        url: &str,
        client_spec: InnertubeClient,
        body: Value,
    ) -> player::Result<Value> {
        let resp = self
            .client
            .post(url)
            .header("User-Agent", client_spec.user_agent)
            .header("X-YouTube-Client-Name", client_spec.client_id)
            .header("X-YouTube-Client-Version", client_spec.version)
            .header("Origin", "https://www.youtube.com")
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                FriendlyException::suspicious("YouTube Innertube request failed.")
                    .with_cause(e.to_string())
            })?;

        if !resp.status().is_success() {
            return Err(FriendlyException::suspicious(format!(
                "YouTube Innertube returned HTTP {}",
                resp.status().as_u16()
            )));
        }

        resp.json::<Value>().await.map_err(|e| {
            FriendlyException::fault("Invalid JSON from YouTube Innertube.")
                .with_cause(e.to_string())
        })
    }

    async fn load_video(&self, video_id: &str) -> LoadResult {
        let clients: Vec<InnertubeClient> = self
            .config
            .video_clients
            .iter()
            .filter_map(|c| InnertubeClient::from_name(c))
            .collect();
        let clients = if clients.is_empty() {
            vec![InnertubeClient::from_name("ANDROID_VR").unwrap()]
        } else {
            clients
        };

        let mut last_err: Option<FriendlyException> = None;
        for c in clients {
            let body = json!({
                "context": c.context(),
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true,
            });
            match self.innertube_post(INNERTUBE_PLAYER_URL, c, body).await {
                Ok(val) => {
                    if let Some(track) = self.parse_player_track(video_id, &val) {
                        return LoadResult::Track(track);
                    }
                    let reason = val
                        .pointer("/playabilityStatus/reason")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Video unavailable");
                    last_err = Some(FriendlyException::common(reason));
                }
                Err(e) => last_err = Some(e),
            }
        }

        // Fallback to yt-dlp metadata if available.
        if let Ok(track) = self.yt_dlp_metadata(video_id).await {
            return LoadResult::Track(track);
        }

        LoadResult::LoadFailed(
            last_err.unwrap_or_else(|| FriendlyException::common("Failed to load YouTube video.")),
        )
    }

    fn parse_player_track(&self, video_id: &str, val: &Value) -> Option<Box<dyn AudioTrack>> {
        let details = val.get("videoDetails")?;
        let title = details
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown title")
            .to_string();
        let author = details
            .get("author")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown channel")
            .to_string();
        let is_live = details
            .get("isLiveContent")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let length_secs = details
            .get("lengthSeconds")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let length = if is_live || length_secs == 0 {
            u64::MAX
        } else {
            length_secs * 1000
        };
        let artwork_url = details
            .pointer("/thumbnail/thumbnails")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.last())
            .and_then(|t| t.get("url"))
            .and_then(|u| u.as_str())
            .map(str::to_string);

        let stream_url = Self::pick_audio_format_url(val);
        let info = AudioTrackInfo::builder(video_id)
            .title(title)
            .author(author)
            .length(length)
            .is_stream(is_live)
            .uri(format!("https://www.youtube.com/watch?v={video_id}"))
            .artwork_url(artwork_url.unwrap_or_default())
            .build();

        Some(Box::new(YouTubeAudioTrack {
            info,
            cached_stream_url: stream_url,
            config: Arc::clone(&self.config),
            client: Arc::clone(&self.client),
        }))
    }

    fn pick_audio_format_url(val: &Value) -> Option<String> {
        let adaptive = val
            .pointer("/streamingData/adaptiveFormats")
            .and_then(|v| v.as_array())?;
        let mut best: Option<(u64, String)> = None;
        for fmt in adaptive {
            let mime = fmt.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
            if !mime.starts_with("audio/") {
                continue;
            }
            let Some(url) = fmt.get("url").and_then(|v| v.as_str()) else {
                continue;
            };
            let bitrate = fmt.get("bitrate").and_then(|v| v.as_u64()).unwrap_or(0);
            let opus_bonus = if mime.contains("opus") { 1_000_000 } else { 0 };
            let score = bitrate + opus_bonus;
            if best.as_ref().is_none_or(|(b, _)| score > *b) {
                best = Some((score, url.to_string()));
            }
        }
        best.map(|(_, u)| u)
    }

    async fn search_tracks(&self, query: &str, music: bool) -> LoadResult {
        let client_spec = if music {
            InnertubeClient::from_name("MUSIC").unwrap()
        } else {
            InnertubeClient::from_name("WEB").unwrap()
        };
        let url = if music {
            YTMUSIC_SEARCH_URL
        } else {
            INNERTUBE_SEARCH_URL
        };
        let body = json!({
            "context": client_spec.context(),
            "query": query,
            "params": if music { "EgWKAQIIAWoKEAMQBBAJEAoQBQ==" } else { "EgIQAQ==" }
        });

        let val = match self.innertube_post(url, client_spec, body).await {
            Ok(v) => v,
            Err(e) => return LoadResult::LoadFailed(e),
        };

        let mut tracks = Vec::new();
        self.collect_video_renderers(&val, &mut tracks, 25);

        if tracks.is_empty() {
            return LoadResult::NoMatches;
        }

        LoadResult::Playlist(AudioPlaylist {
            name: format!("Search results for: {query}"),
            tracks,
            selected_track: None,
            is_search_result: true,
            plugin_info: Default::default(),
        })
    }

    async fn load_playlist(&self, playlist_id: &str) -> LoadResult {
        let client_spec = InnertubeClient::from_name("WEB").unwrap();
        let browse_id = if playlist_id.starts_with("VL") {
            playlist_id.to_string()
        } else {
            format!("VL{playlist_id}")
        };
        let body = json!({
            "context": client_spec.context(),
            "browseId": browse_id,
        });
        let val = match self
            .innertube_post(INNERTUBE_BROWSE_URL, client_spec, body)
            .await
        {
            Ok(v) => v,
            Err(e) => return LoadResult::LoadFailed(e),
        };

        let title = val
            .pointer("/header/playlistHeaderRenderer/title/simpleText")
            .or_else(|| val.pointer("/metadata/playlistMetadataRenderer/title"))
            .and_then(|v| v.as_str())
            .unwrap_or("YouTube Playlist")
            .to_string();

        let limit = self.config.playlist_page_count.max(1) * 100;
        let mut tracks = Vec::new();
        self.collect_video_renderers(&val, &mut tracks, limit);

        if tracks.is_empty() {
            return LoadResult::NoMatches;
        }

        LoadResult::Playlist(AudioPlaylist {
            name: title,
            tracks,
            selected_track: None,
            is_search_result: false,
            plugin_info: Default::default(),
        })
    }

    fn collect_video_renderers(
        &self,
        val: &Value,
        out: &mut Vec<Box<dyn AudioTrack>>,
        limit: usize,
    ) {
        if out.len() >= limit {
            return;
        }
        match val {
            Value::Object(map) => {
                for key in ["videoRenderer", "playlistVideoRenderer", "compactVideoRenderer"] {
                    if let Some(vr) = map.get(key) {
                        if let Some(track) = self.parse_renderer(vr) {
                            out.push(track);
                            if out.len() >= limit {
                                return;
                            }
                        }
                    }
                }
                for v in map.values() {
                    self.collect_video_renderers(v, out, limit);
                    if out.len() >= limit {
                        return;
                    }
                }
            }
            Value::Array(arr) => {
                for v in arr {
                    self.collect_video_renderers(v, out, limit);
                    if out.len() >= limit {
                        return;
                    }
                }
            }
            _ => {}
        }
    }

    fn parse_renderer(&self, vr: &Value) -> Option<Box<dyn AudioTrack>> {
        let video_id = vr.get("videoId")?.as_str()?;
        let title = vr
            .pointer("/title/runs/0/text")
            .or_else(|| vr.pointer("/title/simpleText"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown title")
            .to_string();
        let author = vr
            .pointer("/ownerText/runs/0/text")
            .or_else(|| vr.pointer("/shortBylineText/runs/0/text"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown channel")
            .to_string();
        let length_text = vr
            .pointer("/lengthText/simpleText")
            .and_then(|v| v.as_str());
        let (length, is_stream) = match length_text.and_then(parse_duration_ms) {
            Some(ms) => (ms, false),
            None => (u64::MAX, true),
        };
        let artwork_url = vr
            .pointer("/thumbnail/thumbnails")
            .and_then(|v| v.as_array())
            .and_then(|a| a.last())
            .and_then(|t| t.get("url"))
            .and_then(|u| u.as_str())
            .map(str::to_string);

        let mut builder = AudioTrackInfo::builder(video_id)
            .title(title)
            .author(author)
            .length(length)
            .is_stream(is_stream)
            .uri(format!("https://www.youtube.com/watch?v={video_id}"));
        if let Some(art) = artwork_url {
            builder = builder.artwork_url(art);
        }
        let info = builder.build();

        Some(Box::new(YouTubeAudioTrack {
            info,
            cached_stream_url: None,
            config: Arc::clone(&self.config),
            client: Arc::clone(&self.client),
        }))
    }

    async fn yt_dlp_metadata(&self, video_id: &str) -> Result<Box<dyn AudioTrack>, ()> {
        let url = format!("https://www.youtube.com/watch?v={video_id}");
        let output = tokio::process::Command::new("yt-dlp")
            .args(["--dump-single-json", "--no-playlist", "-f", "bestaudio", &url])
            .output()
            .await
            .map_err(|_| ())?;
        if !output.status.success() {
            return Err(());
        }
        let val: Value = serde_json::from_slice(&output.stdout).map_err(|_| ())?;
        let title = val
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown title")
            .to_string();
        let author = val
            .get("uploader")
            .or_else(|| val.get("channel"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown channel")
            .to_string();
        let duration_ms = val
            .get("duration")
            .and_then(|v| v.as_f64())
            .map(|s| (s * 1000.0) as u64)
            .unwrap_or(u64::MAX);
        let is_live = val.get("is_live").and_then(|v| v.as_bool()).unwrap_or(false);
        let stream_url = val.get("url").and_then(|v| v.as_str()).map(str::to_string);
        let thumbnail = val
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(str::to_string);

        let mut builder = AudioTrackInfo::builder(video_id)
            .title(title)
            .author(author)
            .length(duration_ms)
            .is_stream(is_live)
            .uri(url);
        if let Some(art) = thumbnail {
            builder = builder.artwork_url(art);
        }
        Ok(Box::new(YouTubeAudioTrack {
            info: builder.build(),
            cached_stream_url: stream_url,
            config: Arc::clone(&self.config),
            client: Arc::clone(&self.client),
        }))
    }
}

fn parse_duration_ms(s: &str) -> Option<u64> {
    let mut total_secs: u64 = 0;
    for part in s.trim().split(':') {
        let n: u64 = part.parse().ok()?;
        total_secs = total_secs * 60 + n;
    }
    Some(total_secs * 1000)
}

#[async_trait]
impl AudioSourceManager for YouTubeAudioSourceManager {
    fn source_name(&self) -> &str {
        "youtube"
    }

    async fn load_item(&self, identifier: &str) -> LoadResult {
        if let Some(cached) = self.cache.get(identifier) {
            return cached;
        }
        let result = if let Some(query) = identifier.strip_prefix("ytsearch:") {
            if !self.config.allow_search {
                return LoadResult::NoMatches;
            }
            self.search_tracks(query.trim(), false).await
        } else if let Some(query) = identifier.strip_prefix("ytmsearch:") {
            if !self.config.allow_search {
                return LoadResult::NoMatches;
            }
            self.search_tracks(query.trim(), true).await
        } else if let Some(video_id) = self.extract_video_id(identifier) {
            self.load_video(&video_id).await
        } else if let Some(playlist_id) = self.extract_playlist_id(identifier) {
            self.load_playlist(&playlist_id).await
        } else {
            return LoadResult::NoMatches;
        };
        self.cache.insert(identifier.to_string(), &result);
        result
    }

    async fn load_search(&self, query: &str, types: &[SearchType]) -> Option<AudioSearchResult> {
        if !self.config.allow_search {
            return None;
        }
        let want_tracks = types.is_empty() || types.contains(&SearchType::Track);
        if !want_tracks {
            return None;
        }
        match self.search_tracks(query, false).await {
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
        Ok(Some(Box::new(YouTubeAudioTrack {
            info,
            cached_stream_url: None,
            config: Arc::clone(&self.config),
            client: Arc::clone(&self.client),
        })))
    }
}

pub struct YouTubeAudioTrack {
    pub info: AudioTrackInfo,
    pub cached_stream_url: Option<String>,
    pub config: Arc<YouTubeConfig>,
    pub client: Arc<Client>,
}

impl YouTubeAudioTrack {
    fn resolve_stream_url(&self, client_index: usize) -> player::Result<String> {
        if client_index == 0 {
            if let Some(ref url) = self.cached_stream_url {
                return Ok(url.clone());
            }
        }

        let clients: Vec<InnertubeClient> = self
            .config
            .playback_clients
            .iter()
            .filter_map(|c| InnertubeClient::from_name(c))
            .collect();

        let video_id = &self.info.identifier;
        let run = |c: InnertubeClient| -> Option<String> {
            let body = json!({
                "context": c.context(),
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true,
            });
            let resp = crate::http_media::block_on(async {
                self.client
                    .post(INNERTUBE_PLAYER_URL)
                    .header("User-Agent", c.user_agent)
                    .header("X-YouTube-Client-Name", c.client_id)
                    .header("X-YouTube-Client-Version", c.version)
                    .json(&body)
                    .send()
                    .await
                    .ok()?
                    .json::<Value>()
                    .await
                    .ok()
            })?;
            YouTubeAudioSourceManager::pick_audio_format_url(&resp)
        };

        for c in clients.into_iter().skip(client_index) {
            if let Some(url) = run(c) {
                return Ok(url);
            }
        }

        // Fallback to yt-dlp CLI if installed.
        let yt_url = format!("https://www.youtube.com/watch?v={video_id}");
        if let Ok(out) = std::process::Command::new("yt-dlp")
            .args(["-f", "bestaudio", "-g", "--no-playlist", &yt_url])
            .output()
        {
            if out.status.success() {
                if let Some(line) = String::from_utf8_lossy(&out.stdout).lines().next() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        return Ok(trimmed.to_string());
                    }
                }
            }
        }

        Err(FriendlyException::suspicious(
            "Could not resolve playable YouTube audio stream.",
        ))
    }
}

impl AudioTrack for YouTubeAudioTrack {
    fn info(&self) -> &AudioTrackInfo {
        &self.info
    }

    fn source_name(&self) -> &str {
        "youtube"
    }

    fn open_stream(&self) -> player::Result<TrackStream> {
        let url = self.resolve_stream_url(0)?;
        let media = HttpMediaSource::open((*self.client).clone(), url, &[])?;
        Ok(TrackStream::new(Box::new(media)).with_seek_by_restart(self.config.sabr))
    }

    fn open_fallback_stream(&self, attempt: usize) -> player::Result<Option<TrackStream>> {
        if attempt >= self.config.playback_clients.len() {
            return Ok(None);
        }
        let url = self.resolve_stream_url(attempt + 1)?;
        let media = HttpMediaSource::open((*self.client).clone(), url, &[])?;
        Ok(Some(
            TrackStream::new(Box::new(media)).with_seek_by_restart(self.config.sabr),
        ))
    }

    fn clone_track(&self) -> Box<dyn AudioTrack> {
        Box::new(Self {
            info: self.info.clone(),
            cached_stream_url: self.cached_stream_url.clone(),
            config: Arc::clone(&self.config),
            client: Arc::clone(&self.client),
        })
    }
}
