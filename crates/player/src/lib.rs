//! CrateLink audio engine: decoding, DSP filters, resampling, Opus encoding, and track management.

pub mod config;
pub mod dsp;
pub mod error;
pub mod filter;
pub mod frame;
pub mod player;
pub mod search;
pub mod source;
pub mod tools;
pub mod track;

pub use config::{
    AudioConfiguration, CrossfadeCurve, CrossfadeOptions, ResamplingQuality, TapeCurve, TapeOptions,
};
pub use error::{FriendlyException, Result, Severity};
pub use frame::AudioFrame;
pub use player::{live_decode_threads, AudioPlayer, AudioPlayerManager};
pub use source::{AudioSourceManager, DecodedTrackInfo};
pub use track::{AudioTrack, AudioTrackInfo, AudioTrackInfoBuilder, LoadResult, TrackStream};

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::dsp::{resample_interleaved, OPUS_FRAME_SAMPLES_INTERLEAVED, OPUS_FRAME_SAMPLES_PER_CH};
    use crate::filter::config::{ChannelMixConfig, FilterConfig};
    use crate::filter::FilterChain;
    use crate::player::event::{AudioEvent, AudioEventListener};
    use crate::source::{decode_track_base64, encode_track_base64};
    use crate::track::marker::{MarkerState, TrackMarker};

    #[derive(Clone)]
    struct DummyTrack(AudioTrackInfo);

    impl AudioTrack for DummyTrack {
        fn info(&self) -> &AudioTrackInfo {
            &self.0
        }
        fn source_name(&self) -> &str {
            "youtube"
        }
        fn open_stream(&self) -> Result<TrackStream> {
            Err(FriendlyException::fault("dummy"))
        }
        fn clone_track(&self) -> Box<dyn AudioTrack> {
            Box::new(self.clone())
        }
    }

    #[test]
    fn filter_chain_identity_and_channel_mix() {
        let mut chain = FilterChain::new();
        assert!(chain.is_identity());

        let mut samples = vec![0.5, -0.5, 0.25, -0.25];
        chain.process_interleaved(&mut samples);
        assert_eq!(samples, vec![0.5, -0.5, 0.25, -0.25]);

        chain.set_config(FilterConfig {
            channel_mix: Some(ChannelMixConfig {
                left_to_left: 0.0,
                left_to_right: 1.0,
                right_to_left: 1.0,
                right_to_right: 0.0,
            }),
            ..Default::default()
        });
        assert!(!chain.is_identity());
        chain.process_interleaved(&mut samples);
        assert_eq!(samples, vec![-0.5, 0.5, -0.25, 0.25]);
    }

    #[test]
    fn resample_44100_to_48000_produces_expected_length() {
        let input = vec![0.25_f32; 441 * 2];
        let mut out = Vec::new();
        resample_interleaved(&input, 44_100, 1.0, ResamplingQuality::Low, &mut out);
        assert_eq!(out.len(), 480 * 2);

        resample_interleaved(&input, 44_100, 1.0, ResamplingQuality::High, &mut out);
        assert_eq!(out.len(), 480 * 2);
    }

    #[test]
    fn opus_encodes_20ms_stereo_frame() {
        let mut enc = opus_rs::OpusEncoder::new(48_000, 2, opus_rs::Application::Audio).unwrap();
        let mut pcm = vec![0.0_f32; OPUS_FRAME_SAMPLES_INTERLEAVED];
        for i in 0..OPUS_FRAME_SAMPLES_PER_CH {
            let s = (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / 48_000.0).sin() * 0.25;
            pcm[i * 2] = s;
            pcm[i * 2 + 1] = s;
        }
        let mut out = [0u8; 4000];
        let len = enc.encode(&pcm, OPUS_FRAME_SAMPLES_PER_CH, &mut out).unwrap();
        assert!(len > 0 && len < out.len());
    }

    #[test]
    fn track_encode_decode_roundtrip() {
        let info = AudioTrackInfo::builder("dQw4w9WgXcQ")
            .title("Never Gonna Give You Up")
            .author("Rick Astley")
            .length(212_000)
            .is_stream(false)
            .uri(Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ".into()))
            .artwork_url(Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into()))
            .isrc(Some("GBARL9300135".into()))
            .build();
        let track = DummyTrack(info.clone());
        let encoded = encode_track_base64(&track, None).unwrap();
        let decoded = decode_track_base64(&encoded).unwrap();
        assert_eq!(decoded.source_name, "youtube");
        assert_eq!(decoded.info, info);
    }

    #[test]
    fn player_pause_volume_and_markers() {
        struct Recorder(Mutex<Vec<String>>);
        impl AudioEventListener for Recorder {
            fn on_event(&self, event: &AudioEvent) {
                let tag = match event {
                    AudioEvent::PlayerPause => "pause",
                    AudioEvent::PlayerResume => "resume",
                    _ => "other",
                };
                self.0.lock().unwrap().push(tag.to_string());
            }
        }

        let manager = AudioPlayerManager::new();
        let player = manager.create_player();
        let rec = Arc::new(Recorder(Mutex::new(Vec::new())));
        player.add_listener(rec.clone());

        player.set_volume(250);
        assert_eq!(player.volume(), 250);

        player.set_paused(true);
        player.set_paused(false);
        assert_eq!(*rec.0.lock().unwrap(), vec!["pause", "resume"]);

        let states = Arc::new(Mutex::new(Vec::new()));
        let s2 = Arc::clone(&states);
        let marker = TrackMarker::new(
            5_000,
            Box::new(move |st| {
                s2.lock().unwrap().push(st);
            }),
        );
        let id = player.add_marker(marker).unwrap();
        player.remove_marker(id);
        assert_eq!(*states.lock().unwrap(), vec![MarkerState::Removed]);
    }

    #[test]
    fn crossfade_curves_endpoints() {
        for curve in [
            CrossfadeCurve::Linear,
            CrossfadeCurve::Exponential,
            CrossfadeCurve::Logarithmic,
            CrossfadeCurve::SCurve,
            CrossfadeCurve::Sinusoidal,
        ] {
            let (out0, inc0) = curve.gains(0.0);
            let (out1, inc1) = curve.gains(1.0);
            assert!((out0 - 1.0).abs() < 1e-5 && inc0.abs() < 1e-5);
            assert!(out1.abs() < 1e-5 && (inc1 - 1.0).abs() < 1e-5);
        }
    }
}
