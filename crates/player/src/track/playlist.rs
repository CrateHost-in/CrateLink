//! Playlist container returned by source managers.

use serde_json::{Map, Value};

use super::AudioTrack;

/// A collection of tracks loaded from a playlist or search result.
pub struct AudioPlaylist {
    /// Display name of the playlist (or search query).
    pub name: String,
    /// Loaded tracks.
    pub tracks: Vec<Box<dyn AudioTrack>>,
    /// Index of the selected track, if any.
    pub selected_track: Option<usize>,
    /// Whether this playlist represents a search result.
    pub is_search_result: bool,
    /// Additional plugin-supplied metadata.
    pub plugin_info: Map<String, Value>,
}

impl AudioPlaylist {
    /// Create a new [`AudioPlaylist`].
    pub fn new(
        name: impl Into<String>,
        tracks: Vec<Box<dyn AudioTrack>>,
        selected_track: Option<usize>,
        is_search_result: bool,
    ) -> Self {
        Self {
            name: name.into(),
            tracks,
            selected_track,
            is_search_result,
            plugin_info: Map::new(),
        }
    }
}
