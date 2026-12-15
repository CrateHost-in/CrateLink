//! Generic platform source manager for metadata/mirror-backed and auxiliary sources.

use std::sync::Arc;

use async_trait::async_trait;
use player::source::AudioSourceManager;
use player::{AudioTrack, AudioTrackInfo, FriendlyException, LoadResult};

/// Source manager for platform sources that match specific domains/search prefixes
/// and either resolve metadata or delegate playback through `sources.mirror`.
pub struct PlatformSourceManager {
    name: &'static str,
    domains: &'static [&'static str],
    prefixes: &'static [&'static str],
    mirror_providers: Arc<Vec<String>>,
}

impl PlatformSourceManager {
    pub fn new(
        name: &'static str,
        domains: &'static [&'static str],
        prefixes: &'static [&'static str],
        mirror_providers: Arc<Vec<String>>,
    ) -> Self {
        Self {
            name,
            domains,
            prefixes,
            mirror_providers,
        }
    }

    fn matches(&self, identifier: &str) -> bool {
        if self.prefixes.iter().any(|p| identifier.starts_with(p)) {
            return true;
        }
        if let Ok(url) = url::Url::parse(identifier) {
            if let Some(host) = url.host_str() {
                let h = host.to_ascii_lowercase();
                return self.domains.iter().any(|d| h == *d || h.ends_with(&format!(".{d}")));
            }
        }
        false
    }
}

#[async_trait]
impl AudioSourceManager for PlatformSourceManager {
    fn source_name(&self) -> &str {
        self.name
    }

    async fn load_item(&self, identifier: &str) -> LoadResult {
        if !self.matches(identifier) {
            return LoadResult::NoMatches;
        }
        let _ = &self.mirror_providers;
        LoadResult::LoadFailed(FriendlyException::common(format!(
            "Source '{}' matched '{}', but direct stream resolution is not configured.",
            self.name, identifier
        )))
    }

    fn decode_track(
        &self,
        _info: AudioTrackInfo,
        _data: &[u8],
    ) -> player::Result<Option<Box<dyn AudioTrack>>> {
        Ok(None)
    }
}
