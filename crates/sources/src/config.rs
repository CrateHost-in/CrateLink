//! Source configuration parsed from `[sources]` in `config.toml`.

use std::collections::HashMap;

use serde::Deserialize;

/// Optional per-source proxy override (`[sources.<name>.proxy]`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SourceProxyConfig {
    pub url: String,
    pub username: String,
    pub password: String,
}

impl SourceProxyConfig {
    pub fn is_configured(&self) -> bool {
        !self.url.trim().is_empty()
    }
}

/// `[sources]` configuration block.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SourcesConfig {
    pub http: bool,
    pub local: bool,
    pub jiosaavn: JioSaavnConfig,
    pub gaana: GaanaConfig,
    pub deezer: DeezerConfig,
    pub pandora: PandoraConfig,
    pub spotify: SpotifyConfig,
    pub applemusic: AppleMusicConfig,
    pub amazonmusic: AmazonMusicConfig,
    pub audiomack: AudiomackConfig,
    pub bandcamp: BandcampConfig,
    pub instagram: SimpleSourceConfig,
    pub audius: AudiusConfig,
    pub bilibili: SimpleSourceConfig,
    pub reddit: SimpleSourceConfig,
    pub telegram: SimpleSourceConfig,
    pub tiktok: ProxiedSimpleSourceConfig,
    pub twitter: SimpleSourceConfig,
    pub vimeo: SimpleSourceConfig,
    pub vkmusic: VkMusicConfig,
    pub yandexmusic: YandexMusicConfig,
    pub tidal: TidalConfig,
    pub qobuz: QobuzConfig,
    pub soundcloud: SoundCloudConfig,
    pub mixcloud: MixcloudConfig,
    pub twitch: SimpleSourceConfig,
    pub flowery: FloweryConfig,
    pub youtube: YouTubeConfig,
    pub keys_api: KeysApiConfig,
    pub mirror: MirrorConfig,
}

impl Default for SourcesConfig {
    fn default() -> Self {
        Self {
            http: true,
            local: false,
            jiosaavn: JioSaavnConfig::default(),
            gaana: GaanaConfig::default(),
            deezer: DeezerConfig::default(),
            pandora: PandoraConfig::default(),
            spotify: SpotifyConfig::default(),
            applemusic: AppleMusicConfig::default(),
            amazonmusic: AmazonMusicConfig::default(),
            audiomack: AudiomackConfig::default(),
            bandcamp: BandcampConfig::default(),
            instagram: SimpleSourceConfig::default(),
            audius: AudiusConfig::default(),
            bilibili: SimpleSourceConfig::default(),
            reddit: SimpleSourceConfig::default(),
            telegram: SimpleSourceConfig::default(),
            tiktok: ProxiedSimpleSourceConfig::default(),
            twitter: SimpleSourceConfig::default(),
            vimeo: SimpleSourceConfig::default(),
            vkmusic: VkMusicConfig::default(),
            yandexmusic: YandexMusicConfig::default(),
            tidal: TidalConfig::default(),
            qobuz: QobuzConfig::default(),
            soundcloud: SoundCloudConfig::default(),
            mixcloud: MixcloudConfig::default(),
            twitch: SimpleSourceConfig::default(),
            flowery: FloweryConfig::default(),
            youtube: YouTubeConfig::default(),
            keys_api: KeysApiConfig::default(),
            mirror: MirrorConfig::default(),
        }
    }
}

impl SourcesConfig {
    /// Names of all enabled source managers in registration order.
    pub fn source_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        if self.youtube.enabled {
            names.push("youtube".to_string());
        }
        if self.soundcloud.enabled {
            names.push("soundcloud".to_string());
        }
        if self.bandcamp.enabled {
            names.push("bandcamp".to_string());
        }
        if self.jiosaavn.enabled {
            names.push("jiosaavn".to_string());
        }
        if self.gaana.enabled {
            names.push("gaana".to_string());
        }
        if self.deezer.enabled {
            names.push("deezer".to_string());
        }
        if self.spotify.enabled {
            names.push("spotify".to_string());
        }
        if self.applemusic.enabled {
            names.push("applemusic".to_string());
        }
        if self.amazonmusic.enabled {
            names.push("amazonmusic".to_string());
        }
        if self.tidal.enabled {
            names.push("tidal".to_string());
        }
        if self.qobuz.enabled && !self.qobuz.user_token.trim().is_empty() {
            names.push("qobuz".to_string());
        }
        if self.pandora.enabled {
            names.push("pandora".to_string());
        }
        if self.audiomack.enabled {
            names.push("audiomack".to_string());
        }
        if self.audius.enabled {
            names.push("audius".to_string());
        }
        if self.mixcloud.enabled {
            names.push("mixcloud".to_string());
        }
        if self.twitch.enabled {
            names.push("twitch".to_string());
        }
        if self.bilibili.enabled {
            names.push("bilibili".to_string());
        }
        if self.instagram.enabled {
            names.push("instagram".to_string());
        }
        if self.reddit.enabled {
            names.push("reddit".to_string());
        }
        if self.telegram.enabled {
            names.push("telegram".to_string());
        }
        if self.tiktok.enabled {
            names.push("tiktok".to_string());
        }
        if self.twitter.enabled {
            names.push("twitter".to_string());
        }
        if self.vimeo.enabled {
            names.push("vimeo".to_string());
        }
        if self.vkmusic.enabled {
            names.push("vkmusic".to_string());
        }
        if self.yandexmusic.enabled {
            names.push("yandexmusic".to_string());
        }
        if self.flowery.enabled {
            names.push("flowery".to_string());
        }
        if self.http {
            names.push("http".to_string());
        }
        if self.local {
            names.push("local".to_string());
        }
        names
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SimpleSourceConfig {
    pub enabled: bool,
    pub proxy: Option<SourceProxyConfig>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProxiedSimpleSourceConfig {
    pub enabled: bool,
    pub proxy: Option<SourceProxyConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JioSaavnDecryptionConfig {
    pub secret_key: String,
    pub algorithm: String,
    pub transformation: String,
}

impl Default for JioSaavnDecryptionConfig {
    fn default() -> Self {
        Self {
            secret_key: "38346591".to_string(),
            algorithm: "DES".to_string(),
            transformation: "DES/ECB/PKCS5Padding".to_string(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JioSaavnConfig {
    pub enabled: bool,
    pub search_limit: usize,
    pub recommendations_limit: usize,
    pub playlist_load_limit: usize,
    pub album_load_limit: usize,
    pub artist_load_limit: usize,
    pub api_url: Option<String>,
    pub proxy: Option<SourceProxyConfig>,
    pub decryption: JioSaavnDecryptionConfig,
}

impl Default for JioSaavnConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            search_limit: 10,
            recommendations_limit: 10,
            playlist_load_limit: 50,
            album_load_limit: 50,
            artist_load_limit: 20,
            api_url: None,
            proxy: None,
            decryption: JioSaavnDecryptionConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GaanaConfig {
    pub enabled: bool,
    pub stream_quality: String,
    pub search_limit: usize,
    pub playlist_load_limit: usize,
    pub album_load_limit: usize,
    pub artist_load_limit: usize,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for GaanaConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            stream_quality: "high".to_string(),
            search_limit: 10,
            playlist_load_limit: 50,
            album_load_limit: 50,
            artist_load_limit: 20,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeezerConfig {
    pub enabled: bool,
    pub master_decryption_key: String,
    pub formats: Vec<String>,
    pub arls: Vec<String>,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for DeezerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            master_decryption_key: String::new(),
            formats: vec!["MP3_128".to_string(), "MP3_64".to_string()],
            arls: Vec::new(),
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PandoraConfig {
    pub enabled: bool,
    pub search_limit: usize,
    pub csrf_token: Option<String>,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for PandoraConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            search_limit: 10,
            csrf_token: None,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SpotifyConfig {
    pub enabled: bool,
    pub sp_dc: Option<String>,
    pub playlist_load_limit: usize,
    pub album_load_limit: usize,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for SpotifyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            sp_dc: None,
            playlist_load_limit: 6,
            album_load_limit: 6,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppleMusicConfig {
    pub enabled: bool,
    pub media_api_token: Option<String>,
    pub country_code: String,
    pub playlist_load_limit: usize,
    pub album_load_limit: usize,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for AppleMusicConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            media_api_token: None,
            country_code: "US".to_string(),
            playlist_load_limit: 6,
            album_load_limit: 6,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AmazonMusicConfig {
    pub enabled: bool,
    pub proxy: Option<SourceProxyConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudiomackConfig {
    pub enabled: bool,
    pub search_limit: usize,
    pub artist_limit: usize,
    pub consumer_key: String,
    pub consumer_secret: String,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for AudiomackConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            search_limit: 20,
            artist_limit: 100,
            consumer_key: "audiomack-web".to_string(),
            consumer_secret: "bd8a07e9f23fbe9d808646b730f89b8e".to_string(),
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BandcampConfig {
    pub enabled: bool,
    pub search_limit: usize,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for BandcampConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            search_limit: 10,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudiusConfig {
    pub enabled: bool,
    pub allow_search: bool,
    pub app_name: String,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for AudiusConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_search: true,
            app_name: "cratelink".to_string(),
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VkMusicConfig {
    pub enabled: bool,
    pub allow_search: bool,
    pub access_token: Option<String>,
    pub proxy: Option<SourceProxyConfig>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct YandexMusicConfig {
    pub enabled: bool,
    pub token: Option<String>,
    pub proxy: Option<SourceProxyConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TidalConfig {
    pub enabled: bool,
    pub country_code: String,
    pub playlist_load_limit: usize,
    pub album_load_limit: usize,
    pub artist_load_limit: usize,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for TidalConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            country_code: "US".to_string(),
            playlist_load_limit: 50,
            album_load_limit: 50,
            artist_load_limit: 20,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QobuzConfig {
    pub enabled: bool,
    pub user_token: String,
    pub app_id: String,
    pub app_secret: String,
    pub search_limit: usize,
    pub album_load_limit: usize,
    pub playlist_load_limit: usize,
    pub artist_load_limit: usize,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for QobuzConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            user_token: String::new(),
            app_id: String::new(),
            app_secret: String::new(),
            search_limit: 15,
            album_load_limit: 500,
            playlist_load_limit: 1000,
            artist_load_limit: 10,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SoundCloudConfig {
    pub enabled: bool,
    pub allow_search: bool,
    pub client_id: Option<String>,
    pub filter_out_preview_tracks: bool,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for SoundCloudConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_search: true,
            client_id: None,
            filter_out_preview_tracks: false,
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MixcloudConfig {
    pub enabled: bool,
    pub search_limit: usize,
}

impl Default for MixcloudConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            search_limit: 10,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FloweryConfig {
    pub enabled: bool,
    pub voice: String,
    pub translate: bool,
    pub silence: u64,
    pub speed: f64,
    pub audio_format: String,
    pub enforce_config: bool,
}

impl Default for FloweryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            voice: "Salli".to_string(),
            translate: false,
            silence: 0,
            speed: 1.0,
            audio_format: "mp3".to_string(),
            enforce_config: false,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct YouTubeOAuthConfig {
    pub enabled: bool,
    pub refresh_tokens: Vec<String>,
    pub vr_refresh_tokens: Vec<String>,
    pub vr_enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct YouTubeRemoteCipherConfig {
    pub enabled: bool,
    pub url: String,
    pub password: Option<String>,
    pub user_agent: Option<String>,
}

impl Default for YouTubeRemoteCipherConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: String::new(),
            password: None,
            user_agent: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct YouTubeConfig {
    pub enabled: bool,
    pub allow_search: bool,
    pub allow_direct_video_ids: bool,
    pub allow_direct_playlist_ids: bool,
    pub playlist_page_count: usize,
    pub sabr: bool,
    pub search_clients: Vec<String>,
    pub video_clients: Vec<String>,
    pub playlist_clients: Vec<String>,
    pub playback_clients: Vec<String>,
    pub oauth: YouTubeOAuthConfig,
    pub remote_cipher: YouTubeRemoteCipherConfig,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for YouTubeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_search: true,
            allow_direct_video_ids: true,
            allow_direct_playlist_ids: true,
            playlist_page_count: 6,
            sabr: true,
            search_clients: vec![
                "MUSIC".to_string(),
                "ANDROID_VR".to_string(),
                "WEB".to_string(),
                "WEB_SAFARI".to_string(),
            ],
            video_clients: vec![
                "ANDROID_VR".to_string(),
                "WEB".to_string(),
                "WEB_SAFARI".to_string(),
                "WEB_EMBEDDED".to_string(),
            ],
            playlist_clients: vec![
                "ANDROID_VR".to_string(),
                "WEB".to_string(),
                "WEB_SAFARI".to_string(),
            ],
            playback_clients: vec![
                "ANDROID_VR".to_string(),
                "VISIONOS".to_string(),
                "WEB".to_string(),
                "WEB_SAFARI".to_string(),
                "WEB_EMBEDDED".to_string(),
            ],
            oauth: YouTubeOAuthConfig::default(),
            remote_cipher: YouTubeRemoteCipherConfig::default(),
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KeysApiConfig {
    pub enabled: bool,
    pub url: String,
    pub token: String,
    pub timeout_seconds: u64,
    pub expiry_skew_seconds: u64,
    pub rotation_threshold: u64,
    pub providers: HashMap<String, String>,
    pub proxy: Option<SourceProxyConfig>,
}

impl Default for KeysApiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: String::new(),
            token: String::new(),
            timeout_seconds: 10,
            expiry_skew_seconds: 60,
            rotation_threshold: 1,
            providers: HashMap::new(),
            proxy: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MirrorConfig {
    pub providers: Vec<String>,
}

impl Default for MirrorConfig {
    fn default() -> Self {
        Self {
            providers: vec!["jssearch:%QUERY%".to_string()],
        }
    }
}
