//! Flowery TTS source manager (`ftts://<text>?voice=...&speed=...`).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use player::source::AudioSourceManager;
use player::track::TrackStream;
use player::{AudioTrack, AudioTrackInfo, LoadResult};
use reqwest::Client;

use crate::config::FloweryConfig;
use crate::http_media::{build_http_client, HttpMediaSource};

pub struct FloweryAudioSourceManager {
    config: Arc<FloweryConfig>,
    client: Arc<Client>,
}

impl FloweryAudioSourceManager {
    pub fn new(config: FloweryConfig) -> Self {
        let client = Arc::new(build_http_client(None, Duration::from_secs(15)));
        Self {
            config: Arc::new(config),
            client,
        }
    }

    pub fn build_tts_url(&self, identifier: &str) -> Option<(String, String)> {
        let rest = identifier.strip_prefix("ftts://")?;
        let (raw_text, raw_query) = match rest.split_once('?') {
            Some((t, q)) => (t, Some(q)),
            None => (rest, None),
        };
        let text = percent_encoding::percent_decode_str(raw_text)
            .decode_utf8_lossy()
            .into_owned();
        if text.trim().is_empty() {
            return None;
        }

        let mut voice = self.config.voice.clone();
        let mut translate = self.config.translate;
        let mut silence = self.config.silence;
        let mut speed = self.config.speed;
        let mut audio_format = self.config.audio_format.clone();

        if !self.config.enforce_config {
            if let Some(q) = raw_query {
                for (k, v) in url::form_urlencoded::parse(q.as_bytes()) {
                    match k.as_ref() {
                        "voice" if !v.is_empty() => voice = v.into_owned(),
                        "translate" => translate = v == "true" || v == "1",
                        "silence" => {
                            if let Ok(s) = v.parse::<u64>() {
                                silence = s.min(10_000);
                            }
                        }
                        "speed" => {
                            if let Ok(sp) = v.parse::<f64>() {
                                speed = sp.clamp(0.5, 10.0);
                            }
                        }
                        "audio_format" | "format" if !v.is_empty() => {
                            audio_format = v.into_owned();
                        }
                        _ => {}
                    }
                }
            }
        }

        let enc_text = utf8_percent_encode(&text, NON_ALPHANUMERIC).to_string();
        let enc_voice = utf8_percent_encode(&voice, NON_ALPHANUMERIC).to_string();
        let url = format!(
            "https://api.flowery.pw/v1/tts?voice={enc_voice}&text={enc_text}&translate={translate}&silence={silence}&speed={speed}&audio_format={audio_format}"
        );
        Some((text, url))
    }
}

#[async_trait]
impl AudioSourceManager for FloweryAudioSourceManager {
    fn source_name(&self) -> &str {
        "flowery"
    }

    async fn load_item(&self, identifier: &str) -> LoadResult {
        let Some((text, tts_url)) = self.build_tts_url(identifier) else {
            return LoadResult::NoMatches;
        };

        let info = AudioTrackInfo::builder(identifier)
            .title(text)
            .author("Flowery TTS")
            .length(u64::MAX)
            .is_stream(false)
            .uri(tts_url.clone())
            .build();

        LoadResult::Track(Box::new(FloweryAudioTrack {
            info,
            tts_url,
            client: Arc::clone(&self.client),
        }))
    }

    fn decode_track(
        &self,
        info: AudioTrackInfo,
        _data: &[u8],
    ) -> player::Result<Option<Box<dyn AudioTrack>>> {
        let tts_url = info.uri.clone().unwrap_or_default();
        Ok(Some(Box::new(FloweryAudioTrack {
            info,
            tts_url,
            client: Arc::clone(&self.client),
        })))
    }
}

pub struct FloweryAudioTrack {
    pub info: AudioTrackInfo,
    pub tts_url: String,
    pub client: Arc<Client>,
}

impl AudioTrack for FloweryAudioTrack {
    fn info(&self) -> &AudioTrackInfo {
        &self.info
    }

    fn source_name(&self) -> &str {
        "flowery"
    }

    fn open_stream(&self) -> player::Result<TrackStream> {
        let media = HttpMediaSource::open((*self.client).clone(), self.tts_url.clone(), &[])?;
        Ok(TrackStream::new(Box::new(media)))
    }

    fn clone_track(&self) -> Box<dyn AudioTrack> {
        Box::new(Self {
            info: self.info.clone(),
            tts_url: self.tts_url.clone(),
            client: Arc::clone(&self.client),
        })
    }
}
