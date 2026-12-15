//! Categorized search types and results for LavaSearch.

use crate::track::playlist::AudioPlaylist;
use crate::track::AudioTrack;

/// Search result categories supported by `GET /v4/loadsearch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchType {
    /// Individual tracks.
    Track,
    /// Albums.
    Album,
    /// Artists.
    Artist,
    /// Playlists.
    Playlist,
    /// Free-text search suggestions.
    Text,
}

impl SearchType {
    /// Parse a search type name (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "track" => Some(Self::Track),
            "album" => Some(Self::Album),
            "artist" => Some(Self::Artist),
            "playlist" => Some(Self::Playlist),
            "text" => Some(Self::Text),
            _ => None,
        }
    }
}

/// Categorized search result returned by [`AudioPlayerManager::load_search`](crate::AudioPlayerManager::load_search).
#[derive(Default)]
pub struct AudioSearchResult {
    /// Matched tracks.
    pub tracks: Vec<Box<dyn AudioTrack>>,
    /// Matched albums.
    pub albums: Vec<AudioPlaylist>,
    /// Matched artists.
    pub artists: Vec<AudioPlaylist>,
    /// Matched playlists.
    pub playlists: Vec<AudioPlaylist>,
    /// Free-text suggestions.
    pub texts: Vec<String>,
}

impl AudioSearchResult {
    /// Returns `true` if all result categories are empty.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
            && self.albums.is_empty()
            && self.artists.is_empty()
            && self.playlists.is_empty()
            && self.texts.is_empty()
    }
}
