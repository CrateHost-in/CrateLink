//! Real-time DSP filter chain operating on 48 kHz interleaved stereo `f32` frames.

use std::f32::consts::TAU;

use config::{
    ChannelMixConfig, DistortionConfig, FilterConfig, KaraokeConfig, LowPassConfig,
    RotationConfig, TremoloConfig, VibratoConfig,
};

pub mod config;

const SAMPLE_RATE: f32 = 48_000.0;
const EQ_FREQS: [f32; 15] = [
    25.0, 40.0, 63.0, 100.0, 160.0, 250.0, 400.0, 630.0, 1000.0, 1600.0, 2500.0, 4000.0, 6300.0,
    10_000.0, 16_000.0,
];
const VIBRATO_BUF_LEN: usize = 2048;

#[derive(Clone, Copy, Default)]
struct BiquadState {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1_l: f32,
    x2_l: f32,
    y1_l: f32,
    y2_l: f32,
    x1_r: f32,
    x2_r: f32,
    y1_r: f32,
    y2_r: f32,
}

impl BiquadState {
    fn peaking(freq: f32, q: f32, db_gain: f32) -> Self {
        let a = 10.0_f32.powf(db_gain / 40.0);
        let w0 = TAU * freq / SAMPLE_RATE;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
            ..Default::default()
        }
    }

    #[inline]
    fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let out_l = self.b0 * l + self.b1 * self.x1_l + self.b2 * self.x2_l
            - self.a1 * self.y1_l
            - self.a2 * self.y2_l;
        self.x2_l = self.x1_l;
        self.x1_l = l;
        self.y2_l = self.y1_l;
        self.y1_l = out_l;

        let out_r = self.b0 * r + self.b1 * self.x1_r + self.b2 * self.x2_r
            - self.a1 * self.y1_r
            - self.a2 * self.y2_r;
        self.x2_r = self.x1_r;
        self.x1_r = r;
        self.y2_r = self.y1_r;
        self.y1_r = out_r;

        (out_l, out_r)
    }
}

/// Stateful DSP filter chain with identity-filter fast-path bypass.
pub struct FilterChain {
    cfg: FilterConfig,
    identity: bool,
    eq_bands: Vec<BiquadState>,
    tremolo_phase: f32,
    rotation_phase: f32,
    vibrato_phase: f32,
    vibrato_buf_l: Vec<f32>,
    vibrato_buf_r: Vec<f32>,
    vibrato_write: usize,
    low_pass_l: f32,
    low_pass_r: f32,
    karaoke_lp_l: f32,
    karaoke_lp_r: f32,
}

impl Default for FilterChain {
    fn default() -> Self {
        Self::new()
    }
}

impl FilterChain {
    /// Create a new identity [`FilterChain`].
    pub fn new() -> Self {
        Self {
            cfg: FilterConfig::default(),
            identity: true,
            eq_bands: Vec::new(),
            tremolo_phase: 0.0,
            rotation_phase: 0.0,
            vibrato_phase: 0.0,
            vibrato_buf_l: vec![0.0; VIBRATO_BUF_LEN],
            vibrato_buf_r: vec![0.0; VIBRATO_BUF_LEN],
            vibrato_write: 0,
            low_pass_l: 0.0,
            low_pass_r: 0.0,
            karaoke_lp_l: 0.0,
            karaoke_lp_r: 0.0,
        }
    }

    /// Update the active [`FilterConfig`], recomputing EQ biquads and the identity bypass flag.
    pub fn set_config(&mut self, cfg: FilterConfig) {
        self.eq_bands.clear();
        if let Some(ref bands) = cfg.equalizer {
            for b in bands {
                if (b.band as usize) < EQ_FREQS.len() && b.gain.abs() > 1e-4 {
                    // Lavalink gain -0.25..=1.0 maps approximately to -6dB..=+24dB.
                    let db = b.gain.clamp(-0.25, 1.0) * 24.0;
                    self.eq_bands
                        .push(BiquadState::peaking(EQ_FREQS[b.band as usize], 1.4, db));
                }
            }
        }

        let has_volume = cfg.volume.is_some_and(|v| (v - 1.0).abs() > 1e-4);
        let has_eq = !self.eq_bands.is_empty();
        let has_karaoke = cfg.karaoke.is_some();
        let has_tremolo = cfg.tremolo.is_some_and(|t| t.depth > 1e-4);
        let has_vibrato = cfg.vibrato.is_some_and(|v| v.depth > 1e-4);
        let has_distortion = cfg.distortion.is_some();
        let has_rotation = cfg.rotation.is_some_and(|r| r.rotation_hz.abs() > 1e-6);
        let has_channel_mix = cfg.channel_mix.is_some_and(|m| {
            (m.left_to_left - 1.0).abs() > 1e-4
                || m.left_to_right.abs() > 1e-4
                || m.right_to_left.abs() > 1e-4
                || (m.right_to_right - 1.0).abs() > 1e-4
        });
        let has_low_pass = cfg.low_pass.is_some_and(|lp| lp.smoothing > 1.0);

        self.identity = !(has_volume
            || has_eq
            || has_karaoke
            || has_tremolo
            || has_vibrato
            || has_distortion
            || has_rotation
            || has_channel_mix
            || has_low_pass);
        self.cfg = cfg;
    }

    /// Returns `true` when no DSP filter is active (fast-path bypass).
    #[inline]
    pub fn is_identity(&self) -> bool {
        self.identity
    }

    /// Current timescale speed factor (for resampling/time-stretch).
    #[inline]
    pub fn timescale_speed(&self) -> f64 {
        self.cfg
            .timescale
            .map(|t| (t.speed * t.rate).clamp(0.1, 4.0))
            .unwrap_or(1.0)
    }

    /// Process interleaved stereo `f32` samples in-place with zero allocations.
    pub fn process_interleaved(&mut self, samples: &mut [f32]) {
        if self.identity {
            return;
        }

        let vol = self.cfg.volume.unwrap_or(1.0).clamp(0.0, 5.0);
        let karaoke = self.cfg.karaoke;
        let tremolo = self.cfg.tremolo;
        let vibrato = self.cfg.vibrato;
        let distortion = self.cfg.distortion;
        let rotation = self.cfg.rotation;
        let channel_mix = self.cfg.channel_mix;
        let low_pass = self.cfg.low_pass;

        for frame in samples.chunks_exact_mut(2) {
            let mut l = frame[0] * vol;
            let mut r = frame[1] * vol;

            for bq in &mut self.eq_bands {
                (l, r) = bq.process(l, r);
            }

            if let Some(k) = karaoke {
                (l, r) = self.apply_karaoke(l, r, k);
            }

            if let Some(d) = distortion {
                (l, r) = apply_distortion(l, r, d);
            }

            if let Some(t) = tremolo {
                let gain = self.next_tremolo_gain(t);
                l *= gain;
                r *= gain;
            }

            if let Some(v) = vibrato {
                (l, r) = self.apply_vibrato(l, r, v);
            }

            if let Some(rot) = rotation {
                (l, r) = self.apply_rotation(l, r, rot);
            }

            if let Some(mix) = channel_mix {
                (l, r) = apply_channel_mix(l, r, mix);
            }

            if let Some(lp) = low_pass {
                (l, r) = self.apply_low_pass(l, r, lp);
            }

            frame[0] = l.clamp(-1.0, 1.0);
            frame[1] = r.clamp(-1.0, 1.0);
        }
    }

    #[inline]
    fn apply_karaoke(&mut self, l: f32, r: f32, k: KaraokeConfig) -> (f32, f32) {
        let diff = (l - r) * k.level;
        let mono = 0.5 * (l + r);
        let alpha = (TAU * k.filter_band.clamp(20.0, 20_000.0) / SAMPLE_RATE).clamp(0.001, 0.99);
        self.karaoke_lp_l += alpha * (mono - self.karaoke_lp_l);
        self.karaoke_lp_r += alpha * (mono - self.karaoke_lp_r);
        let bass = self.karaoke_lp_l * k.mono_level;
        (diff + bass, -diff + bass)
    }

    #[inline]
    fn next_tremolo_gain(&mut self, t: TremoloConfig) -> f32 {
        let depth = t.depth.clamp(0.0, 1.0);
        let mod_val = 0.5 * (1.0 + self.tremolo_phase.sin());
        self.tremolo_phase = (self.tremolo_phase + TAU * t.frequency.max(0.0) / SAMPLE_RATE) % TAU;
        1.0 - depth * mod_val
    }

    #[inline]
    fn apply_vibrato(&mut self, l: f32, r: f32, v: VibratoConfig) -> (f32, f32) {
        self.vibrato_buf_l[self.vibrato_write] = l;
        self.vibrato_buf_r[self.vibrato_write] = r;

        let max_delay = 14.0 * v.depth.clamp(0.0, 1.0) * (SAMPLE_RATE / 1000.0);
        let delay = 1.0 + max_delay * 0.5 * (1.0 + self.vibrato_phase.sin());
        self.vibrato_phase = (self.vibrato_phase + TAU * v.frequency.max(0.0) / SAMPLE_RATE) % TAU;

        let read_pos = (self.vibrato_write as f32 + VIBRATO_BUF_LEN as f32 - delay)
            % (VIBRATO_BUF_LEN as f32);
        let idx0 = read_pos as usize % VIBRATO_BUF_LEN;
        let idx1 = (idx0 + 1) % VIBRATO_BUF_LEN;
        let frac = read_pos - read_pos.floor();

        let out_l = self.vibrato_buf_l[idx0] * (1.0 - frac) + self.vibrato_buf_l[idx1] * frac;
        let out_r = self.vibrato_buf_r[idx0] * (1.0 - frac) + self.vibrato_buf_r[idx1] * frac;
        self.vibrato_write = (self.vibrato_write + 1) % VIBRATO_BUF_LEN;
        (out_l, out_r)
    }

    #[inline]
    fn apply_rotation(&mut self, l: f32, r: f32, rot: RotationConfig) -> (f32, f32) {
        let pan = 0.5 * (1.0 + self.rotation_phase.sin());
        self.rotation_phase =
            (self.rotation_phase + TAU * rot.rotation_hz as f32 / SAMPLE_RATE) % TAU;
        (l * (1.0 - pan * 0.5), r * (0.5 + pan * 0.5))
    }

    #[inline]
    fn apply_low_pass(&mut self, l: f32, r: f32, lp: LowPassConfig) -> (f32, f32) {
        let s = lp.smoothing.max(1.0);
        self.low_pass_l += (l - self.low_pass_l) / s;
        self.low_pass_r += (r - self.low_pass_r) / s;
        (self.low_pass_l, self.low_pass_r)
    }
}

#[inline]
fn apply_distortion(l: f32, r: f32, d: DistortionConfig) -> (f32, f32) {
    let shape = |x: f32| {
        let v = (x * d.sin_scale + d.sin_offset).sin()
            * (x * d.cos_scale + d.cos_offset).cos()
            + (x * d.tan_scale + d.tan_offset).tan().clamp(-4.0, 4.0);
        v * d.scale + d.offset
    };
    (shape(l), shape(r))
}

#[inline]
fn apply_channel_mix(l: f32, r: f32, m: ChannelMixConfig) -> (f32, f32) {
    (
        l * m.left_to_left + r * m.right_to_left,
        l * m.left_to_right + r * m.right_to_right,
    )
}
