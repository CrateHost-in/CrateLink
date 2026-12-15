//! Local filesystem audio source manager.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use player::source::AudioSourceManager;
use player::track::TrackStream;
use player::{AudioTrack, AudioTrackInfo, FriendlyException, LoadResult};
use symphonia_core::io::MediaSource;

pub struct LocalAudioSourceManager;

impl LocalAudioSourceManager {
    pub fn new() -> Self {
        Self
    }

    fn resolve_path(identifier: &str) -> Option<PathBuf> {
        let raw = if let Some(stripped) = identifier.strip_prefix("file://") {
            stripped
        } else if identifier.contains("://") {
            return None;
        } else {
            identifier
        };
        let path = Path::new(raw);
        if path.is_file() {
            Some(path.to_path_buf())
        } else {
            None
        }
    }
}

impl Default for LocalAudioSourceManager {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl AudioSourceManager for LocalAudioSourceManager {
    fn source_name(&self) -> &str {
        "local"
    }

    async fn load_item(&self, identifier: &str) -> LoadResult {
        let Some(path) = Self::resolve_path(identifier) else {
            return LoadResult::NoMatches;
        };

        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Local file")
            .to_string();
        let uri = path.to_string_lossy().into_owned();

        let info = AudioTrackInfo::builder(&uri)
            .title(title)
            .author("Unknown artist")
            .length(u64::MAX)
            .is_stream(false)
            .uri(uri.clone())
            .build();

        LoadResult::Track(Box::new(LocalAudioTrack { info, path }))
    }

    fn decode_track(
        &self,
        info: AudioTrackInfo,
        _data: &[u8],
    ) -> player::Result<Option<Box<dyn AudioTrack>>> {
        let uri = info.uri.clone().unwrap_or_else(|| info.identifier.clone());
        let path = PathBuf::from(uri.strip_prefix("file://").unwrap_or(&uri));
        Ok(Some(Box::new(LocalAudioTrack { info, path })))
    }
}

pub struct LocalAudioTrack {
    pub info: AudioTrackInfo,
    pub path: PathBuf,
}

impl AudioTrack for LocalAudioTrack {
    fn info(&self) -> &AudioTrackInfo {
        &self.info
    }

    fn source_name(&self) -> &str {
        "local"
    }

    fn open_stream(&self) -> player::Result<TrackStream> {
        let file = File::open(&self.path).map_err(|e| {
            FriendlyException::common(format!("Failed to open local file: {}", e))
        })?;
        let len = file.metadata().map(|m| m.len()).ok();
        Ok(TrackStream::new(Box::new(LocalMediaSource { file, len })))
    }

    fn clone_track(&self) -> Box<dyn AudioTrack> {
        Box::new(Self {
            info: self.info.clone(),
            path: self.path.clone(),
        })
    }
}

struct LocalMediaSource {
    file: File,
    len: Option<u64>,
}

impl Read for LocalMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for LocalMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl MediaSource for LocalMediaSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}
