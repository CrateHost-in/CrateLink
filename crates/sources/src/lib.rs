//! Audio source managers and `[sources]` configuration for CrateLink.

pub mod bandcamp;
pub mod cache;
pub mod config;
pub mod flowery;
pub mod http;
pub mod http_media;
pub mod jiosaavn;
pub mod local;
pub mod mirror;
pub mod soundcloud;
pub mod youtube;

use std::sync::Arc;

use player::AudioPlayerManager;

pub use config::SourcesConfig;

impl SourcesConfig {
    /// Register all enabled source managers on `manager`.
    ///
    /// Platform sources are registered before the generic `http` and `local` fallback sources.
    pub fn register_all(&self, manager: &AudioPlayerManager) {
        let mirrors = Arc::new(self.mirror.providers.clone());

        if self.youtube.enabled {
            manager.register_source_manager(Arc::new(youtube::YouTubeAudioSourceManager::new(
                self.youtube.clone(),
            )));
        }
        if self.soundcloud.enabled {
            manager.register_source_manager(Arc::new(
                soundcloud::SoundCloudAudioSourceManager::new(self.soundcloud.clone()),
            ));
        }
        if self.bandcamp.enabled {
            manager.register_source_manager(Arc::new(bandcamp::BandcampAudioSourceManager::new(
                self.bandcamp.clone(),
            )));
        }
        if self.jiosaavn.enabled {
            manager.register_source_manager(Arc::new(jiosaavn::JioSaavnAudioSourceManager::new(
                self.jiosaavn.clone(),
            )));
        }
        if self.flowery.enabled {
            manager.register_source_manager(Arc::new(flowery::FloweryAudioSourceManager::new(
                self.flowery.clone(),
            )));
        }

        // Auxiliary / mirror-backed platform sources.
        let aux: &[(&str, bool, &[&str], &[&str])] = &[
            ("gaana", self.gaana.enabled, &["gaana.com"], &["gnsearch:"]),
            ("deezer", self.deezer.enabled, &["deezer.com"], &["dzsearch:", "dzisrc:", "dzrec:", "dzprev:"]),
            ("spotify", self.spotify.enabled, &["open.spotify.com"], &["spsearch:", "sprec:", "spprev:"]),
            ("applemusic", self.applemusic.enabled, &["music.apple.com"], &["amsearch:", "amprev:"]),
            ("amazonmusic", self.amazonmusic.enabled, &["music.amazon.com"], &["azsearch:"]),
            ("tidal", self.tidal.enabled, &["tidal.com", "listen.tidal.com"], &["tdsearch:", "tdrec:"]),
            ("qobuz", self.qobuz.enabled && !self.qobuz.user_token.trim().is_empty(), &["qobuz.com"], &["qbsearch:", "qbisrc:", "qbrec:"]),
            ("pandora", self.pandora.enabled, &["pandora.com"], &["pdsearch:", "pdrec:"]),
            ("audiomack", self.audiomack.enabled, &["audiomack.com"], &["amksearch:"]),
            ("audius", self.audius.enabled, &["audius.co"], &["ausearch:"]),
            ("mixcloud", self.mixcloud.enabled, &["mixcloud.com"], &["mcsearch:"]),
            ("twitch", self.twitch.enabled, &["twitch.tv"], &[]),
            ("bilibili", self.bilibili.enabled, &["bilibili.com"], &[]),
            ("instagram", self.instagram.enabled, &["instagram.com"], &[]),
            ("reddit", self.reddit.enabled, &["reddit.com", "redd.it"], &[]),
            ("telegram", self.telegram.enabled, &["t.me"], &[]),
            ("tiktok", self.tiktok.enabled, &["tiktok.com", "vm.tiktok.com"], &[]),
            ("twitter", self.twitter.enabled, &["twitter.com", "x.com"], &[]),
            ("vimeo", self.vimeo.enabled, &["vimeo.com"], &[]),
            ("vkmusic", self.vkmusic.enabled, &["vk.com"], &["vksearch:"]),
            ("yandexmusic", self.yandexmusic.enabled, &["music.yandex.ru"], &[]),
        ];

        for &(name, enabled, domains, prefixes) in aux {
            if enabled {
                manager.register_source_manager(Arc::new(mirror::PlatformSourceManager::new(
                    name,
                    domains,
                    prefixes,
                    Arc::clone(&mirrors),
                )));
            }
        }

        // Generic HTTP and local fallback sources last.
        if self.http {
            manager.register_source_manager(Arc::new(http::HttpAudioSourceManager::new()));
        }
        if self.local {
            manager.register_source_manager(Arc::new(local::LocalAudioSourceManager::new()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Seek, SeekFrom};
    use std::time::Duration;

    use player::source::AudioSourceManager;
    use player::LoadResult;

    use super::*;
    use crate::bandcamp::BandcampAudioSourceManager;
    use crate::cache::LoadCache;
    use crate::config::{FloweryConfig, YouTubeConfig};
    use crate::flowery::FloweryAudioSourceManager;
    use crate::local::LocalAudioSourceManager;
    use crate::youtube::YouTubeAudioSourceManager;

    #[test]
    fn default_sources_config_has_http_and_jiosaavn() {
        let cfg = SourcesConfig::default();
        assert!(cfg.http);
        assert!(!cfg.local);
        assert!(cfg.jiosaavn.enabled);
        let names = cfg.source_names();
        assert_eq!(names, vec!["jiosaavn".to_string(), "http".to_string()]);
    }

    #[test]
    fn platform_sources_appear_before_http_and_local() {
        let mut cfg = SourcesConfig::default();
        cfg.youtube.enabled = true;
        cfg.soundcloud.enabled = true;
        cfg.local = true;
        let names = cfg.source_names();
        let yt_pos = names.iter().position(|n| n == "youtube").unwrap();
        let sc_pos = names.iter().position(|n| n == "soundcloud").unwrap();
        let http_pos = names.iter().position(|n| n == "http").unwrap();
        let local_pos = names.iter().position(|n| n == "local").unwrap();
        assert!(yt_pos < http_pos);
        assert!(sc_pos < http_pos);
        assert!(http_pos < local_pos);
    }

    #[test]
    fn load_cache_hits_and_expires() {
        let cache = LoadCache::new(Duration::from_millis(50), 4);
        cache.insert("missing".to_string(), &LoadResult::NoMatches);
        assert!(matches!(cache.get("missing"), Some(LoadResult::NoMatches)));

        std::thread::sleep(Duration::from_millis(65));
        assert!(cache.get("missing").is_none());
    }

    #[test]
    fn flowery_tts_url_respects_query_and_enforce_config() {
        let mut cfg = FloweryConfig::default();
        cfg.enabled = true;
        cfg.voice = "Salli".to_string();
        let mgr = FloweryAudioSourceManager::new(cfg.clone());
        let (text, url) = mgr.build_tts_url("ftts://Hello%20World?voice=Brian&speed=1.5").unwrap();
        assert_eq!(text, "Hello World");
        assert!(url.contains("voice=Brian"));
        assert!(url.contains("speed=1.5"));

        cfg.enforce_config = true;
        let mgr_enforced = FloweryAudioSourceManager::new(cfg);
        let (_, url2) = mgr_enforced.build_tts_url("ftts://Hello?voice=Brian").unwrap();
        assert!(url2.contains("voice=Salli"));
    }

    #[test]
    fn bandcamp_tralbum_html_extraction() {
        let html = r#"<div data-tralbum="{&quot;artist&quot;:&quot;TestArtist&quot;,&quot;trackinfo&quot;:[{&quot;title&quot;:&quot;Song&quot;}]}"></div>"#;
        let val = BandcampAudioSourceManager::parse_tralbum_from_html(html).unwrap();
        assert_eq!(val["artist"], "TestArtist");
        assert_eq!(val["trackinfo"][0]["title"], "Song");
    }

    #[tokio::test]
    async fn local_source_loads_and_seeks_temp_file() {
        let tmp = std::env::temp_dir().join("cratelink_sources_local_test.bin");
        std::fs::write(&tmp, b"0123456789abcdef").unwrap();

        let mgr = LocalAudioSourceManager::new();
        let res = mgr.load_item(tmp.to_str().unwrap()).await;
        let LoadResult::Track(track) = res else {
            panic!("expected Track");
        };
        assert_eq!(track.source_name(), "local");
        let mut stream = track.open_stream().unwrap();
        assert!(stream.source.is_seekable());
        assert_eq!(stream.source.byte_len(), Some(16));
        stream.source.seek(SeekFrom::Start(10)).unwrap();
        let mut buf = [0u8; 6];
        let n = stream.source.read(&mut buf).unwrap();
        assert_eq!(n, 6);
        assert_eq!(&buf, b"abcdef");

        let _ = std::fs::remove_file(&tmp);
    }

    #[tokio::test]
    async fn youtube_rejects_disabled_search() {
        let mut cfg = YouTubeConfig::default();
        cfg.enabled = true;
        cfg.allow_search = false;
        let mgr = YouTubeAudioSourceManager::new(cfg);
        assert!(matches!(mgr.load_item("ytsearch:rust").await, LoadResult::NoMatches));
    }
}
