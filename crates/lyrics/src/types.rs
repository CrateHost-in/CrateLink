//! Core data types for lyrics queries and resolved lyrics payloads.

/// Input parameters describing a track to look up lyrics for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct LyricsQuery {
    /// Track title.
    pub title: String,
    /// Track artist / author.
    pub author: String,
    /// Source-specific track identifier.
    pub identifier: String,
    /// Name of the track's origin source (e.g. `youtube`, `spotify`).
    pub source_name: String,
    /// Optional canonical track URI.
    pub uri: Option<String>,
    /// Track duration in milliseconds, if known.
    pub duration_ms: Option<u64>,
    /// Optional ISRC code.
    pub isrc: Option<String>,
}

/// A single word with start timestamp and duration for word-by-word synced lyrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsWord {
    /// Start timestamp in milliseconds.
    pub timestamp: u64,
    /// Duration in milliseconds (0 if unknown).
    pub duration: u64,
    /// Word text.
    pub text: String,
}

/// A single lyric line, optionally carrying timing, word timings, and backing vocals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsLine {
    /// Start timestamp in milliseconds.
    pub timestamp: u64,
    /// Duration in milliseconds (0 if unknown).
    pub duration: u64,
    /// Line text.
    pub text: String,
    /// Optional word-by-word timings.
    pub words: Option<Vec<LyricsWord>>,
    /// Optional nested backing vocal line.
    pub background: Option<Box<LyricsLine>>,
}

impl LyricsLine {
    /// Construct a plain timed lyric line with no word timings or backing vocal.
    pub fn line(timestamp: u64, duration: u64, text: String) -> Self {
        Self {
            timestamp,
            duration,
            text,
            words: None,
            background: None,
        }
    }
}

/// Resolved lyrics payload returned by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsData {
    /// Source name from the originating query.
    pub source_name: String,
    /// Provider that resolved these lyrics (e.g. `lrclib`).
    pub provider: String,
    /// Full plain text lyrics (may be empty if only timed lines are present).
    pub text: String,
    /// Timed lyric lines, if available.
    pub lines: Option<Vec<LyricsLine>>,
}
