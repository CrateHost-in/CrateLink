//! Engine-wide audio, crossfade, and tape configuration types.

/// Resampling quality for converting source sample rates to 48 kHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResamplingQuality {
    /// Highest quality windowed sinc / cubic interpolation.
    High,
    /// Balanced cubic interpolation.
    Medium,
    /// Linear interpolation, the default.
    #[default]
    Low,
}

/// Global audio configuration applied to [`AudioPlayerManager`](crate::AudioPlayerManager).
#[derive(Debug, Clone)]
pub struct AudioConfiguration {
    /// Resampling quality for non-48kHz audio.
    pub resampling_quality: ResamplingQuality,
    /// Milliseconds without a decoded frame before emitting `TrackStuck`.
    pub track_stuck_threshold_ms: u64,
    /// Opus encoder complexity (`0..=10`).
    pub opus_encoding_quality: u8,
    /// Opus target bitrate in bits per second (`6_000..=510_000`).
    pub opus_bitrate: i32,
}

impl Default for AudioConfiguration {
    fn default() -> Self {
        Self {
            resampling_quality: ResamplingQuality::Low,
            track_stuck_threshold_ms: 10_000,
            opus_encoding_quality: 10,
            opus_bitrate: 96_000,
        }
    }
}

impl AudioConfiguration {
    /// Set Opus encoder complexity, clamped to `0..=10`.
    pub fn set_opus_encoding_quality(&mut self, quality: u8) {
        self.opus_encoding_quality = quality.min(10);
    }

    /// Set Opus target bitrate in bps, clamped to `6_000..=510_000`.
    pub fn set_opus_bitrate(&mut self, bitrate: i32) {
        self.opus_bitrate = bitrate.clamp(6_000, 510_000);
    }
}

/// Easing curve for crossfade volume transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CrossfadeCurve {
    /// Linear ramp `x`.
    Linear,
    /// Exponential ramp `x^2`.
    Exponential,
    /// Logarithmic ramp `sqrt(x)`.
    Logarithmic,
    /// Raised-cosine S-curve `0.5 * (1 - cos(pi * x))`.
    #[default]
    SCurve,
    /// Constant-power sinusoidal pair `sin(pi * x / 2)` / `cos(pi * x / 2)`.
    Sinusoidal,
}

impl CrossfadeCurve {
    /// Compute `(outgoing_gain, incoming_gain)` for normalized progress `t` in `0.0..=1.0`.
    pub fn gains(self, t: f32) -> (f32, f32) {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => (1.0 - t, t),
            Self::Exponential => {
                let inc = t * t;
                let out = (1.0 - t) * (1.0 - t);
                (out, inc)
            }
            Self::Logarithmic => (1.0 - t.sqrt(), t.sqrt()),
            Self::SCurve => {
                let inc = 0.5 * (1.0 - (std::f32::consts::PI * t).cos());
                (1.0 - inc, inc)
            }
            Self::Sinusoidal => {
                let angle = std::f32::consts::FRAC_PI_2 * t;
                (angle.cos(), angle.sin())
            }
        }
    }
}

/// Per-player or node-default track transition configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrossfadeOptions {
    /// Overlap duration in milliseconds (`0` for gapless-only).
    pub duration_ms: u64,
    /// Overlap duration in milliseconds when triggered manually.
    pub manual_duration_ms: u64,
    /// Easing curve for the fade.
    pub curve: CrossfadeCurve,
    /// Whether to fall back to gapless handoff when a fade is off or inapplicable.
    pub gapless: bool,
}

impl Default for CrossfadeOptions {
    fn default() -> Self {
        Self {
            duration_ms: 0,
            manual_duration_ms: 3500,
            curve: CrossfadeCurve::SCurve,
            gapless: true,
        }
    }
}

impl CrossfadeOptions {
    /// Returns `true` when this transition is a zero-overlap gapless handoff.
    pub fn is_gapless(&self) -> bool {
        self.duration_ms == 0 && self.gapless
    }
}

/// Easing curve for the tape stop/start effect on pause/resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TapeCurve {
    /// Linear ramp.
    Linear,
    /// Exponential ramp.
    Exponential,
    /// Raised-cosine S-curve.
    #[default]
    SCurve,
    /// Quadratic ramp.
    Quad,
}

/// Tape slow-down / spin-up options for pause and resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TapeOptions {
    /// Ramp duration in milliseconds.
    pub duration_ms: u64,
    /// Easing curve.
    pub curve: TapeCurve,
}

impl Default for TapeOptions {
    fn default() -> Self {
        Self {
            duration_ms: 500,
            curve: TapeCurve::SCurve,
        }
    }
}
