//! Audio resampling, Opus encoding, and Symphonia decoding helpers.

use symphonia_core::audio::conv::FromSample;
use symphonia_core::audio::{Audio, GenericAudioBufferRef};

use crate::config::ResamplingQuality;

pub const TARGET_SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
pub const OPUS_FRAME_SAMPLES_PER_CH: usize = 960; // 20 ms @ 48 kHz
pub const OPUS_FRAME_SAMPLES_INTERLEAVED: usize = OPUS_FRAME_SAMPLES_PER_CH * CHANNELS;

/// Convert any Symphonia [`GenericAudioBufferRef`] into interleaved stereo `f32` samples in `out`,
/// returning the source sample rate. Reuses `out` without reallocating after warmup.
pub fn audio_buffer_to_interleaved_f32(buf: &GenericAudioBufferRef<'_>, out: &mut Vec<f32>) -> u32 {
    out.clear();
    let spec = buf.spec();
    let sample_rate = spec.rate();
    let ch_count = spec.channels().count();
    let frames = buf.frames();
    out.reserve(frames * CHANNELS);

    match buf {
        GenericAudioBufferRef::F32(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, |s| s),
        GenericAudioBufferRef::S16(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, f32::from_sample),
        GenericAudioBufferRef::S24(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, f32::from_sample),
        GenericAudioBufferRef::S32(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, f32::from_sample),
        GenericAudioBufferRef::U8(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, f32::from_sample),
        GenericAudioBufferRef::U16(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, f32::from_sample),
        GenericAudioBufferRef::U24(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, f32::from_sample),
        GenericAudioBufferRef::U32(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, f32::from_sample),
        GenericAudioBufferRef::F64(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, |s| s as f32),
        GenericAudioBufferRef::S8(b) => push_channels(b.plane(0), if ch_count > 1 { b.plane(1) } else { None }, out, f32::from_sample),
    }

    sample_rate
}

#[inline]
fn push_channels<T: Copy>(
    left: Option<&[T]>,
    right: Option<&[T]>,
    out: &mut Vec<f32>,
    convert: impl Fn(T) -> f32,
) {
    let Some(left) = left else {
        return;
    };
    match right {
        Some(r) => {
            for (&ls, &rs) in left.iter().zip(r.iter()) {
                out.push(convert(ls));
                out.push(convert(rs));
            }
        }
        None => {
            for &ls in left {
                let v = convert(ls);
                out.push(v);
                out.push(v);
            }
        }
    }
}

/// Resample interleaved stereo `f32` from `src_rate` (adjusted by `speed`) to 48 kHz into `out`.
/// Uses fast linear or 4-point Hermite cubic interpolation with zero extra allocations.
pub fn resample_interleaved(
    input: &[f32],
    src_rate: u32,
    speed: f64,
    quality: ResamplingQuality,
    out: &mut Vec<f32>,
) {
    out.clear();
    if input.len() < 2 || src_rate == 0 {
        return;
    }

    let effective_rate = (src_rate as f64) * speed.clamp(0.1, 4.0);
    if (effective_rate - TARGET_SAMPLE_RATE as f64).abs() < 1.0 {
        out.extend_from_slice(input);
        return;
    }

    let in_frames = input.len() / CHANNELS;
    let step = effective_rate / (TARGET_SAMPLE_RATE as f64);
    let out_frames = ((in_frames as f64) / step).round() as usize;
    out.reserve(out_frames * CHANNELS);

    let mut pos = 0.0_f64;
    for _ in 0..out_frames {
        let idx = (pos as usize).min(in_frames - 1);
        let frac = (pos - idx as f64).clamp(0.0, 1.0) as f32;

        match quality {
            ResamplingQuality::Low => {
                let idx1 = (idx + 1).min(in_frames - 1);
                let l0 = input[idx * 2];
                let r0 = input[idx * 2 + 1];
                let l1 = input[idx1 * 2];
                let r1 = input[idx1 * 2 + 1];
                out.push(l0 + (l1 - l0) * frac);
                out.push(r0 + (r1 - r0) * frac);
            }
            ResamplingQuality::Medium | ResamplingQuality::High => {
                let i_m1 = idx.saturating_sub(1);
                let i_0 = idx;
                let i_1 = (idx + 1).min(in_frames - 1);
                let i_2 = (idx + 2).min(in_frames - 1);
                out.push(hermite(
                    input[i_m1 * 2],
                    input[i_0 * 2],
                    input[i_1 * 2],
                    input[i_2 * 2],
                    frac,
                ));
                out.push(hermite(
                    input[i_m1 * 2 + 1],
                    input[i_0 * 2 + 1],
                    input[i_1 * 2 + 1],
                    input[i_2 * 2 + 1],
                    frac,
                ));
            }
        }
        pos += step;
    }
}

#[inline]
fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + c0
}
