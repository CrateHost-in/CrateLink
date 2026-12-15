//! Generic HTTP/HTTPS direct audio URL source manager.

use std::sync::Arc;

use async_trait::async_trait;
use player::source::AudioSourceManager;
use player::track::TrackStream;
use player::{AudioTrack, AudioTrackInfo, FriendlyException, LoadResult};
use reqwest::Client;

use crate::http_media::{shared_client, HttpMediaSource};

pub struct HttpAudioSourceManager {
    client: Arc<Client>,
}

impl HttpAudioSourceManager {
    pub fn new() -> Self {
        Self {
            client: shared_client(None),
        }
    }

    fn is_supported_mime(mime: &str) -> bool {
        let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        m.starts_with("audio/")
            || m.starts_with("video/")
            || m == "application/ogg"
            || m == "application/octet-stream"
            || m == "application/x-mpegurl"
            || m == "application/vnd.apple.mpegurl"
    }

    fn title_from_url(url: &str) -> String {
        url::Url::parse(url)
            .ok()
            .and_then(|u| {
                u.path_segments()
                    .and_then(|mut s| s.next_back().map(str::to_string))
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Unknown title".to_string())
    }
}

impl Default for HttpAudioSourceManager {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl AudioSourceManager for HttpAudioSourceManager {
    fn source_name(&self) -> &str {
        "http"
    }

    async fn load_item(&self, identifier: &str) -> LoadResult {
        if !identifier.starts_with("http://") && !identifier.starts_with("https://") {
            return LoadResult::NoMatches;
        }

        // Probe with HEAD first, falling back to GET if HEAD is disallowed (405/403).
        let mut resp = match self.client.head(identifier).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) if r.status().as_u16() == 405 || r.status().as_u16() == 403 => {
                match self.client.get(identifier).header("Range", "bytes=0-0").send().await {
                    Ok(r2) => r2,
                    Err(e) => {
                        return LoadResult::LoadFailed(
                            FriendlyException::suspicious("HTTP request failed.")
                                .with_cause(e.to_string()),
                        );
                    }
                }
            }
            Ok(r) => {
                return LoadResult::LoadFailed(FriendlyException::suspicious(format!(
                    "HTTP URL returned status {}",
                    r.status().as_u16()
                )));
            }
            Err(e) => {
                return LoadResult::LoadFailed(
                    FriendlyException::suspicious("HTTP request failed.").with_cause(e.to_string()),
                );
            }
        };

        let status = resp.status();
        if !status.is_success() && status.as_u16() != 206 {
            return LoadResult::LoadFailed(FriendlyException::suspicious(format!(
                "HTTP URL returned status {}",
                status.as_u16()
            )));
        }

        let headers = resp.headers().clone();
        // Drop body immediately if GET was used.
        let _ = &mut resp;

        let mime = headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.split(';').next().unwrap_or(s).trim().to_string());

        if let Some(ref m) = mime {
            if !Self::is_supported_mime(m) {
                return LoadResult::NoMatches;
            }
        }

        let icy_name = headers
            .get("icy-name")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let icy_metaint = headers.contains_key("icy-metaint");
        let has_length = headers.contains_key(reqwest::header::CONTENT_LENGTH)
            || headers.contains_key(reqwest::header::CONTENT_RANGE);
        let is_stream = icy_metaint || !has_length;

        let title = icy_name
            .clone()
            .unwrap_or_else(|| Self::title_from_url(identifier));
        let author = icy_name.unwrap_or_else(|| "Unknown artist".to_string());

        let info = AudioTrackInfo::builder(identifier)
            .title(title)
            .author(author)
            .length(u64::MAX)
            .is_stream(is_stream)
            .uri(identifier.to_string())
            .build();

        LoadResult::Track(Box::new(HttpAudioTrack {
            info,
            mime_type: mime,
            client: Arc::clone(&self.client),
        }))
    }

    fn encode_track(&self, track: &dyn AudioTrack, out: &mut Vec<u8>) -> player::Result<()> {
        if let Some(uri) = &track.info().uri {
            out.extend_from_slice(uri.as_bytes());
        } else {
            out.extend_from_slice(track.info().identifier.as_bytes());
        }
        Ok(())
    }

    fn decode_track(
        &self,
        info: AudioTrackInfo,
        data: &[u8],
    ) -> player::Result<Option<Box<dyn AudioTrack>>> {
        let url = if !data.is_empty() {
            String::from_utf8_lossy(data).into_owned()
        } else {
            info.uri.clone().unwrap_or_else(|| info.identifier.clone())
        };
        let mut info = info;
        if info.uri.is_none() {
            info.uri = Some(url);
        }
        Ok(Some(Box::new(HttpAudioTrack {
            info,
            mime_type: None,
            client: Arc::clone(&self.client),
        })))
    }
}

pub struct HttpAudioTrack {
    pub info: AudioTrackInfo,
    pub mime_type: Option<String>,
    pub client: Arc<Client>,
}

impl AudioTrack for HttpAudioTrack {
    fn info(&self) -> &AudioTrackInfo {
        &self.info
    }

    fn source_name(&self) -> &str {
        "http"
    }

    fn open_stream(&self) -> player::Result<TrackStream> {
        let url = self
            .info
            .uri
            .clone()
            .unwrap_or_else(|| self.info.identifier.clone());
        let media = HttpMediaSource::open((*self.client).clone(), url, &[])?;
        let mut stream = TrackStream::new(Box::new(media));
        if let Some(ref mime) = self.mime_type {
            stream = stream.with_mime_type(mime.clone());
        }
        Ok(stream)
    }

    fn clone_track(&self) -> Box<dyn AudioTrack> {
        Box::new(Self {
            info: self.info.clone(),
            mime_type: self.mime_type.clone(),
            client: Arc::clone(&self.client),
        })
    }
}
