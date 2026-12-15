//! Core track traits, metadata, streams, and load results.

use serde_json::{Map, Value};
use symphonia_core::io::MediaSource;

use crate::error::Result;
use crate::FriendlyException;

pub mod marker;
pub mod playlist;
pub mod state;

use playlist::AudioPlaylist;

/// Metadata describing an [`AudioTrack`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioTrackInfo {
    /// Source-specific track identifier.
    pub identifier: String,
    /// Track title.
    pub title: String,
    /// Track author / artist.
    pub author: String,
    /// Track duration in milliseconds (`u64::MAX` for unknown / live).
    pub length: u64,
    /// Whether the track is a live stream.
    pub is_stream: bool,
    /// Canonical URI, if known.
    pub uri: Option<String>,
    /// Artwork / thumbnail URL, if known.
    pub artwork_url: Option<String>,
    /// ISRC code, if known.
    pub isrc: Option<String>,
}

impl AudioTrackInfo {
    /// Start building an [`AudioTrackInfo`] with the given `identifier`.
    pub fn builder(identifier: impl Into<String>) -> AudioTrackInfoBuilder {
        AudioTrackInfoBuilder {
            identifier: identifier.into(),
            title: String::from("Unknown title"),
            author: String::from("Unknown artist"),
            length: u64::MAX,
            is_stream: false,
            uri: None,
            artwork_url: None,
            isrc: None,
        }
    }

    /// Returns `true` if the track has a finite, known duration.
    pub fn has_known_duration(&self) -> bool {
        self.length != u64::MAX && self.length > 0
    }
}

/// Builder for [`AudioTrackInfo`].
#[derive(Debug, Clone)]
pub struct AudioTrackInfoBuilder {
    identifier: String,
    title: String,
    author: String,
    length: u64,
    is_stream: bool,
    uri: Option<String>,
    artwork_url: Option<String>,
    isrc: Option<String>,
}

impl AudioTrackInfoBuilder {
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.author = author.into();
        self
    }

    pub fn length(mut self, length: u64) -> Self {
        self.length = length;
        self
    }

    pub fn is_stream(mut self, is_stream: bool) -> Self {
        self.is_stream = is_stream;
        self
    }

    pub fn uri(mut self, uri: impl Into<Option<String>>) -> Self {
        self.uri = uri.into();
        self
    }

    pub fn artwork_url(mut self, artwork_url: impl Into<Option<String>>) -> Self {
        self.artwork_url = artwork_url.into();
        self
    }

    pub fn isrc(mut self, isrc: impl Into<Option<String>>) -> Self {
        self.isrc = isrc.into();
        self
    }

    pub fn build(self) -> AudioTrackInfo {
        AudioTrackInfo {
            identifier: self.identifier,
            title: self.title,
            author: self.author,
            length: self.length,
            is_stream: self.is_stream,
            uri: self.uri,
            artwork_url: self.artwork_url,
            isrc: self.isrc,
        }
    }
}

/// Opened audio byte stream plus container/seek hints for the decoder.
pub struct TrackStream {
    /// Underlying byte stream for Symphonia probing and decoding.
    pub source: Box<dyn MediaSource>,
    /// Optional MIME type or file extension hint (e.g., `"audio/webm"`, `"mp3"`).
    pub mime_type: Option<String>,
    /// Whether seeking requires reopening the stream at a target timestamp.
    pub seek_by_restart: bool,
}

impl TrackStream {
    /// Wrap a [`MediaSource`] with default hints.
    pub fn new(source: Box<dyn MediaSource>) -> Self {
        Self {
            source,
            mime_type: None,
            seek_by_restart: false,
        }
    }

    /// Attach a MIME type or extension hint.
    pub fn with_mime_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_type = Some(mime_type.into());
        self
    }

    /// Mark whether seeking restarts the stream instead of byte-seeking.
    pub fn with_seek_by_restart(mut self, seek_by_restart: bool) -> Self {
        self.seek_by_restart = seek_by_restart;
        self
    }
}

/// A playable audio track produced by a source manager.
pub trait AudioTrack: Send + Sync {
    /// Track metadata.
    fn info(&self) -> &AudioTrackInfo;

    /// Name of the owning source manager (e.g., `"youtube"`, `"http"`).
    fn source_name(&self) -> &str;

    /// Open a stream from the beginning of the track.
    fn open_stream(&self) -> Result<TrackStream>;

    /// Open a stream starting at `position_ms` (for non-byte-seekable sources).
    fn open_stream_at(&self, _position_ms: u64) -> Result<TrackStream> {
        self.open_stream()
    }

    /// Open a fallback stream if the primary stream fails mid-playback.
    fn open_fallback_stream(&self, _attempt: usize) -> Result<Option<TrackStream>> {
        Ok(None)
    }

    /// Clone this track as a boxed trait object.
    fn clone_track(&self) -> Box<dyn AudioTrack>;

    /// Encode source-specific payload bytes for track serialization.
    fn encode(&self, _out: &mut Vec<u8>) -> Result<()> {
        Ok(())
    }

    /// Additional plugin-supplied metadata.
    fn plugin_info(&self) -> Map<String, Value> {
        Map::new()
    }
}

/// Result of resolving an identifier through [`AudioPlayerManager::load_item`](crate::AudioPlayerManager::load_item).
pub enum LoadResult {
    /// A single resolved track.
    Track(Box<dyn AudioTrack>),
    /// A playlist or search result.
    Playlist(AudioPlaylist),
    /// No source matched or returned results.
    NoMatches,
    /// Loading failed with a [`FriendlyException`].
    LoadFailed(FriendlyException),
}
