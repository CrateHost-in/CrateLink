//! Serde-compatible filter configuration matching Lavalink v4's `Filters` wire payload.

use serde::{Deserialize, Serialize};

/// Complete filter chain configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterConfig {
    /// Filter volume multiplier (`0.0..=5.0`, default `1.0`).
    pub volume: Option<f32>,
    /// 15-band equalizer.
    pub equalizer: Option<Vec<Band>>,
    /// Vocal-removal karaoke filter.
    pub karaoke: Option<KaraokeConfig>,
    /// Speed, pitch, and rate adjustment.
    pub timescale: Option<TimescaleConfig>,
    /// Amplitude modulation.
    pub tremolo: Option<TremoloConfig>,
    /// Pitch modulation.
    pub vibrato: Option<VibratoConfig>,
    /// Trig waveshaper distortion.
    pub distortion: Option<DistortionConfig>,
    /// 8D auto-panning rotation.
    pub rotation: Option<RotationConfig>,
    /// Stereo channel mix matrix.
    pub channel_mix: Option<ChannelMixConfig>,
    /// One-pole low-pass filter.
    pub low_pass: Option<LowPassConfig>,
    /// Optional plugin filters (e.g. LavaDSPX `high-pass`, `low-pass`, `normalization`, `echo`).
    pub plugin_filters: Option<PluginFilters>,
}

/// Supported LavaDSPX plugin filters.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginFilters {
    #[serde(rename = "high-pass")]
    pub high_pass: Option<HighPassConfig>,
    #[serde(rename = "low-pass")]
    pub low_pass: Option<PluginLowPassConfig>,
    pub normalization: Option<NormalizationConfig>,
    pub echo: Option<EchoConfig>,
}

/// LavaDSPX high-pass filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HighPassConfig {
    pub cutoff_frequency: u32,
    pub boost_factor: f32,
}

impl Default for HighPassConfig {
    fn default() -> Self {
        Self {
            cutoff_frequency: 0,
            boost_factor: 1.0,
        }
    }
}

/// LavaDSPX low-pass filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PluginLowPassConfig {
    pub cutoff_frequency: u32,
    pub boost_factor: f32,
}

impl Default for PluginLowPassConfig {
    fn default() -> Self {
        Self {
            cutoff_frequency: 0,
            boost_factor: 1.0,
        }
    }
}

/// LavaDSPX normalization filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NormalizationConfig {
    pub max_amplitude: f32,
    pub adaptive: bool,
}

impl Default for NormalizationConfig {
    fn default() -> Self {
        Self {
            max_amplitude: 0.75,
            adaptive: true,
        }
    }
}

/// LavaDSPX echo filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EchoConfig {
    pub echo_length: f32,
    pub decay: f32,
}

impl Default for EchoConfig {
    fn default() -> Self {
        Self {
            echo_length: 0.5,
            decay: 0.5,
        }
    }
}

/// Single equalizer band (`0..=14`, gain `-0.25..=1.0`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Band {
    pub band: u32,
    pub gain: f32,
}

impl Default for Band {
    fn default() -> Self {
        Self { band: 0, gain: 0.0 }
    }
}

/// Karaoke filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KaraokeConfig {
    pub level: f32,
    pub mono_level: f32,
    pub filter_band: f32,
    pub filter_width: f32,
}

impl Default for KaraokeConfig {
    fn default() -> Self {
        Self {
            level: 1.0,
            mono_level: 1.0,
            filter_band: 220.0,
            filter_width: 100.0,
        }
    }
}

/// Timescale filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct TimescaleConfig {
    pub speed: f64,
    pub pitch: f64,
    pub rate: f64,
}

impl Default for TimescaleConfig {
    fn default() -> Self {
        Self {
            speed: 1.0,
            pitch: 1.0,
            rate: 1.0,
        }
    }
}

/// Tremolo filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct TremoloConfig {
    pub frequency: f32,
    pub depth: f32,
}

impl Default for TremoloConfig {
    fn default() -> Self {
        Self {
            frequency: 2.0,
            depth: 0.5,
        }
    }
}

/// Vibrato filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct VibratoConfig {
    pub frequency: f32,
    pub depth: f32,
}

impl Default for VibratoConfig {
    fn default() -> Self {
        Self {
            frequency: 2.0,
            depth: 0.5,
        }
    }
}

/// Rotation (8D audio) filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RotationConfig {
    pub rotation_hz: f64,
}

impl Default for RotationConfig {
    fn default() -> Self {
        Self { rotation_hz: 0.0 }
    }
}

/// Trig waveshaper distortion filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DistortionConfig {
    pub sin_offset: f32,
    pub sin_scale: f32,
    pub cos_offset: f32,
    pub cos_scale: f32,
    pub tan_offset: f32,
    pub tan_scale: f32,
    pub offset: f32,
    pub scale: f32,
}

impl Default for DistortionConfig {
    fn default() -> Self {
        Self {
            sin_offset: 0.0,
            sin_scale: 1.0,
            cos_offset: 0.0,
            cos_scale: 1.0,
            tan_offset: 0.0,
            tan_scale: 1.0,
            offset: 0.0,
            scale: 1.0,
        }
    }
}

/// Stereo channel mix matrix configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelMixConfig {
    pub left_to_left: f32,
    pub left_to_right: f32,
    pub right_to_left: f32,
    pub right_to_right: f32,
}

impl Default for ChannelMixConfig {
    fn default() -> Self {
        Self {
            left_to_left: 1.0,
            left_to_right: 0.0,
            right_to_left: 0.0,
            right_to_right: 1.0,
        }
    }
}

/// One-pole low-pass filter configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct LowPassConfig {
    pub smoothing: f32,
}

impl Default for LowPassConfig {
    fn default() -> Self {
        Self { smoothing: 20.0 }
    }
}
